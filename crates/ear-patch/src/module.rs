//! Catalogue des modules : ports et paramètres de chaque type de nœud.

use serde::{Deserialize, Serialize};

/// Famille d'un module, pour ranger le menu d'ajout : du son qui entre au
/// son qui sort.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ModuleCategory {
    /// Ce qui vient de l'extérieur : micro, clavier.
    Input,
    /// Ce qui joue des notes ou bat la mesure.
    Notes,
    /// Ce qui produit un son.
    Sound,
    /// Ce qui fait varier un réglage dans le temps.
    Modulation,
    /// Ce qui transforme ou mélange un signal.
    Processing,
    /// Ce qui écoute, montre ou enregistre, sans rien sortir.
    Output,
    /// Ce qui n'agit pas sur le son : commentaires et images.
    Annotation,
}

impl ModuleCategory {
    /// Toutes les familles, dans l'ordre du menu.
    pub const ALL: [ModuleCategory; 7] = [
        ModuleCategory::Input,
        ModuleCategory::Notes,
        ModuleCategory::Sound,
        ModuleCategory::Modulation,
        ModuleCategory::Processing,
        ModuleCategory::Output,
        ModuleCategory::Annotation,
    ];

    /// Nom affiché.
    pub fn label(self) -> &'static str {
        match self {
            ModuleCategory::Input => "Entrées",
            ModuleCategory::Notes => "Notes et tempo",
            ModuleCategory::Sound => "Sources sonores",
            ModuleCategory::Modulation => "Modulation",
            ModuleCategory::Processing => "Filtres et traitements",
            ModuleCategory::Output => "Sorties",
            ModuleCategory::Annotation => "Annotations",
        }
    }

    /// Modules de la famille qu'on peut ajouter, dans l'ordre du menu.
    pub fn kinds(self) -> impl Iterator<Item = ModuleKind> {
        ModuleKind::ALL
            .into_iter()
            .filter(move |kind| kind.category() == Some(self))
    }
}

/// Nature du signal transporté par un port.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum SignalKind {
    /// Signal audio.
    Audio,
    /// Signal de modulation (enveloppe, LFO…).
    Control,
}

impl SignalKind {
    /// Indique si une sortie de ce type peut alimenter une entrée `input`.
    ///
    /// Un signal audio peut moduler une entrée de contrôle (modulation à
    /// fréquence audio), mais un signal de contrôle n'est pas de l'audio.
    pub fn can_feed(self, input: SignalKind) -> bool {
        matches!(
            (self, input),
            (SignalKind::Audio, _) | (SignalKind::Control, SignalKind::Control)
        )
    }
}

/// Nature des valeurs qu'un port de contrôle donne ou attend. Elle ne limite
/// pas le câblage : elle se lit à la forme de la prise.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ValueKind {
    /// N'importe quelle valeur de sa plage ; le son en fait partie.
    Continuous,
    /// Des valeurs entières, ou un choix dans une liste.
    Discrete,
    /// Oui ou non : une case, un gate.
    Binary,
    /// Seul compte l'instant où elle arrive : un temps, un déclencheur.
    Pulse,
}

impl ValueKind {
    /// Toutes les natures, de la plus à la moins nuancée.
    pub const ALL: [ValueKind; 4] = [
        ValueKind::Continuous,
        ValueKind::Discrete,
        ValueKind::Binary,
        ValueKind::Pulse,
    ];

    /// Nom affiché.
    pub fn label(self) -> &'static str {
        match self {
            ValueKind::Continuous => "valeur continue",
            ValueKind::Discrete => "valeur entière ou choix",
            ValueKind::Binary => "oui ou non",
            ValueKind::Pulse => "impulsion",
        }
    }
}

/// Description d'un port d'entrée ou de sortie d'un module.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Port {
    /// Identifiant stable, utilisé dans le format de fichier.
    pub id: &'static str,
    /// Nom affiché.
    pub label: &'static str,
    pub kind: SignalKind,
    pub value: ValueKind,
}

/// Échelle d'un paramètre, pour l'affichage et les potentiomètres.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Scale {
    Linear,
    Logarithmic,
}

/// Description d'un paramètre d'un module.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Param {
    /// Identifiant stable, utilisé dans le format de fichier.
    pub id: &'static str,
    /// Nom affiché.
    pub label: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub unit: &'static str,
    pub scale: Scale,
    /// Pour un paramètre à choix : le nom de chaque valeur entière, à partir
    /// de `min`. Vide pour un paramètre continu.
    pub choices: &'static [&'static str],
    /// Le paramètre ne prend que des valeurs entières.
    pub integer: bool,
    /// Changer ce paramètre change la forme du graphe compilé (nombre de
    /// voix, par exemple) : il faut recompiler, pas seulement le régler.
    pub structural: bool,
}

impl Param {
    const fn continuous(
        id: &'static str,
        label: &'static str,
        min: f32,
        max: f32,
        default: f32,
        unit: &'static str,
        scale: Scale,
    ) -> Self {
        Self {
            id,
            label,
            min,
            max,
            default,
            unit,
            scale,
            choices: &[],
            integer: false,
            structural: false,
        }
    }

    /// Paramètre continu limité aux valeurs entières.
    const fn stepped(mut self) -> Self {
        self.integer = true;
        self
    }

    const fn structural(mut self) -> Self {
        self.structural = true;
        self
    }

    const fn choice(
        id: &'static str,
        label: &'static str,
        choices: &'static [&'static str],
        default: usize,
    ) -> Self {
        Self {
            id,
            label,
            min: 0.0,
            max: (choices.len() - 1) as f32,
            default: default as f32,
            unit: "",
            scale: Scale::Linear,
            choices,
            integer: true,
            structural: false,
        }
    }

    /// Nature des valeurs du paramètre.
    pub fn value_kind(&self) -> ValueKind {
        if self.choices == NO_YES {
            ValueKind::Binary
        } else if self.integer {
            ValueKind::Discrete
        } else {
            ValueKind::Continuous
        }
    }

    /// Ramène une valeur dans l'intervalle du paramètre (et sur un entier
    /// pour un paramètre à choix). Une valeur non finie donne le défaut.
    pub fn clamp(&self, value: f32) -> f32 {
        if !value.is_finite() {
            return self.default;
        }
        let value = value.clamp(self.min, self.max);
        if self.integer { value.round() } else { value }
    }

    /// Position de `value` dans l'intervalle du paramètre, de 0 à 1, selon
    /// son échelle : c'est la course d'un potentiomètre, ou d'une macro.
    pub fn normalize(&self, value: f32) -> f32 {
        let t = match self.scale {
            Scale::Linear => (value - self.min) / (self.max - self.min),
            Scale::Logarithmic => (value / self.min).ln() / (self.max / self.min).ln(),
        };
        t.clamp(0.0, 1.0)
    }

    /// Valeur du paramètre pour une position de 0 à 1 : l'inverse de
    /// [`Param::normalize`].
    pub fn denormalize(&self, t: f32) -> f32 {
        let t = if t.is_finite() {
            t.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let value = match self.scale {
            Scale::Linear => self.min + t * (self.max - self.min),
            Scale::Logarithmic => self.min * (self.max / self.min).powf(t),
        };
        self.clamp(value)
    }

    /// Indique si `value` tombe dans l'intervalle du paramètre, à un arrondi
    /// près. Hors de là, le réglage reste à sa limite.
    pub fn in_range(&self, value: f32) -> bool {
        let (below, above) = match self.scale {
            Scale::Linear => [(self.max - self.min) * 1e-3; 2].into(),
            Scale::Logarithmic => (self.min * 1e-2, self.max * 1e-2),
        };
        value >= self.min - below && value <= self.max + above
    }

    /// Comme [`Param::denormalize`], mais sans s'arrêter aux limites : une
    /// course de plus de 1 donne une valeur au-delà du maximum.
    pub fn extrapolate(&self, t: f32) -> f32 {
        match self.scale {
            Scale::Linear => self.min + t * (self.max - self.min),
            Scale::Logarithmic => self.min * (self.max / self.min).powf(t),
        }
    }

    /// Indique si `value` est une valeur acceptable telle quelle.
    pub fn accepts(&self, value: f32) -> bool {
        value.is_finite() && self.clamp(value) == value
    }
}

/// Début de l'identifiant d'une prise de paramètre, suivi de celui du
/// paramètre : `param:cutoff`. Un câble qui y arrive module le réglage.
pub const PARAM_PORT_PREFIX: &str = "param:";

/// Identifiant de la prise qui coupe un module ou un groupe quand elle reçoit
/// 1. Elle est la dernière de ses entrées.
pub const MUTE_PORT: &str = "mute";

/// Description de la prise [`MUTE_PORT`].
pub(crate) const MUTE: Port = Port {
    value: ValueKind::Binary,
    ..port(MUTE_PORT, "Couper", Control)
};

/// Choix d'un réglage qui ne dit que non ou oui.
const NO_YES: &[&str] = &["Non", "Oui"];

/// Formes d'onde communes à l'oscillateur et au LFO, dans l'ordre des
/// valeurs du paramètre `waveform`.
pub const WAVEFORMS: &[&str] = &["Sinus", "Scie", "Carré", "Triangle"];

