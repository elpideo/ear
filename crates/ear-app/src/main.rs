//! Application autonome d'Ear : l'éditeur dans une fenêtre, le son sur la
//! sortie audio choisie dans le module « Sortie », les notes des claviers
//! MIDI choisis dans les modules « Clavier » et « Entrée MIDI », et les notes
//! envoyées aux appareils choisis dans les modules « Sortie MIDI ».

mod audio;
mod generate;
mod midi;
mod midi_out;
mod remote;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use ear_engine::{EngineHandle, engine};
use ear_host::{Auditioner, Recorders, forward_changes, read_meters};
use ear_patch::{Links, ModuleKind, Node, Patch, PlaybackLoop, TEMPO_RANGE};
use ear_ui::{Devices, PatchEditor};
use eframe::egui;
use parking_lot::Mutex;

use audio::{AudioInput, AudioOutput, SharedFeed};
use midi::{MidiInputs, MidiSelection};
use midi_out::MidiOutputs;

/// Intervalle entre deux relevés des périphériques branchés.
const DEVICE_SCAN: Duration = Duration::from_secs(2);
/// Temps sans son reçu au bout duquel une entrée ouverte est tenue pour
/// muette, et temps entre deux essais d'ouverture d'une entrée ou d'une
/// sortie qui manque.
const DEVICE_RETRY: Duration = Duration::from_secs(2);

/// État d'une entrée ouverte.
#[derive(Copy, Clone, Debug, Default)]
struct InputHealth {
    /// Elle a disparu.
    failed: bool,
    /// Temps écoulé depuis son dernier envoi.
    silent_for: Duration,
    /// Ce n'est pas l'entrée demandée, qui est de nouveau branchée.
    wanted_is_back: bool,
}

/// Indique s'il faut (r)ouvrir l'entrée audio. `changed` : le patch en
/// demande une autre ; `open` : celle qui est ouverte ; `wanted` : le patch
/// en demande une ; `since_try` : temps écoulé depuis le dernier essai.
fn input_is_due(
    changed: bool,
    open: Option<InputHealth>,
    wanted: bool,
    since_try: Option<Duration>,
) -> bool {
    if changed {
        return true;
    }
    // Hors changement, on ne recommence pas à chaque image.
    if since_try.is_some_and(|elapsed| elapsed < DEVICE_RETRY) {
        return false;
    }
    match open {
        Some(input) => input.failed || input.silent_for >= DEVICE_RETRY || input.wanted_is_back,
        None => wanted,
    }
}
/// Délai avant d'enregistrer la session après une modification.
const AUTOSAVE_DELAY: Duration = Duration::from_secs(2);

fn main() -> eframe::Result {
    midi::watch_devices();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Ear")
            .with_inner_size([1280.0, 780.0])
            .with_min_inner_size([640.0, 400.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Ear",
        options,
        Box::new(|cc| {
            ear_ui::apply_theme(&cc.egui_ctx);
            // La barre de titre, dessinée par le système, reste sombre aussi.
            let dark = egui::ViewportCommand::SetTheme(egui::SystemTheme::Dark);
            cc.egui_ctx.send_viewport_cmd(dark);
            Ok(Box::new(EarApp::new()))
        }),
    )
}

/// Éclat du métronome à la position `beats` (en temps) : son intensité, de
/// 1 au début du temps à 0 au quart du temps, et s'il s'agit du premier
/// temps de la mesure. Les temps sont ceux du chiffrage : des croches en
/// 6/8.
fn beat_flash(beats: f64, signature: ear_patch::TimeSignature) -> (f32, bool) {
    let step = 4.0 / f64::from(signature.unit);
    let phase = (beats / step).rem_euclid(1.0);
    let strength = (1.0 - phase / 0.25).max(0.0) as f32;
    let downbeat = beats.rem_euclid(signature.bar()) < step;
    (strength, downbeat)
}

/// Compte à rebours avant le départ de la lecture, en grand au milieu de la
/// fenêtre. Il ne prend pas les clics : on travaille dessous.
fn show_count_in(ctx: &egui::Context, left: u32) {
    egui::Area::new(egui::Id::new("ear-count-in"))
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .interactable(false)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                // La même largeur d'un chiffre à l'autre.
                ui.set_width(180.0);
                ui.vertical_centered(|ui| {
                    let number = egui::RichText::new(left.to_string()).size(120.0);
                    ui.add(egui::Label::new(number.color(ear_ui::INK)).selectable(false));
                    ui.add(egui::Label::new("temps avant le départ").selectable(false));
                });
            });
        });
}

/// Chiffrage de mesure, dans la barre de lecture : un bouton qui le montre
/// et ouvre les chiffrages courants, puis le nombre de temps et la valeur de
/// note d'un chiffrage au choix. Renvoie le chiffrage choisi s'il change.
fn signature_control(
    ui: &mut egui::Ui,
    signature: ear_patch::TimeSignature,
) -> Option<ear_patch::TimeSignature> {
    use ear_patch::TimeSignature;
    let mut wanted = signature;
    ui.menu_button(signature.to_string(), |ui| {
        for (count, unit) in TimeSignature::COMMON {
            let choice = TimeSignature { count, unit };
            if ui
                .selectable_label(choice == signature, choice.to_string())
                .clicked()
            {
                wanted = choice;
                ui.close_menu();
            }
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.add(
                egui::DragValue::new(&mut wanted.count)
                    .range(1..=TimeSignature::MAX_COUNT)
                    .speed(0.1),
            )
            .on_hover_text("Nombre de temps par mesure.");
            ui.label("/");
            for unit in TimeSignature::UNITS {
                ui.selectable_value(&mut wanted.unit, unit, unit.to_string())
                    .on_hover_text(
                        "Valeur d'un temps : 2 la blanche, 4 la noire, 8 la croche, \
                         16 la double croche.",
                    );
            }
        });
    })
    .response
    .on_hover_text(
        "Chiffrage de mesure : le nombre de temps d'une mesure, et la valeur de chacun. \
         Motifs, piano rolls, boucle et frise comptent leurs mesures avec lui ; le tempo \
         reste donné à la noire.",
    );
    (wanted != signature).then_some(wanted)
}

/// Tonalité du morceau, dans la barre de lecture : un bouton qui la montre
/// et ouvre les douze toniques, en majeur et en mineur. Renvoie la tonalité
/// choisie si elle change.
fn key_control(ui: &mut egui::Ui, key: ear_patch::Key) -> Option<ear_patch::Key> {
    use ear_patch::{Key, Mode};
    let mut wanted = key;
    ui.menu_button(key.name(), |ui| {
        ui.horizontal_top(|ui| {
            for mode in Mode::ALL {
                ui.vertical(|ui| {
                    for tonic in 0..12 {
                        let choice = Key::new(tonic, mode);
                        if ui.selectable_label(choice == key, choice.name()).clicked() {
                            wanted = choice;
                            ui.close_menu();
                        }
                    }
                });
            }
        });
    })
    .response
    .on_hover_text(
        "Tonalité du morceau. Ce qui est écrit en degrés la suit : dans un Motif, I, III, V \
         (bVII, V-12) sont des notes de sa gamme ; dans la grille d'accords de la frise, \
         I, vi, IV, V sont ses accords. La changer transpose ce qui est écrit ainsi ; les \
         notes et les accords écrits par leur nom (c3, Am) ne bougent pas.",
    );
    (wanted != key).then_some(wanted)
}

/// Dossier des données d'Ear : presets, modules, session.
fn data_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("Ear")
}

/// Connexion locale qu'ouvre Ear : `ear.sock` dans le dossier des données
/// d'Ear, ou, si ce chemin est trop long pour macOS (104 octets), dans le
/// dossier temporaire de l'utilisateur. Même règle dans `ear-mcp`.
fn socket_path() -> PathBuf {
    let data = dirs::data_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("Ear")
        .join("ear.sock");
    if data.as_os_str().len() < 100 {
        data
    } else {
        std::env::temp_dir().join("ear.sock")
    }
}

/// Fichier où la session est gardée d'un lancement à l'autre.
fn session_file() -> PathBuf {
    data_dir().join("Session.json")
}

/// Fichier qui retient le chemin du projet ouvert, d'un lancement à
/// l'autre.
fn project_note() -> PathBuf {
    data_dir().join("Projet.txt")
}

/// Projet ouvert lors du dernier lancement : son fichier et le patch qui y
/// est écrit, s'il se lit encore.
fn last_project() -> Option<(PathBuf, Patch)> {
    let file = PathBuf::from(std::fs::read_to_string(project_note()).ok()?.trim());
    let saved = Patch::from_json(&std::fs::read_to_string(&file).ok()?).ok()?;
    Some((file, saved))
}

/// Titre de la fenêtre : le nom du projet, marqué s'il reste des
/// modifications à enregistrer.
fn window_title(name: &str, modified: bool) -> String {
    let mark = if modified { " •" } else { "" };
    format!("{name}{mark} — Ear")
}

/// Tous les modules du patch, groupes compris.
fn all_nodes(patch: &Patch) -> Vec<&Node> {
    let mut nodes = Vec::new();
    for node in patch.nodes() {
        nodes.push(node);
        if let Some(inner) = node.inner() {
            nodes.extend(all_nodes(inner));
        }
    }
    nodes
}

/// Sortie audio demandée par le patch : celle du premier module « Sortie
/// 5.1 » ou, sans lui, du premier module « Sortie » (`None` : celle du
/// système).
fn wanted_output(patch: &Patch) -> Option<String> {
    let nodes = all_nodes(patch);
    let first = |kind| nodes.iter().find(|node| node.kind == kind);
    first(ModuleKind::SurroundOutput)
        .or_else(|| first(ModuleKind::Output))
        .and_then(|node| node.device.clone())
}

