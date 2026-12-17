//! Lecture du format SoundFont 2 (SF3 pour les échantillons compressés).

use std::collections::HashMap;

use crate::{Envelope, Looping, Modulator, Source, Target, Wobble, Zone};

/// Rangs des générateurs SoundFont utiles à Ear.
mod generator {
    pub const START: usize = 0;
    pub const LOOP_START: usize = 2;
    pub const LOOP_END: usize = 3;
    pub const START_COARSE: usize = 4;
    pub const TREMOLO_TO_PITCH: usize = 5;
    pub const VIBRATO_TO_PITCH: usize = 6;
    pub const ENVELOPE_TO_PITCH: usize = 7;
    pub const CUTOFF: usize = 8;
    pub const RESONANCE: usize = 9;
    pub const TREMOLO_TO_CUTOFF: usize = 10;
    pub const ENVELOPE_TO_CUTOFF: usize = 11;
    pub const TREMOLO_TO_VOLUME: usize = 13;
    pub const PAN: usize = 17;
    pub const TREMOLO_DELAY: usize = 21;
    pub const TREMOLO_RATE: usize = 22;
    pub const VIBRATO_DELAY: usize = 23;
    pub const VIBRATO_RATE: usize = 24;
    pub const MODULATION_ENVELOPE: usize = 25;
    pub const VOLUME_ENVELOPE: usize = 33;
    pub const INSTRUMENT: usize = 41;
    pub const KEYS: usize = 43;
    pub const VELOCITIES: usize = 44;
    pub const LOOP_START_COARSE: usize = 45;
    pub const ATTENUATION: usize = 48;
    pub const LOOP_END_COARSE: usize = 50;
    pub const COARSE_TUNE: usize = 51;
    pub const FINE_TUNE: usize = 52;
    pub const SAMPLE: usize = 53;
    pub const LOOPING: usize = 54;
    pub const CENTS_PER_KEY: usize = 56;
    pub const EXCLUSIVE: usize = 57;
    pub const ROOT: usize = 58;
    pub const COUNT: usize = 61;
}

/// Numéros des banques que lit Ear : les instruments, et les batteries.
pub(crate) const MELODIC: u16 = 0;
pub(crate) const DRUMS: u16 = 128;

type Generators = [i32; generator::COUNT];
type Range = (u8, u8);

/// Les synthétiseurs matériels dont vient le format n'appliquent que 40 %
/// de l'atténuation écrite, et les banques sont réglées à l'oreille pour eux.
const ATTENUATION_SCALE: f32 = 0.4;

fn defaults() -> Generators {
    let mut g = [0; generator::COUNT];
    g[generator::CUTOFF] = 13_500;
    for index in [generator::TREMOLO_DELAY, generator::VIBRATO_DELAY] {
        g[index] = -12_000;
    }
    for start in [generator::MODULATION_ENVELOPE, generator::VOLUME_ENVELOPE] {
        for index in [0, 1, 2, 3, 5] {
            g[start + index] = -12_000;
        }
    }
    g[generator::CENTS_PER_KEY] = 100;
    g[generator::ROOT] = -1;
    g
}

/// Modulateur tel qu'écrit dans la banque.
#[derive(Copy, Clone)]
struct RawModulator {
    source: u16,
    target: u16,
    amount: i16,
    scale: u16,
}

impl RawModulator {
    fn same_role(&self, other: &Self) -> bool {
        (self.source, self.target, self.scale) == (other.source, other.target, other.scale)
    }

    /// `None` pour un réglage qu'Ear ne module pas.
    fn read(&self) -> Option<Modulator> {
        let target = match self.target {
            8 => Target::Cutoff,
            11 => Target::EnvelopeToCutoff,
            34 => Target::Attack,
            36 => Target::Decay,
            38 => Target::Release,
            48 => Target::Attenuation,
            _ => return None,
        };
        (self.amount != 0).then_some(Modulator {
            source: Source(self.source),
            scale: Source(self.scale),
            target,
            amount: f32::from(self.amount),
        })
    }
}

/// Ce que dit une zone, avant d'être combinée aux autres.
#[derive(Clone, Default)]
struct RawZone {
    keys: Option<Range>,
    velocities: Option<Range>,
    values: Vec<(usize, i16)>,
    modulators: Vec<RawModulator>,
    /// Instrument ou échantillon désigné ; aucun pour une zone globale.
    link: Option<usize>,
}

