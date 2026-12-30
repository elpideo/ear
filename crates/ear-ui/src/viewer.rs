//! Lien entre egui-snarl et le patch : chaque geste de l'éditeur est d'abord
//! appliqué au patch, qui peut le refuser.

use ear_patch::{
    Cable, KEYBOARD_OCTAVE_CENTER, LIBRARY_PREFIX, LinkKind, MACRO_COUNT, MIXER_SLOTS, MUTE_PORT,
    MacroTarget, ModuleCategory, ModuleKind, NodeId, PIANO_ROLL_BARS, Param, Patch, PortInfo,
    PortRef, SEQUENCER_FIRST_STEP_PARAM, SEQUENCER_STEPS, SignalKind, ValueKind, link_kind,
    read_program,
};
use egui::{Align, Color32, Layout, Painter, Pos2, Rect, Style, Ui, Vec2, pos2, vec2};
use egui_snarl::ui::{
    AnyPins, BackgroundPattern, PinInfo, PinWireInfo, SnarlPin, SnarlStyle, SnarlViewer, Viewport,
};
use egui_snarl::{InPin, InPinId, NodeId as SnarlId, OutPin, OutPinId, Snarl};

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::band;
use crate::keys::{keyboard, played_notes};
use crate::knob::{KNOB_DIAMETER, driven_text, format_value, knob, value_field};
use crate::roll::{HIGHEST_LOW, MIDDLE_C, octave_label, piano_roll};
use crate::scope::scope;
use crate::theme;
use crate::{
    Change, Devices, NodePresetStore, PresetStore, RecorderKey, RecorderRequest, RecorderStatus,
};
use ear_patch::Playhead;

/// Largeur de la colonne d'un réglage, avant mise à l'échelle.
const COLUMN_WIDTH: f32 = 62.0;
/// Largeur du champ de fichier de l'échantillonneur, avant mise à l'échelle.
const SAMPLE_FIELD_WIDTH: f32 = 200.0;
/// Positions du sélecteur du bandeau de départ.
const ON_DEMAND: band::Choice = (
    "À la demande",
    "Le module ne joue qu'à un départ : celui du bouton, de la frise ou de la Box. Il \
     joue une fois, et ne reprend que si le départ est encore donné à sa fin.",
);
const LOOPING: band::Choice = ("En boucle", "Arrivé à la fin, il reprend.");
const ONCE_WITH_SONG: band::Choice = (
    "Une fois",
    "Le son suit le morceau, à sa place, et ne reprend pas.",
);
const ONCE: band::Choice = ("Une fois", "Arrivé à la fin, il s'arrête.");
/// Écart à garder entre deux prises du bord gauche, avant mise à l'échelle.
const SIDE_GAP: f32 = 17.0;
/// Largeur de la colonne d'un pas de séquenceur, avant mise à l'échelle.
const STEP_WIDTH: f32 = 40.0;

/// Écart entre une broche et le nom de son port, avant mise à l'échelle.
const PIN_GAP: f32 = 6.0;
/// Écart entre le milieu de la colonne d'un pas de séquenceur et chacune de
/// ses deux prises, avant mise à l'échelle.
const STEP_JACK_OFFSET: f32 = 9.5;
/// Largeur de la place d'une entrée de contrôle d'un groupe, avant mise à
/// l'échelle, et nombre de ces entrées par rangée.
const GROUP_JACK_WIDTH: f32 = 30.0;
/// Hauteur gardée en bas du corps pour les prises posées sur le bord : la
/// moitié haute de leur broche y déborde.
const BORDER_SPOT: f32 = 8.0;

/// Couleur du son : l'encre claire. Celle du contrôle : un bleu pâle.
pub(crate) const AUDIO_COLOR: Color32 = crate::theme::INK;
pub(crate) const CONTROL_COLOR: Color32 = Color32::from_rgb(0x9C, 0xC4, 0xD8);
/// Épaisseur d'un câble de contrôle par rapport à celle d'un câble de son,
/// et longueur de ses tirets et de leurs écarts, avant mise à l'échelle.
const CONTROL_WIRE_WIDTH: f32 = 0.5;
const CONTROL_WIRE_DASH: (f32, f32) = (5.0, 4.0);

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

/// Nom d'un module qu'on n'a pas renommé : celui de son type, ou, pour un
/// instrument, celui de l'instrument choisi, et pour une bande son, celui
/// de son fichier, sans son extension.
pub(crate) fn default_title(node: &ear_patch::Node) -> String {
    if node.kind == ModuleKind::Instrument {
        let program = node.param("program").unwrap_or(0.0) as usize;
        if let Some(name) = ear_patch::INSTRUMENTS.get(program) {
            return (*name).to_owned();
        }
    }
    let file = match node.kind {
        ModuleKind::Image => node.image.as_deref(),
        kind => node.sample.as_deref().filter(|_| kind.plays_sound()),
    };
    let file = file.map(|f| f.strip_prefix(ear_patch::LIBRARY_PREFIX).unwrap_or(f));
    if let Some(name) = file.map(std::path::Path::new)
        && let Some(name) = name.file_stem().map(|name| name.to_string_lossy())
        && !name.trim().is_empty()
    {
        return name.trim().to_owned();
    }
    node.kind.label().to_owned()
}

/// Phrase qu'on écoute seule, à part du patch.
#[derive(Clone, Debug)]
pub(crate) struct Listened {
    pub node: NodeId,
    pub name: String,
    /// Ce qui la joue.
    pub sound: ear_patch::AuditionSound,
    /// Temps écoulés depuis son début ; `None` : pas encore lancée.
    pub playhead: Option<f64>,
    /// Ce n'est pas une phrase : le texte proposé à ce module (voir
    /// [`crate::propose`]).
    pub proposal: bool,
}

/// Menu des instruments de General MIDI, rangés par familles, sous le nom de
/// celui de rang `current`. Avec `sets`, les boîtes à rythmes du module
/// « Percussions » les suivent (voir [`ear_patch::PHRASE_SOUNDS`]). Renvoie
/// le rang du son choisi.
pub(crate) fn instrument_menu(
    ui: &mut Ui,
    current: usize,
    hint: &str,
    sets: bool,
) -> Option<usize> {
    let name = ear_patch::PHRASE_SOUNDS
        .get(current)
        .copied()
        .unwrap_or("?");
    let mut choice = None;
    ui.menu_button(format!("{name} ⏷"), |ui| {
        for (family, title) in ear_patch::INSTRUMENT_FAMILIES.iter().enumerate() {
            ui.menu_button(*title, |ui| {
                for (program, name) in ear_patch::instrument_family(family) {
                    if ui.selectable_label(program == current, name).clicked() {
                        choice = Some(program);
                        ui.close_menu();
                    }
                }
            });
        }
        if sets {
            ui.separator();
            let first = ear_patch::INSTRUMENTS.len();
            for (set, name) in ear_patch::PHRASE_SOUNDS.iter().enumerate().skip(first) {
                if ui.selectable_label(set == current, *name).clicked() {
                    choice = Some(set);
                    ui.close_menu();
                }
            }
        }
    })
    .response
    .on_hover_text(hint);
    choice.filter(|choice| *choice != current)
}

/// Indique si un module a des préréglages : des réglages ou un contenu à
/// garder. Un groupe s'enregistre plutôt dans « Mes modules ».
fn has_presets(kind: ModuleKind) -> bool {
    kind != ModuleKind::SubPatch
        && (!kind.params().is_empty()
            || kind.has_program()
            || matches!(
                kind,
                ModuleKind::PianoRoll
                    | ModuleKind::Sampler
                    | ModuleKind::Soundtrack
                    | ModuleKind::Sound
            ))
}

/// Indique si un module a quelque chose à afficher sous ses ports : des
/// réglages, ou son propre dessin.
pub(crate) fn has_controls(kind: ModuleKind) -> bool {
    !kind.params().is_empty()
        || matches!(
            kind,
            ModuleKind::SubPatch
                | ModuleKind::Meter
                | ModuleKind::Phrases
                | ModuleKind::Text
                | ModuleKind::Image
        )
}

/// Place d'une broche, notée par son dessin et lue à l'image suivante.
/// Partageable entre fils : l'éditeur d'un plugin doit pouvoir changer de
/// fil.
#[derive(Clone)]
pub(crate) struct Place(Arc<Mutex<Rect>>);

impl Default for Place {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(Rect::NOTHING)))
    }
}

impl Place {
    fn get(&self) -> Rect {
        self.0.lock().map_or(Rect::NOTHING, |rect| *rect)
    }

    fn set(&self, rect: Rect) {
        if let Ok(mut place) = self.0.lock() {
            *place = rect;
        }
    }
}

/// Place des prises de réglage, mesurée à chaque image.
///
/// egui-snarl range les entrées en colonne à gauche. Une prise de réglage
/// est une entrée comme les autres, mais sa broche est à cheval sur le bord
/// bas du module, sous son réglage : le corps note où, et la broche s'y met.
/// On voit ainsi le câble y arriver, sans qu'il passe sous le module. Le
/// corps est dessiné après les broches : la place vient de l'image
/// précédente, mesurée depuis un coin qui suit le module dans l'image en
/// cours.
#[derive(Default)]
pub(crate) struct Jacks {
    /// Coin du bloc des entrées de chaque module, dans l'image en cours.
    anchors: HashMap<NodeId, Pos2>,
    /// Abscisse du centre de chaque prise (module, rang du paramètre ; pour
    /// un groupe, rang de l'entrée), par rapport à ce coin, avant mise à
    /// l'échelle.
    spots: HashMap<(NodeId, usize), f32>,
    /// Bas du cadre de chaque module, par rapport à ce coin, avant mise à
    /// l'échelle, mesuré à l'image précédente : c'est l'ordonnée des prises.
    bottoms: HashMap<NodeId, f32>,
    /// Abscisse de la prise « Couper » de chaque module, sur le bord bas, à
    /// l'aplomb de son haut-parleur, mesurée comme celle des prises de
    /// réglage.
    mutes: HashMap<NodeId, f32>,
    /// Hauteur des prises posées sur le bord gauche (module, rang du
    /// réglage) : celles du bandeau de départ, mesurées comme les autres.
    sides: HashMap<(NodeId, usize), f32>,
    /// Bord gauche du cadre de chaque module, mesuré comme son bas.
    lefts: HashMap<NodeId, f32>,
    /// Place du haut-parleur de chaque module, notée au dernier dessin.
    #[cfg(test)]
    speakers: HashMap<NodeId, Rect>,
    /// De même pour son bouton de contournement, s'il en a un.
    #[cfg(test)]
    bypasses: HashMap<NodeId, Rect>,
    /// Place de chaque image dessinée.
    #[cfg(test)]
    pub pictures: HashMap<NodeId, Rect>,
    /// Place des broches qui ont une bulle d'aide (module, entrée ou non,
    /// rang), notée au dessin de l'image précédente.
    tips: HashMap<(NodeId, bool, usize), Place>,
    /// Cadre de chaque module dessiné dans cette image, du dessous vers le
    /// dessus.
    frames: Vec<(NodeId, Rect)>,
}

impl Jacks {
    /// Centre de la prise du réglage `param`, par rapport au coin du bloc
    /// des entrées, s'il a été mesuré.
    #[cfg(test)]
    pub fn spot(&self, node: NodeId, param: usize) -> Option<Vec2> {
        self.center(node, param)
    }

    /// Coin du bloc des entrées du module.
    #[cfg(test)]
    pub fn anchor(&self, node: NodeId) -> Option<Pos2> {
        self.anchors.get(&node).copied()
    }

    /// Oublie les cadres de l'image précédente.
    pub fn start_frame(&mut self) {
        self.frames.clear();
    }

    /// Module dessiné sous `pos` dans cette image, celui du dessus.
    pub fn node_at(&self, pos: Pos2) -> Option<NodeId> {
        let found = self
            .frames
            .iter()
            .rev()
            .find(|(_, rect)| rect.contains(pos));
        found.map(|(node, _)| *node)
    }

    /// Prise dessinée sous `pos` : son module, et son rang parmi les
    /// entrées (`input`) ou les sorties. Seuls les modules dessinés dans
    /// cette image comptent.
    pub fn pin_at(&self, pos: Pos2, input: bool) -> Option<(NodeId, usize)> {
        self.tips
            .iter()
            .filter(|((node, side, _), _)| {
                *side == input && self.frames.iter().any(|(drawn, _)| drawn == node)
            })
            .find(|(_, place)| place.get().contains(pos))
            .map(|((node, _, rank), _)| (*node, *rank))
    }

    fn center(&self, node: NodeId, rank: usize) -> Option<Vec2> {
        if let Some(&y) = self.sides.get(&(node, rank)) {
            return Some(vec2(*self.lefts.get(&node)?, y));
        }
        let x = self.spots.get(&(node, rank))?;
        Some(vec2(*x, *self.bottoms.get(&node)?))
    }

    /// Direction dans laquelle un câble quitte la prise d'un réglage.
    fn toward(&self, node: NodeId, rank: usize) -> Vec2 {
        match self.sides.contains_key(&(node, rank)) {
            true => vec2(-1.0, 0.0),
            false => vec2(0.0, 1.0),
        }
    }

    /// Centre de la prise « Couper » du module, à l'écran.
    fn mute_center(&self, node: NodeId, scale: f32) -> Option<Pos2> {
        let spot = vec2(*self.mutes.get(&node)?, *self.bottoms.get(&node)?);
        Some(*self.anchors.get(&node)? + spot * scale)
    }

    /// Place, à l'écran, d'une broche dessinée à l'image précédente.
    #[cfg(test)]
    pub fn pin(&self, node: NodeId, input: bool, rank: usize) -> Option<Rect> {
        self.tips.get(&(node, input, rank)).map(Place::get)
    }

    /// Place du bouton de contournement du module.
    #[cfg(test)]
    pub fn bypass(&self, node: NodeId) -> Option<Rect> {
        self.bypasses.get(&node).copied()
    }

