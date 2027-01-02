//! Composition : les pistes d'un morceau entier, écrites d'un coup à partir
//! de sa forme, de sa grille et d'un style.
//!
//! Un style est un ensemble : ses pistes (batterie, basse, accords, arpège,
//! mélodie), l'instrument de chacune et sa façon de jouer. Chaque piste est
//! écrite par les générateurs de [`crate::generate`], section par section :
//! une introduction sans batterie ni mélodie, un couplet, un refrain plus
//! fourni, un pont allégé. Le résultat est fait de modules ordinaires (des
//! « Motif », des « Percussions », des « Instrument », un mixeur) et de
//! textes ordinaires, qu'on lit, qu'on corrige, qu'on varie.
//!
//! Un morceau sans forme reçoit celle du style ; un morceau sans grille,
//! une grille écrite en degrés, qui suit sa tonalité.
//!
//! Rien n'est tiré pendant la lecture : une même graine donne toujours le
//! même morceau.

use crate::generate::{Place, Taste, Voice, generate};
use crate::harmony::Mode;
use crate::midi_file::Bus;
use crate::pattern::mix;
use crate::{ModuleKind, NodeId, Patch, PortRef};

/// Ensemble qui joue le morceau, et sa façon de jouer.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Style {
    Ballad,
    Pop,
    Rock,
    Funk,
    Electro,
    Ambient,
}

/// Rôle d'une section dans le morceau : il décide des pistes qui y jouent
/// et de ce qu'elles y jouent.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    Intro,
    Verse,
    Chorus,
    Bridge,
    Outro,
}

impl Role {
    pub const ALL: [Role; 5] = [
        Role::Intro,
        Role::Verse,
        Role::Chorus,
        Role::Bridge,
        Role::Outro,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Role::Intro => "introduction",
            Role::Verse => "couplet",
            Role::Chorus => "refrain",
            Role::Bridge => "pont",
            Role::Outro => "fin",
        }
    }

    /// Rôle que dit le nom d'une section, s'il en dit un : `intro`,
    /// `couplet2`, `B`.
    fn named(name: &str) -> Option<Role> {
        let name = name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '_');
        let name = name.to_lowercase();
        let starts = |words: &[&str]| words.iter().any(|word| name.starts_with(word));
        match name.as_str() {
            "a" => Some(Role::Verse),
            "b" => Some(Role::Chorus),
            "c" => Some(Role::Bridge),
            _ if starts(&["intro", "ouv", "debut", "début"]) => Some(Role::Intro),
            _ if starts(&["fin", "outro", "coda", "end"]) => Some(Role::Outro),
            _ if starts(&["ref", "chorus", "hook"]) => Some(Role::Chorus),
            _ if starts(&["couplet", "verse", "strophe", "theme", "thème"]) => Some(Role::Verse),
            _ if starts(&["pont", "bridge", "break", "solo", "inter"]) => Some(Role::Bridge),
            _ => None,
        }
    }

    /// Rôle de chacune des sections `names`, dans l'ordre de leur premier
    /// passage. Celles dont le nom ne dit rien sont tour à tour couplet et
    /// refrain ; sans aucun refrain, les couplets en tiennent lieu : tout
    /// le monde y joue.
    pub fn of(names: &[&str]) -> Vec<Role> {
        let mut unnamed = [Role::Verse, Role::Chorus].into_iter().cycle();
        let mut roles: Vec<Role> = names
            .iter()
            .map(|name| Role::named(name).unwrap_or_else(|| unnamed.next().expect("sans fin")))
            .collect();
        if !roles.contains(&Role::Chorus) {
            for role in roles.iter_mut().filter(|role| **role == Role::Verse) {
                *role = Role::Chorus;
            }
        }
        roles
    }

    /// Ce que la voix `voice` change à ses réglages dans une section de ce
    /// rôle : à sa densité, puis à son ambitus. `None` : elle s'y tait.
    fn shade(self, voice: Voice) -> Option<(f32, f32)> {
        use Voice::{Arpeggio, Bass, Chords, Drums, Melody};
        match (self, voice) {
            (Role::Intro | Role::Outro, Drums | Melody) => None,
            (Role::Intro | Role::Outro, Bass) => Some((-0.25, -0.1)),
            (Role::Intro | Role::Outro, Chords) => Some((-0.2, 0.0)),
            (Role::Intro | Role::Outro, Arpeggio) => Some((-0.1, 0.0)),
            (Role::Verse, Arpeggio) => None,
            (Role::Verse, Drums) => Some((-0.05, -0.1)),
            (Role::Verse, _) => Some((-0.05, 0.0)),
            (Role::Chorus, Drums) => Some((0.12, 0.2)),
            (Role::Chorus, Melody) => Some((0.08, 0.15)),
            (Role::Chorus, Arpeggio) => Some((0.0, 0.1)),
            (Role::Chorus, _) => Some((0.12, 0.1)),
            (Role::Bridge, Drums) => Some((-0.3, -0.2)),
            (Role::Bridge, Chords) => Some((-0.3, 0.0)),
            (Role::Bridge, Bass) => Some((-0.2, 0.0)),
            (Role::Bridge, Melody) => Some((-0.1, 0.0)),
            (Role::Bridge, Arpeggio) => Some((0.0, 0.0)),
        }
    }
}