#[derive(Copy, Clone, Debug)]
pub(crate) struct SampleHeader {
    start: usize,
    end: usize,
    loop_start: u32,
    loop_end: u32,
    rate: u32,
    root: u8,
    correction: i8,
}

impl SampleHeader {
    pub fn bytes<'a>(&self, data: &'a [u8]) -> &'a [u8] {
        data.get(self.start..self.end).unwrap_or_default()
    }
}

/// Table des matières d'une banque.
pub(crate) struct Bank {
    /// Zones de chaque son, par numéros de banque et de programme.
    presets: HashMap<(u16, u16), Vec<RawZone>>,
    instruments: Vec<Vec<RawZone>>,
    samples: Vec<SampleHeader>,
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// Relève les blocs d'un fichier RIFF : nom, début et fin.
fn chunks(data: &[u8], mut at: usize, end: usize, out: &mut HashMap<[u8; 4], (usize, usize)>) {
    while let Some(size) = u32_at(data, at + 4).filter(|_| at + 8 <= end) {
        let name: [u8; 4] = data[at..at + 4].try_into().unwrap_or_default();
        let body = at + 8;
        let stop = (body + size as usize).min(end);
        if &name == b"RIFF" || &name == b"LIST" {
            chunks(data, body + 4, stop, out);
        } else {
            out.insert(name, (body, stop));
        }
        at = stop + (size as usize & 1);
    }
}

/// Zones `from..to` d'une liste de zones (`bags`).
fn zones(
    range: std::ops::Range<usize>,
    bags: &[u8],
    generators: &[u8],
    modulators: &[u8],
    link: usize,
) -> Option<Vec<RawZone>> {
    let mut out = Vec::with_capacity(range.len());
    for bag in range {
        let mut zone = RawZone::default();
        for index in u16_at(bags, 4 * bag)?..u16_at(bags, 4 * bag + 4)? {
            let at = 4 * usize::from(index);
            let kind = usize::from(u16_at(generators, at)?);
            let value = u16_at(generators, at + 2)?;
            let [low, high] = value.to_le_bytes();
            match kind {
                generator::KEYS => zone.keys = Some((low, high)),
                generator::VELOCITIES => zone.velocities = Some((low, high)),
                _ if kind == link => zone.link = Some(usize::from(value)),
                _ if kind < generator::COUNT => zone.values.push((kind, value as i16)),
                _ => {}
            }
        }
        for index in u16_at(bags, 4 * bag + 2)?..u16_at(bags, 4 * bag + 6)? {
            let at = 10 * usize::from(index);
            zone.modulators.push(RawModulator {
                source: u16_at(modulators, at)?,
                target: u16_at(modulators, at + 2)?,
                amount: u16_at(modulators, at + 4)? as i16,
                scale: u16_at(modulators, at + 6)?,
            });
        }
        out.push(zone);
    }
    // Seule la première zone peut être globale : les autres sans lien sont
    // sans effet.
    let mut rank = 0;
    out.retain(|zone| {
        rank += 1;
        rank == 1 || zone.link.is_some()
    });
    Some(out)
}

/// Sépare la zone globale, s'il y en a une, des autres.
fn split(zones: &[RawZone]) -> (Option<&RawZone>, &[RawZone]) {
    match zones.split_first() {
        Some((first, rest)) if first.link.is_none() => (Some(first), rest),
        _ => (None, zones),
    }
}

fn intersect(ranges: [Option<Range>; 2]) -> Option<Range> {
    let (low, high) = ranges
        .into_iter()
        .flatten()
        .fold((0, 127), |(low, high), (a, b)| (low.max(a), high.min(b)));
    (low <= high).then_some((low, high))
}

impl Bank {
    pub fn read(data: &[u8]) -> Option<Self> {
        let mut found = HashMap::new();
        chunks(data, 0, data.len(), &mut found);
        let chunk = |name: &[u8; 4]| found.get(name).map(|&(a, b)| &data[a..b]);
        let pool = found.get(b"smpl")?.0;

        let headers = chunk(b"phdr")?;
        let mut presets = HashMap::new();
        // Chaque liste se termine par un élément qui n'en borne que la fin.
        for index in 0..(headers.len() / 38).saturating_sub(1) {
            let at = 38 * index;
            let bank = u16_at(headers, at + 22)?;
            if bank != MELODIC && bank != DRUMS {
                continue;
            }
            let first = usize::from(u16_at(headers, at + 24)?);
            let last = usize::from(u16_at(headers, at + 38 + 24)?);
            presets.insert(
                (bank, u16_at(headers, at + 20)?),
                zones(
                    first..last,
                    chunk(b"pbag")?,
                    chunk(b"pgen")?,
                    chunk(b"pmod")?,
                    generator::INSTRUMENT,
                )?,
            );
        }

        let headers = chunk(b"inst")?;
        let instruments = (0..(headers.len() / 22).saturating_sub(1))
            .map(|index| {
                let first = usize::from(u16_at(headers, 22 * index + 20)?);
                let last = usize::from(u16_at(headers, 22 * index + 42)?);
                zones(
                    first..last,
                    chunk(b"ibag")?,
                    chunk(b"igen")?,
                    chunk(b"imod")?,
                    generator::SAMPLE,
                )
            })
            .collect::<Option<_>>()?;

        let headers = chunk(b"shdr")?;
        let samples = (0..(headers.len() / 46).saturating_sub(1))
            .map(|index| {
                let at = 46 * index + 20;
                Some(SampleHeader {
                    // Échantillon compressé : des octets, et une boucle
                    // comptée depuis son début.
                    start: pool + u32_at(headers, at)? as usize,
                    end: pool + u32_at(headers, at + 4)? as usize,
                    loop_start: u32_at(headers, at + 8)?,
                    loop_end: u32_at(headers, at + 12)?,
                    rate: u32_at(headers, at + 16)?,
                    root: *headers.get(at + 20)?,
                    correction: *headers.get(at + 21)? as i8,
                })
            })
            .collect::<Option<_>>()?;
        Some(Self {
            presets,
            instruments,
            samples,
        })
    }