    /// Place du haut-parleur du module, dans sa barre de titre.
    #[cfg(test)]
    pub fn speaker(&self, node: NodeId) -> Option<Rect> {
        self.speakers.get(&node).copied()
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
    /// Ce qui passe par la prise : sa forme le dit.
    value: ValueKind,
    /// Signal de contrôle : ses câbles sont fins, en tirets.
    control: bool,
    /// La sortie a saturé il y a peu : elle est rouge.
    clipping: bool,
    /// Prise qui coupe le module : un haut-parleur barré dans un carré.
    mute: bool,
    /// Prise montrée sur le groupe, vue de l'intérieur : un T pointe dans
    /// cette direction, hors du module.
    tee: Option<Vec2>,
    /// Direction dans laquelle les câbles quittent la broche, si ce n'est
    /// pas le côté du module : vers le bas pour une prise du bord bas.
    direction: Option<Vec2>,
    /// Plusieurs sources de notes arrivent ici : un anneau d'alerte de
    /// cette couleur entoure la broche.
    warning: Option<Color32>,
    /// Le dessin note ici où se trouve la broche, pour sa bulle d'aide.
    place: Option<Place>,
}

impl Jack {
    fn port(kind: SignalKind, level: Option<f32>, value: ValueKind) -> Self {
        Self {
            info: pin(kind, level),
            center: None,
            hidden: false,
            value,
            control: kind == SignalKind::Control,
            clipping: false,
            mute: false,
            tee: None,
            direction: None,
            warning: None,
            place: None,
        }
    }
}

/// Dessine un T qui part de la broche `rect` dans la direction `toward` :
/// la prise est reliée à l'extérieur du groupe, comme un symbole de masse.
fn draw_tee(painter: &Painter, rect: Rect, toward: Vec2, color: Color32, scale: f32) {
    let r = rect.width() * 0.5;
    let start = rect.center() + toward * r;
    let end = start + toward * 9.0 * scale;
    let across = vec2(-toward.y, toward.x);
    let stroke = egui::Stroke::new(2.0 * scale.max(0.5), color);
    painter.line_segment([start, end], stroke);
    painter.line_segment(
        [end - across * 7.0 * scale, end + across * 7.0 * scale],
        stroke,
    );
    let short = end + toward * 4.0 * scale;
    painter.line_segment(
        [short - across * 3.5 * scale, short + across * 3.5 * scale],
        stroke,
    );
}

/// Couleur d'une sortie qui vient de saturer.
pub(crate) const CLIP_COLOR: Color32 = Color32::from_rgb(0xE5, 0x3E, 0x3E);

/// Dessine une broche dans `rect`. Sa forme dit ce qui y passe : rond pour
/// une valeur continue, hexagone pour une valeur entière ou un choix, carré
/// pour oui ou non, triangle pour une impulsion. `halo` l'entoure d'un
/// liseré, hors de `rect` : la broche garde toute sa taille.
pub(crate) fn draw_shape(
    painter: &Painter,
    rect: Rect,
    value: ValueKind,
    fill: Color32,
    halo: egui::Stroke,
) {
    let center = rect.center();
    let r = rect.width().min(rect.height()) * 0.5;
    // Polygone régulier, une pointe vers la droite. Les rayons donnent à
    // toutes les formes à peu près la même surface.
    let polygon = |sides: usize, radius: f32, turn: f32, fill: Color32| {
        let points = (0..sides).map(|i| {
            let angle = std::f32::consts::TAU * (i as f32 / sides as f32 + turn);
            center + radius * vec2(angle.cos(), angle.sin())
        });
        egui::Shape::convex_polygon(points.collect(), fill, egui::Stroke::NONE)
    };
    let shape = |grown: f32, fill: Color32| match value {
        ValueKind::Continuous => egui::Shape::circle_filled(center, r + grown, fill),
        ValueKind::Discrete => polygon(6, r * 1.15 + grown, 0.0, fill),
        ValueKind::Binary => polygon(4, r * 1.25 + grown * 1.4, 0.125, fill),
        ValueKind::Pulse => polygon(3, r * 1.35 + grown * 2.0, 0.0, fill),
    };
    // Le liseré d'abord, plus large que la forme qui le recouvre.
    if halo.width > 0.0 {
        painter.add(shape(halo.width, halo.color));
    }
    painter.add(shape(0.0, fill));
}

/// Dessine deux prises reliées par un trait : le son passe tout droit, sans
/// être traité.
fn draw_bypass(painter: &Painter, rect: Rect, ink: Color32) {
    let center = rect.center();
    let r = rect.height() * 0.5;
    let (dot, reach) = (r * 0.28, r * 0.75);
    let line = egui::Stroke::new((r * 0.16).max(1.0), ink);
    for side in [-1.0, 1.0] {
        painter.circle_stroke(center + vec2(side * reach, 0.0), dot, line);
    }
    let end = vec2(reach - dot, 0.0);
    painter.line_segment([center - end, center + end], line);
}

/// Bouton de la barre d'un module, posé à `place` : indique s'il vient
/// d'être cliqué. Son dessin se fait par-dessus.
fn bar_button(ui: &Ui, key: (&str, u64), place: Rect, hint: &str) -> bool {
    let response = ui
        .interact(place, ui.id().with(key), egui::Sense::click())
        .on_hover_text(hint);
    let visuals = ui.style().interact(&response);
    ui.painter()
        .rect_filled(place, visuals.corner_radius, visuals.weak_bg_fill);
    response.clicked()
}

/// Opacité du contenu d'un module coupé ou contourné.
const OFF_OPACITY: f32 = 0.35;

/// Dessine un haut-parleur dans `rect` : une onde quand le module est
/// calculé, une barre en travers quand il est coupé.
fn draw_speaker(painter: &Painter, rect: Rect, muted: bool, ink: Color32) {
    let center = rect.center();
    let r = rect.width().min(rect.height()) * 0.5;
    let at = |x: f32, y: f32| pos2(center.x + x * r, center.y + y * r);
    // Le corps et le pavillon.
    painter.add(egui::Shape::convex_polygon(
        vec![
            at(-0.65, -0.25),
            at(-0.35, -0.25),
            at(0.05, -0.6),
            at(0.05, 0.6),
            at(-0.35, 0.25),
            at(-0.65, 0.25),
        ],
        ink,
        egui::Stroke::NONE,
    ));
    let line = egui::Stroke::new((r * 0.16).max(1.0), ink);
    if muted {
        painter.line_segment([at(-0.75, -0.75), at(0.75, 0.75)], line);
    } else {
        let arc: Vec<Pos2> = (0..=8)
            .map(|i| {
                let angle = -0.9 + 1.8 * i as f32 / 8.0;
                at(0.2 + 0.45 * angle.cos(), 0.6 * angle.sin())
            })
            .collect();
        painter.add(egui::Shape::line(arc, line));
    }
}

/// Côté de la prise « Couper », par rapport au diamètre des autres : il faut
/// y reconnaître le haut-parleur.
const MUTE_JACK_SIZE: f32 = 1.6;

/// Dessine la prise « Couper » : un carré à la couleur de son signal, et
/// dedans un haut-parleur rouge, barré.
fn draw_mute_jack(painter: &Painter, rect: Rect, color: Color32, scale: f32) {
    painter.rect(
        rect,
        2.0 * scale,
        crate::theme::BACKGROUND,
        egui::Stroke::new(1.5 * scale, color),
        egui::StrokeKind::Inside,
    );
    draw_speaker(painter, rect.shrink(1.5 * scale), true, CLIP_COLOR);
}

impl SnarlPin for Jack {
    fn pin_rect(&self, x: f32, y0: f32, y1: f32, size: f32) -> Rect {
        let size = match (self.hidden, self.mute) {
            (true, _) => 0.0,
            (false, true) => size * MUTE_JACK_SIZE,
            (false, false) => size,
        };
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
        if let Some(place) = &self.place {
            place.set(if self.hidden { Rect::NOTHING } else { rect });
        }
        let color = self.info.fill.unwrap_or(AUDIO_COLOR);
        if let (Some(toward), false) = (self.tee, self.hidden) {
            draw_tee(painter, rect, toward, color, scale);
        }
        if let (Some(warning), false) = (self.warning, self.hidden) {
            let radius = rect.width() * 0.5 + 3.0 * scale;
            painter.circle_stroke(
                rect.center(),
                radius,
                egui::Stroke::new(2.0 * scale, warning),
            );
        }
        // Le cercle d'egui-snarl n'est pas dessiné : il ne sert qu'à donner
        // l'allure du câble.
        let unseen = painter.with_clip_rect(Rect::NOTHING);
        let stroke = self.info.get_stroke(snarl_style, style, scale);
        let mut wire = self.info.draw(scale, snarl_style, style, rect, &unseen);
        if !self.hidden {
            let fill = if self.clipping { CLIP_COLOR } else { color };
            if self.mute {
                draw_mute_jack(painter, rect, fill, scale);
            } else {
                draw_shape(painter, rect, self.value, fill, stroke);
            }
        }
        wire.direction = self.direction;
        if self.control {
            wire.width = CONTROL_WIRE_WIDTH;
            wire.dash = Some(CONTROL_WIRE_DASH);
        }
        wire
    }
}

/// Nom court d'un port : pour un port de groupe, « Filtre · Entrée »
/// devient « Entrée » ; le nom complet est dans sa bulle d'aide.
fn short_label(label: &str) -> &str {
    label.rsplit(" · ").next().unwrap_or(label)
}

/// Nom d'un port, écarté de sa broche posée sur le bord du module.
fn port_label(ui: &mut Ui, label: &str, scale: f32) {
    ui.add_space(PIN_GAP * scale);
    ui.label(label);
}

/// Reconstruit la vue à partir du patch.
///
/// egui-snarl retient la sélection par rang de nœud, dans la mémoire d'egui,
/// et n'offre aucun moyen de la vider : `selected` donne les rangs
/// sélectionnés dans la vue que celle-ci remplace. Aucun module ne reçoit
/// un de ces rangs, sans quoi il hériterait de la sélection d'un autre ;
/// laissés libres, egui-snarl les oublie au dessin suivant. Une vue rebâtie
/// repart donc sans sélection.
pub(crate) fn build_snarl(patch: &Patch, selected: &[SnarlId]) -> Snarl<NodeId> {
    let mut snarl = Snarl::new();
    let mut ids: Vec<(NodeId, SnarlId)> = Vec::with_capacity(patch.nodes().len());
    // Un nœud tombé sur un rang à éviter y reste le temps de placer les
    // autres, pour que ce rang ne soit pas redonné, puis il est retiré.
    let mut fillers = Vec::new();
    for node in patch.nodes() {
        let position = Pos2::new(node.position[0], node.position[1]);
        let id = loop {
            let id = snarl.insert_node(position, node.id);
            if !selected.contains(&id) {
                break id;
            }
            fillers.push(id);
        };
        ids.push((node.id, id));
    }
    for filler in fillers {
        snarl.remove_node(filler);
    }
    let find = |id: NodeId| ids.iter().find(|(n, _)| *n == id).map(|&(_, s)| s);
    for cable in patch.cables() {
        let (Some(from), Some(to)) = (patch.node(cable.from.node), patch.node(cable.to.node))
        else {
            continue;
        };
        if let (Some(from_id), Some(to_id), Some(output), Some(input)) = (
            find(from.id),
            find(to.id),
            from.output_index(&cable.from.port),
            to.input_index(&cable.to.port),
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

/// Recherche tapée dans le menu d'un câble lâché dans le vide.
#[derive(Clone, Default)]
pub(crate) struct WireSearch {
    pub text: String,
    /// Dernière passe d'egui où le menu a été montré : une recherche plus
    /// vieille est celle d'un menu refermé.
    pub pass: u64,
}

impl WireSearch {
    /// Où egui la garde d'une image à l'autre.
    pub(crate) fn id() -> egui::Id {
        egui::Id::new("ear-wire-search")
    }

    /// La recherche du menu ouvert, s'il a été montré à l'image précédente.
    pub(crate) fn current(ctx: &egui::Context) -> Option<Self> {
        let search: Self = ctx.data(|d| d.get_temp(Self::id()))?;
        (search.pass + 2 >= ctx.cumulative_pass_nr()).then_some(search)
    }

    pub(crate) fn store(self, ctx: &egui::Context) {
        ctx.data_mut(|d| d.insert_temp(Self::id(), self));
    }
}

/// Texte en minuscules et sans accents, pour chercher sans s'en soucier.
pub(crate) fn folded(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|c| match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            other => other,
        })
        .collect()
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

    /// Ce câble peut se brancher sur la broche `port` d'un module `kind`.
    pub(crate) fn accepts(self, kind: ModuleKind, port: usize) -> bool {
        match self {
            Self::FromOutput(signal) => kind
                .inputs()
                .get(port)
                .is_some_and(|port| signal.can_feed(port.kind)),
            Self::FromInput(signal) => kind
                .outputs()
                .get(port)
                .is_some_and(|port| port.kind.can_feed(signal)),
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
    /// Notes que les voix du moteur jouent, un bit par note MIDI.
    pub sounding_notes: u128,
    /// Forme du morceau : son texte, et ses sections déroulées.
    pub form: (&'a str, &'a ear_patch::Form),
    /// Motifs déjà déroulés sur la forme.
    pub patterns: &'a mut crate::timeline::PatternCache,
    /// Programme de tempo en cours : tempo joué et segment joué.
    pub program_reading: Option<(f64, usize)>,
    /// Position de lecture de chaque motif, en temps depuis le début de sa
    /// boucle.
    pub pattern_positions: &'a HashMap<NodeId, f64>,
    /// Segment joué de chaque courbe.
    pub curve_segments: &'a HashMap<NodeId, usize>,
    /// Où en est chaque module qui attend un départ ou tourne en boucle.
    pub playheads: &'a HashMap<NodeId, Playhead>,
    /// Valeur que reçoit chaque réglage piloté par un câble : (module, rang
    /// du réglage).
    pub driven_params: &'a HashMap<(NodeId, usize), f32>,
    /// Modules et groupes que leur prise « Couper » coupe en ce moment.
    pub shut: &'a std::collections::HashSet<NodeId>,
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
    /// Fichiers des bandes son déjà lus.
    pub sounds: &'a crate::sound::Sounds,
    /// Écoute ou édition d'une bande son, à faire une fois le dessin
    /// terminé.
    pub sound_action: &'a mut Option<SoundAction>,
    /// Bande son dont on écoute la partie réglée, à ce niveau.
    pub sound_played: Option<NodeId>,
    /// Durée d'une mesure, en secondes, au tempo du morceau.
    pub bar_seconds: f64,
    /// L'hôte sait jouer une écoute à part.
    pub audition_available: bool,
    /// Modules réutilisables enregistrés.
    pub modules: &'a PresetStore,
    /// Préréglages de modules, un dossier par type de module.
    pub node_presets: &'a NodePresetStore,
    /// Niveau de chaque sortie : (module, rang de sortie).
    pub levels: &'a HashMap<(NodeId, usize), f32>,
    /// Sorties qui ont saturé il y a peu.
    pub clipping: &'a std::collections::HashSet<(NodeId, usize)>,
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
    /// Prise au clavier en cours : son module, et si elle attend la
    /// lecture.
    pub take: Option<(NodeId, bool)>,
    /// Dernière prise de chaque module « Clavier » : le texte du motif.
    pub takes: &'a [(NodeId, String)],
    /// Note qu'entend chaque transcripteur.
    pub heard: &'a HashMap<NodeId, u8>,
    /// Écoute d'une phrase seule : `None` quand l'hôte ne sait pas la
    /// jouer ; sinon, la phrase écoutée à ce niveau.
    pub listen: Option<Option<Listened>>,
    /// Phrase dont l'écoute est à lancer ou à arrêter : son module, son nom.
    pub listen_request: &'a mut Option<(NodeId, String)>,
    /// Texte proposé à un module, à faire entendre ; `None` : à faire taire.
    pub proposal_request: &'a mut Option<(NodeId, Option<crate::propose::Heard>)>,
    /// Module dont le panneau « Proposer » est ouvert dans cette image.
    pub proposal_open: &'a mut Option<NodeId>,
    /// Modules copiés (voir [`Patch::to_clip`]), s'il y en a.
    pub pictures: &'a mut crate::picture::Pictures,
    /// Dossiers dont partent les liens de fichiers.
    pub links: &'a ear_patch::Links,
    pub clipboard: &'a mut Option<String>,
    /// Geste sur une prise, à faire une fois le dessin terminé.
    pub key_action: &'a mut Option<KeyAction>,
    /// Place des prises de réglage.
    pub jacks: &'a mut Jacks,
    pub notes: &'a mut crate::dock::Dock,
    /// Modules sélectionnés dans le niveau affiché.
    pub selected: &'a [NodeId],
    /// Prise dont le menu (clic droit) est à ouvrir.
    pub pin_menu: &'a mut Option<PinMenu>,
    /// Câble lâché sur un groupe, dans cette image.
    pub wire_into: &'a mut Option<WireInto>,
    /// Ruban de chaque module du niveau affiché (voir [`crate::ribbon`]).
    pub ribbons: &'a HashMap<NodeId, Color32>,
    /// Ce que montre chaque mixeur dessiné dans cette image.
    pub mixers: HashMap<NodeId, MixerView>,
    /// Place gardée aux panneaux, entre le fond et les modules : de quoi
    /// la peindre, et l'échelle de la vue (voir [`Viewer::draw_panels`]).
    pub panel_slot: Option<(Painter, egui::layers::ShapeIdx, f32)>,
    /// Modules à encadrer d'un nouveau panneau, dont le nom reste à donner.
    pub new_panel: &'a mut Option<Vec<NodeId>>,
    /// Avec le nœud à supprimer partent les modules sélectionnés avec lui.
    pub remove_selection: bool,
}

/// Part de la largeur d'un panneau que prend son nom écrit sur son fond.
const PANEL_MARK_WIDTH: f32 = 2.0 / 3.0;
/// Corps dans lequel ce nom est composé, avant d'être mis à la taille du
/// panneau : les lettres ne sont dessinées qu'une fois, quelle que soit
/// cette taille.
const PANEL_MARK_FONT: f32 = 64.0;

/// Marge d'un panneau autour de ses modules, et place de son nom au-dessus,
/// avant mise à l'échelle.
const PANEL_MARGIN: f32 = 18.0;
const PANEL_HEAD: f32 = 12.0;

/// Ce qu'un mixeur montre de ses entrées, et le nom de chacune : celui du
/// module branché dessus, ou son numéro.
pub(crate) struct MixerView {
    face: ear_patch::MixerFace,
    names: Vec<String>,
}

/// Longueur au-delà de laquelle le nom d'une entrée de mixeur est coupé.
const MIXER_NAME: usize = 18;

/// Nom d'une entrée de mixeur, coupé s'il est trop long pour sa prise.
fn clipped(name: &str) -> String {
    if name.chars().count() <= MIXER_NAME {
        return name.to_owned();
    }
    let kept: String = name.chars().take(MIXER_NAME - 1).collect();
    format!("{}…", kept.trim_end())
}

/// Geste fait sur une bande son.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SoundAction {
    /// Écouter la partie réglée, ou arrêter.
    Play(NodeId),
    /// Ouvrir la fenêtre d'édition.
    Edit(NodeId),
    /// Faire entendre au piano la note sur laquelle le son est calé.
    Note(NodeId, u8),
}

/// Menu ouvert d'un clic droit sur une prise.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PinMenu {
    pub port: PortRef,
    pub input: bool,
    /// Coin du menu, fixé à l'ouverture.
    pub pos: Option<Pos2>,
    /// Le menu vient de s'ouvrir : le clic qui l'a ouvert ne le referme pas.
    pub fresh: bool,
}

/// Câble lâché sur un groupe : il se branchera sur une prise à choisir
/// dedans.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WireInto {
    /// Groupe sur lequel le câble est lâché.
    pub group: NodeId,
    /// Prises d'où il part, dans le niveau affiché.
    pub sources: Vec<PortRef>,
    /// Ces prises sont des sorties : le câble cherche une entrée.
    pub output: bool,
    /// Ce qu'il transporte, ou ce que ses entrées attendent.
    pub kind: SignalKind,
}

/// Action demandée sur un groupe depuis son corps ou un menu.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum GroupAction {
    /// Regrouper ces modules.
    Group(Vec<NodeId>),
    /// Remettre ses modules à plat.
    Ungroup(NodeId),
    /// Écrire son contenu dans un fichier.
    Export(NodeId),
    /// Coller les modules copiés à cet endroit du plan de travail.
    Paste([f32; 2]),
}