/// Une piste d'un style.
struct Part {
    voice: Voice,
    title: &'static str,
    /// Son instrument, par son rang dans [`crate::INSTRUMENTS`] ; pour la
    /// batterie, sa boîte à rythmes, par son rang dans [`crate::DRUM_KITS`].
    sound: usize,
    /// Densité, ambitus, mouvement, surprise.
    taste: [f32; 4],
    /// Sa place dans le mélange.
    level: f32,
    /// Elle joue dans toutes les sections, même là où sa voix se tait
    /// d'ordinaire.
    always: bool,
}

const fn part(
    voice: Voice,
    title: &'static str,
    sound: usize,
    taste: [f32; 4],
    level: f32,
) -> Part {
    Part {
        voice,
        title,
        sound,
        taste,
        level,
        always: false,
    }
}

const BALLAD: &[Part] = &[
    part(Voice::Drums, "Batterie", 1, [0.3, 0.2, 0.3, 0.2], 0.7),
    part(Voice::Bass, "Contrebasse", 32, [0.25, 0.3, 0.3, 0.2], 1.0),
    part(Voice::Chords, "Piano", 0, [0.35, 0.4, 0.2, 0.2], 0.8),
    part(Voice::Arpeggio, "Guitare", 24, [0.5, 0.5, 0.3, 0.2], 0.6),
    part(Voice::Melody, "Flûte", 73, [0.4, 0.5, 0.35, 0.25], 0.9),
];

const POP: &[Part] = &[
    part(Voice::Drums, "Batterie", 1, [0.55, 0.45, 0.5, 0.3], 0.8),
    part(Voice::Bass, "Basse", 33, [0.5, 0.4, 0.5, 0.3], 1.0),
    part(
        Voice::Chords,
        "Piano électrique",
        4,
        [0.5, 0.5, 0.5, 0.3],
        0.7,
    ),
    part(Voice::Arpeggio, "Guitare", 25, [0.6, 0.5, 0.4, 0.25], 0.6),
    part(Voice::Melody, "Vibraphone", 11, [0.5, 0.55, 0.45, 0.3], 0.9),
];

const ROCK: &[Part] = &[
    part(Voice::Drums, "Batterie", 1, [0.65, 0.75, 0.5, 0.35], 0.9),
    part(Voice::Bass, "Basse", 34, [0.7, 0.3, 0.3, 0.2], 1.0),
    part(
        Voice::Chords,
        "Guitare rythmique",
        29,
        [0.6, 0.3, 0.6, 0.3],
        0.6,
    ),
    part(
        Voice::Melody,
        "Guitare solo",
        30,
        [0.5, 0.6, 0.5, 0.35],
        0.7,
    ),
];

const FUNK: &[Part] = &[
    part(Voice::Drums, "Batterie", 1, [0.7, 0.5, 0.8, 0.6], 0.8),
    part(Voice::Bass, "Basse", 36, [0.7, 0.6, 0.7, 0.6], 1.0),
    part(Voice::Chords, "Clavinet", 7, [0.7, 0.4, 0.9, 0.6], 0.7),
    part(Voice::Melody, "Cuivres", 61, [0.45, 0.5, 0.6, 0.5], 0.8),
];

const ELECTRO: &[Part] = &[
    part(
        Voice::Drums,
        "Boîte à rythmes",
        0,
        [0.88, 0.5, 0.5, 0.3],
        0.9,
    ),
    part(Voice::Bass, "Basse synthé", 38, [0.7, 0.3, 0.4, 0.3], 1.0),
    part(Voice::Chords, "Nappe", 89, [0.1, 0.5, 0.2, 0.1], 0.6),
    part(Voice::Arpeggio, "Arpège", 81, [0.8, 0.6, 0.5, 0.3], 0.5),
    part(Voice::Melody, "Synthé", 80, [0.45, 0.5, 0.5, 0.3], 0.7),
];

const AMBIENT: &[Part] = &[
    part(Voice::Bass, "Basse", 32, [0.1, 0.2, 0.2, 0.1], 0.9),
    part(Voice::Chords, "Nappe", 89, [0.1, 0.5, 0.2, 0.1], 0.7),
    Part {
        always: true,
        ..part(Voice::Arpeggio, "Harpe", 46, [0.45, 0.8, 0.6, 0.4], 0.7)
    },
    part(Voice::Melody, "Chœur", 52, [0.2, 0.5, 0.3, 0.2], 0.7),
];

