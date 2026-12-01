//! Description du graphe : nœuds, ports, câbles, paramètres.
//!
//! Le patch sérialisé est la seule source de vérité du projet : le moteur
//! audio ne connaît que lui, l'interface ne fait que le lire et le modifier.

mod error;
mod module;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub use error::PatchError;
pub use module::{
    KEYBOARD_OCTAVE_CENTER, KEYBOARD_OCTAVES, KEYBOARD_VOICES, MATH_OPERATIONS, MAX_VOICES,
    ModuleKind, Param, Port, SEQUENCER_FIRST_STEP_PARAM, SEQUENCER_RATES, SEQUENCER_STEPS, Scale,
    SignalKind, WAVEFORMS,
};

/// Version courante du format de patch sérialisé.
///
/// - 1 : les notes MIDI pilotaient implicitement tous les oscillateurs et
///   toutes les enveloppes.
/// - 2 : les notes passent par un module « Clavier », câblé explicitement.
/// - 3 : nouveaux modules, polyphonie, fichier d'échantillon, macros.
pub const FORMAT_VERSION: u32 = 3;

/// Identifiant stable d'un nœud : jamais réutilisé au sein d'un patch.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NodeId(pub u64);

/// Un module posé dans le patch.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub id: NodeId,
    pub kind: ModuleKind,
    /// Position dans l'éditeur.
    pub position: [f32; 2],
    /// Valeur de chaque paramètre, par identifiant.
    #[serde(default)]
    params: BTreeMap<String, f32>,
    /// Chemin du fichier WAV d'un échantillonneur.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample: Option<String>,
}

impl Node {
    fn new(id: NodeId, kind: ModuleKind, position: [f32; 2]) -> Self {
        let mut node = Self {
            id,
            kind,
            position,
            params: BTreeMap::new(),
            sample: None,
        };
        node.fill_defaults();
        node
    }

    /// Donne leur valeur par défaut aux paramètres absents.
    fn fill_defaults(&mut self) {
        for param in self.kind.params() {
            self.params
                .entry(param.id.to_owned())
                .or_insert(param.default);
        }
    }

    /// Valeur d'un paramètre ; `None` si le module n'a pas ce paramètre.
    pub fn param(&self, id: &str) -> Option<f32> {
        self.params.get(id).copied()
    }

    /// Valeurs des paramètres, dans l'ordre de [`ModuleKind::params`].
    pub fn param_values(&self) -> impl Iterator<Item = f32> + '_ {
        self.kind
            .params()
            .iter()
            .map(|p| self.params.get(p.id).copied().unwrap_or(p.default))
    }
}

/// Désigne un port d'un nœud.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PortRef {
    pub node: NodeId,
    pub port: String,
}

impl PortRef {
    pub fn new(node: NodeId, port: &str) -> Self {
        Self {
            node,
            port: port.to_owned(),
        }
    }
}

/// Un câble, d'une sortie vers une entrée. Plusieurs câbles peuvent arriver
/// sur la même entrée : leurs signaux s'additionnent.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Cable {
    pub from: PortRef,
    pub to: PortRef,
}

/// Le graphe complet. Toute instance obtenue par les méthodes publiques ou
/// par désérialisation est valide au sens de [`Patch::validate`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "RawPatch")]
pub struct Patch {
    version: u32,
    next_id: u64,
    nodes: Vec<Node>,
    cables: Vec<Cable>,
}

/// Forme brute d'un patch lu depuis un fichier, avant validation.
#[derive(Deserialize)]
struct RawPatch {
    version: u32,
    next_id: u64,
    nodes: Vec<Node>,
    cables: Vec<Cable>,
}

impl RawPatch {
    /// En version 1, les notes pilotaient d'office les oscillateurs et les
    /// enveloppes. Un clavier câblé sur chacun d'eux donne le même son.
    fn migrate_from_v1(&mut self) {
        let targets: Vec<(NodeId, &str)> = self
            .nodes
            .iter()
            .filter_map(|node| match node.kind {
                ModuleKind::Oscillator => Some((node.id, "pitch")),
                ModuleKind::Envelope => Some((node.id, "gate")),
                _ => None,
            })
            .collect();
        if targets.is_empty() {
            return;
        }
        let left = self.nodes.iter().map(|n| n.position[0]).fold(0.0, f32::min);
        let top = self.nodes.iter().map(|n| n.position[1]).fold(0.0, f32::min);
        let keyboard = NodeId(self.next_id);
        self.next_id += 1;
        self.nodes.push(Node::new(
            keyboard,
            ModuleKind::Keyboard,
            [left - 320.0, top],
        ));
        for (node, port) in targets {
            self.cables.push(Cable {
                from: PortRef::new(keyboard, port),
                to: PortRef::new(node, port),
            });
        }
    }
}

impl TryFrom<RawPatch> for Patch {
    type Error = PatchError;

