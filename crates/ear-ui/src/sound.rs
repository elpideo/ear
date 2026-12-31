//! « Bande son » : les fichiers lus pour l'éditeur, l'écoute d'une bande
//! seule et la fenêtre où l'on règle son début, sa fin et ses fondus.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use ear_patch::{
    Audition, AuditionSound, Links, ModuleKind, Node, NodeId, Patch, PortRef, SoundRegion,
};
use egui::{Align2, Color32, FontId, Rect, Sense, Stroke, Ui, pos2, vec2};

use crate::theme::INK;
use crate::{Change, Listening, PatchEditor};

/// Un fichier lu, ou la raison pour laquelle il ne se lit pas.
pub(crate) type SoundFile = Result<Arc<ear_sound::Loaded>, String>;

/// Fichiers des bandes son du patch, lus en arrière-plan : un long fichier
/// ne fige pas l'éditeur.
#[derive(Default)]
pub(crate) struct Sounds {
    ready: HashMap<String, SoundFile>,
    /// Fichiers dont la lecture est demandée.
    asked: HashSet<String>,
    /// Ce que les lectures finies ont rendu.
    arrived: Arc<Mutex<Vec<(String, SoundFile)>>>,
    /// Dossiers dont partent les liens.
    links: Links,
}

/// Fichiers des bandes son de `patch` et de ses groupes.
fn files(patch: &Patch, out: &mut HashSet<String>) {
    for node in patch.nodes() {
        if let Some(inner) = node.inner() {
            files(inner, out);
        }
        if node.kind.plays_sound()
            && let Some(file) = &node.sample
        {
            out.insert(file.clone());
        }
    }
}

impl Sounds {
    /// Dit d'où partent les liens : ce qui a été lu est oublié, un même
    /// lien pouvant désigner un autre fichier.
    pub fn set_links(&mut self, links: &Links) {
        if self.links != *links {
            *self = Self {
                links: links.clone(),
                ..Self::default()
            };
        }
    }

    /// Demande la lecture des fichiers que le patch utilise, oublie les
    /// autres et range ceux qui sont arrivés. Renvoie `true` s'il en est
    /// arrivé.
    pub fn follow(&mut self, patch: &Patch, ctx: &egui::Context) -> bool {
        let mut used = HashSet::new();
        files(patch, &mut used);
        self.ready.retain(|file, _| used.contains(file));
        self.asked.retain(|file| used.contains(file));
        let fresh: Vec<(String, SoundFile)> = {
            let mut arrived = self.arrived.lock().unwrap_or_else(|e| e.into_inner());
            arrived.drain(..).collect()
        };
        let mut changed = false;
        for (file, sound) in fresh {
            if used.contains(&file) {
                self.ready.insert(file, sound);
                changed = true;
            }
        }
        for file in used {
            if self.ready.contains_key(&file) || !self.asked.insert(file.clone()) {
                continue;
            }
            let (arrived, ctx) = (self.arrived.clone(), ctx.clone());
            let path = self.links.resolve(&file);
            std::thread::spawn(move || {
                let sound = ear_sound::load(&path);
                arrived
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push((file, sound));
                ctx.request_repaint();
            });
        }
        changed
    }

    /// Le fichier `file`, s'il est lu : le son, ou pourquoi il manque.
    pub fn get(&self, file: &str) -> Option<&SoundFile> {
        self.ready.get(file)
    }

    /// Le son du module, s'il est lu.
    pub fn of(&self, node: &Node) -> Option<&Arc<ear_sound::Loaded>> {
        self.get(node.sample.as_deref()?)?.as_ref().ok()
    }

    /// Durée du fichier du module, en secondes, s'il est lu.
    pub fn seconds(&self, node: &Node) -> Option<f64> {
        self.of(node).map(|loaded| loaded.sound.seconds())
    }

    /// Range un son déjà lu, sans passer par un fichier.
    #[cfg(test)]
    pub fn insert(&mut self, file: &str, sound: ear_sound::Sound) {
        let peaks = sound.peaks();
        let loaded = Arc::new(ear_sound::Loaded { sound, peaks });
        self.asked.insert(file.to_owned());
        self.ready.insert(file.to_owned(), Ok(loaded));
    }
}