/// Le patch joue en 5.1.
fn wants_surround(patch: &Patch) -> bool {
    all_nodes(patch)
        .iter()
        .any(|node| node.kind == ModuleKind::SurroundOutput)
}

/// Entrée audio demandée par le patch : celle du premier module « Micro »,
/// ou « Son » au micro ouvert (`Some(None)` : celle du système), ou `None`
/// sans micro : l'entrée reste
/// alors fermée, et le système ne demande pas l'accès au micro.
fn wanted_input(patch: &Patch) -> Option<Option<String>> {
    all_nodes(patch)
        .into_iter()
        .find(|node| node.listens())
        .map(|node| node.device.clone())
}

/// Claviers MIDI demandés par les modules « Clavier » et « Entrée MIDI » : tous, si l'un d'eux
/// n'en choisit aucun ou s'il n'y a pas de clavier.
fn wanted_midi(patch: &Patch) -> MidiSelection {
    let keyboards: Vec<&Node> = all_nodes(patch)
        .into_iter()
        .filter(|node| node.kind.is_note_input())
        .collect();
    let named: Option<Vec<String>> = keyboards.iter().map(|k| k.device.clone()).collect();
    match named {
        Some(names) if !names.is_empty() => MidiSelection::Named(names),
        _ => MidiSelection::All,
    }
}

struct EarApp {
    patch: Patch,
    editor: PatchEditor,
    /// Télécommande du moteur qui joue, partagée avec les claviers MIDI.
    handle: Arc<Mutex<EngineHandle>>,
    output: Option<AudioOutput>,
    /// Joue une phrase seule, par-dessus le patch, sur la sortie ouverte.
    audition: Option<Auditioner>,
    /// Sortie demandée lors de la dernière ouverture.
    opened_for: Option<Option<String>>,
    /// Problème de sortie audio à signaler.
    audio_problem: Option<String>,
    /// Entrée audio ouverte pour les modules « Micro », celle demandée lors
    /// de la dernière ouverture, et le problème à signaler.
    input: Option<AudioInput>,
    input_for: Option<Option<String>>,
    input_problem: Option<String>,
    /// Dernier compte d'envois relevé sur l'entrée, et quand il a changé.
    input_beat: (u64, Instant),
    /// Dernier essai d'ouverture de l'entrée, et de la sortie.
    input_tried: Option<Instant>,
    output_tried: Option<Instant>,
    /// Mène le son de l'entrée au moteur qui joue.
    feed: SharedFeed,
    midi: MidiInputs,
    midi_out: MidiOutputs,
    devices: Devices,
    last_scan: Option<Instant>,
    playing: bool,
    /// Tempo déjà donné au moteur (`None` : rien d'envoyé).
    sent_tempo: Option<f64>,
    /// Un envoi au moteur a échoué : le patch entier est à renvoyer.
    resync: bool,
    /// Boucle de lecture déjà donnée au moteur (`None` : rien d'envoyé).
    sent_loop: Option<Option<(f64, f64)>>,
    /// Fin du morceau déjà donnée au moteur (`None` : rien d'envoyé).
    sent_end: Option<Option<f64>>,
    /// Le métronome s'entend ; et ce qui en a été donné au moteur (`None` :
    /// rien d'envoyé).
    metronome: bool,
    sent_metronome: Option<Option<(f64, f64)>>,
    /// Longueur du morceau en mesures, et le patch pour lequel elle vaut.
    song: Option<(Patch, Option<u64>)>,
    /// Frise affichée ou non, quand l'utilisateur l'a choisi.
    timeline: Option<bool>,
    /// La « Box » est affichée, à droite du plan de travail.
    launch_box: bool,
    /// Position d'où part la lecture, en temps : un moteur rouvert la
    /// reçoit de nouveau.
    start: f64,
    /// Pilotage par le serveur MCP et par le plugin Stream Deck ; `None` si
    /// une autre instance l'a.
    remote: Option<remote::Remote>,
    /// Le patch tel qu'enregistré dans la session, et quand il a changé.
    saved: Patch,
    changed_at: Option<Instant>,
    /// Écriture des enregistrements.
    recorders: Recorders,
    /// Dossiers des liens de fichiers, tels que le moteur, l'écoute et les
    /// enregistreurs les connaissent.
    sent_links: Option<Links>,
    /// Ce qu'Ear a dit du dernier export, pour l'assistant qui l'a demandé.
    last_export: Option<String>,
    /// Titre donné à la fenêtre, et fichier du projet retenu.
    title: String,
    noted_project: Option<PathBuf>,
}

impl EarApp {
    fn new() -> Self {
        let session = std::fs::read_to_string(session_file())
            .ok()
            .and_then(|json| Patch::from_json(&json).ok());
        // Sans session à reprendre : un projet vide, et les presets
        // proposés.
        let fresh = session.is_none();
        let patch = session.unwrap_or_default();
        let mut editor = PatchEditor::new(&patch, data_dir().join("Presets"));
        if fresh {
            editor.offer_presets();
        }
        editor.set_audition_available(true);
        // La barre d'outils va au-dessus de celle de lecture, qui prend les
        // boutons d'édition.
        editor.set_separate_toolbar(true);
        let noted_project = last_project().map(|(file, saved)| {
            editor.set_project(file.clone(), saved);
            file
        });
        // Moteur muet tant qu'aucune sortie n'est ouverte.
        let (handle, _) = engine(48_000.0);
        let recorders = Recorders::new();
        recorders.set_links(editor.links());
        Self {
            editor,
            title: String::new(),
            noted_project,
            saved: patch.clone(),
            patch,
            handle: Arc::new(Mutex::new(handle)),
            output: None,
            audition: None,
            opened_for: None,
            audio_problem: None,
            input: None,
            input_for: None,
            input_problem: None,
            input_beat: (0, Instant::now()),
            input_tried: None,
            output_tried: None,
            feed: SharedFeed::default(),
            midi: MidiInputs::default(),
            midi_out: MidiOutputs::default(),
            devices: Devices::default(),
            last_scan: None,
            playing: false,
            sent_tempo: None,
            resync: false,
            sent_loop: None,
            sent_end: None,
            metronome: false,
            sent_metronome: None,
            song: None,
            timeline: None,
            launch_box: false,
            start: 0.0,
            remote: {
                let _ = std::fs::create_dir_all(data_dir());
                remote::listen(&socket_path())
            },
            changed_at: None,
            recorders,
            sent_links: None,
            last_export: None,
        }
    }

    /// Ouvre la sortie audio demandée par le patch si elle a changé, si la
    /// sortie ouverte a disparu, ou s'il faut la rouvrir en 5.1.
    fn update_output(&mut self) {
        let wanted = wanted_output(&self.patch);
        let lost = self
            .output
            .as_ref()
            .is_some_and(|output| output.failed.load(Ordering::Relaxed));
        // Une sortie stéréo ne se rouvre pas : le son y est réduit. Et une
        // sortie ouverte en 5.1 le reste, pour ne pas couper le son.
        let surround = wants_surround(&self.patch);
        let widen = surround
            && self
                .output
                .as_ref()
                .is_some_and(|output| output.surround_capable && !output.is_surround());
        // Une sortie qui n'a pas pu s'ouvrir se retente : un casque Bluetooth
        // qui change de mode manque un instant.
        let missing = self.output.is_none()
            && self
                .output_tried
                .is_none_or(|at| at.elapsed() >= DEVICE_RETRY);
        if self.opened_for.as_ref() == Some(&wanted) && !lost && !widen && !missing {
            return;
        }
        self.output_tried = Some(Instant::now());
        // L'ancienne sortie se ferme avant d'ouvrir la nouvelle.
        self.output = None;
        self.audition = None;
        self.editor.stop_audition();
        self.opened_for = Some(wanted.clone());
        // Le moteur neuf reçoit des chemins complets, puis, à la fin de
        // l'image, les liens du projet.
        let patch = self.patch.resolved(self.editor.links());
        let opened = match audio::open_output(wanted.as_deref(), surround, &patch, &self.feed) {
            Ok(opened) => {
                self.audio_problem = None;
                Ok(opened)
            }
            Err(error) if wanted.is_some() => {
                // Sortie absente : celle du système, en le signalant.
                self.audio_problem = Some(format!("{error} : sortie du système utilisée"));
                audio::open_output(None, surround, &patch, &self.feed)
            }
            Err(error) => Err(error),
        };
        match opened {
            Ok((output, engines)) => {
                let handle = engines.patch;
                self.audition = Some(Auditioner::new(engines.audition));
                self.recorders
                    .set_engine(handle.shared_meters(), output.sample_rate);
                let mut shared = self.handle.lock();
                *shared = handle;
                // Moteur neuf : la position de départ aussi est à lui redonner.
                let _ = shared.seek(self.start);
                let _ = shared.set_playback(self.playing, f64::from(self.patch.tempo()));
                // Moteur neuf : la boucle et le tempo sont à lui redonner.
                self.sent_tempo = None;
                self.sent_loop = None;
                self.sent_end = None;
                self.sent_metronome = None;
                self.sent_links = None;
                self.output = Some(output);
            }
            Err(error) => self.audio_problem = Some(format!("Pas de son : {error}.")),
        }
    }

