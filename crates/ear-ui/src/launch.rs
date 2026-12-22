//! La « Box » : un bouton carré par groupe de pistes et par piste sans
//! groupe, à la manière d'une grille de lancement. Un clic tient le départ
//! du bouton : ses pistes partent au début de la mesure suivante et
//! reprennent tant qu'il est allumé ; un autre clic les arrête à la mesure
//! suivante.

use ear_patch::{BoxSlot, Patch, TrackKey};
use egui::{Align2, Color32, FontId, Rect, Sense, Stroke, Ui, pos2, vec2};

use crate::theme::{BACKGROUND, OFF, ribbon};
use crate::timeline::BoxItem;
use crate::{Change, PatchEditor};

/// Côté d'un bouton et écart entre deux, en points.
const SIDE: f32 = 96.0;
const GAP: f32 = 10.0;
/// Arrondi de ses coins.
const RADIUS: f32 = 8.0;

/// Range les boutons dans l'ordre choisi ; les autres suivent.
fn ordered(mut items: Vec<BoxItem>, order: &[BoxSlot]) -> Vec<BoxItem> {
    let rank = |item: &BoxItem| order.iter().position(|slot| *slot == item.slot);
    items.sort_by_key(|item| rank(item).unwrap_or(usize::MAX));
    items
}

/// Allume ou éteint le bouton : tient le départ de ses pistes, ou le lâche.
pub(crate) fn toggle(patch: &mut Patch, item: &BoxItem) {
    match &item.slot {
        BoxSlot::Group(id) => {
            patch.set_track_group_live(*id, !item.active);
        }
        BoxSlot::Track(key) => {
            patch.launch_track(key, !item.active);
            // Éteinte, la piste attend : sans cela elle tournerait en boucle,
            // et son réglage « Départ » ne la relance pas non plus.
            if item.active
                && let Some((id, path)) = key.split_last()
                && let Some(level) = patch.subpatch_mut(path)
            {
                let _ = level.set_param(*id, "cued", 1.0);
                let _ = level.set_param(*id, "start", 0.0);
            }
        }
    }
}

/// Case de la grille sous `at`, pour une grille de `columns` colonnes dont
/// le coin est `origin` : son rang, borné à `count` boutons.
fn cell_at(at: egui::Pos2, origin: egui::Pos2, columns: usize, count: usize) -> usize {
    let step = SIDE + GAP;
    let column = ((at.x - origin.x) / step).floor().max(0.0) as usize;
    let row = ((at.y - origin.y) / step).floor().max(0.0) as usize;
    (row * columns + column.min(columns - 1)).min(count.saturating_sub(1))
}

/// Une piste du morceau, telle que la frise et la « Box » la montrent.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackInfo {
    /// Les groupes de modules à traverser, puis le module.
    pub key: TrackKey,
    pub title: String,
    /// Son groupe de pistes, si elle en a un.
    pub group: Option<u32>,
    /// Elle attend son départ pour jouer.
    pub waits: bool,
    /// Mesures où son propre départ est donné.
    pub cues: String,
    /// Son bouton de la « Box » est allumé : le sien, ou celui de son groupe.
    pub lit: bool,
    pub muted: bool,
}

/// Un bouton de la « Box », pour qui la montre ailleurs que dans la fenêtre
/// (une surface de contrôle, par exemple).
#[derive(Clone, Debug, PartialEq)]
pub struct BoxButton {
    /// Ce que le bouton lance : un groupe de pistes, ou une piste seule.
    pub slot: BoxSlot,
    pub title: String,
    /// Nombre de pistes lancées par le bouton.
    pub tracks: usize,
    /// Son départ est tenu : le bouton est allumé.
    pub lit: bool,
    pub muted: bool,
    /// Couleur de son ruban, celle de ses pistes dans la frise : rouge,
    /// vert, bleu.
    pub color: [u8; 3],
}

impl PatchEditor {
    /// Les boutons de la « Box », dans l'ordre où elle les range.
    pub fn box_buttons(&mut self, patch: &Patch) -> Vec<BoxButton> {
        let items = ordered(self.box_items(patch), patch.box_order());
        let button = |item: BoxItem| BoxButton {
            slot: item.slot,
            title: item.title,
            tracks: item.tracks,
            lit: item.active,
            muted: item.muted,
            color: {
                let color = ribbon(item.ribbon);
                [color.r(), color.g(), color.b()]
            },
        };
        items.into_iter().map(button).collect()
    }

