//! Mise à plat des sous-patchs : le moteur ne voit qu'une liste de modules
//! ordinaires, câblés directement entre eux à travers les frontières.

use std::collections::HashMap;

use ear_patch::{MUTE_PORT, ModuleKind, Node, NodeId, Patch, PatchError, PortRef};

/// Identifiant d'un module dans le graphe mis à plat. Pour un module du
/// patch principal, c'est son identifiant ; pour un module de sous-patch,
/// il dépend du chemin des sous-patchs qui le contiennent.
pub type FlatId = u64;

/// Identifiant à plat du module `id`, dans le sous-patch dont l'identifiant
/// à plat est `parent` (`None` : le patch principal).
pub fn flat_id(parent: Option<FlatId>, id: NodeId) -> FlatId {
    match parent {
        None => id.0,
        Some(parent) => {
            let mixed = (parent ^ 0x9E37_79B9_7F4A_7C15)
                .wrapping_mul(0xBF58_476D_1CE4_E5B9)
                .wrapping_add(id.0.wrapping_mul(0x94D0_49BB_1331_11EB));
            // Bit de poids fort : jamais confondu avec un identifiant du
            // patch principal.
            (mixed ^ (mixed >> 31)) | (1 << 63)
        }
    }
}

/// Identifiant à plat du module `id` situé au bout de `path`, la suite des
/// sous-patchs ouverts depuis le patch principal.
pub fn flat_id_at(path: &[NodeId], id: NodeId) -> FlatId {
    let parent = path
        .iter()
        .fold(None, |parent, &sub| Some(flat_id(parent, sub)));
    flat_id(parent, id)
}

/// Câble du graphe mis à plat : la sortie d'un module ordinaire, vue depuis
/// l'entrée qu'elle alimente.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Link {
    /// Rang du module.
    pub node: usize,
    /// Rang de la sortie.
    pub output: usize,
    /// Coupures (rangs dans [`Flat::mutes`]) des modules et des groupes que
    /// le signal traverse : une seule active l'arrête.
    pub mutes: Vec<usize>,
}

/// Prise « Couper » câblée d'un module ou d'un groupe.
pub(crate) struct FlatMute {
    /// Identifiant à plat du module, ou du groupe.
    pub id: FlatId,
    /// Sorties qui l'alimentent.
    pub sources: Vec<Link>,
    /// Nombre de modules évalués avant elle.
    pub at: usize,
}

/// Patch mis à plat, dans l'ordre d'évaluation.
pub(crate) struct Flat<'a> {
    pub nodes: Vec<FlatNode<'a>>,
    pub mutes: Vec<FlatMute>,
}

/// Module ordinaire, avec ce qui arrive sur chacune de ses entrées.
pub(crate) struct FlatNode<'a> {
    pub id: FlatId,
    pub node: &'a Node,
    /// Le module, ou un groupe qui le contient, est coupé ou contourné.
    pub off: bool,
    /// Coupures câblées du module et des groupes qui le contiennent.
    pub mutes: Vec<usize>,
    /// Pour chaque entrée, prises de réglage comprises : les sorties qui
    /// l'alimentent. La prise « Couper » n'a rien ici : voir `mutes`.
    pub sources: Vec<Vec<Link>>,
}

struct Flattener<'a> {
    /// Patch de chaque niveau d'imbrication.
    scopes: Vec<&'a Patch>,
    nodes: Vec<FlatNode<'a>>,
    mutes: Vec<FlatMute>,
    /// Rang, dans `mutes`, de la prise « Couper » câblée d'un module ou d'un
    /// groupe.
    mute_index: HashMap<(usize, NodeId), usize>,
    /// Rang, dans `nodes`, de chaque module ordinaire.
    index: HashMap<(usize, NodeId), usize>,
    /// Niveau ouvert par chaque groupe.
    children: HashMap<(usize, NodeId), usize>,
    /// Groupe qui ouvre chaque niveau, sauf le premier.
    parents: HashMap<usize, (usize, NodeId)>,
}

impl<'a> Flattener<'a> {
    /// Indique si quelque chose est branché sur la prise « Couper » du module
    /// `node`, directement ou à travers les groupes qui le contiennent.
    fn mute_wired(&self, scope: usize, node: NodeId, port: &str) -> bool {
        let patch = self.scopes[scope];
        let to = PortRef::new(node, port);
        patch.cables().iter().any(|cable| cable.to == to)
            || patch
                .connector_of(&to, true)
                .zip(self.parents.get(&scope))
                .is_some_and(|(connector, &(parent, group))| {
                    self.mute_wired(parent, group, &connector.id)
                })
    }

