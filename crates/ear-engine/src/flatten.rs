//! Mise à plat des sous-patchs : le moteur ne voit qu'une liste de modules
//! ordinaires, câblés directement entre eux à travers les frontières.

use std::collections::HashMap;

use ear_patch::{ModuleKind, Node, NodeId, Patch, PatchError, PortRef};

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

/// Module ordinaire, avec ce qui arrive sur chacune de ses entrées.
pub(crate) struct FlatNode<'a> {
    pub id: FlatId,
    pub node: &'a Node,
    /// Le module, ou un groupe qui le contient, est coupé ou contourné.
    pub off: bool,
    /// Pour chaque entrée, prises de réglage comprises : les sorties (rang
    /// du module, rang de la sortie) qui l'alimentent.
    pub sources: Vec<Vec<(usize, usize)>>,
}

struct Flattener<'a> {
    /// Patch de chaque niveau d'imbrication.
    scopes: Vec<&'a Patch>,
    nodes: Vec<FlatNode<'a>>,
    /// Rang, dans `nodes`, de chaque module ordinaire.
    index: HashMap<(usize, NodeId), usize>,
    /// Niveau ouvert par chaque groupe.
    children: HashMap<(usize, NodeId), usize>,
    /// Groupe qui ouvre chaque niveau, sauf le premier.
    parents: HashMap<usize, (usize, NodeId)>,
}

impl<'a> Flattener<'a> {
    fn add_scope(&mut self, patch: &'a Patch, id: Option<FlatId>, off: bool) {
        let scope = self.scopes.len();
        self.scopes.push(patch);
        for node in patch.nodes() {
            match (node.kind, node.inner()) {
                (ModuleKind::SubPatch, Some(inner)) => {
                    self.children.insert((scope, node.id), self.scopes.len());
                    self.parents.insert(self.scopes.len(), (scope, node.id));
                    self.add_scope(inner, Some(flat_id(id, node.id)), off || node.is_off());
                }
                (kind, _) if kind.is_boundary() || kind == ModuleKind::SubPatch => {}
                _ => {
                    self.index.insert((scope, node.id), self.nodes.len());
                    self.nodes.push(FlatNode {
                        id: flat_id(id, node.id),
                        node,
                        off: off || node.is_off(),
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
    /// coupé ne donne rien ; un module contourné, ce qu'il reçoit.
    fn sources(&self, scope: usize, from: &PortRef, found: &mut Vec<(usize, usize)>) {
        let Some(node) = self.scopes[scope].node(from.node) else {
            return;
        };
        if node.muted {
            return;
        }
        if node.bypassed {
            let output = node.output_index(&from.port);
            for (input, _) in node
                .bypass_routes()
                .into_iter()
                .filter(|&(_, o)| Some(o) == output)
            {
                if let Some(port) = node.input(input) {
                    self.received(scope, &PortRef::new(node.id, &port.id), found);
                }
            }
            return;
        }
        if node.kind == ModuleKind::SubPatch {
            if let Some((child, inner)) = self.connector(scope, from, false) {
                self.sources(child, inner, found);
            }
        } else if let (Some(&index), Some(output)) = (
            self.index.get(&(scope, node.id)),
            node.kind.output_index(&from.port),
        ) {
            found.push((index, output));
        }
    }

    /// Modules ordinaires dont le signal arrive sur l'entrée `to`, par ses
    /// câbles ou par un connecteur du groupe qui la contient.
    fn received(&self, scope: usize, to: &PortRef, found: &mut Vec<(usize, usize)>) {
        let patch = self.scopes[scope];
        for cable in patch.cables().iter().filter(|cable| &cable.to == to) {
            self.sources(scope, &cable.from, found);
        }
        if let (Some(connector), Some(&(parent, group))) =
            (patch.connector_of(to, true), self.parents.get(&scope))
        {
            self.received(parent, &PortRef::new(group, &connector.id), found);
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
pub(crate) fn flatten(patch: &Patch) -> Result<Vec<FlatNode<'_>>, PatchError> {
    patch.validate()?;
    let mut flattener = Flattener {
        scopes: Vec::new(),
        nodes: Vec::new(),
        index: HashMap::new(),
        children: HashMap::new(),
        parents: HashMap::new(),
    };
    flattener.add_scope(patch, None, false);

    for scope in 0..flattener.scopes.len() {
        for cable in flattener.scopes[scope].cables() {
            let Some((target, port)) = flattener.targets(scope, &cable.to)? else {
                continue;
            };
            let mut found = Vec::new();
            flattener.sources(scope, &cable.from, &mut found);
            flattener.nodes[target].sources[port].extend(found);
        }
    }
    sort(flattener.nodes)
}

/// Tri topologique, stable : à contraintes égales, l'ordre du patch est gardé.
fn sort(nodes: Vec<FlatNode<'_>>) -> Result<Vec<FlatNode<'_>>, PatchError> {
    let count = nodes.len();
    let mut placed = vec![false; count];
    let mut rank = vec![usize::MAX; count];
    let mut order = Vec::with_capacity(count);
    while order.len() < count {
        let next = (0..count).find(|&i| {
            !placed[i]
                && nodes[i]
                    .sources
                    .iter()
                    .flatten()
                    .all(|&(source, _)| placed[source])
        });
        let Some(next) = next else {
            return Err(PatchError::Cycle);
        };
        placed[next] = true;
        rank[next] = order.len();
        order.push(next);
    }
    let mut slots: Vec<Option<FlatNode<'_>>> = nodes.into_iter().map(Some).collect();
    Ok(order
        .into_iter()
        .filter_map(|index| slots[index].take())
        .map(|mut node| {
            for (source, _) in node.sources.iter_mut().flatten() {
                *source = rank[*source];
            }
            node
        })
        .collect())
}