/// Type de module.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModuleKind {
    /// Source des notes : clavier MIDI et clavier à l'écran.
    Keyboard,
    Oscillator,
    Filter,
    Envelope,
    Lfo,
    Vca,
    Output,
    /// Sortie générale à six canaux (5.1).
    SurroundOutput,
    Noise,
    /// Synthèse additive : une sinusoïde et ses cinq harmoniques suivantes.
    Harmonics,
    /// Bruit entre un passe-haut et un passe-bas qui suivent une hauteur.
    FilteredNoise,
    /// Boîte à rythmes jouée par un motif écrit en texte.
    Percussion,
    /// Batterie de General MIDI : chaque note y est une percussion.
    DrumKit,
    /// Instrument de General MIDI, joué par une banque d'échantillons.
    Instrument,
    /// Lecteur d'échantillon (fichier WAV), déclenché par un gate.
    Sampler,
    /// Oscillateur dont le timbre se déplace entre plusieurs formes d'onde.
    Wavetable,
    Chorus,
    Phaser,
    Compressor,
    Delay,
    Reverb,
    Distortion,
    Mixer,
    /// Place un signal entre la gauche et la droite.
    Pan,
    /// Place un signal autour de l'auditeur, sur les six canaux du 5.1.
    SurroundPan,
    /// Opérations entre deux signaux, avec gain et décalage.
    Math,
    /// Séquenceur à pas, calé sur le tempo de l'hôte.
    Sequencer,
    /// Mélodie dessinée sur une grille, jouée en boucle au tempo de l'hôte.
    PianoRoll,
    /// Joue un fichier son (WAV, MP3, Ogg, FLAC), calé sur le morceau.
    Soundtrack,
    /// Séquenceur écrit en texte, dans la mini-notation de Strudel.
    Pattern,
    /// Phrases du morceau : des suites de notes nommées, que les motifs
    /// appellent. Sans prise : il ne joue rien lui-même.
    Phrases,
    /// Module qui contient un patch.
    SubPatch,
    /// Ancien module « Entrées » d'un groupe : remplacé, à la lecture, par
    /// des connecteurs.
    SubInput,
    /// Ancien module « Sorties » d'un groupe : remplacé, à la lecture, par
    /// des connecteurs.
    SubOutput,
    /// Affiche la forme du signal qui lui arrive.
    Scope,
    /// Montre le niveau du son qui le traverse.
    Meter,
    /// Enregistre sur disque ce qui lui arrive, en direct ou hors ligne.
    Recorder,
    /// Le même, sur les six canaux du 5.1.
    SurroundRecorder,
    /// Son du micro (l'entrée audio de l'application autonome).
    Microphone,
    /// Un son, enregistré au micro ou ouvert dans un fichier : calé sur le
    /// morceau comme une « Bande son », ou joué en notes, à leur hauteur,
    /// dès qu'un câble arrive sur ses prises de notes.
    Sound,
    /// Notes, vélocité et molettes d'un clavier MIDI.
    MidiInput,
    /// Envoie des notes à un appareil MIDI, qui les joue avec ses sons.
    MidiOutput,
    /// Écoute un son et en tire des notes : hauteur, gate et vélocité, qu'une
    /// prise écrit en texte de Motif.
    Transcriber,
    /// Tempo du patch : il cadence séquenceurs et piano rolls, et bat les
    /// temps et les mesures.
    Tempo,
    /// Valeurs dans le temps, écrites comme un programme : pilote n'importe
    /// quel réglage.
    Curve,
    /// Commentaire écrit dans le patch. Sans prise ni effet.
    Text,
    /// Image affichée derrière les autres modules. Sans prise ni effet.
    Image,
}

use Scale::{Linear, Logarithmic};
use SignalKind::{Audio, Control};

const fn port(id: &'static str, label: &'static str, kind: SignalKind) -> Port {
    Port {
        id,
        label,
        kind,
        value: ValueKind::Continuous,
    }
}

/// Port « Gate » : ouvert tant que la note est tenue.
const fn gate() -> Port {
    Port {
        value: ValueKind::Binary,
        ..port("gate", "Gate", Control)
    }
}

/// Port dont seul compte l'instant où la valeur monte.
const fn pulse(id: &'static str, label: &'static str) -> Port {
    Port {
        value: ValueKind::Pulse,
        ..port(id, label, Control)
    }
}

/// Sorties du clavier, du séquenceur et du piano roll : la hauteur, en
/// octaves par rapport au do central, le gate, à 1 tant qu'une note est
/// tenue, et la force de la note, de 0 à 1.
const KEYBOARD_OUTPUTS: &[Port] = &[
    port("pitch", "Hauteur", Control),
    gate(),
    port("velocity", "Vélocité", Control),
];
/// Le Motif donne aussi la vélocité de chaque note, et trois réglages libres
/// de -1 à 1 (`:x`, `:y` et `:z` dans son texte).
const PATTERN_OUTPUTS: &[Port] = &[
    port("pitch", "Hauteur", Control),
    gate(),
    port("velocity", "Vélocité", Control),
    port("x", "X", Control),
    port("y", "Y", Control),
    port("z", "Z", Control),
    port("volume", "Volume", Control),
    port("pan", "Panoramique", Control),
];
/// Le Transcripteur donne la force de chaque note entendue.
const TRANSCRIBER_OUTPUTS: &[Port] = &[
    port("pitch", "Hauteur", Control),
    gate(),
    port("velocity", "Vélocité", Control),
];
/// L'entrée MIDI donne aussi la force de chaque note et la molette de
/// modulation ; celle de hauteur est comprise dans « Hauteur ».
const MIDI_INPUT_OUTPUTS: &[Port] = &[
    port("pitch", "Hauteur", Control),
    gate(),
    port("velocity", "Vélocité", Control),
    port("modulation", "Modulation", Control),
];
/// L'entrée « Vélocité » règle la hauteur du pic de chaque note ; sans
/// câble, il monte à 1.
const ENVELOPE_INPUTS: &[Port] = &[gate(), port("velocity", "Vélocité", Control)];
/// L'entrée « FM » module la phase : on y branche un autre oscillateur.
const OSCILLATOR_INPUTS: &[Port] = &[port("pitch", "Hauteur", Control), port("fm", "FM", Control)];
const PITCH_INPUT: &[Port] = &[port("pitch", "Hauteur", Control)];
const WAVETABLE_INPUTS: &[Port] = &[
    port("pitch", "Hauteur", Control),
    port("position", "Position", Control),
];
const COMPRESSOR_INPUTS: &[Port] = &[
    port("in", "Entrée", Audio),
    port("sidechain", "Détection", Audio),
];
const FILTER_INPUTS: &[Port] = &[
    port("in", "Entrée", Audio),
    port("cutoff", "Coupure", Control),
];
const VCA_INPUTS: &[Port] = &[port("in", "Entrée", Audio), port("cv", "Niveau", Control)];
const AUDIO_INPUT: &[Port] = &[port("in", "Entrée", Audio)];
/// Entrées de la sortie générale. Sans câble à droite, l'entrée gauche
/// alimente les deux canaux : un patch mono reste centré.
const OUTPUT_INPUTS: &[Port] = &[port("in", "Gauche", Audio), port("right", "Droite", Audio)];
/// Sorties d'un module stéréo. La première garde l'identifiant `out` : seule,
/// elle se câble comme une sortie mono.
const STEREO_OUTPUTS: &[Port] = &[port("out", "Gauche", Audio), port("right", "Droite", Audio)];
/// Canaux du 5.1, dans l'ordre des fichiers WAV et des cartes son.
const SURROUND_INPUTS: &[Port] = &[
    port("in", "Gauche", Audio),
    port("right", "Droite", Audio),
    port("center", "Centre", Audio),
    port("lfe", "Graves (LFE)", Audio),
    port("surround_left", "Arrière gauche", Audio),
    port("surround_right", "Arrière droite", Audio),
];
/// Les mêmes canaux, dans le même ordre, à la sortie du panoramique 5.1.
const SURROUND_OUTPUTS: &[Port] = &[
    port("out", "Gauche", Audio),
    port("right", "Droite", Audio),
    port("center", "Centre", Audio),
    port("lfe", "Graves (LFE)", Audio),
    port("surround_left", "Arrière gauche", Audio),
    port("surround_right", "Arrière droite", Audio),
];
/// L'entrée « Rotation » s'ajoute au réglage « Angle », et fait autant de
/// tours qu'on veut ; la prise du réglage, elle, s'arrête à ses bornes.
const SURROUND_PAN_INPUTS: &[Port] = &[
    port("in", "Entrée", Audio),
    port("angle", "Rotation", Control),
];
const SURROUND_PAN_PARAMS: &[Param] = &[
    Param::continuous("angle", "Angle", -180.0, 180.0, 0.0, "°", Linear),
    Param::continuous("spread", "Étendue", 0.0, 1.0, 0.0, "", Linear),
    Param::continuous("lfe", "Graves", 0.0, 1.0, 0.0, "", Linear),
];
const PAN_INPUTS: &[Port] = &[
    port("in", "Entrée", Audio),
    port("pan", "Position", Control),
];
const PAN_PARAMS: &[Param] = &[Param::continuous(
    "pan", "Position", -1.0, 1.0, 0.0, "", Linear,
)];
const AUDIO_OUTPUT: &[Port] = &[port("out", "Sortie", Audio)];
const CONTROL_OUTPUT: &[Port] = &[port("out", "Sortie", Control)];

