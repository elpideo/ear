//! Éditeur de nœuds : lit et modifie un patch, sans connaître le moteur.
//!
//! [`PatchEditor::show`] dessine l'éditeur et applique les gestes de
//! l'utilisateur au [`Patch`]. Il renvoie la liste des [`Change`] à
//! répercuter sur le moteur audio.

mod band;
mod capture;
mod collect;
mod compose;
mod dock;
mod engrave;
mod help;
mod history;
mod keys;
mod knob;
mod launch;
mod meter;
mod motif;
mod phrase;
mod picture;
mod presets;
mod propose;
mod ribbon;
mod roll;
mod scope;
mod score;
mod solfege;
mod sound;
mod theme;
mod timeline;
mod vary;
mod viewer;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use ear_patch::{LinkKind, Links, MACRO_COUNT, ModuleKind, NodeId, Patch, PortRef, link_kind};
use egui::{Key, KeyboardShortcut, Modifiers, Ui};
use egui_snarl::ui::{PinPlacement, SnarlStyle};
use egui_snarl::{NodeId as SnarlId, Snarl};

pub use help::describe_modules;
pub use history::History;
pub use launch::{BoxButton, TrackInfo};
pub use presets::{NodePresetStore, PresetError, PresetStore};
pub use propose::{section_text, section_written};
pub use theme::{INK, LIVE, RIBBONS, apply_theme, ribbon, toggle};
use viewer::{Viewer, build_snarl};

/// Durée pendant laquelle une sortie qui a saturé reste rouge.
const CLIP_HOLD: std::time::Duration = std::time::Duration::from_secs(3);
/// Du coin haut gauche d'un module à son milieu, à peu près, dans le plan de
/// travail : pour le mettre au milieu de la vue.
const FOCUS_OFFSET: egui::Vec2 = egui::vec2(140.0, 100.0);
/// Modification du patch à répercuter sur le moteur.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Change {
    /// Les nœuds ou les câbles ont changé : le patch doit être recompilé.
    Structure,
    /// Un paramètre a changé ; `param` est son rang dans
    /// [`ear_patch::ModuleKind::params`].
    Param {
        node: NodeId,
        param: usize,
        value: f32,
    },
    /// Une touche du clavier à l'écran est enfoncée, à cette force de 0 à 1.
    NoteOn(u8, f32),
    /// Une touche du clavier à l'écran est relâchée.
    NoteOff(u8),
    /// Toutes les notes doivent être relâchées, clavier MIDI compris.
    AllNotesOff,
    /// La lecture se place à tant de temps du début du morceau, et c'est de
    /// là qu'elle partira.
    Seek(f64),
    /// L'écoute d'une phrase seule commence, change ou s'arrête : voir
    /// [`PatchEditor::audition`].
    Audition,
    /// Le « Motif » `node` fait entendre cette note seule : celle qu'on
    /// déplace dans son éditeur.
    Sound { node: NodeId, note: u8 },
}

/// Phrase qu'on écoute seule, depuis son module « Phrases ».
struct Listening {
    /// Niveau du module, puis le module, et le nom de la phrase.
    path: Vec<NodeId>,
    node: NodeId,
    name: String,
    audition: ear_patch::Audition,
    /// Ce qui est joué d'une bande son, quand c'est elle qu'on écoute.
    sound: Option<sound::SoundPlay>,
    /// La note jouée au piano, quand c'est celle d'un module « Son ».
    note: Option<u8>,
    /// Le texte proposé au module, quand c'est lui qu'on écoute.
    proposal: Option<propose::Heard>,
    /// Ce qu'on a demandé au morceau composé, quand c'est lui qu'on écoute.
    composition: Option<ear_patch::Plan>,
}

/// Écoute de la phrase `name`, avec l'instrument choisi sur le module
/// « Phrases » `node` du niveau `path`.
fn audition_of(
    patch: &Patch,
    path: &[NodeId],
    node: NodeId,
    name: &str,
) -> Option<ear_patch::Audition> {
    let node = patch.subpatch(path)?.node(node)?;
    let sound = node.param("program").unwrap_or(0.0).max(0.0) as usize;
    let looping = node.param("loop").is_none_or(|value| value >= 0.5);
    patch.audition(name, sound, looping)
}

/// Patch qui fait entendre le texte `heard`, proposé au module `node` du
/// niveau `path` : seul, sur les accords de sa place ; ou, pour une phrase
/// d'un module « Phrases », comme cette phrase, par l'instrument du module.
fn proposal_audition(
    patch: &Patch,
    path: &[NodeId],
    node: NodeId,
    heard: &propose::Heard,
) -> Option<ear_patch::Audition> {
    let Some(name) = &heard.phrase else {
        return patch.proposal_audition(path, node, &heard.text, heard.voice, heard.place);
    };
    let module = patch.subpatch(path)?.node(node)?;
    let sound = module.param("program").unwrap_or(0.0).max(0.0) as usize;
    patch.audition_as(name, &heard.text, sound, true)
}

/// Patch qui fait entendre seul le morceau composé d'après `plan` pour
/// `patch`, du début à la fin.
fn composition_audition(patch: &Patch, plan: &ear_patch::Plan) -> Option<ear_patch::Audition> {
    let alone = ear_patch::compose(patch, plan).alone(patch)?;
    let length = alone.form().beats();
    Some(ear_patch::Audition {
        patch: alone,
        length,
        sound: ear_patch::AuditionSound::Instrument(0),
        looping: false,
    })
}

const UNDO: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Z);
const REDO: KeyboardShortcut =
    KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::Z);
const GROUP: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::G);
const SAVE: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::S);
const SAVE_AS: KeyboardShortcut =
    KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::S);
const OPEN: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::O);

/// État de l'éditeur de nœuds.
pub struct PatchEditor {
    /// Vue egui-snarl ; chaque nœud porte l'identifiant du nœud du patch.
    snarl: Snarl<NodeId>,
    /// Rangs des nœuds sélectionnés dans la vue au dernier dessin :
    /// egui-snarl les garde dans la mémoire d'egui, par rang. Une vue
    /// rebâtie ne les redonne à aucun module.
    selected: Vec<SnarlId>,
    /// Le patch tel que l'éditeur l'a laissé à la fin de la dernière image.
    mirror: Patch,
    /// La barre d'outils est dessinée hors de [`PatchEditor::show`].
    separate_toolbar: bool,
    history: History,
    presets: PresetStore,
    preset_name: String,
    status: Option<String>,
    /// Touche du clavier à l'écran actuellement enfoncée, et son module.
    pressed: Option<(NodeId, u8)>,
    /// Place des prises de réglage dans les modules.
    jacks: viewer::Jacks,
    /// Menu ouvert d'un clic droit sur une prise.
    pin_menu: Option<viewer::PinMenu>,
    /// Câble lâché sur un groupe, qui cherche sa prise dedans.
    incoming: Option<Incoming>,
    /// Panneau en cours de création, dont on demande le nom.
    panel_draft: Option<PanelDraft>,
    /// Touches que le moteur tient, un bit par note MIDI.
    held_notes: u128,
    /// Notes que les voix du moteur jouent, un bit par note MIDI.
    sounding_notes: u128,
    /// Position de lecture du patch, en temps ; `None` à l'arrêt.
    playhead: Option<f64>,
    /// Position d'où part la lecture, en temps : celle choisie sur la frise.
    playback_start: f64,
    /// La vue est à replacer sur l'ensemble des modules : un autre projet
    /// vient d'être chargé.
    reframe: bool,
    /// Grossissement de la frise : à 1, tout le morceau tient dans sa
    /// largeur.
    timeline_zoom: f32,
    /// Grossissement demandé par les boutons de la frise, à appliquer
    /// autour du milieu de ce qu'elle montre.
    timeline_zoom_step: Option<f32>,
    /// Défilement à donner à la frise à la prochaine image.
    timeline_scroll: Option<f32>,
    /// Défilement de la frise à la dernière image, en pixels.
    timeline_offset: f32,
    /// Glisser en cours dans la frise.
    timeline_drag: Option<timeline::Gesture>,
    /// Ligne de la frise dont le menu (clic droit) est ouvert.
    timeline_menu: Option<timeline::MenuTarget>,
    /// Groupe de pistes qu'on renomme : son numéro, le nom en cours de
    /// frappe, et si le champ vient de s'ouvrir.
    group_rename: Option<(u32, String, bool)>,
    /// Modules copiés, tels que [`Patch::to_clip`] les écrit.
    clipboard: Option<String>,
    /// Dossiers dont partent les liens de fichiers : celui du projet, et la
    /// bibliothèque de sons.
    links: Links,
    /// Archive en cours d'écriture : ce qu'il en sera dit.
    archiving: Option<Arc<OnceLock<String>>>,
    /// Images des modules « Image », déjà lues.
    pictures: picture::Pictures,
    /// Module que le plan de travail doit montrer : son niveau, puis lui.
    focus: Option<(Vec<NodeId>, NodeId)>,
    /// Motifs déjà déroulés sur la forme du morceau.
    patterns: timeline::PatternCache,
    /// Chiffrage du morceau à la dernière image.
    signature: ear_patch::TimeSignature,
    /// Prise en cours, et le niveau de son module (« Clavier » ou
    /// « Transcripteur »).
    take: Option<(Vec<NodeId>, capture::Take)>,
    /// Note qu'entend chaque transcripteur : son niveau, son module.
    heard: HashMap<(Vec<NodeId>, NodeId), u8>,
    /// Position de l'horloge branchée sur chaque transcripteur (absente
    /// sans horloge ou à l'arrêt).
    heard_at: HashMap<(Vec<NodeId>, NodeId), f64>,
    /// Dernière prise de chaque module « Clavier » : son niveau, son module
    /// et le texte du motif joué.
    takes: Vec<(Vec<NodeId>, NodeId, String)>,
    /// Programme de tempo en cours : tempo joué et segment joué.
    program_reading: Option<(f64, usize)>,
    /// Phrase écoutée seule, et le numéro de cette écoute.
    listening: Option<Listening>,
    audition_run: u64,
    /// Position de l'écoute, donnée par l'hôte.
    audition_playhead: Option<f64>,
    /// L'hôte sait jouer une phrase seule.
    audition_available: bool,
    /// L'écoute a changé depuis la dernière image, hors du plan de travail.
    audition_dirty: bool,
    /// Le panneau « Composer » de la frise est ouvert à cette image.
    composing: bool,
    /// Fichiers des bandes son, et la fenêtre où l'on en règle une.
    sounds: sound::Sounds,
    sound_window: Option<sound::SoundWindow>,
    /// Les notes ouvertes au bas de l'écran, et si un champ de texte avait le
    /// clavier à la fin de l'image précédente : Échap l'en a peut-être sorti.
    notes: dock::Dock,
    was_typing: bool,
    /// Position de lecture de chaque motif du niveau affiché, en temps
    /// depuis le début de sa boucle.
    pattern_positions: HashMap<NodeId, f64>,
    /// Segment joué de chaque courbe du niveau affiché.
    curve_segments: HashMap<NodeId, usize>,
    /// Où en est chaque module du niveau affiché qui attend un départ ou
    /// tourne en boucle.
    playheads: HashMap<NodeId, ear_patch::Playhead>,
    /// Valeur que reçoit chaque réglage piloté par un câble : (module, rang
    /// du réglage).
    driven_params: HashMap<(NodeId, usize), f32>,
    /// Modules du niveau affiché que leur prise « Couper » coupe.
    shut: HashSet<NodeId>,
    /// Position de chaque macro chez l'hôte, si elle est connue.
    macro_values: Option<[f32; MACRO_COUNT]>,
    /// Niveau de chaque sortie du niveau affiché : (module, rang de sortie).
    levels: HashMap<(NodeId, usize), f32>,
    /// Trace de chaque oscilloscope du niveau affiché.
    scopes: HashMap<NodeId, Vec<f32>>,
    /// Dernière saturation de chaque sortie : chemin du niveau, module, rang
    /// de sortie.
    clipped: HashMap<(Vec<NodeId>, NodeId, usize), std::time::Instant>,
    /// Sous-patchs ouverts, du patch principal vers celui qui est affiché.
    path: Vec<NodeId>,
    /// Modules réutilisables : des sous-patchs enregistrés.
    modules: PresetStore,
    /// Préréglages de modules, un dossier par type de module.
    node_presets: NodePresetStore,
    /// Fenêtre du mode script, quand elle est ouverte.
    script: Option<ScriptWindow>,
    /// Un nouveau projet vient d'être commencé : les presets sont proposés.
    choosing_preset: bool,
    /// Boîte de dialogue de fichier, quand elle est ouverte.
    dialog: Option<FileDialog>,
    /// Fenêtre d'aide, quand elle est ouverte.
    help: Option<HelpTopic>,
    /// Périphériques à proposer dans les modules, dans l'application
    /// autonome.
    devices: Option<Devices>,
    /// État des enregistreurs, quand l'hôte sait enregistrer.
    recorders: Option<HashMap<RecorderKey, RecorderStatus>>,
    /// Demandes faites depuis les enregistreurs, pour l'hôte.
    recorder_requests: Vec<RecorderRequest>,
    /// Dernier fichier écrit que chaque micro ou enregistreur a pris pour
    /// le rejouer.
    adopted_takes: HashMap<RecorderKey, String>,
    /// Fichier du projet, une fois ouvert ou enregistré, et le patch tel
    /// qu'il y est écrit.
    project: Option<Project>,
}

/// Fichier où le patch est enregistré.
struct Project {
    file: PathBuf,
    saved: Patch,
}

/// Périphériques que l'application autonome peut ouvrir. Un plugin n'en
/// donne pas : son hôte s'en charge.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Devices {
    /// Sorties audio, proposées dans le module « Sortie ».
    pub audio_outputs: Vec<String>,
    /// Entrées audio, proposées dans le module « Micro ».
    pub audio_inputs: Vec<String>,
    /// Entrées MIDI, proposées dans les modules « Clavier » et « Entrée
    /// MIDI ».
    pub midi_inputs: Vec<String>,
    /// Sorties MIDI, proposées dans le module « Sortie MIDI ».
    pub midi_outputs: Vec<String>,
}

