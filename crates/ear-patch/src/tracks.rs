//! Groupes de pistes de la frise, et boutons de la « Box ».
//!
//! Une piste est une source du morceau (motif, percussions, piano roll,
//! séquenceur, bande son), désignée par les groupes de modules à traverser
//! puis par son module. Des pistes réunies en groupe reçoivent ensemble les
//! départs du groupe : ses mesures, posées dans la frise, et son bouton de
//! la « Box ». Un groupe ne contient que des pistes, jamais un autre groupe,
//! et une piste n'est que dans un groupe.

use serde::{Deserialize, Serialize};

use crate::{Cues, Node, NodeId, Patch};

/// Ce qui désigne une piste : les groupes de modules à traverser depuis le
/// patch principal, puis le module.
pub type TrackKey = Vec<NodeId>;

/// Groupe de pistes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrackGroup {
    /// Numéro du groupe, jamais repris tant qu'il existe.
    pub id: u32,
    pub name: String,
    /// Ses pistes, de haut en bas.
    #[serde(default)]
    pub tracks: Vec<TrackKey>,
    /// Mesures où le départ du groupe est donné (voir [`Cues`]).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    cues: String,
    /// Le départ du groupe est tenu : son bouton de la « Box » est allumé.
    #[serde(default, skip_serializing_if = "is_false")]
    pub live: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl TrackGroup {
    /// Mesures où le départ du groupe est donné.
    pub fn cues(&self) -> Cues {
        Cues::parse(&self.cues).unwrap_or_default()
    }
}

/// Bouton de la « Box » : un groupe, ou une piste qui n'est dans aucun.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BoxSlot {
    Group(u32),
    Track(TrackKey),
}

/// Départs qu'une piste reçoit d'ailleurs que de son module : de son groupe,
/// ou de son bouton de la « Box ».
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TrackStart {
    /// Mesures où le départ est donné d'avance.
    pub zones: Cues,
    /// Le départ est tenu.
    pub launch: bool,
}

impl Patch {
    /// Module au bout de `key`.
    pub fn track_node(&self, key: &[NodeId]) -> Option<&Node> {
        let (id, path) = key.split_last()?;
        self.subpatch(path)?.node(*id)
    }

    /// Fait attendre son départ à la piste `key` : sans cela, elle
    /// tournerait en boucle sans écouter personne.
    fn make_track_wait(&mut self, key: &[NodeId]) {
        if let Some((id, path)) = key.split_last()
            && let Some(level) = self.subpatch_mut(path)
        {
            let _ = level.set_param(*id, "cued", 1.0);
        }
    }

    /// Groupes de pistes, dans l'ordre de leur création.
    pub fn track_groups(&self) -> &[TrackGroup] {
        &self.track_groups
    }

    pub fn track_group(&self, id: u32) -> Option<&TrackGroup> {
        self.track_groups.iter().find(|group| group.id == id)
    }

    fn track_group_mut(&mut self, id: u32) -> Option<&mut TrackGroup> {
        self.track_groups.iter_mut().find(|group| group.id == id)
    }

    /// Groupe de la piste `key`, si elle en a un.
    pub fn group_of_track(&self, key: &[NodeId]) -> Option<&TrackGroup> {
        let has = |group: &&TrackGroup| group.tracks.iter().any(|track| track == key);
        self.track_groups.iter().find(has)
    }

    /// Retire `key` des groupes, sans toucher aux groupes vidés.
    fn take_track(&mut self, key: &[NodeId]) -> bool {
        let mut taken = false;
        for group in &mut self.track_groups {
            let before = group.tracks.len();
            group.tracks.retain(|track| track != key);
            taken |= group.tracks.len() != before;
        }
        taken
    }

    /// Un groupe sans piste disparaît.
    fn drop_empty_groups(&mut self) {
        self.track_groups.retain(|group| !group.tracks.is_empty());
        let groups = &self.track_groups;
        self.box_order.retain(|slot| match slot {
            BoxSlot::Group(id) => groups.iter().any(|group| group.id == *id),
            BoxSlot::Track(_) => true,
        });
    }