impl Style {
    pub const ALL: [Style; 6] = [
        Style::Ballad,
        Style::Pop,
        Style::Rock,
        Style::Funk,
        Style::Electro,
        Style::Ambient,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Style::Ballad => "Ballade",
            Style::Pop => "Pop",
            Style::Rock => "Rock",
            Style::Funk => "Funk",
            Style::Electro => "Électro",
            Style::Ambient => "Ambiance",
        }
    }

    /// Son nom pour un assistant, tel qu'il le donne et le reçoit.
    pub fn id(self) -> &'static str {
        match self {
            Style::Ballad => "ballad",
            Style::Pop => "pop",
            Style::Rock => "rock",
            Style::Funk => "funk",
            Style::Electro => "electro",
            Style::Ambient => "ambient",
        }
    }

    /// Le style de ce nom : celui de [`Style::id`], ou celui qu'il porte à
    /// l'écran, sans égard aux majuscules.
    pub fn named(name: &str) -> Option<Style> {
        let name = name.trim().to_lowercase();
        let named = |style: &Style| style.id() == name || style.label().to_lowercase() == name;
        Style::ALL.into_iter().find(named)
    }

    /// Ce qu'on entend, en une phrase.
    pub fn hint(self) -> &'static str {
        match self {
            Style::Ballad => "Piano, contrebasse, guitare et flûte ; une batterie discrète.",
            Style::Pop => "Piano électrique, basse, guitare et vibraphone ; une batterie franche.",
            Style::Rock => "Deux guitares saturées, une basse au médiator, une batterie fournie.",
            Style::Funk => "Clavinet, basse slappée et cuivres, sur des contretemps.",
            Style::Electro => {
                "Boîte à rythmes sur tous les temps, basse et arpège de synthétiseur, nappe."
            }
            Style::Ambient => "Nappe, harpe et chœur, sans batterie : des notes rares et tenues.",
        }
    }

    fn parts(self) -> &'static [Part] {
        match self {
            Style::Ballad => BALLAD,
            Style::Pop => POP,
            Style::Rock => ROCK,
            Style::Funk => FUNK,
            Style::Electro => ELECTRO,
            Style::Ambient => AMBIENT,
        }
    }

    /// Voix que le style fait jouer.
    pub fn voices(self) -> Vec<Voice> {
        self.parts().iter().map(|part| part.voice).collect()
    }

    /// Forme donnée à un morceau qui n'en a pas.
    pub fn form(self) -> &'static str {
        match self {
            Style::Ballad => "intro@4 couplet@8 refrain@8 couplet refrain fin@4",
            Style::Pop | Style::Funk => {
                "intro@4 couplet@8 refrain@8 couplet refrain pont@4 refrain fin@4"
            }
            Style::Rock => "intro@4 couplet@8 refrain@8 couplet refrain pont@8 refrain fin@4",
            Style::Electro => "intro@8 couplet@8 refrain@8 pont@8 refrain fin@8",
            Style::Ambient => "intro@8 A@8 B@8 A fin@8",
        }
    }

    /// Accords d'une section de rôle `role`, écrits en degrés de la
    /// tonalité, pour un morceau sans grille.
    fn progression(self, role: Role, mode: Mode) -> &'static str {
        use Role::{Bridge, Chorus, Intro, Outro, Verse};
        let (major, minor) = match (self, role) {
            (Style::Ballad, Intro) => ("I IV", "i VI"),
            (Style::Ballad, Verse) => ("I vi IV V", "i VI III VII"),
            (Style::Ballad, Chorus) => ("IV V iii vi IV V I@2", "VI III VII i"),
            (Style::Ballad, Bridge) => ("vi iii IV V", "iv i VI VII"),
            (Style::Ballad, Outro) => ("IV I", "VI i"),

            (Style::Pop, Intro) => ("vi IV", "i VII"),
            (Style::Pop, Verse) => ("I V vi IV", "i VI III VII"),
            (Style::Pop, Chorus) => ("IV I V vi", "VI III VII i"),
            (Style::Pop, Bridge) => ("ii IV I V", "iv VI III VII"),
            (Style::Pop, Outro) => ("IV I", "VI i"),

            (Style::Rock, Intro) => ("I bVII", "i VII"),
            (Style::Rock, Verse) => ("I bVII IV I", "i VII VI VII"),
            (Style::Rock, Chorus) => ("IV V I@2", "VI VII i@2"),
            (Style::Rock, Bridge) => ("vi IV V@2", "iv VI VII@2"),
            (Style::Rock, Outro) => ("IV I", "VII i"),

            (Style::Funk, Intro | Outro) => ("I7", "i7"),
            (Style::Funk, Verse) => ("I7@2 IV7@2", "i7@2 iv7@2"),
            (Style::Funk, Chorus) => ("IV7 I7 V7 I7", "iv7 i7 v7 i7"),
            (Style::Funk, Bridge) => ("ii7 V7", "VI7 v7"),

            (Style::Electro, Intro) => ("vi@2 IV@2", "i@2 VI@2"),
            (Style::Electro, Verse) => ("vi IV I V", "i VI III VII"),
            (Style::Electro, Chorus) => ("IV V vi I", "VI VII i III"),
            (Style::Electro, Bridge) => ("IV@2 V@2", "VI@2 VII@2"),
            (Style::Electro, Outro) => ("IV@2 vi@2", "VI@2 i@2"),

            (Style::Ambient, Intro | Outro) => ("Imaj7@2", "i7@2"),
            (Style::Ambient, Verse) => ("Imaj7@2 IVmaj7@2", "i7@2 VImaj7@2"),
            (Style::Ambient, Chorus) => ("vi7@2 IVmaj7@2", "iv7@2 VII@2"),
            (Style::Ambient, Bridge) => ("ii7@2 IVmaj7@2", "VImaj7@2 v7@2"),
        };
        match mode {
            Mode::Major => major,
            Mode::Minor => minor,
        }
    }

    /// Grille donnée à un morceau qui n'en a pas : les accords de chaque
    /// section, d'après son rôle.
    fn chords(self, sections: &[(&str, Role)], mode: Mode) -> String {
        let lines = sections
            .iter()
            .map(|&(name, role)| (name, self.progression(role, mode).to_owned()));
        by_sections(lines.collect())
    }
}