/// Enregistreur désigné par les groupes à traverser pour l'atteindre et
/// son identifiant dans le dernier.
pub type RecorderKey = (Vec<NodeId>, NodeId);

/// État d'un enregistreur, donné par l'hôte qui écrit les fichiers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RecorderStatus {
    pub recording: bool,
    /// Durée enregistrée, en secondes.
    pub seconds: f64,
    /// Un rendu hors ligne est en cours.
    pub rendering: bool,
    /// Dernier fichier écrit, ou dernière erreur.
    pub message: Option<String>,
    /// Chemin du dernier fichier écrit en entier : un micro ou un
    /// enregistreur le rejoue ensuite.
    pub written: Option<String>,
}

/// Demande faite depuis un enregistreur.
#[derive(Clone, Debug, PartialEq)]
pub enum RecorderRequest {
    Start(RecorderKey),
    Stop(RecorderKey),
    /// Rendre hors ligne la durée réglée dans le module.
    Render(RecorderKey),
    /// Écrire dans `file` ce qui arrive aux sorties du patch, d'un bout à
    /// l'autre du morceau : en stéréo, ou sur les six canaux du 5.1.
    /// L'extension de `file` dit le format : WAV, MP3 ou Ogg Vorbis.
    Export {
        file: PathBuf,
        surround: bool,
    },
}

/// Sujet de la fenêtre d'aide.
#[derive(Copy, Clone, Debug, PartialEq)]
enum HelpTopic {
    /// Gestes de l'éditeur et couleurs des broches.
    General,
    Module(ModuleKind),
    /// Lire une partition pour l'écrire en motif.
    Solfege,
}

/// Boîte de dialogue de fichier en cours : elle tourne dans son propre fil,
/// pour ne pas figer l'éditeur ni l'hôte.
struct FileDialog {
    purpose: DialogPurpose,
    /// Rempli à la fermeture de la boîte de dialogue : le fichier choisi, ou
    /// `None` si le choix est abandonné.
    result: Arc<OnceLock<Option<PathBuf>>>,
}

/// Ce que devient le fichier choisi.
#[derive(Clone, Debug, PartialEq)]
enum DialogPurpose {
    /// Fichier de l'échantillonneur `node`, atteint par `path`.
    Sample { path: Vec<NodeId>, node: NodeId },
    /// Groupe à insérer dans le niveau `path`.
    ImportGroup { path: Vec<NodeId> },
    /// Contenu d'un groupe à écrire dans le fichier.
    ExportGroup(Box<Patch>),
    /// Dossier de l'enregistreur `node`, atteint par `path`.
    RecordFolder { path: Vec<NodeId>, node: NodeId },
    /// Patch qui remplace le patch courant.
    OpenPatch,
    /// Fichier MIDI dont le contenu remplace le patch courant.
    ImportMidi,
    /// Fichier du module « Image » `node`, atteint par `path`.
    Image { path: Vec<NodeId>, node: NodeId },
    /// Fichier son de la bande son `node`, atteinte par `path`.
    Sound { path: Vec<NodeId>, node: NodeId },
    /// Fichier où écrire le patch courant.
    SavePatch,
    /// Nom et place d'une version autonome du patch.
    Autonomous,
    /// Archive zip à écrire.
    Archive,
    /// Fichier où écrire le morceau : en stéréo, ou en 5.1 (WAV seulement).
    Export { surround: bool, format: SongFormat },
}

/// Format d'un morceau exporté.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SongFormat {
    Wav,
    Mp3,
    Ogg,
}

impl SongFormat {
    fn extension(self) -> &'static str {
        match self {
            SongFormat::Wav => "wav",
            SongFormat::Mp3 => "mp3",
            SongFormat::Ogg => "ogg",
        }
    }

    /// Nom du format, tel qu'il se lit dans le menu.
    fn name(self) -> &'static str {
        match self {
            SongFormat::Wav => "WAV",
            SongFormat::Mp3 => "MP3",
            SongFormat::Ogg => "Ogg Vorbis",
        }
    }
}

/// Vrai quand un champ de texte a le clavier : les raccourcis d'une touche
/// sont alors pour lui. Un bouton qui a le clavier (Tab le lui donne) ne
/// compte pas.
pub fn typing(ctx: &egui::Context) -> bool {
    ctx.memory(|memory| memory.focused())
        .is_some_and(|id| egui::TextEdit::load_state(ctx, id).is_some())
}

/// Le fichier choisi pour une archive, finissant par « .zip ». Les autres
/// points du nom en font partie (« morceau v1.2 »).
fn zip_name(file: PathBuf) -> PathBuf {
    if file
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
    {
        return file;
    }
    let mut name = file.into_os_string();
    name.push(".zip");
    name.into()
}

/// « 1 fichier copié », « 3 fichiers copiés ».
fn counted(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count > 1 { many } else { one })
}

/// Ce qu'on dit des fichiers qui n'ont pas été trouvés.
fn missing_note(missing: &[PathBuf]) -> String {
    match missing {
        [] => String::new(),
        [first, rest @ ..] => {
            let others = match rest.len() {
                0 => String::new(),
                1 => " et un autre".to_owned(),
                count => format!(" et {count} autres"),
            };
            format!(" Introuvable, resté en lien : {}{others}.", first.display())
        }
    }
}

/// Le patch, ou l'un de ses groupes, a un module « Sortie 5.1 ».
pub fn has_surround_output(patch: &Patch) -> bool {
    patch.nodes().iter().any(|node| {
        node.kind == ModuleKind::SurroundOutput || node.inner().is_some_and(has_surround_output)
    })
}

/// Extension des fichiers de projet et de preset : du JSON, sous un nom qui
/// dit d'où il vient.
pub const PATCH_EXTENSION: &str = "ear";
/// Extension des fichiers de groupe.
pub const GROUP_EXTENSION: &str = "eargroup";

/// État de la fenêtre du mode script.
struct ScriptWindow {
    text: String,
    error: Option<String>,
}

/// Câble lâché sur un groupe, plus haut : il suit le pointeur dans le
/// groupe affiché jusqu'à la prise qu'on lui choisit.
struct Incoming {
    /// Nombre de groupes ouverts dans le niveau d'où il part.
    depth: usize,
    /// Prises d'où il part, dans ce niveau.
    sources: Vec<PortRef>,
    /// Ces prises sont des sorties : le câble cherche une entrée.
    output: bool,
    kind: ear_patch::SignalKind,
}

/// Ce qu'on lit dans la barre d'état tant qu'un câble cherche sa prise.
const INCOMING_HINT: &str = "Câble en attente : cliquez la prise à brancher, ou un groupe pour y \
                             entrer. Échap, ou un clic sur le fond : annuler.";

/// Panneau à créer : ses modules, et le nom qu'on est en train de lui
/// donner.
struct PanelDraft {
    /// Niveau des modules.
    path: Vec<NodeId>,
    nodes: Vec<NodeId>,
    name: String,
    /// La fenêtre vient de s'ouvrir : son champ prend le clavier.
    fresh: bool,
}

/// Choix fait dans le menu d'une prise.
#[derive(Copy, Clone, Debug, PartialEq)]
enum PinAction {
    Unplug,
    Expose,
}

/// Taille des broches, avant mise à l'échelle.
const PIN_SIZE: f32 = 14.0;
/// Identifiant de la vue egui-snarl, pour retrouver sa sélection.
const SNARL_ID: &str = "ear-patch";

impl PatchEditor {
    /// Crée un éditeur pour `patch`. Les presets sont lus et écrits dans
    /// `presets_dir`.
    pub fn new(patch: &Patch, presets_dir: impl Into<PathBuf>) -> Self {
        let presets_dir = presets_dir.into();
        let links = Links {
            project: None,
            library: Some(presets_dir.with_file_name("Sons")),
        };
        let mut sounds = sound::Sounds::default();
        sounds.set_links(&links);
        Self {
            links,
            archiving: None,
            path: Vec::new(),
            levels: HashMap::new(),
            scopes: HashMap::new(),
            clipped: HashMap::new(),
            script: None,
            choosing_preset: false,
            dialog: None,
            help: None,
            devices: None,
            recorders: None,
            recorder_requests: Vec::new(),
            adopted_takes: HashMap::new(),
            project: None,
            modules: PresetStore::groups(presets_dir.with_file_name("Modules")),
            node_presets: NodePresetStore::new(presets_dir.with_file_name("Presets de modules")),
            snarl: build_snarl(patch, &[]),
            selected: Vec::new(),
            mirror: patch.clone(),
            separate_toolbar: false,
            history: History::new(patch),
            presets: PresetStore::new(presets_dir),
            preset_name: String::new(),
            status: None,
            pressed: None,
            jacks: viewer::Jacks::default(),
            pin_menu: None,
            incoming: None,
            panel_draft: None,
            held_notes: 0,
            sounding_notes: 0,
            playback_start: 0.0,
            reframe: false,
            timeline_zoom: 1.0,
            timeline_zoom_step: None,
            timeline_scroll: None,
            timeline_offset: 0.0,
            timeline_drag: None,
            timeline_menu: None,
            group_rename: None,
            clipboard: None,
            pictures: Default::default(),
            focus: None,
            patterns: timeline::PatternCache::default(),
            signature: ear_patch::TimeSignature::default(),
            playhead: None,
            take: None,
            heard: HashMap::new(),
            heard_at: HashMap::new(),
            takes: Vec::new(),
            program_reading: None,
            listening: None,
            audition_run: 0,
            audition_playhead: None,
            audition_available: false,
            audition_dirty: false,
            composing: false,
            sounds,
            sound_window: None,
            notes: dock::Dock::default(),
            was_typing: false,
            pattern_positions: HashMap::new(),
            curve_segments: HashMap::new(),
            playheads: HashMap::new(),
            driven_params: HashMap::new(),
            shut: HashSet::new(),
            macro_values: None,
        }
    }

    /// Donne les périphériques à proposer dans les modules « Sortie » et
    /// « Clavier » (application autonome).
    pub fn set_devices(&mut self, devices: Devices) {
        self.devices = Some(devices);
    }

    /// Donne l'état des enregistreurs : l'hôte sait écrire leurs fichiers.
    pub fn set_recorders(&mut self, recorders: HashMap<RecorderKey, RecorderStatus>) {
        self.recorders = Some(recorders);
    }

    /// Un micro ou un enregistreur dont un fichier vient d'être écrit le
    /// prend pour le rejouer, en entier. Renvoie `true` si le patch change.
    fn adopt_takes(&mut self, patch: &mut Patch) -> bool {
        let mut changed = false;
        for (key, status) in self.recorders.iter().flatten() {
            let Some(file) = &status.written else {
                continue;
            };
            if self.adopted_takes.get(key) == Some(file) {
                continue;
            }
            self.adopted_takes.insert(key.clone(), file.clone());
            let Some(level) = patch.subpatch_mut(&key.0) else {
                continue;
            };
            let records = level
                .node(key.1)
                .is_some_and(|n| n.kind.records_its_sound());
            let link = self.links.link_for(Path::new(file));
            if records && level.set_sample(key.1, Some(link)).is_ok() {
                // Les réglages de la prise précédente ne valent plus.
                for param in ["offset", "length", "fade_in", "fade_out"] {
                    let _ = level.set_param(key.1, param, 0.0);
                }
                changed = true;
            }
        }
        changed
    }

    /// Un micro qu'on se met à enregistrer oublie sa prise : il s'entend de
    /// nouveau en direct. Renvoie `true` si le patch change.
    fn free_recording_microphones(&mut self, patch: &mut Patch) -> bool {
        let mut changed = false;
        for request in &self.recorder_requests {
            let RecorderRequest::Start((path, node)) = request else {
                continue;
            };
            let Some(level) = patch.subpatch_mut(path) else {
                continue;
            };
            let taped = level
                .node(*node)
                .is_some_and(|n| n.kind.hears_input() && n.sample.is_some());
            changed |= taped && level.set_sample(*node, None).is_ok();
        }
        changed
    }

    /// Demandes faites depuis les enregistreurs depuis l'appel précédent.
    pub fn take_recorder_requests(&mut self) -> Vec<RecorderRequest> {
        std::mem::take(&mut self.recorder_requests)
    }

    /// Donne les touches que le moteur tient (clavier MIDI compris), un bit
    /// par note MIDI : le clavier à l'écran les montre enfoncées.
    pub fn set_held_notes(&mut self, notes: u128) {
        self.held_notes = notes;
    }

    /// Donne les notes que les voix du moteur jouent, un bit par note MIDI :
    /// le clavier à l'écran les nomme. Avec une seule voix, c'est la dernière
    /// des touches tenues.
    pub fn set_sounding_notes(&mut self, notes: u128) {
        self.sounding_notes = notes;
    }

    /// Donne la position d'où part la lecture, en temps, quand elle a été
    /// choisie ailleurs que sur la frise : la frise la montre à l'arrêt.
    pub fn set_playback_start(&mut self, beats: f64) {
        self.playback_start = beats.max(0.0);
    }

    /// Donne la note qu'entend chaque transcripteur, désigné par son niveau
    /// et son identifiant (absent s'il n'entend rien).
    pub fn set_heard(&mut self, heard: HashMap<(Vec<NodeId>, NodeId), u8>) {
        self.heard = heard;
    }

    /// Donne la position, en temps, de l'horloge branchée sur chaque
    /// transcripteur (absente sans horloge ou à l'arrêt) : sa prise s'y cale.
    pub fn set_heard_positions(&mut self, positions: HashMap<(Vec<NodeId>, NodeId), f64>) {
        self.heard_at = positions;
    }

    /// L'hôte sait jouer une phrase seule, à part du patch (voir
    /// [`PatchEditor::audition`]) : les modules « Phrases » montrent alors de
    /// quoi l'écouter.
    pub fn set_audition_available(&mut self, available: bool) {
        self.audition_available = available;
    }

    /// Patch à jouer à part pour écouter une phrase seule, et le numéro de
    /// cette écoute : il change quand elle doit reprendre au début. `None` :
    /// rien à jouer. [`Change::Audition`] signale chaque changement.
    pub fn audition(&self) -> Option<(&Patch, u64)> {
        let listening = self.listening.as_ref()?;
        Some((&listening.audition.patch, self.audition_run))
    }