    /// Réunit ces pistes dans un nouveau groupe, nommé « Groupe 1 »,
    /// « Groupe 2 »… ; elles quittent le leur, et attendent désormais leur
    /// départ. Renvoie le numéro du groupe ; `None` sans piste connue.
    pub fn group_tracks(&mut self, keys: &[TrackKey]) -> Option<u32> {
        let mut tracks: Vec<TrackKey> = Vec::new();
        for key in keys {
            if self.track_node(key).is_some() && !tracks.contains(key) {
                tracks.push(key.clone());
            }
        }
        if tracks.is_empty() {
            return None;
        }
        for key in &tracks {
            self.take_track(key);
            self.make_track_wait(key);
            self.launched.retain(|other| other != key);
        }
        self.drop_empty_groups();
        let id = self.track_groups.iter().map(|group| group.id).max();
        let id = id.map_or(1, |id| id + 1);
        let taken = |name: &str| self.track_groups.iter().any(|group| group.name == name);
        let name = (1u32..)
            .map(|rank| format!("Groupe {rank}"))
            .find(|name| !taken(name))
            .unwrap_or_default();
        self.track_groups.push(TrackGroup {
            id,
            name,
            tracks,
            cues: String::new(),
            live: false,
        });
        Some(id)
    }

    /// Ajoute la piste `key` au groupe `id`, devant sa piste de rang `at`
    /// (à la fin sans rang) ; elle quitte le sien, et attend désormais son
    /// départ. Renvoie `false` si le groupe ou la piste n'existe pas.
    pub fn add_track_to_group(&mut self, id: u32, key: &[NodeId], at: Option<usize>) -> bool {
        if self.track_group(id).is_none() || self.track_node(key).is_none() {
            return false;
        }
        self.take_track(key);
        self.make_track_wait(key);
        self.launched.retain(|other| other != key);
        if let Some(group) = self.track_group_mut(id) {
            let at = at.unwrap_or(group.tracks.len()).min(group.tracks.len());
            group.tracks.insert(at, key.to_vec());
        }
        self.drop_empty_groups();
        true
    }

    /// Sort la piste `key` de son groupe ; un groupe vidé disparaît. Renvoie
    /// `false` si elle n'était dans aucun.
    pub fn ungroup_track(&mut self, key: &[NodeId]) -> bool {
        let taken = self.take_track(key);
        self.drop_empty_groups();
        taken
    }

    /// Défait le groupe `id` : ses pistes restent, seules.
    pub fn remove_track_group(&mut self, id: u32) -> bool {
        let before = self.track_groups.len();
        self.track_groups.retain(|group| group.id != id);
        self.drop_empty_groups();
        self.track_groups.len() != before
    }

    /// Renomme le groupe `id` ; un nom vide est refusé.
    pub fn rename_track_group(&mut self, id: u32, name: &str) -> bool {
        let name = name.trim();
        match self.track_group_mut(id) {
            Some(group) if !name.is_empty() => {
                group.name = name.to_owned();
                true
            }
            _ => false,
        }
    }

    /// Pose les départs du groupe `id`.
    pub fn set_track_group_cues(&mut self, id: u32, cues: &Cues) -> bool {
        match self.track_group_mut(id) {
            Some(group) => {
                group.cues = cues.write();
                true
            }
            None => false,
        }
    }

    /// Tient le départ du groupe `id`, ou le lâche.
    pub fn set_track_group_live(&mut self, id: u32, live: bool) -> bool {
        match self.track_group_mut(id) {
            Some(group) => {
                group.live = live;
                true
            }
            None => false,
        }
    }

    /// Range les pistes du groupe `id` dans cet ordre ; celles qu'il n'a pas
    /// sont ignorées, celles qui manquent suivent.
    pub fn set_track_group_order(&mut self, id: u32, order: &[TrackKey]) {
        if let Some(group) = self.track_group_mut(id) {
            let rank = |key: &TrackKey| order.iter().position(|other| other == key);
            group
                .tracks
                .sort_by_key(|key| rank(key).unwrap_or(usize::MAX));
        }
    }

    /// Pistes sans groupe dont le départ est tenu depuis la « Box ».
    pub fn launched(&self) -> &[TrackKey] {
        &self.launched
    }

    /// Tient le départ de la piste `key` depuis la « Box », ou le lâche.
    /// Tenu, elle attend désormais son départ.
    pub fn launch_track(&mut self, key: &[NodeId], launch: bool) {
        self.launched.retain(|other| other != key);
        if launch && self.track_node(key).is_some() {
            self.make_track_wait(key);
            self.launched.push(key.to_vec());
        }
    }