    /// Ouvre l'entrée audio demandée par les modules « Micro », la ferme
    /// s'il n'y en a plus, et la rouvre si elle a disparu, si elle s'est tue,
    /// si elle n'a pas pu s'ouvrir, ou si celle qu'on voulait est revenue.
    fn update_input(&mut self) {
        let wanted = wanted_input(&self.patch);
        let now = Instant::now();
        let open = self.input.as_ref().map(|input| {
            let beats = input.beats.load(Ordering::Relaxed);
            if beats != self.input_beat.0 {
                self.input_beat = (beats, now);
            }
            let named = wanted.as_ref().and_then(|name| name.as_ref());
            InputHealth {
                failed: input.failed.load(Ordering::Relaxed),
                silent_for: now.duration_since(self.input_beat.1),
                wanted_is_back: named.is_some_and(|name| {
                    *name != input.name && self.devices.audio_inputs.contains(name)
                }),
            }
        });
        let since_try = self.input_tried.map(|at| now.duration_since(at));
        if !input_is_due(self.input_for != wanted, open, wanted.is_some(), since_try) {
            return;
        }
        self.input_tried = Some(now);
        self.input_beat = (0, now);
        self.input = None;
        self.input_problem = None;
        self.input_for = wanted.clone();
        let Some(name) = wanted else {
            return;
        };
        let opened = match audio::open_input(name.as_deref(), self.feed.clone()) {
            Err(error) if name.is_some() => {
                self.input_problem = Some(format!("{error} : entrée du système utilisée"));
                audio::open_input(None, self.feed.clone())
            }
            opened => opened,
        };
        match opened {
            Ok(input) => self.input = Some(input),
            Err(error) => self.input_problem = Some(format!("Pas de micro : {error}.")),
        }
    }

    /// Relève les périphériques branchés et ouvre ceux que le patch demande.
    fn update_devices(&mut self) {
        let due = self.last_scan.is_none_or(|at| at.elapsed() >= DEVICE_SCAN);
        if due {
            self.last_scan = Some(Instant::now());
            self.devices = Devices {
                audio_outputs: audio::output_names(),
                audio_inputs: audio::input_names(),
                midi_inputs: midi::input_names(),
                midi_outputs: midi_out::output_names(),
            };
            self.editor.set_devices(self.devices.clone());
        }
        self.update_output();
        self.update_input();
        self.midi.update(
            wanted_midi(&self.patch),
            self.devices.midi_inputs.clone(),
            &self.handle,
        );
        let engine = self.handle.lock().shared_meters();
        self.midi_out
            .update(&self.patch, &self.devices.midi_outputs, engine);
    }

    /// Donne aux modules « Instrument » le son choisi sur le clavier MIDI,
    /// quand leur entrée MIDI le suit.
    fn follow_programs(&mut self) {
        let mut changed = false;
        for (channel, program) in self.midi.take_programs() {
            changed |= self.patch.follow_program(channel, program);
        }
        if changed {
            forward_changes(
                &mut self.handle.lock(),
                &self.patch,
                &[ear_ui::Change::Structure],
                &mut self.resync,
            );
        }
    }

    /// Enregistre la session quand le patch n'a plus bougé depuis un moment.
    fn autosave(&mut self, force: bool) {
        if self.patch == self.saved {
            self.changed_at = None;
            return;
        }
        let changed_at = *self.changed_at.get_or_insert_with(Instant::now);
        if force || changed_at.elapsed() >= AUTOSAVE_DELAY {
            let _ = std::fs::create_dir_all(data_dir());
            if std::fs::write(session_file(), self.patch.to_json()).is_ok() {
                self.saved = self.patch.clone();
                self.changed_at = None;
            }
        }
    }

    /// Donne à la fenêtre le nom du projet, et retient son fichier pour le
    /// prochain lancement.
    fn update_project(&mut self, ctx: &egui::Context) {
        let title = window_title(
            &self.editor.project_name(),
            self.editor.is_modified(&self.patch),
        );
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
        let file = self.editor.project_file().map(PathBuf::from);
        if file != self.noted_project {
            let _ = std::fs::create_dir_all(data_dir());
            let _ = match &file {
                Some(file) => std::fs::write(project_note(), file.to_string_lossy().as_bytes()),
                None => std::fs::remove_file(project_note()),
            };
            self.noted_project = file;
        }
    }

    /// Répond aux demandes du serveur MCP et du plugin Stream Deck.
    fn serve_remote(&mut self) {
        let requests: Vec<remote::Request> = match &self.remote {
            Some(remote) => remote.pending().collect(),
            None => return,
        };
        for request in requests {
            let result = self.remote_call(&request.tool, &request.args);
            request.answer(result);
        }
    }

    /// Traite une demande du serveur MCP (voir `ear-mcp` pour les outils) ou
    /// du plugin Stream Deck (`deck`, voir `streamdeck/`).
    fn remote_call(&mut self, tool: &str, args: &serde_json::Value) -> Result<String, String> {
        use serde_json::json;
        let mut changes = Vec::new();
        let text = match tool {
            "status" => {
                let playback_loop = self.patch.playback_loop();
                let status = json!({
                    "project": self.editor.project_name(),
                    "modified": self.editor.is_modified(&self.patch),
                    "playing": self.playing,
                    "tempo": self.patch.tempo(),
                    "playhead_beats": self.handle.lock().meters().beats(),
                    "signature": self.patch.time_signature().to_string(),
                    "key": self.patch.key().to_string(),
                    "form": self.patch.form_text(),
                    "chords": self.patch.chords_text(),
                    "song_bars": self.song_bars(),
                    "loop": {
                        "enabled": playback_loop.enabled,
                        "whole_song": playback_loop.whole,
                        "start_bar": playback_loop.start,
                        "end_bar": playback_loop.end,
                    },
                    "audio_output": self.output.as_ref().map(|o| o.name.clone()),
                    "midi_keyboards": self.midi.connected(),
                    "midi_outputs": self.midi_out.connected(),
                    "track_groups": self.patch.track_groups().len(),
                    "box_lit": self
                        .editor
                        .track_infos(&self.patch)
                        .iter()
                        .filter(|track| track.lit)
                        .map(|track| track.title.clone())
                        .collect::<Vec<_>>(),
                    "export": {
                        "running": self.recorders.is_exporting(),
                        "last": self.last_export,
                    },
                });
                serde_json::to_string_pretty(&status).unwrap_or_default()
            }
            "get_patch" => {
                let modules = modules_report(&self.patch, &[]);
                let patch = json!({
                    "script": ear_patch::to_script(&self.patch),
                    "modules": modules,
                });
                serde_json::to_string_pretty(&patch).unwrap_or_default()
            }
            "set_patch" => {
                let script = args["script"].as_str().ok_or("« script » manquant")?;
                changes = self
                    .editor
                    .apply_script(script, &mut self.patch)
                    .map_err(|e| format!("script refusé, {e}"))?;
                format!(
                    "Patch remplacé : {} modules, {} câbles (annulable dans Ear).",
                    self.patch.nodes().len(),
                    self.patch.cables().len()
                )
            }
            "set_param" => {
                let (level, id) = module_level(&mut self.patch, &args["node"])?;
                let param = args["param"].as_str().ok_or("« param » manquant")?;
                let value = args["value"].as_f64().ok_or("« value » : un nombre")? as f32;
                let set = level
                    .set_param(id, param, value)
                    .map_err(|e| e.to_string())?;
                changes.push(ear_ui::Change::Structure);
                format!("{param} = {set}")
            }
            "set_program" => {
                let (level, id) = module_level(&mut self.patch, &args["node"])?;
                let text = args["text"].as_str().ok_or("« text » manquant")?;
                level
                    .set_program(id, text.to_owned())
                    .map_err(|e| e.to_string())?;
                changes.push(ear_ui::Change::Structure);
                "Programme appliqué.".to_owned()
            }
            "transport" => {
                if let Some(tempo) = args["tempo"].as_f64() {
                    self.patch.set_tempo(tempo as f32);
                    if self.patch.tempo_module().is_some() {
                        changes.push(ear_ui::Change::Structure);
                    }
                }
                if let Some(signature) = args["signature"].as_str() {
                    let signature = signature.parse().map_err(|e: String| e)?;
                    self.patch.set_time_signature(signature);
                    changes.push(ear_ui::Change::Structure);
                }
                if let Some(form) = args["form"].as_str() {
                    self.patch
                        .set_form(form.to_owned())
                        .map_err(|e| format!("forme refusée, {e}"))?;
                    changes.push(ear_ui::Change::Structure);
                }
                if let Some(key) = args["key"].as_str() {
                    self.patch.set_key(key.parse().map_err(|e: String| e)?);
                    changes.push(ear_ui::Change::Structure);
                }
                if let Some(chords) = args["chords"].as_str() {
                    self.patch
                        .set_chords(chords.to_owned())
                        .map_err(|e| format!("grille refusée, {e}"))?;
                    changes.push(ear_ui::Change::Structure);
                }
                if let Some(bar) = args["bar"].as_u64() {
                    let beats = bar.saturating_sub(1) as f64 * self.patch.bar();
                    changes.push(ear_ui::Change::Seek(beats));
                }
                if let Some(playing) = args["playing"].as_bool() {
                    self.playing = playing;
                }
                if let Some(wanted) = args.get("loop").filter(|l| l.is_object()) {
                    let mut region = self.patch.playback_loop();
                    if let Some(enabled) = wanted["enabled"].as_bool() {
                        region.enabled = enabled;
                    }
                    if let Some(whole) = wanted["whole_song"].as_bool() {
                        region.whole = whole;
                    }
                    if let Some(start) = wanted["start_bar"].as_u64() {
                        region.start = start.min(u64::from(PlaybackLoop::MAX_BAR)) as u32;
                    }
                    if let Some(end) = wanted["end_bar"].as_u64() {
                        region.end = end.min(u64::from(PlaybackLoop::MAX_BAR)) as u32;
                    }
                    self.patch.set_playback_loop(region);
                }
                self.send_playback();
                let playback_loop = self.patch.playback_loop();
                format!(
                    "{} à {} bpm, en {} ; boucle {} (mesures {} à {}).",
                    if self.playing { "Lecture" } else { "Arrêt" },
                    self.patch.tempo(),
                    self.patch.time_signature(),
                    if playback_loop.enabled {
                        "active"
                    } else {
                        "inactive"
                    },
                    playback_loop.start,
                    playback_loop.end
                )
            }
            "tracks" => {
                changes = remote_tracks(&mut self.editor, &mut self.patch, args)?;
                tracks_report(&mut self.editor, &self.patch)
            }
            "generate" => {
                let (text, made) =
                    generate::remote_generate(&mut self.editor, &mut self.patch, args)?;
                changes = made;
                text
            }
            "export" => self.remote_export(args)?,
            "deck" => {
                if let Some(slot) = args.get("press") {
                    changes = deck_press(&mut self.editor, &mut self.patch, slot)?;
                }
                let play = match &args["play"] {
                    serde_json::Value::Bool(play) => Some(*play),
                    serde_json::Value::String(play) if play == "toggle" => Some(!self.playing),
                    _ => None,
                };
                if let Some(play) = play {
                    self.playing = play;
                    self.send_playback();
                }
                let beats = self.handle.lock().meters().beats();
                deck_report(&mut self.editor, &self.patch, self.playing, beats).to_string()
            }
            "describe_modules" => {
                let text = ear_ui::describe_modules(args["kind"].as_str());
                if text.is_empty() {
                    return Err("type de module inconnu".to_owned());
                }
                text
            }
            other => return Err(format!("outil inconnu : {other}")),
        };
        self.note_start(&changes);
        forward_changes(
            &mut self.handle.lock(),
            &self.patch,
            &changes,
            &mut self.resync,
        );
        Ok(text)
    }