/// Geste sur la prise au clavier.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum KeyAction {
    /// Lancer une prise depuis ce clavier.
    Record(NodeId),
    /// Arrêter la prise en cours.
    Stop,
    /// Copier la dernière prise de ce clavier dans le presse-papier.
    Copy(NodeId),
    /// En faire un module « Motif ».
    Pattern(NodeId),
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
    /// Câbles qui suivent celui de `from` vers `to` : de la hauteur d'un
    /// clavier, d'un motif, d'un séquenceur, d'un piano roll ou d'un
    /// transcripteur vers la
    /// hauteur d'un module qui a aussi les entrées « Gate » et « Vélocité »,
    /// ces deux-là. Chacun avec le rang de sa sortie et de son entrée.
    fn note_cables(&self, from: &PortRef, to: &PortRef) -> Vec<(PortRef, PortRef, usize, usize)> {
        let (Some(source), Some(target)) = (self.patch.node(from.node), self.patch.node(to.node))
        else {
            return Vec::new();
        };
        let plays = matches!(
            source.kind,
            ModuleKind::Keyboard
                | ModuleKind::Pattern
                | ModuleKind::Sequencer
                | ModuleKind::PianoRoll
                | ModuleKind::Transcriber
        );
        if !plays || from.port != "pitch" || to.port != "pitch" {
            return Vec::new();
        }
        let ranks: Vec<(&str, usize, usize)> = ["gate", "velocity"]
            .into_iter()
            .filter_map(|port| Some((port, source.output_index(port)?, target.input_index(port)?)))
            .collect();
        // Les trois entrées, ou rien.
        if ranks.len() < 2 {
            return Vec::new();
        }
        ranks
            .into_iter()
            .map(|(port, out_rank, in_rank)| {
                let source = PortRef::new(from.node, port);
                (source, PortRef::new(to.node, port), out_rank, in_rank)
            })
            .collect()
    }

    /// Dessine les panneaux du niveau, derrière les modules : chacun
    /// entoure ses modules là où cette image vient de les poser, et porte
    /// son nom à gauche de son bord haut. Les plus grands d'abord, pour
    /// qu'un panneau pris dans un autre reste lisible.
    pub fn draw_panels(&mut self) {
        let Some((painter, slot, scale)) = self.panel_slot.take() else {
            return;
        };
        let mut panels: Vec<(Rect, &str)> = self
            .patch
            .panels()
            .iter()
            .filter_map(|panel| {
                let frames = self.jacks.frames.iter();
                let around = frames
                    .filter(|(node, _)| panel.nodes.contains(node))
                    .map(|(_, frame)| *frame)
                    .reduce(Rect::union)?;
                let mut rect = around.expand(PANEL_MARGIN * scale);
                rect.min.y -= PANEL_HEAD * scale;
                Some((rect, panel.name.as_str()))
            })
            .collect();
        panels.sort_by(|a, b| b.0.area().total_cmp(&a.0.area()));
        let radius = 6.0 * scale;
        let ink = crate::theme::PANEL_INK;
        let mut shapes = Vec::new();
        for (rect, name) in panels {
            shapes.push(egui::Shape::rect_filled(
                rect,
                radius,
                crate::theme::PANEL_FILL,
            ));
            shapes.push(egui::Shape::rect_stroke(
                rect,
                radius,
                egui::Stroke::new(1.0, ink),
                egui::StrokeKind::Inside,
            ));
            // Le nom en grand sur le fond, au milieu : les deux tiers de la
            // largeur, sans dépasser la hauteur.
            let font = egui::FontId::proportional(PANEL_MARK_FONT);
            let mark = painter.layout_no_wrap(name.to_owned(), font, crate::theme::PANEL_MARK);
            let size = mark.size();
            if size.x > 0.0 && size.y > 0.0 {
                let fit = (rect.width() * PANEL_MARK_WIDTH / size.x).min(rect.height() / size.y);
                let corner = rect.center() - size * fit * 0.5;
                let mut shape = egui::Shape::galley(Pos2::ZERO, mark, crate::theme::PANEL_MARK);
                shape.transform(egui::emath::TSTransform::new(corner.to_vec2(), fit));
                shapes.push(shape);
            }
            // Le nom coupe le bord haut, à gauche.
            let font = egui::FontId::proportional(13.0 * scale);
            let galley = painter.layout_no_wrap(name.to_owned(), font, ink);
            let at = pos2(
                rect.left() + 14.0 * scale,
                rect.top() - galley.size().y * 0.5,
            );
            let behind = Rect::from_min_size(at, galley.size()).expand2(vec2(5.0 * scale, 0.0));
            shapes.push(egui::Shape::rect_filled(
                behind,
                0.0,
                crate::theme::BACKGROUND,
            ));
            shapes.push(egui::Shape::galley(at, galley, ink));
        }
        painter.set(slot, egui::Shape::Vec(shapes));
    }

    /// Dans le menu d'un module : encadrer `ids` d'un nouveau panneau, les
    /// placer dans un panneau qui existe, les sortir de leurs panneaux, et
    /// renommer ceux du module `id`.
    fn show_panel_menu(&mut self, id: NodeId, ids: &[NodeId], ui: &mut Ui) {
        if ui
            .button("Nouveau panneau")
            .on_hover_text("Un cadre nommé autour de ces modules, pour s'y retrouver.")
            .clicked()
        {
            *self.new_panel = Some(ids.to_vec());
            ui.close_menu();
        }
        let names: Vec<String> = self.patch.panels().iter().map(|p| p.name.clone()).collect();
        if !names.is_empty() {
            let mut chosen = None;
            ui.menu_button("Placer dans un panneau", |ui| {
                for (panel, name) in names.iter().enumerate() {
                    if ui.button(name).clicked() {
                        chosen = Some(panel);
                    }
                }
            });
            if let Some(panel) = chosen {
                self.patch.add_to_panel(panel, ids);
                ui.close_menu();
            }
        }
        let framed = |panel: &ear_patch::Panel| panel.nodes.iter().any(|node| ids.contains(node));
        if self.patch.panels().iter().any(framed) && ui.button("Sortir des panneaux").clicked() {
            self.patch.leave_panels(ids);
            ui.close_menu();
        }
        // Le nom de chaque panneau du module se change ici. Les panneaux
        // sont relus : un choix fait plus haut a pu en ajouter ou en vider.
        for panel in 0..self.patch.panels().len() {
            let framed = &self.patch.panels()[panel];
            if !framed.nodes.contains(&id) {
                continue;
            }
            let mut text = framed.name.clone();
            ui.horizontal(|ui| {
                ui.weak("Panneau");
                let field = egui::TextEdit::singleline(&mut text).desired_width(110.0);
                if ui.add(field).changed() {
                    self.patch.rename_panel(panel, &text);
                }
            });
        }
    }

    /// Ce que montre le mixeur `id` ; `None` pour un autre module.
    fn mixer(&mut self, id: NodeId) -> Option<&MixerView> {
        if !self.mixers.contains_key(&id) {
            let face = self.patch.mixer_face(id)?;
            let name = |slot: usize| {
                let plugged = self.patch.mixer_input_name(id, slot);
                plugged.unwrap_or_else(|| format!("Entrée {}", slot + 1))
            };
            let names = (0..face.jacks).map(name).collect();
            self.mixers.insert(id, MixerView { face, names });
        }
        self.mixers.get(&id)
    }

    /// Nom de l'entrée `slot` du mixeur `id`, si elle est montrée.
    fn mixer_name(&mut self, id: NodeId, slot: usize) -> Option<String> {
        self.mixer(id)?.names.get(slot).cloned()
    }

    /// Ruban du module : la couleur de la piste dont il descend, ou l'encre
    /// claire.
    fn ribbon(&self, id: NodeId) -> Color32 {
        let found = self.ribbons.get(&id).copied();
        found.unwrap_or(crate::theme::INK)
    }

    /// Cadre d'un module, au contour de son ruban.
    fn ribbon_frame(&self, frame: egui::Frame, id: NodeId) -> egui::Frame {
        let stroke = egui::Stroke::new(frame.stroke.width * 1.5, self.ribbon(id));
        self.off_frame(frame.stroke(stroke), id)
    }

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
        let port = self.patch.node(node)?.output(pin.output)?;
        Some(PortRef::new(node, &port.id))
    }

    fn output_kind(&self, snarl: &Snarl<NodeId>, pin: OutPinId) -> Option<SignalKind> {
        let node = *snarl.get_node(pin.node)?;
        self.patch.node(node)?.output_kind(pin.output)
    }

    fn input_kind(&self, snarl: &Snarl<NodeId>, pin: InPinId) -> Option<SignalKind> {
        let node = *snarl.get_node(pin.node)?;
        self.patch.node(node)?.input_kind(pin.input)
    }

    fn input_ref(&self, snarl: &Snarl<NodeId>, pin: InPinId) -> Option<PortRef> {
        let node = *snarl.get_node(pin.node)?;
        let port = self.patch.node(node)?.input(pin.input)?;
        Some(PortRef::new(node, &port.id))
    }

    /// Bulle d'aide d'une broche, quand le pointeur survole la place notée
    /// à l'image précédente. Renvoie de quoi noter la place de cette image.
    fn pin_tip(
        &mut self,
        key: (NodeId, bool, usize),
        tip: Option<String>,
        ui: &Ui,
    ) -> Option<Place> {
        let place = self.jacks.tips.entry(key).or_default().clone();
        let rect = place.get();
        let hovered = ui.input(|i| i.pointer.hover_pos().is_some_and(|p| rect.contains(p)));
        if let Some(tip) = tip.filter(|_| hovered) {
            let id = egui::Id::new(("ear-pin-tip", key.0.0, key.1, key.2));
            egui::show_tooltip_at_pointer(ui.ctx(), ui.layer_id(), id, |ui| {
                ui.label(tip);
            });
        }
        Some(place)
    }

    /// Bulle d'aide d'une prise, et si elle est montrée sur le groupe. Vue
    /// du dehors, une prise de groupe porte le nom du module intérieur et
    /// celui de sa prise ; vue du dedans, une prise montrée sur le groupe
    /// porte un T.
    fn pin_text(&self, id: NodeId, input: bool, port: &PortInfo) -> (Option<String>, bool) {
        let group = self.kind(id) == Some(ModuleKind::SubPatch);
        let exposed = self
            .patch
            .connector_of(&PortRef::new(id, &port.id), input)
            .map(|c| c.id.clone());
        let tip = match (group, &exposed) {
            (true, None) if port.id == MUTE_PORT => Some(
                "Couper : à 1, le groupe est coupé, comme par son haut-parleur ; à 0, il est \
                 rétabli."
                    .to_owned(),
            ),
            (true, Some(connector)) => Some(format!(
                "{}\nMontrée aussi sur le groupe qui contient celui-ci ({connector}).",
                port.label
            )),
            (true, None) => Some(port.label.clone()),
            (false, Some(connector)) => Some(format!(
                "{} : connecteur « {connector} » du groupe.\nClic droit : le retirer.",
                port.label
            )),
            (false, None) if port.id == MUTE_PORT => Some(
                "Couper : à 1, le module est coupé, comme par son haut-parleur ; à 0, il est \
                 rétabli."
                    .to_owned(),
            ),
            (false, None) => (port.kind == SignalKind::Control)
                .then(|| format!("{} : {}", port.label, port.value.label())),
        };
        (tip, exposed.is_some())
    }

    /// Avertissement d'une entrée où arrivent les hauteurs de plusieurs
    /// sources de notes : elles s'additionnent.
    fn pitch_warning(&self, id: NodeId, port: &str) -> Option<String> {
        let sources = self.patch.pitch_sources(&PortRef::new(id, port));
        if sources.len() < 2 {
            return None;
        }
        let names: Vec<String> = sources
            .iter()
            .filter_map(|source| self.patch.node(*source))
            .map(|node| format!("« {} »", node.title()))
            .collect();
        Some(format!(
            "⚠ Les hauteurs de {} s'additionnent : chaque note de l'un transpose \
             l'autre, et même relâchée, la dernière note garde son décalage. Pour les jouer \
             séparément, donnez à chacun son oscillateur et son enveloppe, réunis par un \
             mélangeur.",
            names.join(" et ")
        ))
    }

    /// Pose la bulle d'aide et le T d'une prise (voir [`Viewer::pin_text`]).
    #[allow(clippy::too_many_arguments)]
    fn decorate(
        &mut self,
        jack: &mut Jack,
        id: NodeId,
        input: bool,
        index: usize,
        port: &PortInfo,
        toward: Vec2,
        ui: &Ui,
    ) {
        let (mut tip, exposed) = self.pin_text(id, input, port);
        if exposed {
            jack.tee = Some(toward);
        }
        if input && let Some(warning) = self.pitch_warning(id, &port.id) {
            jack.warning = Some(ui.visuals().warn_fg_color);
            tip = Some(match tip {
                Some(tip) => format!("{tip}\n\n{warning}"),
                None => format!("{}\n\n{warning}", port.label),
            });
        }
        jack.place = self.pin_tip((id, input, index), tip, ui);
    }

    /// Retient que la prise `rank` (réglage, ou entrée d'un groupe) se pose
    /// sur le bord bas du module, à l'abscisse `x` de l'écran.
    fn border_jack(&mut self, id: NodeId, rank: usize, x: f32, scale: f32) {
        if let Some(anchor) = self.jacks.anchors.get(&id) {
            self.jacks.spots.insert((id, rank), (x - anchor.x) / scale);
        }
    }

    /// Pose la prise du réglage `rank` sur le bord gauche, à la hauteur `y`,
    /// ou juste dessous si une entrée nommée l'occupe déjà.
    fn side_jack(&mut self, id: NodeId, rank: usize, y: f32, scale: f32) {
        let Some(anchor) = self.jacks.anchors.get(&id).copied() else {
            return;
        };
        let Some(ports) = self.kind(id).map(|kind| kind.inputs().len()) else {
            return;
        };
        let gap = SIDE_GAP * scale;
        let mut taken: Vec<f32> = (0..ports)
            .filter_map(|input| self.jacks.tips.get(&(id, true, input)))
            .map(|place| place.get().center().y)
            .filter(|y| y.is_finite())
            .collect();
        let sides = self.jacks.sides.iter();
        taken.extend(
            sides
                .filter(|((node, other), _)| *node == id && *other != rank)
                .map(|(_, other)| anchor.y + other * scale),
        );
        taken.sort_by(f32::total_cmp);
        let mut center = y;
        for other in taken {
            if (other - center).abs() < gap {
                center = other + gap;
            }
        }
        self.jacks
            .sides
            .insert((id, rank), (center - anchor.y) / scale);
    }

    /// Boutons à droite de la barre d'un module : le contourner, s'il a une
    /// entrée et une sortie audio, et le couper.
    fn show_switches(&mut self, id: NodeId, ui: &mut Ui, scale: f32) {
        let Some(node) = self.patch.node(id) else {
            return;
        };
        let (muted, bypassed) = (node.muted, node.bypassed);
        let shut = self.shut.contains(&id);
        let bypass = bypassed || !node.bypass_routes().is_empty();
        // La place est prise à la suite des boutons, pour que la barre ne
        // soit jamais trop étroite, mais le dessin va au bord droit.
        let height = ui.min_rect().height();
        let size = vec2(height * 1.5, height);
        let step = size.x + ui.spacing().item_spacing.x;
        let width = if bypass { size.x + step } else { size.x };
        let (kept, _) = ui.allocate_exact_size(vec2(width, height), egui::Sense::hover());
        let right = ui.max_rect().right().max(kept.right());
        let place = Rect::from_min_size(pos2(right - size.x, kept.top()), size);
        let ink = ui.visuals().text_color();

        let hint = if muted {
            "Module coupé, et plus calculé : clic pour le rétablir"
        } else if shut {
            "Module coupé par le signal de la prise en dessous ; clic pour le couper à la main"
        } else {
            "Couper ce module : comme si rien n'était branché à ses sorties"
        };
        if bar_button(ui, ("ear-mute", id.0), place, hint) {
            self.toggle_mute(id);
        }
        // Rouge quand c'est la prise qui coupe.
        let speaker = if shut && !muted { CLIP_COLOR } else { ink };
        draw_speaker(ui.painter(), place, muted || shut, speaker);
        if let Some(anchor) = self.jacks.anchors.get(&id) {
            let x = (place.center().x - anchor.x) / scale;
            self.jacks.mutes.insert(id, x);
        }
        #[cfg(test)]
        self.jacks.speakers.insert(id, place);
        if !bypass {
            return;
        }

        let place = place.translate(vec2(-step, 0.0));
        let (hint, ink) = if bypassed {
            (
                "Module contourné, et plus calculé : clic pour le remettre dans le circuit",
                AUDIO_COLOR,
            )
        } else {
            (
                "Contourner ce module (bypass) : sa sortie donne le son qu'il reçoit",
                ink.gamma_multiply(0.45),
            )
        };
        if bar_button(ui, ("ear-bypass", id.0), place, hint) {
            self.toggle_bypass(id);
        }
        draw_bypass(ui.painter(), place, ink);
        #[cfg(test)]
        self.jacks.bypasses.insert(id, place);
    }

    /// Coupe le module `id`, ou le rétablit.
    pub fn toggle_mute(&mut self, id: NodeId) {
        let muted = self.patch.node(id).is_some_and(|node| node.muted);
        if self.patch.set_muted(id, !muted).is_ok() {
            self.changes.push(Change::Structure);
        }
    }

    /// Contourne le module `id`, ou le remet dans le circuit.
    pub fn toggle_bypass(&mut self, id: NodeId) {
        let bypassed = self.patch.node(id).is_some_and(|node| node.bypassed);
        if self.patch.set_bypassed(id, !bypassed).is_ok() {
            self.changes.push(Change::Structure);
        }
    }

    /// Le module n'est pas calculé : il est coupé, à la main ou par sa prise,
    /// ou contourné.
    fn is_off(&self, id: NodeId) -> bool {
        self.shut.contains(&id) || self.patch.node(id).is_some_and(ear_patch::Node::is_off)
    }

    /// Chemins du son dans un module contourné ; aucun s'il est coupé.
    fn open_routes(&self, id: NodeId) -> Vec<(usize, usize)> {
        match self.patch.node(id) {
            Some(node) if node.bypassed && !node.muted && !self.shut.contains(&id) => {
                node.bypass_routes()
            }
            _ => Vec::new(),
        }
    }

    /// Indique si un des chemins du module contourné vérifie `port`.
    fn passes(&self, id: NodeId, port: impl Fn((usize, usize)) -> bool) -> bool {
        self.open_routes(id).into_iter().any(port)
    }

    /// Trace, par-dessus un module contourné, le chemin direct du son, depuis
    /// ses entrées câblées, ou depuis toutes si aucune ne l'est.
    fn draw_bypass_routes(&self, id: NodeId, painter: &Painter, scale: f32) {
        let mut routes = self.open_routes(id);
        let plugged = |&(input, _): &(usize, usize)| {
            let port = self.patch.node(id).and_then(|node| node.input(input));
            port.is_some_and(|port| {
                let to = PortRef::new(id, &port.id);
                self.patch.connector_of(&to, true).is_some()
                    || self.patch.cables().iter().any(|cable| cable.to == to)
            })
        };
        if routes.iter().any(plugged) {
            routes.retain(plugged);
        }
        for (input, output) in routes {
            let place = |key| self.jacks.tips.get(&key).map(Place::get);
            // Une entrée qui n'est pas montrée n'a pas de place.
            let from = place((id, true, input)).filter(|from| from.is_positive());
            if let (Some(from), Some(to)) = (from, place((id, false, output))) {
                let color = wire_color(AUDIO_COLOR, self.level(id, output).unwrap_or(1.0));
                painter.line_segment(
                    [from.right_center(), to.left_center()],
                    egui::Stroke::new(3.0 * scale, color),
                );
            }
        }
    }

    /// Grise le contenu d'un module coupé ou contourné.
    fn dim(&self, id: NodeId, ui: &mut Ui) {
        if self.is_off(id) {
            ui.multiply_opacity(OFF_OPACITY);
        }
    }

    /// Niveau du signal d'une sortie : nul si son module est coupé, celui de
    /// ce qu'il reçoit s'il est contourné.
    fn level(&self, id: NodeId, output: usize) -> Option<f32> {
        let node = self.patch.node(id)?;
        if !node.is_off() {
            return self.levels.get(&(id, output)).copied();
        }
        let received = self
            .open_routes(id)
            .into_iter()
            .filter(|&(_, o)| o == output)
            .filter_map(|(input, _)| node.input(input))
            .flat_map(|port| {
                let to = PortRef::new(id, &port.id);
                self.patch.cables().iter().filter(move |c| c.to == to)
            })
            .filter_map(|cable| {
                let from = self.patch.node(cable.from.node)?;
                self.level(from.id, from.output_index(&cable.from.port)?)
            });
        Some(received.fold(0.0, f32::max))
    }

    /// Cadre d'un module coupé ou contourné : plus proche du fond, sans
    /// ombre.
    fn off_frame(&self, frame: egui::Frame, id: NodeId) -> egui::Frame {
        if !self.is_off(id) {
            return frame;
        }
        let dim = |color: Color32| color.lerp_to_gamma(crate::theme::BACKGROUND, 0.6);
        let stroke = egui::Stroke::new(frame.stroke.width, dim(frame.stroke.color));
        frame
            .fill(dim(frame.fill))
            .stroke(stroke)
            .shadow(egui::Shadow::NONE)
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
            self.mixers.clear();
            self.changes.push(Change::Structure);
        }
    }

    /// Dessine le clavier à l'écran du module `id` et joue ses touches.
    fn show_keys(&mut self, id: NodeId, ui: &mut Ui, scale: f32) {
        let held = self.pressed.filter(|&(node, _)| node == id).map(|(_, n)| n);
        // La touche cliquée s'allume tout de suite ; celles du clavier MIDI
        // suivent ce que le moteur rapporte.
        let lit = self.held_notes | held.map_or(0, |note| 1 << note);
        let octave = self.patch.node(id).and_then(|node| node.param("octave"));
        let octaves = octave.map_or(0.0, |value| value.round() - KEYBOARD_OCTAVE_CENTER);
        let under_pointer = ui
            .horizontal(|ui| {
                let under_pointer = keyboard(ui, scale, lit);
                // Les notes écrites sont celles qui s'entendent : avec une
                // seule voix, la dernière des touches tenues.
                let heard = self.sounding_notes | held.map_or(0, |note| 1 << note);
                played_notes(ui, scale, heard, octaves as i32);
                under_pointer
            })
            .inner;
        if under_pointer.map(|(note, _)| note) == held {
            return;
        }
        // Une seule touche à la fois, tous claviers confondus.
        if let Some((_, note)) = self.pressed.take() {
            self.changes.push(Change::NoteOff(note));
        }
        if let Some((note, velocity)) = under_pointer {
            self.changes.push(Change::NoteOn(note, velocity));
            *self.pressed = Some((id, note));
        }
    }

    /// Titre d'un module. Un double-clic l'ouvre en champ de saisie : le nom
    /// s'applique à Entrée ou en quittant le champ, Échap l'abandonne, et un
    /// nom vide rend celui du type.
    fn show_title(&mut self, id: NodeId, ui: &mut Ui) {
        let title = self.title(&id);
        let memory = ui.id().with(("ear-title", id.0));
        let editing = ui.data(|d| d.get_temp::<String>(memory));
        let Some(mut text) = editing else {
            // Le titre ne prend pas le clic, qui revient au module pour le
            // sélectionner et le déplacer : seul le double-clic est lu ici.
            let response = ui
                .add(egui::Label::new(&title).sense(egui::Sense::hover()))
                .on_hover_text("Double-clic : renommer");
            let primary = egui::PointerButton::Primary;
            if response.contains_pointer() && ui.input(|i| i.pointer.button_double_clicked(primary))
            {
                ui.data_mut(|d| d.insert_temp(memory, title));
            }
            return;
        };
        let edit_id = memory.with("edit");
        let width = ui.fonts(|f| {
            f.layout_no_wrap(
                text.clone(),
                egui::TextStyle::Body.resolve(ui.style()),
                egui::Color32::WHITE,
            )
            .size()
            .x
        });
        let response = ui.add(
            egui::TextEdit::singleline(&mut text)
                .id(edit_id)
                .desired_width((width + 16.0).max(60.0)),
        );
        if !response.has_focus() && !response.lost_focus() {
            response.request_focus();
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            ui.data_mut(|d| d.remove::<String>(memory));
        } else if response.lost_focus() {
            ui.data_mut(|d| d.remove::<String>(memory));
            let default = self.patch.node(id).map(default_title);
            let name = text.trim();
            // Le nom par défaut n'est pas un nom donné : il suit le module.
            let label =
                (Some(name) != default.as_deref() && !name.is_empty()).then(|| name.to_owned());
            let _ = self.patch.set_label(id, label);
        } else {
            ui.data_mut(|d| d.insert_temp(memory, text));
        }
    }

    /// Note qu'entend un transcripteur, en grand, nommée comme dans le Motif.
    /// Notes tenues : elles montrent que le clavier MIDI est bien reçu.
    fn show_played(&self, ui: &mut Ui) {
        let names: Vec<String> = (0..128u8)
            .filter(|note| self.held_notes >> note & 1 == 1)
            .map(ear_patch::note_name)
            .collect();
        ui.horizontal(|ui| {
            ui.small("Reçoit");
            if names.is_empty() {
                ui.weak("—");
            } else {
                ui.strong(format!("♪ {}", names.join(" ")));
            }
        });
    }

    fn show_heard(&mut self, id: NodeId, ui: &mut Ui, scale: f32) {
        let size = 22.0 * scale;
        ui.horizontal(|ui| {
            ui.small("Entend");
            match self.heard.get(&id) {
                Some(&note) => ui.label(
                    egui::RichText::new(format!("♪ {}", ear_patch::note_name(note)))
                        .size(size)
                        .strong(),
                ),
                None => ui.label(egui::RichText::new("—").size(size).weak()),
            };
        });
    }

    /// Prise au clavier (ou au transcripteur) : l'enregistrer, l'arrêter,
    /// puis la copier ou en faire un motif.
    fn show_take(&mut self, id: NodeId, ui: &mut Ui) {
        ui.horizontal(|ui| {
            match self.take {
                Some((node, waiting)) if node == id => {
                    let red = egui::Color32::from_rgb(220, 60, 60);
                    if ui
                        .button(egui::RichText::new("■ Arrêter").color(red))
                        .on_hover_text("Arrêter la prise")
                        .clicked()
                    {
                        *self.key_action = Some(KeyAction::Stop);
                    }
                    if waiting {
                        ui.weak("en attente de la lecture (Espace)");
                    } else {
                        ui.colored_label(red, "● prise en cours");
                    }
                }
                Some(_) => {
                    ui.add_enabled(false, egui::Button::new("● Enregistrer"))
                        .on_disabled_hover_text("Une prise est déjà en cours sur un autre module.");
                }
                None => {
                    let listens = self
                        .patch
                        .node(id)
                        .is_some_and(|n| n.kind == ModuleKind::Transcriber);
                    let hint = if listens {
                        "Noter les notes entendues pendant la lecture, calées sur la double \
                         croche, pour les rejouer avec un Motif."
                    } else {
                        "Noter ce qui est joué au clavier (MIDI ou à l'écran) pendant la \
                         lecture, calé sur la double croche, pour le rejouer avec un Motif."
                    };
                    if ui.button("● Enregistrer").on_hover_text(hint).clicked() {
                        *self.key_action = Some(KeyAction::Record(id));
                    }
                }
            }
            let recorded = self.takes.iter().any(|(node, _)| *node == id);
            let idle = self.take.is_none_or(|(node, _)| node != id);
            if recorded && idle {
                if ui
                    .button("Copier")
                    .on_hover_text("Copier le texte du motif joué dans le presse-papier")
                    .clicked()
                {
                    *self.key_action = Some(KeyAction::Copy(id));
                }
                if ui
                    .button("Créer un Motif")
                    .on_hover_text(
                        "Ajouter un module « Motif » qui rejoue la prise, branché à la place \
                         de ce module",
                    )
                    .clicked()
                {
                    *self.key_action = Some(KeyAction::Pattern(id));
                }
            }
        });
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
                .hint_text(theme::hint("Nom du groupe"))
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
                *self.status = Some(
                    match self
                        .modules
                        .save(&current, &inner.with_absolute_links(self.links))
                    {
                        Ok(()) => format!("Module « {current} » enregistré."),
                        Err(error) => format!("Enregistrement impossible : {error}."),
                    },
                );
            }
        });
        // En bas, les entrées de contrôle du groupe, comme des prises de
        // réglage.
        let controls: Vec<usize> = self.patch.node(id).map_or_else(Vec::new, |node| {
            (0..node.input_count())
                .filter(|&input| input != node.mute_input())
                .filter(|&input| node.input_kind(input) == Some(SignalKind::Control))
                .collect()
        });
        // En bas, les entrées de contrôle du groupe, à cheval sur le bord :
        // le corps ne réserve que leur place en largeur.
        if !controls.is_empty() {
            ui.horizontal_top(|ui| {
                for &input in &controls {
                    let size = vec2(GROUP_JACK_WIDTH, BORDER_SPOT) * scale;
                    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                    self.border_jack(id, input, rect.center().x, scale);
                }
            });
        }
    }

    /// Liste de choix du périphérique d'un module « Sortie » ou « Clavier ».
    fn show_device(&mut self, id: NodeId, kind: ModuleKind, ui: &mut Ui, scale: f32) {
        let Some(devices) = self.devices else {
            return;
        };
        let (label, none, names) = match kind {
            ModuleKind::Output | ModuleKind::SurroundOutput => {
                ("Sortie audio", "Celle du système", &devices.audio_outputs)
            }
            ModuleKind::Microphone | ModuleKind::Sound => {
                ("Entrée audio", "Celle du système", &devices.audio_inputs)
            }
            ModuleKind::Keyboard | ModuleKind::MidiInput => {
                ("Entrée MIDI", "Tous les claviers", &devices.midi_inputs)
            }
            ModuleKind::MidiOutput => {
                ("Appareil MIDI", "Tous les appareils", &devices.midi_outputs)
            }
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
        // Le nom s'applique en quittant le champ : d'ici là, il est gardé
        // par egui.
        let applied = node.file_name.clone().unwrap_or_default();
        let memory = egui::Id::new(("ear-record-name", self.path.to_vec(), id.0));
        let mut name = ui
            .data(|d| d.get_temp::<String>(memory))
            .unwrap_or_else(|| applied.clone());
        let field = ui
            .horizontal(|ui| {
                ui.small("Nom");
                let edit = egui::TextEdit::singleline(&mut name)
                    .hint_text(theme::hint("Ear – prise 1"))
                    .desired_width(SAMPLE_FIELD_WIDTH * scale);
                let field = ui.add(edit).on_hover_text(
                    "Nom du fichier écrit, sans « .wav ». S'il existe déjà, un numéro \
                     le suit : rien n'est écrasé. Vide : « Ear – prise 1 », « Ear – rendu 1 »…",
                );
                ui.small(".wav");
                field
            })
            .inner;
        let mut renamed = None;
        if field.has_focus() {
            ui.data_mut(|d| d.insert_temp(memory, name.clone()));
        } else {
            ui.data_mut(|d| d.remove::<String>(memory));
            renamed = (name != applied).then_some(name);
        }
        ui.horizontal(|ui| {
            if status.recording {
                let stop = egui::Button::new("■ Arrêter").fill(Color32::from_rgb(0x8A, 0x22, 0x22));
                if ui.add(stop).clicked() {
                    self.recorder_requests
                        .push(RecorderRequest::Stop(key.clone()));
                }
                let seconds = status.seconds as u64;
                ui.label(format!("{:02}:{:02}", seconds / 60, seconds % 60));
            } else if node.muted {
                ui.weak("Module coupé : rien à enregistrer.");
                return;
            } else if ui
                .button("● Enregistrer")
                .on_hover_text("Capte en direct ce qui arrive au module.")
                .clicked()
            {
                self.recorder_requests
                    .push(RecorderRequest::Start(key.clone()));
            }
            // Le micro n'a rien à calculer : il ne capte qu'en direct.
            if node.kind.hears_input() {
                return;
            }
            let render = ui
                .add_enabled(!status.rendering, egui::Button::new("Rendre hors ligne"))
                .on_hover_text(
                    "Fabrique le fichier par le calcul, sans attendre ni rien faire \
                     entendre : le morceau entier, du début à la fin, puis ce qu'il faut \
                     aux dernières notes pour s'éteindre. Sans forme ni source de notes, \
                     la « Durée » réglée. Ce qu'on joue au clavier n'y est pas.",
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
        if let Some(name) = renamed {
            let _ = self.patch.set_file_name(id, Some(name));
        }
    }

    /// Corps d'une bande son : son fichier, l'écoute, la fenêtre d'édition
    /// et, en secondes, le début, la durée et les fondus.
    fn show_soundtrack(&mut self, id: NodeId, ui: &mut Ui, scale: f32) {
        let Some(node) = self.patch.node(id) else {
            return;
        };
        let kind = node.kind;
        let file = node.sample.clone();
        let sound = file.as_deref().and_then(|file| self.sounds.get(file));
        let seconds = self.sounds.seconds(node);
        let region = node.sound_region(seconds).unwrap_or_default();
        let offset = f64::from(node.param("offset").unwrap_or(0.0));
        let records = kind.records_its_sound();
        // Le module « Son » ouvre aussi un fichier.
        let opens = !records || kind == ModuleKind::Sound;
        let mut forget = false;
        ui.horizontal(|ui| {
            let shown = match (&file, records) {
                (Some(file), _) => std::path::Path::new(
                    file.strip_prefix(LIBRARY_PREFIX).unwrap_or(file),
                )
                .file_name()
                .map_or(file.clone(), |name| name.to_string_lossy().into_owned()),
                (None, false) => "Aucun fichier".to_owned(),
                (None, true) if opens => "Aucun son".to_owned(),
                (None, true) => "Rien d'enregistré".to_owned(),
            };
            let label = egui::Label::new(shown).truncate();
            let width = SAMPLE_FIELD_WIDTH * scale;
            let hint = match (records, opens) {
                (true, true) => {
                    "Un fichier WAV, MP3, Ogg Vorbis ou FLAC, ou ce qu'on enregistre ici, \
                     micro ouvert."
                }
                (true, false) => "Ce qui a été enregistré ici, et qui est rejoué.",
                (false, _) => "WAV, MP3, Ogg Vorbis ou FLAC.",
            };
            ui.add_sized([width, ui.spacing().interact_size.y], label)
                .on_hover_text(file.as_deref().unwrap_or(hint));
            if opens && ui.button("Choisir…").clicked() {
                *self.browse = Some(id);
            }
            if !records || (opens && file.is_none()) {
                // Rien à oublier.
            } else if ui
                .button("✕")
                .on_hover_text(match kind {
                    ModuleKind::Sound => {
                        "Oublie le son : micro ouvert, il s'entend de nouveau en direct. Le \
                         fichier reste sur le disque."
                    }
                    ModuleKind::Microphone => {
                        "Oublie la prise : le micro s'entend de nouveau en direct. Le fichier \
                         reste sur le disque."
                    }
                    _ => "Oublie la prise : le module ne joue plus rien. Le fichier reste sur le disque.",
                })
                .clicked()
            {
                forget = true;
            }
        });
        if forget && self.patch.set_sample(id, None).is_ok() {
            self.changes.push(Change::Structure);
        }
        match (sound, &file) {
            (Some(Ok(loaded)), _) => {
                let rate = loaded.sound.rate / 1000.0;
                let text = format!(
                    "{} · {rate:.1} kHz",
                    crate::sound::clock(loaded.peaks.seconds)
                );
                ui.weak(egui::RichText::new(text).small());
            }
            (Some(Err(error)), _) => {
                let text = egui::RichText::new(format!("Illisible : {error}")).small();
                ui.colored_label(ui.visuals().warn_fg_color, text);
            }
            (None, Some(_)) => {
                ui.weak(egui::RichText::new("Lecture du fichier…").small());
            }
            (None, None) => {}
        }
        let ready = seconds.is_some();
        ui.horizontal(|ui| {
            let playing = self.sound_played == Some(id);
            let label = if playing { "■" } else { "▶" };
            let play = ui
                .add_enabled(ready && self.audition_available, egui::Button::new(label))
                .on_hover_text(match playing {
                    true => "Arrêter l'écoute.",
                    false => "Écouter cette bande seule, sans le reste du patch.",
                })
                .on_disabled_hover_text(match self.audition_available {
                    true => "Choisissez d'abord un fichier.",
                    false => "L'écoute se fait dans l'application autonome.",
                });
            if play.clicked() {
                *self.sound_action = Some(SoundAction::Play(id));
            }
            let edit = ui.button("✏ Éditer…").on_hover_text(
                "Ouvre la bande : on y écoute le fichier, on y pose le début et la fin du \
                 son joué, et on y règle ses fondus.",
            );
            if edit.clicked() {
                *self.sound_action = Some(SoundAction::Edit(id));
            }
        });
        // Les réglages en secondes : la plage dépend du fichier.
        let file_seconds = seconds.unwrap_or(f64::from(ear_patch::SOUNDTRACK_SECONDS));
        let left = (file_seconds - region.skip).max(0.0);
        let fields = [
            (
                "offset",
                "Début",
                offset,
                -self.bar_seconds..=file_seconds,
                "Où le son commence dans le fichier. Négatif : le silence laissé avant le \
                 son, d'une mesure au plus.",
            ),
            (
                "length",
                "Durée",
                region.length,
                0.0..=left,
                "Ce qui est joué du fichier, à partir du début choisi. D'office, jusqu'à la \
                 fin du fichier.",
            ),
            (
                "fade_in",
                "Fondu ↗",
                region.fade_in,
                0.0..=region.length,
                "Fondu d'entrée : le temps que met le son à monter du silence à son niveau.",
            ),
            (
                "fade_out",
                "Fondu ↘",
                region.fade_out,
                0.0..=region.length,
                "Fondu de sortie : le temps que met le son à retomber au silence, à la fin.",
            ),
        ];
        let mut edited = Vec::new();
        egui::Grid::new(("ear-soundtrack", id.0))
            .num_columns(4)
            .spacing([6.0 * scale, 3.0 * scale])
            .show(ui, |ui| {
                for (rank, (name, label, value, range, hint)) in fields.into_iter().enumerate() {
                    ui.label(egui::RichText::new(label).small());
                    let mut value = value;
                    let field = egui::DragValue::new(&mut value)
                        .speed(0.02)
                        .range(range)
                        .max_decimals(2)
                        .suffix(" s");
                    if ui.add(field).on_hover_text(hint).changed() {
                        edited.push((name, value as f32));
                    }
                    if rank % 2 == 1 {
                        ui.end_row();
                    }
                }
            });
        for (name, value) in edited {
            let params = kind.params();
            if let Some(index) = params.iter().position(|param| param.id == name) {
                self.set_param(id, index, &params[index], value);
            }
        }
    }

    /// Micro d'un module « Son » : fermé d'office, pour que le système ne
    /// demande pas l'accès au micro à qui ne fait qu'ouvrir un fichier ;
    /// ouvert, il montre de quoi enregistrer.
    fn show_sound_input(&mut self, id: NodeId, ui: &mut Ui, scale: f32) {
        let Some(node) = self.patch.node(id) else {
            return;
        };
        let kind = node.kind;
        let listens = node.listens();
        let mut open = listens;
        ui.checkbox(&mut open, egui::RichText::new("Micro").small())
            .on_hover_text(
                "Ouvre l'entrée audio pour enregistrer un son ici. Tant que rien n'est \
                 enregistré ni ouvert, le micro s'entend en direct.",
            );
        if open != listens {
            let params = kind.params();
            if let Some(index) = params.iter().position(|param| param.id == "listen") {
                self.set_param(id, index, &params[index], f32::from(u8::from(open)));
            }
        }
        if listens {
            self.show_device(id, kind, ui, scale);
            self.show_recorder(id, ui, scale);
        }
    }

    /// Note que donne le son d'un module « Son » tel qu'il est : celle où
    /// des notes le jouent sans le transposer. Un bouton la fait entendre
    /// au piano, pour caler le son à l'oreille ; l'accord fin est avec les
    /// autres potentiomètres.
    fn show_sound_root(&mut self, id: NodeId, ui: &mut Ui, _scale: f32) {
        let Some(node) = self.patch.node(id) else {
            return;
        };
        let kind = node.kind;
        let root = node.param("root").unwrap_or(ear_patch::SOUND_ROOT);
        let root = root.round().clamp(0.0, 127.0) as u8;
        let name = |note: u8| {
            let (english, classical) = crate::keys::note_names(i32::from(note));
            format!("{english} · {classical}")
        };
        let mut chosen = root;
        ui.horizontal(|ui| {
            ui.small("Note du son").on_hover_text(
                "La note que donne le son tel qu'il est dans son fichier. Des notes \
                 branchées sur le module le jouent plus haut ou plus bas à partir d'elle.",
            );
            egui::ComboBox::from_id_salt(("ear-sound-root", id.0))
                .selected_text(name(root))
                .show_ui(ui, |ui| {
                    for note in (0..=127u8).rev() {
                        ui.selectable_value(&mut chosen, note, name(note));
                    }
                });
            let play = ui
                .add_enabled(self.audition_available, egui::Button::new("▶"))
                .on_hover_text("Écouter cette note au piano, pour la comparer au son.")
                .on_disabled_hover_text("L'écoute se fait dans l'application autonome.");
            if play.clicked() {
                *self.sound_action = Some(SoundAction::Note(id, root));
            }
        });
        let kept = node.param("keep").is_some_and(|value| value >= 0.5);
        let mut keep = kept;
        ui.checkbox(&mut keep, egui::RichText::new("Garde la durée").small())
            .on_hover_text(
                "Joué plus haut ou plus bas par une note, le son dure autant que sur sa \
                 note. Sans cela, il passe plus vite dans l'aigu et plus lentement dans le \
                 grave, et reste plus net.",
            );
        let params = kind.params();
        if chosen != root
            && let Some(index) = params.iter().position(|param| param.id == "root")
        {
            self.set_param(id, index, &params[index], f32::from(chosen));
        }
        if keep != kept
            && let Some(index) = params.iter().position(|param| param.id == "keep")
        {
            self.set_param(id, index, &params[index], f32::from(u8::from(keep)));
        }
    }

    /// Dessine la grille d'un piano roll et applique les notes modifiées.
    fn show_roll(&mut self, id: NodeId, ui: &mut Ui, scale: f32) {
        let Some(node) = self.patch.node(id) else {
            return;
        };
        let choice = node.param("bars").unwrap_or(0.0) as usize;
        let bars = PIANO_ROLL_BARS.get(choice).copied().unwrap_or(1);
        // Octave affichée : propre à chaque piano roll, gardée par egui.
        let memory = egui::Id::new(("ear-roll-low", self.path.to_vec(), id.0));
        let mut low = ui.data(|d| d.get_temp::<u8>(memory)).unwrap_or(MIDDLE_C);
        ui.horizontal(|ui| {
            if ui
                .add_enabled(low < HIGHEST_LOW, egui::Button::new("▲").small())
                .on_hover_text("Montrer l'octave du dessus")
                .clicked()
            {
                low += 12;
            }
            if ui
                .add_enabled(low > 0, egui::Button::new("▼").small())
                .on_hover_text("Montrer l'octave du dessous")
                .clicked()
            {
                low -= 12;
            }
            ui.weak(format!("{} à B{}", octave_label(low), i32::from(low) / 12))
                .on_hover_text(
                    "Octaves affichées. Une note hors de vue est signalée par un triangle \
                     en haut ou en bas de la grille.",
                );
            if low != MIDDLE_C
                && ui
                    .small_button("C3")
                    .on_hover_text("Revenir au do 3")
                    .clicked()
            {
                low = MIDDLE_C;
            }
        });
        ui.data_mut(|d| d.insert_temp(memory, low));
        let Some(node) = self.patch.node(id) else {
            return;
        };
        let accent = self.ribbon(id);
        let bar = self.form.1.bar();
        if let Some(notes) = piano_roll(ui, scale, bars, bar, node.notes(), low, accent)
            && self.patch.set_notes(id, notes).is_ok()
        {
            self.changes.push(Change::Structure);
        }
    }

    /// Programme d'un module, en texte : des valeurs (voir
    /// [`ear_patch::parse_program`]) ou un motif de notes (voir
    /// [`ear_patch::parse_pattern`]). Le texte s'applique à Ctrl+Entrée
    /// (⌘+Entrée) ou en quittant le champ ; un texte illisible est gardé,
    /// souligné, sans être appliqué. Pendant la lecture, le segment ou les
    /// notes joués s'allument.
    fn show_program(&mut self, id: NodeId, ui: &mut Ui, scale: f32) {
        let Some(node) = self.patch.node(id) else {
            return;
        };
        if !node.kind.has_program() {
            return;
        }
        let applied = node.program().to_owned();
        // Seul le premier module « Tempo » du patch principal règle le tempo.
        let master = self.path.is_empty() && self.patch.tempo_module() == Some(id);
        let reading = self.program_reading.filter(|_| master);
        let memory = ui.id().with(("ear-program", id.0));
        let edit_id = memory.with("edit");
        // La fenêtre des notes d'un motif ou d'une phrase : le rang du texte
        // qu'elle montre.
        let motif = memory.with("motif");
        let notes = matches!(node.kind, ModuleKind::Pattern | ModuleKind::Phrases);
        let rolled = self.notes.rank(memory).filter(|_| notes);
        let mut draft = ui
            .data(|d| d.get_temp::<String>(memory))
            .unwrap_or_else(|| applied.clone());
        let error = read_program(node.kind, &draft).err();
        let phrases = node.kind == ModuleKind::Phrases;
        // De quoi écouter une phrase : l'instrument choisi, et si le module
        // donne ses phrases au morceau.
        let program = node.param("program").unwrap_or(0.0).max(0.0) as usize;
        let looping = node.param("loop").is_none_or(|value| value >= 0.5);
        let muted = node.muted;
        // Une phrase appelée que le morceau n'a pas, ou qui ne se lit pas
        // ici : le texte s'applique quand même, elle reste muette.
        let missing = (error.is_none() && node.kind.plays_pattern() && draft.contains('$'))
            .then(|| ear_patch::read_program_in(node.kind, &draft, self.form.1).err())
            .flatten();
        // Sections du motif : leurs en-têtes, et celles que la forme ignore.
        // Les phrases d'un module « Phrases » s'ouvrent de la même façon.
        let sections = if node.kind.plays_pattern() || phrases {
            ear_patch::pattern_sections(&draft).blocks
        } else {
            Vec::new()
        };
        let headers: Vec<std::ops::Range<usize>> =
            sections.iter().map(|block| block.header.clone()).collect();
        let known = self.form.1.names();
        let unknown: Vec<&str> = sections
            .iter()
            .flat_map(|block| &block.names)
            .map(String::as_str)
            .filter(|name| !phrases && !known.contains(name))
            .collect();
        // Phrases déjà écrites dans un autre module : la première reste.
        let elsewhere: Vec<String> = if phrases {
            let others = self.patch.nodes().iter();
            let others = others.filter(|other| other.kind == ModuleKind::Phrases && other.id != id);
            others
                .flat_map(|other| ear_patch::phrase_names(other.program()))
                .collect()
        } else {
            Vec::new()
        };
        let twice: Vec<&str> = sections
            .iter()
            .flat_map(|block| &block.names)
            .map(String::as_str)
            .filter(|name| elsewhere.iter().any(|other| other == name))
            .collect();
        let lit: Vec<std::ops::Range<usize>> = if draft != applied {
            Vec::new()
        } else if node.kind.plays_pattern() {
            self.pattern_positions
                .get(&id)
                .map(|&position| {
                    let unfolded = self.patterns.get(node, self.form.0, self.form.1);
                    unfolded.pattern.playing(position)
                })
                .unwrap_or_default()
        } else {
            reading
                .map(|(_, index)| index)
                .or_else(|| self.curve_segments.get(&id).copied())
                .and_then(|index| node.segments().get(index).map(|s| s.span.clone()))
                .into_iter()
                .collect()
        };
        let small = |text: &str| egui::RichText::new(text).small();
        let mut rhythm = None;
        let (mut open_notes, mut close_notes) = (false, false);
        // « Proposer » : ce que le panneau demande, et de quoi le remplir.
        let mut proposed = None;
        let name = node.label.clone().unwrap_or_else(|| default_title(node));
        let cables = self.patch.cables().iter();
        let instrument = cables
            .filter(|cable| cable.from.node == id && cable.from.port == "pitch")
            .filter_map(|cable| self.patch.node(cable.to.node))
            .find(|player| player.kind == ModuleKind::Instrument)
            .map(|player| player.param("program").unwrap_or(0.0).max(0.0) as usize);
        let heard = self.listen.as_ref().map(|listened| {
            let here = |listened: &&Listened| listened.node == id && listened.proposal;
            listened.as_ref().filter(here)
        });
        let accent = self.ribbon(id);
        let kept_cursor = ui.data(|d| d.get_temp::<usize>(memory.with("cursor")));
        ui.add_space(4.0 * scale);
        ui.horizontal(|ui| {
            let (title, syntax) = match node.kind {
                ModuleKind::Pattern => ("Motif", PATTERN_SYNTAX),
                ModuleKind::Percussion => ("Rythme", PERCUSSION_SYNTAX),
                ModuleKind::Phrases => ("Phrases", PHRASES_SYNTAX),
                _ => ("Programme", PROGRAM_SYNTAX),
            };
            ui.label(small(title).strong()).on_hover_text(syntax);
            if let Some((tempo, _)) = reading {
                ui.label(small(&format!("▶ {tempo:.0} bpm")));
            }
            if notes {
                let button = ui
                    .selectable_label(rolled.is_some(), small("Notes"))
                    .on_hover_text(
                        "Ouvrir les notes au bas de l'écran, pour régler leur hauteur et \
                         leur durée à la souris (Tab depuis le texte).\n\
                         Elles montrent la section où se trouve le curseur.",
                    );
                match (button.clicked(), rolled.is_some()) {
                    (true, true) => close_notes = true,
                    (true, false) => open_notes = true,
                    (false, _) => {}
                }
            }
            if node.kind.plays_pattern() {
                let host = crate::propose::Host {
                    kind: node.kind,
                    seed: id.0,
                    name: &name,
                    instrument,
                    text: &draft,
                    cursor: kept_cursor,
                    form: self.form.1,
                    listening: heard.map(|heard| heard.is_some()),
                    playhead: heard.flatten().and_then(|heard| heard.playhead),
                    accent,
                };
                // Le menu ne rend ce qu'il renvoie qu'en se fermant : le
                // panneau dit lui-même qu'il est ouvert, et ce qu'il demande.
                let menu = ui.menu_button(small("Proposer"), |ui| {
                    *self.proposal_open = Some(id);
                    proposed = crate::propose::panel(ui, memory.with("propose"), &host);
                });
                menu.response.on_hover_text(
                    "Tirer un texte d'après quelques réglages : une basse, des accords, \
                     un arpège ou une mélodie pour un motif, un rythme pour des \
                     percussions. Il s'écoute avant d'être gardé.",
                );
            }
            if node.kind.plays_pattern() || phrases {
                let song = &*self.patch;
                let host = crate::vary::Host {
                    kind: node.kind,
                    seed: id.0,
                    name: &name,
                    instrument,
                    text: &draft,
                    cursor: kept_cursor,
                    form: self.form.1,
                    learn: &|| ear_patch::Learned::of(song),
                    listening: heard.map(|heard| heard.is_some()),
                    playhead: heard.flatten().and_then(|heard| heard.playhead),
                    accent,
                };
                let menu = ui.menu_button(small("Varier"), |ui| {
                    *self.proposal_open = Some(id);
                    proposed = crate::vary::panel(ui, memory.with("vary"), &host);
                });
                menu.response.on_hover_text(match phrases {
                    true => {
                        "Tirer une autre version de la phrase où se trouve le curseur : \
                         ornements, rythme déplacé, notes retirées à la manière du \
                         morceau. Elle s'écoute avant d'être gardée, à sa place ou comme \
                         nouvelle phrase."
                    }
                    false => {
                        "Tirer une autre version du texte déjà écrit : ornements, rythme \
                         déplacé, notes retirées à la manière du morceau. Elle s'écoute \
                         avant d'être gardée, à sa place ou à sa suite."
                    }
                });
            }
            if node.kind == ModuleKind::Percussion {
                // Un rythme tout prêt remplace le texte (Annuler le rend).
                ui.menu_button(small("Rythmes"), |ui| {
                    for (name, text) in ear_patch::RHYTHMS {
                        if ui.button(*name).on_hover_text(*text).clicked() {
                            rhythm = Some(*text);
                            ui.close_menu();
                        }
                    }
                });
            }
        });
        // Une proposition gardée remplace le texte affiché (Annuler le rend).
        let mut kept = None;
        match proposed {
            Some(crate::propose::Action::Keep(text)) => kept = Some(text),
            Some(crate::propose::Action::Listen(heard)) => {
                *self.proposal_request = Some((id, Some(heard)));
            }
            Some(crate::propose::Action::Stop) => *self.proposal_request = Some((id, None)),
            None => {}
        }
        let typing = ui.memory(|m| m.has_focus(edit_id));
        let commit_key =
            typing && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter));
        // Tab, dans le texte d'un motif ou d'une phrase : ses notes, à la
        // souris.
        open_notes |= notes
            && typing
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Tab));
        let error_span = error.as_ref().or(missing.as_ref()).map(|e| e.span.clone());
        let mut layouter = |ui: &Ui, text: &str, wrap_width: f32| {
            let mut job = program_job(ui, text, &lit, &headers, error_span.clone(), scale);
            job.wrap.max_width = wrap_width;
            ui.fonts(|f| f.layout_job(job))
        };
        // Le corps d'un module serre ses widgets : la largeur est imposée.
        // Étiré par sa poignée, le champ garde la taille donnée ; sinon il
        // suit le nombre de lignes du texte, jusqu'à PROGRAM_ROWS. Au-delà, le
        // texte défile.
        let stretched = node.program_size;
        let width = stretched.map_or(PROGRAM_WIDTH, |[w, _]| w) * scale;
        let row_height = ui.text_style_height(&egui::TextStyle::Monospace);
        let lines = match stretched {
            // Le champ ajoute ses marges (4 points en haut et en bas).
            Some([_, h]) => (((h - 8.0) * scale / row_height).round() as usize).max(1),
            None => draft.lines().count().clamp(2, PROGRAM_ROWS),
        };
        // Le champ ajoute 2 points de marge en haut et en bas de son texte.
        let most = stretched.map_or(PROGRAM_ROWS, |_| lines) as f32 * row_height + 4.0;
        ui.set_min_width(width);
        // Le cadre entoure la partie visible : il ne défile pas avec le texte.
        let frame = ui.painter().add(egui::Shape::Noop);
        // L'ascenseur s'arrête au-dessus de la poignée.
        let bar = egui::Rect::from_min_size(
            ui.cursor().min,
            egui::vec2(width, most - PROGRAM_GRIP * scale),
        );
        let style = std::mem::replace(
            &mut ui.spacing_mut().scroll,
            egui::style::ScrollStyle {
                bar_width: 6.0 * scale,
                handle_min_length: 16.0 * scale,
                bar_inner_margin: 2.0 * scale,
                bar_outer_margin: 2.0 * scale,
                ..egui::style::ScrollStyle::solid()
            },
        );
        // Sans marge, sinon une tranche de la ligne suivante dépasse du cadre.
        let margin = std::mem::take(&mut ui.visuals_mut().clip_rect_margin);
        let area = egui::ScrollArea::vertical()
            .id_salt(memory.with("scroll"))
            .max_width(width)
            .max_height(most)
            .min_scrolled_height(most)
            .auto_shrink([false, true])
            .drag_to_scroll(false)
            .scroll_bar_rect(bar);
        let shown = area.show(ui, |ui| {
            let edit = egui::TextEdit::multiline(&mut draft)
                .id(edit_id)
                .frame(false)
                .code_editor()
                .desired_rows(lines)
                .desired_width(width)
                // Un exemple, nettement en retrait : vide, le champ ne joue
                // rien, et l'exemple ne doit pas passer pour son contenu.
                .hint_text(
                    theme::hint(match node.kind {
                        ModuleKind::Tempo => "vide · ex. : 60@20s 120@10s >40@5s",
                        ModuleKind::Pattern => "vide · ex. : c3 [e3 g3] <a3 b3> ~",
                        ModuleKind::Percussion => "vide · ex. : bd sd [bd bd] sd, hh*8",
                        ModuleKind::Phrases => "vide · ex. : theme: c4 e4 g4 c5",
                        _ => "vide · ex. : 0..1@2s 1@1m >0@4t",
                    })
                    .italics(),
                )
                .layouter(&mut layouter)
                .show(ui);
            // Lignes de la note jouée, dans le texte : le haut et le bas.
            let playing = lit.iter().min_by_key(|span| span.start).map(|span| {
                let start = draft
                    .get(..span.start)
                    .map_or(0, |text| text.chars().count());
                let cursor = egui::text::CCursor::new(start);
                let row = edit.galley.pos_from_ccursor(cursor);
                let top = edit.galley_pos.y - ui.min_rect().top();
                (top + row.top(), top + row.bottom())
            });
            // Place du curseur dans le texte, en octets, pendant la saisie.
            let cursor = edit.cursor_range.filter(|_| edit.response.has_focus());
            let cursor = cursor.map(|range| {
                let chars = draft.char_indices();
                let mut starts = chars.map(|(at, _)| at).chain([draft.len()]);
                starts
                    .nth(range.primary.ccursor.index)
                    .unwrap_or(draft.len())
            });
            (edit.response, playing, cursor)
        });
        ui.spacing_mut().scroll = style;
        ui.visuals_mut().clip_rect_margin = margin;
        let (response, playing, cursor) = shown.inner;
        // Le texte suit la lecture : quand la note jouée change de ligne, le
        // champ défile jusqu'à elle. Entre-temps, la molette reste libre ; et
        // pendant la saisie, rien ne bouge.
        let followed = memory.with("followed");
        match playing.filter(|_| !response.has_focus()) {
            Some((top, bottom)) => {
                let row = top.round() as i32;
                let last = ui.data_mut(|d| d.get_temp::<i32>(followed).replace(row));
                ui.data_mut(|d| d.insert_temp(followed, row));
                let view = shown.inner_rect.height();
                let offset = shown.state.offset.y;
                if last != Some(row) && (top < offset || bottom > offset + view) {
                    let mut state = shown.state;
                    // Une ligne d'avance, pour lire ce qui vient ; en
                    // remontant, la ligne d'avant et la marge du champ.
                    let ahead = (bottom + row_height - view).max(0.0);
                    let back = (top - (bottom - top) - 4.0).max(0.0);
                    state.offset.y = if top < offset { back } else { ahead.min(top) };
                    state.store(ui.ctx(), shown.id);
                    ui.ctx().request_repaint();
                }
            }
            None => ui.data_mut(|d| d.remove::<i32>(followed)),
        }
        let mut field = shown.inner_rect;
        field.max.x = field.min.x + width;
        // egui donne la place offerte, pas celle qu'un texte court occupe.
        field.max.y = field.max.y.min(field.min.y + shown.content_size.y);
        let visuals = ui.visuals();
        let stroke = if response.has_focus() {
            visuals.selection.stroke
        } else {
            ui.style().interact(&response).bg_stroke
        };
        let shape = egui::epaint::RectShape::new(
            field,
            visuals.widgets.inactive.corner_radius,
            visuals.extreme_bg_color,
            stroke,
            egui::StrokeKind::Inside,
        );
        ui.painter().set(frame, shape);
        self.program_grip(id, ui, field, scale);
        if let Some(error) = &error {
            ui.colored_label(ui.visuals().error_fg_color, small(&error.message));
        } else if draft != applied {
            ui.label(small("Ctrl+Entrée : appliquer").weak());
        } else if let Some(missing) = &missing {
            ui.label(small(&missing.message).color(ui.visuals().warn_fg_color));
        } else if !twice.is_empty() {
            let text = match twice.len() {
                1 => format!("« {} » est déjà dans un autre module Phrases", twice[0]),
                _ => format!("Déjà dans un autre module Phrases : {}", twice.join(", ")),
            };
            ui.label(small(&text).color(ui.visuals().warn_fg_color));
        } else if !unknown.is_empty() {
            // Une section que la forme ne joue pas : sans doute une faute de
            // frappe, ou une forme encore à écrire.
            let text = match (known.is_empty(), unknown.len()) {
                (true, _) => "Sections : écrivez la forme dans la frise".to_owned(),
                (false, 1) => format!("« {} » n'est pas dans la forme", unknown[0]),
                (false, _) => format!("Hors de la forme : {}", unknown.join(", ")),
            };
            ui.label(small(&text).color(ui.visuals().warn_fg_color));
        }
        if phrases {
            let form = self.form.1;
            let quiet = error.is_some();
            // L'écoute joue le texte appliqué, pas celui en cours de saisie.
            let listen = self.listen.as_ref().map(|listened| crate::phrase::Listen {
                program,
                looping,
                ready: draft == applied && !muted,
                // L'écoute d'une variation n'est pas celle d'une phrase.
                listened: listened
                    .as_ref()
                    .filter(|listened| listened.node == id && !listened.proposal),
            });
            let accent = self.ribbon(id);
            let action = crate::phrase::phrase_preview(
                ui, memory, &draft, &sections, cursor, form, width, scale, quiet, listen, accent,
            );
            match action {
                Some(crate::phrase::PreviewAction::Toggle(name)) => {
                    *self.listen_request = Some((id, name));
                }
                Some(crate::phrase::PreviewAction::Program(program)) => {
                    let param = &ModuleKind::Phrases.params()[0];
                    self.set_param(id, 0, param, program as f32);
                }
                Some(crate::phrase::PreviewAction::Loop(looping)) => {
                    let param = &ModuleKind::Phrases.params()[1];
                    self.set_param(id, 1, param, f32::from(u8::from(looping)));
                }
                None => {}
            }
        }
        if (commit_key || open_notes || response.lost_focus())
            && draft != applied
            && error.is_none()
            && self.patch.set_program(id, draft.clone()).is_ok()
        {
            self.changes.push(Change::Structure);
        }
        if let Some(text) = rhythm
            && text != applied
            && self.patch.set_program(id, text.to_owned()).is_ok()
        {
            draft = text.to_owned();
            self.changes.push(Change::Structure);
        }
        // Gardée dans un texte qui ne se lit pas, la proposition attend avec
        // lui d'être appliquée.
        if let Some(text) = kept {
            if text != applied && self.patch.set_program(id, text.clone()).is_ok() {
                self.changes.push(Change::Structure);
            }
            draft = text;
        }
        let applied_now = self.patch.node(id).is_some_and(|n| n.program() == draft);
        // Le curseur est retenu : le bouton « Notes » ouvre la section où il
        // était, même une fois le champ quitté.
        let place = memory.with("cursor");
        let cursor = cursor.or_else(|| ui.data(|d| d.get_temp::<usize>(place)));
        // Les notes s'ouvrent sur un texte appliqué, dans la zone au bas de
        // l'écran ; ouvertes, Tab leur donne le clavier, et elles suivent le
        // curseur de section en section.
        let opened = open_notes && applied_now;
        if close_notes {
            self.notes.close(memory);
        } else if opened || (rolled.is_some() && response.has_focus()) {
            let rank = ear_patch::motif_section_at(&draft, cursor.unwrap_or(0));
            if opened {
                match rolled {
                    None => crate::motif::open(ui, motif),
                    Some(_) => crate::motif::focus(ui, motif),
                }
                self.notes.open(memory, self.path, id, rank);
                ui.ctx().request_repaint();
            } else {
                self.notes.show_rank(memory, rank);
            }
        }
        let applied_now = self.patch.node(id).is_some_and(|n| n.program() == draft);
        // Pas d'appel au contexte dans `data_mut` : il est verrouillé.
        let focused = response.has_focus() && !opened;
        ui.data_mut(|d| {
            if let Some(cursor) = cursor {
                d.insert_temp(place, cursor);
            }
            if applied_now && !focused {
                d.remove::<String>(memory);
            } else {
                d.insert_temp(memory, draft);
            }
        });
    }
}

