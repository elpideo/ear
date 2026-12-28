//! Gravure de petits extraits de partition, pour la page « Solfège » de
//! l'aide : les polices de l'application n'ont pas les signes de la musique,
//! ils sont donc dessinés.
//!
//! Les abscisses se comptent en interlignes depuis le bord gauche de
//! l'extrait ; les hauteurs en « degrés » depuis la première ligne de la
//! portée : 0 sur la ligne du bas, 1 dans le premier interligne, 8 sur la
//! ligne du haut.

use egui::epaint::{PathShape, PathStroke};
use egui::text::{LayoutJob, TextFormat};
use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, pos2, vec2};

/// Largeur d'un interligne.
pub(crate) const SPACE: f32 = 7.0;
/// Marge au-dessus de la première portée, en interlignes.
const TOP: f32 = 3.5;
/// Écart entre les deux portées d'un piano, en interlignes.
const STAVES: f32 = 8.0;

pub(crate) const PAPER: Color32 = Color32::from_rgb(0xF4, 0xF0, 0xE4);
const INK: Color32 = Color32::from_rgb(0x17, 0x17, 0x17);

/// Figure d'une note ou d'un silence.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum Figure {
    Whole,
    Half,
    Quarter,
    Eighth,
    Sixteenth,
    ThirtySecond,
}

impl Figure {
    /// Nombre de crochets.
    pub(crate) fn flags(self) -> usize {
        match self {
            Figure::Eighth => 1,
            Figure::Sixteenth => 2,
            Figure::ThirtySecond => 3,
            _ => 0,
        }
    }
}

/// Altération écrite devant une note.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum Accidental {
    Sharp,
    Flat,
    Natural,
    DoubleSharp,
    DoubleFlat,
}

/// La clé d'une portée.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum Clef {
    Treble,
    Bass,
}

/// Un extrait en cours de dessin.
pub(crate) struct Sketch<'a> {
    painter: &'a Painter,
    rect: Rect,
    /// Portée où l'on dessine : 0 en haut, 1 en bas.
    staff: u8,
}

impl<'a> Sketch<'a> {
    pub(crate) fn new(painter: &'a Painter, rect: Rect) -> Self {
        Self {
            painter,
            rect,
            staff: 0,
        }
    }

    /// Passe à la portée `staff` : 0 en haut, 1 en bas.
    pub(crate) fn on(&mut self, staff: u8) -> &mut Self {
        self.staff = staff;
        self
    }

    fn x(&self, x: f32) -> f32 {
        self.rect.left() + x * SPACE
    }

    fn y(&self, step: f32) -> f32 {
        let top = TOP + f32::from(self.staff) * STAVES;
        self.rect.top() + (top + 4.0 - step / 2.0) * SPACE
    }

    pub(crate) fn at(&self, x: f32, step: f32) -> Pos2 {
        pos2(self.x(x), self.y(step))
    }

    fn line(&self, from: Pos2, to: Pos2, width: f32) {
        self.painter
            .line_segment([from, to], Stroke::new(width * SPACE, INK));
    }

    fn path(&self, points: Vec<Pos2>, width: f32) {
        self.painter
            .add(PathShape::line(points, PathStroke::new(width * SPACE, INK)));
    }

    fn polygon(&self, points: Vec<Pos2>) {
        self.painter
            .add(Shape::convex_polygon(points, INK, Stroke::NONE));
    }

    fn disc(&self, center: Pos2, radius: f32) {
        self.painter.circle_filled(center, radius * SPACE, INK);
    }

    /// La portée, sur toute la largeur.
    pub(crate) fn staff(&self) {
        let right = self.rect.width() / SPACE - 0.8;
        for line in 0..5 {
            let step = (2 * line) as f32;
            self.line(self.at(0.8, step), self.at(right, step), 0.11);
        }
    }