    /// Outil `ear_export` : lance l'écriture du morceau dans un fichier.
    fn remote_export(&mut self, args: &serde_json::Value) -> Result<String, String> {
        let file = PathBuf::from(args["file"].as_str().ok_or("« file » manquant")?);
        if !file.is_absolute() {
            return Err("« file » : un chemin complet, depuis la racine".to_owned());
        }
        let extension = file.extension().and_then(|e| e.to_str()).unwrap_or("");
        let extension = extension.to_ascii_lowercase();
        if !["wav", "mp3", "ogg"].contains(&extension.as_str()) {
            return Err("« file » finit par .wav, .mp3 ou .ogg : c'est le format".to_owned());
        }
        let surround = args["surround"].as_bool().unwrap_or(false);
        if surround && extension != "wav" {
            return Err("le 5.1 ne s'exporte qu'en WAV".to_owned());
        }
        if surround && !ear_ui::has_surround_output(&self.patch) {
            return Err("le patch n'a pas de module « Sortie 5.1 »".to_owned());
        }
        if !file.parent().is_some_and(|folder| folder.is_dir()) {
            return Err("le dossier de « file » n'existe pas".to_owned());
        }
        if file.exists() && args["overwrite"].as_bool() != Some(true) {
            return Err(
                "ce fichier existe déjà : « overwrite » à true pour le remplacer".to_owned(),
            );
        }
        if self.recorders.is_exporting() {
            return Err("un export est déjà en cours".to_owned());
        }
        self.last_export = None;
        let request = ear_ui::RecorderRequest::Export {
            file: file.clone(),
            surround,
        };
        self.recorders
            .handle(request, &self.patch, f64::from(self.patch.tempo()));
        Ok(format!(
            "Export lancé vers {} : il prend quelques secondes. ear_status dit quand il est \
             fini (« export »).",
            file.display()
        ))
    }

    /// Retient la position de départ que la frise vient de donner.
    fn note_start(&mut self, changes: &[ear_ui::Change]) {
        for change in changes {
            if let ear_ui::Change::Seek(beats) = *change {
                self.start = beats;
                self.editor.set_playback_start(beats);
            }
        }
    }

    /// La frise est affichée : au choix de l'utilisateur, ou d'elle-même dès
    /// que le morceau a une forme.
    fn timeline_shown(&self) -> bool {
        self.timeline
            .unwrap_or_else(|| !self.patch.form_text().is_empty())
    }

    /// Longueur du morceau, en mesures (voir [`Patch::song_bars`]) ; elle
    /// n'est recomptée que si le patch a changé.
    fn song_bars(&mut self) -> Option<u64> {
        match &self.song {
            Some((patch, bars)) if *patch == self.patch => *bars,
            _ => {
                let bars = self.patch.song_bars();
                self.song = Some((self.patch.clone(), bars));
                bars
            }
        }
    }

    /// Donne au moteur la boucle de lecture du patch (les mesures choisies,
    /// ou tout le morceau), et sans boucle la fin du morceau, où la lecture
    /// s'arrête.
    fn send_loop(&mut self) {
        let playback_loop = self.patch.playback_loop();
        let song = self.song_bars().map(|bars| bars as f64 * self.patch.bar());
        let region = match playback_loop.whole {
            true if playback_loop.enabled => song.map(|end| (0.0, end)),
            _ => playback_loop.beats(self.patch.bar()),
        };
        let end = song.filter(|_| !playback_loop.enabled);
        let mut handle = self.handle.lock();
        if self.sent_loop != Some(region) && handle.set_loop(region).is_ok() {
            self.sent_loop = Some(region);
        }
        if self.sent_end != Some(end) && handle.set_end(end).is_ok() {
            self.sent_end = Some(end);
        }
        // Le métronome bat les temps du chiffrage : des croches en 6/8.
        let signature = self.patch.time_signature();
        let grid = self
            .metronome
            .then(|| (4.0 / f64::from(signature.unit), signature.bar()));
        if self.sent_metronome != Some(grid) && handle.set_metronome(grid).is_ok() {
            self.sent_metronome = Some(grid);
        }
    }

    /// Donne au moteur la boucle, puis la lecture et le tempo. La boucle
    /// d'abord : une lecture lancée en même temps part de son début.
    fn send_playback(&mut self) {
        self.send_loop();
        let tempo = f64::from(self.patch.tempo());
        let sent = self.handle.lock().set_playback(self.playing, tempo);
        self.sent_tempo = sent.is_ok().then_some(tempo);
    }

    /// Boucle de lecture : l'activer, sur tout le morceau ou de sa mesure de
    /// départ à sa mesure de fin.
    fn loop_controls(&mut self, ui: &mut egui::Ui) {
        let mut region = self.patch.playback_loop();
        ear_ui::toggle(ui, &mut region.enabled, "⟲ Boucle").on_hover_text(
            "Enfoncé : la lecture reprend en boucle, sur les mesures choisies ou, avec \
                 « Tout », sur le morceau entier. Relâché : le morceau est joué une fois, \
                 puis la lecture s'arrête. Le programme du module « Tempo » et les courbes \
                 suivent le temps écoulé et ne rebouclent pas.",
        );
        ear_ui::toggle(ui, &mut region.whole, "Tout").on_hover_text(
            "Avec « Boucle » : tout le morceau est rejoué en boucle, sans tenir compte des \
             mesures de départ et de fin.",
        );
        ui.add_enabled_ui(region.enabled && !region.whole, |ui| {
            ui.label("mes.");
            ui.add(
                egui::DragValue::new(&mut region.start)
                    .range(1..=PlaybackLoop::MAX_BAR)
                    .speed(0.1),
            )
            .on_hover_text("Première mesure de la boucle.");
            ui.label("à");
            ui.add(
                egui::DragValue::new(&mut region.end)
                    .range(1..=PlaybackLoop::MAX_BAR)
                    .speed(0.1),
            )
            .on_hover_text("Dernière mesure de la boucle, jouée en entier.");
            // Durée de la boucle au tempo affiché.
            let bars = f64::from(region.end.saturating_sub(region.start) + 1);
            ui.weak(format!(
                "{:.1} s",
                bars * self.patch.bar() * 60.0 / f64::from(self.patch.tempo())
            ));
        });
        // La fin ne passe pas avant le départ : elle le suit.
        if region.end < region.start {
            region.end = region.start;
        }
        if region != self.patch.playback_loop() {
            self.patch.set_playback_loop(region);
        }
    }

    /// Temps restant avant le départ de la lecture, pendant son compte à
    /// rebours.
    fn count_in(&self) -> Option<u32> {
        let count_in = self.handle.lock().meters().count_in();
        count_in.filter(|_| self.playing)
    }