/// Ce que l'éditeur des notes ([`crate::motif`]) demande au module `id`, un
/// motif ou un module « Phrases », dont il montre le texte de rang `rank`.
pub(crate) struct MotifHost<'a> {
    pub patch: &'a Patch,
    pub id: NodeId,
    pub text: &'a str,
    pub rank: usize,
    pub seed: u64,
    pub form: &'a ear_patch::Form,
    /// Où en est le motif dans sa boucle, en temps.
    pub position: Option<f64>,
    /// La phrase écoutée seule, les temps écoulés, et si elle reprend.
    pub heard: Option<(&'a str, f64, bool)>,
}

impl MotifHost<'_> {
    /// Module « Phrases » du niveau affiché où la phrase `name` est écrite.
    fn source(&self, name: &str) -> Option<&ear_patch::Node> {
        let named = |node: &&ear_patch::Node| {
            node.kind == ModuleKind::Phrases
                && !node.muted
                && ear_patch::phrase_names(node.program())
                    .iter()
                    .any(|other| other == name)
        };
        self.patch.nodes().iter().find(named)
    }
}

impl crate::motif::Host for MotifHost<'_> {
    fn playhead(&self, section: &ear_patch::MotifSection) -> Option<f64> {
        let length = section.cycles as f64 * section.bar;
        match self.heard {
            Some((name, beats, looping)) => section
                .names
                .iter()
                .any(|other| other == name)
                .then(|| if looping { beats % length } else { beats })
                .filter(|at| *at < length),
            None => {
                ear_patch::motif_position(self.text, self.rank, self.position?, length, self.form)
            }
        }
    }

    fn unfold(
        &self,
        edited: Option<(&crate::motif::Place, &str)>,
    ) -> Result<ear_patch::MotifSection, ear_patch::ProgramError> {
        let unfold = |text, form| ear_patch::motif_section(text, self.rank, self.seed, form);
        let Some((place, text)) = edited else {
            return unfold(self.text, self.form);
        };
        let own = match place.target {
            crate::motif::Target::Own => text,
            crate::motif::Target::Phrases(_) => self.text,
        };
        // Une phrase réécrite vaut partout où elle est appelée.
        let body = place.phrase.as_deref().and_then(|name| {
            let (_, body) = ear_patch::phrase_place(text, name)?;
            Some((name, &text[body]))
        });
        match body {
            Some((name, body)) => {
                let form = ear_patch::Form {
                    phrases: self.form.phrases.replaced(name, body),
                    ..self.form.clone()
                };
                unfold(own, &form)
            }
            None => unfold(own, self.form),
        }
    }

    fn writable(&self, note: &ear_patch::MotifNote) -> bool {
        match &note.origin {
            Some(origin) => self.source(&origin.phrase).is_some(),
            None => true,
        }
    }

    fn place(&self, note: &ear_patch::MotifNote) -> Option<crate::motif::Place> {
        let Some(origin) = &note.origin else {
            return Some(crate::motif::Place {
                target: crate::motif::Target::Own,
                text: self.text.to_owned(),
                span: note.span.clone(),
                rank: self.rank,
                phrase: None,
                shift: 0,
            });
        };
        let module = self.source(&origin.phrase)?;
        // Une phrase du module montré s'écrit dans son propre texte.
        let (target, text) = match module.id == self.id {
            true => (crate::motif::Target::Own, self.text),
            false => (crate::motif::Target::Phrases(module.id), module.program()),
        };
        let (rank, body) = ear_patch::phrase_place(text, &origin.phrase)?;
        Some(crate::motif::Place {
            target,
            text: text.to_owned(),
            span: origin.span.start + body.start..origin.span.end + body.start,
            rank,
            phrase: Some(origin.phrase.clone()),
            shift: origin.shift,
        })
    }
}

