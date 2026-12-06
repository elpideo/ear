//! Lien entre egui-snarl et le patch : chaque geste de l'éditeur est d'abord
//! appliqué au patch, qui peut le refuser.

use ear_patch::{
    Cable, MACRO_COUNT, MacroTarget, ModuleKind, NodeId, PIANO_ROLL_BARS, Param, Patch, PortRef,
    SEQUENCER_FIRST_STEP_PARAM, SEQUENCER_STEPS, SignalKind,
};
use egui::{Align, Color32, Layout, Painter, Pos2, Rect, Style, Ui, Vec2, pos2, vec2};
use egui_snarl::ui::{AnyPins, PinInfo, PinWireInfo, SnarlPin, SnarlStyle, SnarlViewer};
use egui_snarl::{InPin, InPinId, NodeId as SnarlId, OutPin, OutPinId, Snarl};

use std::collections::HashMap;

use crate::keys::keyboard;
use crate::knob::{KNOB_DIAMETER, format_value, knob};
use crate::roll::piano_roll;
use crate::scope::scope;
use crate::{Change, Devices, PresetStore, RecorderKey, RecorderRequest, RecorderStatus};

/// Largeur de la colonne d'un réglage, avant mise à l'échelle.
const COLUMN_WIDTH: f32 = 62.0;
/// Nombre de réglages par rangée dans un module.
const COLUMNS_PER_ROW: usize = 4;
/// Largeur du champ de fichier de l'échantillonneur, avant mise à l'échelle.
const SAMPLE_FIELD_WIDTH: f32 = 200.0;
/// Largeur de la colonne d'un pas de séquenceur, avant mise à l'échelle.
const STEP_WIDTH: f32 = 40.0;

/// Hauteur de la place d'une prise de réglage, avant mise à l'échelle.
const JACK_SPOT: f32 = 18.0;
/// Largeur d'une case du bornier, avant mise à l'échelle.
const TERMINAL_WIDTH: f32 = 52.0;

pub(crate) const AUDIO_COLOR: Color32 = Color32::from_rgb(0xE8, 0x9A, 0x3C);
pub(crate) const CONTROL_COLOR: Color32 = Color32::from_rgb(0x4F, 0xB3, 0xD9);

/// Broche d'un port. `level` est le niveau du signal qui y passe, s'il est
/// connu : le câble s'éclaire avec lui.
fn pin(kind: SignalKind, level: Option<f32>) -> PinInfo {
    let color = match kind {
        SignalKind::Audio => AUDIO_COLOR,
        SignalKind::Control => CONTROL_COLOR,
    };
    let info = PinInfo::circle().with_fill(color);
    match level {
        Some(level) => info.with_wire_color(wire_color(color, level)),
        None => info,
    }
}

/// Couleur d'un câble : sombre au repos, vive quand le signal est fort.
pub(crate) fn wire_color(color: Color32, level: f32) -> Color32 {
    // Racine carrée : les signaux faibles restent visibles.
    let glow = level.clamp(0.0, 1.0).sqrt();
    let brightness = 0.3 + 0.7 * glow;
    let scale = |channel: u8| (f32::from(channel) * brightness) as u8;
    Color32::from_rgb(scale(color.r()), scale(color.g()), scale(color.b()))
}

/// Indique si un module a des réglages à afficher sous ses ports.
pub(crate) fn has_controls(kind: ModuleKind) -> bool {
    !kind.params().is_empty() || kind == ModuleKind::SubPatch
}

/// Place des prises de réglage, mesurée à chaque image.
///
/// egui-snarl range les entrées en colonne à gauche. Une prise de réglage
/// est une entrée comme les autres, mais sa broche est dessinée dans le
/// corps du module, sous son réglage : le corps note où, et la broche s'y
/// met. Le corps est dessiné après les broches : la place vient de l'image
/// précédente, mesurée depuis un coin qui suit le module dans l'image en
/// cours.
#[derive(Default)]
pub(crate) struct Jacks {
    /// Coin du bloc des entrées de chaque module, dans l'image en cours.
    anchors: HashMap<NodeId, Pos2>,
    /// Centre de chaque prise (module, rang du paramètre), par rapport à ce
    /// coin, avant mise à l'échelle.
    spots: HashMap<(NodeId, usize), Vec2>,
}

impl Jacks {
    /// Centre de la prise du réglage `param`, par rapport au coin du bloc
    /// des entrées, s'il a été mesuré.
    #[cfg(test)]
    pub fn spot(&self, node: NodeId, param: usize) -> Option<Vec2> {
        self.spots.get(&(node, param)).copied()
    }
}

/// Broche d'une entrée : un port, à gauche, ou une prise de réglage.
pub(crate) struct Jack {
    info: PinInfo,
    /// Centre imposé : celui de la prise, dans le corps du module.
    center: Option<Pos2>,
    /// Prise invisible et insaisissable : le module est replié, ou sa place
    /// n'est pas encore connue.
    hidden: bool,
}

impl Jack {
    fn port(info: PinInfo) -> Self {
        Self {
            info,
            center: None,
            hidden: false,
        }
    }
}

impl SnarlPin for Jack {
    fn pin_rect(&self, x: f32, y0: f32, y1: f32, size: f32) -> Rect {
        let size = if self.hidden { 0.0 } else { size };
        let center = self.center.unwrap_or(pos2(x, (y0 + y1) * 0.5));
        Rect::from_center_size(center, vec2(size, size))
    }