/// Ce que l'écoute joue d'une bande son.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SoundPlay {
    /// La partie réglée, avec ses fondus : ce que le morceau en jouera.
    Result,
    /// Le fichier, depuis cet instant, en secondes.
    From(f64),
    /// Un court instant du fichier, pendant qu'on fait glisser la bande.
    Grain(f64),
}

/// Durée d'un instant joué en faisant glisser la bande, en secondes, et
/// l'écart entre deux, pour le temps de l'éditeur.
const GRAIN: f64 = 0.14;
const GRAIN_EVERY: f64 = 0.07;

/// Petit patch qui joue la bande son `node` du niveau `path`, seule ;
/// `file` : la durée de son fichier, en secondes.
pub(crate) fn sound_audition(
    patch: &Patch,
    path: &[NodeId],
    node: NodeId,
    play: SoundPlay,
    file: f64,
) -> Option<Audition> {
    let source = patch.subpatch(path)?.node(node)?;
    let region = source.sound_region(Some(file))?;
    let level = source.param("level").unwrap_or(1.0);
    // Le résultat s'écoute à sa vitesse ; le fichier, à la sienne.
    let speed = match play {
        SoundPlay::Result => region.speed,
        SoundPlay::From(_) | SoundPlay::Grain(_) => 1.0,
    };
    let (offset, length, fade_in, fade_out) = match play {
        SoundPlay::Result => (region.skip, region.length, region.fade_in, region.fade_out),
        SoundPlay::From(at) => (at.max(0.0), (file - at.max(0.0)).max(0.0), 0.0, 0.0),
        SoundPlay::Grain(at) => (at.max(0.0), GRAIN, 0.01, 0.05),
    };
    let mut out = Patch::new();
    out.set_time_signature(patch.time_signature());
    out.set_tempo(patch.tempo());
    let track = out.add_node(ModuleKind::Soundtrack, [0.0, 0.0]);
    out.set_sample(track, source.sample.clone()).ok()?;
    let settings = [
        ("level", f64::from(level)),
        ("offset", offset),
        ("length", length),
        ("fade_in", fade_in),
        ("fade_out", fade_out),
        ("speed", speed),
    ];
    for (param, value) in settings {
        out.set_param(track, param, value as f32).ok()?;
    }
    let output = out.add_node(ModuleKind::Output, [400.0, 0.0]);
    for (from, to) in [("out", "in"), ("right", "right")] {
        out.connect(PortRef::new(track, from), PortRef::new(output, to))
            .ok()?;
    }
    Some(Audition {
        length: length / speed * f64::from(patch.tempo()) / 60.0,
        patch: out,
        sound: AuditionSound::File,
        looping: false,
    })
}

/// Fenêtre d'édition d'une bande son.
pub(crate) struct SoundWindow {
    /// Niveau du module, puis le module.
    pub path: Vec<NodeId>,
    pub node: NodeId,
    /// Instant du fichier sous la tête de lecture, en secondes.
    center: f64,
    /// Points d'écran par seconde.
    zoom: f32,
    /// Dernier instant joué en glissant, au temps de l'éditeur.
    grain_at: f64,
}

impl SoundWindow {
    /// Place la tête de lecture à cet instant du fichier.
    #[cfg(test)]
    pub fn set_center(&mut self, seconds: f64) {
        self.center = seconds;
    }
}

/// Taille de la bande dessinée, en points.
const STRIP: egui::Vec2 = vec2(640.0, 132.0);
/// Limites du grossissement, en points par seconde.
const ZOOM: (f32, f32) = (1.0, 6000.0);

/// Durée en secondes, à lire : `1:02,350`.
pub(crate) fn clock(seconds: f64) -> String {
    let sign = if seconds < 0.0 { "−" } else { "" };
    let seconds = seconds.abs();
    let minutes = (seconds / 60.0).floor();
    let rest = format!("{:06.3}", seconds - minutes * 60.0).replace('.', ",");
    format!("{sign}{minutes:.0}:{rest}")
}

