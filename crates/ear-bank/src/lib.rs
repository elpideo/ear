//! Banque d'instruments d'Ear : les 128 sons de General MIDI, et ses
//! batteries.
//!
//! Les sons viennent de MuseScore_General (licence MIT, voir `data/`), au
//! format SF3 : une banque SoundFont 2 dont les échantillons sont compressés
//! en Vorbis. La banque est intégrée au programme. Choisir un instrument ne
//! décompresse que ses échantillons, sur des fils à part : la lecture peut
//! commencer avant la fin, avec les notes déjà prêtes.

mod file;

use std::io::Cursor;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, OnceLock, Weak};

use file::{Bank, DRUMS, MELODIC, SampleHeader};
use lewton::inside_ogg::OggStreamReader;

/// Nombre d'instruments : les programmes de General MIDI.
pub const PROGRAMS: usize = 128;

/// Batteries qui suivent la liste des percussions de General MIDI :
/// Standard, Room, Power, Electronic, TR-808, Jazz et Brush, par leur numéro
/// de programme dans la banque.
pub const KITS: [u16; 7] = [0, 8, 16, 24, 25, 32, 40];

/// Gain de chaque batterie de [`KITS`], pour qu'un même rythme sonne aussi
/// fort de l'une à l'autre : la TR-808 et la Puissante frappent plus fort que
/// les autres dans la banque.
const KIT_GAINS: [f32; 7] = [1.0, 1.0, 0.8, 0.9, 0.65, 1.0, 1.0];

/// Notes des percussions de General MIDI.
const STANDARD_DRUMS: std::ops::RangeInclusive<u8> = 35..=81;
/// Notes des charlestons fermé, au pied et ouvert.
const HATS: [u8; 3] = [42, 44, 46];

/// Nombre maximal de zones qu'une note fait jouer ensemble.
pub const MAX_LAYERS: usize = 8;

static DATA: &[u8] = include_bytes!("../data/MuseScore_General.sf3");
static BANK: LazyLock<Bank> =
    LazyLock::new(|| Bank::read(DATA).expect("la banque intégrée est valide"));

/// Ce que la lecture d'une boucle fait de la fin de la note.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Looping {
    /// L'échantillon se lit une fois, en entier.
    Never,
    /// La boucle tourne tant que le son dure.
    Always,
    /// La boucle tourne tant que la note est tenue, puis la fin se lit.
    UntilRelease,
}

/// Enveloppe : durées en secondes. Pour les notes autres que 60, le maintien
/// et le déclin sont multipliés par 2 à la puissance
/// `(60 - note) * …_per_key`.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Envelope {
    pub delay: f32,
    pub attack: f32,
    pub hold: f32,
    pub decay: f32,
    /// Niveau tenu : en décibels sous le pic pour le volume, de 0 à 1 pour
    /// la modulation.
    pub sustain: f32,
    pub release: f32,
    pub hold_per_key: f32,
    pub decay_per_key: f32,
}

/// Oscillateur lent d'une zone : il part après `delay` secondes.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Wobble {
    pub delay: f32,
    pub hz: f32,
}

/// Réglage que la note ou la vélocité fait varier à l'attaque.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// Atténuation, en centibels.
    Attenuation,
    /// Coupure du filtre, en centièmes de demi-ton.
    Cutoff,
    /// Effet de l'enveloppe de modulation sur la coupure, de même.
    EnvelopeToCutoff,
    /// Attaque, déclin et relâchement du volume : 1200 double la durée.
    Attack,
    Decay,
    Release,
}

/// Source d'une modulation, d'après son code SoundFont.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Source(u16);

impl Source {
    /// Toujours 1 : aucune source.
    const NONE: Self = Self(0);