    fn draw(
        self,
        scale: f32,
        snarl_style: &SnarlStyle,
        style: &Style,
        rect: Rect,
        painter: &Painter,
    ) -> PinWireInfo {
        let painter = if self.hidden {
            painter.with_clip_rect(Rect::NOTHING)
        } else {
            painter.clone()
        };
        self.info.draw(scale, snarl_style, style, rect, &painter)
    }
}

/// Les prises de réglage d'un module se rangent sous chaque réglage quand
/// ils tiennent sur une ligne ; sinon, dans un bornier sous les réglages.
fn jacks_under_params(kind: ModuleKind) -> bool {
    kind != ModuleKind::Sequencer && kind.params().len() <= COLUMNS_PER_ROW
}

/// Reconstruit la vue à partir du patch.
pub(crate) fn build_snarl(patch: &Patch) -> Snarl<NodeId> {
    let mut snarl = Snarl::new();
    let ids: Vec<(NodeId, SnarlId)> = patch
        .nodes()
        .iter()
        .map(|node| {
            let position = Pos2::new(node.position[0], node.position[1]);
            (node.id, snarl.insert_node(position, node.id))
        })
        .collect();
    let find = |id: NodeId| ids.iter().find(|(n, _)| *n == id).map(|&(_, s)| s);
    for cable in patch.cables() {
        let (Some(from), Some(to)) = (patch.node(cable.from.node), patch.node(cable.to.node))
        else {
            continue;
        };
        if let (Some(from_id), Some(to_id), Some(output), Some(input)) = (
            find(from.id),
            find(to.id),
            from.kind.output_index(&cable.from.port),
            to.kind.input_index(&cable.to.port),
        ) {
            snarl.connect(
                OutPinId {
                    node: from_id,
                    output,
                },
                InPinId { node: to_id, input },
            );
        }
    }
    snarl
}

/// Câble lâché dans le vide, d'après la broche d'où il part.
#[derive(Copy, Clone)]
pub(crate) enum DroppedWire {
    /// Parti d'une sortie qui transporte ce signal.
    FromOutput(SignalKind),
    /// Parti d'une entrée qui attend ce signal.
    FromInput(SignalKind),
}

impl DroppedWire {
    /// Première broche d'un module `kind` où brancher ce câble.
    pub(crate) fn port_on(self, kind: ModuleKind) -> Option<usize> {
        match self {
            Self::FromOutput(signal) => kind
                .inputs()
                .iter()
                .position(|port| signal.can_feed(port.kind)),
            Self::FromInput(signal) => kind
                .outputs()
                .iter()
                .position(|port| port.kind.can_feed(signal)),
        }
    }
}

pub(crate) struct Viewer<'a> {
    pub patch: &'a mut Patch,
    pub changes: &'a mut Vec<Change>,
    /// Message à afficher (connexion refusée, par exemple).
    pub status: &'a mut Option<String>,
    /// Nœud à supprimer une fois le dessin terminé.
    pub removal: &'a mut Option<SnarlId>,
    /// Touche du clavier à l'écran actuellement enfoncée, et son module.
    pub pressed: &'a mut Option<(NodeId, u8)>,
    /// Touches que le moteur tient, un bit par note MIDI.
    pub held_notes: u128,
    /// Position de chaque macro chez l'hôte, si elle est connue : un
    /// potentiomètre piloté par une macro la suit.
    pub macro_values: Option<[f32; MACRO_COUNT]>,
    /// Cibles des macros, qui appartiennent au patch principal.
    pub macros: &'a [Option<MacroTarget>],
    /// Sous-patchs traversés pour arriver au niveau affiché.
    pub path: &'a [NodeId],
    /// Macro à assigner ou à libérer une fois le dessin terminé.
    pub macro_edit: &'a mut Option<MacroEdit>,
    /// Le niveau affiché est un sous-patch.
    pub inside: bool,
    /// Sous-patch dans lequel entrer une fois le dessin terminé.
    pub open: &'a mut Option<NodeId>,
    /// Échantillonneur dont le fichier est à choisir dans une boîte de
    /// dialogue, une fois le dessin terminé.
    pub browse: &'a mut Option<NodeId>,
    /// Modules réutilisables enregistrés.
    pub modules: &'a PresetStore,
    /// Niveau de chaque sortie : (module, rang de sortie).
    pub levels: &'a HashMap<(NodeId, usize), f32>,
    /// Trace de chaque oscilloscope.
    pub scopes: &'a HashMap<NodeId, Vec<f32>>,
    /// Module dont l'aide est à afficher.
    pub help: &'a mut Option<ModuleKind>,
    /// Action sur un groupe, à faire une fois le dessin terminé.
    pub group_action: &'a mut Option<GroupAction>,
    /// Périphériques proposés, dans l'application autonome.
    pub devices: Option<&'a Devices>,
    /// État des enregistreurs, quand l'hôte sait enregistrer.
    pub recorders: Option<&'a HashMap<RecorderKey, RecorderStatus>>,
    /// Demandes faites depuis les enregistreurs.
    pub recorder_requests: &'a mut Vec<RecorderRequest>,
    /// Enregistreur dont le dossier est à choisir, une fois le dessin
    /// terminé.
    pub pick_folder: &'a mut Option<NodeId>,
    /// Place des prises de réglage.
    pub jacks: &'a mut Jacks,
}

/// Action demandée sur un groupe depuis son corps.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum GroupAction {
    /// Remettre ses modules à plat.
    Ungroup(NodeId),
    /// Écrire son contenu dans un fichier.
    Export(NodeId),
}