    /// Barre de lecture : lecture, tempo, état des périphériques, puis
    /// Annuler, Rétablir et Couper les notes. Le nom du projet est dans la
    /// barre de titre de la fenêtre.
    fn transport(&mut self, ui: &mut egui::Ui) -> Vec<ear_ui::Change> {
        let mut changes = Vec::new();
        ui.horizontal(|ui| {
            let typing = ear_ui::typing(ui.ctx());
            let space =
                !typing && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Space));
            let count_in = self.count_in();
            let label = match count_in {
                Some(left) => format!("■ Départ dans {left}"),
                None if self.playing => "■ Arrêt".to_owned(),
                None => "▶ Lecture".to_owned(),
            };
            // Métronome : le bouton s'allume à chaque temps, et en rouge au
            // premier temps de la mesure.
            let beats = self.handle.lock().meters().beats();
            let normal = ui.visuals().widgets.inactive.weak_bg_fill;
            let signature = self.patch.time_signature();
            let fill = match beats.map(|beats| beat_flash(beats, signature)) {
                Some((strength, true)) => normal.lerp_to_gamma(ear_ui::LIVE, strength),
                Some((strength, false)) => normal.lerp_to_gamma(ear_ui::INK, 0.5 * strength),
                None => normal,
            };
            let toggle = ui.add(egui::Button::new(label).fill(fill)).on_hover_text(
                "Lance ou arrête séquenceurs et piano rolls (Espace). En lecture, il \
                     s'allume à chaque temps, plus fort au premier de la mesure. Quand le \
                     métronome s'entend, la lecture part après un compte à rebours.",
            );
            let mut changed = false;
            if toggle.clicked() || space {
                self.playing = !self.playing;
                changed = true;
            }
            ui.label("Tempo");
            // Un module « Tempo » règle le tempo du patch : le champ le
            // reprend et le modifie.
            let module = self.patch.tempo_module();
            let mut tempo = self.patch.tempo();
            let (min, max) = TEMPO_RANGE;
            let field = ui
                .add(
                    egui::DragValue::new(&mut tempo)
                        .range(min..=max)
                        .speed(0.5)
                        .suffix(" bpm"),
                )
                .on_hover_text(if module.is_some() {
                    "Réglé par le module « Tempo » du patch."
                } else {
                    "Tempo de lecture, gardé avec le projet. Un module « Tempo » dans le patch le remplace."
                });
            if field.changed() {
                self.patch.set_tempo(tempo);
                if let Some(id) = module {
                    // Le tempo est le premier réglage du module : rang 0.
                    let tempo = self.patch.tempo();
                    self.resync |= self.handle.lock().set_param(id, 0, tempo).is_err();
                }
            }
            let speaker = if self.metronome { "🔊" } else { "🔇" };
            let heard = ui
                .selectable_label(self.metronome, speaker)
                .on_hover_text(match self.metronome {
                    true => "Le métronome s'entend, en lecture comme à l'arrêt : un clic à \
                             chaque temps, plus aigu au premier de la mesure. La lecture part \
                             au début d'une mesure, après un compte à rebours d'au moins cinq \
                             temps. Cliquer pour le couper.",
                    false => "Faire entendre le métronome : un clic à chaque temps, plus aigu \
                              au premier de la mesure, même à l'arrêt. La lecture part alors \
                              après un compte à rebours. Il n'est ni enregistré ni rendu avec \
                              le morceau.",
                });
            if heard.clicked() {
                self.metronome = !self.metronome;
            }
            if let Some(signature) = signature_control(ui, self.patch.time_signature()) {
                self.patch.set_time_signature(signature);
                // Motifs, piano rolls et programmes se recalent sur la mesure.
                changes.push(ear_ui::Change::Structure);
            }
            if let Some(key) = key_control(ui, self.patch.key()) {
                self.patch.set_key(key);
                // Les motifs écrits en degrés changent de notes.
                changes.push(ear_ui::Change::Structure);
            }
            // Pendant un programme de tempo, le tempo joué à côté du réglage.
            let reading = {
                let handle = self.handle.lock();
                let meters = handle.meters();
                meters.program_segment().map(|_| meters.tempo())
            };
            if let Some(tempo) = reading {
                ui.label(format!("▶ {tempo:.0} bpm"))
                    .on_hover_text("Tempo joué par le programme du module « Tempo ».");
            }
            ui.separator();
            self.loop_controls(ui);
            // La boucle, réglée ici ou venue d'un projet ouvert, suit le
            // patch ; sans elle, la lecture s'arrête à la fin du morceau.
            self.send_loop();
            if self.handle.lock().meters().take_ended() && self.playing {
                self.playing = false;
                changed = true;
            }
            // Le tempo aussi.
            let tempo = f64::from(self.patch.tempo());
            if changed || self.sent_tempo != Some(tempo) {
                let sent = self.handle.lock().set_playback(self.playing, tempo);
                self.sent_tempo = sent.is_ok().then_some(tempo);
            }
            ui.separator();
            match &self.output {
                Some(output) => ui.label(format!(
                    "Sortie : {} · {} Hz",
                    output.name, output.sample_rate
                )),
                None => ui.label("Sortie : aucune"),
            };
            if let Some(output) = &self.output
                && wants_surround(&self.patch)
            {
                if output.is_surround() {
                    ui.label("5.1");
                } else {
                    ui.label("5.1 réduit en stéréo").on_hover_text(
                        "Cette sortie audio a moins de six canaux : le centre et les arrières \
                         sont mêlés à la gauche et à la droite, sans le canal des graves.",
                    );
                }
            }
            if let Some(problem) = &self.audio_problem {
                ui.colored_label(ui.visuals().warn_fg_color, problem);
            }
            if let Some(input) = &self.input {
                ui.label(format!("Micro : {}", input.name));
            }
            if let Some(problem) = &self.input_problem {
                ui.colored_label(ui.visuals().warn_fg_color, problem);
            }
            ui.separator();
            match self.midi.connected() {
                [] => ui.weak("Aucun clavier MIDI"),
                names => ui.label(format!("MIDI : {}", names.join(", "))),
            };
            let outputs = self.midi_out.connected();
            if !outputs.is_empty() {
                ui.label(format!("→ {}", outputs.join(", ")))
                    .on_hover_text("Appareils où jouent les modules « Sortie MIDI ».");
            }
            if ui
                .small_button("↻")
                .on_hover_text(
                    "Rechercher les appareils MIDI branchés et les reconnecter. Un clavier \
                     branché est d'ordinaire trouvé tout seul en quelques secondes.",
                )
                .clicked()
            {
                self.midi.reset();
                self.midi_out.reset();
                self.last_scan = None;
            }
            ui.separator();
            changes = self.editor.edit_buttons(ui, &mut self.patch);
        });
        changes
    }
}

impl EarApp {
    /// Les liens de fichiers partent du dossier du projet : quand il change,
    /// le moteur, l'écoute et les enregistreurs l'apprennent, et le patch est
    /// recompilé avec les fichiers désignés.
    fn follow_links(&mut self, changes: &mut Vec<ear_ui::Change>) {
        if self.sent_links.as_ref() == Some(self.editor.links()) {
            return;
        }
        let links = self.editor.links().clone();
        self.handle.lock().set_links(&links);
        if let Some(audition) = &mut self.audition {
            audition.set_links(&links);
        }
        self.recorders.set_links(&links);
        self.sent_links = Some(links);
        if !changes.contains(&ear_ui::Change::Structure) {
            changes.push(ear_ui::Change::Structure);
        }
    }
}

impl eframe::App for EarApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.update_devices();
        self.follow_programs();
        self.serve_remote();
        // La barre d'outils de l'éditeur, puis celle de lecture.
        let mut changes = egui::TopBottomPanel::top("ear-toolbar")
            .show(ctx, |ui| {
                // La frise d'abord, tout à droite : le reste de la ligne
                // prend la place qu'elle laisse, et ne la pousse pas dehors.
                let right = egui::Layout::right_to_left(egui::Align::Center);
                // Une ligne de la hauteur d'un bouton, comme `Ui::horizontal`.
                let line = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
                ui.allocate_ui_with_layout(line, right, |ui| {
                    let mut timeline = self.timeline_shown();
                    let toggle = ear_ui::toggle(ui, &mut timeline, "▤ Frise").on_hover_text(
                        "La frise du morceau, en bas : sa forme section par section, et une \
                         ligne par source de notes. On y place la lecture, on y boucle une \
                         section et on y pose les départs.",
                    );
                    if toggle.changed() {
                        self.timeline = Some(timeline);
                    }
                    ear_ui::toggle(ui, &mut self.launch_box, "▦ Box").on_hover_text(
                        "La « Box », à droite du plan de travail : un bouton carré par groupe \
                         de pistes et par piste sans groupe. Un clic lance le bouton au début \
                         de la prochaine mesure, et il reprend tant qu'il est allumé ; un \
                         autre clic l'arrête à la prochaine mesure.",
                    );
                    ui.separator();
                    let left = egui::Layout::left_to_right(egui::Align::Center);
                    ui.with_layout(left, |ui| {
                        ui.set_clip_rect(ui.max_rect().intersect(ui.clip_rect()));
                        self.editor.toolbar_row(ui, &mut self.patch)
                    })
                    .inner
                })
                .inner
            })
            .inner;
        changes.extend(
            egui::TopBottomPanel::top("ear-transport")
                .show(ctx, |ui| self.transport(ui))
                .inner,
        );
        read_meters(&self.handle.lock(), &self.patch, &mut self.editor);
        self.editor.set_recorders(self.recorders.status());
        if self.timeline_shown() {
            let timeline = egui::TopBottomPanel::bottom("ear-timeline")
                .resizable(true)
                .default_height(170.0)
                .min_height(80.0)
                .show(ctx, |ui| self.editor.timeline(ui, &mut self.patch));
            changes.extend(timeline.inner);
        }
        if self.launch_box {
            // La moitié droite du plan de travail, d'office.
            let half = ctx.available_rect().width() / 2.0;
            let launch_box = egui::SidePanel::right("ear-box")
                .resizable(true)
                .default_width(half)
                .min_width(120.0)
                .show(ctx, |ui| self.editor.launch_box(ui, &mut self.patch));
            changes.extend(launch_box.inner);
        }
        changes.extend(
            egui::CentralPanel::default()
                .show(ctx, |ui| self.editor.show(ui, &mut self.patch))
                .inner,
        );
        self.follow_links(&mut changes);
        forward_changes(
            &mut self.handle.lock(),
            &self.patch,
            &changes,
            &mut self.resync,
        );
        if let Some(left) = self.count_in() {
            show_count_in(ctx, left);
        }
        match &mut self.audition {
            Some(audition) => audition.follow(&mut self.editor, &changes),
            // Pas de sortie : rien ne peut jouer la phrase.
            None => self.editor.stop_audition(),
        }
        if changes.contains(&ear_ui::Change::AllNotesOff) {
            self.midi_out.silence();
        }
        self.note_start(&changes);
        for request in self.editor.take_recorder_requests() {
            self.recorders
                .handle(request, &self.patch, f64::from(self.patch.tempo()));
        }
        if let Some(message) = self.recorders.take_export_message() {
            self.last_export = Some(message.clone());
            self.editor.set_status(message);
        }
        self.recorders.sync(&self.patch);
        self.update_project(ctx);
        self.autosave(false);
        // Les niveaux bougent sans que rien ne soit touché : la fenêtre se
        // redessine en continu.
        ctx.request_repaint();
    }
}

