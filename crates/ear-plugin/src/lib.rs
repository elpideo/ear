//! Enveloppe plugin : CLAP, VST3 et version autonome.
//!
//! L'état du plugin est le patch sérialisé : l'hôte le sauvegarde avec son
//! projet et le rend à l'ouverture.

use std::num::NonZeroU32;
use std::sync::Arc;

use ear_engine::{Engine, EngineHandle, compile, engine};
use ear_patch::Patch;
use nih_plug::prelude::*;
use parking_lot::Mutex;

/// Le plugin Ear.
pub struct Ear {
    params: Arc<EarParams>,
    engine: Engine,
    /// Télécommande du moteur, destinée à l'éditeur (étape 4).
    #[allow(dead_code)]
    handle: Arc<Mutex<EngineHandle>>,
    /// Tampon mono, dimensionné à l'initialisation.
    mono: Vec<f32>,
}

/// État persistant du plugin.
#[derive(Params)]
pub struct EarParams {
    /// Le patch, seule source de vérité. Il n'est jamais verrouillé par le
    /// thread audio, qui ne voit que des graphes compilés.
    #[persist = "patch"]
    pub patch: Arc<Mutex<Patch>>,
}

impl Default for EarParams {
    fn default() -> Self {
        Self {
            patch: Arc::new(Mutex::new(Patch::default_synth())),
        }
    }
}

impl Default for Ear {
    fn default() -> Self {
        let (handle, engine) = engine(48_000.0);
        Self {
            params: Arc::new(EarParams::default()),
            engine,
            handle: Arc::new(Mutex::new(handle)),
            mono: Vec::new(),
        }
    }
}

/// Événement de note, placé à un échantillon du bloc.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Note {
    On(u8),
    Off(u8),
}

/// Calcule un bloc en appliquant chaque événement à l'échantillon près.
/// `events` doit être trié par position.
fn render_block(
    engine: &mut Engine,
    out: &mut [f32],
    events: impl IntoIterator<Item = (usize, Note)>,
) {
    let mut position = 0;
    for (at, note) in events {
        let at = at.min(out.len());
        if at > position {
            engine.process(&mut out[position..at]);
            position = at;
        }
        match note {
            Note::On(note) => engine.note_on(note),
            Note::Off(note) => engine.note_off(note),
        }
    }
    engine.process(&mut out[position..]);
}

impl Plugin for Ear {
    const NAME: &'static str = "Ear";
    const VENDOR: &'static str = "Elpideo";
    const URL: &'static str = env!("CARGO_PKG_REPOSITORY");
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout {
        main_input_channels: None,
        main_output_channels: NonZeroU32::new(2),
        ..AudioIOLayout::const_default()
    }];

    const MIDI_INPUT: MidiConfig = MidiConfig::Basic;

    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn initialize(
        &mut self,
        _audio_io_layout: &AudioIOLayout,
        buffer_config: &BufferConfig,
        _context: &mut impl InitContext<Self>,
    ) -> bool {
        // Appelé hors du traitement audio, y compris après que l'hôte a
        // restauré l'état : c'est ici que le patch sauvegardé est compilé.
        self.engine.set_sample_rate(buffer_config.sample_rate);
        self.mono
            .resize(buffer_config.max_buffer_size as usize, 0.0);
        let patch = self.params.patch.lock().clone();
        match compile(&patch) {
            Ok(graph) => {
                self.engine.install(graph);
                true
            }
            Err(error) => {
                nih_error!("Patch invalide : {error}");
                false
            }
        }
    }

    fn reset(&mut self) {
        self.engine.reset();
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        let samples = buffer.samples().min(self.mono.len());
        let mono = &mut self.mono[..samples];
        let events = std::iter::from_fn(|| context.next_event()).filter_map(|event| {
            let at = event.timing() as usize;
            match event {
                NoteEvent::NoteOn { note, .. } => Some((at, Note::On(note))),
                NoteEvent::NoteOff { note, .. } => Some((at, Note::Off(note))),
                _ => None,
            }
        });
        render_block(&mut self.engine, mono, events);
        for channel in buffer.as_slice() {
            channel[..samples].copy_from_slice(mono);
        }
        ProcessStatus::KeepAlive
    }
}

impl ClapPlugin for Ear {
    const CLAP_ID: &'static str = "fr.elpideo.ear";
    const CLAP_DESCRIPTION: Option<&'static str> =
        Some("Environnement de création sonore à base de nœuds");
    const CLAP_MANUAL_URL: Option<&'static str> = Some(Self::URL);
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[
        ClapFeature::Instrument,
        ClapFeature::Synthesizer,
        ClapFeature::Stereo,
    ];
}

impl Vst3Plugin for Ear {
    const VST3_CLASS_ID: [u8; 16] = *b"ElpideoEarSynth1";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[
        Vst3SubCategory::Instrument,
        Vst3SubCategory::Synth,
        Vst3SubCategory::Stereo,
    ];
}

nih_export_clap!(Ear);
nih_export_vst3!(Ear);

#[cfg(test)]
mod tests {
    use ear_patch::{ModuleKind, PortRef};

    use super::*;

    #[test]
    fn plugin_state_is_the_serialized_patch() {
        let saved = EarParams::default();
        let filter = saved.patch.lock().nodes()[1].id;
        {
            let mut patch = saved.patch.lock();
            patch.set_param(filter, "cutoff", 321.0).unwrap();
            patch.add_node(ModuleKind::Lfo, [10.0, 20.0]);
        }
        let state = saved.serialize_fields();
        // L'état contient le patch tel que `ear-patch` le sérialise.
        let stored: Patch = serde_json::from_str(&state["patch"]).unwrap();
        assert_eq!(stored, *saved.patch.lock());

        let restored = EarParams::default();
        assert_ne!(*restored.patch.lock(), stored);
        restored.deserialize_fields(&state);
        assert_eq!(*restored.patch.lock(), stored);
    }

    #[test]
    fn notes_take_effect_at_their_exact_sample() {
        let mut patch = Patch::new();
        let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
        let vca = patch.add_node(ModuleKind::Vca, [0.0, 0.0]);
        let env = patch.add_node(ModuleKind::Envelope, [0.0, 0.0]);
        let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
        for (from, to, port) in [(osc, vca, "in"), (env, vca, "cv"), (vca, out, "in")] {
            patch
                .connect(PortRef::new(from, "out"), PortRef::new(to, port))
                .unwrap();
        }
        let (_handle, mut engine) = engine(48_000.0);
        engine.install(compile(&patch).unwrap());

        let mut block = [0.0f32; 512];
        render_block(&mut engine, &mut block, [(100, Note::On(60))]);
        assert!(block[..100].iter().all(|&x| x == 0.0));
        assert!(block[101..200].iter().any(|&x| x != 0.0));

        // Un événement hors du bloc est quand même appliqué.
        render_block(&mut engine, &mut block, [(9_999, Note::Off(60))]);
        for _ in 0..200 {
            render_block(&mut engine, &mut block, []);
        }
        assert!(block.iter().all(|&x| x == 0.0));
    }
}