    /// Donne la position de l'écoute en cours, en temps depuis son début
    /// (`None` : pas encore lancée). Arrivée au bout de la phrase, elle
    /// s'arrête.
    pub fn set_audition_playhead(&mut self, beats: Option<f64>) {
        self.audition_playhead = beats;
    }

    /// Arrête l'écoute d'une phrase : l'hôte ne peut plus la jouer.
    pub fn stop_audition(&mut self) {
        self.listening = None;
        self.audition_playhead = None;
    }

    /// Lance l'écoute de la phrase `name` du module `node` du niveau
    /// affiché, ou l'arrête si c'est elle qu'on écoute.
    pub fn toggle_audition(&mut self, node: NodeId, name: String, patch: &Patch) {
        let same = |l: &Listening| l.path == self.path && l.node == node && l.name == name;
        if self.listening.as_ref().is_some_and(same) {
            self.stop_audition();
            return;
        }
        self.stop_audition();
        let path = self.path.clone();
        match audition_of(patch, &path, node, &name) {
            Some(audition) => {
                self.audition_run += 1;
                self.listening = Some(Listening {
                    path,
                    node,
                    name,
                    audition,
                    sound: None,
                    note: None,
                    proposal: None,
                    composition: None,
                });
            }
            None => self.status = Some(format!("La phrase « {name} » ne se lit pas.")),
        }
    }

    /// Fait entendre le texte `heard` proposé au module `node` du niveau
    /// affiché, à la place de celui qu'on écoutait pour lui ; ou, sans
    /// texte, arrête cette écoute.
    fn hear_proposal(&mut self, node: NodeId, heard: Option<propose::Heard>, patch: &Patch) {
        let same = |l: &Listening| l.path == self.path && l.node == node && l.proposal.is_some();
        let here = self.listening.as_ref().is_some_and(same);
        let audition = heard
            .as_ref()
            .and_then(|heard| proposal_audition(patch, &self.path, node, heard));
        match (audition, &mut self.listening) {
            // La même écoute continue, avec le nouveau texte.
            (Some(audition), Some(listening)) if here => {
                listening.audition = audition;
                listening.proposal = heard;
            }
            (Some(audition), _) => {
                self.stop_audition();
                self.audition_run += 1;
                self.listening = Some(Listening {
                    path: self.path.clone(),
                    node,
                    name: String::new(),
                    audition,
                    sound: None,
                    note: None,
                    proposal: heard,
                    composition: None,
                });
            }
            (None, _) => {
                if heard.is_some() {
                    self.status = Some("La proposition ne se lit pas.".to_owned());
                }
                if here {
                    self.stop_audition();
                }
            }
        }
    }

    /// Fait entendre à part le morceau composé d'après `plan`, à la place
    /// de celui qu'on écoutait ; ou, sans lui, arrête cette écoute.
    pub(crate) fn hear_composition(&mut self, plan: Option<ear_patch::Plan>, patch: &Patch) {
        let here = self.composition_heard();
        let audition = plan
            .as_ref()
            .and_then(|plan| composition_audition(patch, plan));
        self.audition_dirty = true;
        match (audition, &mut self.listening) {
            // La même écoute continue, avec les nouvelles pistes.
            (Some(audition), Some(listening)) if here => {
                listening.audition = audition;
                listening.composition = plan;
            }
            (Some(audition), _) => {
                self.stop_audition();
                self.audition_run += 1;
                self.listening = Some(Listening {
                    path: Vec::new(),
                    node: NodeId(u64::MAX),
                    name: String::new(),
                    audition,
                    sound: None,
                    note: None,
                    proposal: None,
                    composition: plan,
                });
            }
            (None, _) => {
                if plan.is_some() {
                    self.status = Some("Ces pistes ne s'écrivent pas.".to_owned());
                }
                if here {
                    self.stop_audition();
                }
            }
        }
    }

    /// C'est un morceau composé qu'on écoute.
    pub(crate) fn composition_heard(&self) -> bool {
        let listening = self.listening.as_ref();
        listening.is_some_and(|listening| listening.composition.is_some())
    }

    /// Écrit dans le morceau les pistes composées d'après `plan` ; « Annuler »
    /// les retire. La vue montre ensuite tout le patch principal.
    pub fn keep_composition(&mut self, plan: &ear_patch::Plan, patch: &mut Patch) -> Vec<Change> {
        let composed = ear_patch::compose(patch, plan);
        let mut new = patch.clone();
        if let Err(error) = composed.write(&mut new) {
            self.status = Some(format!("Composition impossible : {error}."));
            return Vec::new();
        }
        self.status = Some(format!(
            "Morceau composé, style « {} » : {}. « Annuler » retire le tout.",
            plan.style.label(),
            compose::summary(&composed, &new)
        ));
        let mut changes = Vec::new();
        // Les pistes sont au premier niveau, même composées depuis un groupe.
        self.path.clear();
        self.reframe = true;
        self.history.commit(patch);
        self.replace(patch, new, &mut changes);
        self.history.commit(patch);
        self.mirror = patch.clone();
        changes
    }

    /// Suit le patch pendant l'écoute d'une phrase : le texte ou
    /// l'instrument a pu changer. Renvoie `true` si l'écoute change.
    fn refresh_audition(&mut self, patch: &Patch) -> bool {
        let Some(listening) = &mut self.listening else {
            return false;
        };
        let fresh = match listening.sound {
            _ if listening.composition.is_some() => listening
                .composition
                .as_ref()
                .and_then(|plan| composition_audition(patch, plan)),
            _ if listening.proposal.is_some() => listening
                .proposal
                .as_ref()
                .and_then(|heard| proposal_audition(patch, &listening.path, listening.node, heard)),
            None if listening.note.is_some() => {
                listening.note.and_then(|note| patch.note_audition(note))
            }
            Some(play) => {
                let level = patch.subpatch(&listening.path);
                let node = level.and_then(|level| level.node(listening.node));
                let seconds = node.and_then(|node| self.sounds.seconds(node));
                seconds.and_then(|seconds| {
                    sound::sound_audition(patch, &listening.path, listening.node, play, seconds)
                })
            }
            None => audition_of(patch, &listening.path, listening.node, &listening.name),
        };
        match fresh {
            Some(fresh) if fresh == listening.audition => false,
            Some(fresh) => {
                listening.audition = fresh;
                true
            }
            None => {
                self.stop_audition();
                true
            }
        }
    }

    /// Donne la position de lecture du patch, en temps (`None` à l'arrêt) :
    /// la prise au clavier s'y cale.
    pub fn set_playhead(&mut self, beats: Option<f64>) {
        self.playhead = beats;
    }

    /// Lance une prise depuis le module « Clavier » ou « Transcripteur »
    /// `node` du niveau affiché ; elle commence avec la lecture.
    pub fn start_take(&mut self, node: NodeId) {
        self.take = Some((self.path.clone(), capture::Take::new(node, self.signature)));
    }

    /// Arrête la prise en cours ; son texte est gardé pour son module.
    pub fn stop_take(&mut self) {
        if let Some((path, take)) = self.take.take() {
            let node = take.node;
            self.takes.retain(|(p, n, _)| (p, *n) != (&path, node));
            match take.finish() {
                Some(text) => self.takes.push((path, node, text)),
                None => {
                    self.status = Some("Prise vide : aucune note jouée pendant la lecture.".into())
                }
            }
        }
    }

    /// Texte de la dernière prise du module « Clavier » `node` du niveau
    /// affiché.
    pub fn take_text(&self, node: NodeId) -> Option<&str> {
        self.takes
            .iter()
            .find(|(path, n, _)| (path.as_slice(), *n) == (self.path.as_slice(), node))
            .map(|(.., text)| text.as_str())
    }

    /// Ajoute un module « Motif » qui joue la dernière prise du clavier (ou
    /// du transcripteur) `keyboard` du niveau affiché, sous lui. Il reprend
    /// ses câbles : deux sources de hauteur sur une même entrée
    /// s'additionneraient.
    pub fn pattern_from_take(&mut self, keyboard: NodeId, patch: &mut Patch) -> Vec<Change> {
        let Some(text) = self.take_text(keyboard).map(str::to_owned) else {
            return Vec::new();
        };
        let Some(level) = patch.subpatch_mut(&self.path) else {
            return Vec::new();
        };
        let Some(position) = level.node(keyboard).map(|n| n.position) else {
            return Vec::new();
        };
        let pattern = level.add_node(ModuleKind::Pattern, [position[0], position[1] + 320.0]);
        if let Err(error) = level.set_program(pattern, text) {
            level.remove_node(pattern).ok();
            self.status = Some(format!("Motif impossible : {error}"));
            return Vec::new();
        }
        let moved: Vec<ear_patch::Cable> = level
            .cables()
            .iter()
            .filter(|c| {
                c.from.node == keyboard
                    && ["pitch", "gate", "velocity"].contains(&c.from.port.as_str())
            })
            .cloned()
            .collect();
        for cable in moved {
            level.disconnect(&cable.from, &cable.to);
            let _ = level.connect(PortRef::new(pattern, &cable.from.port), cable.to.clone());
        }
        self.rebuild(patch);
        self.status = Some(
            "Motif créé sous le module enregistré ; il a repris ses câbles (Annuler pour \
             revenir)."
                .into(),
        );
        vec![Change::Structure]
    }

    /// Donne le tempo joué et le segment joué du programme du module
    /// « Tempo », pendant la lecture d'un programme (`None` sinon).
    pub fn set_program_reading(&mut self, reading: Option<(f64, usize)>) {
        self.program_reading = reading;
    }

    /// Donne la position de lecture de chaque module « Motif » du niveau
    /// affiché (absente à l'arrêt) : ses notes jouées s'allument.
    pub fn set_pattern_positions(&mut self, positions: HashMap<NodeId, f64>) {
        self.pattern_positions = positions;
    }

    /// Donne le segment que joue chaque module « Courbe » du niveau affiché
    /// (absent à l'arrêt) : il s'allume dans son programme.
    pub fn set_curve_segments(&mut self, segments: HashMap<NodeId, usize>) {
        self.curve_segments = segments;
    }

    /// Donne l'état de lecture des modules du niveau affiché qui attendent
    /// un départ ou tournent en boucle : leur bandeau le montre.
    pub fn set_playheads(&mut self, playheads: HashMap<NodeId, ear_patch::Playhead>) {
        self.playheads = playheads;
    }

    /// Donne la valeur que reçoit chaque réglage piloté par un câble : son
    /// potentiomètre la suit, en rouge si elle sort de ses limites.
    pub fn set_driven_params(&mut self, values: HashMap<(NodeId, usize), f32>) {
        self.driven_params = values;
    }

    /// Donne les modules du niveau affiché que le signal de leur prise
    /// « Couper » coupe en ce moment : ils sont grisés, haut-parleur rouge.
    pub fn set_shut(&mut self, shut: HashSet<NodeId>) {
        self.shut = shut;
    }

    /// Fichier du projet, s'il a été ouvert ou enregistré.
    pub fn project_file(&self) -> Option<&Path> {
        self.project.as_ref().map(|project| project.file.as_path())
    }

    /// Rattache l'éditeur au fichier `file`, où le patch est écrit tel que
    /// `saved` (session reprise au lancement, par exemple).
    pub fn set_project(&mut self, file: PathBuf, saved: Patch) {
        self.links.project = file.parent().map(Path::to_owned);
        self.project = Some(Project { file, saved });
    }

    /// Dossiers dont partent les liens de fichiers du patch : à donner au
    /// moteur et aux enregistreurs.
    pub fn links(&self) -> &Links {
        &self.links
    }

    /// Dit où est le projet sans son fichier : un plugin, dont l'hôte garde
    /// le patch, retient ainsi d'où partent ses liens.
    pub fn set_project_folder(&mut self, folder: Option<PathBuf>) {
        self.links.project = folder;
    }

    /// Le patch passe d'un projet à un autre, dans le dossier `folder` : les
    /// liens gardés pour « Annuler » continuent de mener au même endroit.
    fn move_to(&mut self, folder: Option<PathBuf>, patch: &mut Patch) {
        if self.links.project == folder {
            return;
        }
        self.history.commit(patch);
        let old = self.links.clone();
        self.history
            .rewrite(|state| state.with_absolute_links(&old));
        *patch = patch.with_absolute_links(&old);
        self.links.project = folder;
    }

    /// Nom du projet : celui de son fichier, ou « Sans titre ».
    pub fn project_name(&self) -> String {
        self.project
            .as_ref()
            .and_then(|project| project.file.file_stem())
            .map_or_else(
                || "Sans titre".to_owned(),
                |stem| stem.to_string_lossy().into_owned(),
            )
    }

    /// Le patch diffère de ce qui est écrit dans le fichier du projet (ou
    /// n'a jamais été enregistré).
    pub fn is_modified(&self, patch: &Patch) -> bool {
        self.project
            .as_ref()
            .is_none_or(|project| project.saved != *patch)
    }

    /// Enregistre le patch dans le fichier du projet ; sans fichier, demande
    /// où l'écrire.
    pub fn save(&mut self, patch: &Patch) {
        match self.project.as_ref().map(|project| project.file.clone()) {
            Some(file) => self.write_project(file, patch),
            None => self.open_dialog(DialogPurpose::SavePatch),
        }
    }

    /// Écrit le patch dans `file`, qui devient le fichier du projet.
    fn write_project(&mut self, mut file: PathBuf, patch: &Patch) {
        if file.extension().is_none() {
            file.set_extension(PATCH_EXTENSION);
        }
        self.status = Some(match std::fs::write(&file, patch.to_json()) {
            Ok(()) => {
                let folder = file.parent().map(Path::to_owned);
                if folder != self.links.project {
                    let old = self.links.clone();
                    self.history
                        .rewrite(|state| state.with_absolute_links(&old));
                }
                let message = format!("Projet enregistré dans {}.", file.display());
                self.set_project(file, patch.clone());
                message
            }
            Err(error) => format!("Enregistrement impossible : {error}."),
        });
    }