    /// Nulle pour les sources qu'Ear n'a pas (molette, pression…).
    fn value(self, key: f32, velocity: f32) -> Option<f32> {
        if self == Self::NONE {
            return Some(1.0);
        }
        // Bit 7 : contrôleur MIDI ; puis le rang de la source.
        let x = match self.0 & 0xFF {
            2 => velocity,
            3 => key,
            _ => return None,
        };
        let x = (x / 127.0).clamp(0.0, 1.0);
        // Une source inversée parcourt sa courbe à l'envers.
        let x = if self.0 & 0x100 != 0 { 1.0 - x } else { x };
        let log = |x: f32| (-5.0 / 12.0 * x.max(1e-6).log10()).clamp(0.0, 1.0);
        let curve = match self.0 >> 10 {
            1 => log(1.0 - x),
            2 => 1.0 - log(x),
            3 => f32::from(x >= 0.5),
            _ => x,
        };
        Some(if self.0 & 0x200 != 0 {
            2.0 * curve - 1.0
        } else {
            curve
        })
    }
}

#[derive(Copy, Clone, Debug)]
struct Modulator {
    source: Source,
    scale: Source,
    target: Target,
    amount: f32,
}

/// Zone d'un instrument : un échantillon, les notes et les vélocités qui le
/// font jouer, et la façon de le jouer.
#[derive(Clone, Debug)]
pub struct Zone {
    /// Notes MIDI et vélocités (de 0 à 127) de la zone, bornes comprises.
    keys: (u8, u8),
    velocities: (u8, u8),
    /// Rang de l'échantillon, pour [`Instrument::sample`].
    pub sample: usize,
    /// Fréquence d'échantillonnage.
    pub rate: f32,
    /// Note MIDI que joue l'échantillon lu à sa vitesse.
    pub root: f32,
    /// Accord, en centièmes de demi-ton.
    pub tune: f32,
    /// Centièmes de demi-ton par note : 100 sauf pour quelques bruitages.
    pub cents_per_key: f32,
    /// Groupe de sons dont un seul sonne à la fois, de 1 à 15 : le
    /// charleston fermé étouffe l'ouvert. 0 : aucun.
    pub exclusive: u8,
    pub looping: Looping,
    /// Début et fin de la boucle, en échantillons.
    pub loop_range: (u32, u32),
    /// Échantillons passés au début.
    pub skip: u32,
    /// Atténuation, en centibels.
    pub attenuation: f32,
    /// Position, de -1 à 1.
    pub pan: f32,
    pub volume: Envelope,
    pub modulation: Envelope,
    /// Coupure du filtre passe-bas, en centièmes de demi-ton au-dessus de
    /// 8,176 Hz, et sa résonance en décibels.
    pub cutoff: f32,
    pub resonance: f32,
    /// Effets, en centièmes de demi-ton (en centibels pour le volume).
    pub envelope_to_pitch: f32,
    pub envelope_to_cutoff: f32,
    pub tremolo: Wobble,
    pub tremolo_to_pitch: f32,
    pub tremolo_to_cutoff: f32,
    pub tremolo_to_volume: f32,
    pub vibrato: Wobble,
    pub vibrato_to_pitch: f32,
    modulators: Vec<Modulator>,
}

impl Zone {
    /// Écart entre la zone et la note `key` frappée à `velocity` (de 0 à
    /// 127) : d'abord en notes, puis en vélocité ; nul si la zone la joue.
    fn distance(&self, key: u8, velocity: u8) -> (u8, u8) {
        let outside =
            |(low, high): (u8, u8), x: u8| low.saturating_sub(x).max(x.saturating_sub(high));
        (outside(self.keys, key), outside(self.velocities, velocity))
    }

    /// La note `key` fait partie de la zone.
    pub fn covers(&self, key: u8) -> bool {
        (self.keys.0..=self.keys.1).contains(&key)
    }

    /// Ce que la note et la vélocité ajoutent au réglage `target`.
    pub fn offset(&self, target: Target, key: f32, velocity: f32) -> f32 {
        self.modulators
            .iter()
            .filter(|m| m.target == target)
            .filter_map(|m| {
                Some(m.amount * m.source.value(key, velocity)? * m.scale.value(key, velocity)?)
            })
            .sum()
    }
}

/// Instrument dont les échantillons se décompressent en arrière-plan.
pub struct Instrument {
    program: usize,
    zones: Vec<Zone>,
    headers: Vec<SampleHeader>,
    samples: Vec<OnceLock<Vec<i16>>>,
    /// Ordre de décompression : les notes du milieu du clavier d'abord.
    order: Vec<usize>,
    next: AtomicUsize,
    gain: f32,
}

