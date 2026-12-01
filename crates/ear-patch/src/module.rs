//! Catalogue des modules : ports et paramètres de chaque type de nœud.

use serde::{Deserialize, Serialize};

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

/// Description d'un port d'entrée ou de sortie d'un module.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Port {
    /// Identifiant stable, utilisé dans le format de fichier.
    pub id: &'static str,
    /// Nom affiché.
    pub label: &'static str,
    pub kind: SignalKind,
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
    #[allow(dead_code)]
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

    /// Ramène une valeur dans l'intervalle du paramètre (et sur un entier
    /// pour un paramètre à choix). Une valeur non finie donne le défaut.
    pub fn clamp(&self, value: f32) -> f32 {
        if !value.is_finite() {
            return self.default;
        }
        let value = value.clamp(self.min, self.max);
        if self.integer { value.round() } else { value }
    }

    /// Indique si `value` est une valeur acceptable telle quelle.
    pub fn accepts(&self, value: f32) -> bool {
        value.is_finite() && self.clamp(value) == value
    }
}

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
    Noise,
    /// Lecteur d'échantillon (fichier WAV), déclenché par un gate.
    Sampler,
    Delay,
    Reverb,
    Distortion,
    Mixer,
    /// Opérations entre deux signaux, avec gain et décalage.
    Math,
}

use Scale::{Linear, Logarithmic};
use SignalKind::{Audio, Control};

const fn port(id: &'static str, label: &'static str, kind: SignalKind) -> Port {
    Port { id, label, kind }
}

/// Sorties du clavier : la hauteur, en octaves par rapport au do central, et
/// le gate, à 1 tant qu'une touche est enfoncée.
const KEYBOARD_OUTPUTS: &[Port] = &[
    port("pitch", "Hauteur", Control),
    port("gate", "Gate", Control),
];
const ENVELOPE_INPUTS: &[Port] = &[port("gate", "Gate", Control)];
const OSCILLATOR_INPUTS: &[Port] = &[port("pitch", "Hauteur", Control)];
const FILTER_INPUTS: &[Port] = &[
    port("in", "Entrée", Audio),
    port("cutoff", "Coupure", Control),
];
const VCA_INPUTS: &[Port] = &[port("in", "Entrée", Audio), port("cv", "Niveau", Control)];
const OUTPUT_INPUTS: &[Port] = &[port("in", "Entrée", Audio)];
const AUDIO_OUTPUT: &[Port] = &[port("out", "Sortie", Audio)];
const CONTROL_OUTPUT: &[Port] = &[port("out", "Sortie", Control)];

/// Décalages d'octave du clavier, dans l'ordre des valeurs du paramètre.
pub const KEYBOARD_OCTAVES: &[&str] = &["-3", "-2", "-1", "0", "+1", "+2", "+3"];
/// Valeur du paramètre `octave` qui ne décale rien.
pub const KEYBOARD_OCTAVE_CENTER: f32 = 3.0;

/// Nombres de voix proposés par le clavier, dans l'ordre des valeurs du
/// paramètre `voices`.
pub const KEYBOARD_VOICES: &[usize] = &[1, 2, 4, 6, 8];
/// Nombre maximal de voix.
pub const MAX_VOICES: usize = 8;

