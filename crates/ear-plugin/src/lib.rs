//! Enveloppe plugin : CLAP, VST3 et version autonome.
//!
//! L'état du plugin est le patch sérialisé : l'hôte le sauvegarde avec son
//! projet et le rend à l'ouverture.

// La macro `nih_export_vst3!` (via `vst3_com`) produit un point-virgule de trop
// que les compilateurs récents signalent. Le code fautif est dans une
// dépendance : l'avertissement est neutralisé ici, et `unknown_lints` couvre
// les compilateurs qui ne connaissent pas encore ce nom.
#![allow(unknown_lints)]
#![allow(semicolon_in_expressions_from_non_local_macros)]

use std::num::NonZeroU32;
use std::sync::Arc;

use ear_engine::{Engine, EngineHandle, compile, engine, flat_id_at, meter_layout};
use ear_patch::{MACRO_COUNT, MacroTarget, Patch};
use ear_ui::{Change, PatchEditor};
use nih_plug::prelude::*;
use nih_plug_egui::{EguiState, create_egui_editor, egui};
use parking_lot::Mutex;

/// Le plugin Ear.
pub struct Ear {
    params: Arc<EarParams>,
    engine: Engine,
    /// Télécommande du moteur, partagée avec l'éditeur.
    handle: Arc<Mutex<EngineHandle>>,
    /// Dernière position de chaque macro transmise au moteur.
    sent_macros: [f32; MACRO_COUNT],
}

/// État persistant du plugin.
#[derive(Params)]
pub struct EarParams {
    /// Le patch, seule source de vérité. Il n'est jamais verrouillé par le
    /// thread audio, qui ne voit que des graphes compilés.
    #[persist = "patch"]
    pub patch: Arc<Mutex<Patch>>,
    /// Taille de la fenêtre de l'éditeur.
    #[persist = "editor-state"]
    editor_state: Arc<EguiState>,
    /// Macros : des réglages que l'hôte peut automatiser. Le patch dit quel
    /// paramètre chacune pilote.
    #[nested(array, group = "Macros")]
    pub macros: [MacroParam; MACRO_COUNT],
}

/// Une macro, de 0 à 1.
#[derive(Params)]
pub struct MacroParam {
    #[id = "macro"]
    pub value: FloatParam,
}

impl Default for EarParams {
    fn default() -> Self {
        Self {
            patch: Arc::new(Mutex::new(Patch::default_synth())),
            editor_state: EguiState::from_size(1280, 720),
            macros: std::array::from_fn(|index| MacroParam {
                value: FloatParam::new(
                    format!("Macro {}", index + 1),
                    0.0,
                    FloatRange::Linear { min: 0.0, max: 1.0 },
                ),
            }),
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
            sent_macros: [f32::NAN; MACRO_COUNT],
        }
    }
}

/// Dossier des presets de l'utilisateur.
fn presets_dir() -> std::path::PathBuf {
    dirs::data_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("Ear")
        .join("Presets")
}

/// État de la fenêtre de l'éditeur.
#[derive(Default)]
struct EditorSession {
    /// Créé à la première image.
    editor: Option<PatchEditor>,
    /// Un envoi au moteur a échoué : le patch entier est à renvoyer.
    resync: bool,
    /// Pour chaque macro, la cible et la valeur du patch déjà reportées chez
    /// l'hôte.
    reported: [Option<(MacroTarget, f32)>; MACRO_COUNT],
}

/// Cible et valeur dans le patch du paramètre piloté par chaque macro.
fn macro_states(patch: &Patch) -> [Option<(MacroTarget, f32)>; MACRO_COUNT] {
    std::array::from_fn(|index| {
        let target = patch.macros().get(index)?.clone()?;
        let value = patch.macro_node(&target)?.param(&target.param)?;
        Some((target, value))
    })
}