    fn try_from(raw: RawPatch) -> Result<Self, PatchError> {
        if raw.version == 0 || raw.version > FORMAT_VERSION {
            return Err(PatchError::UnsupportedVersion(raw.version));
        }
        let mut raw = raw;
        if raw.version == 1 {
            raw.migrate_from_v1();
        }
        let mut patch = Patch {
            version: FORMAT_VERSION,
            next_id: raw.next_id,
            nodes: raw.nodes,
            cables: raw.cables,
        };
        for node in &mut patch.nodes {
            node.fill_defaults();
        }
        patch.validate()?;
        Ok(patch)
    }
}

impl Default for Patch {
    fn default() -> Self {
        Self::new()
    }
}

impl Patch {
    /// Patch vide.
    pub fn new() -> Self {
        Self {
            version: FORMAT_VERSION,
            next_id: 1,
            nodes: Vec::new(),
            cables: Vec::new(),
        }
    }

    /// Patch de départ : oscillateur → filtre → VCA → sortie, le VCA étant
    /// piloté par une enveloppe. Un clavier donne la hauteur à l'oscillateur
    /// et déclenche l'enveloppe.
    pub fn default_synth() -> Self {
        let mut patch = Self::new();
        let osc = patch.add_node(ModuleKind::Oscillator, [340.0, 40.0]);
        let filter = patch.add_node(ModuleKind::Filter, [600.0, 40.0]);
        let vca = patch.add_node(ModuleKind::Vca, [860.0, 40.0]);
        let out = patch.add_node(ModuleKind::Output, [1100.0, 40.0]);
        let env = patch.add_node(ModuleKind::Envelope, [600.0, 300.0]);
        let keyboard = patch.add_node(ModuleKind::Keyboard, [20.0, 240.0]);
        for (from, from_port, to, to_port) in [
            (keyboard, "pitch", osc, "pitch"),
            (keyboard, "gate", env, "gate"),
            (osc, "out", filter, "in"),
            (filter, "out", vca, "in"),
            (vca, "out", out, "in"),
            (env, "out", vca, "cv"),
        ] {
            patch
                .connect(PortRef::new(from, from_port), PortRef::new(to, to_port))
                .expect("le patch de départ est valide");
        }
        patch
    }

    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    pub fn cables(&self) -> &[Cable] {
        &self.cables
    }

    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    fn node_mut(&mut self, id: NodeId) -> Result<&mut Node, PatchError> {
        self.nodes
            .iter_mut()
            .find(|n| n.id == id)
            .ok_or(PatchError::UnknownNode(id))
    }

    /// Ajoute un module et renvoie son identifiant.
    pub fn add_node(&mut self, kind: ModuleKind, position: [f32; 2]) -> NodeId {
        let id = NodeId(self.next_id);
        self.next_id += 1;
        self.nodes.push(Node::new(id, kind, position));
        id
    }

    /// Supprime un module et tous les câbles qui y sont branchés.
    pub fn remove_node(&mut self, id: NodeId) -> Result<(), PatchError> {
        let index = self
            .nodes
            .iter()
            .position(|n| n.id == id)
            .ok_or(PatchError::UnknownNode(id))?;
        self.nodes.remove(index);
        self.cables.retain(|c| c.from.node != id && c.to.node != id);
        Ok(())
    }

    pub fn set_position(&mut self, id: NodeId, position: [f32; 2]) -> Result<(), PatchError> {
        self.node_mut(id)?.position = position;
        Ok(())
    }

    /// Règle un paramètre. La valeur est ramenée dans l'intervalle du
    /// paramètre ; la valeur retenue est renvoyée.
    pub fn set_param(&mut self, id: NodeId, param: &str, value: f32) -> Result<f32, PatchError> {
        let node = self.node_mut(id)?;
        let index = node
            .kind
            .param_index(param)
            .ok_or_else(|| PatchError::UnknownParam {
                node: id,
                param: param.to_owned(),
            })?;
        let value = node.kind.params()[index].clamp(value);
        node.params.insert(param.to_owned(), value);
        Ok(value)
    }

    /// Choisit le fichier d'un échantillonneur (`None` : aucun).
    pub fn set_sample(&mut self, id: NodeId, path: Option<String>) -> Result<(), PatchError> {
        let node = self.node_mut(id)?;
        node.sample = path.filter(|p| !p.trim().is_empty());
        Ok(())
    }

    /// Vérifie qu'un câble relie deux ports existants et compatibles.
    fn check_cable(&self, cable: &Cable) -> Result<(), PatchError> {
        let from = self
            .node(cable.from.node)
            .ok_or(PatchError::UnknownNode(cable.from.node))?;
        let to = self
            .node(cable.to.node)
            .ok_or(PatchError::UnknownNode(cable.to.node))?;
        let output = from
            .kind
            .output_index(&cable.from.port)
            .map(|i| from.kind.outputs()[i])
            .ok_or_else(|| PatchError::UnknownOutput {
                node: from.id,
                port: cable.from.port.clone(),
            })?;
        let input = to
            .kind
            .input_index(&cable.to.port)
            .map(|i| to.kind.inputs()[i])
            .ok_or_else(|| PatchError::UnknownInput {
                node: to.id,
                port: cable.to.port.clone(),
            })?;
        if !output.kind.can_feed(input.kind) {
            return Err(PatchError::IncompatiblePorts {
                from: output.kind,
                to: input.kind,
            });
        }
        Ok(())
    }