    /// Courbe de Bézier qui part de `from`, chaque arc donné par ses deux
    /// points de contrôle et son arrivée, en interlignes (vers le haut)
    /// autour de `origin`.
    fn curve(&self, origin: Pos2, from: (f32, f32), arcs: &[[(f32, f32); 3]], width: f32) {
        let at = |(x, y): (f32, f32)| origin + vec2(x, -y) * SPACE;
        let mut start = at(from);
        let mut points = vec![start];
        for &[a, b, end] in arcs {
            let (a, b, end) = (at(a), at(b), at(end));
            for i in 1..=16 {
                let t = i as f32 / 16.0;
                let u = 1.0 - t;
                let point = start.to_vec2() * (u * u * u)
                    + a.to_vec2() * (3.0 * u * u * t)
                    + b.to_vec2() * (3.0 * u * t * t)
                    + end.to_vec2() * (t * t * t);
                points.push(point.to_pos2());
            }
            start = end;
        }
        self.path(points, width);
    }

    pub(crate) fn clef(&self, clef: Clef, x: f32) {
        match clef {
            Clef::Treble => {
                // Autour de la ligne du sol, la deuxième.
                let g = self.at(x, 2.0);
                self.curve(
                    g,
                    (-0.45, -2.1),
                    &[
                        [(-0.35, -2.75), (0.65, -2.75), (0.6, -1.9)],
                        [(0.5, -0.5), (-0.05, 2.2), (-0.1, 3.2)],
                        [(-0.15, 4.3), (0.45, 4.9), (0.7, 4.5)],
                        [(1.0, 4.0), (0.75, 3.1), (0.05, 2.45)],
                        [(-0.8, 1.7), (-1.25, 1.0), (-1.15, 0.25)],
                        [(-1.05, -0.8), (-0.1, -1.25), (0.55, -1.1)],
                        [(1.35, -0.9), (1.45, 0.45), (0.55, 0.75)],
                        [(-0.35, 1.05), (-0.75, 0.0), (-0.1, -0.4)],
                    ],
                    0.2,
                );
                self.disc(g + vec2(-0.25, 2.1) * SPACE, 0.36);
            }
            Clef::Bass => {
                // Autour de la ligne du fa, la quatrième.
                let f = self.at(x, 6.0);
                self.disc(f + vec2(-0.55, 0.0) * SPACE, 0.42);
                self.curve(
                    f,
                    (-0.85, 0.0),
                    &[
                        [(-0.9, 1.1), (0.9, 1.45), (0.95, -0.05)],
                        [(1.0, -1.35), (0.0, -2.25), (-1.05, -2.75)],
                    ],
                    0.24,
                );
                self.disc(f + vec2(1.6, -0.5) * SPACE, 0.2);
                self.disc(f + vec2(1.6, 0.5) * SPACE, 0.2);
            }
        }
    }

    /// L'accolade qui réunit les deux portées du piano.
    pub(crate) fn brace(&mut self, x: f32) {
        let top = self.on(0).at(x, 8.0);
        let bottom = self.on(1).at(x, 0.0);
        let half = (bottom.y - top.y) / 2.0 / SPACE;
        let middle = pos2(top.x, top.y + half * SPACE);
        for side in [1.0, -1.0] {
            self.curve(
                middle,
                (-0.9, 0.0),
                &[[
                    (0.6, side * half * 0.15),
                    (-1.3, side * half * 0.8),
                    (0.3, side * half),
                ]],
                0.28,
            );
        }
        self.line(
            pos2(self.x(x + 0.8), top.y),
            pos2(self.x(x + 0.8), bottom.y),
            0.14,
        );
        self.staff = 0;
    }

    /// Barre de mesure.
    pub(crate) fn bar(&self, x: f32) {
        self.line(self.at(x, 0.0), self.at(x, 8.0), 0.14);
    }

    /// La double barre qui finit le morceau.
    pub(crate) fn final_bar(&self, x: f32) {
        self.bar(x - 0.7);
        self.line(self.at(x, 0.0), self.at(x, 8.0), 0.5);
    }

