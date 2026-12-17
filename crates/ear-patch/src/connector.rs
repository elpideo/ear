//! Connecteurs de groupe : les prises de modules intérieurs qu'un groupe
//! montre au patch qui le contient. Ce sont les seuls ports d'un groupe.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::module::{MUTE, MUTE_PORT};
use crate::{Cable, ModuleKind, Node, NodeId, Patch, PatchError, PortRef, SignalKind, ValueKind};

/// Prise d'un module intérieur, montrée sur le groupe qui le contient.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Connector {
    /// Identifiant du port du groupe : « in1 », « out2 »…
    pub id: String,
    /// Prise du module intérieur.
    pub port: PortRef,
    /// `true` pour une entrée du module intérieur, qui devient une entrée
    /// du groupe ; `false` pour une sortie.
    pub input: bool,
}

/// Description d'un port d'un module posé : un port de son type, une prise
/// de réglage, ou un connecteur de groupe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortInfo {
    /// Identifiant du port dans le format de fichier.
    pub id: String,
    pub label: String,
    pub kind: SignalKind,
    pub value: ValueKind,
}

impl Node {
    /// Nom affiché : celui donné au module, ou celui de son type.
    pub fn title(&self) -> &str {
        self.label.as_deref().unwrap_or(self.kind.label())
    }

    fn is_group(&self) -> bool {
        self.kind == ModuleKind::SubPatch
    }

    /// Connecteurs d'entrée (`true`) ou de sortie d'un groupe.
    fn connectors(&self, input: bool) -> impl Iterator<Item = &Connector> {
        self.inner()
            .into_iter()
            .flat_map(|inner| inner.connectors.iter())
            .filter(move |connector| connector.input == input)
    }

    /// Nombre d'entrées : prises de réglage ou connecteurs, et prise qui
    /// coupe le module, compris.
    pub fn input_count(&self) -> usize {
        self.mute_input() + 1
    }

    /// Rang de la prise qui coupe le module ou le groupe, la dernière.
    pub fn mute_input(&self) -> usize {
        if self.is_group() {
            self.connectors(true).count()
        } else {
            self.kind.mute_input()
        }
    }

    /// Nombre de sorties, connecteurs compris.
    pub fn output_count(&self) -> usize {
        if self.is_group() {
            self.connectors(false).count()
        } else {
            self.kind.outputs().len()
        }
    }

    /// Description de l'entrée `index`.
    pub fn input(&self, index: usize) -> Option<PortInfo> {
        if self.is_group() && index != self.mute_input() {
            return self.exposed(self.connectors(true).nth(index)?);
        }
        if self.is_group() {
            return Some(PortInfo {
                id: MUTE.id.to_owned(),
                label: MUTE.label.to_owned(),
                kind: MUTE.kind,
                value: MUTE.value,
            });
        }
        let port = self.kind.input_port(index)?;
        Some(PortInfo {
            id: self.kind.input_id(index)?,
            label: port.label.to_owned(),
            kind: port.kind,
            value: port.value,
        })
    }

    /// Description de la sortie `index`.
    pub fn output(&self, index: usize) -> Option<PortInfo> {
        if self.is_group() {
            return self.exposed(self.connectors(false).nth(index)?);
        }
        let port = self.kind.outputs().get(index)?;
        Some(PortInfo {
            id: port.id.to_owned(),
            label: port.label.to_owned(),
            kind: port.kind,
            value: port.value,
        })
    }

    /// Port du groupe que forme `connector` : il porte le nom du module
    /// intérieur et celui de sa prise.
    fn exposed(&self, connector: &Connector) -> Option<PortInfo> {
        let inner = self.inner()?;
        let node = inner.node(connector.port.node)?;
        let port = if connector.input {
            node.input(node.input_index(&connector.port.port)?)?
        } else {
            node.output(node.output_index(&connector.port.port)?)?
        };
        Some(PortInfo {
            id: connector.id.clone(),
            label: format!("{} · {}", node.title(), port.label),
            kind: port.kind,
            value: port.value,
        })
    }

    /// Rang de l'entrée désignée par `id`.
    pub fn input_index(&self, id: &str) -> Option<usize> {
        if self.is_group() {
            self.connectors(true)
                .position(|c| c.id == id)
                .or_else(|| (id == MUTE_PORT).then(|| self.mute_input()))
        } else {
            self.kind.input_index(id)
        }
    }