/// Décalages d'octave du clavier, dans l'ordre des valeurs du paramètre.
pub const KEYBOARD_OCTAVES: &[&str] = &["-3", "-2", "-1", "0", "+1", "+2", "+3"];
/// Valeur du paramètre `octave` qui ne décale rien.
pub const KEYBOARD_OCTAVE_CENTER: f32 = 3.0;

/// Nombres de voix proposés par le clavier et le piano roll, dans l'ordre
/// des valeurs du paramètre `voices`.
pub const KEYBOARD_VOICES: &[usize] = &[1, 2, 4, 6, 8];
/// Nombre maximal de voix.
pub const MAX_VOICES: usize = 8;

const KEYBOARD_PARAMS: &[Param] = &[
    Param::choice("octave", "Octave", KEYBOARD_OCTAVES, 3),
    Param::choice("voices", "Voix", &["1", "2", "4", "6", "8"], 0).structural(),
    Param::choice("legato", "Legato", NO_YES, 0).structural(),
];
/// Canaux que peut écouter une entrée MIDI : tous, ou un seul.
const MIDI_LISTENED: &[&str] = &[
    "Tous", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
];
const MIDI_CHANNELS: &[&str] = &[
    "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
];
/// Les trois premiers réglages sont ceux du clavier. Huit voix d'office : on
/// y branche un vrai clavier, joué à deux mains.
const MIDI_INPUT_PARAMS: &[Param] = &[
    Param::choice("octave", "Octave", KEYBOARD_OCTAVES, 3),
    Param::choice("voices", "Voix", &["1", "2", "4", "6", "8"], 4).structural(),
    Param::choice("legato", "Legato", NO_YES, 0).structural(),
    Param::choice("channel", "Canal", MIDI_LISTENED, 0).structural(),
    Param::continuous("bend", "Molette", 0.0, 24.0, 2.0, "dt", Linear),
    Param::choice("follow", "Suivre l'instrument", NO_YES, 1).structural(),
];
/// Le premier réglage est celui du module « Instrument » : les deux partagent
/// le même menu.
const MIDI_OUTPUT_PARAMS: &[Param] = &[
    Param::choice("program", "Instrument", crate::INSTRUMENTS, 0).structural(),
    Param::choice("choose", "Son choisi", &["Dans Ear", "Sur l'appareil"], 0).structural(),
    Param::choice("channel", "Canal", MIDI_CHANNELS, 0).structural(),
    Param::continuous("level", "Niveau", 0.0, 2.0, 1.0, "", Linear),
    Param::choice("octave", "Octave", KEYBOARD_OCTAVES, 3),
];
const OSCILLATOR_PARAMS: &[Param] = &[
    Param::choice("waveform", "Forme", WAVEFORMS, 1),
    Param::continuous("tune", "Accord", -36.0, 36.0, 0.0, "dt", Linear),
    Param::continuous("fine", "Fin", -100.0, 100.0, 0.0, "ct", Linear),
    Param::continuous("fm", "Indice FM", 0.0, 12.0, 0.0, "", Linear),
];
/// Tables de l'oscillateur à table d'ondes, dans l'ordre des valeurs du
/// paramètre `table`.
pub const WAVETABLES: &[&str] = &["Analogique", "Harmoniques", "Formants", "Numérique"];
const WAVETABLE_PARAMS: &[Param] = &[
    Param::choice("table", "Table", WAVETABLES, 0),
    Param::continuous("position", "Position", 0.0, 1.0, 0.0, "", Linear),
    Param::continuous("tune", "Accord", -36.0, 36.0, 0.0, "dt", Linear),
    Param::continuous("fine", "Fin", -100.0, 100.0, 0.0, "ct", Linear),
];
const CHORUS_PARAMS: &[Param] = &[
    Param::continuous("rate", "Vitesse", 0.05, 5.0, 0.8, "Hz", Logarithmic),
    Param::continuous("depth", "Profondeur", 0.0, 1.0, 0.5, "", Linear),
    Param::continuous("mix", "Dosage", 0.0, 1.0, 0.5, "", Linear),
];
const PHASER_PARAMS: &[Param] = &[
    Param::continuous("rate", "Vitesse", 0.02, 5.0, 0.4, "Hz", Logarithmic),
    Param::continuous("depth", "Profondeur", 0.0, 1.0, 0.7, "", Linear),
    Param::continuous("feedback", "Résonance", 0.0, 0.9, 0.5, "", Linear),
    Param::continuous("mix", "Dosage", 0.0, 1.0, 0.5, "", Linear),
];
const COMPRESSOR_PARAMS: &[Param] = &[
    Param::continuous("threshold", "Seuil", -48.0, 0.0, -18.0, "dB", Linear),
    Param::continuous("ratio", "Taux", 1.0, 20.0, 4.0, "", Logarithmic),
    Param::continuous("attack", "Attaque", 0.001, 0.2, 0.01, "s", Logarithmic),
    Param::continuous("release", "Relâche", 0.01, 2.0, 0.2, "s", Logarithmic),
    Param::continuous("makeup", "Gain", 0.0, 24.0, 0.0, "dB", Linear),
];
const FILTER_PARAMS: &[Param] = &[
    Param::continuous(
        "cutoff",
        "Coupure",
        20.0,
        20_000.0,
        2_000.0,
        "Hz",
        Logarithmic,
    ),
    Param::continuous("resonance", "Résonance", 0.0, 1.0, 0.2, "", Linear),
    Param::continuous("mod_amount", "Modulation", -5.0, 5.0, 2.0, "oct", Linear),
];
const ENVELOPE_PARAMS: &[Param] = &[
    Param::continuous("attack", "Attaque", 0.001, 5.0, 0.01, "s", Logarithmic),
    Param::continuous("decay", "Déclin", 0.001, 5.0, 0.2, "s", Logarithmic),
    Param::continuous("sustain", "Maintien", 0.0, 1.0, 0.7, "", Linear),
    Param::continuous("release", "Relâche", 0.001, 10.0, 0.3, "s", Logarithmic),
];
const LFO_PARAMS: &[Param] = &[
    Param::choice("waveform", "Forme", WAVEFORMS, 0),
    Param::continuous("rate", "Vitesse", 0.01, 50.0, 2.0, "Hz", Logarithmic),
    Param::continuous("depth", "Amplitude", 0.0, 1.0, 1.0, "", Linear),
];
const VCA_PARAMS: &[Param] = &[Param::continuous(
    "gain", "Niveau", 0.0, 2.0, 1.0, "", Linear,
)];
const OUTPUT_PARAMS: &[Param] = &[Param::continuous(
    "volume", "Volume", 0.0, 1.0, 0.5, "", Linear,
)];

/// Partout, les prises d'une note viennent dans le même ordre, en entrée
/// comme en sortie : hauteur, gate, vélocité. Les câbles ne se croisent pas.
const SAMPLER_INPUTS: &[Port] = &[port("pitch", "Hauteur", Control), gate()];
const INSTRUMENT_INPUTS: &[Port] = &[
    port("pitch", "Hauteur", Control),
    gate(),
    port("velocity", "Vélocité", Control),
];
/// Entrées et niveaux d'un mixeur : une entrée et son niveau par numéro,
/// puis le niveau général. L'éditeur n'en montre que ce qui sert (voir
/// `Patch::mixer_face`).
macro_rules! mixer_slots {
    ($($n:literal)*) => {
        const MIXER_INPUTS: &[Port] = &[
            $(port(concat!("in", $n), concat!("Entrée ", $n), Audio),)*
        ];
        const MIXER_PARAMS: &[Param] = &[
            $(Param::continuous(
                concat!("level", $n),
                concat!("Niveau ", $n),
                0.0,
                1.0,
                1.0,
                "",
                Linear,
            ),)*
            Param::continuous("master", "Master", 0.0, 2.0, 1.0, "", Linear),
        ];
    };
}
mixer_slots!(1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32);
/// Nombre d'entrées qu'un mixeur peut recevoir.
pub const MIXER_SLOTS: usize = MIXER_INPUTS.len();
/// Les entrées de contrôle acceptent aussi l'audio : le module sert aux deux.
const MATH_INPUTS: &[Port] = &[port("a", "A", Control), port("b", "B", Control)];