    /// Barre de reprise ; `start` : celle qui ouvre.
    pub(crate) fn repeat(&self, x: f32, start: bool) {
        let side = if start { 1.0 } else { -1.0 };
        self.line(self.at(x, 0.0), self.at(x, 8.0), 0.5);
        self.bar(x + side * 0.7);
        self.disc(self.at(x + side * 1.45, 3.0), 0.22);
        self.disc(self.at(x + side * 1.45, 5.0), 0.22);
    }

    fn ledgers(&self, x: f32, step: i32, size: f32) {
        let below = (step..=-2).filter(|s| s % 2 == 0);
        let above = (10..=step).filter(|s| s % 2 == 0);
        for line in below.chain(above) {
            let line = line as f32;
            let half = 1.05 * size;
            self.line(self.at(x - half, line), self.at(x + half, line), 0.13);
        }
    }

    /// Tête de note : un ovale penché, plein ou évidé.
    fn head(&self, center: Pos2, figure: Figure, size: f32) {
        let (sin, cos) = (-0.35_f32).sin_cos();
        let (rx, ry) = match figure {
            Figure::Whole => (0.82, 0.5),
            _ => (0.66, 0.46),
        };
        let points: Vec<Pos2> = (0..20)
            .map(|i| {
                let angle = i as f32 / 20.0 * std::f32::consts::TAU;
                let (x, y) = (rx * angle.cos(), ry * angle.sin());
                center + vec2(x * cos - y * sin, x * sin + y * cos) * SPACE * size
            })
            .collect();
        match figure {
            Figure::Whole | Figure::Half => {
                self.painter.add(PathShape::closed_line(
                    points,
                    PathStroke::new(0.24 * SPACE * size, INK),
                ));
            }
            _ => self.polygon(points),
        }
    }

    /// Point d'attache de la hampe d'une note.
    fn stem_foot(&self, x: f32, step: i32, up: bool, size: f32) -> Pos2 {
        let side = if up { 0.6 } else { -0.6 };
        self.at(x + side * size, step as f32)
    }

    /// Têtes d'une note ou d'un accord : deux notes voisines ne tiennent
    /// pas l'une sur l'autre, la seconde passe de l'autre côté de la hampe.
    pub(crate) fn heads(&self, x: f32, steps: &[i32], figure: Figure, up: bool) {
        let mut sorted = steps.to_vec();
        sorted.sort_unstable();
        let mut shifted = false;
        let mut previous = None;
        for step in sorted {
            shifted = !shifted && previous.is_some_and(|last| step - last == 1);
            let x = if shifted {
                x + if up { 1.2 } else { -1.2 }
            } else {
                x
            };
            self.ledgers(x, step, 1.0);
            self.head(self.at(x, step as f32), figure, 1.0);
            previous = Some(step);
        }
    }

    /// Hampe et crochets d'une note ou d'un accord.
    pub(crate) fn stem(&self, x: f32, steps: &[i32], figure: Figure, up: bool) {
        self.stem_sized(x, steps, figure, up, 1.0);
    }

    fn stem_sized(&self, x: f32, steps: &[i32], figure: Figure, up: bool, size: f32) {
        let (Some(&low), Some(&high)) = (steps.iter().min(), steps.iter().max()) else {
            return;
        };
        let (from, to) = if up { (low, high) } else { (high, low) };
        let foot = self.stem_foot(x, from, up, size);
        let direction = if up { -1.0 } else { 1.0 };
        let extra = figure.flags().saturating_sub(1) as f32 * 0.7;
        let tip =
            self.stem_foot(x, to, up, size) + vec2(0.0, direction * (3.4 + extra) * SPACE * size);
        self.line(foot, tip, 0.14);
        for flag in 0..figure.flags() {
            let from = tip - vec2(0.0, direction * flag as f32 * 0.8 * SPACE * size);
            let d = -direction * size;
            self.curve(
                from,
                (0.0, 0.0),
                &[[
                    (0.1 * size, -d),
                    (1.5 * size, -1.3 * d),
                    (0.8 * size, -2.5 * d),
                ]],
                0.18 * size,
            );
        }
    }