    /// Rang de la sortie désignée par `id`.
    pub fn output_index(&self, id: &str) -> Option<usize> {
        if self.is_group() {
            self.connectors(false).position(|c| c.id == id)
        } else {
            self.kind.output_index(id)
        }
    }

    /// Le module n'est pas calculé : il est coupé ou contourné.
    pub fn is_off(&self) -> bool {
        self.muted || self.bypassed
    }

    /// Chemins du son quand le module est contourné : rang d'une entrée
    /// audio, rang de la sortie audio qui la répète. Vide pour un module
    /// qu'on ne peut pas contourner, faute d'entrée ou de sortie audio.
    ///
    /// La première entrée va à la première sortie, la deuxième à la
    /// deuxième… ; quand il manque des entrées, la dernière sert encore : un
    /// son mono va à gauche et à droite. Un mixeur additionne ses entrées,
    /// le panoramique 5.1 ne joue que devant, et la détection d'un
    /// compresseur ne s'entend pas.
    pub fn bypass_routes(&self) -> Vec<(usize, usize)> {
        let audio = Some(SignalKind::Audio);
        let inputs: Vec<usize> = (0..self.input_count())
            .filter(|&input| self.input_kind(input) == audio)
            .collect();
        let outputs = (0..self.output_count()).filter(|&output| self.output_kind(output) == audio);
        let Some(&last) = inputs.last() else {
            return Vec::new();
        };
        match self.kind {
            ModuleKind::Mixer => inputs.into_iter().map(|input| (input, 0)).collect(),
            ModuleKind::SurroundPan => outputs.take(2).map(|output| (last, output)).collect(),
            _ => outputs
                .enumerate()
                .map(|(rank, output)| (*inputs.get(rank).unwrap_or(&last), output))
                .collect(),
        }
    }

    /// Type du signal de l'entrée `index`.
    pub fn input_kind(&self, index: usize) -> Option<SignalKind> {
        if self.is_group() {
            self.input(index).map(|port| port.kind)
        } else {
            self.kind.input_port(index).map(|port| port.kind)
        }
    }

    /// Type du signal de la sortie `index`.
    pub fn output_kind(&self, index: usize) -> Option<SignalKind> {
        if self.is_group() {
            self.output(index).map(|port| port.kind)
        } else {
            self.kind.outputs().get(index).map(|port| port.kind)
        }
    }
}

impl Patch {
    /// La sortie `from` donne la hauteur des notes d'une source de notes
    /// (clavier, séquenceur, piano roll, motif), directement ou par un
    /// connecteur de groupe.
    pub fn plays_pitch(&self, from: &PortRef) -> bool {
        let Some(node) = self.node(from.node) else {
            return false;
        };
        match node.kind {
            ModuleKind::Keyboard
            | ModuleKind::MidiInput
            | ModuleKind::Sequencer
            | ModuleKind::PianoRoll
            | ModuleKind::Pattern
            | ModuleKind::Transcriber => from.port == "pitch",
            ModuleKind::SubPatch => node.inner().is_some_and(|inner| {
                inner
                    .connectors
                    .iter()
                    .any(|c| !c.input && c.id == from.port && inner.plays_pitch(&c.port))
            }),
            _ => false,
        }
    }

    /// Modules dont la hauteur des notes arrive sur l'entrée `to`. À partir
    /// de deux, leurs hauteurs s'additionnent : l'un transpose l'autre. Un
    /// module coupé n'y compte pas.
    pub fn pitch_sources(&self, to: &PortRef) -> Vec<NodeId> {
        self.cables
            .iter()
            .filter(|c| &c.to == to && self.plays_pitch(&c.from))
            .map(|c| c.from.node)
            .filter(|&id| self.node(id).is_some_and(|node| !node.is_off()))
            .collect()
    }

    /// Prises montrées sur le groupe qui contient ce patch.
    pub fn connectors(&self) -> &[Connector] {
        &self.connectors
    }

    /// Connecteur qui montre la prise `port`, s'il y en a un.
    pub fn connector_of(&self, port: &PortRef, input: bool) -> Option<&Connector> {
        self.connectors
            .iter()
            .find(|c| c.input == input && &c.port == port)
    }