    /// Ajoute les modules de `patch`. `off` : un groupe qui le contient est
    /// coupé ou contourné ; `outer` : les coupures câblées de ces groupes.
    fn add_scope(&mut self, patch: &'a Patch, id: Option<FlatId>, off: bool, outer: &[usize]) {
        let scope = self.scopes.len();
        self.scopes.push(patch);
        for node in patch.nodes() {
            let mut mutes = outer.to_vec();
            if self.mute_wired(scope, node.id, MUTE_PORT) {
                mutes.push(self.mutes.len());
                self.mute_index.insert((scope, node.id), self.mutes.len());
                self.mutes.push(FlatMute {
                    id: flat_id(id, node.id),
                    sources: Vec::new(),
                    at: 0,
                });
            }
            match (node.kind, node.inner()) {
                (ModuleKind::SubPatch, Some(inner)) => {
                    self.children.insert((scope, node.id), self.scopes.len());
                    self.parents.insert(self.scopes.len(), (scope, node.id));
                    let inner_id = Some(flat_id(id, node.id));
                    self.add_scope(inner, inner_id, off || node.is_off(), &mutes);
                }
                (kind, _) if kind.is_boundary() || kind == ModuleKind::SubPatch => {}
                _ => {
                    self.index.insert((scope, node.id), self.nodes.len());
                    self.nodes.push(FlatNode {
                        id: flat_id(id, node.id),
                        node,
                        off: off || node.is_off(),
                        mutes,
                        sources: vec![Vec::new(); node.kind.input_count()],
                    });
                }
            }
        }
    }

    /// Connecteur du groupe `port.node` désigné par `port`, et niveau qu'ouvre
    /// ce groupe.
    fn connector(&self, scope: usize, port: &PortRef, input: bool) -> Option<(usize, &'a PortRef)> {
        let &child = self.children.get(&(scope, port.node))?;
        let connector = self.scopes[child]
            .connectors()
            .iter()
            .find(|c| c.input == input && c.id == port.port)?;
        Some((child, &connector.port))
    }

    /// Modules ordinaires qui produisent réellement le signal de `from`, en
    /// entrant dans les groupes par leurs connecteurs de sortie. Un module
    /// coupé ne donne rien ; un module contourné, ce qu'il reçoit. `mutes` :
    /// les coupures câblées déjà traversées.
    fn sources(&self, scope: usize, from: &PortRef, mutes: &[usize], found: &mut Vec<Link>) {
        let Some(node) = self.scopes[scope].node(from.node) else {
            return;
        };
        if node.muted {
            return;
        }
        let mut mutes = mutes.to_vec();
        mutes.extend(self.mute_index.get(&(scope, node.id)));
        if node.bypassed {
            let output = node.output_index(&from.port);
            for (input, _) in node
                .bypass_routes()
                .into_iter()
                .filter(|&(_, o)| Some(o) == output)
            {
                if let Some(port) = node.input(input) {
                    self.received(scope, &PortRef::new(node.id, &port.id), &mutes, found);
                }
            }
            return;
        }
        if node.kind == ModuleKind::SubPatch {
            if let Some((child, inner)) = self.connector(scope, from, false) {
                self.sources(child, inner, &mutes, found);
            }
        } else if let (Some(&index), Some(output)) = (
            self.index.get(&(scope, node.id)),
            node.kind.output_index(&from.port),
        ) {
            found.push(Link {
                node: index,
                output,
                mutes,
            });
        }
    }

    /// Modules ordinaires dont le signal arrive sur l'entrée `to`, par ses
    /// câbles ou par un connecteur du groupe qui la contient.
    fn received(&self, scope: usize, to: &PortRef, mutes: &[usize], found: &mut Vec<Link>) {
        let patch = self.scopes[scope];
        for cable in patch.cables().iter().filter(|cable| &cable.to == to) {
            self.sources(scope, &cable.from, mutes, found);
        }
        if let (Some(connector), Some(&(parent, group))) =
            (patch.connector_of(to, true), self.parents.get(&scope))
        {
            let outside = PortRef::new(group, &connector.id);
            self.received(parent, &outside, mutes, found);
        }
    }

    /// Entrées de modules ordinaires qui reçoivent réellement ce qui arrive
    /// sur `to`, en entrant dans les groupes par leurs connecteurs d'entrée.
    fn targets(&self, scope: usize, to: &PortRef) -> Result<Option<(usize, usize)>, PatchError> {
        if let Some((child, inner)) = self.connector(scope, to, true) {
            return self.targets(child, inner);
        }
        let Some(&target) = self.index.get(&(scope, to.node)) else {
            return Ok(None);
        };
        let port = self.nodes[target]
            .node
            .kind
            .input_index(&to.port)
            .ok_or_else(|| PatchError::UnknownInput {
                node: to.node,
                port: to.port.clone(),
            })?;
        Ok(Some((target, port)))
    }
}

