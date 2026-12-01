//! Compilation d'un patch en graphe exécutable.

use ear_patch::{KEYBOARD_VOICES, MACRO_COUNT, ModuleKind, NodeId, Param, Patch, PatchError};

use crate::dsp::{Context, MAX_BLOCK, MAX_INPUTS, MAX_OUTPUTS, Processor, Voice};
use crate::engine::Transport;
use crate::samples::SampleCache;

/// Sortie d'un nœud, vue depuis une entrée qu'elle alimente.
#[derive(Copy, Clone)]
struct Source {
    /// Tampon de la sortie pour la première voix du nœud source.
    buffer: usize,
    /// Écart entre les tampons de deux voix successives du nœud source.
    stride: usize,
    /// Nombre de voix du nœud source.
    voices: usize,
}

struct GraphNode {
    id: NodeId,
    /// Un traitement par voix ; un seul pour un nœud monophonique.
    processors: Vec<Processor>,
    /// Pour chaque entrée, les sorties qui y arrivent.
    inputs: [Vec<Source>; MAX_INPUTS],
    /// Rang du premier tampon du nœud.
    first_buffer: usize,
    /// Nombre de tampons par voix : un par sortie, et un pour un module
    /// sans sortie (il y écrit ce qu'il envoie au mix final).
    buffer_count: usize,
}