/// Texte par sections : pour chaque texte, la ligne « nom: » de toutes les
/// sections qui le jouent, dans l'ordre de leur premier passage. Le même
/// texte partout s'écrit seul, sans section.
fn by_sections(texts: Vec<(&str, String)>) -> String {
    let mut blocks: Vec<(Vec<&str>, String)> = Vec::new();
    for (name, text) in texts {
        match blocks.iter_mut().find(|block| block.1 == text) {
            Some(block) => block.0.push(name),
            None => blocks.push((vec![name], text)),
        }
    }
    if let [(_, only)] = blocks.as_slice() {
        return only.clone();
    }
    let written = blocks.iter().map(|(names, text)| {
        // Un texte de plusieurs lignes commence sous son en-tête.
        let gap = if text.contains('\n') { '\n' } else { ' ' };
        format!("{}:{gap}{text}", names.join(", "))
    });
    written.collect::<Vec<_>>().join("\n")
}

/// Ce qu'on demande à une composition.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Plan {
    pub style: Style,
    /// Voix écrites, dans l'ordre de [`Voice::ALL`] ; celles que le style
    /// n'a pas sont laissées de côté.
    pub voices: [bool; 5],
    /// Nombre de notes, de 0 à 1 : 0,5 laisse le style tel qu'il est.
    pub density: f32,
    /// Contretemps, notes inattendues et mesures qui diffèrent, de 0 à 1 :
    /// 0,5 laisse le style tel qu'il est.
    pub surprise: f32,
    /// Une autre graine, un autre morceau.
    pub seed: u64,
}

impl Plan {
    pub fn new(style: Style) -> Self {
        Self {
            style,
            voices: [true; 5],
            density: 0.5,
            surprise: 0.5,
            seed: 0,
        }
    }

    fn wants(&self, voice: Voice) -> bool {
        let rank = Voice::ALL.iter().position(|other| *other == voice);
        rank.is_none_or(|rank| self.voices[rank])
    }
}

/// Une piste composée.
#[derive(Clone, Debug, PartialEq)]
pub struct ComposedTrack {
    pub voice: Voice,
    /// Son nom : celui de ses modules.
    pub title: String,
    /// Son instrument, par son rang dans [`crate::INSTRUMENTS`] ; pour la
    /// batterie, sa boîte à rythmes, par son rang dans [`crate::DRUM_KITS`].
    pub sound: usize,
    /// Niveau de son instrument.
    pub level: f32,
    /// Texte de son « Motif », ou de ses « Percussions ».
    pub text: String,
    /// Pour chaque section du morceau, si elle y joue.
    pub plays: Vec<bool>,
}

impl ComposedTrack {
    /// Nom de ce qui la fait entendre : son instrument, ou sa boîte à
    /// rythmes.
    pub fn sound_name(&self) -> &'static str {
        let names = match self.voice {
            Voice::Drums => crate::DRUM_KITS,
            _ => crate::INSTRUMENTS,
        };
        names.get(self.sound).copied().unwrap_or("")
    }
}

/// Un morceau composé : ce qu'il reste à écrire dans le patch.
#[derive(Clone, Debug, PartialEq)]
pub struct Composed {
    pub style: Style,
    /// Forme à donner au morceau, quand il n'en a pas.
    pub form: Option<String>,
    /// Grille à lui donner, quand il n'en a pas.
    pub chords: Option<String>,
    /// Sections du morceau, dans l'ordre de leur premier passage, et le
    /// rôle de chacune.
    pub sections: Vec<(String, Role)>,
    pub tracks: Vec<ComposedTrack>,
}

/// Graine d'une section d'après son nom.
fn name_seed(name: &str) -> u64 {
    name.bytes()
        .fold(0, |seed, byte| mix(seed ^ u64::from(byte)))
}

/// Compose les pistes du morceau `song` d'après `plan` : sa forme, sa
/// grille, sa tonalité et son chiffrage sont ceux du morceau ; la forme et
/// la grille qui lui manquent sont celles du style. Rien n'est écrit dans
/// le morceau : voir [`Composed::write`].
pub fn compose(song: &Patch, plan: &Plan) -> Composed {
    let style = plan.style;
    let key = song.key();
    let own = song.form();
    let form_text = own.is_empty().then(|| style.form().to_owned());

    // Le morceau tel qu'il sera : avec la forme et la grille du style, là
    // où il n'a pas les siennes.
    let mut sketch = Patch::new();
    sketch.set_time_signature(song.time_signature());
    sketch.set_key(key);
    let form_set = sketch.set_form(
        form_text
            .clone()
            .unwrap_or_else(|| song.form_text().to_owned()),
    );
    debug_assert!(form_set.is_ok(), "une forme déjà lue se relit");
    let names: Vec<String> = {
        let form = sketch.form();
        form.names().into_iter().map(str::to_owned).collect()
    };
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let roles = Role::of(&names);
    let sections: Vec<(&str, Role)> = names.iter().copied().zip(roles).collect();
    let chords_text = (!own.harmony.has_grid()).then(|| style.chords(&sections, key.mode()));
    let chords_set = sketch.set_chords(
        chords_text
            .clone()
            .unwrap_or_else(|| song.chords_text().to_owned()),
    );
    debug_assert!(chords_set.is_ok(), "une grille déjà lue se relit");
    let form = sketch.form();

    let bound = |value: f32| match value.is_finite() {
        true => value.clamp(0.0, 1.0),
        false => 0.5,
    };
    let more = (bound(plan.density) - 0.5) * 0.8;
    let odd = (bound(plan.surprise) - 0.5) * 0.8;
    let mut tracks = Vec::new();
    let parts = style.parts().iter().enumerate();
    for (rank, part) in parts.filter(|(_, part)| plan.wants(part.voice)) {
        let own_seed = mix(plan.seed ^ mix(rank as u64 + 1));
        let [density, range, motion, surprise] = part.taste;
        let mut plays = Vec::new();
        let mut texts = Vec::new();
        for &(name, role) in &sections {
            let shade = match role.shade(part.voice) {
                None if part.always => Some((-0.1, 0.0)),
                shade => shade,
            };
            plays.push(shade.is_some());
            let Some((denser, wider)) = shade else {
                texts.push((name, "~".to_owned()));
                continue;
            };
            let taste = Taste {
                density: (density + denser + more).clamp(0.0, 1.0),
                range: (range + wider).clamp(0.0, 1.0),
                motion,
                surprise: (surprise + odd).clamp(0.0, 1.0),
            };
            // La mélodie change d'une section à l'autre ; les autres voix
            // gardent leur dessin, plus ou moins fourni.
            let seed = match part.voice {
                Voice::Melody => mix(own_seed ^ name_seed(name)),
                _ => own_seed,
            };
            let place = Place::of(&form, Some(name));
            texts.push((name, generate(part.voice, taste, seed, &form, place)));
        }
        if !plays.contains(&true) {
            continue;
        }
        tracks.push(ComposedTrack {
            voice: part.voice,
            title: part.title.to_owned(),
            sound: part.sound,
            level: part.level,
            text: by_sections(texts),
            plays,
        });
    }
    Composed {
        style,
        form: form_text,
        chords: chords_text,
        sections: sections
            .into_iter()
            .map(|(name, role)| (name.to_owned(), role))
            .collect(),
        tracks,
    }
}

