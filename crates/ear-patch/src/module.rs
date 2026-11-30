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
        }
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
        }
    }

    /// Ramène une valeur dans l'intervalle du paramètre (et sur un entier
    /// pour un paramètre à choix). Une valeur non finie donne le défaut.
    pub fn clamp(&self, value: f32) -> f32 {
        if !value.is_finite() {
            return self.default;
        }
        let value = value.clamp(self.min, self.max);
        if self.choices.is_empty() {
            value
        } else {
            value.round()
        }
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
    Oscillator,
    Filter,
    Envelope,
    Lfo,
    Vca,
    Output,
}

use Scale::{Linear, Logarithmic};
use SignalKind::{Audio, Control};

const fn port(id: &'static str, label: &'static str, kind: SignalKind) -> Port {
    Port { id, label, kind }
}

const OSCILLATOR_INPUTS: &[Port] = &[port("pitch", "Hauteur", Control)];
const FILTER_INPUTS: &[Port] = &[
    port("in", "Entrée", Audio),
    port("cutoff", "Coupure", Control),
];
const VCA_INPUTS: &[Port] = &[port("in", "Entrée", Audio), port("cv", "Niveau", Control)];
const OUTPUT_INPUTS: &[Port] = &[port("in", "Entrée", Audio)];
const AUDIO_OUTPUT: &[Port] = &[port("out", "Sortie", Audio)];
const CONTROL_OUTPUT: &[Port] = &[port("out", "Sortie", Control)];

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

impl ModuleKind {
    /// Tous les modules, dans l'ordre du menu d'ajout.
    pub const ALL: [ModuleKind; 6] = [
        ModuleKind::Oscillator,
        ModuleKind::Filter,
        ModuleKind::Envelope,
        ModuleKind::Lfo,
        ModuleKind::Vca,
        ModuleKind::Output,
    ];

    /// Nom affiché.
    pub fn label(self) -> &'static str {
        match self {
            ModuleKind::Oscillator => "Oscillateur",
            ModuleKind::Filter => "Filtre",
            ModuleKind::Envelope => "Enveloppe",
            ModuleKind::Lfo => "LFO",
            ModuleKind::Vca => "VCA",
            ModuleKind::Output => "Sortie",
        }
    }

    pub fn inputs(self) -> &'static [Port] {
        match self {
            ModuleKind::Oscillator => OSCILLATOR_INPUTS,
            ModuleKind::Filter => FILTER_INPUTS,
            ModuleKind::Envelope | ModuleKind::Lfo => &[],
            ModuleKind::Vca => VCA_INPUTS,
            ModuleKind::Output => OUTPUT_INPUTS,
        }
    }

    pub fn outputs(self) -> &'static [Port] {
        match self {
            ModuleKind::Oscillator | ModuleKind::Filter | ModuleKind::Vca => AUDIO_OUTPUT,
            ModuleKind::Envelope | ModuleKind::Lfo => CONTROL_OUTPUT,
            ModuleKind::Output => &[],
        }
    }

    pub fn params(self) -> &'static [Param] {
        match self {
            ModuleKind::Oscillator => OSCILLATOR_PARAMS,
            ModuleKind::Filter => FILTER_PARAMS,
            ModuleKind::Envelope => ENVELOPE_PARAMS,
            ModuleKind::Lfo => LFO_PARAMS,
            ModuleKind::Vca => VCA_PARAMS,
            ModuleKind::Output => OUTPUT_PARAMS,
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