    /// Petite note d'agrément, barrée ou non.
    pub(crate) fn grace(&self, x: f32, step: i32, slashed: bool) {
        self.small_head(x, step);
        self.stem_sized(x, &[step], Figure::Eighth, true, 0.62);
        if slashed {
            let foot = self.stem_foot(x, step, true, 0.62);
            let middle = foot - vec2(0.0, 1.5 * SPACE);
            self.line(
                middle + vec2(-0.7, 0.45) * SPACE,
                middle + vec2(0.7, -0.45) * SPACE,
                0.13,
            );
        }
    }

    /// La petite noire d'une indication de tempo.
    pub(crate) fn tempo_note(&self, x: f32, step: i32) {
        self.head(self.at(x, step as f32), Figure::Quarter, 0.8);
        self.stem_sized(x, &[step], Figure::Quarter, true, 0.8);
    }

    /// Crochet d'une première ou d'une seconde fois.
    pub(crate) fn volta(&self, from: f32, to: f32, step: f32) {
        self.line(self.at(from, step - 2.5), self.at(from, step), 0.12);
        self.line(self.at(from, step), self.at(to, step), 0.12);
    }

    /// Tête d'une petite note.
    pub(crate) fn small_head(&self, x: f32, step: i32) {
        self.ledgers(x, step, 0.62);
        self.head(self.at(x, step as f32), Figure::Quarter, 0.62);
    }

    /// Point de prolongation, à droite d'une note.
    pub(crate) fn dot(&self, x: f32, step: i32) {
        // Une note sur une ligne a son point dans l'interligne au-dessus.
        let step = if step % 2 == 0 { step + 1 } else { step };
        self.disc(self.at(x + 1.25, step as f32), 0.21);
    }

    /// Hampes et barres de notes liées : pour chacune, son abscisse, ses
    /// degrés extrêmes et son nombre de barres. Les têtes sont déjà là.
    pub(crate) fn beam(&self, notes: &[(f32, i32, i32, usize)], up: bool, size: f32) {
        let (Some(&first), Some(&last)) = (notes.first(), notes.last()) else {
            return;
        };
        let direction = if up { -1.0 } else { 1.0 };
        let most = notes.iter().map(|n| n.3).max().unwrap_or(1);
        let reach = direction * (2.8 + 0.6 * most as f32) * SPACE * size;
        // Du côté des hampes, la note la plus avancée donne la longueur.
        let edge = |note: (f32, i32, i32, usize)| if up { note.2 } else { note.1 };
        let foot = |note: (f32, i32, i32, usize)| self.stem_foot(note.0, edge(note), up, size);
        let (start, end) = (
            foot(first) + vec2(0.0, reach),
            foot(last) + vec2(0.0, reach),
        );
        // La barre ne penche jamais beaucoup.
        let middle = (start.y + end.y) / 2.0;
        let slope = (end.y - start.y).clamp(-SPACE, SPACE);
        let y_at = |x: f32| middle + slope * ((x - start.x) / (end.x - start.x).max(1.0) - 0.5);
        // Assez haut pour que chaque hampe garde un peu de longueur.
        let shift = notes
            .iter()
            .map(|&note| {
                let tip = foot(note);
                let short = (tip.y + direction * 2.2 * SPACE * size - y_at(tip.x)) * direction;
                short.max(0.0)
            })
            .fold(0.0, f32::max)
            * direction;
        let y_at = |x: f32| y_at(x) + shift;
        for &note in notes {
            let from = if up { note.1 } else { note.2 };
            let foot = self.stem_foot(note.0, from, up, size);
            self.line(foot, pos2(foot.x, y_at(foot.x)), 0.14);
        }
        for level in 1..=most {
            let offset = -direction * (level - 1) as f32 * 0.75 * SPACE * size;
            let thick = vec2(0.0, 0.45 * SPACE * size / 2.0);
            let bar = |from: f32, to: f32| {
                let a = pos2(from, y_at(from) + offset);
                let b = pos2(to, y_at(to) + offset);
                self.polygon(vec![a - thick, b - thick, b + thick, a + thick]);
            };
            let mut index = 0;
            while index < notes.len() {
                if notes[index].3 < level {
                    index += 1;
                    continue;
                }
                let mut until = index;
                while notes.get(until + 1).is_some_and(|n| n.3 >= level) {
                    until += 1;
                }
                let (a, b) = (foot(notes[index]).x, foot(notes[until]).x);
                if until > index {
                    bar(a, b);
                } else {
                    // Seule à ce niveau : un bout de barre vers sa voisine.
                    let stub = SPACE * size;
                    if index == 0 {
                        bar(a, a + stub);
                    } else {
                        bar(a - stub, a);
                    }
                }
                index = until + 1;
            }
        }
    }