const NOISE_PARAMS: &[Param] = &[Param::continuous(
    "level", "Niveau", 0.0, 1.0, 1.0, "", Linear,
)];
const SAMPLER_PARAMS: &[Param] = &[
    Param::continuous("level", "Niveau", 0.0, 1.0, 1.0, "", Linear),
    Param::choice("loop", "Boucle", NO_YES, 0),
];
const DELAY_PARAMS: &[Param] = &[
    Param::continuous("time", "Temps", 0.01, 2.0, 0.3, "s", Logarithmic),
    Param::continuous("feedback", "Répétitions", 0.0, 0.95, 0.4, "", Linear),
    Param::continuous("mix", "Dosage", 0.0, 1.0, 0.35, "", Linear),
];
const REVERB_PARAMS: &[Param] = &[
    Param::continuous("size", "Taille", 0.0, 1.0, 0.6, "", Linear),
    Param::continuous("damping", "Amorti", 0.0, 1.0, 0.4, "", Linear),
    Param::continuous("mix", "Dosage", 0.0, 1.0, 0.3, "", Linear),
];
const DISTORTION_PARAMS: &[Param] = &[
    Param::continuous("drive", "Gain", 1.0, 50.0, 4.0, "", Logarithmic),
    Param::continuous("level", "Niveau", 0.0, 1.0, 0.7, "", Linear),
];
/// Opérations du module « Maths », dans l'ordre des valeurs du paramètre.
pub const MATH_OPERATIONS: &[&str] = &["A + B", "A − B", "A × B", "Minimum", "Maximum"];
const MATH_PARAMS: &[Param] = &[
    Param::choice("op", "Opération", MATH_OPERATIONS, 0),
    Param::continuous("scale", "Gain", -4.0, 4.0, 1.0, "", Linear),
    Param::continuous("offset", "Décalage", -1.0, 1.0, 0.0, "", Linear),
];

/// Nombre de pas du séquenceur.
pub const SEQUENCER_STEPS: usize = 8;
/// Durées de pas proposées, dans l'ordre des valeurs du paramètre `rate`,
/// avec le nombre de pas par noire.
pub const SEQUENCER_RATES: &[(&str, f64)] =
    &[("1/4", 1.0), ("1/8", 2.0), ("1/16", 4.0), ("1/32", 8.0)];
/// Rang du premier paramètre de hauteur (`pitch1`) ; les paramètres
/// d'activation (`on1`…) suivent les huit hauteurs.
pub const SEQUENCER_FIRST_STEP_PARAM: usize = 3;

const SEQUENCER_PARAMS: &[Param] = &[
    Param::choice("rate", "Pas", &["1/4", "1/8", "1/16", "1/32"], 2),
    Param::continuous("steps", "Longueur", 1.0, 8.0, 8.0, "", Linear).stepped(),
    Param::continuous("gate", "Durée", 0.05, 1.0, 0.5, "", Linear),
    Param::continuous("pitch1", "Note 1", -24.0, 24.0, 0.0, "dt", Linear).stepped(),
    Param::continuous("pitch2", "Note 2", -24.0, 24.0, 0.0, "dt", Linear).stepped(),
    Param::continuous("pitch3", "Note 3", -24.0, 24.0, 7.0, "dt", Linear).stepped(),
    Param::continuous("pitch4", "Note 4", -24.0, 24.0, 0.0, "dt", Linear).stepped(),
    Param::continuous("pitch5", "Note 5", -24.0, 24.0, 12.0, "dt", Linear).stepped(),
    Param::continuous("pitch6", "Note 6", -24.0, 24.0, 0.0, "dt", Linear).stepped(),
    Param::continuous("pitch7", "Note 7", -24.0, 24.0, 7.0, "dt", Linear).stepped(),
    Param::continuous("pitch8", "Note 8", -24.0, 24.0, 3.0, "dt", Linear).stepped(),
    Param::choice("on1", "Pas 1", NO_YES, 1),
    Param::choice("on2", "Pas 2", NO_YES, 1),
    Param::choice("on3", "Pas 3", NO_YES, 1),
    Param::choice("on4", "Pas 4", NO_YES, 1),
    Param::choice("on5", "Pas 5", NO_YES, 1),
    Param::choice("on6", "Pas 6", NO_YES, 1),
    Param::choice("on7", "Pas 7", NO_YES, 1),
    Param::choice("on8", "Pas 8", NO_YES, 1),
    Param::choice(
        "chord",
        "Accord",
        &["Aucun", "Octave", "Quinte", "Majeur", "Mineur", "Septième"],
        0,
    )
    .structural(),
    Param::continuous("velocity", "Vélocité", 0.0, 1.0, 0.8, "", Linear),
    Param::choice("accent", "Accent", SEQUENCER_ACCENTS, 0),
    CUED,
    START,
    CUE_GRAIN,
];
/// Pas accentués du séquenceur, dans l'ordre des valeurs du paramètre
/// `accent` : ils jouent à pleine force, les autres à la vélocité réglée.
pub const SEQUENCER_ACCENTS: &[&str] = &["Aucun", "Pas 1", "1 pas sur 2", "1 pas sur 4"];
/// Accords du séquenceur, dans l'ordre des valeurs du paramètre `chord` :
/// les intervalles, en demi-tons, joués au-dessus de la note de chaque pas.
/// Chaque note de l'accord occupe une voix.
pub const SEQUENCER_CHORDS: &[&[f32]] = &[
    &[0.0],
    &[0.0, 12.0],
    &[0.0, 7.0],
    &[0.0, 4.0, 7.0],
    &[0.0, 3.0, 7.0],
    &[0.0, 4.0, 7.0, 10.0],
];

/// Longueurs de boucle du piano roll, en mesures du morceau, dans
/// l'ordre des valeurs du paramètre `bars`.
pub const PIANO_ROLL_BARS: &[usize] = &[1, 2, 4];
/// `voices` : nombre de notes que le piano roll peut tenir à la fois, pris
/// dans [`KEYBOARD_VOICES`].
const PIANO_ROLL_PARAMS: &[Param] = &[
    Param::choice("bars", "Mesures", &["1", "2", "4"], 0),
    Param::choice("voices", "Voix", &["1", "2", "4", "6", "8"], 2).structural(),
    CUED,
    START,
    CUE_GRAIN,
];

/// Ports des modules « Entrées » et « Sorties » des anciens groupes, avant
/// les connecteurs : ils ne servent plus qu'à relire les anciens fichiers,
/// où ces modules sont aussitôt remplacés par des connecteurs.
const BOUNDARY_INPUTS: &[Port] = &[
    port("in1", "Entrée 1", Control),
    port("in2", "Entrée 2", Control),
    port("in3", "Entrée 3", Control),
    port("in4", "Entrée 4", Control),
];
const BOUNDARY_OUTPUTS: &[Port] = &[
    port("out1", "Sortie 1", Audio),
    port("out2", "Sortie 2", Audio),
    port("out3", "Sortie 3", Audio),
    port("out4", "Sortie 4", Audio),
];

/// L'oscilloscope accepte tout signal, audio ou contrôle.
const SCOPE_INPUTS: &[Port] = &[port("in", "Entrée", Control)];
/// Nombre d'échantillons représentés par un point de la trace, dans l'ordre
/// des valeurs du paramètre `time`.
pub const SCOPE_DECIMATIONS: &[usize] = &[1, 4, 16, 64];
const SCOPE_PARAMS: &[Param] = &[Param::choice(
    "time",
    "Fenêtre",
    &["Courte", "Moyenne", "Longue", "Très longue"],
    1,
)];

/// Sorties du module « Tempo » : une impulsion à chaque temps, et une au
/// premier temps de chaque mesure du morceau.
const TEMPO_OUTPUTS: &[Port] = &[
    pulse("beat", "Temps"),
    pulse("bar", "Mesure"),
    port("position", "Position", Control),
];
/// Entrée « Horloge » du séquenceur et du piano roll : la sortie « Position »
/// d'un module « Tempo », qui les cadence à la place du tempo du patch.
const CLOCK_INPUTS: &[Port] = &[port("clock", "Horloge", Control)];
/// L'enregistreur prend ce qui lui arrive ; son « Horloge », facultative,
/// cadence ce qu'il rejoue.
const RECORDER_INPUTS: &[Port] = &[
    port("in", "Gauche", Audio),
    port("right", "Droite", Audio),
    port("clock", "Horloge", Control),
];
/// Le Transcripteur écoute un son ; son « Horloge », facultative, donne le
/// temps sur lequel se cale ce qu'il enregistre.
const TRANSCRIBER_INPUTS: &[Port] = &[
    port("in", "Entrée", Audio),
    port("clock", "Horloge", Control),
];
/// La sortie « Position » compte les temps depuis le début de la lecture et
/// repart de zéro tous les `CLOCK_WRAP` temps (64 mesures), pour garder sa
/// précision.
pub const CLOCK_WRAP: f32 = 256.0;
/// Plage du tempo, en battements par minute.
pub const TEMPO_RANGE: (f32, f32) = (20.0, 300.0);
const TEMPO_PARAMS: &[Param] = &[
    Param::continuous(
        "bpm",
        "Tempo",
        TEMPO_RANGE.0,
        TEMPO_RANGE.1,
        120.0,
        "bpm",
        Linear,
    ),
    // Fin du programme : il recommence, ou garde son dernier tempo.
    Param::choice("loop", "Boucle", NO_YES, 1),
];

/// Plus grande valeur, en valeur absolue, d'un programme de courbe.
pub const CURVE_LIMIT: f32 = 1.0e6;
/// Entrée de la courbe : un front montant la fait repartir du début.
const CURVE_INPUTS: &[Port] = &[pulse("trigger", "Déclencheur")];
const CURVE_PARAMS: &[Param] = &[Param::choice("loop", "Boucle", NO_YES, 1)];

