//! Préréglage d'un module : ses réglages et ce qu'il contient (programme,
//! notes, fichier), sans sa place, son nom ni ses câbles.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{ClipNote, FORMAT_VERSION, ModuleKind, NodeId, Patch, PatchError};

/// Préréglage d'un module, enregistrable en JSON.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NodePreset {
    /// Version du format des patchs au moment de l'enregistrement.
    pub version: u32,
    pub kind: ModuleKind,
    /// Valeur de chaque réglage, par identifiant.
    #[serde(default)]
    pub params: BTreeMap<String, f32>,
    /// Programme d'un module qui en a un (motif, courbe, tempo).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub program: String,
    /// Notes d'un piano roll.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<ClipNote>,
    /// Fichier d'un échantillonneur.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample: Option<String>,
}

impl NodePreset {
    /// Sérialise le préréglage en JSON lisible.
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("un préréglage est toujours sérialisable")
    }

    /// Lit un préréglage en JSON.
    pub fn from_json(json: &str) -> Result<Self, PatchError> {
        let preset: Self =
            serde_json::from_str(json).map_err(|e| PatchError::Format(e.to_string()))?;
        if preset.version == 0 || preset.version > FORMAT_VERSION {
            return Err(PatchError::UnsupportedVersion(preset.version));
        }
        Ok(preset)
    }
}

impl Patch {
    /// Préréglage du module `id`, tel qu'il est réglé.
    pub fn node_preset(&self, id: NodeId) -> Result<NodePreset, PatchError> {
        let node = self.node(id).ok_or(PatchError::UnknownNode(id))?;
        Ok(NodePreset {
            version: FORMAT_VERSION,
            kind: node.kind,
            params: node.params.clone(),
            program: node.program.clone(),
            notes: node.notes.clone(),
            sample: node.sample.clone(),
        })
    }

    /// Applique un préréglage au module `id`, du même type. Un réglage que le
    /// module n'a plus est ignoré, une valeur hors limites ramenée dans
    /// celles-ci ; un réglage absent du préréglage garde sa valeur.
    pub fn apply_node_preset(&mut self, id: NodeId, preset: &NodePreset) -> Result<(), PatchError> {
        let kind = self.node(id).ok_or(PatchError::UnknownNode(id))?.kind;
        if kind != preset.kind {
            return Err(PatchError::WrongModule(preset.kind));
        }
        if kind.has_program() {
            self.set_program(id, preset.program.clone())?;
        }
        if kind == ModuleKind::PianoRoll {
            self.set_notes(id, preset.notes.clone())?;
        }
        if matches!(kind, ModuleKind::Sampler | ModuleKind::Soundtrack) {
            self.set_sample(id, preset.sample.clone())?;
        }
        for param in kind.params() {
            if let Some(&value) = preset.params.get(param.id) {
                self.set_param(id, param.id, param.clamp(value))?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_node_preset_carries_settings_to_another_module() {
        let mut patch = Patch::new();
        let pattern = patch.add_node(ModuleKind::Pattern, [0.0, 0.0]);
        patch.set_program(pattern, "c d [e f]".to_owned()).unwrap();
        patch.set_param(pattern, "transpose", 7.0).unwrap();
        let json = patch.node_preset(pattern).unwrap().to_json();

        let preset = NodePreset::from_json(&json).unwrap();
        let other = patch.add_node(ModuleKind::Pattern, [10.0, 0.0]);
        patch.apply_node_preset(other, &preset).unwrap();
        let node = patch.node(other).unwrap();
        assert_eq!(node.program(), "c d [e f]");
        assert_eq!(node.param("transpose"), Some(7.0));
        // La place et le nom ne voyagent pas.
        assert_eq!(node.position, [10.0, 0.0]);
    }

    #[test]
    fn a_node_preset_is_checked() {
        let mut patch = Patch::new();
        let lfo = patch.add_node(ModuleKind::Lfo, [0.0, 0.0]);
        let filter = patch.add_node(ModuleKind::Filter, [0.0, 0.0]);
        let preset = patch.node_preset(lfo).unwrap();
        assert_eq!(
            patch.apply_node_preset(filter, &preset),
            Err(PatchError::WrongModule(ModuleKind::Lfo))
        );
        // Réglage disparu ignoré, valeur hors limites ramenée.
        let json = r#"{"version":1,"kind":"filter","params":{"cutoff":1e9,"gone":3}}"#;
        let preset = NodePreset::from_json(json).unwrap();
        patch.apply_node_preset(filter, &preset).unwrap();
        assert_eq!(patch.node(filter).unwrap().param("cutoff"), Some(20_000.0));
        let future = format!(r#"{{"version":{},"kind":"lfo"}}"#, FORMAT_VERSION + 1);
        assert!(NodePreset::from_json(&future).is_err());
        assert!(NodePreset::from_json("{").is_err());
    }
}