/// Modification des macros demandée depuis le menu d'un potentiomètre.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum MacroEdit {
    /// Confie à la macro le réglage `param` du module `node` du niveau
    /// affiché.
    Assign {
        index: usize,
        node: NodeId,
        param: &'static str,
    },
    Clear(usize),
}

impl Viewer<'_> {
    /// Macro qui pilote ce réglage d'un module du niveau affiché.
    fn macro_of(&self, id: NodeId, param: &str) -> Option<usize> {
        self.macros.iter().position(|target| {
            target
                .as_ref()
                .is_some_and(|t| t.path == self.path && t.node == id && t.param == param)
        })
    }

    fn kind(&self, node: NodeId) -> Option<ModuleKind> {
        self.patch.node(node).map(|n| n.kind)
    }

    fn output_ref(&self, snarl: &Snarl<NodeId>, pin: OutPinId) -> Option<PortRef> {
        let node = *snarl.get_node(pin.node)?;
        let port = self.kind(node)?.outputs().get(pin.output)?;
        Some(PortRef::new(node, port.id))
    }

    fn output_kind(&self, snarl: &Snarl<NodeId>, pin: OutPinId) -> Option<SignalKind> {
        let node = *snarl.get_node(pin.node)?;
        Some(self.kind(node)?.outputs().get(pin.output)?.kind)
    }

    fn input_kind(&self, snarl: &Snarl<NodeId>, pin: InPinId) -> Option<SignalKind> {
        let node = *snarl.get_node(pin.node)?;
        Some(self.kind(node)?.input_port(pin.input)?.kind)
    }

    fn input_ref(&self, snarl: &Snarl<NodeId>, pin: InPinId) -> Option<PortRef> {
        let node = *snarl.get_node(pin.node)?;
        let port = self.kind(node)?.input_id(pin.input)?;
        Some(PortRef::new(node, &port))
    }

    /// Réserve, à la suite de `ui`, la place de la prise du réglage `param`
    /// et la retient pour la broche.
    fn jack_spot(&mut self, id: NodeId, param: Option<usize>, width: f32, ui: &mut Ui, scale: f32) {
        let size = vec2(width, JACK_SPOT * scale);
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        let (Some(param), Some(anchor)) = (param, self.jacks.anchors.get(&id)) else {
            return;
        };
        self.jacks
            .spots
            .insert((id, param), (rect.center() - *anchor) / scale);
        // Une bague autour de la broche : la prise se voit même sans câble.
        let ring = egui::Stroke::new(1.0, ui.visuals().widgets.noninteractive.fg_stroke.color);
        ui.painter().circle_stroke(rect.center(), 8.5 * scale, ring);
    }

    /// Bornier : une case par réglage modulable, son nom au-dessus de sa
    /// prise, sur autant de lignes qu'il faut pour garder la largeur du
    /// module.
    fn show_terminal(&mut self, id: NodeId, kind: ModuleKind, ui: &mut Ui, scale: f32) {
        let params: Vec<usize> = kind.modulable_params().collect();
        if params.is_empty() {
            return;
        }
        let width = ui.min_rect().width();
        let cell = TERMINAL_WIDTH * scale;
        let per_row = ((width + ui.spacing().item_spacing.x) / (cell + ui.spacing().item_spacing.x))
            .floor()
            .max(1.0) as usize;
        ui.add_space(4.0 * scale);
        ui.weak("Prises de modulation");
        for row in params.chunks(per_row) {
            ui.horizontal_top(|ui| {
                for &param in row {
                    let column = Layout::top_down(Align::Center);
                    ui.allocate_ui_with_layout(vec2(cell, 0.0), column, |ui| {
                        ui.set_width(cell);
                        let label = kind.params()[param].label;
                        ui.add(egui::Label::new(egui::RichText::new(label).small()).truncate())
                            .on_hover_text(label);
                        self.jack_spot(id, Some(param), cell, ui, scale);
                    });
                }
            });
        }
    }

    /// Retire du patch les câbles que la vue n'affiche plus. egui-snarl en
    /// décroche certains sans prévenir l'éditeur (⌘ + glisser depuis une
    /// broche) : sans ce recalage, le patch les garderait, et rebrancher le
    /// même câble serait refusé.
    pub fn drop_hidden_cables(&mut self, snarl: &Snarl<NodeId>) {
        let shown: Vec<(PortRef, PortRef)> = snarl
            .wires()
            .filter_map(|(from, to)| {
                Some((self.output_ref(snarl, from)?, self.input_ref(snarl, to)?))
            })
            .collect();
        let hidden: Vec<Cable> = self
            .patch
            .cables()
            .iter()
            .filter(|cable| !shown.contains(&(cable.from.clone(), cable.to.clone())))
            .cloned()
            .collect();
        for cable in hidden {
            if self.patch.disconnect(&cable.from, &cable.to) {
                self.changes.push(Change::Structure);
            }
        }
    }

    fn unplug(&mut self, snarl: &Snarl<NodeId>, from: OutPinId, to: InPinId) {
        if let (Some(from), Some(to)) = (self.output_ref(snarl, from), self.input_ref(snarl, to))
            && self.patch.disconnect(&from, &to)
        {
            self.changes.push(Change::Structure);
        }
    }

    /// Dessine le clavier à l'écran du module `id` et joue ses touches.
    fn show_keys(&mut self, id: NodeId, ui: &mut Ui, scale: f32) {
        let held = self.pressed.filter(|&(node, _)| node == id).map(|(_, n)| n);
        // La touche cliquée s'allume tout de suite ; celles du clavier MIDI
        // suivent ce que le moteur rapporte.
        let lit = self.held_notes | held.map_or(0, |note| 1 << note);
        let under_pointer = keyboard(ui, scale, lit);
        if under_pointer == held {
            return;
        }
        // Une seule touche à la fois, tous claviers confondus.
        if let Some((_, note)) = self.pressed.take() {
            self.changes.push(Change::NoteOff(note));
        }
        if let Some(note) = under_pointer {
            self.changes.push(Change::NoteOn(note));
            *self.pressed = Some((id, note));
        }
    }

    /// Corps d'un sous-patch : son nom, et les boutons pour l'ouvrir ou
    /// l'enregistrer comme module réutilisable.
    fn show_subpatch(&mut self, id: NodeId, ui: &mut Ui, scale: f32) {
        let Some(node) = self.patch.node(id) else {
            return;
        };
        let current = node.label.clone().unwrap_or_default();
        let memory = ui.id().with(("ear-label", id.0));
        let mut text = ui
            .data(|d| d.get_temp::<String>(memory))
            .unwrap_or_else(|| current.clone());
        let response = ui.add(
            egui::TextEdit::singleline(&mut text)
                .hint_text("Nom du groupe")
                .desired_width(SAMPLE_FIELD_WIDTH * scale * 0.7),
        );
        if response.lost_focus() {
            ui.data_mut(|d| d.remove::<String>(memory));
            let _ = self.patch.set_label(id, Some(text.trim().to_owned()));
        } else if response.has_focus() {
            ui.data_mut(|d| d.insert_temp(memory, text));
        }
        ui.horizontal(|ui| {
            if ui
                .button("Ouvrir")
                .on_hover_text("Entrer dans le groupe (Tab)")
                .clicked()
            {
                *self.open = Some(id);
            }
            if ui
                .button("Dégrouper")
                .on_hover_text("Remettre ses modules à plat, à sa place")
                .clicked()
            {
                *self.group_action = Some(GroupAction::Ungroup(id));
            }
        });
        ui.horizontal(|ui| {
            if ui
                .button("Exporter…")
                .on_hover_text("Écrire ce groupe dans un fichier, pour l'importer ailleurs")
                .clicked()
            {
                *self.group_action = Some(GroupAction::Export(id));
            }
            if ui
                .button("Ajouter à mes modules")
                .on_hover_text(format!(
                    "Enregistre ce groupe sous son nom : il apparaîtra dans « Mes modules », \
                     au menu du clic droit.\nDossier : {}",
                    self.modules.dir().display()
                ))
                .clicked()
                && let Some(inner) = self.patch.node(id).and_then(|n| n.inner())
            {
                *self.status = Some(match self.modules.save(&current, inner) {
                    Ok(()) => format!("Module « {current} » enregistré."),
                    Err(error) => format!("Enregistrement impossible : {error}."),
                });
            }
        });
    }

    /// Liste de choix du périphérique d'un module « Sortie » ou « Clavier ».
    fn show_device(&mut self, id: NodeId, kind: ModuleKind, ui: &mut Ui, scale: f32) {
        let Some(devices) = self.devices else {
            return;
        };
        let (label, none, names) = match kind {
            ModuleKind::Output => ("Sortie audio", "Celle du système", &devices.audio_outputs),
            ModuleKind::Keyboard => ("Entrée MIDI", "Tous les claviers", &devices.midi_inputs),
            _ => return,
        };
        let Some(node) = self.patch.node(id) else {
            return;
        };
        let mut choice = node.device.clone();
        ui.horizontal(|ui| {
            ui.small(label);
            let shown = choice.clone().unwrap_or_else(|| none.to_owned());
            egui::ComboBox::from_id_salt(("ear-device", id.0))
                .width(SAMPLE_FIELD_WIDTH * scale * 0.8)
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut choice, None, none);
                    for name in names {
                        ui.selectable_value(&mut choice, Some(name.clone()), name);
                    }
                    // Un périphérique enregistré mais débranché reste affiché.
                    if let Some(missing) = node.device.as_ref().filter(|d| !names.contains(d)) {
                        ui.selectable_value(
                            &mut choice,
                            Some(missing.clone()),
                            format!("{missing} (absent)"),
                        );
                    }
                });
        });
        if choice != node.device {
            let _ = self.patch.set_device(id, choice);
        }
    }

    /// Corps d'un enregistreur : son dossier, la prise en direct et le rendu
    /// hors ligne.
    fn show_recorder(&mut self, id: NodeId, ui: &mut Ui, scale: f32) {
        let Some(recorders) = self.recorders else {
            ui.weak("L'enregistrement se fait dans l'application autonome.");
            return;
        };
        let Some(node) = self.patch.node(id) else {
            return;
        };
        let key: RecorderKey = (self.path.to_vec(), id);
        let status = recorders.get(&key).cloned().unwrap_or_default();
        ui.horizontal(|ui| {
            let folder = node.folder.as_deref().unwrap_or("Musique/Ear (par défaut)");
            let shown = std::path::Path::new(folder)
                .file_name()
                .map_or(folder.to_owned(), |name| {
                    name.to_string_lossy().into_owned()
                });
            ui.small("Dossier");
            ui.label(shown).on_hover_text(folder);
            if ui.small_button("Choisir…").clicked() {
                *self.pick_folder = Some(id);
            }
        });
        ui.horizontal(|ui| {
            if status.recording {
                let stop = egui::Button::new("■ Arrêter").fill(Color32::from_rgb(0x8A, 0x22, 0x22));
                if ui.add(stop).clicked() {
                    self.recorder_requests
                        .push(RecorderRequest::Stop(key.clone()));
                }
                let seconds = status.seconds as u64;
                ui.label(format!("{:02}:{:02}", seconds / 60, seconds % 60));
            } else if ui
                .button("● Enregistrer")
                .on_hover_text("Capte en direct ce qui arrive au module.")
                .clicked()
            {
                self.recorder_requests
                    .push(RecorderRequest::Start(key.clone()));
            }
            let render = ui
                .add_enabled(!status.rendering, egui::Button::new("Rendre hors ligne"))
                .on_hover_text(
                    "Calcule d'un coup la durée réglée, lecture lancée : pour les patchs \
                     qui jouent seuls (séquenceur, piano roll).",
                );
            if render.clicked() {
                self.recorder_requests
                    .push(RecorderRequest::Render(key.clone()));
            }
        });
        if let Some(message) = &status.message {
            ui.add(egui::Label::new(egui::RichText::new(message).small()).wrap())
                .on_hover_text(message);
        }
        ui.set_max_width(SAMPLE_FIELD_WIDTH * scale * 1.6);
    }

    /// Dessine la grille d'un piano roll et applique les notes modifiées.
    fn show_roll(&mut self, id: NodeId, ui: &mut Ui, scale: f32) {
        let Some(node) = self.patch.node(id) else {
            return;
        };
        let choice = node.param("bars").unwrap_or(0.0) as usize;
        let bars = PIANO_ROLL_BARS.get(choice).copied().unwrap_or(1);
        if let Some(notes) = piano_roll(ui, scale, bars, node.notes())
            && self.patch.set_notes(id, notes).is_ok()
        {
            self.changes.push(Change::Structure);
        }
    }

    /// Champ de saisie du fichier d'un échantillonneur. Le chemin n'est
    /// appliqué qu'à la validation (Entrée ou clic ailleurs), pour ne pas
    /// relire un fichier à chaque caractère.
    fn show_sample(&mut self, id: NodeId, ui: &mut Ui, scale: f32) {
        let Some(node) = self.patch.node(id) else {
            return;
        };
        let current = node.sample.clone().unwrap_or_default();
        let memory = ui.id().with(("ear-sample", id.0));
        let mut text = ui
            .data(|d| d.get_temp::<String>(memory))
            .unwrap_or_else(|| current.clone());
        let response = ui
            .horizontal(|ui| {
                let field = ui.add(
                    egui::TextEdit::singleline(&mut text)
                        .hint_text("Chemin d'un fichier WAV")
                        .desired_width(SAMPLE_FIELD_WIDTH * scale * 0.7),
                );
                if ui.button("Parcourir…").clicked() {
                    *self.browse = Some(id);
                }
                field
            })
            .inner;
        if response.lost_focus() {
            ui.data_mut(|d| d.remove::<String>(memory));
            let path = text.trim();
            if path != current && self.patch.set_sample(id, Some(path.to_owned())).is_ok() {
                self.changes.push(Change::Structure);
            }
        } else if response.has_focus() {
            ui.data_mut(|d| d.insert_temp(memory, text));
        }
        if !current.is_empty() && !std::path::Path::new(&current).is_file() {
            ui.colored_label(ui.visuals().warn_fg_color, "Fichier introuvable");
        }
    }

    /// Dessine les réglages d'un module, par rangées.
    ///
    /// Chaque réglage occupe une colonne de même largeur, faite de trois
    /// lignes de hauteur fixe (nom, contrôle, valeur) : les colonnes restent
    /// alignées, qu'elles portent un potentiomètre ou une liste de choix.
    fn show_params(
        &mut self,
        id: NodeId,
        kind: ModuleKind,
        range: std::ops::Range<usize>,
        ui: &mut Ui,
        scale: f32,
    ) {
        let Some(node) = self.patch.node(id) else {
            return;
        };
        let values: Vec<f32> = node.param_values().collect();
        let params: Vec<_> = kind
            .params()
            .iter()
            .zip(values)
            .enumerate()
            .filter(|(index, _)| range.contains(index))
            .collect();
        let jacks = jacks_under_params(kind);
        for row in params.chunks(COLUMNS_PER_ROW) {
            ui.horizontal_top(|ui| {
                for &(index, (param, value)) in row {
                    self.show_param(id, index, param, value, ui, scale);
                }
            });
            if jacks {
                // Sous chaque réglage, sa prise ; rien sous un réglage qui
                // ne se module pas.
                ui.horizontal_top(|ui| {
                    for &(index, _) in row {
                        let param = kind.input_of_param(index).map(|_| index);
                        self.jack_spot(id, param, COLUMN_WIDTH * scale, ui, scale);
                    }
                });
            }
        }
    }

    /// Dessine les pas d'un séquenceur : pour chacun, une case pour
    /// l'activer et un potentiomètre de hauteur.
    fn show_steps(&mut self, id: NodeId, ui: &mut Ui, scale: f32) {
        let Some(node) = self.patch.node(id) else {
            return;
        };
        let params = ModuleKind::Sequencer.params();
        let values: Vec<f32> = node.param_values().collect();
        let width = STEP_WIDTH * scale;
        ui.horizontal_top(|ui| {
            for step in 0..SEQUENCER_STEPS {
                let pitch = SEQUENCER_FIRST_STEP_PARAM + step;
                let active = pitch + SEQUENCER_STEPS;
                let column = Layout::top_down(Align::Center);
                ui.allocate_ui_with_layout(egui::vec2(width, 0.0), column, |ui| {
                    ui.set_width(width);
                    let mut on = values[active] >= 0.5;
                    if ui
                        .checkbox(&mut on, "")
                        .on_hover_text(format!("Activer le pas {}", step + 1))
                        .changed()
                    {
                        self.set_param(id, active, &params[active], f32::from(u8::from(on)));
                    }
                    let mut value = values[pitch];
                    if knob(ui, &params[pitch], &mut value, scale).0 {
                        self.set_param(id, pitch, &params[pitch], value);
                    }
                    ui.small(format!("{value:+.0}"));
                });
            }
        });
    }

    /// Menu d'un potentiomètre : le confier à une macro, ou l'en retirer.
    fn show_macro_menu(&mut self, id: NodeId, param: &Param, current: Option<usize>, ui: &mut Ui) {
        ui.label("Automation par l'hôte");
        ui.separator();
        for index in 0..MACRO_COUNT {
            let label = match &self.macros[index] {
                _ if current == Some(index) => format!("Macro {} (ce réglage)", index + 1),
                Some(_) => format!("Macro {} (déjà utilisée)", index + 1),
                None => format!("Macro {}", index + 1),
            };
            if ui.button(label).clicked() {
                *self.macro_edit = Some(MacroEdit::Assign {
                    index,
                    node: id,
                    param: param.id,
                });
                ui.close_menu();
            }
        }
        if let Some(index) = current {
            ui.separator();
            if ui.button("Retirer la macro").clicked() {
                *self.macro_edit = Some(MacroEdit::Clear(index));
                ui.close_menu();
            }
        }
    }

    #[cfg(test)]
    pub fn set_param_for_test(&mut self, id: NodeId, index: usize, param: &Param, value: f32) {
        self.set_param(id, index, param, value);
    }

    /// Applique un réglage au patch et le signale au moteur.
    fn set_param(&mut self, id: NodeId, index: usize, param: &Param, value: f32) {
        if let Ok(value) = self.patch.set_param(id, param.id, value) {
            // Le moteur ne règle directement que les modules du patch
            // principal : dans un sous-patch, on recompile.
            self.changes.push(if param.structural || self.inside {
                Change::Structure
            } else {
                Change::Param {
                    node: id,
                    param: index,
                    value,
                }
            });
        }
    }

    fn show_param(
        &mut self,
        id: NodeId,
        index: usize,
        param: &Param,
        mut value: f32,
        ui: &mut Ui,
        scale: f32,
    ) {
        // Un paramètre piloté par une macro affiche la valeur automatisée.
        let macro_index = self.macro_of(id, param.id);
        if let (Some(index), Some(values)) = (macro_index, self.macro_values) {
            value = param.denormalize(values[index]);
        }
        let before = value;
        let width = COLUMN_WIDTH * scale;
        let control = egui::vec2(width, KNOB_DIAMETER * scale);
        let column = Layout::top_down(Align::Center);
        ui.allocate_ui_with_layout(egui::vec2(width, 0.0), column, |ui| {
            ui.set_width(width);
            match macro_index {
                Some(index) => ui.small(format!("{} · M{}", param.label, index + 1)),
                None => ui.small(param.label),
            };
            if param.choices.is_empty() {
                let (_, response) = knob(ui, param, &mut value, scale);
                if !param.structural {
                    response.context_menu(|ui| self.show_macro_menu(id, param, macro_index, ui));
                }
                ui.small(format_value(param, value));
            } else {
                let centered = Layout::centered_and_justified(egui::Direction::LeftToRight);
                ui.allocate_ui_with_layout(control, centered, |ui| {
                    ui.set_min_size(control);
                    egui::ComboBox::from_id_salt(("ear-choice", id.0, param.id))
                        .width(width - 6.0 * scale)
                        .selected_text(format_value(param, value))
                        .show_ui(ui, |ui| {
                            for (choice, name) in param.choices.iter().enumerate() {
                                ui.selectable_value(&mut value, choice as f32, *name);
                            }
                        });
                });
                // La liste affiche déjà sa valeur : ligne vide, pour garder
                // la hauteur des autres colonnes.
                ui.small(" ");
            }
        });
        if value != before {
            self.set_param(id, index, param, value);
        }
    }

    /// Supprime du patch et de la vue le nœud demandé pendant le dessin.
    pub fn apply_removal(&mut self, snarl: &mut Snarl<NodeId>) {
        let Some(snarl_id) = self.removal.take() else {
            return;
        };
        if snarl.get_node(snarl_id).is_none() {
            return;
        }
        let node = snarl.remove_node(snarl_id);
        if self.patch.remove_node(node).is_ok() {
            self.changes.push(Change::Structure);
        }
    }
}