/// Hauteur d'une rangée de modules : une piste.
const ROW: f32 = 360.0;
/// Taille du champ de texte d'une piste : il ne grandit pas avec elle, le
/// texte y défile.
const TEXT_SIZE: [f32; 2] = [320.0, 96.0];
/// Colonne des instruments, à droite des motifs.
const SOUND_COLUMN: f32 = 580.0;
/// Colonne du mixeur, à droite des instruments.
const MIXER_COLUMN: f32 = 440.0;
/// Écart entre le mixeur et le vu-mètre, puis entre lui et la sortie.
const MIXER_GAP: f32 = 120.0;
const METER_COLUMN: f32 = 330.0;
/// Vide laissé sous les modules déjà posés.
const MARGIN: f32 = 120.0;

impl Composed {
    /// Écrit la composition dans `patch` : la forme et la grille qui lui
    /// manquaient, puis, sous ses modules, un « Motif » et son
    /// « Instrument » par piste (des « Percussions » pour la batterie),
    /// réunis par un mixeur que suit un vu-mètre, vers la sortie du patch ;
    /// il en reçoit une s'il n'en a pas. Renvoie les modules ajoutés, les
    /// pistes d'abord. En cas d'échec, `patch` reste tel quel.
    pub fn write(&self, patch: &mut Patch) -> Result<Vec<NodeId>, String> {
        let mut next = patch.clone();
        let added = self.write_into(&mut next)?;
        *patch = next;
        Ok(added)
    }