    /// Ordre choisi des boutons de la « Box » ; les autres suivent.
    pub fn box_order(&self) -> &[BoxSlot] {
        &self.box_order
    }

    pub fn set_box_order(&mut self, order: Vec<BoxSlot>) {
        self.box_order = order;
    }

    /// Départs que la piste `key` reçoit de son groupe ou de son bouton de
    /// la « Box » ; `None` si elle n'a ni l'un ni l'autre.
    pub fn track_start(&self, key: &[NodeId]) -> Option<TrackStart> {
        if let Some(group) = self.group_of_track(key) {
            return Some(TrackStart {
                zones: group.cues(),
                launch: group.live,
            });
        }
        self.launched
            .iter()
            .any(|other| other == key)
            .then(|| TrackStart {
                zones: Cues::default(),
                launch: true,
            })
    }

    /// Module de ce patch qui tient la place du module `id` de `old`.
    ///
    /// `names` sont les noms que le script de ce patch donne à ses modules.
    /// Un script tiré de celui de `old` en garde les noms (« pattern2 »…) :
    /// le module se retrouve au sien, et un nom disparu dit que le module a
    /// été retiré. Sans nom repris (un script écrit à la main, ou un groupe
    /// de modules), c'est le module du même type et du même nom s'il n'y en
    /// a qu'un, sinon celui du même type et du même rang parmi ceux de ce
    /// type.
    fn counterpart(&self, old: &Patch, id: NodeId, names: &[(String, NodeId)]) -> Option<NodeId> {
        let node = old.node(id)?;
        let old_names = crate::script::names_of(old);
        let kept = |(name, _): &&(String, NodeId)| old_names.iter().any(|(_, old)| old == name);
        if names.iter().any(|entry| kept(&entry)) {
            let (_, name) = old_names.iter().find(|(known, _)| *known == id)?;
            let (_, found) = names.iter().find(|(other, _)| other == name)?;
            return self
                .node(*found)
                .is_some_and(|n| n.kind == node.kind)
                .then_some(*found);
        }
        let same = |other: &&Node| other.kind == node.kind;
        if node.label.is_some() {
            let named = |other: &&Node| same(other) && other.label == node.label;
            let mut found = self.nodes().iter().filter(named);
            if let (Some(only), None) = (found.next(), found.next())
                && old.nodes().iter().filter(named).count() == 1
            {
                return Some(only.id);
            }
        }
        let rank = old.nodes().iter().filter(same).position(|n| n.id == id)?;
        self.nodes().iter().filter(same).nth(rank).map(|n| n.id)
    }

    /// La piste `key` de `old`, dans ce patch.
    fn track_counterpart(
        &self,
        old: &Patch,
        key: &[NodeId],
        names: &[(String, NodeId)],
    ) -> Option<TrackKey> {
        let (&first, rest) = key.split_first()?;
        let id = self.counterpart(old, first, names)?;
        let mut found = vec![id];
        if !rest.is_empty() {
            let inner = self.node(id)?.inner()?;
            let old_inner = old.node(first)?.inner()?;
            found.extend(inner.track_counterpart(old_inner, rest, &[])?);
        }
        Some(found)
    }

    /// Reprend de `old` ce qu'un script ne dit pas : les groupes de pistes,
    /// leurs départs, les boutons allumés et l'ordre de la « Box », et
    /// l'ordre des pistes de la frise. `names` : les noms du script (voir
    /// [`crate::from_script_named`]). Une piste qui n'a plus son module est
    /// oubliée.
    pub fn adopt_tracks(&mut self, old: &Patch, names: &[(String, NodeId)]) {
        let found = |keys: &[TrackKey]| -> Vec<TrackKey> {
            let mut all: Vec<TrackKey> = Vec::new();
            for key in keys {
                if let Some(key) = self.track_counterpart(old, key, names)
                    && !all.contains(&key)
                {
                    all.push(key);
                }
            }
            all
        };
        let groups: Vec<TrackGroup> = old
            .track_groups
            .iter()
            .map(|group| TrackGroup {
                tracks: found(&group.tracks),
                ..group.clone()
            })
            .collect();
        let launched = found(&old.launched);
        let order = found(old.track_order());
        let slots: Vec<BoxSlot> = old
            .box_order
            .iter()
            .filter_map(|slot| match slot {
                BoxSlot::Group(id) => Some(BoxSlot::Group(*id)),
                BoxSlot::Track(key) => self.track_counterpart(old, key, names).map(BoxSlot::Track),
            })
            .collect();
        self.track_groups = groups;
        self.launched = launched;
        self.box_order = slots;
        self.set_track_order(order);
        self.prune_tracks();
    }