/// Réglages du module « Motif » : la part de chaque note pendant laquelle
/// le gate reste ouvert, une transposition, et la graine du hasard (une
/// autre valeur, un autre tirage).
const PATTERN_PARAMS: &[Param] = &[
    Param::continuous("gate", "Durée", 0.05, 1.0, 1.0, "", Linear),
    Param::continuous("transpose", "Transposition", -24.0, 24.0, 0.0, "dt", Linear).stepped(),
    Param::continuous("seed", "Hasard", 0.0, 999.0, 0.0, "", Linear)
        .stepped()
        .structural(),
    Param::continuous("human", "Humain", 0.0, 1.0, 0.0, "", Linear).structural(),
    CUED,
    START,
    CUE_GRAIN,
];
/// Le module ne joue que sur un départ (voir [`crate::Cues`]) ; et ce
/// départ, donné tant que le réglage est à « Oui ».
const CUED: Param = Param::choice("cued", "Attend le départ", NO_YES, 0).structural();
const START: Param = Param::choice("start", "Départ", NO_YES, 0);
/// Divisions où un départ prend effet, dans l'ordre des valeurs du réglage
/// `grain` : en temps, sauf la dernière, la mesure.
pub const CUE_GRAINS: &[&str] = &[
    "1/4 temps",
    "1/2 temps",
    "Temps",
    "2 temps",
    "4 temps",
    "Mesure",
];
/// Longueur de ces divisions, en temps ; `None` : la mesure.
pub const CUE_GRAIN_BEATS: [Option<f64>; 6] =
    [Some(0.25), Some(0.5), Some(1.0), Some(2.0), Some(4.0), None];
const CUE_GRAIN: Param = Param::choice("grain", "Granularité", CUE_GRAINS, 5).structural();

/// Plus longue partie d'un fichier que joue une « Bande son », en secondes.
pub const SOUNDTRACK_SECONDS: f32 = 1800.0;
/// Plus long silence qu'une « Bande son » laisse avant le son, en secondes :
/// une mesure au tempo le plus lent, et de la marge.
pub const SOUNDTRACK_LEAD: f32 = 60.0;
/// Réglages de la « Bande son ». « Début » : où le son commence dans le
/// fichier ; négatif, le silence laissé avant lui. « Durée » : ce qui est
/// joué du fichier (0 : jusqu'à sa fin). Les fondus sont en secondes.
const SOUNDTRACK_PARAMS: &[Param] = &[
    Param::continuous("level", "Niveau", 0.0, 2.0, 1.0, "", Linear),
    SOUND_OFFSET,
    SOUND_LENGTH,
    SOUND_FADE_IN,
    SOUND_FADE_OUT,
    SOUND_LOOP,
    CUED,
    START,
    SOUND_SPEED,
    CUE_GRAIN,
];
const SOUND_OFFSET: Param = Param::continuous(
    "offset",
    "Début",
    -SOUNDTRACK_LEAD,
    SOUNDTRACK_SECONDS,
    0.0,
    "s",
    Linear,
)
.structural();
const SOUND_LENGTH: Param =
    Param::continuous("length", "Durée", 0.0, SOUNDTRACK_SECONDS, 0.0, "s", Linear).structural();
const SOUND_FADE_IN: Param =
    Param::continuous("fade_in", "Fondu d'entrée", 0.0, 60.0, 0.0, "s", Linear).structural();
const SOUND_FADE_OUT: Param =
    Param::continuous("fade_out", "Fondu de sortie", 0.0, 60.0, 0.0, "s", Linear).structural();
const SOUND_LOOP: Param = Param::choice("loop", "Boucle", NO_YES, 0).structural();
/// Vitesse de lecture : le son dure moins ou plus longtemps, à la même
/// hauteur. Elle a sa prise : un câble la fait varier pendant que le son
/// joue.
const SOUND_SPEED: Param = Param::continuous("speed", "Vitesse", 0.25, 4.0, 1.0, "×", Logarithmic);

/// Nombre de sinusoïdes du module « Harmoniques », fondamentale comprise.
/// Leurs niveaux sont ses premiers réglages.
pub const HARMONICS: usize = 6;
const HARMONICS_PARAMS: &[Param] = &[
    Param::continuous("level1", "Fondam.", 0.0, 1.0, 1.0, "", Linear),
    Param::continuous("level2", "Harm. 2", 0.0, 1.0, 0.5, "", Linear),
    Param::continuous("level3", "Harm. 3", 0.0, 1.0, 0.35, "", Linear),
    Param::continuous("level4", "Harm. 4", 0.0, 1.0, 0.25, "", Linear),
    Param::continuous("level5", "Harm. 5", 0.0, 1.0, 0.2, "", Linear),
    Param::continuous("level6", "Harm. 6", 0.0, 1.0, 0.15, "", Linear),
    Param::continuous("tune", "Accord", -36.0, 36.0, 0.0, "dt", Linear),
    Param::continuous("fine", "Fin", -100.0, 100.0, 0.0, "ct", Linear),
];

/// Réglages du bruit filtré : deux bandes de bruit centrées sur la note
/// reçue (ou le do central sans câble), chacune avec son écart et son niveau.
/// L'écart est en pourcentage de la note, de part et d'autre : à 100 %, la
/// bande va d'une octave en dessous à une octave au-dessus.
#[rustfmt::skip]
const FILTERED_NOISE_PARAMS: &[Param] = &[
    Param::continuous("width", "Écart", 0.2, 1_000.0, 0.3, "%", Logarithmic),
    Param::continuous("level", "Niveau", 0.0, 4.0, 1.0, "", Linear),
    Param::continuous("width2", "Écart 2", 0.2, 1_000.0, 30.0, "%", Logarithmic),
    Param::continuous("level2", "Niveau 2", 0.0, 4.0, 0.3, "", Linear),
    Param::continuous("tracking", "Suivi", 0.0, 1.0, 1.0, "", Linear),
];

/// Réglages des percussions : la boîte à rythmes imitée, puis un accord et
/// une résonance pour toutes, et la graine du hasard.
const PERCUSSION_PARAMS: &[Param] = &[
    Param::choice("kit", "Boîte", crate::DRUM_KITS, 0),
    Param::continuous("level", "Niveau", 0.0, 1.0, 0.8, "", Linear),
    Param::continuous("tune", "Accord", -12.0, 12.0, 0.0, "dt", Linear),
    Param::continuous("decay", "Résonance", 0.2, 4.0, 1.0, "×", Logarithmic),
    Param::continuous("seed", "Hasard", 0.0, 999.0, 0.0, "", Linear)
        .stepped()
        .structural(),
    Param::continuous("human", "Humain", 0.0, 1.0, 0.0, "", Linear).structural(),
    CUED,
    START,
    CUE_GRAIN,
];

/// Réglages de l'instrument. En changer demande de charger ses sons : le
/// patch est recompilé.
const DRUM_KIT_PARAMS: &[Param] = &[
    Param::choice("kit", "Batterie", crate::MIDI_KITS, 0).structural(),
    Param::continuous("level", "Niveau", 0.0, 2.0, 1.0, "", Linear),
    Param::continuous("tune", "Accord", -24.0, 24.0, 0.0, "dt", Linear),
];
/// Ce qui joue une phrase qu'on écoute seule (voir
/// [`crate::Patch::audition`]), et si elle tourne en boucle : rien de cela ne
/// change le son du morceau.
const PHRASES_PARAMS: &[Param] = &[
    Param::choice("program", "Instrument", crate::PHRASE_SOUNDS, 0).structural(),
    Param::choice("loop", "Boucle", NO_YES, 1).structural(),
];
const INSTRUMENT_PARAMS: &[Param] = &[
    Param::choice("program", "Instrument", crate::INSTRUMENTS, 0).structural(),
    Param::continuous("level", "Niveau", 0.0, 2.0, 1.0, "", Linear),
    Param::continuous("tune", "Accord", -24.0, 24.0, 0.0, "dt", Linear),
    Param::continuous("release", "Relâchement", 0.1, 10.0, 1.0, "×", Logarithmic),
];