impl SnarlViewer<NodeId> for Viewer<'_> {
    fn title(&mut self, node: &NodeId) -> String {
        self.patch.node(*node).map_or_else(String::new, |node| {
            node.label
                .clone()
                .unwrap_or_else(|| node.kind.label().to_owned())
        })
    }

    fn show_header(
        &mut self,
        node: SnarlId,
        _inputs: &[InPin],
        _outputs: &[OutPin],
        ui: &mut Ui,
        _scale: f32,
        snarl: &mut Snarl<NodeId>,
    ) {
        let id = snarl[node];
        ui.label(self.title(&id));
        let Some(patch_node) = self.patch.node(id) else {
            return;
        };
        let (kind, collapsed) = (patch_node.kind, patch_node.collapsed);
        // Les boutons suivent le titre. Pas de mise en page de droite à
        // gauche ici : elle prendrait toute la hauteur disponible et le
        // module grandirait à chaque image.
        ui.add_space(8.0);
        if has_controls(kind) {
            let (label, hint) = if collapsed {
                ("+", "Afficher les réglages")
            } else {
                ("−", "Masquer les réglages")
            };
            if ui.small_button(label).on_hover_text(hint).clicked() {
                let _ = self.patch.set_collapsed(id, !collapsed);
            }
        }
        if ui
            .small_button("?")
            .on_hover_text("Aide : à quoi sert ce module, comment le brancher")
            .clicked()
        {
            *self.help = Some(kind);
        }
        if ui
            .small_button("×")
            .on_hover_text("Supprimer ce module")
            .clicked()
        {
            *self.removal = Some(node);
        }
    }

    fn inputs(&mut self, node: &NodeId) -> usize {
        self.kind(*node).map_or(0, ModuleKind::input_count)
    }

    fn outputs(&mut self, node: &NodeId) -> usize {
        self.kind(*node).map_or(0, |kind| kind.outputs().len())
    }

    #[allow(refining_impl_trait)]
    fn show_input(
        &mut self,
        pin_ref: &InPin,
        ui: &mut Ui,
        scale: f32,
        snarl: &mut Snarl<NodeId>,
    ) -> Jack {
        let id = snarl[pin_ref.id.node];
        let input = pin_ref.id.input;
        if input == 0 {
            // La première entrée ouvre le bloc des entrées : son coin suit
            // le module, dans l'image en cours.
            self.jacks.anchors.insert(id, ui.max_rect().min);
        }
        let Some(kind) = self.kind(id) else {
            return Jack::port(PinInfo::circle());
        };
        let Some(port) = kind.input_port(input) else {
            return Jack::port(PinInfo::circle());
        };
        // Le câble prend le niveau de la sortie qui l'alimente.
        let level = pin_ref
            .remotes
            .iter()
            .filter_map(|remote| {
                let source = *snarl.get_node(remote.node)?;
                self.levels.get(&(source, remote.output)).copied()
            })
            .reduce(f32::max);
        let info = pin(port.kind, level);
        let Some(param) = kind.param_of_input(input) else {
            ui.label(port.label);
            return Jack::port(info);
        };
        let open = self.patch.node(id).is_some_and(|node| !node.collapsed);
        if open {
            // Dans le corps, sous le réglage.
            let anchor = self.jacks.anchors.get(&id).copied();
            let spot = self.jacks.spots.get(&(id, param)).copied();
            let center = anchor.zip(spot).map(|(anchor, spot)| anchor + spot * scale);
            Jack {
                info,
                center: center.or(anchor),
                hidden: center.is_none(),
            }
        } else if pin_ref.remotes.is_empty() {
            // Module replié : seules les prises câblées restent, à gauche.
            Jack {
                info,
                center: None,
                hidden: true,
            }
        } else {
            ui.label(format!("{} ∿", port.label));
            Jack::port(info)
        }
    }

    #[allow(refining_impl_trait)]
    fn show_output(
        &mut self,
        pin_ref: &OutPin,
        ui: &mut Ui,
        _scale: f32,
        snarl: &mut Snarl<NodeId>,
    ) -> PinInfo {
        let port = self
            .kind(snarl[pin_ref.id.node])
            .and_then(|kind| kind.outputs().get(pin_ref.id.output));
        let level = self
            .levels
            .get(&(snarl[pin_ref.id.node], pin_ref.id.output))
            .copied();
        match port {
            Some(port) => {
                ui.label(port.label);
                pin(port.kind, level)
            }
            None => PinInfo::circle(),
        }
    }

    fn has_body(&mut self, node: &NodeId) -> bool {
        self.patch
            .node(*node)
            .is_some_and(|node| has_controls(node.kind) && !node.collapsed)
    }

    fn show_body(
        &mut self,
        node: SnarlId,
        _inputs: &[InPin],
        _outputs: &[OutPin],
        ui: &mut Ui,
        scale: f32,
        snarl: &mut Snarl<NodeId>,
    ) {
        let id = snarl[node];
        let Some(patch_node) = self.patch.node(id) else {
            return;
        };
        let kind = patch_node.kind;
        ui.vertical(|ui| {
            match kind {
                ModuleKind::Keyboard => {
                    self.show_device(id, kind, ui, scale);
                    self.show_keys(id, ui, scale);
                }
                ModuleKind::Output => self.show_device(id, kind, ui, scale),
                ModuleKind::Recorder => self.show_recorder(id, ui, scale),
                ModuleKind::Sampler => self.show_sample(id, ui, scale),
                ModuleKind::PianoRoll => self.show_roll(id, ui, scale),
                ModuleKind::SubPatch => self.show_subpatch(id, ui, scale),
                ModuleKind::Scope => scope(ui, scale, self.scopes.get(&id).map(Vec::as_slice)),
                _ => {}
            }
            if kind == ModuleKind::Sequencer {
                self.show_params(id, kind, 0..SEQUENCER_FIRST_STEP_PARAM, ui, scale);
                self.show_steps(id, ui, scale);
                // Après les pas : l'accord joué sur chacun.
                let after_steps = SEQUENCER_FIRST_STEP_PARAM + 2 * SEQUENCER_STEPS;
                self.show_params(id, kind, after_steps..kind.params().len(), ui, scale);
            } else {
                self.show_params(id, kind, 0..kind.params().len(), ui, scale);
            }
            if !jacks_under_params(kind) {
                self.show_terminal(id, kind, ui, scale);
            }
        });
    }

    fn has_graph_menu(&mut self, _pos: Pos2, _snarl: &mut Snarl<NodeId>) -> bool {
        true
    }

    fn show_graph_menu(&mut self, pos: Pos2, ui: &mut Ui, _scale: f32, snarl: &mut Snarl<NodeId>) {
        ui.label("Ajouter un module");
        ui.separator();
        // Les frontières n'ont de sens que dans un sous-patch.
        let boundaries = [ModuleKind::SubInput, ModuleKind::SubOutput];
        let kinds = ModuleKind::ALL
            .into_iter()
            .chain([ModuleKind::SubPatch])
            .chain(boundaries.into_iter().filter(|_| self.inside));
        for kind in kinds {
            if ui.button(kind.label()).clicked() {
                let id = self.patch.add_node(kind, [pos.x, pos.y]);
                snarl.insert_node(pos, id);
                self.changes.push(Change::Structure);
                ui.close_menu();
            }
        }
        let modules = self.modules.list();
        if !modules.is_empty() {
            ui.separator();
            ui.label("Mes modules");
        }
        for name in modules {
            if ui.button(&name).clicked() {
                match self.modules.load(&name) {
                    Ok(inner) => {
                        let id = self.patch.add_subpatch(inner, Some(name), [pos.x, pos.y]);
                        snarl.insert_node(pos, id);
                        self.changes.push(Change::Structure);
                    }
                    Err(error) => *self.status = Some(format!("Module illisible : {error}.")),
                }
                ui.close_menu();
            }
        }
    }

    fn has_dropped_wire_menu(&mut self, _src_pins: AnyPins, _snarl: &mut Snarl<NodeId>) -> bool {
        // Sans ce menu, un câble lâché à côté d'une broche resterait collé
        // au pointeur jusqu'à un clic droit.
        true
    }

    fn show_dropped_wire_menu(
        &mut self,
        pos: Pos2,
        ui: &mut Ui,
        _scale: f32,
        src_pins: AnyPins,
        snarl: &mut Snarl<NodeId>,
    ) {
        ui.label("Brancher sur un nouveau module");
        ui.weak("Clic ailleurs : annuler le câble.");
        ui.separator();
        // Ce que le câble transporte, ou ce que l'entrée attend.
        let wanted = match src_pins {
            AnyPins::Out(pins) => pins
                .first()
                .and_then(|&pin| self.output_kind(snarl, pin))
                .map(DroppedWire::FromOutput),
            AnyPins::In(pins) => pins
                .first()
                .and_then(|&pin| self.input_kind(snarl, pin))
                .map(DroppedWire::FromInput),
        };
        let Some(wanted) = wanted else {
            return;
        };
        let inside = self.inside;
        let boundaries = [ModuleKind::SubInput, ModuleKind::SubOutput];
        let kinds = ModuleKind::ALL
            .into_iter()
            .chain([ModuleKind::SubPatch])
            .chain(boundaries.into_iter().filter(|_| inside))
            .filter(|kind| wanted.port_on(*kind).is_some());
        for kind in kinds {
            if ui.button(kind.label()).clicked() {
                let id = self.patch.add_node(kind, [pos.x, pos.y]);
                let node = snarl.insert_node(pos, id);
                self.changes.push(Change::Structure);
                let port = wanted.port_on(kind).unwrap_or(0);
                match src_pins {
                    AnyPins::Out(pins) => {
                        for &from in pins {
                            let to = InPinId { node, input: port };
                            self.connect(&snarl.out_pin(from), &snarl.in_pin(to), snarl);
                        }
                    }
                    AnyPins::In(pins) => {
                        for &to in pins {
                            let from = OutPinId { node, output: port };
                            self.connect(&snarl.out_pin(from), &snarl.in_pin(to), snarl);
                        }
                    }
                }
                ui.close_menu();
            }
        }
    }

    fn has_node_menu(&mut self, _node: &NodeId) -> bool {
        true
    }

    fn show_node_menu(
        &mut self,
        node: SnarlId,
        _inputs: &[InPin],
        _outputs: &[OutPin],
        ui: &mut Ui,
        _scale: f32,
        _snarl: &mut Snarl<NodeId>,
    ) {
        if ui.button("Supprimer").clicked() {
            *self.removal = Some(node);
            ui.close_menu();
        }
    }

    fn connect(&mut self, from: &OutPin, to: &InPin, snarl: &mut Snarl<NodeId>) {
        let (Some(output), Some(input)) = (
            self.output_ref(snarl, from.id),
            self.input_ref(snarl, to.id),
        ) else {
            return;
        };
        match self.patch.connect(output, input) {
            Ok(()) => {
                snarl.connect(from.id, to.id);
                self.changes.push(Change::Structure);
                *self.status = None;
            }
            Err(error) => *self.status = Some(format!("Connexion refusée : {error}.")),
        }
    }

    fn disconnect(&mut self, from: &OutPin, to: &InPin, snarl: &mut Snarl<NodeId>) {
        self.unplug(snarl, from.id, to.id);
        snarl.disconnect(from.id, to.id);
    }

    fn drop_outputs(&mut self, pin: &OutPin, snarl: &mut Snarl<NodeId>) {
        for &remote in &pin.remotes {
            self.unplug(snarl, pin.id, remote);
        }
        snarl.drop_outputs(pin.id);
    }

    fn drop_inputs(&mut self, pin: &InPin, snarl: &mut Snarl<NodeId>) {
        for &remote in &pin.remotes {
            self.unplug(snarl, remote, pin.id);
        }
        snarl.drop_inputs(pin.id);
    }
}