/// Ce que la fenêtre demande, une fois dessinée.
enum Action {
    Toggle(SoundPlay),
    Grain,
    Start,
    End,
    Set(&'static str, f64),
}

impl PatchEditor {
    /// Lance l'écoute de la bande son `node` du niveau `path`. Renvoie
    /// `false` si son fichier n'est pas lu.
    pub(crate) fn play_sound(
        &mut self,
        path: &[NodeId],
        node: NodeId,
        play: SoundPlay,
        patch: &Patch,
    ) -> bool {
        let file = patch.subpatch(path).and_then(|level| level.node(node));
        let Some(seconds) = file.and_then(|node| self.sounds.seconds(node)) else {
            return false;
        };
        let Some(audition) = sound_audition(patch, path, node, play, seconds) else {
            return false;
        };
        self.audition_run += 1;
        self.audition_playhead = None;
        self.audition_dirty = true;
        self.listening = Some(Listening {
            path: path.to_vec(),
            node,
            name: String::new(),
            audition,
            sound: Some(play),
            note: None,
            proposal: None,
            composition: None,
        });
        true
    }

    /// Fait entendre au piano la note `note`, celle sur laquelle le module
    /// « Son » `node` du niveau affiché est calé ; ou l'arrête.
    pub(crate) fn toggle_note(&mut self, node: NodeId, note: u8, patch: &Patch) {
        let same = |l: &Listening| l.path == self.path && l.node == node && l.note == Some(note);
        let stop = self.listening.as_ref().is_some_and(same);
        self.stop_audition();
        self.audition_dirty = true;
        if stop {
            return;
        }
        if let Some(audition) = patch.note_audition(note) {
            self.audition_run += 1;
            self.listening = Some(Listening {
                path: self.path.clone(),
                node,
                name: String::new(),
                audition,
                sound: None,
                note: Some(note),
                proposal: None,
                composition: None,
            });
        }
    }

    /// Ce que l'écoute joue de la bande son `node` du niveau `path`, si
    /// c'est elle qu'on écoute.
    pub(crate) fn sound_played(&self, path: &[NodeId], node: NodeId) -> Option<SoundPlay> {
        let listening = self.listening.as_ref()?;
        (listening.path == path && listening.node == node)
            .then_some(listening.sound)
            .flatten()
    }

    /// Lance l'écoute de la partie réglée de la bande, ou l'arrête.
    pub(crate) fn toggle_sound(&mut self, path: &[NodeId], node: NodeId, patch: &Patch) {
        if self.sound_played(path, node) == Some(SoundPlay::Result) {
            self.stop_audition();
            self.audition_dirty = true;
        } else if !self.play_sound(path, node, SoundPlay::Result, patch) {
            self.status = Some("Le fichier de la bande son n'est pas lu.".to_owned());
        }
    }

    /// Ouvre la fenêtre d'édition de la bande son `node` du niveau affiché.
    pub(crate) fn edit_sound(&mut self, node: NodeId, patch: &Patch) {
        let level = patch.subpatch(&self.path);
        let region = level
            .and_then(|level| level.node(node))
            .and_then(|node| node.sound_region(self.sounds.seconds(node)));
        self.sound_window = Some(SoundWindow {
            path: self.path.clone(),
            node,
            center: region.map_or(0.0, |region| region.skip),
            zoom: 80.0,
            grain_at: 0.0,
        });
    }

    /// Une bande dont le fichier vient d'être lu prend sa durée : le réglage
    /// « Durée » couvre d'office tout le son. Renvoie `true` si le patch
    /// change.
    pub(crate) fn adopt_sound_lengths(&self, patch: &mut Patch) -> bool {
        let mut changed = false;
        let mut wanted = Vec::new();
        for node in patch.nodes() {
            let unset = node.param("length").is_some_and(|length| length <= 0.0);
            if let (true, Some(region)) = (unset, node.sound_region(self.sounds.seconds(node)))
                && region.length > 0.0
            {
                wanted.push((node.id, region.length));
            }
        }
        for (id, length) in wanted {
            changed |= patch.set_param(id, "length", length as f32).is_ok();
        }
        let groups: Vec<NodeId> = patch.nodes().iter().map(|node| node.id).collect();
        for id in groups {
            if let Some(inner) = patch.subpatch_mut(&[id]) {
                changed |= self.adopt_sound_lengths(inner);
            }
        }
        changed
    }