    fn write_into(&self, patch: &mut Patch) -> Result<Vec<NodeId>, String> {
        let failed = |error: crate::PatchError| error.to_string();
        if self.tracks.is_empty() {
            return Err("aucune piste à écrire".to_owned());
        }
        if let Some(form) = &self.form {
            patch
                .set_form(form.clone())
                .map_err(|error| error.message)?;
        }
        if let Some(chords) = &self.chords {
            patch
                .set_chords(chords.clone())
                .map_err(|error| error.message)?;
        }

        // Sous ce qui est déjà posé, à partir de son bord gauche.
        let size = |patch: &Patch, node: &crate::Node| {
            patch
                .mixer_size(node.id)
                .unwrap_or_else(|| node.layout_size())
        };
        let placed = patch.nodes().iter();
        let bottom = placed
            .clone()
            .map(|node| node.position[1] + size(patch, node)[1])
            .reduce(f32::max);
        let left = placed.map(|node| node.position[0]).reduce(f32::min);
        let (x, top) = match (left, bottom) {
            (Some(left), Some(bottom)) => (left, bottom + MARGIN),
            _ => (0.0, 0.0),
        };
        let sound_x = x + SOUND_COLUMN;
        let mixer_x = sound_x + MIXER_COLUMN;
        let middle = top + (self.tracks.len() - 1) as f32 * ROW / 2.0;

        // Plusieurs instruments ensemble : chacun moins fort.
        let together = (1.0 / (self.tracks.len() as f32).sqrt()).clamp(0.3, 1.0);
        let mut players = Vec::new();
        let mut sounds = Vec::new();
        for (row, track) in self.tracks.iter().enumerate() {
            let y = top + row as f32 * ROW;
            let player = patch.add_node(track.voice.module(), [x, y]);
            patch
                .set_label(player, Some(track.title.clone()))
                .map_err(failed)?;
            patch
                .set_program(player, track.text.clone())
                .map_err(failed)?;
            patch
                .set_program_size(player, Some(TEXT_SIZE))
                .map_err(failed)?;
            let level = track.level * together;
            let source = match track.voice {
                // Les « Percussions » sonnent seules.
                Voice::Drums => {
                    patch
                        .set_param(player, "kit", track.sound as f32)
                        .map_err(failed)?;
                    patch
                        .set_param(player, "level", level.clamp(0.0, 1.0))
                        .map_err(failed)?;
                    player
                }
                _ => {
                    let instrument = patch.add_node(ModuleKind::Instrument, [sound_x, y]);
                    patch
                        .set_param(instrument, "program", track.sound as f32)
                        .map_err(failed)?;
                    patch
                        .set_param(instrument, "level", level)
                        .map_err(failed)?;
                    // À son nom, que reprend l'entrée du mixeur.
                    patch
                        .set_label(instrument, Some(track.title.clone()))
                        .map_err(failed)?;
                    for port in ["pitch", "gate", "velocity"] {
                        patch
                            .connect(PortRef::new(player, port), PortRef::new(instrument, port))
                            .map_err(failed)?;
                    }
                    sounds.push(instrument);
                    instrument
                }
            };
            players.push((player, source));
        }

        // Le mixeur dose chaque piste, le vu-mètre montre leur somme.
        let meter = patch.add_node(ModuleKind::Meter, [mixer_x, middle]);
        let mut bus = Bus {
            meter,
            label: None,
            mixers: Vec::new(),
            used: 0,
        };
        for &(_, source) in &players {
            bus.plug(patch, source, "out")?;
        }
        let mut y = middle - (bus.mixers.len() - 1) as f32 * ROW / 2.0;
        let mut widest = 0.0f32;
        for &mixer in &bus.mixers {
            let [width, height] = patch.mixer_size(mixer).unwrap_or([480.0, 130.0]);
            let _ = patch.set_position(mixer, [mixer_x, y]);
            widest = widest.max(width);
            y += (height + MARGIN).max(ROW);
        }
        let meter_x = mixer_x + widest + MIXER_GAP;
        let _ = patch.set_position(meter, [meter_x, middle]);

        // La sortie du patch ; à défaut, une nouvelle. Une sortie câblée
        // des deux côtés reçoit le morceau des deux côtés.
        let existing = patch
            .nodes()
            .iter()
            .find(|node| node.kind == ModuleKind::Output);
        let existing = existing.map(|node| node.id);
        let output = existing.unwrap_or_else(|| {
            patch.add_node(ModuleKind::Output, [meter_x + METER_COLUMN, middle])
        });
        let stereo = patch
            .cables()
            .iter()
            .any(|cable| cable.to.node == output && cable.to.port == "right");
        for port in ["in", "right"] {
            if port == "in" || stereo {
                patch
                    .connect(PortRef::new(meter, "out"), PortRef::new(output, port))
                    .map_err(failed)?;
            }
        }

        let mut added: Vec<NodeId> = players.iter().map(|&(player, _)| player).collect();
        added.extend(sounds);
        added.extend(bus.mixers);
        added.push(meter);
        if existing.is_none() {
            added.push(output);
        }
        Ok(added)
    }

