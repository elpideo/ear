//! Compilation d'un patch en graphe exécutable.

use ear_patch::{NodeId, Patch, PatchError};

use crate::dsp::{Context, MAX_BLOCK, MAX_INPUTS, MAX_OUTPUTS, Processor, Voice};

struct GraphNode {
    id: NodeId,
    processor: Processor,
    /// Pour chaque entrée, les tampons (par rang) des sorties qui y arrivent.
    inputs: [Vec<usize>; MAX_INPUTS],
    /// Rang du premier tampon de sortie du nœud.
    first_buffer: usize,
    /// Nombre de tampons du nœud : un par sortie, et un pour un module sans
    /// sortie (il y écrit ce qu'il envoie au mix final).
    buffer_count: usize,
}

/// Graphe prêt à être exécuté par le thread audio : nœuds en ordre
/// topologique et tampons pré-alloués. L'exécution n'alloue jamais.
pub struct CompiledGraph {
    nodes: Vec<GraphNode>,
    /// Tampons de sortie des nœuds, dans l'ordre des nœuds.
    buffers: Vec<[f32; MAX_BLOCK]>,
    /// Rang de chaque nœud, trié par identifiant.
    lookup: Vec<(NodeId, usize)>,
    /// Tampons des modules de sortie.
    outputs: Vec<usize>,
}

/// Compile un patch. À appeler hors du thread audio.
pub fn compile(patch: &Patch) -> Result<CompiledGraph, PatchError> {
    let order = patch.topological_order()?;
    let rank = |id: NodeId| order.iter().position(|&n| n == id);

    let mut nodes = Vec::with_capacity(order.len());
    let mut outputs = Vec::new();
    let mut buffer_total = 0;
    for &id in &order {
        let node = patch.node(id).ok_or(PatchError::UnknownNode(id))?;
        assert!(node.kind.inputs().len() <= MAX_INPUTS);
        assert!(node.kind.outputs().len() <= MAX_OUTPUTS);
        if node.kind.outputs().is_empty() {
            outputs.push(buffer_total);
        }
        let buffer_count = node.kind.outputs().len().max(1);
        nodes.push(GraphNode {
            id,
            processor: Processor::new(node.kind, node.param_values()),
            inputs: Default::default(),
            first_buffer: buffer_total,
            buffer_count,
        });
        buffer_total += buffer_count;
    }
    for cable in patch.cables() {
        let from = patch
            .node(cable.from.node)
            .ok_or(PatchError::UnknownNode(cable.from.node))?;
        let output =
            from.kind
                .output_index(&cable.from.port)
                .ok_or_else(|| PatchError::UnknownOutput {
                    node: from.id,
                    port: cable.from.port.clone(),
                })?;
        let to = patch
            .node(cable.to.node)
            .ok_or(PatchError::UnknownNode(cable.to.node))?;
        let port = to
            .kind
            .input_index(&cable.to.port)
            .ok_or_else(|| PatchError::UnknownInput {
                node: to.id,
                port: cable.to.port.clone(),
            })?;
        let (Some(source), Some(target)) = (rank(cable.from.node), rank(cable.to.node)) else {
            return Err(PatchError::UnknownNode(cable.from.node));
        };
        let buffer = nodes[source].first_buffer + output;
        nodes[target].inputs[port].push(buffer);
    }

    let mut lookup: Vec<_> = order.iter().enumerate().map(|(i, &id)| (id, i)).collect();
    lookup.sort_unstable();
    Ok(CompiledGraph {
        buffers: vec![[0.0; MAX_BLOCK]; buffer_total],
        nodes,
        lookup,
        outputs,
    })
}

impl CompiledGraph {
    fn index_of(&self, id: NodeId) -> Option<usize> {
        self.lookup
            .binary_search_by_key(&id, |&(id, _)| id)
            .ok()
            .map(|i| self.lookup[i].1)
    }

    pub(crate) fn prepare(&mut self, sample_rate: f32) {
        for node in &mut self.nodes {
            node.processor.prepare(sample_rate);
        }
    }

    pub(crate) fn reset(&mut self) {
        for node in &mut self.nodes {
            node.processor.reset();
        }
    }

    /// Reprend l'état des nœuds qui existaient déjà dans `old`.
    pub(crate) fn adopt_state(&mut self, old: &CompiledGraph) {
        for node in &mut self.nodes {
            if let Some(index) = old.index_of(node.id) {
                node.processor.adopt(&old.nodes[index].processor);
            }
        }
    }

    pub(crate) fn set_param(&mut self, node: NodeId, param: usize, value: f32) {
        if let Some(index) = self.index_of(node) {
            self.nodes[index].processor.set_param(param, value);
        }
    }

    /// Calcule au plus [`MAX_BLOCK`] échantillons : la somme des modules de
    /// sortie est écrite dans `out`.
    pub(crate) fn process_block(&mut self, sample_rate: f32, voice: &Voice, out: &mut [f32]) {
        let len = out.len();
        debug_assert!(len <= MAX_BLOCK);
        let ctx = Context { sample_rate, voice };
        for node in &mut self.nodes {
            // L'ordre topologique garantit que les sources précèdent le nœud.
            let (sources, rest) = self.buffers.split_at_mut(node.first_buffer);
            let mut inputs = [[0.0; MAX_BLOCK]; MAX_INPUTS];
            let mut connected = [false; MAX_INPUTS];
            for (port, cables) in node.inputs.iter().enumerate() {
                connected[port] = !cables.is_empty();
                for &source in cables {
                    for (sum, &x) in inputs[port][..len].iter_mut().zip(&sources[source]) {
                        *sum += x;
                    }
                }
            }
            let outputs = &mut rest[..node.buffer_count];
            node.processor
                .process(&ctx, &inputs, connected, outputs, len);
        }
        out.fill(0.0);
        for &index in &self.outputs {
            for (out, &x) in out.iter_mut().zip(&self.buffers[index]) {
                *out += x;
            }
        }
    }
}