    /// « Enregistrer sous » : un patch dont un lien est relatif au projet
    /// ne le garderait pas en changeant de place ; sa copie est autonome.
    fn save_as(&mut self, mut file: PathBuf, patch: &mut Patch) -> Vec<Change> {
        if file.extension().is_none() {
            file.set_extension(PATCH_EXTENSION);
        }
        let moves = self.project_file() != Some(file.as_path());
        if moves && self.links.project.is_some() && patch.has_relative_link() {
            return self.make_autonomous(&file, patch);
        }
        self.write_project(file, patch);
        Vec::new()
    }

    /// Écrit une version autonome du patch : un dossier au nom de `chosen`,
    /// ses fichiers rassemblés dedans, et des liens relatifs. L'éditeur
    /// passe sur cette version ; le projet d'avant n'est pas touché.
    fn make_autonomous(&mut self, chosen: &Path, patch: &mut Patch) -> Vec<Change> {
        let file = collect::autonomous_file(chosen, self.project_file());
        let gathered = collect::gather(patch, &self.links, file.parent());
        if let Err(error) = collect::write_folder(&gathered, &file) {
            self.status = Some(format!("Version autonome impossible : {error}."));
            return Vec::new();
        }
        self.history.commit(patch);
        let old = self.links.clone();
        self.history
            .rewrite(|state| collect::relocate(state, &old, &gathered.copies));
        *patch = gathered.patch.clone();
        self.set_project(file.clone(), patch.clone());
        self.history.commit(patch);
        self.mirror = patch.clone();
        let folder = file.parent().unwrap_or(Path::new("")).display();
        self.status = Some(format!(
            "Version autonome dans {folder} : {}.{}",
            counted(gathered.copies.len(), "fichier copié", "fichiers copiés"),
            missing_note(&gathered.missing)
        ));
        vec![Change::Structure]
    }

    /// Écrit une archive zip d'une version autonome du patch, sans toucher
    /// au projet. Les gros sons prennent du temps : hors du fil de
    /// l'interface.
    fn archive(&mut self, file: PathBuf, patch: &Patch) {
        let gathered = collect::gather(patch, &self.links, None);
        let done = Arc::new(OnceLock::new());
        let sender = done.clone();
        self.status = Some(format!("Archive en cours : {}…", file.display()));
        self.archiving = Some(done);
        std::thread::spawn(move || {
            let message = match collect::write_zip(&gathered, &file) {
                Ok(()) => format!(
                    "Archive écrite : {}.{}",
                    file.display(),
                    missing_note(&gathered.missing)
                ),
                Err(error) => format!("Archive impossible : {error}."),
            };
            let _ = sender.set(message);
        });
    }

    /// Commence un nouveau projet, sans fichier ; l'opération est
    /// annulable.
    pub fn new_project(&mut self, patch: &mut Patch) -> Vec<Change> {
        self.move_to(None, patch);
        self.project = None;
        self.status = Some("Nouveau projet.".to_owned());
        self.choosing_preset = true;
        self.load_patch(Patch::new(), patch)
    }

    /// Propose les presets, comme après « Nouveau projet » : l'application
    /// le fait quand elle s'ouvre sur un projet vide.
    pub fn offer_presets(&mut self) {
        self.choosing_preset = true;
    }

    /// Ouvre une boîte de dialogue de fichier. Une seule à la fois.
    fn open_dialog(&mut self, purpose: DialogPurpose) {
        if self.dialog.is_some() {
            return;
        }
        let result = Arc::new(OnceLock::new());
        let sender = result.clone();
        let kind = purpose.clone();
        let export_name = self.project_name();
        std::thread::spawn(move || {
            // À l'ouverture, les fichiers d'avant, en « .json », restent
            // proposés ; à l'écriture, seule l'extension d'aujourd'hui.
            let old = presets::LEGACY_EXTENSION;
            let projects = "Projets Ear";
            let groups = "Groupes Ear";
            let file = match kind {
                DialogPurpose::Sample { .. } => rfd::FileDialog::new()
                    .set_title("Choisir un échantillon")
                    .add_filter("Fichiers WAV", &["wav", "wave"])
                    .pick_file(),
                DialogPurpose::Image { .. } => rfd::FileDialog::new()
                    .set_title("Choisir une image")
                    .add_filter("Images", &["png", "jpg", "jpeg", "bmp"])
                    .pick_file(),
                DialogPurpose::Sound { .. } => rfd::FileDialog::new()
                    .set_title("Choisir un fichier son")
                    .add_filter("Fichiers son", ear_sound::EXTENSIONS)
                    .pick_file(),
                DialogPurpose::RecordFolder { .. } => rfd::FileDialog::new()
                    .set_title("Dossier des enregistrements")
                    .pick_folder(),
                DialogPurpose::ImportGroup { .. } => rfd::FileDialog::new()
                    .set_title("Importer un groupe")
                    .add_filter(groups, &[GROUP_EXTENSION, old])
                    .pick_file(),
                DialogPurpose::ExportGroup(_) => rfd::FileDialog::new()
                    .set_title("Exporter le groupe")
                    .add_filter(groups, &[GROUP_EXTENSION])
                    .set_file_name(format!("Groupe.{GROUP_EXTENSION}"))
                    .save_file(),
                DialogPurpose::OpenPatch => rfd::FileDialog::new()
                    .set_title("Ouvrir un projet")
                    .add_filter(projects, &[PATCH_EXTENSION, old])
                    .pick_file(),
                DialogPurpose::ImportMidi => rfd::FileDialog::new()
                    .set_title("Importer un fichier MIDI")
                    .add_filter("Fichiers MIDI", &["mid", "midi", "kar", "rmi"])
                    .pick_file(),
                DialogPurpose::Autonomous => rfd::FileDialog::new()
                    .set_title("Version autonome : nom du dossier à créer")
                    .set_file_name(export_name)
                    .save_file(),
                DialogPurpose::Archive => rfd::FileDialog::new()
                    .set_title("Archiver le projet")
                    .add_filter("Archives zip", &["zip"])
                    .set_file_name(format!("{export_name}.zip"))
                    .save_file(),
                DialogPurpose::SavePatch => rfd::FileDialog::new()
                    .set_title("Enregistrer le projet")
                    .add_filter(projects, &[PATCH_EXTENSION])
                    .set_file_name(format!("Projet.{PATCH_EXTENSION}"))
                    .save_file(),
                DialogPurpose::Export { surround, format } => rfd::FileDialog::new()
                    .set_title(match surround {
                        true => "Exporter le morceau en 5.1".to_owned(),
                        false => format!("Exporter le morceau en {}", format.name()),
                    })
                    .add_filter(format!("Fichiers {}", format.name()), &[format.extension()])
                    .set_file_name(format!("{export_name}.{}", format.extension()))
                    .save_file(),
            };
            let _ = sender.set(file);
        });
        self.dialog = Some(FileDialog { purpose, result });
    }

    /// Donne suite au fichier choisi dans la boîte de dialogue, s'il est
    /// arrivé.
    fn receive_dialog(&mut self, patch: &mut Patch) -> Vec<Change> {
        // Tant que la boîte de dialogue est ouverte, rien n'est arrivé.
        let Some(dialog) = self.dialog.take_if(|d| d.result.get().is_some()) else {
            return Vec::new();
        };
        let Some(Some(file)) = dialog.result.get().cloned() else {
            return Vec::new();
        };
        self.use_file(dialog.purpose, file, patch)
    }

    /// Affiche un message dans la barre d'outils : la suite d'une demande
    /// faite à l'hôte.
    pub fn set_status(&mut self, status: String) {
        self.status = Some(status);
    }

