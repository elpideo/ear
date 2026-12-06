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
    /// Pour chaque entrée, prises de réglage comprises : les sorties (rang
    /// du module, rang de la sortie) qui l'alimentent.
    pub sources: Vec<Vec<(usize, usize)>>,
}

/// Un niveau d'imbrication : un patch, et le sous-patch qui le contient.
struct Scope<'a> {
    patch: &'a Patch,
    /// Niveau parent, et nœud « sous-patch » de ce niveau dans le parent.
    parent: Option<(usize, NodeId)>,
}

struct Flattener<'a> {
    scopes: Vec<Scope<'a>>,
    nodes: Vec<FlatNode<'a>>,
    /// Rang, dans `nodes`, de chaque module ordinaire.
    index: HashMap<(usize, NodeId), usize>,
    /// Niveau ouvert par chaque nœud « sous-patch ».
    children: HashMap<(usize, NodeId), usize>,
}

impl<'a> Flattener<'a> {
    fn add_scope(&mut self, patch: &'a Patch, id: Option<FlatId>, parent: Option<(usize, NodeId)>) {
        let scope = self.scopes.len();
        self.scopes.push(Scope { patch, parent });
        for node in patch.nodes() {
            match (node.kind, node.inner()) {
                (ModuleKind::SubPatch, Some(inner)) => {
                    self.children.insert((scope, node.id), self.scopes.len());
                    self.add_scope(inner, Some(flat_id(id, node.id)), Some((scope, node.id)));
                }
                (kind, _) if kind.is_boundary() || kind == ModuleKind::SubPatch => {}
                _ => {
                    self.index.insert((scope, node.id), self.nodes.len());
                    self.nodes.push(FlatNode {
                        id: flat_id(id, node.id),
                        node,
                        sources: vec![Vec::new(); node.kind.input_count()],
                    });
                }
            }
        }
    }

    /// Modules ordinaires qui produisent réellement le signal de `from`, en
    /// traversant les frontières de sous-patchs dans les deux sens.
    fn resolve(&self, scope: usize, from: &PortRef, found: &mut Vec<(usize, usize)>) {
        let patch = self.scopes[scope].patch;
        let Some(node) = patch.node(from.node) else {
            return;
        };
        let Some(output) = node.kind.output_index(&from.port) else {
            return;
        };
        match node.kind {
            // Sortie d'un sous-patch : ce qui arrive, dedans, sur la sortie
            // de même rang.
            ModuleKind::SubPatch => {
                let Some(&child) = self.children.get(&(scope, node.id)) else {
                    return;
                };
                let inner = self.scopes[child].patch;
                for cable in inner.cables() {
                    let reaches_output = inner.node(cable.to.node).is_some_and(|to| {
                        to.kind == ModuleKind::SubOutput
                            && to.kind.input_index(&cable.to.port) == Some(output)
                    });
                    if reaches_output {
                        self.resolve(child, &cable.from, found);
                    }
                }
            }
            // Entrée vue de l'intérieur : ce qui arrive, dehors, sur
            // l'entrée de même rang du sous-patch.
            ModuleKind::SubInput => {
                let Some((parent, sub)) = self.scopes[scope].parent else {
                    return;
                };
                let outer = self.scopes[parent].patch;
                for cable in outer.cables().iter().filter(|c| c.to.node == sub) {
                    if ModuleKind::SubPatch.input_index(&cable.to.port) == Some(output) {
                        self.resolve(parent, &cable.from, found);
                    }
                }
            }
            _ => {
                if let Some(&index) = self.index.get(&(scope, node.id)) {
                    found.push((index, output));
                }
            }
        }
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
    };
    flattener.add_scope(patch, None, None);

    for scope in 0..flattener.scopes.len() {
        let patch = flattener.scopes[scope].patch;
        for cable in patch.cables() {
            let Some(&target) = flattener.index.get(&(scope, cable.to.node)) else {
                continue;
            };
            let port = flattener.nodes[target]
                .node
                .kind
                .input_index(&cable.to.port)
                .ok_or_else(|| PatchError::UnknownInput {
                    node: cable.to.node,
                    port: cable.to.port.clone(),
                })?;
            let mut found = Vec::new();
            flattener.resolve(scope, &cable.from, &mut found);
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