const KEYBOARD_PARAMS: &[Param] = &[
    Param::choice("octave", "Octave", KEYBOARD_OCTAVES, 3),
    Param::choice("voices", "Voix", &["1", "2", "4", "6", "8"], 0).structural(),
    Param::choice("legato", "Legato", &["Non", "Oui"], 0).structural(),
];
const OSCILLATOR_PARAMS: &[Param] = &[
    Param::choice("waveform", "Forme", WAVEFORMS, 1),
    Param::continuous("tune", "Accord", -36.0, 36.0, 0.0, "dt", Linear),
    Param::continuous("fine", "Fin", -100.0, 100.0, 0.0, "ct", Linear),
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
const VCA_PARAMS: &[Param] = &[Param::continuous("gain", "Gain", 0.0, 1.0, 1.0, "", Linear)];
const OUTPUT_PARAMS: &[Param] = &[Param::continuous(
    "volume", "Volume", 0.0, 1.0, 0.5, "", Linear,
)];

const SAMPLER_INPUTS: &[Port] = &[
    port("gate", "Gate", Control),
    port("pitch", "Hauteur", Control),
];
const MIXER_INPUTS: &[Port] = &[
    port("in1", "Entrée 1", Audio),
    port("in2", "Entrée 2", Audio),
    port("in3", "Entrée 3", Audio),
    port("in4", "Entrée 4", Audio),
];
/// Les entrées de contrôle acceptent aussi l'audio : le module sert aux deux.
const MATH_INPUTS: &[Port] = &[port("a", "A", Control), port("b", "B", Control)];

const NOISE_PARAMS: &[Param] = &[Param::continuous(
    "level", "Niveau", 0.0, 1.0, 1.0, "", Linear,
)];
const SAMPLER_PARAMS: &[Param] = &[
    Param::continuous("level", "Niveau", 0.0, 1.0, 1.0, "", Linear),
    Param::choice("loop", "Boucle", &["Non", "Oui"], 0),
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
const MIXER_PARAMS: &[Param] = &[
    Param::continuous("level1", "Niveau 1", 0.0, 1.0, 1.0, "", Linear),
    Param::continuous("level2", "Niveau 2", 0.0, 1.0, 1.0, "", Linear),
    Param::continuous("level3", "Niveau 3", 0.0, 1.0, 1.0, "", Linear),
    Param::continuous("level4", "Niveau 4", 0.0, 1.0, 1.0, "", Linear),
];
/// Opérations du module « Maths », dans l'ordre des valeurs du paramètre.
pub const MATH_OPERATIONS: &[&str] = &["A + B", "A − B", "A × B", "Minimum", "Maximum"];
const MATH_PARAMS: &[Param] = &[
    Param::choice("op", "Opération", MATH_OPERATIONS, 0),
    Param::continuous("scale", "Gain", -4.0, 4.0, 1.0, "", Linear),
    Param::continuous("offset", "Décalage", -1.0, 1.0, 0.0, "", Linear),
];

impl ModuleKind {
    /// Tous les modules, dans l'ordre du menu d'ajout.
    pub const ALL: [ModuleKind; 14] = [
        ModuleKind::Keyboard,
        ModuleKind::Oscillator,
        ModuleKind::Noise,
        ModuleKind::Sampler,
        ModuleKind::Filter,
        ModuleKind::Envelope,
        ModuleKind::Lfo,
        ModuleKind::Vca,
        ModuleKind::Mixer,
        ModuleKind::Math,
        ModuleKind::Distortion,
        ModuleKind::Delay,
        ModuleKind::Reverb,
        ModuleKind::Output,
    ];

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
            ModuleKind::Noise => "Bruit",
            ModuleKind::Sampler => "Échantillonneur",
            ModuleKind::Delay => "Délai",
            ModuleKind::Reverb => "Réverbe",
            ModuleKind::Distortion => "Distorsion",
            ModuleKind::Mixer => "Mixeur",
            ModuleKind::Math => "Maths",
        }
    }

    pub fn inputs(self) -> &'static [Port] {
        match self {
            ModuleKind::Oscillator => OSCILLATOR_INPUTS,
            ModuleKind::Filter => FILTER_INPUTS,
            ModuleKind::Keyboard | ModuleKind::Lfo | ModuleKind::Noise => &[],
            ModuleKind::Sampler => SAMPLER_INPUTS,
            ModuleKind::Delay | ModuleKind::Reverb | ModuleKind::Distortion => OUTPUT_INPUTS,
            ModuleKind::Mixer => MIXER_INPUTS,
            ModuleKind::Math => MATH_INPUTS,
            ModuleKind::Envelope => ENVELOPE_INPUTS,
            ModuleKind::Vca => VCA_INPUTS,
            ModuleKind::Output => OUTPUT_INPUTS,
        }
    }

    pub fn outputs(self) -> &'static [Port] {
        match self {
            ModuleKind::Keyboard => KEYBOARD_OUTPUTS,
            ModuleKind::Oscillator
            | ModuleKind::Filter
            | ModuleKind::Vca
            | ModuleKind::Noise
            | ModuleKind::Sampler
            | ModuleKind::Delay
            | ModuleKind::Reverb
            | ModuleKind::Distortion
            | ModuleKind::Mixer
            | ModuleKind::Math => AUDIO_OUTPUT,
            ModuleKind::Envelope | ModuleKind::Lfo => CONTROL_OUTPUT,
            ModuleKind::Output => &[],
        }
    }

    pub fn params(self) -> &'static [Param] {
        match self {
            ModuleKind::Keyboard => KEYBOARD_PARAMS,
            ModuleKind::Oscillator => OSCILLATOR_PARAMS,
            ModuleKind::Filter => FILTER_PARAMS,
            ModuleKind::Envelope => ENVELOPE_PARAMS,
            ModuleKind::Lfo => LFO_PARAMS,
            ModuleKind::Vca => VCA_PARAMS,
            ModuleKind::Output => OUTPUT_PARAMS,
            ModuleKind::Noise => NOISE_PARAMS,
            ModuleKind::Sampler => SAMPLER_PARAMS,
            ModuleKind::Delay => DELAY_PARAMS,
            ModuleKind::Reverb => REVERB_PARAMS,
            ModuleKind::Distortion => DISTORTION_PARAMS,
            ModuleKind::Mixer => MIXER_PARAMS,
            ModuleKind::Math => MATH_PARAMS,
        }
    }

    /// Un module qui introduit un retard peut fermer une boucle. Aucun des
    /// modules actuels n'en introduit : toute boucle est donc refusée.
    pub fn breaks_cycles(self) -> bool {
        false
    }

    pub fn input_index(self, id: &str) -> Option<usize> {
        self.inputs().iter().position(|p| p.id == id)
    }

    pub fn output_index(self, id: &str) -> Option<usize> {
        self.outputs().iter().position(|p| p.id == id)
    }

    pub fn param_index(self, id: &str) -> Option<usize> {
        self.params().iter().position(|p| p.id == id)
    }
}