    /// Indique si le câble pourrait être ajouté, et sinon pourquoi.
    pub fn can_connect(&self, from: &PortRef, to: &PortRef) -> Result<(), PatchError> {
        let cable = Cable {
            from: from.clone(),
            to: to.clone(),
        };
        self.check_cable(&cable)?;
        if self.cables.contains(&cable) {
            return Err(PatchError::DuplicateCable);
        }
        if self.reaches(to.node, from.node) {
            return Err(PatchError::Cycle);
        }
        Ok(())
    }

    /// Ajoute un câble d'une sortie vers une entrée.
    pub fn connect(&mut self, from: PortRef, to: PortRef) -> Result<(), PatchError> {
        self.can_connect(&from, &to)?;
        self.cables.push(Cable { from, to });
        Ok(())
    }

    /// Retire un câble. Renvoie `false` s'il n'existait pas.
    pub fn disconnect(&mut self, from: &PortRef, to: &PortRef) -> bool {
        let before = self.cables.len();
        self.cables.retain(|c| &c.from != from || &c.to != to);
        self.cables.len() != before
    }

    /// Indique si le signal de `start` atteint `target` sans passer par un
    /// module à retard (un nœud s'atteint lui-même).
    fn reaches(&self, start: NodeId, target: NodeId) -> bool {
        let mut stack = vec![start];
        let mut seen = vec![start];
        while let Some(current) = stack.pop() {
            if current == target {
                return true;
            }
            if self.node(current).is_some_and(|n| n.kind.breaks_cycles()) {
                continue;
            }
            for cable in self.cables.iter().filter(|c| c.from.node == current) {
                if !seen.contains(&cable.to.node) {
                    seen.push(cable.to.node);
                    stack.push(cable.to.node);
                }
            }
        }
        false
    }

    /// Ordre d'évaluation des nœuds : chaque nœud vient après ceux dont il
    /// reçoit le signal. L'ordre est déterministe.
    pub fn topological_order(&self) -> Result<Vec<NodeId>, PatchError> {
        let blocking = |cable: &&Cable| {
            self.node(cable.from.node)
                .is_some_and(|n| !n.kind.breaks_cycles())
        };
        let mut pending: Vec<(NodeId, usize)> = self
            .nodes
            .iter()
            .map(|node| {
                let incoming = self
                    .cables
                    .iter()
                    .filter(blocking)
                    .filter(|c| c.to.node == node.id)
                    .count();
                (node.id, incoming)
            })
            .collect();
        let mut order = Vec::with_capacity(pending.len());
        while let Some(index) = pending.iter().position(|&(_, incoming)| incoming == 0) {
            let (id, _) = pending.remove(index);
            order.push(id);
            for cable in self.cables.iter().filter(blocking) {
                if cable.from.node == id
                    && let Some(entry) = pending.iter_mut().find(|(n, _)| *n == cable.to.node)
                {
                    entry.1 -= 1;
                }
            }
        }
        if pending.is_empty() {
            Ok(order)
        } else {
            Err(PatchError::Cycle)
        }
    }

    /// Vérifie la cohérence de tout le patch.
    pub fn validate(&self) -> Result<(), PatchError> {
        for (index, node) in self.nodes.iter().enumerate() {
            if node.id.0 == 0 || node.id.0 >= self.next_id {
                return Err(PatchError::InvalidNodeId(node.id));
            }
            if self.nodes[..index].iter().any(|n| n.id == node.id) {
                return Err(PatchError::DuplicateNode(node.id));
            }
            for (name, &value) in &node.params {
                let Some(param) = node.kind.params().iter().find(|p| p.id == name) else {
                    return Err(PatchError::UnknownParam {
                        node: node.id,
                        param: name.clone(),
                    });
                };
                if !param.accepts(value) {
                    return Err(PatchError::ParamOutOfRange {
                        node: node.id,
                        param: name.clone(),
                        value,
                    });
                }
            }
        }
        for (index, cable) in self.cables.iter().enumerate() {
            self.check_cable(cable)?;
            if self.cables[..index].contains(cable) {
                return Err(PatchError::DuplicateCable);
            }
        }
        self.topological_order().map(|_| ())
    }

    /// Sérialise le patch en JSON lisible.
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("un patch est toujours sérialisable")
    }

    /// Lit un patch en JSON. Le résultat est validé.
    pub fn from_json(json: &str) -> Result<Self, PatchError> {
        #[derive(Deserialize)]
        struct Header {
            version: u32,
        }
        // La version est lue d'abord : un format plus récent peut avoir une
        // autre forme, et l'erreur doit alors parler de version.
        let header: Header =
            serde_json::from_str(json).map_err(|e| PatchError::Format(e.to_string()))?;
        if header.version == 0 || header.version > FORMAT_VERSION {
            return Err(PatchError::UnsupportedVersion(header.version));
        }
        let raw: RawPatch =
            serde_json::from_str(json).map_err(|e| PatchError::Format(e.to_string()))?;
        Self::try_from(raw)
    }
}

#[cfg(test)]
mod tests;