    /// Vérifie que `port` est une entrée (`input`) ou une sortie d'un module.
    fn check_exposable(&self, port: &PortRef, input: bool) -> Result<(), PatchError> {
        let node = self
            .node(port.node)
            .ok_or(PatchError::UnknownNode(port.node))?;
        let found = if input {
            node.input_index(&port.port)
        } else {
            node.output_index(&port.port)
        };
        match (found, input) {
            (Some(_), _) => Ok(()),
            (None, true) => Err(PatchError::UnknownInput {
                node: port.node,
                port: port.port.clone(),
            }),
            (None, false) => Err(PatchError::UnknownOutput {
                node: port.node,
                port: port.port.clone(),
            }),
        }
    }

    /// Montre la prise `port` sur le groupe qui contient ce patch. Renvoie
    /// l'identifiant du connecteur : « in1 », « out1 »… ou celui qui la
    /// montrait déjà.
    pub fn expose(&mut self, port: PortRef, input: bool) -> Result<String, PatchError> {
        if let Some(connector) = self.connector_of(&port, input) {
            return Ok(connector.id.clone());
        }
        self.check_exposable(&port, input)?;
        let prefix = if input { "in" } else { "out" };
        let id = (1..)
            .map(|n| format!("{prefix}{n}"))
            .find(|id| self.connectors.iter().all(|c| &c.id != id))
            .expect("il reste toujours un numéro libre");
        self.connectors.push(Connector {
            id: id.clone(),
            port,
            input,
        });
        Ok(id)
    }

    /// Ajoute un connecteur dont l'identifiant est choisi.
    pub(crate) fn add_connector(&mut self, connector: Connector) -> Result<(), PatchError> {
        self.check_exposable(&connector.port, connector.input)?;
        let taken = connector.id == MUTE_PORT
            || self.connectors.iter().any(|c| c.id == connector.id)
            || self
                .connector_of(&connector.port, connector.input)
                .is_some();
        if taken {
            return Err(PatchError::InvalidConnector(connector.id));
        }
        self.connectors.push(connector);
        Ok(())
    }

    /// Cesse de montrer la prise `port` sur le groupe. Les câbles branchés
    /// sur ce port du groupe, dans le patch qui le contient, disparaissent
    /// au prochain [`Patch::prune_connectors`] de ce patch. Renvoie `false`
    /// si la prise n'était pas montrée.
    pub fn unexpose(&mut self, port: &PortRef, input: bool) -> bool {
        let before = self.connectors.len();
        self.connectors
            .retain(|c| c.input != input || &c.port != port);
        self.connectors.len() != before
    }

    /// Retire, à tous les niveaux, les connecteurs dont la prise n'existe
    /// plus, puis les câbles branchés sur un port de groupe disparu. Un
    /// niveau ne voit pas les câbles de celui qui le contient : c'est au
    /// patch principal de faire ce ménage. Renvoie `true` si quelque chose a
    /// été retiré.
    pub fn prune_connectors(&mut self) -> bool {
        let mut pruned = false;
        for node in &mut self.nodes {
            if let Some(inner) = node.inner.as_deref_mut() {
                pruned |= inner.prune_connectors();
            }
        }
        let connectors = std::mem::take(&mut self.connectors);
        let count = connectors.len();
        self.connectors = connectors
            .into_iter()
            .filter(|c| self.check_exposable(&c.port, c.input).is_ok())
            .collect();
        pruned |= self.connectors.len() != count;
        let cables = std::mem::take(&mut self.cables);
        let count = cables.len();
        self.cables = cables
            .into_iter()
            .filter(|cable| self.check_cable(cable).is_ok())
            .collect();
        pruned || self.cables.len() != count
    }

    /// Vérifie les connecteurs : chacun désigne une prise existante, sous un
    /// identifiant qui lui est propre.
    pub(crate) fn check_connectors(&self) -> Result<(), PatchError> {
        for (index, connector) in self.connectors.iter().enumerate() {
            let before = &self.connectors[..index];
            let clash = before.iter().any(|c| {
                c.id == connector.id || (c.input == connector.input && c.port == connector.port)
            });
            if clash || connector.id.is_empty() {
                return Err(PatchError::InvalidConnector(connector.id.clone()));
            }
            self.check_exposable(&connector.port, connector.input)?;
        }
        Ok(())
    }