impl std::fmt::Debug for Instrument {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Instrument")
            .field("program", &self.program)
            .finish_non_exhaustive()
    }
}

impl Instrument {
    fn new(program: usize) -> Self {
        let program = program.min(PROGRAMS - 1);
        Self::read(MELODIC, program as u16)
    }

    fn new_kit(kit: usize) -> Self {
        let kit = kit.min(KITS.len() - 1);
        let program = KITS[kit];
        let (mut zones, mut headers) = BANK.instrument(DRUMS, program);
        // Il manque des percussions à la TR-808 : la batterie Standard les
        // prête.
        let covered = |zones: &[Zone], key| zones.iter().any(|z| z.covers(key));
        let missing: Vec<u8> = STANDARD_DRUMS
            .filter(|&key| !covered(&zones, key))
            .collect();
        if !missing.is_empty() {
            let (lent, samples) = BANK.instrument(DRUMS, KITS[0]);
            for key in missing {
                for zone in lent.iter().filter(|z| z.covers(key)) {
                    zones.push(Zone {
                        keys: (key, key),
                        sample: headers.len(),
                        ..zone.clone()
                    });
                    headers.push(samples[zone.sample]);
                }
            }
        }
        // Ses charlestons ne s'étouffent pas non plus dans la banque.
        for zone in &mut zones {
            if HATS.contains(&zone.keys.0) && zone.keys.0 == zone.keys.1 && zone.exclusive == 0 {
                zone.exclusive = 1;
            }
        }
        Self {
            gain: KIT_GAINS[kit],
            ..Self::with(program, zones, headers)
        }
    }

    fn read(bank: u16, program: u16) -> Self {
        let (zones, headers) = BANK.instrument(bank, program);
        Self::with(program, zones, headers)
    }

    fn with(program: u16, zones: Vec<Zone>, headers: Vec<SampleHeader>) -> Self {
        let distance = |sample: usize| {
            zones
                .iter()
                .filter(|z| z.sample == sample)
                .map(|z| (i32::from(z.keys.0) + i32::from(z.keys.1) - 120).abs())
                .min()
        };
        let mut order: Vec<usize> = (0..headers.len()).collect();
        order.sort_by_key(|&sample| distance(sample));
        Self {
            program: usize::from(program),
            zones,
            samples: headers.iter().map(|_| OnceLock::new()).collect(),
            headers,
            order,
            next: AtomicUsize::new(0),
            gain: 1.0,
        }
    }

    /// Prépare l'instrument `program` (de 0 à 127) : ses échantillons
    /// arrivent peu à peu. À appeler hors du thread audio.
    pub fn load(program: usize) -> Arc<Self> {
        Arc::new(Self::new(program)).decode_in_background()
    }

    /// Prépare la batterie de rang `kit` dans [`KITS`], de la même façon.
    /// Chaque note y est une percussion.
    pub fn load_kit(kit: usize) -> Arc<Self> {
        Arc::new(Self::new_kit(kit)).decode_in_background()
    }

    fn decode_in_background(self: Arc<Self>) -> Arc<Self> {
        let instrument = self;
        // On laisse des cœurs au son et à l'interface.
        let threads = std::thread::available_parallelism()
            .map_or(1, |n| n.get() / 2)
            .clamp(1, 8)
            .min(instrument.order.len());
        for _ in 0..threads {
            let weak = Arc::downgrade(&instrument);
            // Sans fil disponible, l'instrument reste muet : pas d'erreur.
            let _ = std::thread::Builder::new()
                .name("ear-bank".to_owned())
                .spawn(move || Self::decode_all(&weak));
        }
        instrument
    }

    /// Décompresse les échantillons qui restent, tant que l'instrument sert.
    fn decode_all(weak: &Weak<Self>) {
        while let Some(instrument) = weak.upgrade() {
            let rank = instrument.next.fetch_add(1, Ordering::Relaxed);
            let Some(&sample) = instrument.order.get(rank) else {
                return;
            };
            instrument.decoded(sample);
        }
    }

    fn decoded(&self, sample: usize) -> &[i16] {
        self.samples[sample].get_or_init(|| decode(self.headers[sample].bytes(DATA)))
    }