/// Motif qui fait entendre la note `note` de la phrase de rang `rank` du
/// texte `text` d'un module « Phrases » : le premier du niveau `patch` qui
/// l'appelle et dont une sortie est câblée. La note sonne comme il la
/// jouerait, transposée par son appel.
pub(crate) fn phrase_player(
    patch: &Patch,
    text: &str,
    rank: usize,
    note: u8,
) -> Option<(NodeId, u8)> {
    let sections = ear_patch::pattern_sections(text);
    let names = &sections.blocks.get(rank.checked_sub(1)?)?.names;
    let wired = |node: &ear_patch::Node| {
        patch
            .cables()
            .iter()
            .any(|cable| cable.from.node == node.id)
    };
    patch
        .nodes()
        .iter()
        .filter(|node| node.kind == ModuleKind::Pattern && !node.muted && wired(node))
        .find_map(|node| {
            let call = |name: &String| ear_patch::phrase_call(node.program(), name);
            let shift = names.iter().find_map(call)?;
            let note = u8::try_from(i32::from(note) + shift)
                .ok()
                .filter(|n| *n <= 127)?;
            Some((node.id, note))
        })
}

impl Viewer<'_> {
    /// Valeur d'un réglage telle qu'elle joue : sa macro ou son câble
    /// l'emportent sur ce qui est réglé.
    fn played_value(&self, id: NodeId, param: &Param, stored: f32) -> f32 {
        let rank = self
            .patch
            .node(id)
            .and_then(|n| n.kind.param_index(param.id));
        let driven = rank.and_then(|rank| self.driven_params.get(&(id, rank)).copied());
        let automated = self
            .macro_of(id, param.id)
            .zip(self.macro_values)
            .map(|(index, values)| param.denormalize(values[index]));
        driven.or(automated).unwrap_or(stored)
    }

    /// Règle le paramètre `name` du module.
    fn set_named(&mut self, id: NodeId, kind: ModuleKind, name: &str, value: f32) {
        if let Some(index) = kind.param_index(name) {
            self.set_param(id, index, &kind.params()[index], value);
        }
    }

    /// Le bandeau de départ, en tête du corps d'un module qui attend un
    /// départ ou tourne en boucle (voir [`crate::band`]). `width` : largeur
    /// de ce qui est dessiné sous lui.
    fn show_band(&mut self, id: NodeId, ui: &mut Ui, scale: f32, width: f32) {
        let Some(node) = self.patch.node(id) else {
            return;
        };
        let kind = node.kind;
        // Les phrases ne jouent pas dans le morceau : leur boucle est avec
        // leur écoute.
        if kind == ModuleKind::Phrases {
            return;
        }
        // Joué par des notes, un module « Son » n'attend plus de départ.
        let cues = kind.takes_cues() && !self.patch.sound_follows_notes(id);
        let start = kind.param_index("start");
        let repeat = kind.param_index("loop");
        for rank in [start, repeat].into_iter().flatten() {
            self.jacks.spots.remove(&(id, rank));
            self.jacks.sides.remove(&(id, rank));
        }
        if !cues && repeat.is_none() {
            return;
        }
        let Some(node) = self.patch.node(id) else {
            return;
        };
        let stored = |name: &str| node.param(name).unwrap_or(0.0);
        let on = |name: &str| {
            kind.param_index(name).is_some_and(|rank| {
                self.played_value(id, &kind.params()[rank], stored(name)) >= 0.5
            })
        };
        let cued = cues && node.is_cued();
        let looped = on("loop");
        let (choices, chosen): (&[band::Choice], usize) = match (cues, kind.plays_sound()) {
            (true, true) => (
                &[ON_DEMAND, LOOPING, ONCE_WITH_SONG],
                if cued {
                    0
                } else if looped {
                    1
                } else {
                    2
                },
            ),
            (true, false) => (&[ON_DEMAND, LOOPING], usize::from(!cued)),
            (false, _) => (&[LOOPING, ONCE], usize::from(!looped)),
        };
        let started = stored("start") >= 0.5;
        let held = on("start");
        let grain = cued.then(|| stored("grain").max(0.0) as usize);
        // Sans prise enregistrée, un micro n'a rien à lancer.
        let ready = !kind.records_its_sound() || kind == ModuleKind::Sound || node.sample.is_some();
        let band = band::Band {
            id: egui::Id::new(("ear-band", self.path.to_vec(), id.0)),
            ribbon: self.ribbon(id),
            choices,
            chosen,
            slot: match cued {
                true => band::Slot::Button(held),
                false if choices[chosen] == LOOPING => band::Slot::Loop,
                false => band::Slot::Once,
            },
            playhead: self.playheads.get(&id).copied().unwrap_or_default(),
            grain,
            grain_room: cues,
            width,
        };
        let shown = ui
            .scope(|ui| {
                if !ready {
                    ui.disable();
                }
                band.show(ui, scale)
            })
            .inner;
        // Les prises : « Départ » au bord gauche, à la hauteur du bouton ;
        // « Boucle », à celle du sélecteur. Câblé, un « Départ » sans bouton
        // garde la sienne, à la même place.
        let mut cables = self.patch.cables().iter();
        let connected = cables.any(|cable| cable.to.node == id && cable.to.port == "start");
        if let Some(rank) = start.filter(|_| cued || cues && connected) {
            self.side_jack(id, rank, shown.slot.center().y, scale);
        }
        if let Some(rank) = repeat.filter(|&rank| kind.input_of_param(rank).is_some()) {
            self.side_jack(id, rank, shown.selector.top() + 14.0 * scale, scale);
        }
        if shown.clicked {
            self.set_named(id, kind, "start", f32::from(u8::from(!started)));
        }
        if let Some(choice) = shown.chosen {
            let flag = |on: bool| f32::from(u8::from(on));
            if cues {
                self.set_named(id, kind, "cued", flag(choice == 0));
                if kind.plays_sound() && choice > 0 {
                    self.set_named(id, kind, "loop", flag(choice == 1));
                }
            } else {
                self.set_named(id, kind, "loop", flag(choice == 0));
            }
        }
        if let Some(grain) = shown.grain {
            self.set_named(id, kind, "grain", grain as f32);
        }
    }

    /// Texte d'un module « Texte », dans un champ qu'on étire. Il grandit
    /// avec le texte : un commentaire se lit en entier.
    fn show_comment(&mut self, id: NodeId, ui: &mut Ui, scale: f32) {
        let Some(node) = self.patch.node(id) else {
            return;
        };
        let mut text = node.comment().to_owned();
        let [width, height] = node.program_size.unwrap_or(ear_patch::TEXT_SIZE);
        let row_height = ui.text_style_height(&egui::TextStyle::Body);
        // Le champ ajoute 2 points de marge en haut et en bas de son texte.
        let rows = (((height * scale - 4.0) / row_height).round() as usize).max(1);
        // Le corps d'un module serre ses widgets : la largeur est imposée.
        ui.set_min_width(width * scale);
        let field = ui.add(
            egui::TextEdit::multiline(&mut text)
                .id(ui.id().with(("ear-comment", id.0)))
                .hint_text(theme::hint("Commentaire…"))
                // Les marges du champ : 4 points de chaque côté.
                .desired_width(width * scale - 8.0)
                .desired_rows(rows),
        );
        if field.changed() {
            let _ = self.patch.set_comment(id, text);
        }
        let response = corner_grip(ui, ("ear-comment-grip", id.0), field.rect, scale);
        if response.double_clicked() {
            let _ = self.patch.set_program_size(id, None);
        } else if response.dragged() {
            let delta = response.drag_delta() / scale;
            let [w, h] = self
                .patch
                .node(id)
                .and_then(|n| n.program_size)
                .unwrap_or(ear_patch::TEXT_SIZE);
            let size = [
                (w + delta.x).clamp(120.0, 2000.0),
                (h + delta.y).clamp(30.0, 2000.0),
            ];
            let _ = self.patch.set_program_size(id, Some(size));
        }
    }

    /// Image d'un module « Image », à la taille qu'on lui a donnée : sa
    /// poignée l'étire sans la déformer.
    fn show_picture(&mut self, id: NodeId, ui: &mut Ui, scale: f32) {
        let Some(node) = self.patch.node(id) else {
            return;
        };
        let chosen = node.image.clone();
        let size = node.program_size;
        let picture = chosen.as_deref().map(|link| {
            let path = self.links.resolve(link);
            self.pictures.get(ui.ctx(), &path.to_string_lossy())
        });
        let texture = match picture {
            Some(Ok(texture)) => texture,
            other => {
                if let Some(Err(error)) = other {
                    ui.colored_label(ui.visuals().warn_fg_color, "Image illisible")
                        .on_hover_text(error);
                }
                if ui.button("Choisir une image…").clicked() {
                    *self.browse = Some(id);
                }
                return;
            }
        };
        let [pixels_wide, pixels_high] = texture.size().map(|side| side.max(1) as f32);
        let ratio = pixels_high / pixels_wide;
        // Sans taille donnée, l'image a la sienne, sans dépasser 400 points.
        let width = size.map_or(pixels_wide.min(400.0), |[width, _]| width);
        let shown = vec2(width, width * ratio) * scale;
        let (place, _) = ui.allocate_exact_size(shown, egui::Sense::hover());
        let whole = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        ui.painter()
            .image(texture.id(), place, whole, Color32::WHITE);
        #[cfg(test)]
        self.jacks.pictures.insert(id, place);
        let response = corner_grip(ui, ("ear-image-grip", id.0), place, scale);
        let mut new_width = None;
        if response.double_clicked() {
            new_width = Some(pixels_wide.min(400.0));
        } else if response.dragged()
            && let Some(pointer) = response.interact_pointer_pos()
        {
            // Le coin suit le pointeur, sur l'axe où il va le plus loin.
            let reach = pointer - place.min;
            new_width = Some(reach.x.max(reach.y / ratio) / scale);
        }
        // La taille est notée dès la première image affichée : le patch la
        // connaît ainsi pour ranger les modules.
        let width = new_width
            .unwrap_or(width)
            .clamp(PICTURE_WIDTH.0, PICTURE_WIDTH.1);
        let kept = [width, width * ratio];
        if size != Some(kept) {
            let _ = self.patch.set_program_size(id, Some(kept));
        }
    }

    /// Poignée du coin inférieur droit du champ de programme : la glisser
    /// étire le champ ; un double-clic lui rend la taille qui suit le texte.
    fn program_grip(&mut self, id: NodeId, ui: &mut Ui, field: egui::Rect, scale: f32) {
        let response = corner_grip(ui, ("ear-program-grip", id.0), field, scale);
        if response.double_clicked() {
            let _ = self.patch.set_program_size(id, None);
        } else if response.dragged() {
            let delta = response.drag_delta() / scale;
            // La taille notée, et non celle du champ : le champ s'arrondit
            // à des lignes entières, et des petits pas s'y perdraient.
            let [w, h] = self
                .patch
                .node(id)
                .and_then(|n| n.program_size)
                .unwrap_or([field.width() / scale, field.height() / scale]);
            let size = [
                (w + delta.x).clamp(PROGRAM_WIDTH * 0.6, PROGRAM_WIDTH * 4.0),
                (h + delta.y).clamp(30.0, 800.0),
            ];
            let _ = self.patch.set_program_size(id, Some(size));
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
                        .hint_text(theme::hint("Chemin d'un fichier WAV"))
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
        if !current.is_empty() && !self.links.resolve(&current).is_file() {
            ui.colored_label(ui.visuals().warn_fg_color, "Fichier introuvable");
        }
    }

    /// Menu « Lien » d'un module qui désigne un fichier : relatif ou absolu,
    /// et, pour un son, la bibliothèque.
    fn show_link_menu(&mut self, id: NodeId, ui: &mut Ui) {
        let Some(node) = self.patch.node(id) else {
            return;
        };
        let kind = node.kind;
        let image = kind == ModuleKind::Image;
        if !(image || kind == ModuleKind::Sampler || kind.plays_sound()) {
            return;
        }
        let link = match image {
            true => node.image.clone(),
            false => node.sample.clone(),
        };
        // Un micro et un enregistreur jouent leur prise, et rien d'autre.
        let picks = !image && (!kind.records_its_sound() || kind == ModuleKind::Sound);
        if link.is_none() && !picks {
            return;
        }
        let mut chosen = None;
        let mut keep = None;
        let mut picked = false;
        ui.menu_button("Lien", |ui| {
            if let Some(link) = &link {
                ui.weak(link);
                let file = self.links.resolve(link);
                let now = link_kind(link);
                let relative = self.links.relative(&file);
                let choice = egui::RadioButton::new(now == LinkKind::Relative, "Relatif au projet");
                if ui
                    .add_enabled(relative.is_some(), choice)
                    .on_hover_text("Le chemin part du dossier du fichier du projet.")
                    .on_disabled_hover_text("Enregistrez d'abord le projet.")
                    .clicked()
                {
                    chosen = relative;
                    ui.close_menu();
                }
                if ui
                    .radio(now == LinkKind::Absolute, "Absolu")
                    .on_hover_text("Le chemin complet du fichier.")
                    .clicked()
                {
                    chosen = Some(file.to_string_lossy().into_owned());
                    ui.close_menu();
                }
                let kept = egui::Button::new("Garder dans la bibliothèque");
                if !image
                    && ui
                        .add_enabled(now != LinkKind::Library && file.is_file(), kept)
                        .on_hover_text(
                            "Copie ce son avec les presets, et le module prend cette copie.",
                        )
                        .clicked()
                {
                    keep = Some(file);
                    ui.close_menu();
                }
            } else {
                ui.weak("Aucun fichier");
            }
            if picks && let Some(library) = &self.links.library {
                ui.separator();
                ui.menu_button("Sons de la bibliothèque", |ui| {
                    let wav_only = kind == ModuleKind::Sampler;
                    let names = crate::collect::library_sounds(library, wav_only);
                    if names.is_empty() {
                        ui.weak("Aucun son");
                    }
                    for name in names {
                        if ui.button(&name).clicked() {
                            chosen = Some(format!("{LIBRARY_PREFIX}{name}"));
                            picked = true;
                            ui.close_menu();
                        }
                    }
                })
                .response
                .on_hover_text(format!("Dossier : {}", library.display()));
            }
        });
        if let Some(file) = keep
            && let Some(library) = &self.links.library
        {
            match crate::collect::keep_in_library(&file, library) {
                Ok(link) => {
                    *self.status = Some("Son gardé dans la bibliothèque.".to_owned());
                    chosen = Some(link);
                }
                Err(error) => *self.status = Some(format!("Bibliothèque : {error}.")),
            }
        }
        let Some(link) = chosen else {
            return;
        };
        let set = match image {
            true => self.patch.set_image(id, Some(link)),
            false => self.patch.set_sample(id, Some(link)),
        };
        // Un autre son est joué en entier, depuis son début.
        if picked && kind.plays_sound() {
            for param in ["offset", "length"] {
                let _ = self.patch.set_param(id, param, 0.0);
            }
        }
        if set.is_ok() && !image {
            self.changes.push(Change::Structure);
        }
    }

    /// Menu des instruments, rangés par familles.
    fn show_instruments(&mut self, id: NodeId, ui: &mut Ui) {
        let Some(node) = self.patch.node(id) else {
            return;
        };
        let current = node.param("program").unwrap_or(0.0) as usize;
        let hint = format!(
            "Instrument n° {} de General MIDI : cliquer pour en changer",
            current + 1
        );
        if let Some(choice) = instrument_menu(ui, current, &hint, false) {
            // Premier réglage du module « Instrument » et de la sortie MIDI.
            let param = &node.kind.params()[0];
            self.set_param(id, 0, param, choice as f32);
        }
    }

    /// Dessine les réglages d'un module, sur une seule rangée : chacun a
    /// ainsi sa prise juste en dessous, sur le bord du module.
    ///
    /// Chaque réglage occupe une colonne de même largeur : son nom, son
    /// contrôle, puis sa valeur, sauf sous une liste ou une coche, qui
    /// l'affichent déjà.
    fn show_params(
        &mut self,
        id: NodeId,
        kind: ModuleKind,
        range: std::ops::Range<usize>,
        ui: &mut Ui,
        scale: f32,
    ) {
        // Un mixeur ne montre que les niveaux de ses entrées qui servent,
        // au nom de ce qui y est branché, puis son niveau général.
        let mixer = self
            .mixer(id)
            .map(|mixer| mixer.names[..mixer.face.knobs].to_vec());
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
        ui.horizontal_top(|ui| {
            for (index, (param, value)) in params {
                let name = match &mixer {
                    Some(names) if index < MIXER_SLOTS => match names.get(index) {
                        Some(name) => Some(name.as_str()),
                        None => {
                            // Sa prise part avec lui.
                            self.jacks.spots.remove(&(id, index));
                            continue;
                        }
                    },
                    _ => None,
                };
                let x = self.show_param(id, index, param, name, value, ui, scale);
                if kind.input_of_param(index).is_some() {
                    self.border_jack(id, index, x, scale);
                }
            }
        });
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
                    // Câblée, la case montre ce qu'elle reçoit.
                    let shown = self.driven_params.get(&(id, active)).copied();
                    let mut on = shown.unwrap_or(values[active]) >= 0.5;
                    if ui
                        .checkbox(&mut on, "")
                        .on_hover_text(format!("Activer le pas {}", step + 1))
                        .changed()
                    {
                        let on = values[active] < 0.5;
                        self.set_param(id, active, &params[active], f32::from(u8::from(on)));
                    }
                    let mut value = values[pitch];
                    let driven = self.driven_params.get(&(id, pitch)).copied();
                    if knob(
                        ui,
                        &params[pitch],
                        &mut value,
                        driven,
                        self.ribbon(id),
                        scale,
                    )
                    .0
                    {
                        self.set_param(id, pitch, &params[pitch], value);
                    }
                    let shown = format!("{:+.0}", driven.unwrap_or(value));
                    let shown = driven_text(ui, &params[pitch], driven, shown);
                    if value_field(ui, (id.0, pitch), &params[pitch], &mut value, shown) {
                        self.set_param(id, pitch, &params[pitch], value);
                    }
                    // Sous le pas, côte à côte : la prise de la case, puis
                    // celle de la note.
                    let middle = ui.min_rect().center().x;
                    let offset = STEP_JACK_OFFSET * scale;
                    self.border_jack(id, active, middle - offset, scale);
                    self.border_jack(id, pitch, middle + offset, scale);
                });
            }
        });
    }

    /// Menu des préréglages d'un module, dans sa barre de titre : ceux de son
    /// type, à appliquer d'un clic, et l'enregistrement d'un nouveau.
    fn show_presets_menu(&mut self, id: NodeId, kind: ModuleKind, ui: &mut Ui) {
        let label = egui::RichText::new("🗁").small();
        ui.menu_button(label, |ui| {
            ui.set_min_width(200.0);
            ui.strong(format!("Préréglages « {} »", kind.label()));
            let names = self.node_presets.list(kind);
            if names.is_empty() {
                ui.weak("Aucun préréglage enregistré");
            }
            for name in names {
                if ui.button(&name).clicked() {
                    self.apply_node_preset(id, kind, &name);
                    ui.close_menu();
                }
            }
            ui.separator();
            ui.label("Enregistrer un nouveau préréglage");
            let memory = ui.id().with(("ear-preset-name", id.0));
            let mut name = ui
                .data(|d| d.get_temp::<String>(memory))
                .unwrap_or_default();
            let (field, save) = ui
                .horizontal(|ui| {
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut name)
                            .hint_text(theme::hint("Nom"))
                            .desired_width(130.0),
                    );
                    let save =
                        ui.add_enabled(!name.trim().is_empty(), egui::Button::new("Enregistrer"));
                    (field, save)
                })
                .inner;
            let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (save.clicked() || entered) && !name.trim().is_empty() {
                let saved = self
                    .patch
                    .with_absolute_links(self.links)
                    .node_preset(id)
                    .map_err(crate::PresetError::Patch)
                    .and_then(|preset| self.node_presets.save(&name, &preset));
                *self.status = Some(match saved {
                    Ok(()) => format!("Préréglage « {} » enregistré.", name.trim()),
                    Err(error) => format!("Préréglage non enregistré : {error}."),
                });
                name.clear();
                ui.close_menu();
            }
            ui.data_mut(|d| d.insert_temp(memory, name));
            ui.small(format!(
                "Dossier : {}",
                self.node_presets.dir(kind).display()
            ));
        })
        .response
        .on_hover_text("Préréglages de ce module : en choisir un, ou enregistrer celui-ci");
    }

    /// Applique au module `id` le préréglage `name` de son type.
    fn apply_node_preset(&mut self, id: NodeId, kind: ModuleKind, name: &str) {
        let applied = self.node_presets.load(kind, name).and_then(|preset| {
            self.patch
                .apply_node_preset(id, &preset)
                .map_err(crate::PresetError::Patch)
        });
        match applied {
            Ok(()) => self.changes.push(Change::Structure),
            Err(error) => {
                *self.status = Some(format!("Préréglage « {name} » illisible : {error}."))
            }
        }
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

    /// Dessine un réglage ; renvoie le milieu de sa colonne à l'écran.
    /// `name` remplace son nom : sur un mixeur, celui de l'entrée qu'il
    /// dose, coupé à la largeur de la colonne.
    #[allow(clippy::too_many_arguments)]
    fn show_param(
        &mut self,
        id: NodeId,
        index: usize,
        param: &Param,
        name: Option<&str>,
        mut value: f32,
        ui: &mut Ui,
        scale: f32,
    ) -> f32 {
        // Un paramètre piloté par une macro affiche la valeur automatisée.
        let macro_index = self.macro_of(id, param.id);
        if let (Some(index), Some(values)) = (macro_index, self.macro_values) {
            value = param.denormalize(values[index]);
        }
        let before = value;
        // Un réglage câblé montre la valeur qu'il reçoit.
        let driven = self.driven_params.get(&(id, index)).copied();
        let width = COLUMN_WIDTH * scale;
        let control = egui::vec2(width, KNOB_DIAMETER * scale);
        let column = Layout::top_down(Align::Center);
        let drawn = ui.allocate_ui_with_layout(egui::vec2(width, 0.0), column, |ui| {
            ui.set_width(width);
            let label = name.unwrap_or(param.label);
            let label = match macro_index {
                Some(index) => format!("{label} · M{}", index + 1),
                None => label.to_owned(),
            };
            match name {
                Some(name) => {
                    let small = egui::RichText::new(label).small();
                    ui.add(egui::Label::new(small).truncate())
                        .on_hover_text(name);
                }
                None => {
                    ui.small(label);
                }
            }
            if param.choices.is_empty() {
                let (_, response) = knob(ui, param, &mut value, driven, self.ribbon(id), scale);
                if !param.structural {
                    response.context_menu(|ui| self.show_macro_menu(id, param, macro_index, ui));
                }
                let shown = format_value(param, driven.unwrap_or(value));
                let shown = driven_text(ui, param, driven, shown);
                value_field(ui, (id.0, param.id), param, &mut value, shown);
            } else if param.value_kind() == ValueKind::Binary {
                // Une coche, à mi-hauteur des potentiomètres voisins.
                let (place, _) = ui.allocate_exact_size(control, egui::Sense::hover());
                let size = Vec2::splat(ui.spacing().interact_size.y);
                let place = Rect::from_center_size(place.center(), size);
                // Câblée, elle montre ce qu'elle reçoit.
                let shown = driven.unwrap_or(value);
                let mut on = shown >= 0.5;
                let toggled = ui
                    .scope(|ui| {
                        if !param.in_range(shown) {
                            let red = ui.visuals().error_fg_color;
                            let widgets = &mut ui.visuals_mut().widgets;
                            for look in [&mut widgets.inactive, &mut widgets.hovered] {
                                look.fg_stroke.color = red;
                                look.bg_stroke = egui::Stroke::new(1.0, red);
                            }
                        }
                        ui.put(place, egui::Checkbox::without_text(&mut on))
                            .changed()
                    })
                    .inner;
                if toggled {
                    value = if value >= 0.5 { 0.0 } else { 1.0 };
                }
            } else {
                let centered = Layout::centered_and_justified(egui::Direction::LeftToRight);
                ui.allocate_ui_with_layout(control, centered, |ui| {
                    ui.set_min_size(control);
                    let shown = format_value(param, param.clamp(driven.unwrap_or(value)));
                    let shown = driven_text(ui, param, driven, shown);
                    egui::ComboBox::from_id_salt(("ear-choice", id.0, param.id))
                        .width(width - 6.0 * scale)
                        .selected_text(shown)
                        .show_ui(ui, |ui| {
                            for (choice, name) in param.choices.iter().enumerate() {
                                ui.selectable_value(&mut value, choice as f32, *name);
                            }
                        });
                });
            }
        });
        if value != before {
            self.set_param(id, index, param, value);
        }
        drawn.response.rect.center().x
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
        let mut removed = self.patch.remove_node(node).is_ok();
        // « Supprimer » sur un module de la sélection l'emporte entière.
        if std::mem::take(&mut self.remove_selection) && self.selected.contains(&node) {
            let others: Vec<(SnarlId, NodeId)> = snarl
                .node_ids()
                .map(|(id, &node)| (id, node))
                .filter(|(_, node)| self.selected.contains(node))
                .collect();
            for (id, node) in others {
                snarl.remove_node(id);
                removed |= self.patch.remove_node(node).is_ok();
            }
        }
        if removed {
            self.changes.push(Change::Structure);
        }
    }
}