    /// Patch qui fait entendre la composition seule, sans rien changer au
    /// morceau `song` : sa tonalité, son chiffrage, son tempo, sa forme et
    /// sa grille (ou celles du style), et les pistes composées. `None` si
    /// elle ne s'écrit pas.
    pub fn alone(&self, song: &Patch) -> Option<Patch> {
        let mut patch = Patch::new();
        patch.set_time_signature(song.time_signature());
        patch.set_key(song.key());
        patch.set_tempo(song.tempo());
        patch.set_form(song.form_text().to_owned()).ok()?;
        patch.set_chords(song.chords_text().to_owned()).ok()?;
        self.write(&mut patch).ok()?;
        Some(patch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Key, check_chords, parse_form};

    fn song(key: &str, form: &str, chords: &str) -> Patch {
        let mut patch = Patch::new();
        patch.set_key(key.parse().unwrap());
        patch.set_form(form.to_owned()).unwrap();
        patch.set_chords(chords.to_owned()).unwrap();
        patch
    }

    fn of_kind(patch: &Patch, kind: ModuleKind) -> Vec<&crate::Node> {
        let nodes = patch.nodes().iter();
        nodes.filter(|node| node.kind == kind).collect()
    }

    #[test]
    fn styles_and_voices_are_named_for_an_assistant() {
        for style in Style::ALL {
            assert_eq!(Style::named(style.id()), Some(style));
            assert_eq!(Style::named(style.label()), Some(style));
        }
        assert_eq!(Style::named(" ÉLECTRO "), Some(Style::Electro));
        assert_eq!(Style::named("valse"), None);
        for voice in Voice::ALL {
            assert_eq!(Voice::named(voice.id()), Some(voice));
            assert_eq!(Voice::named(voice.label()), Some(voice));
        }
        assert_eq!(Voice::named("Arpège"), Some(Voice::Arpeggio));
        assert_eq!(Voice::named("piano"), None);
    }

    #[test]
    fn the_name_of_a_section_gives_its_role() {
        let names = ["intro", "couplet", "refrain2", "Pont", "A", "B", "c", "fin"];
        use Role::{Bridge, Chorus, Intro, Outro, Verse};
        assert_eq!(
            Role::of(&names),
            [Intro, Verse, Chorus, Bridge, Verse, Chorus, Bridge, Outro]
        );
        // Des noms qui ne disent rien : couplet et refrain tour à tour.
        assert_eq!(Role::of(&["x", "y", "z"]), [Verse, Chorus, Verse]);
        // Sans refrain, tout le monde joue dans les couplets.
        assert_eq!(Role::of(&["intro", "A", "fin"]), [Intro, Chorus, Outro]);
    }

    #[test]
    fn every_style_brings_a_form_and_chords_that_read() {
        for style in Style::ALL {
            let form =
                parse_form(style.form()).unwrap_or_else(|error| panic!("{style:?} : {error:?}"));
            let names = form.names();
            let sections: Vec<(&str, Role)> = names.iter().copied().zip(Role::of(&names)).collect();
            for mode in Mode::ALL {
                for role in Role::ALL {
                    let chords = style.progression(role, mode);
                    check_chords(chords)
                        .unwrap_or_else(|error| panic!("{style:?} {chords} : {error:?}"));
                    // Chaque accord se lit dans une tonalité de ce mode.
                    let mut patch = Patch::new();
                    patch.set_key(Key::new(9, mode));
                    patch.set_chords(chords.to_owned()).unwrap();
                    let harmony = patch.form().harmony;
                    assert!(harmony.has_grid(), "{style:?} {role:?} {chords}");
                    assert!(
                        harmony.spans().iter().all(|span| span.chord.is_some()),
                        "{style:?} {role:?} {chords}"
                    );
                }
                check_chords(&style.chords(&sections, mode)).unwrap();
            }
        }
    }

    #[test]
    fn a_song_with_neither_form_nor_chords_gets_those_of_the_style() {
        let empty = Patch::new();
        let composed = compose(&empty, &Plan::new(Style::Pop));
        assert_eq!(composed.form.as_deref(), Some(Style::Pop.form()));
        let chords = composed.chords.clone().unwrap();
        assert!(chords.contains("couplet: I V vi IV"), "{chords}");
        assert!(chords.contains("refrain: IV I V vi"), "{chords}");
        let names: Vec<&str> = composed.sections.iter().map(|s| s.0.as_str()).collect();
        assert_eq!(names, ["intro", "couplet", "refrain", "pont", "fin"]);

        // Un morceau qui a les siennes les garde.
        let own = song("Am", "A@4 B@4", "Am F C G");
        let composed = compose(&own, &Plan::new(Style::Pop));
        assert_eq!((composed.form, composed.chords), (None, None));

        // Une forme sans grille : celle du style, pour ses sections.
        let half = song("Am", "theme@4 refrain@4", "");
        let composed = compose(&half, &Plan::new(Style::Pop));
        assert_eq!(composed.form, None);
        assert_eq!(
            composed.chords.as_deref(),
            Some("theme: i VI III VII\nrefrain: VI III VII i")
        );
    }

    #[test]
    fn every_track_reads_and_plays_in_the_sections_of_its_role() {
        for style in Style::ALL {
            for seed in 0..6 {
                let mut patch = Patch::new();
                let plan = Plan {
                    seed,
                    ..Plan::new(style)
                };
                let composed = compose(&patch, &plan);
                assert_eq!(composed.tracks.len(), style.parts().len(), "{style:?}");
                composed.write(&mut patch).unwrap();
                let form = patch.form();
                for track in &composed.tracks {
                    let player = patch.nodes().iter().find(|node| {
                        node.kind == track.voice.module()
                            && node.label.as_deref() == Some(&track.title)
                    });
                    let player = player.unwrap_or_else(|| panic!("{style:?} {}", track.title));
                    assert_eq!(player.program(), track.text);
                    crate::read_program_in(player.kind, player.program(), &form)
                        .unwrap_or_else(|error| panic!("{style:?} {error:?}\n{}", track.text));
                    // Des notes là où elle joue, aucune ailleurs.
                    let notes = player.pattern_in(&form).notes;
                    for part in &form.parts {
                        let (from, to) = form.span(part);
                        let rank = composed.sections.iter().position(|s| s.0 == part.name);
                        let heard = notes.iter().any(|note| {
                            let start = note.start;
                            start >= from - 1e-6 && start < to - 1e-6
                        });
                        assert_eq!(
                            heard,
                            track.plays[rank.unwrap()],
                            "{style:?} {} dans {}\n{}",
                            track.title,
                            part.name,
                            track.text
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_seed_gives_the_same_song_and_another_seed_another_one() {
        let patch = song("C", "intro@2 A@4 B@4 fin@2", "C Am F G");
        let plan = Plan::new(Style::Ballad);
        assert_eq!(compose(&patch, &plan), compose(&patch, &plan));
        let other = Plan { seed: 7, ..plan };
        assert_ne!(
            compose(&patch, &plan).tracks,
            compose(&patch, &other).tracks
        );
    }

    #[test]
    fn the_voices_left_out_are_not_written() {
        let patch = Patch::new();
        let mut plan = Plan::new(Style::Pop);
        // Ni batterie, ni mélodie.
        plan.voices = [true, true, true, false, false];
        let voices: Vec<Voice> = compose(&patch, &plan)
            .tracks
            .iter()
            .map(|track| track.voice)
            .collect();
        assert_eq!(voices, [Voice::Bass, Voice::Chords, Voice::Arpeggio]);
        plan.voices = [false; 5];
        let composed = compose(&patch, &plan);
        assert!(composed.tracks.is_empty());
        let mut written = patch.clone();
        assert!(composed.write(&mut written).is_err());
        assert_eq!(written, patch, "rien n'est écrit");
    }

    #[test]
    fn the_density_asked_for_gives_more_notes() {
        let patch = song("C", "A@4 B@4", "C Am F G");
        let count = |density: f32| {
            let plan = Plan {
                density,
                ..Plan::new(Style::Pop)
            };
            let mut written = patch.clone();
            compose(&patch, &plan).write(&mut written).unwrap();
            let form = written.form();
            let players = written
                .nodes()
                .iter()
                .filter(|node| node.kind.plays_pattern());
            players
                .map(|node| node.pattern_in(&form).notes.len())
                .sum::<usize>()
        };
        assert!(count(0.0) < count(0.5), "{} {}", count(0.0), count(0.5));
        assert!(count(0.5) < count(1.0), "{} {}", count(0.5), count(1.0));
    }

    #[test]
    fn the_tracks_go_through_a_mixer_and_a_meter_to_the_output() {
        let mut patch = Patch::new();
        let composed = compose(&patch, &Plan::new(Style::Pop));
        let added = composed.write(&mut patch).unwrap();
        assert_eq!(patch.form_text(), Style::Pop.form());
        assert_eq!(of_kind(&patch, ModuleKind::Pattern).len(), 4);
        assert_eq!(of_kind(&patch, ModuleKind::Percussion).len(), 1);
        assert_eq!(of_kind(&patch, ModuleKind::Instrument).len(), 4);
        let mixer = of_kind(&patch, ModuleKind::Mixer)[0].id;
        let meter = of_kind(&patch, ModuleKind::Meter)[0].id;
        let output = of_kind(&patch, ModuleKind::Output)[0].id;
        assert_eq!(added.len(), patch.nodes().len());
        // Chaque piste a son entrée, à son nom.
        let names: Vec<String> = (0..5)
            .filter_map(|slot| patch.mixer_input_name(mixer, slot))
            .collect();
        assert_eq!(
            names,
            [
                "Batterie",
                "Basse",
                "Piano électrique",
                "Guitare",
                "Vibraphone"
            ]
        );
        let wired = |from: NodeId, to: NodeId, port: &str| {
            let cables = patch.cables().iter();
            cables
                .filter(|c| c.from.node == from && c.to.node == to && c.to.port == port)
                .count()
        };
        assert_eq!(wired(mixer, meter, "in"), 1);
        assert_eq!(wired(meter, output, "in"), 1);
        assert_eq!(wired(meter, output, "right"), 0);
        // L'instrument de chaque piste, et la basse plus forte que l'arpège.
        let instrument = |title: &str| {
            let found = of_kind(&patch, ModuleKind::Instrument);
            let found = found
                .into_iter()
                .find(|node| node.label.as_deref() == Some(title));
            found.unwrap().clone()
        };
        assert_eq!(instrument("Basse").param("program"), Some(33.0));
        assert!(instrument("Basse").param("level") > instrument("Guitare").param("level"));
        patch.validate().unwrap();
    }

    #[test]
    fn a_composition_is_added_under_the_modules_of_the_patch_and_uses_its_output() {
        let mut patch = Patch::default_synth();
        let before = patch.nodes().len();
        let lowest = patch
            .nodes()
            .iter()
            .map(|node| node.position[1])
            .fold(f32::MIN, f32::max);
        let composed = compose(&patch, &Plan::new(Style::Rock));
        let added = composed.write(&mut patch).unwrap();
        assert_eq!(patch.nodes().len(), before + added.len());
        assert_eq!(
            of_kind(&patch, ModuleKind::Output).len(),
            1,
            "la même sortie"
        );
        for id in &added {
            assert!(patch.node(*id).unwrap().position[1] > lowest);
        }
        // La sortie garde ce qu'elle recevait, et reçoit le morceau.
        let output = of_kind(&patch, ModuleKind::Output)[0].id;
        let into = patch.cables().iter().filter(|c| c.to.node == output);
        assert_eq!(into.count(), 2);

        // Une sortie câblée des deux côtés reçoit le morceau des deux côtés.
        let mut stereo = Patch::default_synth();
        let vca = of_kind(&stereo, ModuleKind::Vca)[0].id;
        let output = of_kind(&stereo, ModuleKind::Output)[0].id;
        stereo
            .connect(PortRef::new(vca, "out"), PortRef::new(output, "right"))
            .unwrap();
        compose(&stereo, &Plan::new(Style::Rock))
            .write(&mut stereo)
            .unwrap();
        let meter = of_kind(&stereo, ModuleKind::Meter)[0].id;
        let ports: Vec<&str> = stereo
            .cables()
            .iter()
            .filter(|c| c.from.node == meter)
            .map(|c| c.to.port.as_str())
            .collect();
        assert_eq!(ports, ["in", "right"]);
    }

    #[test]
    fn a_composition_is_heard_alone_with_the_settings_of_the_song() {
        let mut patch = song("Dm", "A@2 B@2", "Dm C");
        patch.set_tempo(96.0);
        patch.set_time_signature("3/4".parse().unwrap());
        let keyboard = patch.add_node(ModuleKind::Keyboard, [0.0, 0.0]);
        let composed = compose(&patch, &Plan::new(Style::Ambient));
        let alone = composed.alone(&patch).unwrap();
        assert!(
            alone
                .node(keyboard)
                .is_none_or(|node| node.kind != ModuleKind::Keyboard)
        );
        assert_eq!(alone.tempo(), 96.0);
        assert_eq!(alone.key(), patch.key());
        assert_eq!(alone.time_signature(), patch.time_signature());
        assert_eq!(alone.form_text(), "A@2 B@2");
        assert_eq!(alone.chords_text(), "Dm C");
        assert_eq!(
            of_kind(&alone, ModuleKind::Pattern).len(),
            composed.tracks.len()
        );
        // Le morceau, lui, n'a pas changé.
        assert_eq!(of_kind(&patch, ModuleKind::Pattern).len(), 0);
    }
}