/// Reporte chez l'hôte les réglages pilotés par une macro quand ils changent
/// dans le patch (potentiomètre tourné, preset chargé, macro assignée), pour
/// que l'hôte et le patch restent d'accord. Renvoie, pour chaque macro, la
/// position à lui donner.
fn macros_to_report(
    patch: &Patch,
    reported: &mut [Option<(MacroTarget, f32)>; MACRO_COUNT],
) -> [Option<f32>; MACRO_COUNT] {
    let states = macro_states(patch);
    let updates = std::array::from_fn(|index| {
        let (_, value) = states[index].as_ref()?;
        if states[index] == reported[index] {
            return None;
        }
        let (_, _, param) = patch.macro_binding(index)?;
        Some(param.normalize(*value))
    });
    *reported = states;
    updates
}

/// Répercute sur le moteur les modifications faites dans l'éditeur.
fn forward_changes(
    handle: &mut EngineHandle,
    patch: &Patch,
    changes: &[Change],
    resync: &mut bool,
) {
    // Les notes du clavier à l'écran rejoignent celles du clavier MIDI.
    for change in changes {
        let _ = match *change {
            Change::NoteOn(note) => handle.note_on(note),
            Change::NoteOff(note) => handle.note_off(note),
            Change::AllNotesOff => handle.all_notes_off(),
            _ => Ok(()),
        };
    }
    if *resync || changes.contains(&Change::Structure) {
        // Le patch compilé contient aussi les réglages : inutile de les
        // envoyer un par un.
        *resync = handle.is_full() || handle.set_patch(patch).is_err();
    } else {
        for change in changes {
            if let Change::Param { node, param, value } = *change
                && handle.set_param(node, param, value).is_err()
            {
                *resync = true;
            }
        }
    }
    handle.collect_garbage();
}

/// Lit les mesures du moteur pour le niveau que l'éditeur affiche : le
/// niveau de chaque sortie et la trace de chaque oscilloscope.
fn read_meters(handle: &EngineHandle, patch: &Patch, editor: &mut PatchEditor) {
    let (Ok(layout), Some(level)) = (meter_layout(patch), patch.subpatch(editor.path())) else {
        return;
    };
    let meters = handle.meters();
    editor.set_held_notes(meters.notes());
    let mut levels = std::collections::HashMap::new();
    let mut scopes = std::collections::HashMap::new();
    for node in level.nodes() {
        let id = flat_id_at(editor.path(), node.id);
        for output in 0..node.kind.outputs().len() {
            if let Some(slot) = layout.level_slot(id, output) {
                levels.insert((node.id, output), meters.level(slot));
            }
        }
        if let Some(slot) = layout.scope_slot(id) {
            scopes.insert(node.id, meters.scope(slot));
        }
    }
    editor.set_meters(levels, scopes);
}

/// Événement de note, placé à un échantillon du bloc.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Note {
    On(u8),
    Off(u8),
}