impl Drop for EarApp {
    fn drop(&mut self) {
        self.autosave(true);
    }
}

/// Modules d'un patch pour l'assistant, ceux des groupes de modules
/// compris : `path` est la suite des groupes ouverts pour arriver à ce patch.
/// Le champ « node » désigne le module auprès des autres outils : son
/// identifiant dans le patch principal, le chemin jusqu'à lui dans un groupe.
fn modules_report(patch: &Patch, path: &[ear_patch::NodeId]) -> Vec<serde_json::Value> {
    use serde_json::json;
    let describe = |n: &Node| {
        let params: serde_json::Map<String, serde_json::Value> = n
            .kind
            .params()
            .iter()
            .zip(n.param_values())
            .map(|(p, v)| (p.id.to_owned(), json!(v)))
            .collect();
        let mut module = json!({
            "id": n.id.0,
            "kind": n.kind.id(),
            "name": n.label.clone().unwrap_or_else(|| n.kind.label().to_owned()),
            "params": params,
            "program": (n.kind.has_program()).then(|| n.program().to_owned()),
            "position": n.position,
        });
        let here: Vec<ear_patch::NodeId> = path.iter().copied().chain([n.id]).collect();
        if !path.is_empty() {
            module["node"] = json!(here.iter().map(|id| id.0).collect::<Vec<_>>());
        }
        if let Some(inner) = n.inner() {
            module["modules"] = json!(modules_report(inner, &here));
        }
        module
    };
    patch.nodes().iter().map(describe).collect()
}

/// Patch où se trouve le module que désigne `node`, et son identifiant
/// là : un identifiant du patch principal, ou la liste des groupes de
/// modules à ouvrir suivie du module (champ « node » de `get_patch`).
fn module_level<'a>(
    patch: &'a mut Patch,
    node: &serde_json::Value,
) -> Result<(&'a mut Patch, ear_patch::NodeId), String> {
    use ear_patch::NodeId;
    let key: Option<Vec<NodeId>> = match node {
        serde_json::Value::Array(ids) => ids.iter().map(|id| id.as_u64().map(NodeId)).collect(),
        other => other.as_u64().map(|id| vec![NodeId(id)]),
    };
    let wrong = "« node » : l'identifiant d'un module, ou le chemin jusqu'à lui dans ses groupes (champ « node » de ear_get_patch)";
    let key = key.ok_or(wrong)?;
    let (id, path) = key.split_last().ok_or(wrong)?;
    for (depth, group) in path.iter().enumerate() {
        match patch.subpatch(&path[..depth]).and_then(|p| p.node(*group)) {
            None => return Err(format!("pas de module {} à cet endroit", group.0)),
            Some(found) if found.inner().is_none() => {
                return Err(format!("le module {} n'est pas un groupe", group.0));
            }
            Some(_) => {}
        }
    }
    let level = patch.subpatch_mut(path).ok_or(wrong)?;
    Ok((level, *id))
}

/// Les pistes du morceau, leurs groupes et les boutons de la « Box »,
/// pour l'assistant.
fn tracks_report(editor: &mut PatchEditor, patch: &Patch) -> String {
    use serde_json::json;
    let tracks: Vec<serde_json::Value> = editor
        .track_infos(patch)
        .iter()
        .map(|track| {
            json!({
                "track": track.key.iter().map(|id| id.0).collect::<Vec<_>>(),
                "name": track.title,
                "group": track.group,
                "waits_for_cue": track.waits,
                "cues": track.cues,
                "lit": track.lit,
                "muted": track.muted,
            })
        })
        .collect();
    let groups: Vec<serde_json::Value> = patch
        .track_groups()
        .iter()
        .map(|group| {
            let key = |key: &ear_patch::TrackKey| key.iter().map(|id| id.0).collect::<Vec<_>>();
            json!({
                "group": group.id,
                "name": group.name,
                "tracks": group.tracks.iter().map(key).collect::<Vec<_>>(),
                "cues": group.cues().write(),
                "lit": group.live,
            })
        })
        .collect();
    let report = json!({ "tracks": tracks, "groups": groups });
    serde_json::to_string_pretty(&report).unwrap_or_default()
}

/// Demande `deck` : ce qu'une surface de contrôle (le plugin Stream Deck)
/// montre d'Ear. La lecture, la mesure et le temps joués (comptés de 1,
/// absents à l'arrêt), et les boutons de la « Box » dans leur ordre, chacun
/// avec la couleur de son ruban et ce qui le désigne auprès de `press` : son
/// groupe de pistes, ou sa piste.
fn deck_report(
    editor: &mut PatchEditor,
    patch: &Patch,
    playing: bool,
    beats: Option<f64>,
) -> serde_json::Value {
    use ear_patch::BoxSlot;
    use serde_json::json;
    let buttons: Vec<serde_json::Value> = editor
        .box_buttons(patch)
        .into_iter()
        .map(|button| {
            let [red, green, blue] = button.color;
            let mut shown = json!({
                "title": button.title,
                "tracks": button.tracks,
                "lit": button.lit,
                "muted": button.muted,
                "color": format!("#{red:02X}{green:02X}{blue:02X}"),
            });
            match button.slot {
                BoxSlot::Group(id) => shown["group"] = json!(id),
                BoxSlot::Track(key) => {
                    shown["track"] = json!(key.iter().map(|id| id.0).collect::<Vec<_>>());
                }
            }
            shown
        })
        .collect();
    let signature = patch.time_signature();
    let step = 4.0 / f64::from(signature.unit);
    let place = beats.filter(|beats| *beats >= 0.0).map(|beats| {
        let bar = (beats / signature.bar()).floor();
        let beat = ((beats - bar * signature.bar()) / step).floor();
        (bar as u64 + 1, beat as u64 + 1)
    });
    json!({
        "playing": playing,
        "bar": place.map(|(bar, _)| bar),
        "beat": place.map(|(_, beat)| beat),
        "buttons": buttons,
    })
}

/// Demande `deck`, « press » : un appui sur le bouton de la « Box » que
/// désigne `slot` (`{"group": …}` ou `{"track": […]}`), comme un clic.
fn deck_press(
    editor: &mut PatchEditor,
    patch: &mut Patch,
    slot: &serde_json::Value,
) -> Result<Vec<ear_ui::Change>, String> {
    use ear_patch::{BoxSlot, NodeId, TrackKey};
    let group = slot["group"].as_u64().map(|id| BoxSlot::Group(id as u32));
    let track = slot["track"].as_array().and_then(|ids| {
        let key: Option<TrackKey> = ids.iter().map(|id| id.as_u64().map(NodeId)).collect();
        key.map(BoxSlot::Track)
    });
    let slot = group
        .or(track)
        .ok_or("« press » : un bouton, par son « group » ou sa « track »")?;
    let buttons = editor.box_buttons(patch);
    let button = buttons.iter().find(|button| button.slot == slot);
    let lit = button.ok_or("ce bouton n'est plus dans la Box")?.lit;
    editor.set_box_button(patch, &slot, !lit);
    Ok(vec![ear_ui::Change::Structure])
}