    /// Les pistes du morceau, dans l'ordre de la frise.
    pub fn track_infos(&mut self, patch: &Patch) -> Vec<TrackInfo> {
        let items = self.box_items(patch);
        let lit = |slot: BoxSlot| items.iter().any(|item| item.slot == slot && item.active);
        let mut infos = Vec::new();
        for (key, title, muted) in self.track_titles(patch) {
            let Some(node) = patch.track_node(&key) else {
                continue;
            };
            let group = patch.group_of_track(&key).map(|group| group.id);
            infos.push(TrackInfo {
                title,
                group,
                waits: node.is_cued(),
                cues: node.cues().write(),
                lit: match group {
                    Some(id) => lit(BoxSlot::Group(id)),
                    None => lit(BoxSlot::Track(key.clone())),
                },
                muted,
                key,
            });
        }
        infos
    }

    /// Allume ou éteint le bouton `slot` de la « Box », comme un clic.
    /// Renvoie `false` si ce bouton n'existe pas.
    pub fn set_box_button(&mut self, patch: &mut Patch, slot: &BoxSlot, on: bool) -> bool {
        let items = self.box_items(patch);
        let Some(item) = items.iter().find(|item| item.slot == *slot) else {
            return false;
        };
        if item.active != on {
            toggle(patch, item);
        }
        true
    }
}

impl PatchEditor {
    /// Dessine la « Box ». À appeler avant [`PatchEditor::show`], dans son
    /// propre panneau.
    pub fn launch_box(&mut self, ui: &mut Ui, patch: &mut Patch) -> Vec<Change> {
        let mut changes = Vec::new();
        // Comme la frise : ce que la « Box » change au patch ne doit pas
        // faire croire à `show` qu'il a changé sans lui.
        let synced = *patch == self.mirror;
        let items = ordered(self.box_items(patch), patch.box_order());
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Box").strong());
            ui.weak("Cliquer : lancer à la prochaine mesure, ou arrêter. Glisser : ranger.");
        });
        if items.is_empty() {
            ui.weak(
                "Aucune piste : ajoutez un module « Motif », « Percussions », « Piano roll », \
                 « Séquenceur » ou « Bande son ».",
            );
            return changes;
        }
        let mut clicked = None;
        let mut moved = None;
        egui::ScrollArea::vertical()
            .id_salt("ear-box")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let step = SIDE + GAP;
                let columns = (((ui.available_width() + GAP) / step).floor() as usize).max(1);
                let rows = items.len().div_ceil(columns);
                let size = vec2(columns as f32 * step, rows as f32 * step);
                let (area, _) = ui.allocate_exact_size(size, Sense::hover());
                let cell = |rank: usize| {
                    let (row, column) = (rank / columns, rank % columns);
                    let corner = area.min + vec2(column as f32 * step, row as f32 * step);
                    Rect::from_min_size(corner, vec2(SIDE, SIDE))
                };
                // Un bouton qu'on déplace : les autres lui font place.
                let mut dragged = None;
                let mut responses = Vec::new();
                for (rank, item) in items.iter().enumerate() {
                    let id = ui.id().with(("ear-box-button", format!("{:?}", item.slot)));
                    let response = ui.interact(cell(rank), id, Sense::click_and_drag());
                    if response.dragged() || response.drag_stopped() {
                        let at = response.interact_pointer_pos();
                        let target = at.map(|at| cell_at(at, area.min, columns, items.len()));
                        dragged = Some((rank, target.unwrap_or(rank), at));
                        if response.drag_stopped() {
                            moved = Some((rank, target.unwrap_or(rank)));
                        }
                    }
                    if response.clicked() {
                        clicked = Some(rank);
                    }
                    responses.push(response);
                }
                let mut shown: Vec<usize> = (0..items.len()).collect();
                if let Some((from, to, _)) = dragged {
                    let rank = shown.remove(from);
                    shown.insert(to, rank);
                }
                for (place, &rank) in shown.iter().enumerate() {
                    if dragged.is_some_and(|(from, ..)| from == rank) {
                        continue;
                    }
                    let hovered = dragged.is_none() && responses[rank].hovered();
                    paint_button(ui, cell(place), &items[rank], hovered, false);
                }
                if let Some((from, _, Some(at))) = dragged {
                    let rect = Rect::from_center_size(at, vec2(SIDE, SIDE));
                    paint_button(ui, rect, &items[from], true, true);
                }
                for (rank, response) in responses.into_iter().enumerate() {
                    let item = &items[rank];
                    let what = match item.tracks {
                        1 => format!("« {} »", item.title),
                        count => format!("« {} » ({count} pistes)", item.title),
                    };
                    let action = match item.active {
                        true => "l'arrêter au début de la prochaine mesure",
                        false => {
                            "le lancer au début de la prochaine mesure ; il reprend tant que \
                             le bouton est allumé"
                        }
                    };
                    response.on_hover_text(format!(
                        "{what}. Cliquer : {action}. Glisser : déplacer le bouton."
                    ));
                }
            });
        if let Some(rank) = clicked {
            toggle(patch, &items[rank]);
            changes.push(Change::Structure);
        }
        let mut reordered = false;
        if let Some((from, to)) = moved
            && from != to
        {
            let mut order: Vec<BoxSlot> = items.iter().map(|item| item.slot.clone()).collect();
            let slot = order.remove(from);
            order.insert(to, slot);
            patch.set_box_order(order);
            reordered = true;
        }
        if synced && (reordered || !changes.is_empty()) {
            self.mirror = patch.clone();
        }
        changes
    }
}