    /// Remplace les modules « Entrées » et « Sorties » d'un ancien groupe
    /// par des connecteurs sur les prises qu'ils alimentaient.
    pub(crate) fn lift_boundaries(&mut self) -> Lifted {
        let mut lifted = Lifted::default();
        let kind = |patch: &Patch, id: NodeId| patch.node(id).map(|n| n.kind);
        // Rang d'un port de frontière : « out2 » d'« Entrées » reçoit ce qui
        // arrivait sur « in2 » du groupe, et inversement pour « Sorties ».
        let rank = |port: &str| port.trim_start_matches(char::is_alphabetic).to_owned();
        for cable in self.cables.clone() {
            let (from, to) = (kind(self, cable.from.node), kind(self, cable.to.node));
            let old_input = format!("in{}", rank(&cable.from.port));
            let old_output = format!("out{}", rank(&cable.to.port));
            match (from, to) {
                (Some(ModuleKind::SubInput), Some(ModuleKind::SubOutput)) => {
                    lifted.through.push((old_input, old_output));
                }
                (Some(ModuleKind::SubInput), _) => {
                    if let Some(id) = self.lift(&old_input, cable.to, true) {
                        lifted.ports.entry(old_input).or_default().push(id);
                    }
                }
                (_, Some(ModuleKind::SubOutput)) => {
                    if let Some(id) = self.lift(&old_output, cable.from, false) {
                        lifted.ports.entry(old_output).or_default().push(id);
                    }
                }
                _ => {}
            }
        }
        let boundaries: Vec<NodeId> = self
            .nodes
            .iter()
            .filter(|n| n.kind.is_boundary())
            .map(|n| n.id)
            .collect();
        self.nodes.retain(|n| !boundaries.contains(&n.id));
        self.cables
            .retain(|c| !boundaries.contains(&c.from.node) && !boundaries.contains(&c.to.node));
        lifted
    }

    /// Connecteur qui remplace l'ancien port `old` : il en garde le nom
    /// quand il est libre.
    fn lift(&mut self, old: &str, port: PortRef, input: bool) -> Option<String> {
        if let Some(connector) = self.connector_of(&port, input) {
            return Some(connector.id.clone());
        }
        let connector = Connector {
            id: old.to_owned(),
            port: port.clone(),
            input,
        };
        match self.add_connector(connector) {
            Ok(()) => Some(old.to_owned()),
            Err(_) => self.expose(port, input).ok(),
        }
    }
}

/// Ce que deviennent les ports d'un ancien groupe quand ses modules
/// « Entrées » et « Sorties » laissent place à des connecteurs.
#[derive(Default)]
pub(crate) struct Lifted {
    /// Pour chaque ancien port du groupe (« in1 », « out2 »), les
    /// connecteurs qui le remplacent.
    ports: HashMap<String, Vec<String>>,
    /// Anciens ports reliés directement l'un à l'autre : (entrée, sortie).
    through: Vec<(String, String)>,
}

impl Lifted {
    /// Rebranche, dans le patch qui contient le groupe `group`, les câbles
    /// de ses anciens ports sur les connecteurs qui les remplacent.
    pub(crate) fn rewire(&self, group: NodeId, cables: &mut Vec<Cable>) {
        let old = std::mem::take(cables);
        let ends = |end: &PortRef| -> Vec<PortRef> {
            if end.node != group {
                return vec![end.clone()];
            }
            self.ports
                .get(&end.port)
                .into_iter()
                .flatten()
                .map(|id| PortRef::new(group, id))
                .collect()
        };
        let mut push = |cable: Cable| {
            if !cables.contains(&cable) {
                cables.push(cable);
            }
        };
        for cable in &old {
            for from in ends(&cable.from) {
                for to in ends(&cable.to) {
                    push(Cable {
                        from: from.clone(),
                        to,
                    });
                }
            }
        }
        for (input, output) in &self.through {
            let sources = old
                .iter()
                .filter(|c| c.to.node == group && &c.to.port == input);
            for source in sources {
                let targets = old
                    .iter()
                    .filter(|c| c.from.node == group && &c.from.port == output);
                for target in targets {
                    push(Cable {
                        from: source.from.clone(),
                        to: target.to.clone(),
                    });
                }
            }
        }
    }
}