/// Outil `ear_tracks` : groupes de pistes, départs et boutons de la
/// « Box ». Sans « action », rien ne change.
fn remote_tracks(
    editor: &mut PatchEditor,
    patch: &mut Patch,
    args: &serde_json::Value,
) -> Result<Vec<ear_ui::Change>, String> {
    use ear_patch::{BoxSlot, Cues, NodeId, TrackKey};
    let Some(action) = args["action"].as_str() else {
        return Ok(Vec::new());
    };
    // Une piste : l'identifiant d'un module du patch principal, ou la
    // liste « track » que donne l'outil.
    let known = editor.track_infos(patch);
    let key = |value: &serde_json::Value| -> Result<TrackKey, String> {
        let key: Option<TrackKey> = match value {
            serde_json::Value::Array(ids) => ids.iter().map(|id| id.as_u64().map(NodeId)).collect(),
            other => other.as_u64().map(|id| vec![NodeId(id)]),
        };
        let key = key.filter(|key| !key.is_empty());
        let key = key.ok_or("« track » : l'identifiant d'une piste (champ « track »)")?;
        match known.iter().any(|track| track.key == key) {
            true => Ok(key),
            false => Err("cette piste n'existe pas (voir la liste sans « action »)".to_owned()),
        }
    };
    let group = |patch: &Patch| -> Result<u32, String> {
        let id = args["group"]
            .as_u64()
            .ok_or("« group » : le numéro d'un groupe")? as u32;
        match patch.track_group(id) {
            Some(_) => Ok(id),
            None => Err(format!("pas de groupe {id}")),
        }
    };
    let cues = || -> Result<Cues, String> {
        let text = args["cues"]
            .as_str()
            .ok_or("« cues » : un texte, par exemple « 1 5-12 »")?;
        Cues::parse(text).map_err(|e| format!("départs refusés, {}", e.message))
    };
    match action {
        "group" => {
            let wanted = args["tracks"]
                .as_array()
                .ok_or("« tracks » : une liste de pistes")?;
            let keys = wanted.iter().map(&key).collect::<Result<Vec<_>, _>>()?;
            let id = patch.group_tracks(&keys).ok_or("aucune piste à grouper")?;
            if let Some(name) = args["name"].as_str() {
                patch.rename_track_group(id, name);
            }
        }
        "add" => {
            let (id, key) = (group(patch)?, key(&args["track"])?);
            patch.add_track_to_group(id, &key, None);
        }
        "ungroup" => {
            let key = key(&args["track"])?;
            if !patch.ungroup_track(&key) {
                return Err("cette piste n'est dans aucun groupe".to_owned());
            }
        }
        "dissolve" => {
            let id = group(patch)?;
            patch.remove_track_group(id);
        }
        "rename" => {
            let id = group(patch)?;
            let name = args["name"].as_str().ok_or("« name » manquant")?;
            if !patch.rename_track_group(id, name) {
                return Err("un groupe a un nom".to_owned());
            }
        }
        "cues" if args.get("group").is_some() => {
            let (id, cues) = (group(patch)?, cues()?);
            patch.set_track_group_cues(id, &cues);
        }
        "cues" => {
            let (key, cues) = (key(&args["track"])?, cues()?);
            let (id, path) = key.split_last().ok_or("piste vide")?;
            let level = patch.subpatch_mut(path).ok_or("piste introuvable")?;
            level
                .set_cues(*id, &cues.write())
                .map_err(|e| e.to_string())?;
            // Des départs n'ont d'effet que sur une piste qui attend.
            let _ = level.set_param(*id, "cued", 1.0);
        }
        "launch" => {
            let on = args["on"].as_bool().ok_or("« on » : true ou false")?;
            let slot = match args.get("group") {
                Some(_) => BoxSlot::Group(group(patch)?),
                None => {
                    let key = key(&args["track"])?;
                    if patch.group_of_track(&key).is_some() {
                        return Err("cette piste est dans un groupe : c'est le groupe \
                                    qui se lance (« group »)"
                            .to_owned());
                    }
                    BoxSlot::Track(key)
                }
            };
            if !editor.set_box_button(patch, &slot, on) {
                return Err("ce bouton n'existe pas".to_owned());
            }
        }
        other => return Err(format!("action inconnue : {other}")),
    }
    Ok(vec![ear_ui::Change::Structure])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_speaker_of_the_metronome_can_be_drawn() {
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            let font = egui::TextStyle::Button.resolve(&ctx.style());
            assert!(ctx.fonts(|fonts| fonts.has_glyphs(&font, "🔊🔇")));
        });
    }

    #[test]
    fn the_metronome_flashes_at_each_beat_and_more_on_the_first() {
        let common = ear_patch::TimeSignature::default();
        assert_eq!(beat_flash(0.0, common), (1.0, true));
        assert_eq!(beat_flash(1.0, common), (1.0, false));
        assert_eq!(beat_flash(4.0, common), (1.0, true));
        assert_eq!(beat_flash(2.125, common), (0.5, false));
        assert_eq!(beat_flash(2.5, common).0, 0.0);
        // En 6/8, les temps sont des croches et la mesure dure trois noires.
        let compound = "6/8".parse().unwrap();
        assert_eq!(beat_flash(0.5, compound), (1.0, false));
        assert_eq!(beat_flash(3.0, compound), (1.0, true));
        assert_eq!(beat_flash(4.0, compound), (1.0, false));
    }

    #[test]
    fn the_signature_button_offers_common_signatures_and_a_custom_one() {
        use egui::{Event, PointerButton, Pos2, Rect, Shape, vec2};
        let ctx = egui::Context::default();
        let mut signature = ear_patch::TimeSignature::default();
        let mut frames = 0;
        // Dessine le bouton ; rend les textes à l'écran et leur place.
        let mut draw = |events: Vec<Event>, signature: &mut ear_patch::TimeSignature| {
            frames += 1;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
                time: Some(f64::from(frames) * 0.4),
                events,
                ..Default::default()
            };
            let output = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    if let Some(chosen) = signature_control(ui, *signature) {
                        *signature = chosen;
                    }
                });
            });
            let texts = output.shapes.iter().filter_map(|shape| match &shape.shape {
                Shape::Text(text) => Some((text.galley.text().to_owned(), text.pos)),
                _ => None,
            });
            texts.collect::<Vec<(String, Pos2)>>()
        };
        // Clic sur le texte `label` ; rend les textes de l'image d'après.
        let mut click = |label: &str, signature: &mut ear_patch::TimeSignature| {
            let seen = draw(Vec::new(), signature);
            let found = seen.iter().find(|(text, _)| text == label);
            let at = found
                .unwrap_or_else(|| panic!("« {label} » absent : {seen:?}"))
                .1
                + vec2(3.0, 3.0);
            let button = |pressed| Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            draw(vec![Event::PointerMoved(at)], signature);
            draw(vec![button(true)], signature);
            draw(vec![button(false)], signature);
            draw(Vec::new(), signature)
        };
        // Le bouton montre le chiffrage ; ouvert, il propose les courants.
        let open = click("4/4", &mut signature);
        for common in ["3/4", "6/8", "7/8", "12/8"] {
            assert!(
                open.iter().any(|(text, _)| text == common),
                "{common} {open:?}"
            );
        }
        let chosen = click("6/8", &mut signature);
        assert_eq!(signature.to_string(), "6/8");
        // Le menu s'est refermé, et le bouton montre le nouveau chiffrage.
        assert!(chosen.iter().any(|(text, _)| text == "6/8"), "{chosen:?}");
        assert!(!chosen.iter().any(|(text, _)| text == "12/8"), "{chosen:?}");
        // La valeur du temps se choisit à part : des doubles croches.
        click("6/8", &mut signature);
        click("16", &mut signature);
        assert_eq!(signature.to_string(), "6/16");
    }

    #[test]
    fn the_window_title_names_the_project_and_marks_unsaved_changes() {
        assert_eq!(window_title("Sans titre", true), "Sans titre • — Ear");
        assert_eq!(window_title("Ma pièce", false), "Ma pièce — Ear");
    }

    #[test]
    fn the_patch_chooses_the_audio_output_and_the_midi_keyboards() {
        let mut patch = Patch::default_synth();
        assert_eq!(wanted_output(&patch), None);
        assert_eq!(wanted_midi(&patch), MidiSelection::All);

        let out = patch.nodes()[3].id;
        let keyboard = patch.nodes()[5].id;
        patch.set_device(out, Some("Casque".into())).unwrap();
        patch.set_device(keyboard, Some("LPK25".into())).unwrap();
        assert_eq!(wanted_output(&patch).as_deref(), Some("Casque"));
        assert_eq!(
            wanted_midi(&patch),
            MidiSelection::Named(vec!["LPK25".into()])
        );

        // Un second clavier sans choix : tous les claviers sont écoutés.
        patch.add_node(ModuleKind::Keyboard, [0.0, 0.0]);
        assert_eq!(wanted_midi(&patch), MidiSelection::All);

        // Une entrée MIDI choisit son clavier comme un module « Clavier ».
        let mut input = Patch::new();
        let midi = input.add_node(ModuleKind::MidiInput, [0.0, 0.0]);
        input.set_device(midi, Some("Piano".into())).unwrap();
        assert_eq!(
            wanted_midi(&input),
            MidiSelection::Named(vec!["Piano".into()])
        );

        // Une sortie 5.1 passe avant la sortie stéréo.
        assert!(!wants_surround(&patch));
        let mut both = patch.clone();
        let surround = both.add_node(ModuleKind::SurroundOutput, [0.0, 0.0]);
        both.set_device(surround, Some("Salon".into())).unwrap();
        assert_eq!(wanted_output(&both).as_deref(), Some("Salon"));
        assert!(wants_surround(&both));

        // Les modules rangés dans un groupe comptent aussi.
        let mut outer = Patch::new();
        outer.add_subpatch(patch, None, [0.0, 0.0]);
        assert_eq!(wanted_output(&outer).as_deref(), Some("Casque"));
    }

    #[test]
    fn an_assistant_reaches_the_modules_inside_a_group() {
        use serde_json::json;
        let mut patch = Patch::new();
        let outside = patch.add_node(ModuleKind::Filter, [0.0, 0.0]);
        let filter = patch.add_node(ModuleKind::Filter, [0.0, 300.0]);
        let pattern = patch.add_node(ModuleKind::Pattern, [0.0, 600.0]);
        let group = patch.group(&[filter, pattern]).expect("un groupe");
        let inner = patch.node(group).unwrap().inner().unwrap();
        let ids: Vec<_> = inner.nodes().iter().map(|n| (n.kind, n.id)).collect();
        let inside = |kind| ids.iter().find(|(k, _)| *k == kind).unwrap().1;
        let (filter, pattern) = (inside(ModuleKind::Filter), inside(ModuleKind::Pattern));
        // La liste donne, pour chaque module d'un groupe, de quoi le désigner.
        let modules = json!(modules_report(&patch, &[]));
        let listed = modules.as_array().unwrap();
        let shown = listed.iter().find(|m| m["id"] == group.0).unwrap();
        let nodes: Vec<_> = shown["modules"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["node"].clone())
            .collect();
        assert!(nodes.contains(&json!([group.0, filter.0])), "{nodes:?}");
        assert!(listed.iter().all(|m| m.get("node").is_none()));
        // Un réglage et un programme, dans le groupe puis dehors.
        let (level, id) = module_level(&mut patch, &json!([group.0, filter.0])).unwrap();
        assert_eq!(level.set_param(id, "cutoff", 440.0), Ok(440.0));
        let (level, id) = module_level(&mut patch, &json!([group.0, pattern.0])).unwrap();
        level.set_program(id, "c3 e3".to_owned()).unwrap();
        let (level, id) = module_level(&mut patch, &json!(outside.0)).unwrap();
        assert_eq!(level.set_param(id, "cutoff", 880.0), Ok(880.0));
        let inner = patch.node(group).unwrap().inner().unwrap();
        assert_eq!(inner.node(filter).unwrap().param("cutoff"), Some(440.0));
        assert_eq!(inner.node(pattern).unwrap().program(), "c3 e3");
        assert_eq!(patch.node(outside).unwrap().param("cutoff"), Some(880.0));
        // Un chemin qui ne mène nulle part est refusé, avec la raison.
        let refused = |patch: &mut Patch, node| module_level(patch, &node).err().unwrap();
        assert!(refused(&mut patch, json!([outside.0, filter.0])).contains("pas un groupe"));
        assert!(refused(&mut patch, json!([99, filter.0])).contains("pas de module 99"));
        assert!(refused(&mut patch, json!("filtre")).contains("« node »"));
        assert!(refused(&mut patch, json!([])).contains("« node »"));
    }

    #[test]
    fn an_assistant_groups_tracks_sets_their_cues_and_presses_the_box() {
        use serde_json::json;
        let mut patch = Patch::new();
        let ids = [0.0, 300.0, 600.0].map(|y| patch.add_node(ModuleKind::Pattern, [0.0, y]).0);
        let dir = std::env::temp_dir().join(format!("ear-app-tests-{}", std::process::id()));
        let mut editor = PatchEditor::new(&patch, dir);
        let mut call = |patch: &mut Patch, args: serde_json::Value| {
            let changes = remote_tracks(&mut editor, patch, &args);
            let report = tracks_report(&mut editor, patch);
            let report: serde_json::Value = serde_json::from_str(&report).unwrap();
            (changes, report)
        };
        // Sans action : la liste, rien ne change.
        let (changes, report) = call(&mut patch, json!({}));
        assert_eq!(changes, Ok(Vec::new()));
        assert_eq!(report["tracks"].as_array().unwrap().len(), 3);
        assert_eq!(report["tracks"][0]["track"], json!([ids[0]]));
        assert_eq!(report["groups"], json!([]));
        // Un groupe de deux pistes, nommé, avec ses départs.
        let grouped = json!({ "action": "group", "tracks": [ids[0], [ids[1]]], "name": "Refrain" });
        let (changes, report) = call(&mut patch, grouped);
        assert_eq!(changes, Ok(vec![ear_ui::Change::Structure]));
        let group = report["groups"][0]["group"].as_u64().unwrap();
        assert_eq!(report["groups"][0]["name"], "Refrain");
        assert_eq!(report["tracks"][1]["group"], group);
        assert_eq!(report["tracks"][1]["waits_for_cue"], true);
        let cues = json!({ "action": "cues", "group": group, "cues": "3-4 9" });
        assert_eq!(call(&mut patch, cues).1["groups"][0]["cues"], "3-4 9");
        // Son bouton de la « Box », allumé.
        let lit = json!({ "action": "launch", "group": group, "on": true });
        let (_, report) = call(&mut patch, lit);
        assert_eq!(report["groups"][0]["lit"], true);
        assert_eq!(report["tracks"][0]["lit"], true);
        assert_eq!(
            report["tracks"][2]["lit"], true,
            "une piste qui tourne seule"
        );
        // La piste seule : ses propres départs, puis son bouton.
        let cues = json!({ "action": "cues", "track": ids[2], "cues": "2" });
        let (_, report) = call(&mut patch, cues);
        assert_eq!(report["tracks"][2]["cues"], "2");
        assert_eq!(report["tracks"][2]["lit"], false, "elle attend désormais");
        let on = json!({ "action": "launch", "track": [ids[2]], "on": true });
        assert_eq!(call(&mut patch, on).1["tracks"][2]["lit"], true);
        let off = json!({ "action": "launch", "track": ids[2], "on": false });
        assert_eq!(call(&mut patch, off).1["tracks"][2]["lit"], false);
        // Ce qui est refusé dit pourquoi.
        for (args, reason) in [
            (
                json!({ "action": "launch", "track": ids[0], "on": true }),
                "groupe",
            ),
            (
                json!({ "action": "add", "group": 9, "track": ids[2] }),
                "pas de groupe 9",
            ),
            (json!({ "action": "ungroup", "track": 99 }), "n'existe pas"),
            (
                json!({ "action": "cues", "group": group, "cues": "x" }),
                "refusés",
            ),
            (json!({ "action": "danser" }), "inconnue"),
        ] {
            let error = call(&mut patch, args).0.unwrap_err();
            assert!(error.contains(reason), "{error}");
        }
        // Entrée, sortie, puis le groupe défait.
        let add = json!({ "action": "add", "group": group, "track": ids[2] });
        let (_, report) = call(&mut patch, add);
        assert_eq!(report["groups"][0]["tracks"].as_array().unwrap().len(), 3);
        let out = json!({ "action": "ungroup", "track": ids[2] });
        assert_eq!(call(&mut patch, out).1["tracks"][2]["group"], json!(null));
        let rename = json!({ "action": "rename", "group": group, "name": "Pont" });
        assert_eq!(call(&mut patch, rename).1["groups"][0]["name"], "Pont");
        let dissolve = json!({ "action": "dissolve", "group": group });
        assert_eq!(call(&mut patch, dissolve).1["groups"], json!([]));
    }

    #[test]
    fn a_control_surface_shows_the_box_and_presses_its_buttons() {
        use ear_patch::BoxSlot;
        use serde_json::json;
        let mut patch = Patch::new();
        let ids = [0.0, 300.0, 600.0].map(|y| patch.add_node(ModuleKind::Pattern, [0.0, y]).0);
        let dir = std::env::temp_dir().join(format!("ear-app-deck-{}", std::process::id()));
        let mut editor = PatchEditor::new(&patch, dir);
        let key = |id: u64| vec![ear_patch::NodeId(id)];
        let group = patch.group_tracks(&[key(ids[0]), key(ids[1])]).unwrap();
        patch.rename_track_group(group, "Refrain");
        // Les boutons dans l'ordre choisi dans la « Box » : la piste seule
        // d'abord, puis le groupe.
        patch.set_box_order(vec![BoxSlot::Track(key(ids[2])), BoxSlot::Group(group)]);
        let report = deck_report(&mut editor, &patch, false, None);
        assert_eq!(report["playing"], false);
        assert_eq!(report["bar"], json!(null));
        let buttons = report["buttons"].as_array().unwrap();
        assert_eq!(buttons.len(), 2);
        assert_eq!(buttons[0]["track"], json!([ids[2]]));
        assert_eq!(buttons[0]["lit"], true, "une piste qui tourne seule");
        assert_eq!(buttons[1]["group"], group);
        assert_eq!(buttons[1]["title"], "Refrain");
        assert_eq!(buttons[1]["tracks"], 2);
        assert_eq!(buttons[1]["lit"], false);
        // Chacun à la couleur de son ruban : le groupe vient en premier
        // dans la frise.
        assert_eq!(buttons[1]["color"], "#FF5C8A");
        assert_eq!(buttons[0]["color"], "#4BA3F5");
        // Un appui allume le bouton, le suivant l'éteint.
        let lit = |editor: &mut PatchEditor, patch: &Patch, rank: usize| {
            deck_report(editor, patch, true, None)["buttons"][rank]["lit"].clone()
        };
        let press = json!({ "group": group });
        let changes = deck_press(&mut editor, &mut patch, &press);
        assert_eq!(changes, Ok(vec![ear_ui::Change::Structure]));
        assert_eq!(lit(&mut editor, &patch, 1), true);
        deck_press(&mut editor, &mut patch, &press).unwrap();
        assert_eq!(lit(&mut editor, &patch, 1), false);
        let press = json!({ "track": [ids[2]] });
        deck_press(&mut editor, &mut patch, &press).unwrap();
        assert_eq!(lit(&mut editor, &patch, 0), false);
        deck_press(&mut editor, &mut patch, &press).unwrap();
        assert_eq!(lit(&mut editor, &patch, 0), true);
        // Un bouton disparu, ou mal désigné, est refusé.
        let refused = |editor: &mut PatchEditor, patch: &mut Patch, slot| {
            deck_press(editor, patch, &slot).unwrap_err()
        };
        assert!(refused(&mut editor, &mut patch, json!({ "group": 99 })).contains("plus dans"));
        assert!(refused(&mut editor, &mut patch, json!({ "track": [ids[0]] })).contains("plus"));
        assert!(refused(&mut editor, &mut patch, json!({})).contains("« press »"));
        // La mesure et le temps joués, comptés de 1 : en 4/4, puis en 6/8,
        // où les temps sont des croches.
        let place = |patch: &Patch, editor: &mut PatchEditor, beats: f64| {
            let report = deck_report(editor, patch, true, Some(beats));
            (
                report["bar"].as_u64().unwrap(),
                report["beat"].as_u64().unwrap(),
            )
        };
        assert_eq!(place(&patch, &mut editor, 0.0), (1, 1));
        assert_eq!(place(&patch, &mut editor, 9.5), (3, 2));
        patch.set_time_signature("6/8".parse().unwrap());
        assert_eq!(place(&patch, &mut editor, 3.0), (2, 1));
        assert_eq!(place(&patch, &mut editor, 5.75), (2, 6));
    }

    #[test]
    fn a_missing_silent_or_replaced_input_is_opened_again_but_not_at_every_frame() {
        let fine = InputHealth::default();
        let long = Some(DEVICE_RETRY);
        let short = Some(Duration::from_millis(100));
        // Le patch demande un autre micro : tout de suite.
        assert!(input_is_due(true, Some(fine), true, short));
        // Un micro qui marche reste ouvert ; sans module « Micro », rien.
        assert!(!input_is_due(false, Some(fine), true, long));
        assert!(!input_is_due(false, None, false, long));
        // Il n'a pas pu s'ouvrir : on réessaie, après un temps.
        assert!(input_is_due(false, None, true, long));
        assert!(!input_is_due(false, None, true, short));
        // Il a disparu, il s'est tu, ou celui qu'on voulait est revenu.
        for ill in [
            InputHealth {
                failed: true,
                ..fine
            },
            InputHealth {
                silent_for: DEVICE_RETRY,
                ..fine
            },
            InputHealth {
                wanted_is_back: true,
                ..fine
            },
        ] {
            assert!(input_is_due(false, Some(ill), true, long), "{ill:?}");
            assert!(!input_is_due(false, Some(ill), true, short), "{ill:?}");
        }
    }
}