    /// Oublie les pistes dont le module n'existe plus, et les groupes ainsi
    /// vidés. Renvoie `true` si quelque chose a été oublié.
    pub fn prune_tracks(&mut self) -> bool {
        let before = (
            self.track_groups.clone(),
            self.launched.clone(),
            self.box_order.clone(),
        );
        let mut groups = std::mem::take(&mut self.track_groups);
        for group in &mut groups {
            group.tracks.retain(|key| self.track_node(key).is_some());
        }
        self.track_groups = groups;
        let mut launched = std::mem::take(&mut self.launched);
        launched.retain(|key| self.track_node(key).is_some());
        self.launched = launched;
        let mut order = std::mem::take(&mut self.box_order);
        order.retain(|slot| match slot {
            BoxSlot::Track(key) => self.track_node(key).is_some(),
            BoxSlot::Group(_) => true,
        });
        self.box_order = order;
        self.drop_empty_groups();
        before
            != (
                self.track_groups.clone(),
                self.launched.clone(),
                self.box_order.clone(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ModuleKind;

    fn song() -> (Patch, [TrackKey; 3]) {
        let mut patch = Patch::new();
        let keys = [0.0, 300.0, 600.0].map(|y| vec![patch.add_node(ModuleKind::Pattern, [0.0, y])]);
        (patch, keys)
    }

    #[test]
    fn tracks_are_grouped_and_a_track_has_one_group_at_most() {
        let (mut patch, [bass, lead, drums]) = song();
        let cued = |patch: &Patch, key: &TrackKey| patch.track_node(key).unwrap().is_cued();
        assert!(!cued(&patch, &bass));
        let first = patch.group_tracks(&[bass.clone(), lead.clone()]).unwrap();
        assert_eq!(patch.track_group(first).unwrap().name, "Groupe 1");
        // Une piste groupée attend son départ.
        assert!(cued(&patch, &bass) && cued(&patch, &lead) && !cued(&patch, &drums));
        assert_eq!(
            patch.group_of_track(&lead).map(|group| group.id),
            Some(first)
        );
        assert!(patch.group_of_track(&drums).is_none());
        // Elle change de groupe ; glissée devant une autre, elle s'y range.
        let second = patch.group_tracks(std::slice::from_ref(&drums)).unwrap();
        assert_eq!(patch.track_group(second).unwrap().name, "Groupe 2");
        assert!(patch.add_track_to_group(second, &lead, Some(0)));
        assert_eq!(
            patch.track_group(second).unwrap().tracks,
            [lead.clone(), drums.clone()]
        );
        assert_eq!(patch.track_group(first).unwrap().tracks.len(), 1);
        // Un groupe vidé disparaît.
        assert!(patch.ungroup_track(&bass));
        assert!(patch.track_group(first).is_none());
        assert!(!patch.ungroup_track(&bass));
        assert!(patch.rename_track_group(second, " Refrain "));
        assert!(!patch.rename_track_group(second, "  "));
        assert_eq!(patch.track_group(second).unwrap().name, "Refrain");
        // Rien pour une piste qui n'existe pas.
        assert!(patch.group_tracks(&[vec![NodeId(99)]]).is_none());
        assert!(!patch.add_track_to_group(second, &[NodeId(99)], None));
        // Défait, le groupe laisse ses pistes.
        assert!(patch.remove_track_group(second));
        assert!(patch.track_groups().is_empty());
        assert!(cued(&patch, &lead));
    }

    #[test]
    fn a_track_gets_the_cues_of_its_group_or_of_its_button() {
        let (mut patch, [bass, lead, drums]) = song();
        assert_eq!(patch.track_start(&bass), None);
        let group = patch.group_tracks(&[bass.clone(), lead.clone()]).unwrap();
        patch.set_track_group_cues(group, &Cues::parse("3-4").unwrap());
        let start = patch.track_start(&lead).unwrap();
        assert_eq!((start.zones.write().as_str(), start.launch), ("3-4", false));
        patch.set_track_group_live(group, true);
        assert!(patch.track_start(&bass).unwrap().launch);
        // Une piste seule, lancée depuis la « Box » : elle attend désormais.
        patch.launch_track(&drums, true);
        assert!(patch.track_node(&drums).unwrap().is_cued());
        assert!(patch.track_start(&drums).unwrap().launch);
        patch.launch_track(&drums, false);
        assert_eq!(patch.track_start(&drums), None);
        // Tout cela se relit.
        patch.launch_track(&drums, true);
        patch.set_box_order(vec![BoxSlot::Track(drums.clone()), BoxSlot::Group(group)]);
        let read = Patch::from_json(&patch.to_json()).unwrap();
        assert_eq!(read, patch);
        // Un module supprimé emporte sa piste, et le groupe qu'il vide.
        patch.remove_node(drums[0]).unwrap();
        patch.remove_node(bass[0]).unwrap();
        assert!(patch.prune_tracks());
        assert!(!patch.prune_tracks());
        assert_eq!(patch.track_group(group).unwrap().tracks.len(), 1);
        assert!(patch.launched().is_empty());
        assert_eq!(patch.box_order(), [BoxSlot::Group(group)]);
        patch.remove_node(lead[0]).unwrap();
        assert!(patch.prune_tracks());
        assert!(patch.track_groups().is_empty() && patch.box_order().is_empty());
    }

    #[test]
    fn a_patch_rewritten_as_a_script_keeps_its_groups_and_its_box() {
        let (mut patch, [bass, lead, drums]) = song();
        patch.set_label(lead[0], Some("Thème".to_owned())).unwrap();
        let group = patch.group_tracks(&[bass.clone(), lead.clone()]).unwrap();
        patch.set_track_group_cues(group, &Cues::parse("3-4").unwrap());
        patch.set_track_group_live(group, true);
        patch.launch_track(&drums, true);
        patch.set_box_order(vec![BoxSlot::Track(drums.clone()), BoxSlot::Group(group)]);
        patch.set_track_order(vec![drums.clone(), bass.clone(), lead.clone()]);
        // Le même patch, relu de son script : tout revient.
        let script = crate::to_script(&patch);
        let (mut same, names) = crate::from_script_named(&script).unwrap();
        assert!(same.track_groups().is_empty());
        same.adopt_tracks(&patch, &names);
        let kept = same.track_group(group).unwrap();
        assert_eq!((kept.name.as_str(), kept.live), ("Groupe 1", true));
        assert_eq!(kept.cues().write(), "3-4");
        assert_eq!(kept.tracks.len(), 2);
        assert_eq!(same.launched().len(), 1);
        assert_eq!(same.box_order().len(), 2);
        assert_eq!(same.track_order().len(), 3);
        // La basse (« pattern1 ») retirée de ce script, un module ajouté :
        // les autres se retrouvent à leur nom.
        let lines: Vec<&str> = script
            .lines()
            .filter(|line| !line.starts_with("pattern1 "))
            .collect();
        let edited = format!("nouveau = pattern()\n{}", lines.join("\n"));
        let (mut less, names) = crate::from_script_named(&edited).unwrap();
        less.adopt_tracks(&patch, &names);
        let (theme, kit) = (vec![less.nodes()[1].id], vec![less.nodes()[2].id]);
        assert_eq!(less.track_group(group).unwrap().tracks, [theme]);
        assert_eq!(less.launched(), std::slice::from_ref(&kit));
        assert_eq!(less.box_order()[0], BoxSlot::Track(kit));
        // Un script écrit à la main, avec ses propres noms : le thème se
        // retrouve à son nom, les autres à leur rang.
        let script = "nouveau = oscillator()\n\
                      basse = pattern(cued=1)\n\
                      theme = pattern(label=\"Thème\", cued=1)";
        let (mut other, names) = crate::from_script_named(script).unwrap();
        other.adopt_tracks(&patch, &names);
        let (low, theme) = (vec![other.nodes()[1].id], vec![other.nodes()[2].id]);
        assert_eq!(other.track_group(group).unwrap().tracks, [low, theme]);
        assert!(other.launched().is_empty(), "plus de troisième motif");
    }
}