    /// Zones du son `program` de la banque `bank` et les échantillons
    /// qu'elles désignent.
    pub fn instrument(&self, bank: u16, program: u16) -> (Vec<Zone>, Vec<SampleHeader>) {
        let mut zones = Vec::new();
        let mut used: Vec<usize> = Vec::new();
        let preset = self
            .presets
            .get(&(bank, program))
            .map_or(&[][..], Vec::as_slice);
        let (preset_global, presets) = split(preset);
        for preset in presets {
            let Some(instrument) = preset.link.and_then(|i| self.instruments.get(i)) else {
                continue;
            };
            let (global, locals) = split(instrument);
            for local in locals {
                let Some(sample) = local.link.filter(|&s| s < self.samples.len()) else {
                    continue;
                };
                // La plage d'une zone remplace celle de sa zone globale.
                let range = |pick: fn(&RawZone) -> Option<Range>| {
                    intersect([
                        pick(preset).or_else(|| preset_global.and_then(pick)),
                        pick(local).or_else(|| global.and_then(pick)),
                    ])
                };
                let (Some(keys), Some(velocities)) = (range(|z| z.keys), range(|z| z.velocities))
                else {
                    continue;
                };
                let rank = used.iter().position(|&s| s == sample).unwrap_or_else(|| {
                    used.push(sample);
                    used.len() - 1
                });
                zones.push(self.zone(
                    (keys, velocities),
                    rank,
                    &self.samples[sample],
                    [global, Some(local)],
                    [preset_global, Some(preset)],
                ));
            }
        }
        (zones, used.into_iter().map(|s| self.samples[s]).collect())
    }