    /// Fenêtre d'édition d'une bande son : la bande défile sous une tête de
    /// lecture fixe, au milieu ; on y pose le début et la fin du son joué.
    pub(crate) fn sound_window(
        &mut self,
        ui: &mut Ui,
        patch: &mut Patch,
        changes: &mut Vec<Change>,
    ) {
        let Some(mut window) = self.sound_window.take() else {
            return;
        };
        let level = patch.subpatch(&window.path);
        let node = level.and_then(|level| level.node(window.node));
        let Some(node) = node.filter(|node| node.kind.plays_sound()).cloned() else {
            return;
        };
        let loaded = self.sounds.of(&node).cloned();
        let seconds = loaded.as_ref().map_or(0.0, |loaded| loaded.sound.seconds());
        let tempo = f64::from(patch.tempo());
        // Le silence d'avant le son ne dépasse pas une mesure.
        let lead = patch.bar() * 60.0 / tempo;
        let region = node.sound_region(Some(seconds)).unwrap_or_default();
        let played = self.sound_played(&window.path, window.node);
        // Pendant l'écoute, la bande défile avec elle.
        let heard = self.audition_playhead.map(|beats| beats * 60.0 / tempo);
        match (played, heard) {
            (Some(SoundPlay::From(start)), Some(at)) => window.center = start + at,
            (Some(SoundPlay::Result), Some(at)) => window.center = region.skip + at * region.speed,
            _ => {}
        }
        window.center = window.center.clamp(-lead, seconds.max(0.0));

        let title = node.label.clone();
        let title = title.unwrap_or_else(|| crate::viewer::default_title(&node));
        let mut open = true;
        let mut actions = Vec::new();
        egui::Window::new(format!("{title} : début, fin et fondus"))
            .id(egui::Id::new("ear-sound-window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                if loaded.is_none() {
                    ui.weak(
                        match node.sample.as_deref().and_then(|f| self.sounds.get(f)) {
                            Some(Err(error)) => format!("Fichier illisible : {error}"),
                            Some(Ok(_)) | None if node.sample.is_some() => {
                                "Lecture du fichier…".to_owned()
                            }
                            _ => "Choisissez d'abord un fichier dans le module.".to_owned(),
                        },
                    );
                }
                ui.horizontal(|ui| {
                    let running = matches!(played, Some(SoundPlay::From(_)));
                    let label = if running { "⏸" } else { "▶" };
                    let play = ui
                        .add_enabled(loaded.is_some(), egui::Button::new(label))
                        .on_hover_text(
                            "Jouer le fichier depuis la tête de lecture, ou s'arrêter là.",
                        );
                    if play.clicked() {
                        actions.push(Action::Toggle(SoundPlay::From(window.center)));
                    }
                    ui.monospace(clock(window.center))
                        .on_hover_text("Instant du fichier sous la tête de lecture.");
                    ui.separator();
                    if ui
                        .small_button("−")
                        .on_hover_text("Voir plus large.")
                        .clicked()
                    {
                        window.zoom /= 1.6;
                    }
                    if ui
                        .small_button("+")
                        .on_hover_text("Voir de plus près.")
                        .clicked()
                    {
                        window.zoom *= 1.6;
                    }
                    ui.weak("Glisser la bande pour la placer ; molette pour grossir.");
                });
                let (rect, response) = ui.allocate_exact_size(STRIP, Sense::click_and_drag());
                if response.hovered() {
                    let (scroll, pinch) = ui.input(|i| (i.raw_scroll_delta.y, i.zoom_delta()));
                    window.zoom *= (scroll * 0.004).exp() * pinch;
                }
                window.zoom = window.zoom.clamp(ZOOM.0, ZOOM.1);
                if response.dragged() {
                    let moved = f64::from(response.drag_delta().x / window.zoom);
                    if moved != 0.0 {
                        window.center = (window.center - moved).clamp(-lead, seconds.max(0.0));
                        actions.push(Action::Grain);
                    }
                }
                paint_strip(ui, rect, &window, loaded.as_deref(), &region, seconds);
                ui.horizontal(|ui| {
                    let start = ui.button("Placer le début").on_hover_text(
                        "Le son commence à la tête de lecture. Avant le début du fichier, \
                         c'est un silence qui précède le son, d'une mesure au plus. La fin \
                         ne bouge pas.",
                    );
                    if start.clicked() {
                        actions.push(Action::Start);
                    }
                    let can_end = window.center > region.skip + 0.001;
                    let end = ui
                        .add_enabled(can_end, egui::Button::new("Placer la fin"))
                        .on_hover_text("Le son s'arrête à la tête de lecture.")
                        .on_disabled_hover_text("La fin se place après le début.");
                    if end.clicked() {
                        actions.push(Action::End);
                    }
                    ui.separator();
                    let begins = match region.lead > 0.0 {
                        true => -region.lead,
                        false => region.skip,
                    };
                    ui.label(format!(
                        "Début {}   Fin {}   Durée {}",
                        clock(begins),
                        clock(region.end()),
                        clock(region.length)
                    ));
                });
                ui.horizontal(|ui| {
                    for (id, label, value) in [
                        ("fade_in", "Fondu d'entrée", region.fade_in),
                        ("fade_out", "Fondu de sortie", region.fade_out),
                    ] {
                        ui.label(label);
                        let mut edited = value;
                        let field = egui::DragValue::new(&mut edited)
                            .speed(0.02)
                            .range(0.0..=region.length.max(0.0))
                            .max_decimals(2)
                            .suffix(" s");
                        if ui.add(field).changed() {
                            actions.push(Action::Set(id, edited));
                        }
                    }
                    ui.separator();
                    let running = played == Some(SoundPlay::Result);
                    let label = if running {
                        "■ Arrêter"
                    } else {
                        "▶ Écouter le résultat"
                    };
                    let result = ui
                        .add_enabled(loaded.is_some(), egui::Button::new(label))
                        .on_hover_text(
                            "Joue ce que le morceau jouera : du début à la fin choisis, \
                             avec les fondus et le niveau du module.",
                        );
                    if result.clicked() {
                        actions.push(Action::Toggle(SoundPlay::Result));
                    }
                });
            });