/// Gain appliqué au son du micro.
/// Réglages du micro : son gain, puis ceux d'une « Bande son », pour la prise
/// qu'il a enregistrée (voir [`ModuleKind::plays_sound`]), dans le même
/// ordre.
const MICROPHONE_PARAMS: &[Param] = &[
    Param::continuous("gain", "Gain", 0.0, 4.0, 1.0, "", Linear),
    SOUND_OFFSET,
    SOUND_LENGTH,
    SOUND_FADE_IN,
    SOUND_FADE_OUT,
    SOUND_LOOP,
    CUED,
    START,
    SOUND_SPEED,
    CUE_GRAIN,
];
/// Prises du module « Son » : son horloge, puis les notes qui le jouent.
/// Sans câble sur ces trois dernières, il est calé sur le morceau.
const SOUND_INPUTS: &[Port] = &[
    port("clock", "Horloge", Control),
    port("pitch", "Hauteur", Control),
    gate(),
    port("velocity", "Vélocité", Control),
];
/// Prises de notes du module « Son » (voir [`crate::Patch::sound_follows_notes`]).
pub const SOUND_NOTE_PORTS: [&str; 3] = ["pitch", "gate", "velocity"];
/// Note que donne le son tel qu'il est dans son fichier, d'office : le do
/// central.
pub const SOUND_ROOT: f32 = 60.0;
/// Réglages du module « Son » : ceux d'une « Bande son », dans le même
/// ordre ; puis la note que donne le son tel quel et son accord fin, qui
/// calent sa hauteur quand des notes le jouent ; puis l'écoute du micro, et
/// si une note plus aiguë ou plus grave lui garde sa durée.
const SOUND_PARAMS: &[Param] = &[
    Param::continuous("level", "Gain", 0.0, 4.0, 1.0, "", Linear),
    SOUND_OFFSET,
    SOUND_LENGTH,
    SOUND_FADE_IN,
    SOUND_FADE_OUT,
    SOUND_LOOP,
    CUED,
    START,
    SOUND_SPEED,
    CUE_GRAIN,
    Param::continuous("root", "Note du son", 0.0, 127.0, SOUND_ROOT, "", Linear)
        .stepped()
        .structural(),
    Param::continuous("fine", "Accord fin", -1.0, 1.0, 0.0, "dt", Linear),
    Param::choice("listen", "Micro", NO_YES, 0).structural(),
    Param::choice("keep", "Garde la durée", NO_YES, 0).structural(),
];
/// Réglages du transcripteur : le niveau sous lequel il n'entend rien, et le
/// temps qu'une hauteur doit tenir pour devenir une note.
const TRANSCRIBER_PARAMS: &[Param] = &[
    Param::continuous("threshold", "Seuil", -70.0, -10.0, -45.0, "dB", Linear),
    Param::continuous("hold", "Tenue", 0.02, 0.5, 0.06, "s", Logarithmic),
];

/// Durée d'un rendu hors ligne de l'enregistreur 5.1, en secondes.
const SURROUND_RECORDER_PARAMS: &[Param] =
    &[Param::continuous("length", "Durée", 1.0, 600.0, 30.0, "s", Logarithmic).stepped()];
/// Réglages de l'enregistreur : ceux d'une « Bande son », pour rejouer ce
/// qu'il a enregistré, dans le même ordre ; puis la durée d'un rendu hors
/// ligne, en secondes.
const RECORDER_PARAMS: &[Param] = &[
    Param::continuous("level", "Niveau", 0.0, 2.0, 1.0, "", Linear),
    SOUND_OFFSET,
    SOUND_LENGTH,
    SOUND_FADE_IN,
    SOUND_FADE_OUT,
    SOUND_LOOP,
    CUED,
    START,
    SOUND_SPEED,
    CUE_GRAIN,
    Param::continuous(
        "render",
        "Durée du rendu",
        1.0,
        600.0,
        30.0,
        "s",
        Logarithmic,
    )
    .stepped(),
];

impl ModuleKind {
    /// Plage des valeurs du programme d'un module qui en a un.
    pub fn program_range(self) -> Option<std::ops::Range<f32>> {
        match self {
            ModuleKind::Tempo => Some(TEMPO_RANGE.0..TEMPO_RANGE.1),
            ModuleKind::Curve => Some(-CURVE_LIMIT..CURVE_LIMIT),
            _ => None,
        }
    }

    /// Le module a un programme écrit en texte : des valeurs dans le temps
    /// (voir [`ModuleKind::program_range`]) ou un motif de notes.
    pub fn has_program(self) -> bool {
        self.plays_pattern() || self.program_range().is_some() || self == ModuleKind::Phrases
    }

    /// Le programme du module est un motif en mini-notation : de notes ou de
    /// percussions.
    pub fn plays_pattern(self) -> bool {
        matches!(self, ModuleKind::Pattern | ModuleKind::Percussion)
    }

    /// Le module peut attendre son départ pour jouer (voir [`crate::Cues`]).
    pub fn takes_cues(self) -> bool {
        self.params().iter().any(|param| param.id == "cued")
    }

    /// Tous les modules, dans l'ordre du menu d'ajout.
    pub const ALL: [ModuleKind; 44] = [
        ModuleKind::Tempo,
        ModuleKind::Keyboard,
        ModuleKind::MidiInput,
        ModuleKind::Sequencer,
        ModuleKind::PianoRoll,
        ModuleKind::Pattern,
        ModuleKind::Phrases,
        ModuleKind::Transcriber,
        ModuleKind::Oscillator,
        ModuleKind::Wavetable,
        ModuleKind::Harmonics,
        ModuleKind::Noise,
        ModuleKind::FilteredNoise,
        ModuleKind::Percussion,
        ModuleKind::DrumKit,
        ModuleKind::Instrument,
        ModuleKind::Sampler,
        ModuleKind::Soundtrack,
        ModuleKind::Microphone,
        ModuleKind::Sound,
        ModuleKind::Filter,
        ModuleKind::Envelope,
        ModuleKind::Lfo,
        ModuleKind::Curve,
        ModuleKind::Vca,
        ModuleKind::Mixer,
        ModuleKind::Pan,
        ModuleKind::SurroundPan,
        ModuleKind::Math,
        ModuleKind::Distortion,
        ModuleKind::Compressor,
        ModuleKind::Chorus,
        ModuleKind::Phaser,
        ModuleKind::Delay,
        ModuleKind::Reverb,
        ModuleKind::Scope,
        ModuleKind::Meter,
        ModuleKind::Recorder,
        ModuleKind::SurroundRecorder,
        ModuleKind::Output,
        ModuleKind::SurroundOutput,
        ModuleKind::MidiOutput,
        ModuleKind::Text,
        ModuleKind::Image,
    ];

    /// Tous les types de module, y compris ceux des sous-patchs.
    pub const EVERY: [ModuleKind; 47] = [
        ModuleKind::Tempo,
        ModuleKind::Keyboard,
        ModuleKind::MidiInput,
        ModuleKind::Sequencer,
        ModuleKind::PianoRoll,
        ModuleKind::Pattern,
        ModuleKind::Phrases,
        ModuleKind::Transcriber,
        ModuleKind::Oscillator,
        ModuleKind::Wavetable,
        ModuleKind::Harmonics,
        ModuleKind::Noise,
        ModuleKind::FilteredNoise,
        ModuleKind::Percussion,
        ModuleKind::DrumKit,
        ModuleKind::Instrument,
        ModuleKind::Sampler,
        ModuleKind::Soundtrack,
        ModuleKind::Microphone,
        ModuleKind::Sound,
        ModuleKind::Filter,
        ModuleKind::Envelope,
        ModuleKind::Lfo,
        ModuleKind::Curve,
        ModuleKind::Vca,
        ModuleKind::Mixer,
        ModuleKind::Pan,
        ModuleKind::SurroundPan,
        ModuleKind::Math,
        ModuleKind::Distortion,
        ModuleKind::Compressor,
        ModuleKind::Chorus,
        ModuleKind::Phaser,
        ModuleKind::Delay,
        ModuleKind::Reverb,
        ModuleKind::Scope,
        ModuleKind::Meter,
        ModuleKind::Recorder,
        ModuleKind::SurroundRecorder,
        ModuleKind::Output,
        ModuleKind::SurroundOutput,
        ModuleKind::MidiOutput,
        ModuleKind::SubPatch,
        ModuleKind::SubInput,
        ModuleKind::SubOutput,
        ModuleKind::Text,
        ModuleKind::Image,
    ];