/// Dessine un bouton, à la couleur de son ruban : plein quand son départ
/// est tenu, cerné sinon, et gris quand ses pistes sont coupées.
fn paint_button(ui: &Ui, rect: Rect, item: &BoxItem, hovered: bool, lifted: bool) {
    let visuals = ui.visuals();
    let painter = ui.painter();
    let group = matches!(item.slot, BoxSlot::Group(_));
    let color = match item.muted {
        true => OFF,
        false => ribbon(item.ribbon),
    };
    let lit = item.active && !item.muted;
    let fill = match (lit, hovered) {
        (true, true) => color,
        (true, false) => color.gamma_multiply(0.92),
        (false, true) => visuals.widgets.inactive.bg_fill,
        (false, false) => BACKGROUND,
    };
    if lifted {
        painter.rect_filled(
            rect.translate(vec2(2.0, 4.0)),
            RADIUS,
            Color32::from_black_alpha(90),
        );
    }
    painter.rect_filled(rect, RADIUS, fill);
    let edge = Stroke::new(2.0, color);
    painter.rect_stroke(rect, RADIUS, edge, egui::StrokeKind::Inside);
    let (ink, faint) = match (lit, item.muted) {
        (true, _) => (BACKGROUND, BACKGROUND.lerp_to_gamma(color, 0.16)),
        (false, true) => (visuals.weak_text_color(), visuals.weak_text_color()),
        (false, false) => (visuals.text_color(), visuals.weak_text_color()),
    };
    // En haut à gauche : un disque et son triangle quand le bouton joue.
    if lit {
        let center = rect.left_top() + vec2(17.0, 17.0);
        painter.circle_filled(center, 8.0, ink);
        let at = |x: f32, y: f32| center + vec2(x, y);
        painter.add(egui::Shape::convex_polygon(
            vec![at(-2.5, -4.0), at(4.0, 0.0), at(-2.5, 4.0)],
            color,
            Stroke::NONE,
        ));
    }
    // En bas : le nom, sur plusieurs lignes s'il le faut, puis ce que le
    // bouton lance.
    let what = match (item.muted, group, item.tracks) {
        (true, ..) => "coupée".to_owned(),
        (false, false, _) => "Piste".to_owned(),
        (false, true, 1) => "Groupe · 1 piste".to_owned(),
        (false, true, count) => format!("Groupe · {count} pistes"),
    };
    let small = FontId::proportional(10.5);
    let bottom = rect.bottom() - 8.0;
    painter.text(
        pos2(rect.left() + 9.0, bottom),
        Align2::LEFT_BOTTOM,
        what,
        small,
        faint,
    );
    let font = FontId::proportional(13.0);
    let mut job = egui::text::LayoutJob::simple(item.title.clone(), font, ink, rect.width() - 16.0);
    // Des pistes coupées : le nom barré.
    if item.muted {
        for section in &mut job.sections {
            section.format.strikethrough = Stroke::new(1.0, ink);
        }
    }
    let galley = painter.layout_job(job);
    let clip = painter.with_clip_rect(rect.shrink(5.0));
    let top = (bottom - 15.0 - galley.size().y).max(rect.top() + 5.0);
    clip.galley(pos2(rect.left() + 9.0, top), galley, ink);
}