    pub(crate) fn accidental(&self, accidental: Accidental, x: f32, step: i32) {
        let c = self.at(x, step as f32);
        let p = |dx: f32, dy: f32| c + vec2(dx, dy) * SPACE;
        match accidental {
            Accidental::Sharp => {
                self.line(p(-0.3, -1.25), p(-0.3, 1.45), 0.13);
                self.line(p(0.3, -1.45), p(0.3, 1.25), 0.13);
                self.line(p(-0.6, -0.35), p(0.6, -0.65), 0.34);
                self.line(p(-0.6, 0.65), p(0.6, 0.35), 0.34);
            }
            Accidental::Flat => {
                self.line(p(-0.35, -2.2), p(-0.35, 0.55), 0.13);
                self.curve(
                    p(-0.35, 0.55),
                    (0.0, 0.0),
                    &[[(1.6, 1.0), (0.9, 1.85), (0.0, 0.95)]],
                    0.2,
                );
            }
            Accidental::Natural => {
                self.line(p(-0.32, -1.4), p(-0.32, 0.75), 0.13);
                self.line(p(0.32, -0.75), p(0.32, 1.4), 0.13);
                self.line(p(-0.32, -0.35), p(0.32, -0.65), 0.32);
                self.line(p(-0.32, 0.65), p(0.32, 0.35), 0.32);
            }
            Accidental::DoubleSharp => {
                for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                    self.line(c, p(0.5 * dx, 0.5 * dy), 0.16);
                    self.disc(p(0.45 * dx, 0.45 * dy), 0.2);
                }
            }
            Accidental::DoubleFlat => {
                self.accidental(Accidental::Flat, x - 0.55, step);
                self.accidental(Accidental::Flat, x + 0.45, step);
            }
        }
    }

    /// L'armure : des dièses ou des bémols après la clé. Renvoie
    /// l'abscisse qui suit.
    pub(crate) fn key(&self, clef: Clef, accidental: Accidental, count: usize, x: f32) -> f32 {
        let steps: [i32; 7] = match accidental {
            Accidental::Sharp => [8, 5, 9, 6, 3, 7, 4],
            _ => [4, 7, 3, 6, 2, 5, 1],
        };
        // En clé de fa, les mêmes places une ligne plus bas.
        let lower = if clef == Clef::Bass { 2 } else { 0 };
        for (i, step) in steps.iter().take(count).enumerate() {
            self.accidental(accidental, x + i as f32 * 1.2, step - lower);
        }
        x + count as f32 * 1.2
    }

    /// Chiffrage de mesure.
    pub(crate) fn time(&self, x: f32, beats: u8, unit: u8) {
        for (number, step) in [(beats, 6.0), (unit, 2.0)] {
            self.text(self.at(x, step), &number.to_string(), 2.6, false, true);
        }
    }

    /// Texte centré sur `at`, de `size` interlignes.
    pub(crate) fn text(&self, at: Pos2, text: &str, size: f32, italics: bool, bold: bool) {
        let format = TextFormat {
            font_id: FontId::proportional(size * SPACE),
            color: INK,
            italics,
            ..TextFormat::default()
        };
        let galley = self
            .painter
            .layout_job(LayoutJob::single_section(text.to_owned(), format));
        let place = Align2::CENTER_CENTER.anchor_size(at, galley.size());
        self.painter.galley(place.min, galley.clone(), INK);
        // Pas de police grasse : le texte est redit, à peine décalé.
        if bold {
            self.painter.galley(place.min + vec2(0.7, 0.0), galley, INK);
        }
    }

    /// Nuance (« mp », « fff »…), sous la portée.
    pub(crate) fn dynamic(&self, x: f32, step: f32, text: &str) {
        self.text(self.at(x, step), text, 2.4, true, true);
    }

    /// Mot sur la partition (« Retenir »).
    pub(crate) fn word(&self, x: f32, step: f32, text: &str) {
        self.text(self.at(x, step), text, 1.8, true, false);
    }

    /// Petit chiffre ou nom de note.
    pub(crate) fn label(&self, x: f32, step: f32, text: &str) {
        self.text(self.at(x, step), text, 1.45, false, false);
    }

    /// Liaison entre deux points ; `up` : bombée vers le haut.
    pub(crate) fn slur(&self, from: Pos2, to: Pos2, up: bool) {
        let lift = vec2(0.0, if up { -1.4 } else { 1.4 } * SPACE);
        let third = (to - from) / 3.0;
        let (a, b) = (from + third + lift, to - third + lift);
        let points = (0..=24)
            .map(|i| {
                let t = i as f32 / 24.0;
                let u = 1.0 - t;
                (from.to_vec2() * (u * u * u)
                    + a.to_vec2() * (3.0 * u * u * t)
                    + b.to_vec2() * (3.0 * u * t * t)
                    + to.to_vec2() * (t * t * t))
                    .to_pos2()
            })
            .collect();
        self.path(points, 0.17);
    }

    /// Soufflet ; `louder` : il s'ouvre.
    pub(crate) fn hairpin(&self, from: f32, to: f32, step: f32, louder: bool) {
        let (point, open) = if louder { (from, to) } else { (to, from) };
        let tip = self.at(point, step);
        for side in [-1.4, 1.4] {
            self.line(tip, self.at(open, step + side), 0.14);
        }
    }

    pub(crate) fn rest(&self, figure: Figure, x: f32) {
        let block = |from: f32, height: f32| {
            let top = self.at(x - 0.7, from);
            self.painter.rect_filled(
                Rect::from_min_size(top, vec2(1.4, height) * SPACE),
                0.0,
                INK,
            );
        };
        match figure {
            // La pause pend sous la quatrième ligne.
            Figure::Whole => block(6.0, 0.55),
            // La demi-pause est posée sur la troisième.
            Figure::Half => block(5.1, 0.55),
            Figure::Quarter => {
                let c = self.at(x, 4.0);
                let p = |dx: f32, dy: f32| c + vec2(dx, dy) * SPACE;
                self.line(p(-0.3, -1.6), p(0.4, -0.6), 0.16);
                self.line(p(0.35, -0.65), p(-0.3, 0.1), 0.42);
                self.line(p(-0.3, 0.05), p(0.45, 1.0), 0.16);
                self.curve(
                    p(0.45, 1.0),
                    (0.0, 0.0),
                    &[[(-1.3, 0.35), (-1.0, -0.7), (-0.15, -0.8)]],
                    0.22,
                );
            }
            _ => {
                let c = self.at(x, 4.0);
                let p = |dx: f32, dy: f32| c + vec2(dx, dy) * SPACE;
                let flags = figure.flags().max(1);
                for flag in 0..flags {
                    let y = -0.7 + flag as f32;
                    let shift = -(flag as f32) * 0.3;
                    self.disc(p(-0.55 + shift, y), 0.32);
                    self.curve(
                        p(-0.55 + shift, y + 0.25),
                        (0.0, 0.0),
                        &[[(0.4, -0.35), (0.9, -0.2), (1.15, 0.5)]],
                        0.16,
                    );
                }
                self.line(p(0.62, -0.95), p(-0.25, 0.9 + flags as f32 * 0.7), 0.17);
            }
        }
    }

    /// Les barres obliques d'un trémolo, en travers de la hampe.
    pub(crate) fn tremolo(&self, x: f32, step: i32, up: bool) {
        let foot = self.stem_foot(x, step, up, 1.0);
        let direction = if up { -1.0 } else { 1.0 };
        for height in [1.5, 2.4] {
            let middle = foot + vec2(0.0, direction * height * SPACE);
            self.line(
                middle + vec2(-0.65, 0.3) * SPACE,
                middle + vec2(0.65, -0.3) * SPACE,
                0.38,
            );
        }
    }

    /// Accent « > ».
    pub(crate) fn accent(&self, x: f32, step: f32) {
        let tip = self.at(x + 0.8, step);
        for side in [-0.5, 0.5] {
            self.line(self.at(x - 0.8, step) + vec2(0.0, side * SPACE), tip, 0.15);
        }
    }

    /// Accent « ^ » (marcato).
    pub(crate) fn marcato(&self, x: f32, step: f32) {
        let tip = self.at(x, step) - vec2(0.0, 0.6 * SPACE);
        for side in [-0.55, 0.55] {
            self.line(tip, self.at(x, step) + vec2(side, 0.6) * SPACE, 0.18);
        }
    }

    /// Point de staccato.
    pub(crate) fn staccato(&self, x: f32, step: f32) {
        self.disc(self.at(x, step), 0.24);
    }

    /// Petit coin du staccatissimo.
    pub(crate) fn wedge(&self, x: f32, step: f32) {
        let c = self.at(x, step);
        self.polygon(vec![
            c + vec2(-0.3, -0.55) * SPACE,
            c + vec2(0.3, -0.55) * SPACE,
            c + vec2(0.0, 0.55) * SPACE,
        ]);
    }

    /// Trait de tenuto.
    pub(crate) fn tenuto(&self, x: f32, step: f32) {
        self.line(self.at(x - 0.8, step), self.at(x + 0.8, step), 0.2);
    }

    /// Point d'orgue ; `below` : renversé, sous la portée.
    pub(crate) fn fermata(&self, x: f32, step: f32, below: bool) {
        let c = self.at(x, step);
        let up = if below { -1.0 } else { 1.0 };
        self.curve(
            c,
            (-1.5, 0.0),
            &[[(-1.3, 1.8 * up), (1.3, 1.8 * up), (1.5, 0.0)]],
            0.22,
        );
        self.disc(c - vec2(0.0, 0.25 * up * SPACE), 0.25);
    }

    /// Trait ondulé d'un accord arpégé.
    pub(crate) fn arpeggio(&self, x: f32, from: f32, to: f32) {
        let (bottom, top) = (self.y(from), self.y(to));
        let steps = ((bottom - top) / SPACE * 6.0) as usize;
        let points = (0..=steps)
            .map(|i| {
                let t = i as f32 / steps.max(1) as f32;
                let y = bottom + (top - bottom) * t;
                let wave = ((bottom - y) / SPACE * std::f32::consts::TAU / 1.4).sin();
                pos2(self.x(x) + wave * 0.35 * SPACE, y)
            })
            .collect();
        self.path(points, 0.19);
    }

    /// Trait droit d'une note à l'autre : glissando.
    pub(crate) fn glissando(&self, from: Pos2, to: Pos2) {
        self.line(from, to, 0.16);
    }

    /// Long trait ondulé au-dessus d'une note : vibrato.
    pub(crate) fn wavy(&self, from: f32, to: f32, step: f32) {
        let (left, right) = (self.x(from), self.x(to));
        let steps = ((right - left) / SPACE * 6.0) as usize;
        let points = (0..=steps)
            .map(|i| {
                let x = left + (right - left) * i as f32 / steps.max(1) as f32;
                let wave = ((x - left) / SPACE * std::f32::consts::TAU / 1.4).sin();
                pos2(x, self.y(step) + wave * 0.35 * SPACE)
            })
            .collect();
        self.path(points, 0.19);
    }

    /// Crochet d'un triolet, avec son chiffre.
    pub(crate) fn tuplet(&self, from: f32, to: f32, step: f32, number: u8) {
        let middle = (from + to) / 2.0;
        for (start, end) in [(from, middle - 0.9), (to, middle + 0.9)] {
            self.line(self.at(start, step - 1.0), self.at(start, step), 0.12);
            self.line(self.at(start, step), self.at(end, step), 0.12);
        }
        self.text(self.at(middle, step), &number.to_string(), 1.6, true, true);
    }

    /// Le signe d'un mordant ; `lower` : barré, vers la note du dessous.
    pub(crate) fn mordent(&self, x: f32, step: f32, lower: bool) {
        let c = self.at(x, step);
        let points = [
            (-1.3, 0.3),
            (-0.65, -0.3),
            (0.0, 0.3),
            (0.65, -0.3),
            (1.3, 0.3),
        ]
        .map(|(dx, dy)| c + vec2(dx, dy) * SPACE);
        self.path(points.to_vec(), 0.24);
        if lower {
            self.line(
                c + vec2(0.0, -0.8) * SPACE,
                c + vec2(0.0, 0.8) * SPACE,
                0.14,
            );
        }
    }

    /// Le signe du grupetto, un S couché.
    pub(crate) fn turn(&self, x: f32, step: f32) {
        self.curve(
            self.at(x, step),
            (-0.6, 0.0),
            &[
                [(-1.1, -0.7), (-1.8, 0.1), (-1.2, 0.45)],
                [(-0.5, 0.8), (0.5, -0.8), (1.2, -0.45)],
                [(1.8, -0.1), (1.1, 0.7), (0.6, 0.0)],
            ],
            0.2,
        );
    }

    /// Le signe « segno » des renvois.
    pub(crate) fn segno(&self, x: f32, step: f32) {
        let c = self.at(x, step);
        self.curve(
            c,
            (0.8, 0.7),
            &[
                [(0.3, 1.6), (-1.4, 0.9), (0.0, 0.1)],
                [(1.4, -0.9), (-0.3, -1.6), (-0.8, -0.7)],
            ],
            0.24,
        );
        self.line(
            c + vec2(-0.9, 1.0) * SPACE,
            c + vec2(0.9, -1.0) * SPACE,
            0.13,
        );
        self.disc(c + vec2(-0.85, -0.1) * SPACE, 0.18);
        self.disc(c + vec2(0.85, 0.1) * SPACE, 0.18);
    }

    /// Le signe de la coda : une croix sur un cercle.
    pub(crate) fn coda(&self, x: f32, step: f32) {
        let c = self.at(x, step);
        self.painter
            .circle_stroke(c, 0.8 * SPACE, Stroke::new(0.24 * SPACE, INK));
        self.line(
            c + vec2(-1.4, 0.0) * SPACE,
            c + vec2(1.4, 0.0) * SPACE,
            0.14,
        );
        self.line(
            c + vec2(0.0, -1.4) * SPACE,
            c + vec2(0.0, 1.4) * SPACE,
            0.14,
        );
    }

    /// Silence de plusieurs mesures : un gros trait entre deux barrettes.
    pub(crate) fn multi_rest(&self, from: f32, to: f32) {
        self.line(self.at(from, 4.0), self.at(to, 4.0), 0.7);
        for x in [from, to] {
            self.line(self.at(x, 2.0), self.at(x, 6.0), 0.14);
        }
    }

    /// Trait en tirets, au-dessus des notes à jouer une octave plus haut.
    pub(crate) fn dashes(&self, from: f32, to: f32, step: f32) {
        let mut x = from;
        while x < to {
            self.line(self.at(x, step), self.at((x + 0.8).min(to), step), 0.12);
            x += 1.4;
        }
        self.line(self.at(to, step), self.at(to, step - 2.0), 0.12);
    }
}