/// Calcule un bloc stéréo en appliquant chaque événement à l'échantillon
/// près. `events` doit être trié par position.
fn render_block(
    engine: &mut Engine,
    left: &mut [f32],
    right: &mut [f32],
    events: impl IntoIterator<Item = (usize, Note)>,
) {
    let mut position = 0;
    for (at, note) in events {
        let at = at.min(left.len());
        if at > position {
            engine.process_stereo(&mut left[position..at], &mut right[position..at]);
            position = at;
        }
        match note {
            Note::On(note) => engine.note_on(note),
            Note::Off(note) => engine.note_off(note),
        }
    }
    engine.process_stereo(&mut left[position..], &mut right[position..]);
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

    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        let params = self.params.clone();
        let handle = self.handle.clone();
        create_egui_editor(
            self.params.editor_state.clone(),
            EditorSession::default(),
            |ctx, _| ear_ui::apply_theme(ctx),
            move |ctx, setter, session| {
                // Verrous pris par le thread d'interface uniquement ; le
                // thread audio ne les touche jamais.
                let mut patch = params.patch.lock();
                if session.editor.is_none() {
                    // À l'ouverture, l'hôte fait foi : rien à lui reporter.
                    session.reported = macro_states(&patch);
                }
                let editor = session
                    .editor
                    .get_or_insert_with(|| PatchEditor::new(&patch, presets_dir()));
                read_meters(&handle.lock(), &patch, editor);
                editor.set_macro_values(std::array::from_fn(|index| {
                    params.macros[index].value.unmodulated_normalized_value()
                }));
                let changes = egui::CentralPanel::default()
                    .show(ctx, |ui| editor.show(ui, &mut patch))
                    .inner;
                forward_changes(&mut handle.lock(), &patch, &changes, &mut session.resync);
                // Les niveaux bougent sans que rien ne soit touché : l'éditeur
                // se redessine en continu.
                ctx.request_repaint();
                let updates = macros_to_report(&patch, &mut session.reported);
                for (macro_param, update) in params.macros.iter().zip(updates) {
                    if let Some(normalized) = update {
                        setter.begin_set_parameter(&macro_param.value);
                        setter.set_parameter_normalized(&macro_param.value, normalized);
                        setter.end_set_parameter(&macro_param.value);
                    }
                }
            },
        )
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
        let patch = self.params.patch.lock().clone();
        match compile(&patch) {
            Ok(graph) => {
                self.engine.discard_messages();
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
        let transport = context.transport();
        self.engine
            .set_host_transport(transport.playing, transport.tempo, transport.pos_beats());
        for (index, macro_param) in self.params.macros.iter().enumerate() {
            let position = macro_param.value.value();
            if position != self.sent_macros[index] {
                self.sent_macros[index] = position;
                self.engine.set_macro(index, position);
            }
        }
        let events = std::iter::from_fn(|| context.next_event()).filter_map(|event| {
            let at = event.timing() as usize;
            match event {
                NoteEvent::NoteOn { note, .. } => Some((at, Note::On(note))),
                NoteEvent::NoteOff { note, .. } => Some((at, Note::Off(note))),
                _ => None,
            }
        });
        if let [left, right, ..] = buffer.as_slice() {
            render_block(&mut self.engine, left, right, events);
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
    fn editor_changes_reach_the_engine_even_after_a_full_queue() {
        let mut patch = Patch::new();
        let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
        let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
        patch
            .connect(PortRef::new(osc, "out"), PortRef::new(out, "in"))
            .unwrap();
        let (mut handle, mut engine) = engine(48_000.0);
        engine.note_on(60);
        let mut block = [0.0f32; 512];
        let mut resync = false;

        // Le moteur est à l'arrêt : la file se remplit de réglages.
        let tweak = Change::Param {
            node: out,
            param: 0,
            value: 0.5,
        };
        for _ in 0..2_000 {
            forward_changes(&mut handle, &patch, &[tweak], &mut resync);
        }
        assert!(resync, "des messages ont été perdus");
        forward_changes(&mut handle, &patch, &[Change::Structure], &mut resync);
        assert!(resync, "le patch n'a pas pu partir non plus");

        // Le moteur redémarre et vide sa file ; l'image suivante renvoie le
        // patch entier, sans nouvelle modification.
        engine.process(&mut block);
        assert!(block.iter().all(|&x| x == 0.0), "aucun graphe encore");
        forward_changes(&mut handle, &patch, &[], &mut resync);
        assert!(!resync);
        engine.process(&mut block);
        engine.process(&mut block);
        assert!(block.iter().any(|&x| x != 0.0));
    }

    #[test]
    fn on_screen_keys_play_through_the_engine() {
        let (mut handle, mut engine) = engine(48_000.0);
        engine.install(compile(&Patch::default_synth()).unwrap());
        let mut block = [0.0f32; 512];
        let mut resync = false;
        engine.process(&mut block);
        assert!(block.iter().all(|&x| x == 0.0), "silence au repos");

        let patch = Patch::default_synth();
        forward_changes(&mut handle, &patch, &[Change::NoteOn(60)], &mut resync);
        engine.process(&mut block);
        assert!(block.iter().any(|&x| x != 0.0), "la touche sonne");

        forward_changes(&mut handle, &patch, &[Change::NoteOff(60)], &mut resync);
        for _ in 0..200 {
            engine.process(&mut block);
        }
        assert!(block.iter().all(|&x| x == 0.0), "la note s'éteint");
        assert!(!resync);
    }

    #[test]
    fn macro_parameters_are_exposed_to_the_host() {
        let params = EarParams::default();
        let map = params.param_map();
        let ids: Vec<&str> = map.iter().map(|(id, _, _)| id.as_str()).collect();
        assert_eq!(ids.len(), MACRO_COUNT);
        assert!(
            ids.contains(&"macro_1") && ids.contains(&"macro_8"),
            "{ids:?}"
        );
    }

    #[test]
    fn patch_changes_on_macro_targets_are_reported_to_the_host() {
        let mut patch = Patch::default_synth();
        let filter = patch.nodes()[1].id;
        patch.assign_macro(1, filter, "resonance").unwrap();
        // À l'ouverture de l'éditeur, rien n'est reporté.
        let mut reported = macro_states(&patch);
        assert_eq!(macros_to_report(&patch, &mut reported), [None; MACRO_COUNT]);

        // Le potentiomètre est tourné : la macro suit.
        patch.set_param(filter, "resonance", 0.75).unwrap();
        let updates = macros_to_report(&patch, &mut reported);
        assert_eq!(updates[1], Some(0.75));
        assert_eq!(updates.iter().flatten().count(), 1);
        assert_eq!(macros_to_report(&patch, &mut reported), [None; MACRO_COUNT]);

        // Une macro nouvellement assignée prend la valeur du réglage.
        patch.assign_macro(4, filter, "cutoff").unwrap();
        let updates = macros_to_report(&patch, &mut reported);
        assert!((updates[4].unwrap() - 2.0 / 3.0).abs() < 1e-3, "2 kHz");
        // Une macro retirée ne reporte rien.
        patch.clear_macro(1);
        assert_eq!(macros_to_report(&patch, &mut reported), [None; MACRO_COUNT]);
    }

    #[test]
    fn the_editor_receives_the_meters_of_the_level_it_shows() {
        let mut patch = Patch::default_synth();
        let osc = patch.nodes()[0].id;
        let (handle, mut engine) = engine(48_000.0);
        engine.install(compile(&patch).unwrap());
        let mut block = [0.0f32; 512];
        engine.process(&mut block);
        let dir = std::env::temp_dir().join("ear-plugin-meters");
        let mut editor = PatchEditor::new(&patch, dir);
        // Rien ne plante quand le patch et le graphe du moteur diffèrent.
        let group = patch.group(&[osc]).unwrap();
        read_meters(&handle, &patch, &mut editor);

        engine.install(compile(&patch).unwrap());
        engine.process(&mut block);
        editor.open_subpatch(group, &patch);
        read_meters(&handle, &patch, &mut editor);
    }

    #[test]
    fn notes_take_effect_at_their_exact_sample() {
        let mut patch = Patch::new();
        let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
        let vca = patch.add_node(ModuleKind::Vca, [0.0, 0.0]);
        let env = patch.add_node(ModuleKind::Envelope, [0.0, 0.0]);
        let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
        let keyboard = patch.add_node(ModuleKind::Keyboard, [0.0, 0.0]);
        for (from, to, port) in [(osc, vca, "in"), (env, vca, "cv"), (vca, out, "in")] {
            patch
                .connect(PortRef::new(from, "out"), PortRef::new(to, port))
                .unwrap();
        }
        patch
            .connect(PortRef::new(keyboard, "gate"), PortRef::new(env, "gate"))
            .unwrap();
        let (_handle, mut engine) = engine(48_000.0);
        engine.install(compile(&patch).unwrap());

        let mut block = [0.0f32; 512];
        let mut right = [0.0f32; 512];
        render_block(&mut engine, &mut block, &mut right, [(100, Note::On(60))]);
        assert!(block[..100].iter().all(|&x| x == 0.0));
        assert!(block[101..200].iter().any(|&x| x != 0.0));

        // Un événement hors du bloc est quand même appliqué.
        render_block(
            &mut engine,
            &mut block,
            &mut right,
            [(9_999, Note::Off(60))],
        );
        for _ in 0..200 {
            render_block(&mut engine, &mut block, &mut right, []);
        }
        assert!(block.iter().all(|&x| x == 0.0));
        // Patch mono : la droite répète la gauche.
        assert_eq!(block, right);
    }
}