/// Met le patch à plat et range ses modules dans l'ordre d'évaluation :
/// chaque module vient après ceux dont il reçoit le signal.
pub(crate) fn flatten(patch: &Patch) -> Result<Flat<'_>, PatchError> {
    patch.validate()?;
    let mut flattener = Flattener {
        scopes: Vec::new(),
        nodes: Vec::new(),
        mutes: Vec::new(),
        mute_index: HashMap::new(),
        index: HashMap::new(),
        children: HashMap::new(),
        parents: HashMap::new(),
    };
    flattener.add_scope(patch, None, false, &[]);

    for scope in 0..flattener.scopes.len() {
        for cable in flattener.scopes[scope].cables() {
            let Some((target, port)) = flattener.targets(scope, &cable.to)? else {
                continue;
            };
            if port == flattener.nodes[target].node.mute_input() {
                continue;
            }
            let mut found = Vec::new();
            flattener.sources(scope, &cable.from, &[], &mut found);
            flattener.nodes[target].sources[port].extend(found);
        }
    }
    flattener.nodes = follow_the_pitch(flattener.nodes);
    let wired: Vec<_> = flattener
        .mute_index
        .iter()
        .map(|(&place, &index)| (place, index))
        .collect();
    for ((scope, node), index) in wired {
        let mut found = Vec::new();
        flattener.received(scope, &PortRef::new(node, MUTE_PORT), &[], &mut found);
        flattener.mutes[index].sources = found;
    }
    sort(flattener.nodes, flattener.mutes)
}

/// Une batterie qui ne reçoit que la hauteur d'une source de notes prend
/// aussi son gate et sa vélocité : sans eux, deux coups de suite sur la même
/// percussion n'en feraient qu'un.
fn follow_the_pitch(mut nodes: Vec<FlatNode<'_>>) -> Vec<FlatNode<'_>> {
    for index in 0..nodes.len() {
        let kind = nodes[index].node.kind;
        if kind != ModuleKind::DrumKit {
            continue;
        }
        let Some(pitch) = kind.input_index("pitch") else {
            continue;
        };
        for port in ["gate", "velocity"] {
            let Some(input) = kind.input_index(port) else {
                continue;
            };
            if !nodes[index].sources[input].is_empty() {
                continue;
            }
            let links = nodes[index].sources[pitch]
                .iter()
                .filter_map(|link| {
                    let source = nodes[link.node].node.kind;
                    // La sortie « Hauteur » elle-même, pas un autre signal.
                    (source.output_index("pitch") == Some(link.output)).then_some(Link {
                        output: source.output_index(port)?,
                        ..link.clone()
                    })
                })
                .collect();
            nodes[index].sources[input] = links;
        }
    }
    nodes
}

/// Tri topologique, stable : à contraintes égales, l'ordre du patch est gardé.
/// Une coupure vient dès que ce qui l'alimente est évalué, avant les modules
/// qu'elle concerne.
fn sort<'a>(nodes: Vec<FlatNode<'a>>, mutes: Vec<FlatMute>) -> Result<Flat<'a>, PatchError> {
    let count = nodes.len();
    let mut rank = vec![usize::MAX; count];
    let mut order = Vec::with_capacity(count);
    let mut mute_rank = vec![usize::MAX; mutes.len()];
    let mut mute_order = Vec::with_capacity(mutes.len());
    while order.len() < count || mute_order.len() < mutes.len() {
        let ready = |link: &Link| {
            rank[link.node] != usize::MAX && link.mutes.iter().all(|&m| mute_rank[m] != usize::MAX)
        };
        let mute = (0..mutes.len())
            .find(|&i| mute_rank[i] == usize::MAX && mutes[i].sources.iter().all(ready));
        if let Some(next) = mute {
            mute_rank[next] = mute_order.len();
            mute_order.push((next, order.len()));
            continue;
        }
        let next = (0..count).find(|&i| {
            rank[i] == usize::MAX
                && nodes[i].mutes.iter().all(|&m| mute_rank[m] != usize::MAX)
                && nodes[i].sources.iter().flatten().all(ready)
        });
        let Some(next) = next else {
            return Err(PatchError::Cycle);
        };
        rank[next] = order.len();
        order.push(next);
    }
    let renumber = |links: &mut Vec<Link>| {
        for link in links {
            link.node = rank[link.node];
            for mute in &mut link.mutes {
                *mute = mute_rank[*mute];
            }
        }
    };
    let mut slots: Vec<Option<FlatNode<'_>>> = nodes.into_iter().map(Some).collect();
    let mut mute_slots: Vec<Option<FlatMute>> = mutes.into_iter().map(Some).collect();
    Ok(Flat {
        nodes: order
            .into_iter()
            .filter_map(|index| slots[index].take())
            .map(|mut node| {
                node.sources.iter_mut().for_each(renumber);
                for mute in &mut node.mutes {
                    *mute = mute_rank[*mute];
                }
                node
            })
            .collect(),
        mutes: mute_order
            .into_iter()
            .filter_map(|(index, at)| Some((mute_slots[index].take()?, at)))
            .map(|(mut mute, at)| {
                renumber(&mut mute.sources);
                mute.at = at;
                mute
            })
            .collect(),
    })
}
