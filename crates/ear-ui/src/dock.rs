//! La zone des notes : le tiers bas de l'écran, fixe, où s'ouvrent les notes
//! des motifs et des phrases ([`crate::motif`]). Plusieurs modules ouverts s'y
//! partagent la largeur, côte à côte dans l'ordre d'ouverture : rien ne se
//! recouvre. La dernière colonne touchée est entourée, et c'est elle
//! qu'Échap ferme.

use std::collections::HashMap;

use ear_patch::{Form, ModuleKind, NodeId, Patch};
use egui::{Color32, Id, Key, Modifiers, Order, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use crate::motif::{self, MotifAction, Target};
use crate::viewer::{MotifHost, default_title, phrase_player};
use crate::{Change, PatchEditor, typing};

/// Marge autour de la zone, et entre ses colonnes.
const MARGIN: f32 = 6.0;

/// Notes ouvertes d'un module.
#[derive(Clone, Debug)]
struct Pane {
    /// Mémoire d'egui du texte du module : son brouillon, et de là son champ
    /// et l'éditeur de ses notes.
    module: Id,
    path: Vec<NodeId>,
    node: NodeId,
    /// Rang du texte montré (voir [`ear_patch::motif_section_at`]).
    rank: usize,
    /// Quand on l'a touchée : la plus grande est la dernière.
    touched: u64,
}

/// Les notes ouvertes, dans l'ordre d'ouverture.
#[derive(Default)]
pub(crate) struct Dock {
    panes: Vec<Pane>,
    clock: u64,
}

impl Dock {
    /// Rang du texte que montrent les notes du module `module`, si elles sont
    /// ouvertes.
    pub(crate) fn rank(&self, module: Id) -> Option<usize> {
        let pane = self.panes.iter().find(|pane| pane.module == module)?;
        Some(pane.rank)
    }

    /// Montre le texte de rang `rank` du module, ses notes étant ouvertes.
    pub(crate) fn show_rank(&mut self, module: Id, rank: usize) {
        if let Some(pane) = self.panes.iter_mut().find(|pane| pane.module == module) {
            pane.rank = rank;
        }
    }

    /// Ouvre les notes du module `node` du niveau `path`, ou y revient.
    pub(crate) fn open(&mut self, module: Id, path: &[NodeId], node: NodeId, rank: usize) {
        if self.rank(module).is_none() {
            self.panes.push(Pane {
                module,
                path: path.to_vec(),
                node,
                rank,
                touched: 0,
            });
        }
        self.show_rank(module, rank);
        self.touch(module);
    }

    fn touch(&mut self, module: Id) {
        if let Some(pane) = self.panes.iter_mut().find(|pane| pane.module == module) {
            self.clock += 1;
            pane.touched = self.clock;
        }
    }

    pub(crate) fn close(&mut self, module: Id) {
        self.panes.retain(|pane| pane.module != module);
    }

    /// Ne garde que les notes des modules que `new` a à la même place, avec
    /// le même genre et le même nom que dans `old`.
    pub(crate) fn keep_same(&mut self, old: &Patch, new: &Patch) {
        self.panes.retain(|pane| {
            let found = |patch: &Patch| {
                let node = patch.subpatch(&pane.path)?.node(pane.node)?;
                Some((node.kind, node.label.clone()))
            };
            let before = found(old);
            before.is_some() && before == found(new)
        });
    }

    /// Tout refermer : on change de projet.
    pub(crate) fn clear(&mut self) {
        self.panes.clear();
    }

    /// La dernière touchée des notes du niveau `path`.
    fn last(&self, path: &[NodeId]) -> Option<Id> {
        let here = self.panes.iter().filter(|pane| pane.path == path);
        here.max_by_key(|pane| pane.touched).map(|pane| pane.module)
    }
}

/// La place de la zone des notes dans l'écran `screen`.
pub(crate) fn zone(screen: Rect) -> Rect {
    let top = screen.bottom() - (screen.height() / 3.0).round();
    Rect::from_min_max(pos2(screen.left(), top), screen.max).shrink(MARGIN)
}

impl PatchEditor {
    /// Ferme les notes du module `module` : le clavier passe aux notes
    /// touchées avant elles, ou à défaut revient à son texte.
    fn close_notes(&mut self, ui: &Ui, module: Id) {
        self.notes.close(module);
        match self.notes.last(&self.path) {
            Some(next) => motif::focus(ui, next.with("motif")),
            None => ui.memory_mut(|m| m.request_focus(module.with("edit"))),
        }
        ui.ctx().request_repaint();
    }

    /// La zone des notes du niveau affiché. `escape` : Échap n'est pris par
    /// rien d'autre.
    pub(crate) fn show_notes(
        &mut self,
        ui: &mut Ui,
        patch: &mut Patch,
        (form, ribbons): (&Form, &HashMap<NodeId, Color32>),
        escape: bool,
        changes: &mut Vec<Change>,
    ) {
        // Les notes d'un module supprimé se ferment avec lui.
        self.notes.panes.retain(|pane| {
            let node = patch
                .subpatch(&pane.path)
                .and_then(|level| level.node(pane.node));
            node.is_some_and(|n| matches!(n.kind, ModuleKind::Pattern | ModuleKind::Phrases))
        });
        let Some(last) = self.notes.last(&self.path) else {
            return;
        };
        // Un champ de texte garde son Échap, y compris celui qui vient de
        // lui faire quitter le clavier.
        if escape
            && !self.was_typing
            && !typing(ui.ctx())
            && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.close_notes(ui, last);
        }
        let Some(last) = self.notes.last(&self.path) else {
            return;
        };
        let here: Vec<Pane> = self
            .notes
            .panes
            .iter()
            .filter(|pane| pane.path == self.path)
            .cloned()
            .collect();
        let zone = zone(ui.ctx().screen_rect());
        let count = here.len() as f32;
        let width = (zone.width() - MARGIN * (count - 1.0)) / count;
        let mut actions = Vec::new();
        egui::Area::new(Id::new("ear-notes-dock"))
            .order(Order::Middle)
            .fixed_pos(zone.min)
            .fade_in(false)
            .show(ui.ctx(), |ui| {
                // La zone retient le pointeur : rien ne passe au plan de
                // travail qu'elle recouvre.
                ui.allocate_exact_size(zone.size(), Sense::click_and_drag());
                for (rank, pane) in here.iter().enumerate() {
                    let left = zone.left() + rank as f32 * (width + MARGIN);
                    let column =
                        Rect::from_min_size(pos2(left, zone.top()), vec2(width, zone.height()));
                    let Some(level) = patch.subpatch(&pane.path) else {
                        continue;
                    };
                    let Some(node) = level.node(pane.node) else {
                        continue;
                    };
                    let accent = ribbons.get(&pane.node).copied();
                    let accent = accent.unwrap_or(crate::theme::INK);
                    let visuals = ui.visuals();
                    let outline = match pane.module == last {
                        true => Stroke::new(3.0, accent),
                        false => visuals.widgets.noninteractive.bg_stroke,
                    };
                    ui.painter().rect(
                        column,
                        8.0,
                        visuals.window_fill(),
                        outline,
                        StrokeKind::Inside,
                    );
                    let mut inside = ui.new_child(
                        egui::UiBuilder::new()
                            .id_salt(pane.module)
                            .max_rect(column.shrink(8.0)),
                    );
                    inside.set_clip_rect(column);
                    let phrases = node.kind == ModuleKind::Phrases;
                    let program = node.program();
                    let listening = self.listening.as_ref().filter(|listening| {
                        listening.path == pane.path
                            && listening.node == pane.node
                            && listening.sound.is_none()
                            && listening.proposal.is_none()
                            && listening.composition.is_none()
                    });
                    let host = MotifHost {
                        patch: level,
                        id: pane.node,
                        text: program,
                        rank: pane.rank,
                        seed: match phrases {
                            true => 0,
                            false => node.param("seed").unwrap_or(0.0).max(0.0) as u64,
                        },
                        form,
                        position: self.pattern_positions.get(&pane.node).copied(),
                        heard: listening
                            .zip(self.audition_playhead)
                            .map(|(l, beats)| (l.name.as_str(), beats, l.audition.looping)),
                    };
                    let name = node.label.clone().unwrap_or_else(|| default_title(node));
                    let sections = !ear_patch::pattern_sections(program).blocks.is_empty();
                    let editor = pane.module.with("motif");
                    let action =
                        motif::motif_editor(&mut inside, editor, &host, &name, sections, accent);
                    if let Some(action) = action {
                        // Une phrase jouée par un motif câblé qui l'appelle ;
                        // un motif joue la note lui-même.
                        let player = match (&action, phrases) {
                            (MotifAction::Sound(note), true) => {
                                phrase_player(level, program, pane.rank, *note)
                            }
                            (MotifAction::Sound(note), false) => Some((pane.node, *note)),
                            _ => None,
                        };
                        actions.push((pane.clone(), action, player));
                    }
                    let touched = ui.rect_contains_pointer(column)
                        && ui.input(|i| {
                            i.pointer.any_pressed()
                                || i.zoom_delta() != 1.0
                                || i.raw_scroll_delta != egui::Vec2::ZERO
                        });
                    if touched && pane.module != last {
                        self.notes.touch(pane.module);
                        ui.ctx().request_repaint();
                    }
                }
            });
        for (pane, action, player) in actions {
            match action {
                MotifAction::Apply(target, text) => {
                    let written = match target {
                        Target::Own => pane.node,
                        Target::Phrases(module) => module,
                    };
                    let applied = patch
                        .subpatch_mut(&pane.path)
                        .is_some_and(|level| level.set_program(written, text).is_ok());
                    if applied {
                        // Le champ du module montre ce qui vient d'être écrit.
                        if written == pane.node {
                            ui.data_mut(|d| d.remove::<String>(pane.module));
                        }
                        changes.push(Change::Structure);
                    }
                }
                MotifAction::Sound(_) => {
                    if let Some((node, note)) = player {
                        changes.push(Change::Sound { node, note });
                    }
                }
                MotifAction::Text => {
                    ui.memory_mut(|m| m.request_focus(pane.module.with("edit")));
                }
                MotifAction::Close => self.close_notes(ui, pane.module),
            }
        }
    }
}