        let mut settings: Vec<(&'static str, f64)> = Vec::new();
        for action in actions {
            match action {
                Action::Toggle(play) => {
                    let same = matches!(
                        (played, play),
                        (Some(SoundPlay::From(_)), SoundPlay::From(_))
                            | (Some(SoundPlay::Result), SoundPlay::Result)
                    );
                    if same {
                        self.stop_audition();
                        self.audition_dirty = true;
                    } else {
                        self.play_sound(&window.path, window.node, play, patch);
                    }
                }
                Action::Grain => {
                    let now = ui.input(|i| i.time);
                    if now - window.grain_at >= GRAIN_EVERY && window.center >= 0.0 {
                        window.grain_at = now;
                        let grain = SoundPlay::Grain(window.center);
                        self.play_sound(&window.path, window.node, grain, patch);
                    }
                }
                // Le début bouge, la fin reste.
                Action::Start => {
                    let end = region.end();
                    let skip = window.center.max(0.0);
                    settings.push(("offset", window.center));
                    settings.push(("length", (end - skip).max(0.0)));
                }
                Action::End => settings.push(("length", window.center - region.skip)),
                Action::Set(id, value) => settings.push((id, value)),
            }
        }
        if !settings.is_empty()
            && let Some(level) = patch.subpatch_mut(&window.path)
        {
            for (id, value) in settings {
                let _ = level.set_param(window.node, id, value as f32);
            }
            changes.push(Change::Structure);
        }
        if open {
            self.sound_window = Some(window);
        } else if matches!(played, Some(SoundPlay::From(_) | SoundPlay::Grain(_))) {
            // L'écoute lancée depuis la fenêtre s'arrête avec elle.
            self.stop_audition();
            self.audition_dirty = true;
        }
    }
}

/// Dessine la bande : le son, la partie jouée et ses fondus, et la tête de
/// lecture au milieu.
fn paint_strip(
    ui: &Ui,
    rect: Rect,
    window: &SoundWindow,
    loaded: Option<&ear_sound::Loaded>,
    region: &SoundRegion,
    seconds: f64,
) {
    let visuals = ui.visuals();
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 3.0, visuals.extreme_bg_color);
    let zoom = f64::from(window.zoom);
    let time_of = |x: f32| window.center + f64::from(x - rect.center().x) / zoom;
    let x_of = |time: f64| rect.center().x + ((time - window.center) * zoom) as f32;
    let middle = rect.center().y;
    let half = rect.height() / 2.0 - 14.0;
    // Le fichier, plus clair que ce qui l'entoure.
    let file = Rect::from_min_max(
        pos2(x_of(0.0).max(rect.left()), rect.top()),
        pos2(x_of(seconds).min(rect.right()), rect.bottom()),
    );
    if file.width() > 0.0 {
        painter.rect_filled(file, 0.0, visuals.faint_bg_color);
    }
    // La partie jouée, silence d'avant compris.
    let begins = match region.lead > 0.0 {
        true => -region.lead,
        false => region.skip,
    };
    let chosen = Rect::from_min_max(
        pos2(x_of(begins), rect.top()),
        pos2(x_of(region.end()), rect.bottom()),
    );
    painter.rect_filled(chosen, 0.0, INK.gamma_multiply(0.13));
    if let Some(loaded) = loaded {
        let mut x = rect.left();
        while x < rect.right() {
            let (from, to) = (time_of(x), time_of(x + 1.0));
            let (low, high) = loaded.peaks.range(from, to);
            let inside = from >= region.skip && from < region.end();
            let color = match inside {
                true => INK,
                false => visuals.weak_text_color().gamma_multiply(0.7),
            };
            let (top, bottom) = (middle - high * half, middle - low * half);
            painter.line_segment(
                [
                    pos2(x + 0.5, top.min(middle - 0.5)),
                    pos2(x + 0.5, bottom.max(middle + 0.5)),
                ],
                Stroke::new(1.0, color),
            );
            x += 1.0;
        }
    }
    // Les fondus : la pente du volume, du silence au plein niveau.
    let slope = Stroke::new(1.5, Color32::from_rgb(0xE8, 0xE8, 0xE8));
    let (top, bottom) = (middle - half, middle + half);
    if region.length > 0.0 {
        let (start, end) = (region.skip, region.end());
        painter.line_segment(
            [
                pos2(x_of(start), bottom),
                pos2(x_of(start + region.fade_in), top),
            ],
            slope,
        );
        painter.line_segment(
            [
                pos2(x_of(start + region.fade_in), top),
                pos2(x_of(end - region.fade_out), top),
            ],
            slope,
        );
        painter.line_segment(
            [
                pos2(x_of(end - region.fade_out), top),
                pos2(x_of(end), bottom),
            ],
            slope,
        );
    }
    // Repères de temps, aux bords.
    let small = FontId::monospace(10.0);
    let weak = visuals.weak_text_color();
    painter.text(
        rect.left_bottom() + vec2(4.0, -2.0),
        Align2::LEFT_BOTTOM,
        clock(time_of(rect.left())),
        small.clone(),
        weak,
    );
    painter.text(
        rect.right_bottom() + vec2(-4.0, -2.0),
        Align2::RIGHT_BOTTOM,
        clock(time_of(rect.right())),
        small,
        weak,
    );
    // La tête de lecture.
    let head = Stroke::new(1.5, Color32::from_rgb(0xFF, 0x55, 0x55));
    painter.line_segment(
        [
            pos2(rect.center().x, rect.top()),
            pos2(rect.center().x, rect.bottom()),
        ],
        head,
    );
}