impl SnarlViewer<NodeId> for Viewer<'_> {
    fn title(&mut self, node: &NodeId) -> String {
        self.patch.node(*node).map_or_else(String::new, |node| {
            node.label.clone().unwrap_or_else(|| default_title(node))
        })
    }

    fn show_header(
        &mut self,
        node: SnarlId,
        _inputs: &[InPin],
        _outputs: &[OutPin],
        ui: &mut Ui,
        scale: f32,
        snarl: &mut Snarl<NodeId>,
    ) {
        let id = snarl[node];
        let opacity = ui.opacity();
        self.dim(id, ui);
        self.show_title(id, ui);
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
        if has_presets(kind) {
            self.show_presets_menu(id, kind, ui);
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
        if kind == ModuleKind::Image
            && ui
                .small_button("Choisir…")
                .on_hover_text("Choisir le fichier de l'image (PNG, JPEG ou BMP)")
                .clicked()
        {
            *self.browse = Some(id);
        }
        self.show_link_menu(id, ui);
        // Les boutons d'un module coupé ou contourné restent bien visibles.
        ui.set_opacity(opacity);
        // Une annotation n'a rien à couper.
        if !matches!(kind, ModuleKind::Text | ModuleKind::Image) {
            self.show_switches(id, ui, scale);
        }
    }

    fn node_frame(
        &mut self,
        default: egui::Frame,
        node: SnarlId,
        _inputs: &[InPin],
        _outputs: &[OutPin],
        snarl: &Snarl<NodeId>,
    ) -> egui::Frame {
        let mut frame = self.ribbon_frame(default, snarl[node]);
        if !self.has_body(&snarl[node]) {
            // Sans corps, la dernière sortie serait sous la prise
            // « Couper », à cheval sur le bord bas. La marge suit l'échelle.
            frame.inner_margin.bottom = frame.inner_margin.bottom.saturating_mul(3);
        }
        frame
    }

    fn header_frame(
        &mut self,
        default: egui::Frame,
        node: SnarlId,
        _inputs: &[InPin],
        _outputs: &[OutPin],
        snarl: &Snarl<NodeId>,
    ) -> egui::Frame {
        // Le titre n'a pas de fond à lui : un filet, de la couleur du
        // ruban, le sépare du reste. Son cadre couvre celui du module, dont
        // il reprend le haut ; son bord bas, droit, fait le filet.
        let mut frame = self.ribbon_frame(default, snarl[node]);
        frame.fill = Color32::TRANSPARENT;
        frame.corner_radius.sw = 0;
        frame.corner_radius.se = 0;
        frame
    }

    fn inputs(&mut self, node: &NodeId) -> usize {
        self.patch.node(*node).map_or(0, |node| node.input_count())
    }

    fn outputs(&mut self, node: &NodeId) -> usize {
        self.patch.node(*node).map_or(0, |node| node.output_count())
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
        let opacity = ui.opacity();
        self.dim(id, ui);
        // Un mixeur ne montre que les entrées qui servent, au nom de ce
        // qui y est branché.
        let mixed = (self.kind(id) == Some(ModuleKind::Mixer) && input < MIXER_SLOTS)
            .then(|| self.mixer_name(id, input));
        let Some(node) = self.patch.node(id) else {
            return Jack::port(SignalKind::Audio, None, ValueKind::Continuous);
        };
        let Some(port) = node.input(input) else {
            return Jack::port(SignalKind::Audio, None, ValueKind::Continuous);
        };
        if input == node.mute_input() {
            // À l'aplomb du haut-parleur, même sur un module replié ; elle
            // reste vive quand elle coupe.
            ui.set_opacity(opacity);
            let level = pin_ref
                .remotes
                .iter()
                .filter_map(|remote| self.level(*snarl.get_node(remote.node)?, remote.output))
                .reduce(f32::max);
            let down = vec2(0.0, 1.0);
            let center = self.jacks.mute_center(id, scale);
            let mut jack = Jack {
                center: center.or(self.jacks.anchors.get(&id).copied()),
                hidden: center.is_none(),
                direction: Some(down),
                mute: true,
                ..Jack::port(port.kind, level, port.value)
            };
            self.decorate(&mut jack, id, true, input, &port, down, ui);
            return jack;
        }
        let group = node.kind == ModuleKind::SubPatch;
        let open = !node.collapsed;
        // Une prise de réglage, ou une entrée de contrôle d'un groupe, se
        // pose sur le bord bas : sa place est notée sous ce rang.
        let spot = if group {
            (port.kind == SignalKind::Control).then_some(input)
        } else {
            node.kind.param_of_input(input)
        };
        // Le câble prend le niveau de la sortie qui l'alimente.
        let level = pin_ref
            .remotes
            .iter()
            .filter_map(|remote| {
                let source = *snarl.get_node(remote.node)?;
                self.level(source, remote.output)
            })
            .reduce(f32::max);
        let left = vec2(-1.0, 0.0);
        let mut jack = match spot {
            None => match &mixed {
                Some(None) => Jack {
                    hidden: true,
                    ..Jack::port(port.kind, level, port.value)
                },
                Some(Some(name)) => {
                    port_label(ui, &clipped(name), scale);
                    Jack::port(port.kind, level, port.value)
                }
                None => {
                    port_label(ui, short_label(&port.label), scale);
                    Jack::port(port.kind, level, port.value)
                }
            },
            Some(spot) if open => {
                // Sur le bord bas, sous le réglage, ou sur le bord gauche
                // pour le bandeau de départ ; les câbles en partent à angle
                // droit.
                let anchor = self.jacks.anchors.get(&id).copied();
                let toward = self.jacks.toward(id, spot);
                let spot = self.jacks.center(id, spot);
                let center = anchor.zip(spot).map(|(anchor, spot)| anchor + spot * scale);
                Jack {
                    center: center.or(anchor),
                    hidden: center.is_none(),
                    direction: Some(toward),
                    ..Jack::port(port.kind, level, port.value)
                }
            }
            // Module replié : seules les prises câblées restent, à gauche.
            Some(_) if pin_ref.remotes.is_empty() => Jack {
                hidden: true,
                ..Jack::port(port.kind, level, port.value)
            },
            Some(_) => {
                port_label(ui, &format!("{} ∿", short_label(&port.label)), scale);
                Jack::port(port.kind, level, port.value)
            }
        };
        let toward = match spot {
            Some(spot) if open => self.jacks.toward(id, spot),
            _ => left,
        };
        self.decorate(&mut jack, id, true, input, &port, toward, ui);
        // Le son traverse un module contourné : ses broches restent vives.
        if self.passes(id, |(i, _)| i == input) {
            ui.set_opacity(opacity);
        }
        jack
    }

    #[allow(refining_impl_trait)]
    fn show_output(
        &mut self,
        pin_ref: &OutPin,
        ui: &mut Ui,
        scale: f32,
        snarl: &mut Snarl<NodeId>,
    ) -> Jack {
        let id = snarl[pin_ref.id.node];
        let output = pin_ref.id.output;
        let level = self.level(id, output);
        let opacity = ui.opacity();
        self.dim(id, ui);
        let Some(port) = self.patch.node(id).and_then(|node| node.output(output)) else {
            return Jack::port(SignalKind::Audio, None, ValueKind::Continuous);
        };
        port_label(ui, short_label(&port.label), scale);
        let mut jack = Jack::port(port.kind, level, port.value);
        // Une valeur de contrôle peut dépasser 1 sans rien saturer.
        jack.clipping = port.kind == SignalKind::Audio && self.clipping.contains(&(id, output));
        let right = vec2(1.0, 0.0);
        self.decorate(&mut jack, id, false, output, &port, right, ui);
        if self.passes(id, |(_, o)| o == output) {
            ui.set_opacity(opacity);
        }
        jack
    }

    fn has_body(&mut self, node: &NodeId) -> bool {
        self.patch
            .node(*node)
            .is_some_and(|node| has_controls(node.kind) && !node.collapsed)
    }

    fn final_node_rect(
        &mut self,
        node: SnarlId,
        ui_rect: Rect,
        _graph_rect: Rect,
        ui: &mut Ui,
        scale: f32,
        snarl: &mut Snarl<NodeId>,
    ) {
        let id = snarl[node];
        self.jacks.frames.push((id, ui_rect));
        self.draw_bypass_routes(id, ui.painter(), scale);
        if let Some(anchor) = self.jacks.anchors.get(&id) {
            let bottom = (ui_rect.bottom() - anchor.y) / scale;
            let left = (ui_rect.left() - anchor.x) / scale;
            self.jacks.bottoms.insert(id, bottom);
            self.jacks.lefts.insert(id, left);
        }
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
        self.dim(id, ui);
        // Sortie MIDI : l'instrument se choisit ici, ou sur l'appareil.
        let chosen_here = patch_node.param("choose").unwrap_or(0.0) < 0.5;
        // Le module « Son » ouvre aussi un fichier : rien n'y attend une
        // prise. Joué par des notes, il n'attend plus de départ.
        let recorded =
            !kind.records_its_sound() || kind == ModuleKind::Sound || patch_node.sample.is_some();
        let below = egui::Id::new(("ear-body-width", self.path.to_vec(), id.0));
        ui.vertical(|ui| {
            // La largeur mesurée à l'image précédente : le bandeau s'y
            // tient sans élargir le module de lui-même.
            let width = ui.data(|d| d.get_temp::<f32>(below)).unwrap_or(0.0);
            if kind.takes_cues() || kind.param_index("loop").is_some() {
                self.show_band(id, ui, scale, width);
            }
            let rest = ui.vertical(|ui| {
                match kind {
                    ModuleKind::Keyboard => {
                        self.show_device(id, kind, ui, scale);
                        self.show_keys(id, ui, scale);
                        self.show_take(id, ui);
                    }
                    ModuleKind::Output | ModuleKind::SurroundOutput => {
                        self.show_device(id, kind, ui, scale);
                    }
                    ModuleKind::SurroundRecorder => self.show_recorder(id, ui, scale),
                    // Le micro et l'enregistreur rejouent ce qu'ils ont
                    // enregistré : d'ici là, il n'y a rien à régler ni à lancer.
                    ModuleKind::Microphone | ModuleKind::Recorder => {
                        if kind == ModuleKind::Microphone {
                            self.show_device(id, kind, ui, scale);
                        }
                        self.show_recorder(id, ui, scale);
                        ui.scope(|ui| {
                            if !recorded {
                                ui.disable();
                            }
                            self.show_soundtrack(id, ui, scale);
                        });
                    }
                    ModuleKind::Transcriber => {
                        self.show_heard(id, ui, scale);
                        self.show_take(id, ui);
                    }
                    ModuleKind::Sampler => self.show_sample(id, ui, scale),
                    ModuleKind::Soundtrack => self.show_soundtrack(id, ui, scale),
                    ModuleKind::Sound => {
                        self.show_soundtrack(id, ui, scale);
                        self.show_sound_input(id, ui, scale);
                        self.show_sound_root(id, ui, scale);
                    }
                    ModuleKind::Instrument => self.show_instruments(id, ui),
                    ModuleKind::MidiInput => {
                        self.show_device(id, kind, ui, scale);
                        self.show_played(ui);
                        self.show_take(id, ui);
                    }
                    ModuleKind::MidiOutput => {
                        self.show_device(id, kind, ui, scale);
                        ui.add_enabled_ui(chosen_here, |ui| self.show_instruments(id, ui));
                    }
                    ModuleKind::PianoRoll => self.show_roll(id, ui, scale),
                    ModuleKind::SubPatch => self.show_subpatch(id, ui, scale),
                    ModuleKind::Scope => scope(ui, scale, self.scopes.get(&id).map(Vec::as_slice)),
                    ModuleKind::Meter => {
                        let level = self.level(id, 0).unwrap_or(0.0);
                        crate::meter::meter(ui, scale, id, level);
                    }
                    ModuleKind::Text => self.show_comment(id, ui, scale),
                    ModuleKind::Image => self.show_picture(id, ui, scale),
                    _ => {}
                }
                // Une annotation n'a ni réglages ni prises.
                if matches!(kind, ModuleKind::Text | ModuleKind::Image) {
                    return;
                }
                // Les réglages viennent en dernier, près de leurs prises.
                if kind.has_program() {
                    self.show_program(id, ui, scale);
                }
                // Le départ et la boucle sont dans le bandeau.
                let cued = kind.params().iter().position(|param| param.id == "cued");
                if kind == ModuleKind::Sequencer {
                    ui.horizontal_top(|ui| {
                        self.show_params(id, kind, 0..SEQUENCER_FIRST_STEP_PARAM, ui, scale);
                        // L'accord joué sur chaque pas, puis les pas.
                        let after_steps = SEQUENCER_FIRST_STEP_PARAM + 2 * SEQUENCER_STEPS;
                        let end = cued.unwrap_or(kind.params().len());
                        self.show_params(id, kind, after_steps..end, ui, scale);
                        self.show_steps(id, ui, scale);
                    });
                } else {
                    // Le choix de l'instrument a son menu, au-dessus.
                    // Les réglages d'un module « Phrases » sont près de son aperçu.
                    let has_menu = matches!(kind, ModuleKind::Instrument | ModuleKind::MidiOutput);
                    let first = match kind {
                        ModuleKind::Phrases => kind.params().len(),
                        _ => usize::from(has_menu),
                    };
                    let last = cued.unwrap_or(kind.params().len());
                    // La boucle est dans le bandeau.
                    let repeat = kind
                        .param_index("loop")
                        .filter(|_| kind != ModuleKind::Phrases);
                    if kind.plays_sound() {
                        // Début, durée et fondus se règlent en secondes, au-dessus.
                        // Le gain, la vitesse, puis la durée du rendu hors ligne
                        // d'un enregistreur : côte à côte, pour que leurs
                        // prises, à leur aplomb, ne se recouvrent pas.
                        let params = kind.params();
                        ui.horizontal_top(|ui| {
                            self.show_params(id, kind, 0..1, ui, scale);
                            for extra in ["speed", "fine", "render"] {
                                if let Some(index) = params.iter().position(|p| p.id == extra) {
                                    self.show_params(id, kind, index..index + 1, ui, scale);
                                }
                            }
                        });
                    } else {
                        match repeat {
                            Some(repeat) => {
                                ui.horizontal_top(|ui| {
                                    self.show_params(id, kind, first..repeat.max(first), ui, scale);
                                    self.show_params(id, kind, repeat + 1..last, ui, scale);
                                });
                            }
                            None => self.show_params(id, kind, first..last, ui, scale),
                        }
                    }
                }
                if kind.modulable_params().next().is_some() {
                    ui.add_space(BORDER_SPOT * scale);
                }
            });
            let wide = rest.response.rect.width() / scale;
            if ui.data(|d| d.get_temp::<f32>(below)) != Some(wide * scale) {
                ui.data_mut(|d| d.insert_temp(below, wide * scale));
                ui.ctx().request_repaint();
            }
        });
    }

    fn has_graph_menu(&mut self, _pos: Pos2, _snarl: &mut Snarl<NodeId>) -> bool {
        true
    }

    fn show_graph_menu(&mut self, pos: Pos2, ui: &mut Ui, _scale: f32, snarl: &mut Snarl<NodeId>) {
        if !self.selected.is_empty() {
            let label = format!("Grouper la sélection ({})", self.selected.len());
            if ui.button(label).clicked() {
                *self.group_action = Some(GroupAction::Group(self.selected.to_vec()));
                ui.close_menu();
            }
            ui.separator();
        }
        let paste = ui
            .add_enabled(self.clipboard.is_some(), egui::Button::new("Coller"))
            .on_hover_text(
                "Pose ici les modules copiés, avec leurs réglages et les câbles qui les relient.",
            )
            .on_disabled_hover_text(
                "Rien à coller : copiez d'abord un module, par son menu (clic droit).",
            );
        if paste.clicked() {
            *self.group_action = Some(GroupAction::Paste([pos.x, pos.y]));
            ui.close_menu();
        }
        ui.separator();
        ui.label("Ajouter un module");
        ui.separator();
        // Une famille par sous-menu, du son qui entre au son qui sort.
        let mut chosen = None;
        for category in ModuleCategory::ALL {
            ui.menu_button(category.label(), |ui| {
                for kind in category.kinds() {
                    if ui.button(kind.label()).clicked() {
                        chosen = Some(kind);
                    }
                }
            });
        }
        if ui.button(ModuleKind::SubPatch.label()).clicked() {
            chosen = Some(ModuleKind::SubPatch);
        }
        if let Some(kind) = chosen {
            let id = self.patch.add_node(kind, [pos.x, pos.y]);
            snarl.insert_node(pos, id);
            self.changes.push(Change::Structure);
            ui.close_menu();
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
        // Dans un groupe, d'abord : montrer la prise sur le groupe.
        if self.inside {
            let hint = "Montrer cette prise sur le groupe, du même côté : on pourra la câbler \
                        depuis l'extérieur.";
            if ui.button("Connecteur groupe").on_hover_text(hint).clicked() {
                let ports: Vec<(PortRef, bool)> = match src_pins {
                    AnyPins::Out(pins) => pins
                        .iter()
                        .filter_map(|&pin| Some((self.output_ref(snarl, pin)?, false)))
                        .collect(),
                    AnyPins::In(pins) => pins
                        .iter()
                        .filter_map(|&pin| Some((self.input_ref(snarl, pin)?, true)))
                        .collect(),
                };
                for (port, input) in ports {
                    match self.patch.expose(port, input) {
                        Ok(id) => {
                            self.changes.push(Change::Structure);
                            *self.status = Some(format!(
                                "Connecteur « {id} » ajouté : la prise est câblable depuis \
                                 l'extérieur du groupe."
                            ));
                        }
                        Err(error) => {
                            *self.status = Some(format!("Connecteur impossible : {error}."));
                        }
                    }
                }
                ui.close_menu();
                return;
            }
            ui.separator();
        }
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
        // Ce qu'on tape cherche parmi eux ; le champ garde le clavier tant
        // que le menu est ouvert.
        let mut search = WireSearch::current(ui.ctx()).unwrap_or_default();
        search.pass = ui.ctx().cumulative_pass_nr();
        let field = egui::TextEdit::singleline(&mut search.text)
            .hint_text(theme::hint("Taper pour chercher"))
            .desired_width(170.0);
        // Lue avant le champ, qui la prend pour lui.
        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
        let field = ui.add(field);
        if !field.has_focus() {
            field.request_focus();
        }
        let wanted_text = folded(search.text.trim());
        let mut chosen = None;
        if wanted_text.is_empty() {
            // Les modules qui conviennent, une famille par sous-menu, comme
            // dans le menu du fond : la liste entière déborderait de la
            // fenêtre.
            for category in ModuleCategory::ALL {
                let kinds: Vec<ModuleKind> = category
                    .kinds()
                    .filter(|kind| wanted.port_on(*kind).is_some())
                    .collect();
                if kinds.is_empty() {
                    continue;
                }
                ui.menu_button(category.label(), |ui| {
                    for kind in kinds {
                        if ui.button(kind.label()).clicked() {
                            chosen = Some(kind);
                        }
                    }
                });
            }
        } else {
            // Ceux dont le nom contient ce qui est tapé, à plat ; Entrée
            // prend le premier.
            let found: Vec<ModuleKind> = ModuleCategory::ALL
                .into_iter()
                .flat_map(|category| category.kinds())
                .filter(|kind| wanted.port_on(*kind).is_some())
                .filter(|kind| folded(kind.label()).contains(&wanted_text))
                .collect();
            if found.is_empty() {
                ui.weak("Aucun module de ce nom.");
            }
            for (rank, kind) in found.into_iter().enumerate() {
                if ui.button(kind.label()).clicked() || (rank == 0 && enter) {
                    chosen = Some(kind);
                }
            }
            ui.weak("Entrée : le premier. Échap : toute la liste.");
        }
        if chosen.is_some() {
            search.text.clear();
        }
        search.store(ui.ctx());
        if let Some(kind) = chosen {
            let id = self.patch.add_node(kind, [pos.x, pos.y]);
            let node = snarl.insert_node(pos, id);
            self.changes.push(Change::Structure);
            // La prise du même nom d'abord : « Gate » va sur « Gate ».
            let same = match src_pins {
                AnyPins::Out(pins) => pins
                    .first()
                    .and_then(|&pin| self.output_ref(snarl, pin))
                    .and_then(|from| kind.input_index(&from.port))
                    .filter(|&port| port < kind.inputs().len()),
                AnyPins::In(pins) => pins
                    .first()
                    .and_then(|&pin| self.input_ref(snarl, pin))
                    .and_then(|to| kind.output_index(&to.port)),
            };
            let port = same
                .filter(|&port| wanted.accepts(kind, port))
                .or_else(|| wanted.port_on(kind))
                .unwrap_or(0);
            // D'un panoramique 5.1 à une sortie ou un enregistreur 5.1, les
            // six canaux se branchent d'un coup.
            let source = match src_pins {
                AnyPins::Out([pin]) => Some(pin.node),
                _ => None,
            };
            if let Some(from) = source
                && matches!(
                    kind,
                    ModuleKind::SurroundOutput | ModuleKind::SurroundRecorder
                )
                && self.kind(snarl[from]) == Some(ModuleKind::SurroundPan)
            {
                for channel in 0..kind.inputs().len() {
                    let from = OutPinId {
                        node: from,
                        output: channel,
                    };
                    let to = InPinId {
                        node,
                        input: channel,
                    };
                    self.connect(&snarl.out_pin(from), &snarl.in_pin(to), snarl);
                }
                ui.close_menu();
                return;
            }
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
        snarl: &mut Snarl<NodeId>,
    ) {
        ui.set_min_width(170.0);
        // Le module et ceux qui sont sélectionnés avec lui.
        let id = snarl[node];
        let ids = if self.selected.contains(&id) {
            self.selected.to_vec()
        } else {
            vec![id]
        };
        let label = match ids.len() {
            1 => "Grouper".to_owned(),
            count => format!("Grouper ({count} modules)"),
        };
        if ui
            .button(label)
            .on_hover_text(
                "Mettre ces modules dans un groupe : les câbles qui en sortent \
                 deviennent ses connecteurs",
            )
            .clicked()
        {
            *self.group_action = Some(GroupAction::Group(ids.clone()));
            ui.close_menu();
        }
        if self.kind(id) == Some(ModuleKind::SubPatch) && ui.button("Dégrouper").clicked() {
            *self.group_action = Some(GroupAction::Ungroup(id));
            ui.close_menu();
        }
        ui.separator();
        self.show_panel_menu(id, &ids, ui);
        ui.separator();
        let label = match ids.len() {
            1 => "Copier".to_owned(),
            count => format!("Copier ({count} modules)"),
        };
        if ui
            .button(label)
            .on_hover_text(
                "Copie ces modules avec leurs réglages et les câbles qui les relient. \
                 « Coller » : clic droit sur le fond, ou Ctrl+V (⌘V).",
            )
            .clicked()
        {
            if let Some(clip) = self.patch.with_absolute_links(self.links).to_clip(&ids) {
                ui.ctx().copy_text(clip.clone());
                *self.clipboard = Some(clip);
            }
            ui.close_menu();
        }
        let label = match ids.len() {
            1 => "Supprimer".to_owned(),
            count => format!("Supprimer ({count} modules)"),
        };
        if ui.button(label).clicked() {
            *self.removal = Some(node);
            self.remove_selection = true;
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
        let notes = self.note_cables(&output, &input);
        match self.patch.connect(output, input) {
            Ok(()) => {
                self.mixers.clear();
                snarl.connect(from.id, to.id);
                // La hauteur d'un module qui joue des notes emmène son gate
                // et sa vélocité, si le module d'arrivée les attend aussi.
                for (source, target, out_rank, in_rank) in notes {
                    if self.patch.connect(source, target).is_ok() {
                        let out = OutPinId {
                            node: from.id.node,
                            output: out_rank,
                        };
                        let input = InPinId {
                            node: to.id.node,
                            input: in_rank,
                        };
                        snarl.connect(out, input);
                    }
                }
                self.changes.push(Change::Structure);
                *self.status = None;
                if let Some(to) = self.input_ref(snarl, to.id)
                    && self.pitch_warning(to.node, &to.port).is_some()
                {
                    *self.status = Some(
                        "Attention : deux sources de notes sur une même entrée « Hauteur » \
                         s'additionnent (survolez la prise entourée pour en savoir plus)."
                            .into(),
                    );
                }
            }
            Err(error) => *self.status = Some(format!("Connexion refusée : {error}.")),
        }
    }

    fn draw_background(
        &mut self,
        background: Option<&BackgroundPattern>,
        viewport: &Viewport,
        snarl_style: &SnarlStyle,
        style: &Style,
        painter: &Painter,
        _snarl: &Snarl<NodeId>,
    ) {
        if let Some(background) = background {
            background.draw(viewport, snarl_style, style, painter);
        }
    }

    fn is_backdrop(&mut self, node: &NodeId) -> bool {
        self.kind(*node) == Some(ModuleKind::Image)
    }

    fn draw_over_backdrop(&mut self, painter: &Painter, scale: f32) {
        // Les panneaux se dessinent ici, sous les modules et sur les images ;
        // leur place n'est connue qu'une fois les modules posés.
        let slot = painter.add(egui::Shape::Noop);
        self.panel_slot = Some((painter.clone(), slot, scale));
    }

    fn drop_wires_on_node(&mut self, node: SnarlId, pins: AnyPins, snarl: &mut Snarl<NodeId>) {
        // Sur un groupe : il s'ouvre, et le câble attend qu'on y choisisse
        // une prise.
        let Some(&group) = snarl.get_node(node) else {
            return;
        };
        if self.kind(group) != Some(ModuleKind::SubPatch) {
            return;
        }
        let (sources, output, kind): (Vec<PortRef>, _, _) = match pins {
            AnyPins::Out(pins) => (
                pins.iter()
                    .filter_map(|&pin| self.output_ref(snarl, pin))
                    .collect(),
                true,
                pins.first().and_then(|&pin| self.output_kind(snarl, pin)),
            ),
            AnyPins::In(pins) => (
                pins.iter()
                    .filter_map(|&pin| self.input_ref(snarl, pin))
                    .collect(),
                false,
                pins.first().and_then(|&pin| self.input_kind(snarl, pin)),
            ),
        };
        if let Some(kind) = kind.filter(|_| !sources.is_empty()) {
            *self.wire_into = Some(WireInto {
                group,
                sources,
                output,
                kind,
            });
        }
    }

    fn disconnect(&mut self, from: &OutPin, to: &InPin, snarl: &mut Snarl<NodeId>) {
        self.unplug(snarl, from.id, to.id);
        snarl.disconnect(from.id, to.id);
    }

    // egui-snarl appelle `drop_outputs` et `drop_inputs` sur un clic droit
    // sur une broche : on y ouvre le menu de la prise.

    fn drop_outputs(&mut self, pin: &OutPin, snarl: &mut Snarl<NodeId>) {
        if let Some(port) = self.output_ref(snarl, pin.id) {
            *self.pin_menu = Some(PinMenu {
                port,
                input: false,
                pos: None,
                fresh: true,
            });
        }
    }

    fn drop_inputs(&mut self, pin: &InPin, snarl: &mut Snarl<NodeId>) {
        if let Some(port) = self.input_ref(snarl, pin.id) {
            *self.pin_menu = Some(PinMenu {
                port,
                input: true,
                pos: None,
                fresh: true,
            });
        }
    }
}

/// Largeur de l'éditeur de programme.
const PROGRAM_WIDTH: f32 = 230.0;
/// Lignes montrées au plus par un champ de programme qui n'est pas étiré.
const PROGRAM_ROWS: usize = 12;
/// Côté de la poignée d'un champ de programme.
const PROGRAM_GRIP: f32 = 10.0;
/// Largeurs qu'une image peut prendre, en points à l'échelle 1.
const PICTURE_WIDTH: (f32, f32) = (40.0, 8000.0);

/// Poignée au coin bas droit de `field`, pour l'étirer.
fn corner_grip(ui: &mut Ui, key: (&str, u64), field: Rect, scale: f32) -> egui::Response {
    let size = egui::Vec2::splat(PROGRAM_GRIP) * scale;
    let rect = egui::Rect::from_min_size(field.max - size, size);
    let response = ui
        .interact(rect, ui.id().with(key), egui::Sense::click_and_drag())
        .on_hover_cursor(egui::CursorIcon::ResizeNwSe)
        .on_hover_text("Glisser : étirer · double-clic : taille automatique");
    let stroke = if response.hovered() || response.dragged() {
        ui.visuals().widgets.hovered.fg_stroke
    } else {
        ui.visuals().widgets.noninteractive.fg_stroke
    };
    // Trois traits en biais, comme la poignée d'une fenêtre.
    for step in 1..=3 {
        let offset = rect.width() * step as f32 / 3.5;
        ui.painter().line_segment(
            [
                egui::pos2(rect.max.x - offset, rect.max.y - 1.0),
                egui::pos2(rect.max.x - 1.0, rect.max.y - offset),
            ],
            stroke,
        );
    }
    response
}

/// Aide du langage des programmes.
const PATTERN_SYNTAX: &str = "Un cycle dure une mesure ; ses pas le partagent à parts égales.\n\
    c3 eb4 f#2 60 : des notes (octave 3 par défaut) ; ~ : un silence\n\
    [e3 g3] : deux notes dans un pas ; <c3 e3> : une par cycle\n\
    [c3,e3,g3] : un accord ; c3*2 : deux fois ; c3/2 : un cycle sur deux\n\
    c3!3 : répété trois fois ; c3@3 ou c3 _ _ : trois pas de long\n\
    c2(3,8) : rythme euclidien, 3 coups sur 8 pas\n\
    <c3@3 e3> : c3 tenu trois cycles ; {c3 e3 g3, c2 g2} : polymétrie\n\
    c3? : une fois sur deux, au hasard ; [c3 | e3] : l'un ou l'autre\n\
    c3:v0.5 : vélocité (sortie « Vélocité ») ; c3:d0.3 : durée, en part du pas\n\
    c3:x0.5:y-1 : réglages libres de -1 à 1 (sorties « X », « Y » et « Z »)\n\
    $theme : la phrase « theme » d'un module Phrases ; $theme+12 : transposée\n\
    // commentaire\n\
    Ctrl+Entrée (⌘+Entrée) ou un clic ailleurs : appliquer";

const PHRASES_SYNTAX: &str = "Des suites de notes nommées, que les motifs appellent.\n\
    theme: c4 e4 g4 c5 : une ligne « nom: » ouvre une phrase, jusqu'à la suivante\n\
    le texte d'une phrase s'écrit comme un motif, ou comme un rythme\n\
    dans un Motif : $theme la joue, $theme+12 la transpose, $theme*2 l'accélère\n\
    <$couplet $refrain> : dans une alternance, chaque phrase tient toutes ses mesures\n\
    basse: $theme-24 : une phrase peut en appeler une autre\n\
    // commentaire\n\
    Ctrl+Entrée (⌘+Entrée) ou un clic ailleurs : appliquer";

const PERCUSSION_SYNTAX: &str = "Un cycle dure une mesure ; ses pas le partagent à parts égales.\n\
    bd grosse caisse · sd caisse claire · rim cercle · cp claquement de mains\n\
    hh charleston fermé · oh ouvert · cr crash · rd ride\n\
    lt mt ht : toms · cb cloche · sh shaker · tb tambourin\n\
    bd [sd sd] : deux coups dans un pas ; hh*8 : huit coups ; ~ : un silence\n\
    bd sd, hh*8 : ensemble ; <bd cp> : un par mesure ; bd(3,8) : euclidien\n\
    hh? : une fois sur deux, au hasard ; [bd | cp] : l'un ou l'autre\n\
    bd:v0.5 : vélocité ; oh:d0.3 : résonance ; bd:3 : variante, de 0 à 7\n\
    $rythme : la phrase « rythme » d'un module Phrases\n\
    // commentaire\n\
    Ctrl+Entrée (⌘+Entrée) ou un clic ailleurs : appliquer";

const PROGRAM_SYNTAX: &str = "60 : une valeur tenue une mesure\n\
    60@20s, 60@8t, 60@2m : pendant 20 secondes, 8 temps, 2 mesures\n\
    >40@5s : rampe jusqu'à 40 en 5 secondes\n\
    90..140@2m : de 90 à 140 en deux mesures\n\
    [60@4t 120@4t]!8 : un groupe joué huit fois ; 60! : deux fois\n\
    // commentaire\n\
    Ctrl+Entrée (⌘+Entrée) ou un clic ailleurs : appliquer";

/// Mise en forme du texte d'un programme : les commentaires en retrait, le
/// segment joué en surbrillance, l'erreur soulignée.
pub(crate) fn program_job(
    ui: &Ui,
    text: &str,
    lit: &[std::ops::Range<usize>],
    headers: &[std::ops::Range<usize>],
    error: Option<std::ops::Range<usize>>,
    scale: f32,
) -> egui::text::LayoutJob {
    let visuals = ui.visuals();
    let font = egui::FontId::monospace(11.0 * scale);
    let comments: Vec<std::ops::Range<usize>> = {
        let mut ranges = Vec::new();
        let mut start = 0;
        for line in text.split_inclusive('\n') {
            if let Some(at) = line.find("//") {
                ranges.push(start + at..start + line.len());
            }
            start += line.len();
        }
        ranges
    };
    let mut cuts = vec![0, text.len()];
    for range in comments.iter().chain(lit).chain(headers).chain(&error) {
        cuts.push(range.start.min(text.len()));
        cuts.push(range.end.min(text.len()));
    }
    cuts.retain(|&cut| text.is_char_boundary(cut));
    cuts.sort_unstable();
    cuts.dedup();
    let inside = |ranges: &[std::ops::Range<usize>], at: usize| {
        ranges.iter().any(|r| r.start <= at && at < r.end)
    };
    let mut job = egui::text::LayoutJob::default();
    for pair in cuts.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        let mut format = egui::TextFormat::simple(font.clone(), visuals.text_color());
        if inside(&comments, start) {
            format.color = visuals.weak_text_color();
        }
        // L'en-tête d'une section, comme un titre.
        if inside(headers, start) {
            format.color = visuals.strong_text_color();
            format.underline = egui::Stroke::new(1.0, crate::theme::LINE);
        }
        // Ce qui joue en ce moment : en rouge.
        if inside(lit, start) {
            format.background = crate::theme::LIVE;
            format.color = crate::theme::BACKGROUND;
        }
        if inside(error.as_slice(), start) {
            format.color = visuals.error_fg_color;
            format.underline = egui::Stroke::new(1.0, visuals.error_fg_color);
        }
        job.append(&text[start..end], 0.0, format);
    }
    job
}