    fn zone(
        &self,
        (keys, velocities): (Range, Range),
        sample: usize,
        header: &SampleHeader,
        instrument: [Option<&RawZone>; 2],
        preset: [Option<&RawZone>; 2],
    ) -> Zone {
        // Les valeurs de l'instrument remplacent les valeurs par défaut,
        // celles du programme s'y ajoutent.
        let mut g = defaults();
        for &(index, value) in instrument.iter().flatten().flat_map(|z| &z.values) {
            g[index] = i32::from(value);
        }
        let mut added = [0; generator::COUNT];
        for &(index, value) in preset.iter().flatten().flat_map(|z| &z.values) {
            added[index] = i32::from(value);
        }
        for (value, added) in g.iter_mut().zip(added) {
            *value += added;
        }

        // Même règle pour les modulateurs. Par défaut, seule la vélocité
        // agit, sur le volume.
        let mut own = vec![RawModulator {
            source: 0x502,
            target: 48,
            amount: 960,
            scale: 0,
        }];
        let merge = |into: &mut Vec<RawModulator>, zones: [Option<&RawZone>; 2]| {
            for modulator in zones.into_iter().flatten().flat_map(|z| &z.modulators) {
                into.retain(|m| !m.same_role(modulator));
                into.push(*modulator);
            }
        };
        merge(&mut own, instrument);
        let mut extra = Vec::new();
        merge(&mut extra, preset);

        let value = |index: usize| g[index] as f32;
        let seconds = |index: usize| (value(index).clamp(-12_000.0, 8_000.0) / 1_200.0).exp2();
        let hz = |index: usize| 8.176 * (value(index).clamp(-16_000.0, 4_500.0) / 1_200.0).exp2();
        let envelope = |start: usize, sustain: f32| Envelope {
            delay: seconds(start),
            attack: seconds(start + 1),
            hold: seconds(start + 2),
            decay: seconds(start + 3),
            sustain,
            release: seconds(start + 5),
            hold_per_key: value(start + 6) / 1_200.0,
            decay_per_key: value(start + 7) / 1_200.0,
        };
        let moved = |at: u32, fine: usize, coarse: usize| {
            (i64::from(at) + i64::from(g[fine]) + 32_768 * i64::from(g[coarse]))
                .clamp(0, i64::from(u32::MAX)) as u32
        };
        let loop_range = (
            moved(
                header.loop_start,
                generator::LOOP_START,
                generator::LOOP_START_COARSE,
            ),
            moved(
                header.loop_end,
                generator::LOOP_END,
                generator::LOOP_END_COARSE,
            ),
        );
        let looping = match g[generator::LOOPING] & 3 {
            1 if loop_range.0 < loop_range.1 => Looping::Always,
            3 if loop_range.0 < loop_range.1 => Looping::UntilRelease,
            _ => Looping::Never,
        };
        let root = match g[generator::ROOT] {
            root @ 0..=127 => root as f32,
            _ if header.root <= 127 => f32::from(header.root),
            _ => 60.0,
        };
        Zone {
            keys,
            velocities,
            sample,
            rate: header.rate as f32,
            root,
            tune: 100.0 * value(generator::COARSE_TUNE)
                + value(generator::FINE_TUNE)
                + f32::from(header.correction),
            cents_per_key: value(generator::CENTS_PER_KEY),
            exclusive: g[generator::EXCLUSIVE].clamp(0, 15) as u8,
            looping,
            loop_range,
            skip: moved(0, generator::START, generator::START_COARSE),
            attenuation: ATTENUATION_SCALE * value(generator::ATTENUATION).max(0.0),
            pan: (value(generator::PAN) / 500.0).clamp(-1.0, 1.0),
            volume: envelope(
                generator::VOLUME_ENVELOPE,
                value(generator::VOLUME_ENVELOPE + 4).clamp(0.0, 1_440.0) / 10.0,
            ),
            modulation: envelope(
                generator::MODULATION_ENVELOPE,
                1.0 - value(generator::MODULATION_ENVELOPE + 4).clamp(0.0, 1_000.0) / 1_000.0,
            ),
            cutoff: value(generator::CUTOFF),
            resonance: value(generator::RESONANCE).clamp(0.0, 960.0) / 10.0,
            envelope_to_pitch: value(generator::ENVELOPE_TO_PITCH),
            envelope_to_cutoff: value(generator::ENVELOPE_TO_CUTOFF),
            tremolo: Wobble {
                delay: seconds(generator::TREMOLO_DELAY),
                hz: hz(generator::TREMOLO_RATE),
            },
            tremolo_to_pitch: value(generator::TREMOLO_TO_PITCH),
            tremolo_to_cutoff: value(generator::TREMOLO_TO_CUTOFF),
            tremolo_to_volume: value(generator::TREMOLO_TO_VOLUME),
            vibrato: Wobble {
                delay: seconds(generator::VIBRATO_DELAY),
                hz: hz(generator::VIBRATO_RATE),
            },
            vibrato_to_pitch: value(generator::VIBRATO_TO_PITCH),
            modulators: own
                .iter()
                .chain(&extra)
                .filter_map(RawModulator::read)
                .collect(),
        }
    }
}