    /// Applique le fichier choisi pour `purpose`.
    fn use_file(
        &mut self,
        purpose: DialogPurpose,
        file: PathBuf,
        patch: &mut Patch,
    ) -> Vec<Change> {
        let name = file
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned());
        let read = |file: &PathBuf| -> Result<Patch, String> {
            let json = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
            Patch::from_json(&json).map_err(|e| e.to_string())
        };
        match purpose {
            DialogPurpose::Sample { path, node } => {
                // Le patch a pu changer pendant le choix : le module peut
                // avoir disparu, et le fichier est alors ignoré.
                let link = self.links.link_for(&file);
                let set = patch
                    .subpatch_mut(&path)
                    .is_some_and(|level| level.set_sample(node, Some(link)).is_ok());
                if set {
                    return vec![Change::Structure];
                }
            }
            DialogPurpose::Image { path, node } => {
                // Choisie de nouveau, elle est relue : elle a pu changer.
                self.pictures.forget(&file.to_string_lossy());
                let link = self.links.link_for(&file);
                if let Some(level) = patch.subpatch_mut(&path) {
                    let _ = level.set_image(node, Some(link));
                }
            }
            DialogPurpose::Sound { path, node } => {
                // Un autre fichier : la bande le joue en entier, depuis son
                // début, jusqu'à ce qu'on en décide autrement.
                let link = self.links.link_for(&file);
                let set = patch.subpatch_mut(&path).is_some_and(|level| {
                    let set = level.set_sample(node, Some(link)).is_ok();
                    let _ = level.set_param(node, "offset", 0.0);
                    let _ = level.set_param(node, "length", 0.0);
                    set
                });
                if set {
                    return vec![Change::Structure];
                }
            }
            DialogPurpose::RecordFolder { path, node } => {
                let folder = self.links.link_for(&file);
                if let Some(level) = patch.subpatch_mut(&path) {
                    let _ = level.set_folder(node, Some(folder));
                }
            }
            DialogPurpose::ImportGroup { path } => match read(&file) {
                Ok(inner) => {
                    let Some(level) = patch.subpatch_mut(&path) else {
                        return Vec::new();
                    };
                    // À droite des modules existants, pour être visible.
                    let right = level
                        .nodes()
                        .iter()
                        .map(|n| n.position[0])
                        .fold(0.0, f32::max);
                    level.add_subpatch(inner, name.clone(), [right + 280.0, 40.0]);
                    self.status = Some(format!("Groupe « {} » importé.", name.unwrap_or_default()));
                    self.rebuild(patch);
                    return vec![Change::Structure];
                }
                Err(error) => self.status = Some(format!("Import impossible : {error}.")),
            },
            DialogPurpose::ExportGroup(inner) => {
                let mut file = file;
                if file.extension().is_none() {
                    file.set_extension(GROUP_EXTENSION);
                }
                self.status = Some(match std::fs::write(&file, inner.to_json()) {
                    Ok(()) => format!("Groupe exporté dans {}.", file.display()),
                    Err(error) => format!("Export impossible : {error}."),
                });
            }
            DialogPurpose::OpenPatch => match read(&file) {
                Ok(new) => {
                    self.status = Some(format!("Projet « {} » ouvert.", name.unwrap_or_default()));
                    self.move_to(file.parent().map(Path::to_owned), patch);
                    self.set_project(file, new.clone());
                    return self.load_patch(new, patch);
                }
                Err(error) => self.status = Some(format!("Ouverture impossible : {error}.")),
            },
            DialogPurpose::ImportMidi => return self.import_midi(&file, patch),
            DialogPurpose::SavePatch => return self.save_as(file, patch),
            DialogPurpose::Autonomous => return self.make_autonomous(&file, patch),
            DialogPurpose::Archive => self.archive(zip_name(file), patch),
            DialogPurpose::Export { surround, format } => {
                let file = file.with_extension(format.extension());
                self.status = Some(format!("Export vers {}…", file.display()));
                let request = RecorderRequest::Export { file, surround };
                self.recorder_requests.push(request);
            }
        }
        Vec::new()
    }

    /// Remplace le patch par le contenu du fichier MIDI `file` : un nouveau
    /// projet, pas encore enregistré. « Annuler » rend le patch d'avant.
    pub fn import_midi(&mut self, file: &std::path::Path, patch: &mut Patch) -> Vec<Change> {
        let imported = std::fs::read(file)
            .map_err(|error| error.to_string())
            .and_then(|bytes| ear_patch::patch_from_midi(&bytes));
        match imported {
            Ok(import) => {
                let name = file.file_stem().unwrap_or_default().to_string_lossy();
                let parts = match import.parts {
                    1 => "une piste".to_owned(),
                    parts => format!("{parts} pistes"),
                };
                let mut status = format!(
                    "« {name} » importé : {parts}, {} mesures en {}{}.",
                    import.bars,
                    import.patch.time_signature(),
                    if import.tempo_changes {
                        ", tempo suivi par le module « Tempo »"
                    } else {
                        ""
                    }
                );
                if import.sections > 0 {
                    status.push_str(&format!(
                        " Le morceau est découpé en {} sections : voir la frise.",
                        import.sections
                    ));
                }
                match import.phrases {
                    0 => {}
                    1 => status.push_str(
                        " Un passage répété est écrit une fois, dans le module « Phrases ».",
                    ),
                    phrases => status.push_str(&format!(
                        " {phrases} passages répétés sont écrits une fois, dans le module \
                         « Phrases »."
                    )),
                }
                if import.signature_changes {
                    status.push_str(
                        " Le chiffrage change en cours de morceau : seul le premier est repris.",
                    );
                }
                if import.truncated {
                    status.push_str(" Le morceau est trop long : tout n'est pas importé.");
                }
                self.status = Some(status);
                self.move_to(None, patch);
                self.project = None;
                self.path.clear();
                self.load_patch(import.patch, patch)
            }
            Err(error) => {
                self.status = Some(format!("Import impossible : {error}."));
                Vec::new()
            }
        }
    }

    /// Remet à plat le groupe `id` du niveau affiché.
    pub fn ungroup(&mut self, id: NodeId, patch: &mut Patch) -> Vec<Change> {
        let Some(current) = patch.subpatch_mut(&self.path) else {
            return Vec::new();
        };
        match current.ungroup(id) {
            Ok(_) => {
                self.status = Some("Groupe remis à plat.".to_owned());
                self.rebuild(patch);
                vec![Change::Structure]
            }
            Err(error) => {
                self.status = Some(format!("Dégroupement impossible : {error}."));
                Vec::new()
            }
        }
    }

    /// Tab : entre dans le groupe sélectionné ; sans groupe sélectionné,
    /// remonte d'un niveau.
    fn toggle_group(&mut self, selected: &[NodeId], patch: &Patch) {
        let level = patch.subpatch(&self.path);
        let group = match selected {
            [id] => level
                .and_then(|level| level.node(*id))
                .filter(|node| node.kind == ModuleKind::SubPatch)
                .map(|node| node.id),
            _ => None,
        };
        match group {
            Some(id) => self.open_subpatch(id, patch),
            None if !self.path.is_empty() => self.close_to(self.path.len() - 1, patch),
            None => {}
        }
    }

    /// Applique une modification des macros demandée dans le niveau affiché.
    /// Les macros appartiennent au patch principal, où que soit le module.
    fn edit_macros(&mut self, patch: &mut Patch, edit: Option<viewer::MacroEdit>) -> Vec<Change> {
        match edit {
            Some(viewer::MacroEdit::Assign { index, node, param }) => {
                if patch
                    .assign_macro_at(index, &self.path, node, param)
                    .is_err()
                {
                    return Vec::new();
                }
            }
            Some(viewer::MacroEdit::Clear(index)) => patch.clear_macro(index),
            None => return Vec::new(),
        }
        vec![Change::Structure]
    }

    /// Relâche toutes les notes : celle du clavier à l'écran, et celles que
    /// le moteur tient encore.
    pub fn all_notes_off(&mut self) -> Vec<Change> {
        self.pressed = None;
        vec![Change::AllNotesOff]
    }

    /// Donne la position (de 0 à 1) de chaque macro chez l'hôte : les
    /// potentiomètres pilotés par une macro l'afficheront.
    pub fn set_macro_values(&mut self, values: [f32; MACRO_COUNT]) {
        self.macro_values = Some(values);
    }

    /// Donne les mesures du moteur pour le niveau affiché : le niveau crête
    /// de chaque sortie, de 0 à 1, et la trace de chaque oscilloscope. Les
    /// câbles s'éclairent selon le niveau du signal qu'ils portent.
    pub fn set_meters(
        &mut self,
        levels: HashMap<(NodeId, usize), f32>,
        scopes: HashMap<NodeId, Vec<f32>>,
    ) {
        // Au-delà de 1, le son est écrêté à la sortie générale.
        let now = std::time::Instant::now();
        for (&(node, output), &level) in &levels {
            if level > 1.0 {
                self.clipped.insert((self.path.clone(), node, output), now);
            }
        }
        self.clipped
            .retain(|_, at| now.duration_since(*at) < CLIP_HOLD);
        self.levels = levels;
        self.scopes = scopes;
    }

    /// Sous-patchs ouverts, du patch principal vers celui qui est affiché.
    pub fn path(&self) -> &[NodeId] {
        &self.path
    }

    /// Identifiant de la vue egui-snarl du niveau affiché. Chaque niveau a la
    /// sienne : son déplacement, son zoom et sa sélection. Un groupe ouvert
    /// pour la première fois est cadré sur ses modules, et chaque niveau
    /// retrouve la vue qu'on lui a laissée.
    fn view_id(&self) -> (&'static str, Vec<NodeId>) {
        (SNARL_ID, self.path.clone())
    }

    /// Après un débranchement sur un mixeur du niveau affiché, range ses
    /// entrées : celle qui ne sert plus part, les suivantes prennent sa
    /// place. Renvoie `true` si le patch a changé.
    fn tidy_mixers(&self, patch: &mut Patch) -> bool {
        // Les câbles d'avant ce dessin, vers un mixeur qui est toujours là.
        let Some(before) = self.mirror.subpatch(&self.path) else {
            return false;
        };
        let Some(level) = patch.subpatch_mut(&self.path) else {
            return false;
        };
        let unplugged = before.cables().iter().any(|cable| {
            let mixer = level.node(cable.to.node);
            mixer.is_some_and(|node| node.kind == ModuleKind::Mixer)
                && !level.cables().contains(cable)
        });
        unplugged && level.tidy_mixers()
    }

    /// Reconstruit la vue pour le niveau affiché. Si le sous-patch ouvert
    /// n'existe plus (annulation, état restauré), on remonte.
    fn rebuild(&mut self, patch: &Patch) {
        while patch.subpatch(&self.path).is_none() {
            self.path.pop();
        }
        self.snarl = build_snarl(patch.subpatch(&self.path).unwrap_or(patch), &self.selected);
    }

    /// Colle au niveau affiché les modules copiés `clip` (voir
    /// [`Patch::paste`]) et les sélectionne, pour qu'on les déplace ensemble.
    /// Renvoie les modules posés.
    fn paste(
        &mut self,
        clip: &str,
        position: Option<[f32; 2]>,
        patch: &mut Patch,
        ui: &mut Ui,
    ) -> Vec<NodeId> {
        let Some(level) = patch.subpatch_mut(&self.path) else {
            return Vec::new();
        };
        let posed = level.paste(clip, position);
        // Un fichier du dossier du projet reprend un lien relatif.
        for &id in &posed {
            level.for_each_link_of(id, &mut |_, link| {
                if link_kind(link) == LinkKind::Absolute {
                    *link = self.links.link_for(Path::new(link));
                }
            });
        }
        if !posed.is_empty() {
            self.rebuild(patch);
            self.selected = self
                .snarl
                .node_ids()
                .filter(|(_, node)| posed.contains(node))
                .map(|(id, _)| id)
                .collect();
            Snarl::<NodeId>::set_selected_nodes(self.view_id(), ui, self.selected.clone());
        }
        posed
    }

    /// Entre dans le sous-patch `id` du niveau affiché.
    pub fn open_subpatch(&mut self, id: NodeId, patch: &Patch) {
        self.path.push(id);
        self.rebuild(patch);
    }

    /// Revient à un niveau qui contient le niveau affiché : `depth` est le
    /// nombre de sous-patchs qui restent ouverts.
    pub fn close_to(&mut self, depth: usize, patch: &Patch) {
        self.path.truncate(depth);
        self.rebuild(patch);
    }

    /// Regroupe des modules du niveau affiché dans un sous-patch.
    pub fn group(&mut self, ids: &[NodeId], patch: &mut Patch) -> Vec<Change> {
        let Some(current) = patch.subpatch_mut(&self.path) else {
            return Vec::new();
        };
        match current.group(ids) {
            Ok(_) => {
                self.status = Some(
                    "Modules regroupés : les câbles qui en sortaient passent par les \
                     connecteurs du groupe."
                        .to_owned(),
                );
                self.rebuild(patch);
                vec![Change::Structure]
            }
            Err(error) => {
                self.status = Some(format!("Regroupement impossible : {error}."));
                Vec::new()
            }
        }
    }

    /// Menu ouvert d'un clic droit sur une prise : la débrancher, et, dans
    /// un groupe, la montrer sur le groupe ou cesser de la montrer.
    fn pin_menu(&mut self, ui: &Ui, patch: &mut Patch) -> Vec<Change> {
        let Some(menu) = self.pin_menu.as_mut() else {
            return Vec::new();
        };
        let pos = *menu
            .pos
            .get_or_insert_with(|| ui.input(|i| i.pointer.interact_pos()).unwrap_or_default());
        let fresh = std::mem::take(&mut menu.fresh);
        let (port, input) = (menu.port.clone(), menu.input);
        let inside = !self.path.is_empty();
        let exposed = patch
            .subpatch(&self.path)
            .is_some_and(|level| level.connector_of(&port, input).is_some());
        let mut action = None;
        let area = egui::Area::new(egui::Id::new("ear-pin-menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .show(ui.ctx(), |ui| {
                egui::Frame::menu(ui.style()).show(ui, |ui| {
                    ui.set_min_width(170.0);
                    if ui.button("Débrancher").clicked() {
                        action = Some(PinAction::Unplug);
                    }
                    if inside {
                        let (label, hint) = if exposed {
                            (
                                "Retirer le connecteur groupe",
                                "La prise n'est plus montrée sur le groupe ; les câbles \
                                 qui y étaient branchés dehors sont retirés.",
                            )
                        } else {
                            (
                                "Connecteur groupe",
                                "Montrer cette prise sur le groupe : on pourra la câbler \
                                 depuis l'extérieur.",
                            )
                        };
                        if ui.button(label).on_hover_text(hint).clicked() {
                            action = Some(PinAction::Expose);
                        }
                    }
                });
            });
        let outside = ui.input(|i| {
            let pressed = i.pointer.primary_clicked() || i.pointer.secondary_clicked();
            let away = i
                .pointer
                .interact_pos()
                .is_some_and(|p| !area.response.rect.contains(p));
            (pressed && away) || i.key_pressed(Key::Escape)
        });
        if action.is_some() || (outside && !fresh) {
            self.pin_menu = None;
        }
        match action {
            Some(PinAction::Unplug) => self.unplug_pin(&port, input, patch),
            Some(PinAction::Expose) => self.toggle_connector(&port, input, patch),
            None => Vec::new(),
        }
    }

    /// Un câble vient d'être lâché sur un groupe : le groupe s'ouvre, et le
    /// câble y attend sa prise.
    fn take_wire_in(&mut self, wire: viewer::WireInto, patch: &Patch) {
        self.incoming = Some(Incoming {
            depth: self.path.len(),
            sources: wire.sources,
            output: wire.output,
            kind: wire.kind,
        });
        self.open_subpatch(wire.group, patch);
        self.status = Some(INCOMING_HINT.to_owned());
    }

    /// Abandonne le câble en attente, et revient au niveau d'où il part.
    fn drop_incoming(&mut self, patch: &Patch) {
        if let Some(incoming) = self.incoming.take() {
            self.close_to(incoming.depth.min(self.path.len()), patch);
            self.status = Some("Câble abandonné.".to_owned());
        }
    }

    /// Le câble en attente suit le pointeur dans le plan de travail
    /// `canvas`. Un clic sur une prise l'y branche, sur un groupe y entre,
    /// sur le fond l'abandonne, comme Échap.
    fn follow_incoming(&mut self, ui: &Ui, canvas: egui::Rect, patch: &mut Patch) -> Vec<Change> {
        let Some(incoming) = &self.incoming else {
            return Vec::new();
        };
        // Sorti du groupe par un autre chemin : le câble n'a plus de but.
        if self.path.len() <= incoming.depth {
            self.incoming = None;
            return Vec::new();
        }
        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.drop_incoming(patch);
            return Vec::new();
        }
        let output = incoming.output;
        let (pointer, clicked) =
            ui.input(|i| (i.pointer.interact_pos(), i.pointer.primary_clicked()));
        let Some(pointer) = pointer.filter(|pos| canvas.contains(*pos)) else {
            return Vec::new();
        };
        // Parti d'une sortie, il arrive par la gauche, comme vers une
        // entrée ; d'une entrée, par la droite.
        let (from, side) = match output {
            true => (canvas.left_center(), 1.0),
            false => (canvas.right_center(), -1.0),
        };
        let bend = egui::vec2(((pointer.x - from.x).abs() * 0.5).max(40.0) * side, 0.0);
        let (color, width) = match incoming.kind {
            ear_patch::SignalKind::Audio => (viewer::AUDIO_COLOR, 3.0),
            ear_patch::SignalKind::Control => (viewer::CONTROL_COLOR, 1.5),
        };
        ui.painter_at(canvas)
            .add(egui::epaint::CubicBezierShape::from_points_stroke(
                [from, from + bend, pointer - bend, pointer],
                false,
                egui::Color32::TRANSPARENT,
                egui::Stroke::new(width, color),
            ));
        // Un clic sur une fenêtre posée par-dessus, ou sur la cible qui
        // recentre la vue, n'est pas pour lui.
        let target = egui::Rect::from_min_size(canvas.min, egui::vec2(42.0, 42.0));
        let above = ui.ctx().layer_id_at(pointer) != Some(ui.layer_id());
        if !clicked || above || target.contains(pointer) {
            return Vec::new();
        }
        if let Some((node, rank)) = self.jacks.pin_at(pointer, output) {
            return self.land_incoming(node, rank, patch);
        }
        match self.jacks.node_at(pointer) {
            Some(node) => {
                let group = patch
                    .subpatch(&self.path)
                    .and_then(|level| level.node(node))
                    .is_some_and(|node| node.kind == ModuleKind::SubPatch);
                if group {
                    self.open_subpatch(node, patch);
                }
                self.status = Some(INCOMING_HINT.to_owned());
            }
            None => self.drop_incoming(patch),
        }
        Vec::new()
    }

    /// Branche le câble en attente sur la prise `rank` du module `node` du
    /// niveau affiché : chaque groupe traversé la montre, et le câble
    /// rejoint le premier, là d'où il part. Rien ne change s'il est refusé.
    fn land_incoming(&mut self, node: NodeId, rank: usize, patch: &mut Patch) -> Vec<Change> {
        let Some(incoming) = &self.incoming else {
            return Vec::new();
        };
        let (depth, output) = (incoming.depth, incoming.output);
        let info = patch
            .subpatch(&self.path)
            .and_then(|level| level.node(node))
            .and_then(|node| match output {
                true => node.input(rank),
                false => node.output(rank),
            });
        let Some(info) = info else {
            return Vec::new();
        };
        let mut next = patch.clone();
        let mut port = PortRef::new(node, &info.id);
        let plugged = (|| {
            for level in (depth..self.path.len()).rev() {
                let group = self.path[level];
                let inner = next
                    .subpatch_mut(&self.path[..=level])
                    .ok_or(ear_patch::PatchError::UnknownNode(group))?;
                port = PortRef::new(group, &inner.expose(port.clone(), output)?);
            }
            let outer = next
                .subpatch_mut(&self.path[..depth])
                .ok_or(ear_patch::PatchError::UnknownNode(node))?;
            for source in &incoming.sources {
                match output {
                    true => outer.connect(source.clone(), port.clone())?,
                    false => outer.connect(port.clone(), source.clone())?,
                }
            }
            Ok::<(), ear_patch::PatchError>(())
        })();
        match plugged {
            Ok(()) => {
                *patch = next;
                self.incoming = None;
                self.close_to(depth, patch);
                self.status = Some(format!(
                    "Câble branché : la prise « {} » est montrée sur le groupe.",
                    info.label
                ));
                vec![Change::Structure]
            }
            Err(error) => {
                self.status = Some(format!("Branchement refusé : {error}."));
                Vec::new()
            }
        }
    }

    /// Fenêtre qui suit « Nouveau panneau » : elle demande son nom. Entrée
    /// ou « Créer » le crée, Échap ou « Annuler » y renonce ; sans nom, il
    /// garde celui qu'Ear lui donne.
    fn panel_window(&mut self, ui: &Ui, patch: &mut Patch) {
        let Some(mut draft) = self.panel_draft.take() else {
            return;
        };
        let (mut create, mut cancel) = (false, false);
        let mut open = true;
        egui::Window::new("Nouveau panneau")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ui.ctx(), |ui| {
                let field = egui::TextEdit::singleline(&mut draft.name)
                    .hint_text(theme::hint("Nom du panneau"))
                    .desired_width(220.0);
                let response = ui.add(field);
                if std::mem::take(&mut draft.fresh) {
                    response.request_focus();
                }
                create = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                ui.horizontal(|ui| {
                    create |= ui.button("Créer").clicked();
                    cancel = ui.button("Annuler").clicked();
                });
            });
        cancel |= !open || ui.input(|i| i.key_pressed(Key::Escape));
        if create {
            let name = draft.name.trim();
            if let Some(level) = patch.subpatch_mut(&draft.path)
                && let Some(panel) = level.add_panel(&draft.nodes)
                && !name.is_empty()
            {
                level.rename_panel(panel, name);
            }
        } else if !cancel {
            self.panel_draft = Some(draft);
        }
    }

    /// Retire tous les câbles branchés sur une prise du niveau affiché.
    fn unplug_pin(&mut self, port: &PortRef, input: bool, patch: &mut Patch) -> Vec<Change> {
        let Some(level) = patch.subpatch_mut(&self.path) else {
            return Vec::new();
        };
        let plugged: Vec<ear_patch::Cable> = level
            .cables()
            .iter()
            .filter(|c| {
                if input {
                    &c.to == port
                } else {
                    &c.from == port
                }
            })
            .cloned()
            .collect();
        for cable in &plugged {
            level.disconnect(&cable.from, &cable.to);
        }
        if plugged.is_empty() {
            return Vec::new();
        }
        self.rebuild(patch);
        vec![Change::Structure]
    }

    /// Montre une prise du groupe affiché sur ce groupe, ou cesse de la
    /// montrer.
    fn toggle_connector(&mut self, port: &PortRef, input: bool, patch: &mut Patch) -> Vec<Change> {
        let Some(level) = patch.subpatch_mut(&self.path) else {
            return Vec::new();
        };
        if level.unexpose(port, input) {
            self.status = Some("Connecteur retiré du groupe.".to_owned());
        } else {
            match level.expose(port.clone(), input) {
                Ok(id) => {
                    self.status = Some(format!(
                        "Connecteur « {id} » ajouté : la prise est câblable depuis l'extérieur \
                         du groupe."
                    ));
                }
                Err(error) => {
                    self.status = Some(format!("Connecteur impossible : {error}."));
                    return Vec::new();
                }
            }
        }
        vec![Change::Structure]
    }

    /// Remplace le patch par celui que décrit `source` ; l'opération est
    /// annulable. Le tempo, le chiffrage, la boucle de lecture, la forme du
    /// morceau, sa tonalité et sa grille d'accords, absents du script,
    /// restent. En cas d'erreur, le patch est inchangé.
    pub fn apply_script(
        &mut self,
        source: &str,
        patch: &mut Patch,
    ) -> Result<Vec<Change>, ear_patch::ScriptError> {
        let (mut new, names) = ear_patch::from_script_named(source)?;
        new.set_playback_loop(patch.playback_loop());
        let _ = new.set_form(patch.form_text().to_owned());
        new.set_time_signature(patch.time_signature());
        new.set_key(patch.key());
        let _ = new.set_chords(patch.chords_text().to_owned());
        // Un module « Tempo » écrit dans le script garde le sien.
        if new.tempo_module().is_none() {
            new.set_tempo(patch.tempo());
        }
        // Le script ne dit rien des groupes de pistes ni de la « Box ».
        new.adopt_tracks(patch, &names);
        // Les notes ouvertes restent : celles d'un module que le script a
        // remplacé par un autre se ferment.
        let mut notes = std::mem::take(&mut self.notes);
        notes.keep_same(patch, &new);
        let changes = self.load_patch(new, patch);
        self.notes = notes;
        // Le même projet, réécrit : la vue reste où elle est.
        self.reframe = false;
        Ok(changes)
    }

    /// Les presets fournis, puis ceux de l'utilisateur : un clic charge le
    /// preset. Renvoie `true` si un preset a été choisi.
    fn preset_list(&mut self, ui: &mut Ui, patch: &mut Patch, changes: &mut Vec<Change>) -> bool {
        let mut chosen = false;
        ui.label("Presets fournis");
        for (name, mut preset) in ear_patch::factory_presets() {
            if ui.button(name).clicked() {
                // Un preset fourni n'a pas de tempo à lui.
                if preset.tempo_module().is_none() {
                    preset.set_tempo(patch.tempo());
                }
                changes.extend(self.load_patch(preset, patch));
                self.status = Some(format!("Preset « {name} » chargé."));
                chosen = true;
            }
        }
        ui.separator();
        ui.label("Mes presets");
        let names = self.presets.list();
        if names.is_empty() {
            ui.weak("Aucun preset enregistré");
        }
        for name in names {
            if ui.button(&name).clicked() {
                match self.load_preset(&name, patch) {
                    Ok(loaded) => {
                        changes.extend(loaded);
                        self.status = Some(format!("Preset « {name} » chargé."));
                        self.preset_name = name;
                    }
                    Err(error) => self.status = Some(format!("Chargement impossible : {error}.")),
                }
                chosen = true;
            }
        }
        chosen
    }

    /// Fenêtre qui suit « Nouveau projet » : elle propose de partir d'un
    /// preset plutôt que d'un projet vide.
    fn new_project_window(&mut self, ui: &mut Ui, patch: &mut Patch, changes: &mut Vec<Change>) {
        if !self.choosing_preset {
            return;
        }
        let mut open = true;
        let mut done = false;
        egui::Window::new("Nouveau projet")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ui.ctx(), |ui| {
                ui.label("Partir d'un preset, ou d'un projet vide.");
                ui.separator();
                egui::ScrollArea::vertical()
                    .max_height(420.0)
                    .show(ui, |ui| done = self.preset_list(ui, patch, changes));
                ui.separator();
                done |= ui.button("Projet vide").clicked();
            });
        // Un nouveau projet n'a pas de fichier, preset ou non.
        self.choosing_preset = open && !done;
    }

    /// Fenêtre du mode script : le patch sous forme de texte, modifiable.
    fn script_window(&mut self, ui: &mut Ui, patch: &mut Patch, changes: &mut Vec<Change>) {
        let Some(mut window) = self.script.take() else {
            return;
        };
        let mut open = true;
        let mut apply = false;
        egui::Window::new("Script")
            .open(&mut open)
            .default_size([520.0, 420.0])
            .show(ui.ctx(), |ui| {
                ui.horizontal(|ui| {
                    apply = ui
                        .button("Appliquer")
                        .on_hover_text("Remplace le patch par celui que décrit le script.")
                        .clicked();
                    if ui
                        .button("Relire le patch")
                        .on_hover_text("Réécrit le script d'après le patch actuel.")
                        .clicked()
                    {
                        window.text = ear_patch::to_script(patch);
                        window.error = None;
                    }
                });
                if let Some(error) = &window.error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut window.text)
                            .code_editor()
                            .desired_rows(18)
                            .desired_width(f32::INFINITY),
                    );
                });
            });
        if apply {
            match self.apply_script(&window.text, patch) {
                Ok(applied) => {
                    changes.extend(applied);
                    window.error = None;
                    self.status = Some("Script appliqué.".to_owned());
                }
                Err(error) => window.error = Some(format!("Erreur, {error}.")),
            }
        }
        if open {
            self.script = Some(window);
        }
    }

    /// Remplace tout le patch (annulation, chargement de preset).
    fn replace(&mut self, patch: &mut Patch, new: Patch, changes: &mut Vec<Change>) {
        *patch = new;
        self.rebuild(patch);
        changes.push(Change::Structure);
    }

    pub fn undo(&mut self, patch: &mut Patch) -> Vec<Change> {
        let mut changes = Vec::new();
        // Un geste en cours devient d'abord une étape, pour pouvoir y revenir.
        self.history.commit(patch);
        if let Some(previous) = self.history.undo().cloned() {
            self.replace(patch, previous, &mut changes);
        }
        self.mirror = patch.clone();
        changes
    }

    pub fn redo(&mut self, patch: &mut Patch) -> Vec<Change> {
        let mut changes = Vec::new();
        if !self.history.commit(patch)
            && let Some(next) = self.history.redo().cloned()
        {
            self.replace(patch, next, &mut changes);
        }
        self.mirror = patch.clone();
        changes
    }

    pub fn save_preset(&mut self, name: &str, patch: &Patch) -> Result<(), PresetError> {
        self.presets
            .save(name, &patch.with_absolute_links(&self.links))
    }

    /// Charge un preset à la place du patch ; l'opération est annulable.
    pub fn load_preset(
        &mut self,
        name: &str,
        patch: &mut Patch,
    ) -> Result<Vec<Change>, PresetError> {
        let loaded = self.presets.load(name)?;
        Ok(self.load_patch(loaded, patch))
    }

    /// Remplace le patch par `new` (preset fourni, par exemple) ;
    /// l'opération est annulable.
    pub fn load_patch(&mut self, new: Patch, patch: &mut Patch) -> Vec<Change> {
        let mut changes = Vec::new();
        self.reframe = true;
        self.notes.clear();
        self.history.commit(patch);
        self.replace(patch, new, &mut changes);
        self.history.commit(patch);
        self.mirror = patch.clone();
        changes
    }

    /// Fenêtre d'aide : générale, ou celle d'un module.
    fn help_window(&mut self, ui: &mut Ui) {
        let Some(topic) = self.help else {
            return;
        };
        let title = match topic {
            HelpTopic::General => "Aide".to_owned(),
            HelpTopic::Module(kind) => format!("Aide : {}", kind.label()),
            HelpTopic::Solfege => "Aide : Solfège".to_owned(),
        };
        // La page de solfège, plus grande, garde sa propre taille.
        let (id, size) = match topic {
            HelpTopic::Solfege => ("ear-solfege", [680.0, 560.0]),
            _ => ("ear-help", [420.0, 480.0]),
        };
        let mut open = true;
        egui::Window::new(title)
            .id(egui::Id::new(id))
            .open(&mut open)
            .default_size(size)
            .resizable(true)
            .show(ui.ctx(), |ui| {
                if topic == HelpTopic::Solfege {
                    // Son sommaire reste en haut : elle défile elle-même.
                    solfege::show(ui);
                    return;
                }
                egui::ScrollArea::vertical().show(ui, |ui| match topic {
                    HelpTopic::Module(kind) => help::show_module_help(ui, kind),
                    _ => help::show_general_help(ui),
                });
            });
        if !open {
            self.help = None;
        }
    }

    /// Fil d'Ariane des sous-patchs ouverts, et regroupement de la sélection.
    fn navigation(
        &mut self,
        ui: &mut Ui,
        patch: &mut Patch,
        selected: &[NodeId],
        changes: &mut Vec<Change>,
    ) {
        ui.horizontal(|ui| {
            let mut target = None;
            if ui
                .add_enabled(!self.path.is_empty(), egui::Button::new("Patch principal"))
                .clicked()
            {
                target = Some(0);
            }
            for depth in 1..=self.path.len() {
                let name = patch
                    .subpatch(&self.path[..depth - 1])
                    .and_then(|level| level.node(self.path[depth - 1]))
                    .and_then(|node| node.label.clone())
                    .unwrap_or_else(|| "Groupe".to_owned());
                ui.label("›");
                if ui
                    .add_enabled(depth < self.path.len(), egui::Button::new(name))
                    .clicked()
                {
                    target = Some(depth);
                }
            }
            if let Some(depth) = target {
                self.close_to(depth, patch);
            }
            ui.separator();
            let group = ui
                .add_enabled(
                    !selected.is_empty(),
                    egui::Button::new("Grouper la sélection"),
                )
                .on_hover_text(
                    "Regroupe les modules sélectionnés dans un groupe (⌘G, ou clic droit sur un module).\n\
                     Maj + clic, ou Maj + glisser sur le fond, pour sélectionner plusieurs modules.",
                );
            if group.clicked() {
                changes.extend(self.group(selected, patch));
            }
            if ui
                .button("Importer un groupe…")
                .on_hover_text("Insère ici un groupe exporté dans un fichier.")
                .clicked()
            {
                self.open_dialog(DialogPurpose::ImportGroup {
                    path: self.path.clone(),
                });
            }
            ui.weak("Tab : entrer dans le groupe sélectionné, ou en sortir.");
        });
    }

    /// Annuler, Rétablir et Couper les notes. L'application les place dans
    /// sa propre barre (voir [`PatchEditor::set_separate_toolbar`]).
    pub fn edit_buttons(&mut self, ui: &mut Ui, patch: &mut Patch) -> Vec<Change> {
        let mut changes = Vec::new();
        let undo = ui
            .add_enabled(self.history.can_undo(), egui::Button::new("⮪"))
            .on_hover_text("Annuler (⌘Z)");
        if undo.clicked() {
            changes.extend(self.undo(patch));
        }
        let redo = ui
            .add_enabled(self.history.can_redo(), egui::Button::new("⮫"))
            .on_hover_text("Rétablir (⇧⌘Z)");
        if redo.clicked() {
            changes.extend(self.redo(patch));
        }
        let panic = ui
            .button("Couper les notes")
            .on_hover_text("Relâche toutes les notes, y compris une note restée bloquée.");
        if panic.clicked() {
            changes.extend(self.all_notes_off());
        }
        changes
    }

    /// La barre d'outils (Fichier, Presets, Script, Aide…) et les boutons
    /// d'édition sont dessinés par l'application, hors de
    /// [`PatchEditor::show`] : avec [`PatchEditor::toolbar_row`] et
    /// [`PatchEditor::edit_buttons`].
    pub fn set_separate_toolbar(&mut self, separate: bool) {
        self.separate_toolbar = separate;
    }

    /// La barre d'outils seule, pour une application qui la place elle-même.
    pub fn toolbar_row(&mut self, ui: &mut Ui, patch: &mut Patch) -> Vec<Change> {
        let mut changes = Vec::new();
        self.toolbar(ui, patch, &mut changes);
        changes
    }

    fn toolbar(&mut self, ui: &mut Ui, patch: &mut Patch, changes: &mut Vec<Change>) {
        ui.horizontal(|ui| {
            if !self.separate_toolbar {
                changes.extend(self.edit_buttons(ui, patch));
                ui.separator();
            }

            ui.menu_button("Fichier", |ui| {
                let item = |ui: &mut Ui, label: &str, shortcut: Option<&KeyboardShortcut>| {
                    let mut button = egui::Button::new(label);
                    if let Some(shortcut) = shortcut {
                        button = button.shortcut_text(ui.ctx().format_shortcut(shortcut));
                    }
                    ui.add(button).clicked()
                };
                if item(ui, "Nouveau projet", None) {
                    changes.extend(self.new_project(patch));
                    ui.close_menu();
                }
                if item(ui, "Ouvrir…", Some(&OPEN)) {
                    self.open_dialog(DialogPurpose::OpenPatch);
                    ui.close_menu();
                }
                if item(ui, "Importer un fichier MIDI…", None) {
                    self.open_dialog(DialogPurpose::ImportMidi);
                    ui.close_menu();
                }
                ui.separator();
                if item(ui, "Enregistrer", Some(&SAVE)) {
                    self.save(patch);
                    ui.close_menu();
                }
                if item(ui, "Enregistrer sous…", Some(&SAVE_AS)) {
                    self.open_dialog(DialogPurpose::SavePatch);
                    ui.close_menu();
                }
                ui.separator();
                let autonomous = ui.button("Créer une version autonome…").on_hover_text(
                    "Dans un dossier au nom du patch : ses sons dans « sounds », ses \
                     images dans « resources », et des liens relatifs. Le dossier se \
                     déplace d'un seul bloc ; le projet d'avant reste tel quel.",
                );
                if autonomous.clicked() {
                    self.open_dialog(DialogPurpose::Autonomous);
                    ui.close_menu();
                }
                let archive = ui.button("Créer une archive (.zip)…").on_hover_text(
                    "La version autonome, dans un seul fichier à envoyer ou à ranger. \
                     Le projet ouvert ne change pas.",
                );
                if archive.clicked() {
                    self.open_dialog(DialogPurpose::Archive);
                    ui.close_menu();
                }
                // L'export passe par l'hôte : l'application autonome.
                if self.recorders.is_some() {
                    ui.separator();
                    let wav = ui.button("Exporter en WAV…").on_hover_text(
                        "Écrit dans un fichier WAV stéréo ce qui arrive aux modules \
                         « Sortie », d'un bout à l'autre du morceau, sans le faire entendre. \
                         Ce qu'on joue au clavier n'y est pas.",
                    );
                    if wav.clicked() {
                        self.open_dialog(DialogPurpose::Export {
                            surround: false,
                            format: SongFormat::Wav,
                        });
                        ui.close_menu();
                    }
                    for format in [SongFormat::Mp3, SongFormat::Ogg] {
                        let button = ui
                            .button(format!("Exporter en {}…", format.name()))
                            .on_hover_text(
                                "Le même morceau, en stéréo, dans un fichier compressé : bien \
                                 plus léger que le WAV, pour l'envoyer ou l'écouter ailleurs.",
                            );
                        if button.clicked() {
                            self.open_dialog(DialogPurpose::Export {
                                surround: false,
                                format,
                            });
                            ui.close_menu();
                        }
                    }
                    let surround = has_surround_output(patch);
                    let button = egui::Button::new("Exporter en 5.1…");
                    let wide = ui
                        .add_enabled(surround, button)
                        .on_hover_text(
                            "Écrit dans un fichier WAV à six canaux ce qui arrive à la \
                             « Sortie 5.1 », d'un bout à l'autre du morceau.",
                        )
                        .on_disabled_hover_text("Le patch n'a pas de module « Sortie 5.1 ».");
                    if wide.clicked() {
                        self.open_dialog(DialogPurpose::Export {
                            surround: true,
                            format: SongFormat::Wav,
                        });
                        ui.close_menu();
                    }
                }
            })
            .response
            .on_hover_text(match self.project_file() {
                Some(file) => format!("Projet : {}", file.display()),
                None => "Projet pas encore enregistré".to_owned(),
            });
            ui.menu_button("Presets", |ui| {
                if self.preset_list(ui, patch, changes) {
                    ui.close_menu();
                }
            })
            .response
            .on_hover_text(format!("Dossier : {}", self.presets.dir().display()));
            ui.add(
                egui::TextEdit::singleline(&mut self.preset_name)
                    .hint_text(theme::hint("Nom du preset"))
                    .desired_width(160.0),
            );
            if ui.button("Enregistrer le preset").clicked() {
                let name = self.preset_name.trim().to_owned();
                self.status = Some(match self.save_preset(&name, patch) {
                    Ok(()) => format!("Preset « {name} » enregistré."),
                    Err(error) => format!("Enregistrement impossible : {error}."),
                });
            }
            if ui
                .selectable_label(self.script.is_some(), "Script")
                .on_hover_text("Affiche le patch sous forme de texte, pour le lire ou l'écrire.")
                .clicked()
            {
                self.script = match self.script {
                    Some(_) => None,
                    None => Some(ScriptWindow {
                        text: ear_patch::to_script(patch),
                        error: None,
                    }),
                };
            }
            ui.menu_button("Aide", |ui| {
                for (topic, name, hint) in [
                    (
                        HelpTopic::General,
                        "Gestes et broches",
                        "Gestes de l'éditeur et couleurs des broches.",
                    ),
                    (
                        HelpTopic::Solfege,
                        "Solfège",
                        "Lire une partition : chaque signe, et comment l'écrire dans un motif.",
                    ),
                ] {
                    let shown = self.help == Some(topic);
                    if ui
                        .selectable_label(shown, name)
                        .on_hover_text(hint)
                        .clicked()
                    {
                        self.help = (!shown).then_some(topic);
                        ui.close_menu();
                    }
                }
            });
            ui.separator();
            match &self.status {
                Some(status) => ui.label(status),
                None => ui.weak("Clic droit sur le fond : ajouter un module."),
            };
        });
    }

    /// Dessine l'éditeur et applique les gestes de l'utilisateur à `patch`.
    pub fn show(&mut self, ui: &mut Ui, patch: &mut Patch) -> Vec<Change> {
        let mut changes = Vec::new();
        // Le patch a changé sans nous (l'hôte a restauré un état) : la vue
        // est reconstruite.
        if *patch != self.mirror {
            self.rebuild(patch);
        }
        // Les fichiers des bandes son arrivent en arrière-plan : une bande
        // prend alors la durée de son fichier.
        self.sounds.set_links(&self.links);
        self.sounds.follow(patch, ui.ctx());
        if self.adopt_takes(patch) | self.adopt_sound_lengths(patch) {
            self.mirror = patch.clone();
            changes.push(Change::Structure);
        }
        // Un module à montrer (double-clic sur sa piste, dans la frise) : son
        // niveau s'ouvre s'il est dans un groupe.
        let mut shown_node = None;
        if let Some((path, node)) = self.focus.take()
            && patch
                .subpatch(&path)
                .is_some_and(|level| level.node(node).is_some())
        {
            if self.path != path {
                self.path = path;
                self.rebuild(patch);
            }
            shown_node = Some(node);
        }
        self.signature = patch.time_signature();

        // Le menu d'un câble lâché est ouvert : Échap est pour lui.
        let wiring = viewer::WireSearch::current(ui.ctx()).is_some();
        // Dans le menu d'un câble lâché, Échap efface d'abord la recherche :
        // le menu ne se ferme qu'au suivant.
        if let Some(mut search) = viewer::WireSearch::current(ui.ctx())
            && !search.text.is_empty()
            && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            search.text.clear();
            search.store(ui.ctx());
        }
        let typing = typing(ui.ctx());
        if !typing && ui.input_mut(|i| i.consume_shortcut(&REDO)) {
            changes.extend(self.redo(patch));
        } else if !typing && ui.input_mut(|i| i.consume_shortcut(&UNDO)) {
            changes.extend(self.undo(patch));
        }
        // ⇧⌘S avant ⌘S : sinon ⌘S l'emporterait.
        if ui.input_mut(|i| i.consume_shortcut(&SAVE_AS)) {
            self.open_dialog(DialogPurpose::SavePatch);
        } else if ui.input_mut(|i| i.consume_shortcut(&SAVE)) {
            self.save(patch);
        } else if ui.input_mut(|i| i.consume_shortcut(&OPEN)) {
            self.open_dialog(DialogPurpose::OpenPatch);
        }
        let mut selected: Vec<NodeId> = Snarl::<NodeId>::get_selected_nodes(self.view_id(), ui)
            .into_iter()
            .filter_map(|id| self.snarl.get_node(id).copied())
            .collect();
        if !typing && ui.input_mut(|i| i.consume_shortcut(&GROUP)) && !selected.is_empty() {
            changes.extend(self.group(&selected, patch));
        } else if !typing
            && !motif::has_keyboard(ui.ctx())
            && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Tab))
        {
            // Tab donne aussi le clavier au premier bouton venu : il le
            // rend, sinon Espace et Tab seraient pour lui.
            ui.memory_mut(|memory| {
                if let Some(id) = memory.focused() {
                    memory.surrender_focus(id);
                }
            });
            self.toggle_group(&selected, patch);
        }
        // Copier les modules sélectionnés, coller les modules copiés : les
        // raccourcis du système, hors d'un champ de texte.
        if !typing {
            let (copy, pasted) = ui.input(|i| {
                let copy = i
                    .events
                    .iter()
                    .any(|event| matches!(event, egui::Event::Copy));
                let pasted = i.events.iter().find_map(|event| match event {
                    egui::Event::Paste(text) => Some(text.clone()),
                    _ => None,
                });
                (copy, pasted)
            });
            if copy
                && let Some(clip) = patch
                    .subpatch(&self.path)
                    .and_then(|level| level.with_absolute_links(&self.links).to_clip(&selected))
            {
                ui.ctx().copy_text(clip.clone());
                self.clipboard = Some(clip);
                self.status = Some(match selected.len() {
                    1 => "Module copié.".to_owned(),
                    count => format!("{count} modules copiés."),
                });
            }
            if let Some(clip) = pasted {
                let posed = self.paste(&clip, None, patch, ui);
                if !posed.is_empty() {
                    self.clipboard = Some(clip);
                    selected = posed;
                    changes.push(Change::Structure);
                }
            }
        }
        // Les lignes d'outils dans leur propre cadre : plus larges que le
        // panneau, elles élargiraient la place offerte au plan de travail,
        // qui déborderait alors sur le panneau voisin.
        let offered = ui.available_rect_before_wrap();
        let mut top = ui.new_child(egui::UiBuilder::new().max_rect(offered));
        if !self.separate_toolbar {
            self.toolbar(&mut top, patch, &mut changes);
        }
        self.navigation(&mut top, patch, &selected, &mut changes);
        let used = top.min_rect();
        let kept = egui::Rect::from_min_max(
            offered.min,
            egui::pos2(used.right().min(offered.right()), used.bottom()),
        );
        ui.allocate_rect(kept, egui::Sense::hover());
        self.script_window(ui, patch, &mut changes);
        self.sound_window(ui, patch, &mut changes);
        self.new_project_window(ui, patch, &mut changes);
        self.help_window(ui);
        ui.separator();

        let pointer_down = ui.input(|i| i.pointer.any_down());
        let inside = !self.path.is_empty();
        let mut open = None;
        let mut key_released = false;
        let macros = patch.macros().to_vec();
        let mut macro_edit = None;
        let mut browse = None;
        let mut sound_action = None;
        let sound_played = self.listening.as_ref().and_then(|listening| {
            let result = listening.sound == Some(sound::SoundPlay::Result);
            (result && listening.path == self.path).then_some(listening.node)
        });
        let bar_seconds = patch.bar() * 60.0 / f64::from(patch.tempo());
        let mut help = None;
        let mut group_action = None;
        let mut pick_folder = None;
        let mut key_action = None;
        if let Some((path, take)) = &mut self.take {
            let playback_loop = patch.playback_loop().beats(patch.bar());
            let tempo = f64::from(patch.tempo());
            // Un transcripteur joue la note qu'il entend ; un clavier, les
            // touches tenues.
            let level = patch.subpatch(path);
            let listener = level
                .and_then(|level| level.node(take.node))
                .filter(|node| node.kind == ModuleKind::Transcriber);
            let key = (path.clone(), take.node);
            let mut clock = (self.playhead, playback_loop);
            let held = if let Some(listener) = listener {
                // Une note est entendue après sa tenue et le temps de
                // l'analyse : la prise la remet à sa place.
                let hold = f64::from(listener.param_values().nth(1).unwrap_or(0.0));
                let tempo = self.program_reading.map_or(tempo, |(tempo, _)| tempo);
                take.listens((hold + capture::ANALYSIS) * tempo / 60.0);
                // Son horloge, si elle est branchée, donne le temps à la
                // place de la lecture du patch.
                let clocked = level.is_some_and(|level| {
                    let into =
                        |c: &ear_patch::Cable| c.to.node == take.node && c.to.port == "clock";
                    level.cables().iter().any(into)
                });
                if clocked {
                    clock = (
                        self.heard_at.get(&key).copied(),
                        Some((0.0, f64::from(ear_patch::CLOCK_WRAP))),
                    );
                }
                self.heard
                    .get(&key)
                    .map_or(0, |&note| 1u128 << (note & 127))
            } else {
                self.held_notes
            };
            take.update(held, clock.0, clock.1);
        }
        let heard: HashMap<NodeId, u8> = self
            .heard
            .iter()
            .filter(|((path, _), _)| *path == self.path)
            .map(|((_, node), &note)| (*node, note))
            .collect();
        let take = self
            .take
            .as_ref()
            .filter(|(path, _)| *path == self.path)
            .map(|(_, take)| (take.node, take.is_waiting()));
        let takes: Vec<(NodeId, String)> = self
            .takes
            .iter()
            .filter(|(path, ..)| *path == self.path)
            .map(|(_, node, text)| (*node, text.clone()))
            .collect();
        let clipping: HashSet<(NodeId, usize)> = self
            .clipped
            .iter()
            .filter(|((path, ..), at)| *path == self.path && at.elapsed() < CLIP_HOLD)
            .map(|((_, node, output), _)| (*node, *output))
            .collect();
        if !clipping.is_empty() {
            // Le rouge s'éteint de lui-même, même sans nouvelle mesure.
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(250));
        }
        // La forme est celle du patch principal, quel que soit le niveau
        // affiché.
        let form_text = patch.form_text().to_owned();
        let form = patch.form();
        // La phrase écoutée, si son module est à ce niveau.
        let listen = self.audition_available.then(|| {
            let here = self.listening.as_ref();
            let here = here
                .filter(|l| l.path == self.path && l.sound.is_none() && l.composition.is_none());
            here.map(|listening| viewer::Listened {
                node: listening.node,
                name: listening.name.clone(),
                sound: listening.audition.sound,
                proposal: listening.proposal.is_some(),
                // En boucle, la position revient au début avec la phrase.
                playhead: self.audition_playhead.map(|beats| {
                    let length = listening.audition.length;
                    match listening.audition.looping && length > 0.0 {
                        true => beats % length,
                        false => beats,
                    }
                }),
            })
        });
        let mut listen_request = None;
        let (mut proposal_request, mut proposal_open) = (None, None);
        let mut wire_into = None;
        let mut new_panel = None;
        let mut canvas = egui::Rect::NOTHING;
        // Le ruban de chaque module : celui de la piste dont il descend.
        let tracks = self.track_ribbons(patch);
        let ribbons = ribbon::level_colors(patch, &self.path, &ribbon::descents(patch, &tracks));
        if let Some(current) = patch.subpatch_mut(&self.path) {
            let mut removal = None;
            let view = self.view_id();
            if std::mem::take(&mut self.reframe) {
                // Un autre projet : ses modules ne sont pas forcément là où
                // la vue était restée.
                Snarl::<NodeId>::forget_view(&view, ui);
            }
            // Un module à montrer : il vient au milieu de la vue.
            if let Some(node) = shown_node.and_then(|id| current.node(id)) {
                let [x, y] = node.position;
                let middle = egui::pos2(x, y) + FOCUS_OFFSET;
                Snarl::<NodeId>::center_view(&view, middle, ui);
                ui.ctx().request_repaint();
            }
            let mut viewer = Viewer {
                patch: current,
                changes: &mut changes,
                status: &mut self.status,
                removal: &mut removal,
                pressed: &mut self.pressed,
                held_notes: self.held_notes,
                sounding_notes: self.sounding_notes,
                form: (&form_text, &form),
                patterns: &mut self.patterns,
                program_reading: self.program_reading,
                pattern_positions: &self.pattern_positions,
                curve_segments: &self.curve_segments,
                playheads: &self.playheads,
                driven_params: &self.driven_params,
                shut: &self.shut,
                macro_values: self.macro_values,
                macros: &macros,
                path: &self.path,
                macro_edit: &mut macro_edit,
                inside,
                open: &mut open,
                browse: &mut browse,
                sounds: &self.sounds,
                sound_action: &mut sound_action,
                sound_played,
                bar_seconds,
                audition_available: self.audition_available,
                modules: &self.modules,
                node_presets: &self.node_presets,
                levels: &self.levels,
                clipping: &clipping,
                scopes: &self.scopes,
                help: &mut help,
                group_action: &mut group_action,
                devices: self.devices.as_ref(),
                recorders: self.recorders.as_ref(),
                recorder_requests: &mut self.recorder_requests,
                pick_folder: &mut pick_folder,
                jacks: &mut self.jacks,
                notes: &mut self.notes,
                selected: &selected,
                pin_menu: &mut self.pin_menu,
                wire_into: &mut wire_into,
                take,
                takes: &takes,
                heard: &heard,
                key_action: &mut key_action,
                listen,
                listen_request: &mut listen_request,
                proposal_request: &mut proposal_request,
                proposal_open: &mut proposal_open,
                pictures: &mut self.pictures,
                clipboard: &mut self.clipboard,
                links: &self.links,
                ribbons: &ribbons,
                mixers: HashMap::new(),
                panel_slot: None,
                new_panel: &mut new_panel,
                remove_selection: false,
            };
            let style = SnarlStyle {
                collapsible: Some(false),
                // Sur le bord du cadre, comme `PinPlacement::Edge`, mais sans
                // réserver de rangée à chaque broche : les prises de réglage,
                // dessinées dans le corps, n'allongent pas la colonne des
                // entrées.
                pin_placement: Some(PinPlacement::Outside {
                    margin: -PIN_SIZE / 2.0,
                }),
                // Des broches un peu plus grosses que par défaut : un câble
                // s'y accroche plus facilement.
                pin_size: Some(PIN_SIZE),
                // Un liseré de la couleur du fond, autour de la prise, la
                // détache du bord du module et du câble qui y arrive.
                pin_stroke: Some(egui::Stroke::new(2.0, theme::BACKGROUND)),
                // Le son en trait épais ; un câble de contrôle, lui, est
                // fin et en tirets (voir `viewer::Jack`).
                wire_width: Some(3.0),
                select_stoke: Some(egui::Stroke::new(1.0, theme::INK)),
                select_fill: Some(theme::INK.gamma_multiply(0.06)),
                ..SnarlStyle::new()
            };
            let corner = ui.cursor().min;
            canvas = ui.available_rect_before_wrap();
            viewer.jacks.start_frame();
            // Les libellés d'un module ne se sélectionnent pas : sinon ils
            // prennent le clic, et cliquer sur un titre ne sélectionne pas le
            // module, que ⌘C ne peut alors pas copier.
            let selectable = ui.style().interaction.selectable_labels;
            ui.style_mut().interaction.selectable_labels = false;
            self.snarl.show(&mut viewer, &style, &view, ui);
            ui.style_mut().interaction.selectable_labels = selectable;
            viewer.draw_panels();
            // La cible, par-dessus le coin du plan de travail : la vue
            // revient sur l'ensemble des modules.
            let target =
                egui::Rect::from_min_size(corner + egui::vec2(8.0, 8.0), egui::vec2(26.0, 26.0));
            let recenter = ui
                .put(
                    target,
                    egui::Button::new(egui::RichText::new("⌖").size(16.0)),
                )
                .on_hover_text("Recentrer la vue sur l'ensemble des modules.");
            if recenter.clicked() {
                self.reframe = true;
                ui.ctx().request_repaint();
            }
            viewer.apply_removal(&mut self.snarl);
            self.selected = Snarl::<NodeId>::get_selected_nodes(&view, ui);
            viewer.drop_hidden_cables(&self.snarl);

            // Les déplacements de modules font partie du patch.
            for (position, &node) in self.snarl.nodes_pos() {
                let position = [position.x, position.y];
                if current.node(node).is_some_and(|n| n.position != position) {
                    let _ = current.set_position(node, position);
                }
            }
            // Bouton relâché, ou module supprimé pendant qu'une touche était
            // tenue : la note ne doit pas rester bloquée.
            key_released = self
                .pressed
                .is_some_and(|(node, _)| !pointer_down || current.node(node).is_none());
        }
        if key_released && let Some((_, note)) = self.pressed.take() {
            changes.push(Change::NoteOff(note));
        }
        changes.extend(self.edit_macros(patch, macro_edit));
        if let Some(node) = browse {
            let path = self.path.clone();
            let level = patch.subpatch(&path);
            let kind = level
                .and_then(|level| level.node(node))
                .map(|node| node.kind);
            self.open_dialog(match kind {
                Some(ModuleKind::Image) => DialogPurpose::Image { path, node },
                Some(ModuleKind::Soundtrack | ModuleKind::Sound) => {
                    DialogPurpose::Sound { path, node }
                }
                _ => DialogPurpose::Sample { path, node },
            });
        }
        match sound_action {
            Some(viewer::SoundAction::Play(node)) => {
                let path = self.path.clone();
                self.toggle_sound(&path, node, patch);
            }
            Some(viewer::SoundAction::Edit(node)) => self.edit_sound(node, patch),
            Some(viewer::SoundAction::Note(node, note)) => self.toggle_note(node, note, patch),
            None => {}
        }
        if let Some(node) = pick_folder {
            self.open_dialog(DialogPurpose::RecordFolder {
                path: self.path.clone(),
                node,
            });
        }
        changes.extend(self.pin_menu(ui, patch));
        if let Some(nodes) = new_panel {
            self.panel_draft = Some(PanelDraft {
                path: self.path.clone(),
                nodes,
                name: String::new(),
                fresh: true,
            });
        }
        let escape = !wiring
            && self.pin_menu.is_none()
            && self.panel_draft.is_none()
            && self.incoming.is_none();
        self.show_notes(ui, patch, (&form, &ribbons), escape, &mut changes);
        self.panel_window(ui, patch);
        match wire_into {
            Some(wire) => self.take_wire_in(wire, patch),
            None if self.incoming.is_some() => {
                // Le clic qui entre dans un groupe ne l'ouvre qu'une fois.
                open = None;
                changes.extend(self.follow_incoming(ui, canvas, patch));
            }
            None => {}
        }
        match key_action {
            Some(viewer::KeyAction::Record(node)) => self.start_take(node),
            Some(viewer::KeyAction::Stop) => self.stop_take(),
            Some(viewer::KeyAction::Copy(node)) => {
                if let Some(text) = self.take_text(node) {
                    ui.ctx().copy_text(text.to_owned());
                    self.status = Some("Motif copié dans le presse-papier.".into());
                }
            }
            Some(viewer::KeyAction::Pattern(node)) => {
                changes.extend(self.pattern_from_take(node, patch));
            }
            None => {}
        }
        match group_action {
            Some(viewer::GroupAction::Group(ids)) => changes.extend(self.group(&ids, patch)),
            Some(viewer::GroupAction::Paste(position)) => {
                let clip = self.clipboard.clone().unwrap_or_default();
                if self.paste(&clip, Some(position), patch, ui).is_empty() {
                    self.status = Some("Ces modules ne peuvent pas être collés ici.".to_owned());
                } else {
                    changes.push(Change::Structure);
                }
            }
            Some(viewer::GroupAction::Ungroup(id)) => changes.extend(self.ungroup(id, patch)),
            Some(viewer::GroupAction::Export(id)) => {
                let inner = patch
                    .subpatch(&self.path)
                    .and_then(|level| level.node(id))
                    .and_then(|node| node.inner().cloned());
                if let Some(inner) = inner {
                    let inner = inner.with_absolute_links(&self.links);
                    self.open_dialog(DialogPurpose::ExportGroup(Box::new(inner)));
                }
            }
            None => {}
        }
        changes.extend(self.receive_dialog(patch));
        if let Some(message) = self.archiving.as_ref().and_then(|done| done.get()) {
            self.status = Some(message.clone());
            self.archiving = None;
        } else if self.archiving.is_some() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
        // L'écoute d'une phrase : lancée ou arrêtée d'un clic, tenue à jour
        // quand le patch change, et, sans boucle, arrêtée une demi-mesure
        // après sa fin, le temps que les dernières notes s'éteignent.
        let listened = self.listening.is_some();
        let mut audition_changed = std::mem::take(&mut self.audition_dirty);
        // Une proposition ne s'écoute que son panneau ouvert : fermé, ou son
        // module hors de vue, elle se tait.
        let composing = std::mem::take(&mut self.composing);
        let closed = self.listening.as_ref().is_some_and(|listening| {
            let open = listening.path == self.path && proposal_open == Some(listening.node);
            (listening.proposal.is_some() && !open)
                || (listening.composition.is_some() && !composing)
        });
        if let Some((node, name)) = listen_request {
            self.toggle_audition(node, name, patch);
            audition_changed = true;
        } else if let Some((node, heard)) = proposal_request {
            self.hear_proposal(node, heard, patch);
            audition_changed = true;
        } else if closed {
            self.stop_audition();
            audition_changed = true;
        } else if changes.contains(&Change::Structure) {
            audition_changed |= self.refresh_audition(patch);
        }
        let over = self.listening.as_ref().is_some_and(|listening| {
            if listening.audition.looping {
                return false;
            }
            // Une bande son s'arrête net ; une phrase laisse sonner ses
            // dernières notes.
            let end = match listening.sound {
                Some(_) => listening.audition.length + 0.02,
                None => listening.audition.length + patch.bar() / 2.0,
            };
            self.audition_playhead.is_some_and(|beats| beats >= end)
        });
        if over {
            self.stop_audition();
            audition_changed = true;
        }
        if audition_changed && (listened || self.listening.is_some()) {
            changes.push(Change::Audition);
        }
        if self.listening.is_some() {
            ui.ctx().request_repaint();
        }
        // Un module supprimé ou regroupé dans un sous-patch emporte ses
        // macros : le patch principal, qui les porte, ne l'a pas vu passer.
        // De même, une prise intérieure disparue emporte son connecteur et
        // les câbles branchés dessus, dehors.
        if self.free_recording_microphones(patch) {
            changes.push(Change::Structure);
        }
        if changes.contains(&Change::Structure) {
            patch.prune_macros();
            patch.prune_tracks();
            if patch.prune_connectors() | self.tidy_mixers(patch) {
                self.rebuild(patch);
            }
        }
        if let Some(id) = open {
            self.open_subpatch(id, patch);
        }
        if let Some(kind) = help {
            self.help = Some(HelpTopic::Module(kind));
        }

        // Un geste (glisser un potentiomètre, déplacer un module) ne devient
        // une étape de l'historique qu'une fois le bouton relâché.
        if !pointer_down {
            self.history.commit(patch);
        }
        if *patch != self.mirror {
            self.mirror = patch.clone();
        }
        self.was_typing = crate::typing(ui.ctx());
        changes
    }
}

#[cfg(test)]
mod tests;
