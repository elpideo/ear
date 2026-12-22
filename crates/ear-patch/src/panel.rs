//! Panneaux : des cadres nommés qui situent des modules sur le plan de
//! travail. Ils ne changent rien au son.

use serde::{Deserialize, Serialize};

use crate::{NodeId, Patch};

/// Cadre nommé autour de modules d'un même niveau. Un module peut être dans
/// plusieurs panneaux.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Panel {
    pub name: String,
    /// Modules encadrés ; jamais vide.
    pub nodes: Vec<NodeId>,
}

impl Patch {
    /// Panneaux de ce niveau.
    pub fn panels(&self) -> &[Panel] {
        &self.panels
    }

    /// Encadre les modules `ids` d'un nouveau panneau, nommé « Panneau N ».
    /// Renvoie son rang ; `None` si aucun de ces modules n'existe.
    pub fn add_panel(&mut self, ids: &[NodeId]) -> Option<usize> {
        let nodes = self.known(ids);
        if nodes.is_empty() {
            return None;
        }
        let taken = |name: &str| self.panels.iter().any(|panel| panel.name == name);
        let name = (1..)
            .map(|number| format!("Panneau {number}"))
            .find(|name| !taken(name))?;
        self.panels.push(Panel { name, nodes });
        Some(self.panels.len() - 1)
    }

    /// Ajoute les modules `ids` au panneau `panel`. Renvoie `true` s'il a
    /// changé.
    pub fn add_to_panel(&mut self, panel: usize, ids: &[NodeId]) -> bool {
        let nodes = self.known(ids);
        let Some(panel) = self.panels.get_mut(panel) else {
            return false;
        };
        let before = panel.nodes.len();
        for id in nodes {
            if !panel.nodes.contains(&id) {
                panel.nodes.push(id);
            }
        }
        panel.nodes.len() != before
    }

    /// Sort les modules `ids` de tous leurs panneaux ; un panneau vidé
    /// disparaît. Renvoie `true` si un panneau a changé.
    pub fn leave_panels(&mut self, ids: &[NodeId]) -> bool {
        let before = self.panels.clone();
        for panel in &mut self.panels {
            panel.nodes.retain(|id| !ids.contains(id));
        }
        self.panels.retain(|panel| !panel.nodes.is_empty());
        self.panels != before
    }

    /// Renomme le panneau `panel`. Renvoie `true` si son nom a changé.
    pub fn rename_panel(&mut self, panel: usize, name: &str) -> bool {
        match self.panels.get_mut(panel) {
            Some(panel) if panel.name != name => {
                name.clone_into(&mut panel.name);
                true
            }
            _ => false,
        }
    }

    /// Ceux de `ids` qui sont des modules de ce niveau, sans doublon.
    fn known(&self, ids: &[NodeId]) -> Vec<NodeId> {
        let mut known = Vec::new();
        for &id in ids {
            if self.node(id).is_some() && !known.contains(&id) {
                known.push(id);
            }
        }
        known
    }

    /// Retire des panneaux les modules disparus, et les panneaux vidés.
    pub(crate) fn prune_panels(&mut self) {
        let nodes = &self.nodes;
        for panel in &mut self.panels {
            panel
                .nodes
                .retain(|id| nodes.iter().any(|node| node.id == *id));
        }
        self.panels.retain(|panel| !panel.nodes.is_empty());
    }

    /// Dans chaque panneau, remplace les modules `old` par `new`, une fois.
    pub(crate) fn swap_in_panels(&mut self, old: &[NodeId], new: &[NodeId]) {
        for panel in &mut self.panels {
            if !panel.nodes.iter().any(|id| old.contains(id)) {
                continue;
            }
            panel.nodes.retain(|id| !old.contains(id));
            for &id in new {
                if !panel.nodes.contains(&id) {
                    panel.nodes.push(id);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ModuleKind;

    fn three() -> (Patch, [NodeId; 3]) {
        let mut patch = Patch::new();
        let ids = [0.0, 200.0, 400.0].map(|x| patch.add_node(ModuleKind::Lfo, [x, 0.0]));
        (patch, ids)
    }

    #[test]
    fn a_module_can_stand_in_several_panels_and_leave_them_all() {
        let (mut patch, [a, b, c]) = three();
        assert_eq!(patch.add_panel(&[a, b, a, NodeId(99)]), Some(0));
        assert_eq!(patch.add_panel(&[b, c]), Some(1));
        assert_eq!(patch.add_panel(&[NodeId(99)]), None);
        let names: Vec<&str> = patch.panels().iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Panneau 1", "Panneau 2"]);
        assert_eq!(patch.panels()[0].nodes, [a, b]);

        assert!(patch.add_to_panel(0, &[c]));
        assert!(!patch.add_to_panel(0, &[c]), "il y est déjà");
        assert!(!patch.add_to_panel(7, &[c]));
        assert!(patch.rename_panel(1, "Voix"));
        assert!(!patch.rename_panel(1, "Voix"));
        assert_eq!(Patch::from_json(&patch.to_json()).unwrap(), patch);

        // B sort des deux ; le second, vidé par C, disparaît.
        assert!(patch.leave_panels(&[b]));
        assert_eq!(patch.panels()[0].nodes, [a, c]);
        assert_eq!(patch.panels()[1].nodes, [c]);
        assert!(patch.leave_panels(&[c]));
        assert_eq!(patch.panels().len(), 1);
        assert!(!patch.leave_panels(&[c]));
    }

    #[test]
    fn a_removed_module_leaves_its_panels() {
        let (mut patch, [a, b, _]) = three();
        patch.add_panel(&[a, b]);
        patch.add_panel(&[b]);
        patch.remove_node(b).unwrap();
        assert_eq!(patch.panels().len(), 1);
        assert_eq!(patch.panels()[0].nodes, [a]);
        // Un patch sans panneau ne les écrit pas.
        patch.remove_node(a).unwrap();
        assert!(!patch.to_json().contains("panels"));
    }

    #[test]
    fn a_group_takes_the_place_of_its_modules_in_their_panels() {
        let (mut patch, [a, b, c]) = three();
        patch.add_panel(&[a, b]);
        patch.add_panel(&[c]);
        let group = patch.group(&[a, c]).unwrap();
        assert_eq!(patch.panels()[0].nodes, [b, group]);
        assert_eq!(patch.panels()[1].nodes, [group]);
        // Dégroupé, ses modules y reviennent.
        let back = patch.ungroup(group).unwrap();
        assert_eq!(patch.panels()[0].nodes, [vec![b], back.clone()].concat());
        assert_eq!(patch.panels()[1].nodes, back);
        assert_eq!(patch.validate(), Ok(()));
    }
}