    /// Identifiant stable du type, celui du format de fichier et des scripts.
    pub fn id(self) -> &'static str {
        match self {
            ModuleKind::Keyboard => "keyboard",
            ModuleKind::Oscillator => "oscillator",
            ModuleKind::Filter => "filter",
            ModuleKind::Envelope => "envelope",
            ModuleKind::Lfo => "lfo",
            ModuleKind::Vca => "vca",
            ModuleKind::Output => "output",
            ModuleKind::SurroundOutput => "surround_output",
            ModuleKind::Noise => "noise",
            ModuleKind::Harmonics => "harmonics",
            ModuleKind::FilteredNoise => "filtered_noise",
            ModuleKind::Percussion => "percussion",
            ModuleKind::DrumKit => "drum_kit",
            ModuleKind::Instrument => "instrument",
            ModuleKind::Sampler => "sampler",
            ModuleKind::Soundtrack => "soundtrack",
            ModuleKind::Wavetable => "wavetable",
            ModuleKind::Chorus => "chorus",
            ModuleKind::Phaser => "phaser",
            ModuleKind::Compressor => "compressor",
            ModuleKind::Delay => "delay",
            ModuleKind::Reverb => "reverb",
            ModuleKind::Distortion => "distortion",
            ModuleKind::Mixer => "mixer",
            ModuleKind::Pan => "pan",
            ModuleKind::SurroundPan => "surround_pan",
            ModuleKind::Math => "math",
            ModuleKind::Sequencer => "sequencer",
            ModuleKind::PianoRoll => "piano_roll",
            ModuleKind::Pattern => "pattern",
            ModuleKind::Phrases => "phrases",
            ModuleKind::SubPatch => "sub_patch",
            ModuleKind::SubInput => "sub_input",
            ModuleKind::SubOutput => "sub_output",
            ModuleKind::Scope => "scope",
            ModuleKind::Meter => "meter",
            ModuleKind::Recorder => "recorder",
            ModuleKind::SurroundRecorder => "surround_recorder",
            ModuleKind::Microphone => "microphone",
            ModuleKind::Sound => "sound",
            ModuleKind::MidiInput => "midi_input",
            ModuleKind::MidiOutput => "midi_output",
            ModuleKind::Transcriber => "transcriber",
            ModuleKind::Tempo => "tempo",
            ModuleKind::Curve => "curve",
            ModuleKind::Text => "text",
            ModuleKind::Image => "image",
        }
    }

    /// Famille du module dans le menu d'ajout ; `None` pour les groupes et
    /// leurs anciennes frontières.
    pub fn category(self) -> Option<ModuleCategory> {
        Some(match self {
            ModuleKind::Microphone | ModuleKind::Keyboard | ModuleKind::MidiInput => {
                ModuleCategory::Input
            }
            ModuleKind::Tempo
            | ModuleKind::Sequencer
            | ModuleKind::PianoRoll
            | ModuleKind::Pattern
            | ModuleKind::Phrases
            | ModuleKind::Transcriber => ModuleCategory::Notes,
            ModuleKind::Oscillator
            | ModuleKind::Wavetable
            | ModuleKind::Harmonics
            | ModuleKind::FilteredNoise
            | ModuleKind::Noise
            | ModuleKind::Percussion
            | ModuleKind::DrumKit
            | ModuleKind::Instrument
            | ModuleKind::Sampler
            | ModuleKind::Sound
            | ModuleKind::Soundtrack => ModuleCategory::Sound,
            ModuleKind::Envelope | ModuleKind::Lfo | ModuleKind::Curve => {
                ModuleCategory::Modulation
            }
            ModuleKind::Filter
            | ModuleKind::Vca
            | ModuleKind::Mixer
            | ModuleKind::Pan
            | ModuleKind::SurroundPan
            | ModuleKind::Math
            | ModuleKind::Distortion
            | ModuleKind::Compressor
            | ModuleKind::Chorus
            | ModuleKind::Phaser
            | ModuleKind::Delay
            | ModuleKind::Reverb => ModuleCategory::Processing,
            ModuleKind::Scope
            | ModuleKind::Meter
            | ModuleKind::Recorder
            | ModuleKind::SurroundRecorder
            | ModuleKind::Output
            | ModuleKind::SurroundOutput
            | ModuleKind::MidiOutput => ModuleCategory::Output,
            ModuleKind::Text | ModuleKind::Image => ModuleCategory::Annotation,
            ModuleKind::SubPatch | ModuleKind::SubInput | ModuleKind::SubOutput => return None,
        })
    }

    /// Type désigné par un identifiant.
    pub fn from_id(id: &str) -> Option<ModuleKind> {
        Self::EVERY.into_iter().find(|kind| kind.id() == id)
    }

    /// Nom affiché.
    pub fn label(self) -> &'static str {
        match self {
            ModuleKind::Keyboard => "Clavier",
            ModuleKind::Oscillator => "Oscillateur",
            ModuleKind::Filter => "Filtre",
            ModuleKind::Envelope => "Enveloppe",
            ModuleKind::Lfo => "LFO",
            ModuleKind::Vca => "VCA",
            ModuleKind::Output => "Sortie",
            ModuleKind::SurroundOutput => "Sortie 5.1",
            ModuleKind::Noise => "Bruit",
            ModuleKind::Harmonics => "Harmoniques",
            ModuleKind::FilteredNoise => "Bruit filtré",
            ModuleKind::Percussion => "Percussions",
            ModuleKind::DrumKit => "Batterie MIDI",
            ModuleKind::Instrument => "Instrument",
            ModuleKind::Sampler => "Échantillonneur",
            ModuleKind::Soundtrack => "Bande son",
            ModuleKind::Wavetable => "Table d'ondes",
            ModuleKind::Chorus => "Chorus",
            ModuleKind::Phaser => "Phaser",
            ModuleKind::Compressor => "Compresseur",
            ModuleKind::Delay => "Délai",
            ModuleKind::Reverb => "Réverbe",
            ModuleKind::Distortion => "Distorsion",
            ModuleKind::Mixer => "Mixeur",
            ModuleKind::Pan => "Panoramique",
            ModuleKind::SurroundPan => "Panoramique 5.1",
            ModuleKind::Math => "Maths",
            ModuleKind::Sequencer => "Séquenceur",
            ModuleKind::PianoRoll => "Piano roll",
            ModuleKind::Pattern => "Motif",
            ModuleKind::SubPatch => "Groupe",
            ModuleKind::SubInput => "Entrées",
            ModuleKind::SubOutput => "Sorties",
            ModuleKind::Scope => "Oscilloscope",
            ModuleKind::Meter => "Vu-mètre",
            ModuleKind::Recorder => "Enregistreur",
            ModuleKind::SurroundRecorder => "Enregistreur 5.1",
            ModuleKind::Microphone => "Micro",
            ModuleKind::Sound => "Son",
            ModuleKind::MidiInput => "Entrée MIDI",
            ModuleKind::MidiOutput => "Sortie MIDI",
            ModuleKind::Transcriber => "Transcripteur",
            ModuleKind::Phrases => "Phrases",
            ModuleKind::Tempo => "Tempo",
            ModuleKind::Curve => "Courbe",
            ModuleKind::Text => "Texte",
            ModuleKind::Image => "Image",
        }
    }

    pub fn inputs(self) -> &'static [Port] {
        match self {
            ModuleKind::Oscillator => OSCILLATOR_INPUTS,
            ModuleKind::Filter => FILTER_INPUTS,
            ModuleKind::Keyboard
            | ModuleKind::MidiInput
            | ModuleKind::Lfo
            | ModuleKind::Noise
            | ModuleKind::Tempo
            | ModuleKind::Phrases
            | ModuleKind::Text
            | ModuleKind::Image
            | ModuleKind::SubPatch
            | ModuleKind::SubInput => &[],
            ModuleKind::SubOutput => BOUNDARY_INPUTS,
            ModuleKind::Sequencer
            | ModuleKind::PianoRoll
            | ModuleKind::Pattern
            | ModuleKind::Percussion
            | ModuleKind::Microphone
            | ModuleKind::Soundtrack => CLOCK_INPUTS,
            ModuleKind::Sound => SOUND_INPUTS,
            ModuleKind::Curve => CURVE_INPUTS,
            ModuleKind::Scope => SCOPE_INPUTS,
            ModuleKind::Instrument | ModuleKind::DrumKit | ModuleKind::MidiOutput => {
                INSTRUMENT_INPUTS
            }
            ModuleKind::Sampler => SAMPLER_INPUTS,
            ModuleKind::Delay
            | ModuleKind::Reverb
            | ModuleKind::Distortion
            | ModuleKind::Chorus
            | ModuleKind::Phaser
            | ModuleKind::Meter => AUDIO_INPUT,
            ModuleKind::Transcriber => TRANSCRIBER_INPUTS,
            ModuleKind::Wavetable => WAVETABLE_INPUTS,
            ModuleKind::Harmonics | ModuleKind::FilteredNoise => PITCH_INPUT,
            ModuleKind::Compressor => COMPRESSOR_INPUTS,
            ModuleKind::Mixer => MIXER_INPUTS,
            ModuleKind::Pan => PAN_INPUTS,
            ModuleKind::SurroundPan => SURROUND_PAN_INPUTS,
            ModuleKind::SurroundOutput | ModuleKind::SurroundRecorder => SURROUND_INPUTS,
            ModuleKind::Math => MATH_INPUTS,
            ModuleKind::Envelope => ENVELOPE_INPUTS,
            ModuleKind::Vca => VCA_INPUTS,
            ModuleKind::Output => OUTPUT_INPUTS,
            ModuleKind::Recorder => RECORDER_INPUTS,
        }
    }

    pub fn outputs(self) -> &'static [Port] {
        match self {
            ModuleKind::Keyboard | ModuleKind::Sequencer | ModuleKind::PianoRoll => {
                KEYBOARD_OUTPUTS
            }
            ModuleKind::MidiInput => MIDI_INPUT_OUTPUTS,
            ModuleKind::Pattern => PATTERN_OUTPUTS,
            ModuleKind::Transcriber => TRANSCRIBER_OUTPUTS,
            ModuleKind::Oscillator
            | ModuleKind::Filter
            | ModuleKind::Vca
            | ModuleKind::Harmonics
            | ModuleKind::FilteredNoise
            | ModuleKind::Noise
            | ModuleKind::Percussion
            | ModuleKind::DrumKit
            | ModuleKind::Instrument
            | ModuleKind::Sampler
            | ModuleKind::Delay
            | ModuleKind::Wavetable
            | ModuleKind::Phaser
            | ModuleKind::Compressor
            | ModuleKind::Distortion
            | ModuleKind::Mixer
            | ModuleKind::Microphone
            | ModuleKind::Meter
            | ModuleKind::Math => AUDIO_OUTPUT,
            ModuleKind::Reverb
            | ModuleKind::Pan
            | ModuleKind::Chorus
            | ModuleKind::Soundtrack
            | ModuleKind::Sound
            | ModuleKind::Recorder => STEREO_OUTPUTS,
            ModuleKind::SurroundPan => SURROUND_OUTPUTS,
            ModuleKind::Envelope | ModuleKind::Lfo | ModuleKind::Curve => CONTROL_OUTPUT,
            ModuleKind::Tempo => TEMPO_OUTPUTS,
            ModuleKind::Output
            | ModuleKind::SurroundOutput
            | ModuleKind::SubOutput
            | ModuleKind::Scope
            | ModuleKind::SurroundRecorder
            | ModuleKind::MidiOutput
            | ModuleKind::Phrases
            | ModuleKind::Text
            | ModuleKind::Image
            | ModuleKind::SubPatch => &[],
            ModuleKind::SubInput => BOUNDARY_OUTPUTS,
        }
    }

    pub fn params(self) -> &'static [Param] {
        match self {
            ModuleKind::Keyboard => KEYBOARD_PARAMS,
            ModuleKind::MidiInput => MIDI_INPUT_PARAMS,
            ModuleKind::MidiOutput => MIDI_OUTPUT_PARAMS,
            ModuleKind::Oscillator => OSCILLATOR_PARAMS,
            ModuleKind::Filter => FILTER_PARAMS,
            ModuleKind::Envelope => ENVELOPE_PARAMS,
            ModuleKind::Lfo => LFO_PARAMS,
            ModuleKind::Vca => VCA_PARAMS,
            ModuleKind::Output | ModuleKind::SurroundOutput => OUTPUT_PARAMS,
            ModuleKind::Noise => NOISE_PARAMS,
            ModuleKind::Harmonics => HARMONICS_PARAMS,
            ModuleKind::FilteredNoise => FILTERED_NOISE_PARAMS,
            ModuleKind::Percussion => PERCUSSION_PARAMS,
            ModuleKind::DrumKit => DRUM_KIT_PARAMS,
            ModuleKind::Instrument => INSTRUMENT_PARAMS,
            ModuleKind::Sampler => SAMPLER_PARAMS,
            ModuleKind::Soundtrack => SOUNDTRACK_PARAMS,
            ModuleKind::Wavetable => WAVETABLE_PARAMS,
            ModuleKind::Chorus => CHORUS_PARAMS,
            ModuleKind::Phaser => PHASER_PARAMS,
            ModuleKind::Compressor => COMPRESSOR_PARAMS,
            ModuleKind::Delay => DELAY_PARAMS,
            ModuleKind::Reverb => REVERB_PARAMS,
            ModuleKind::Distortion => DISTORTION_PARAMS,
            ModuleKind::Mixer => MIXER_PARAMS,
            ModuleKind::Pan => PAN_PARAMS,
            ModuleKind::SurroundPan => SURROUND_PAN_PARAMS,
            ModuleKind::Math => MATH_PARAMS,
            ModuleKind::Sequencer => SEQUENCER_PARAMS,
            ModuleKind::PianoRoll => PIANO_ROLL_PARAMS,
            ModuleKind::Pattern => PATTERN_PARAMS,
            ModuleKind::Phrases => PHRASES_PARAMS,
            ModuleKind::SubPatch
            | ModuleKind::SubInput
            | ModuleKind::SubOutput
            | ModuleKind::Meter
            | ModuleKind::Text
            | ModuleKind::Image => &[],
            ModuleKind::Scope => SCOPE_PARAMS,
            ModuleKind::Recorder => RECORDER_PARAMS,
            ModuleKind::SurroundRecorder => SURROUND_RECORDER_PARAMS,
            ModuleKind::Microphone => MICROPHONE_PARAMS,
            ModuleKind::Sound => SOUND_PARAMS,
            ModuleKind::Transcriber => TRANSCRIBER_PARAMS,
            ModuleKind::Tempo => TEMPO_PARAMS,
            ModuleKind::Curve => CURVE_PARAMS,
        }
    }

    /// Module qui envoie le son aux haut-parleurs, en stéréo ou en 5.1.
    pub fn is_output(self) -> bool {
        matches!(self, ModuleKind::Output | ModuleKind::SurroundOutput)
    }

    /// Module où entrent les notes jouées au clavier, à l'écran ou en MIDI.
    pub fn is_note_input(self) -> bool {
        matches!(self, ModuleKind::Keyboard | ModuleKind::MidiInput)
    }

    /// Nombre de canaux qu'écrit un enregistreur ; `None` pour les autres
    /// modules.
    pub fn recorded_channels(self) -> Option<usize> {
        match self {
            // Le micro s'enregistre lui-même, des deux côtés.
            ModuleKind::Recorder | ModuleKind::Microphone | ModuleKind::Sound => Some(2),
            ModuleKind::SurroundRecorder => Some(self.inputs().len()),
            _ => None,
        }
    }

    /// Le module joue un fichier son calé sur le morceau, avec les réglages
    /// et les départs d'une « Bande son » : elle-même, et le micro ou
    /// l'enregistreur, qui rejouent ce qu'ils ont enregistré.
    pub fn plays_sound(self) -> bool {
        matches!(
            self,
            ModuleKind::Soundtrack
                | ModuleKind::Microphone
                | ModuleKind::Recorder
                | ModuleKind::Sound
        )
    }

    /// Le module enregistre lui-même le fichier qu'il rejoue.
    pub fn records_its_sound(self) -> bool {
        matches!(
            self,
            ModuleKind::Microphone | ModuleKind::Recorder | ModuleKind::Sound
        )
    }

    /// Le module reçoit le son de l'entrée audio : le micro, toujours, et
    /// le module « Son » quand son réglage « Micro » est mis (voir
    /// [`crate::Node::listens`]).
    pub fn hears_input(self) -> bool {
        matches!(self, ModuleKind::Microphone | ModuleKind::Sound)
    }

    /// Modules « Entrées » et « Sorties » des anciens groupes, remplacés par
    /// des connecteurs à la lecture.
    pub fn is_boundary(self) -> bool {
        matches!(self, ModuleKind::SubInput | ModuleKind::SubOutput)
    }

    /// Un module qui introduit un retard peut fermer une boucle. Aucun des
    /// modules actuels n'en introduit : toute boucle est donc refusée.
    pub fn breaks_cycles(self) -> bool {
        false
    }

    /// Rangs, dans [`ModuleKind::params`], des paramètres qu'un câble peut
    /// moduler : tous, sauf ceux qui changent la forme du graphe.
    pub fn modulable_params(self) -> impl Iterator<Item = usize> {
        self.params()
            .iter()
            .enumerate()
            .filter(|(_, param)| !param.structural)
            .map(|(index, _)| index)
    }

    /// Nombre total d'entrées : les ports, une prise par paramètre modulable,
    /// puis celle qui coupe le module.
    pub fn input_count(self) -> usize {
        self.mute_input() + 1
    }

    /// Rang de la prise qui coupe le module.
    pub fn mute_input(self) -> usize {
        self.inputs().len() + self.modulable_params().count()
    }

    /// Paramètre (rang dans [`ModuleKind::params`]) que module l'entrée
    /// `input`, si c'est une prise de paramètre.
    pub fn param_of_input(self, input: usize) -> Option<usize> {
        let rank = input.checked_sub(self.inputs().len())?;
        self.modulable_params().nth(rank)
    }

    /// Entrée qui module le paramètre `param`, s'il est modulable.
    pub fn input_of_param(self, param: usize) -> Option<usize> {
        let rank = self.modulable_params().position(|index| index == param)?;
        Some(self.inputs().len() + rank)
    }

    /// Description de l'entrée `input`, prises de paramètre comprises. Une
    /// prise de paramètre est une entrée de contrôle, qui accepte aussi
    /// l'audio.
    pub fn input_port(self, input: usize) -> Option<Port> {
        if let Some(port) = self.inputs().get(input) {
            return Some(*port);
        }
        if input == self.mute_input() {
            return Some(MUTE);
        }
        let param = &self.params()[self.param_of_input(input)?];
        Some(Port {
            value: param.value_kind(),
            ..port(param.id, param.label, Control)
        })
    }

    /// Identifiant de l'entrée `input` dans le format de fichier : celui du
    /// port, ou `param:` suivi de celui du paramètre.
    pub fn input_id(self, input: usize) -> Option<String> {
        if let Some(port) = self.inputs().get(input) {
            return Some(port.id.to_owned());
        }
        if input == self.mute_input() {
            return Some(MUTE_PORT.to_owned());
        }
        let param = &self.params()[self.param_of_input(input)?];
        Some(format!("{PARAM_PORT_PREFIX}{}", param.id))
    }

    /// Rang de l'entrée désignée par `id`, prises de paramètre comprises.
    pub fn input_index(self, id: &str) -> Option<usize> {
        if let Some(index) = self.inputs().iter().position(|p| p.id == id) {
            return Some(index);
        }
        if id == MUTE_PORT {
            return Some(self.mute_input());
        }
        let param = id.strip_prefix(PARAM_PORT_PREFIX)?;
        self.input_of_param(self.param_index(param)?)
    }

    pub fn output_index(self, id: &str) -> Option<usize> {
        self.outputs().iter().position(|p| p.id == id)
    }

    pub fn param_index(self, id: &str) -> Option<usize> {
        self.params().iter().position(|p| p.id == id)
    }
}