    /// Attend que tous les échantillons soient prêts : pour un rendu hors
    /// ligne.
    pub fn wait(&self) {
        for sample in 0..self.samples.len() {
            self.decoded(sample);
        }
    }

    /// Gain à donner à l'instrument pour qu'il sonne aussi fort que ses
    /// semblables : 1, sauf pour les batteries les plus fortes.
    pub fn gain(&self) -> f32 {
        self.gain
    }

    /// Rang de l'instrument dans General MIDI, à partir de 0.
    pub fn program(&self) -> usize {
        self.program
    }

    pub fn zones(&self) -> &[Zone] {
        &self.zones
    }

    /// Rangs des zones que fait jouer la note `key` frappée à `velocity`.
    /// Hors de l'étendue de l'instrument, les zones les plus proches : une
    /// note jouée s'entend toujours.
    pub fn struck(&self, key: u8, velocity: u8) -> impl Iterator<Item = usize> + Clone + '_ {
        let nearest = self.zones.iter().map(|z| z.distance(key, velocity)).min();
        self.zones
            .iter()
            .enumerate()
            .filter(move |(_, zone)| Some(zone.distance(key, velocity)) == nearest)
            .map(|(index, _)| index)
    }

    /// Échantillon d'une zone, ou `None` s'il n'est pas encore prêt. Ne
    /// bloque jamais : utilisable depuis le thread audio.
    pub fn sample(&self, sample: usize) -> Option<&[i16]> {
        self.samples.get(sample)?.get().map(Vec::as_slice)
    }
}

/// Décompresse un échantillon ; vide s'il est illisible.
fn decode(bytes: &[u8]) -> Vec<i16> {
    let mut out = Vec::new();
    let Ok(mut reader) = OggStreamReader::new(Cursor::new(bytes)) else {
        return out;
    };
    while let Ok(Some(mut channels)) = reader.read_dec_packet() {
        if !channels.is_empty() {
            out.append(&mut channels[0]);
        }
    }
    out.shrink_to_fit();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_program_answers_every_note() {
        for program in 0..PROGRAMS {
            let instrument = Instrument::new(program);
            for key in 0..=127 {
                for velocity in 0..=127 {
                    let count = instrument.struck(key, velocity).count();
                    assert!(
                        (1..=MAX_LAYERS).contains(&count),
                        "{program} {key}: {count}"
                    );
                }
            }
        }
    }

    #[test]
    fn every_kit_plays_every_standard_drum() {
        for kit in 0..KITS.len() {
            let drums = Instrument::new_kit(kit);
            for key in STANDARD_DRUMS {
                for velocity in 1..=127 {
                    let zones: Vec<_> = drums.struck(key, velocity).collect();
                    assert!((1..=MAX_LAYERS).contains(&zones.len()), "{kit} {key}");
                    assert!(zones.iter().all(|&z| drums.zones()[z].covers(key)));
                }
            }
            // Les trois charlestons se coupent l'un l'autre.
            let group = |key| drums.zones()[drums.struck(key, 100).next().unwrap()].exclusive;
            assert!(group(42) > 0, "{kit}");
            assert_eq!([group(44), group(46)], [group(42); 2], "{kit}");
        }
    }

    #[test]
    fn samples_arrive_in_the_background() {
        // Le marimba : six échantillons.
        let instrument = Instrument::load(12);
        instrument.wait();
        for zone in instrument.zones() {
            let sample = instrument.sample(zone.sample).unwrap();
            assert!(sample.len() > 1_000);
            assert!(zone.loop_range.1 as usize <= sample.len());
        }
    }

    #[test]
    fn velocity_curves_follow_the_standard() {
        // Vélocité → atténuation : 960 cB, courbe concave inversée.
        let source = Source(0x502);
        let at = |velocity| 960.0 * source.value(60.0, velocity).unwrap();
        assert!(at(127.0).abs() < 0.01);
        // La moitié de la vélocité : le quart de l'amplitude, soit 12 dB.
        assert!((at(63.5) - 120.4).abs() < 1.0, "{}", at(63.5));
        assert_eq!(at(0.0), 960.0);
        assert_eq!(Source(0x81).value(60.0, 100.0), None);
    }
}