/// Graphe prêt à être exécuté par le thread audio : nœuds en ordre
/// topologique et tampons pré-alloués. L'exécution n'alloue jamais.
///
/// Polyphonie : un nœud est polyphonique s'il dépend d'un clavier réglé sur
/// plusieurs voix. Il a alors un traitement et des tampons par voix. Quand
/// un nœud polyphonique alimente un nœud monophonique (la sortie, par
/// exemple), ses voix sont additionnées.
pub struct CompiledGraph {
    nodes: Vec<GraphNode>,
    /// Tampons de sortie des nœuds, dans l'ordre des nœuds.
    buffers: Vec<[f32; MAX_BLOCK]>,
    /// Rang de chaque nœud, trié par identifiant.
    lookup: Vec<(NodeId, usize)>,
    /// Tampons des modules de sortie.
    outputs: Vec<usize>,
    voices: usize,
    legato: bool,
    /// Pour chaque macro : rang du nœud, rang du paramètre, description.
    macros: [Option<(usize, usize, &'static Param)>; MACRO_COUNT],
}

/// Indique si un module peut exister en un exemplaire par voix. Les autres
/// restent uniques et reçoivent la somme des voix.
fn per_voice(kind: ModuleKind) -> bool {
    !matches!(
        kind,
        ModuleKind::Output | ModuleKind::Delay | ModuleKind::Reverb
    )
}

/// Nombre de voix et mode legato demandés par les claviers du patch.
fn voice_settings(patch: &Patch) -> (usize, bool) {
    let mut voices = 1;
    let mut legato = false;
    for node in patch.nodes() {
        if node.kind != ModuleKind::Keyboard {
            continue;
        }
        let choice = node.param("voices").unwrap_or(0.0) as usize;
        voices = voices.max(KEYBOARD_VOICES.get(choice).copied().unwrap_or(1));
        legato |= node.param("legato").unwrap_or(0.0) >= 0.5;
    }
    (voices, legato)
}

/// Compile un patch. À appeler hors du thread audio.
pub fn compile(patch: &Patch) -> Result<CompiledGraph, PatchError> {
    compile_with(patch, &mut SampleCache::default())
}

/// Compile un patch en prenant les échantillons dans `samples`, qui garde en
/// mémoire les fichiers déjà lus. À appeler hors du thread audio.
pub fn compile_with(patch: &Patch, samples: &mut SampleCache) -> Result<CompiledGraph, PatchError> {
    let order = patch.topological_order()?;
    let rank = |id: NodeId| order.iter().position(|&n| n == id);
    let (voices, legato) = voice_settings(patch);

    // Les nœuds sont visités dans l'ordre topologique : la polyphonie d'un
    // nœud se déduit de celle de ses sources, déjà connue.
    let mut nodes: Vec<GraphNode> = Vec::with_capacity(order.len());
    let mut outputs = Vec::new();
    let mut buffer_total = 0;
    for &id in &order {
        let node = patch.node(id).ok_or(PatchError::UnknownNode(id))?;
        assert!(node.kind.inputs().len() <= MAX_INPUTS);
        assert!(node.kind.outputs().len() <= MAX_OUTPUTS);

        let mut inputs: [Vec<Source>; MAX_INPUTS] = Default::default();
        for cable in patch.cables().iter().filter(|c| c.to.node == id) {
            let from = patch
                .node(cable.from.node)
                .ok_or(PatchError::UnknownNode(cable.from.node))?;
            let output = from.kind.output_index(&cable.from.port).ok_or_else(|| {
                PatchError::UnknownOutput {
                    node: from.id,
                    port: cable.from.port.clone(),
                }
            })?;
            let port =
                node.kind
                    .input_index(&cable.to.port)
                    .ok_or_else(|| PatchError::UnknownInput {
                        node: id,
                        port: cable.to.port.clone(),
                    })?;
            let source = rank(from.id)
                .and_then(|index| nodes.get(index))
                .ok_or(PatchError::Cycle)?;
            inputs[port].push(Source {
                buffer: source.first_buffer + output,
                stride: source.buffer_count,
                voices: source.processors.len(),
            });
        }

        let fed_by_voices = inputs.iter().flatten().any(|s| s.voices > 1);
        let polyphonic = voices > 1
            && per_voice(node.kind)
            && (node.kind == ModuleKind::Keyboard || fed_by_voices);
        let node_voices = if polyphonic { voices } else { 1 };
        let buffer_count = node.kind.outputs().len().max(1);
        if node.kind == ModuleKind::Output {
            outputs.push(buffer_total);
        }
        // Un fichier illisible donne un échantillonneur muet, pas une erreur.
        let sample = node.sample.as_deref().and_then(|path| samples.get(path));
        nodes.push(GraphNode {
            id,
            processors: (0..node_voices)
                .map(|voice| {
                    Processor::new(
                        node.kind,
                        node.param_values(),
                        voice,
                        sample.clone(),
                        node.notes(),
                    )
                })
                .collect(),
            inputs,
            first_buffer: buffer_total,
            buffer_count,
        });
        buffer_total += buffer_count * node_voices;
    }

    let mut lookup: Vec<_> = order.iter().enumerate().map(|(i, &id)| (id, i)).collect();
    lookup.sort_unstable();
    let mut macros = [None; MACRO_COUNT];
    for (index, slot) in macros.iter_mut().enumerate() {
        *slot = patch
            .macro_binding(index)
            .and_then(|(node, param, description)| Some((rank(node)?, param, description)));
    }
    Ok(CompiledGraph {
        buffers: vec![[0.0; MAX_BLOCK]; buffer_total],
        nodes,
        lookup,
        outputs,
        voices,
        legato,
        macros,
    })
}

impl CompiledGraph {
    /// Nombre de voix du graphe (1 : monophonique).
    pub fn voices(&self) -> usize {
        self.voices
    }

    /// En monophonie, une note jouée sans relâcher la précédente ne
    /// redéclenche pas les enveloppes.
    pub fn legato(&self) -> bool {
        self.legato
    }

    fn index_of(&self, id: NodeId) -> Option<usize> {
        self.lookup
            .binary_search_by_key(&id, |&(id, _)| id)
            .ok()
            .map(|i| self.lookup[i].1)
    }

    fn processors_mut(&mut self) -> impl Iterator<Item = &mut Processor> {
        self.nodes.iter_mut().flat_map(|n| n.processors.iter_mut())
    }

    pub(crate) fn prepare(&mut self, sample_rate: f32) {
        self.processors_mut().for_each(|p| p.prepare(sample_rate));
    }

    pub(crate) fn reset(&mut self) {
        self.processors_mut().for_each(Processor::reset);
    }

    /// Reprend l'état des nœuds qui existaient déjà dans `old`, voix par voix.
    pub(crate) fn adopt_state(&mut self, old: &CompiledGraph) {
        for node in &mut self.nodes {
            let Some(index) = old.index_of(node.id) else {
                continue;
            };
            for (new, old) in node.processors.iter_mut().zip(&old.nodes[index].processors) {
                new.adopt(old);
            }
        }
    }

    pub(crate) fn set_param(&mut self, node: NodeId, param: usize, value: f32) {
        if let Some(index) = self.index_of(node) {
            for processor in &mut self.nodes[index].processors {
                processor.set_param(param, value);
            }
        }
    }

    /// Règle le paramètre piloté par la macro `index` ; `normalized` est la
    /// position de la macro, de 0 à 1.
    pub(crate) fn set_macro(&mut self, index: usize, normalized: f32) {
        if let Some(Some((node, param, description))) = self.macros.get(index).copied() {
            let value = description.denormalize(normalized);
            for processor in &mut self.nodes[node].processors {
                processor.set_param(param, value);
            }
        }
    }

    /// Calcule au plus [`MAX_BLOCK`] échantillons : la somme des modules de
    /// sortie est écrite dans `out`. `voices` contient au moins
    /// [`CompiledGraph::voices`] voix.
    pub(crate) fn process_block(
        &mut self,
        sample_rate: f32,
        voices: &[Voice],
        transport: &Transport,
        out: &mut [f32],
    ) {
        let len = out.len();
        debug_assert!(len <= MAX_BLOCK);
        for node in &mut self.nodes {
            // L'ordre topologique garantit que les sources précèdent le nœud.
            let (sources, rest) = self.buffers.split_at_mut(node.first_buffer);
            let polyphonic = node.processors.len() > 1;
            for (voice, processor) in node.processors.iter_mut().enumerate() {
                let mut inputs = [[0.0; MAX_BLOCK]; MAX_INPUTS];
                let mut connected = [false; MAX_INPUTS];
                for (port, cables) in node.inputs.iter().enumerate() {
                    connected[port] = !cables.is_empty();
                    for source in cables {
                        // Une source polyphonique donne sa voix à un nœud
                        // polyphonique, et la somme de ses voix aux autres.
                        let range = match (polyphonic, source.voices > 1) {
                            (true, true) => voice..voice + 1,
                            _ => 0..source.voices,
                        };
                        for source_voice in range {
                            let buffer = &sources[source.buffer + source_voice * source.stride];
                            for (sum, &x) in inputs[port][..len].iter_mut().zip(buffer) {
                                *sum += x;
                            }
                        }
                    }
                }
                let ctx = Context {
                    sample_rate,
                    voice: &voices[voice],
                    transport,
                };
                let first = voice * node.buffer_count;
                let outputs = &mut rest[first..first + node.buffer_count];
                processor.process(&ctx, &inputs, connected, outputs, len);
            }
        }
        out.fill(0.0);
        for &index in &self.outputs {
            for (out, &x) in out.iter_mut().zip(&self.buffers[index]) {
                *out += x;
            }
        }
    }
}
