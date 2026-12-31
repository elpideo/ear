//! Frise du morceau : sa forme, section par section, et une ligne par source
//! de notes (« Motif », « Percussions », « Piano roll », « Séquenceur ») qui
//! montre où elle joue. On y écrit la forme, on y place la lecture, on y
//! boucle une section, on y pose les départs et on y range les pistes.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use ear_patch::{
    BoxSlot, CueRun, CueText, Cues, Form, MAX_SONG_BARS, ModuleKind, Node, NodeId, PIANO_ROLL_BARS,
    Patch, Pattern, PatternNote, PlaybackLoop, SEQUENCER_RATES, SEQUENCER_STEPS, SoundRegion,
    TrackKey, parse_form,
};
use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};

use crate::sound::Sounds;
use crate::theme;
use crate::theme::{BACKGROUND, INK, LIVE, OFF, ribbon};
use crate::viewer::default_title;
use crate::{Change, PatchEditor};

/// Largeur de la colonne des noms de pistes.
const GUTTER: f32 = 170.0;
/// Hauteur de la ligne des sections.
const HEADER: f32 = 20.0;
/// Hauteur de la ligne des accords, quand le morceau a une grille.
const CHORDS: f32 = 14.0;
/// Hauteur de la règle des mesures.
const RULER: f32 = 14.0;
/// Hauteur d'une piste.
const ROW: f32 = 22.0;
/// Largeur minimale d'une mesure : au-delà, la frise défile.
const MIN_BAR: f32 = 4.0;
/// Largeur d'une mesure au plus fort grossissement.
const MAX_BAR: f32 = 240.0;
/// Pas des boutons de grossissement.
const ZOOM_STEP: f32 = 1.5;
/// Côté des boutons « M » et « S » d'une piste.
const BUTTON: f32 = 16.0;
/// Longueur de la frise d'un morceau sans forme ni motif, en mesures.
const EMPTY_BARS: u64 = 4;
/// Nombre de motifs gardés en mémoire.
const CACHED: usize = 256;

const FORM_SYNTAX: &str = "La forme du morceau : ses sections dans l'ordre où elles se jouent.\n\
    \n\
    intro@4 A@8 A B@8 A!2 fin@2\n\
    \n\
    A      une section, nommée librement\n\
    @8     sa longueur en mesures (4 par défaut) ; donnée une fois, elle\n\
    \u{20}      vaut pour ses autres passages\n\
    !2     jouée deux fois de suite\n\
    //     commentaire\n\
    \n\
    Dans un Motif ou des Percussions, une ligne « A: » ouvre le texte que le\n\
    module joue dans la section A. Un module sans section tourne en boucle\n\
    d'un bout à l'autre.";

const GRID_SYNTAX: &str = "La grille d'accords du morceau : un accord par mesure.\n\
    \n\
    C Am F G7\n\
    \n\
    C  Fa#m7  Sib   un accord, par son nom à l'anglaise ou à la française\n\
    I  vi  bVII     ou par son degré dans la tonalité : il la suit\n\
    [F G]           deux accords dans une mesure ; aussi : | F G | C |\n\
    C@2  ou  C _    l'accord tient deux mesures\n\
    C!4             quatre fois de suite\n\
    ~               pas d'accord\n\
    C/E             avec sa note de basse\n\
    //              commentaire\n\
    \n\
    Une ligne « A: » ouvre la grille de la section A ; elle tourne jusqu'à la\n\
    fin de la section. Dans un Motif, °1 °3 °5 jouent la fondamentale, la\n\
    tierce et la quinte de l'accord du moment, ° seul l'accord entier.\n\
    ⌘ + Entrée (Ctrl + Entrée) applique le texte.";

/// Motif déroulé sur le morceau, et l'étendue de ses notes.
pub(crate) struct Unfolded {
    pub pattern: Pattern,
    /// Note la plus grave et note la plus aiguë.
    range: (u8, u8),
    /// Longueur de la plus longue note, en temps.
    longest: f64,
}

impl Unfolded {
    fn new(pattern: Pattern) -> Self {
        let notes = || pattern.notes.iter().map(|note| note.note);
        let range = (notes().min().unwrap_or(60), notes().max().unwrap_or(60));
        let longest = pattern.notes.iter().map(|note| note.length);
        Self {
            range,
            longest: longest.fold(0.0, f64::max),
            pattern,
        }
    }
}

/// Motifs déjà déroulés : lire un long texte et le dérouler sur tout un
/// morceau à chaque image coûterait cher.
#[derive(Default)]
pub(crate) struct PatternCache {
    unfolded: HashMap<u64, Arc<Unfolded>>,
}

impl PatternCache {
    /// Motif du module `node` dans un morceau dont la forme s'écrit
    /// `form_text` et se lit `form`.
    pub fn get(&mut self, node: &Node, form_text: &str, form: &Form) -> Arc<Unfolded> {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        node.kind.id().hash(&mut hasher);
        node.program().hash(&mut hasher);
        // Un motif qui attend son départ range ses sections bout à bout.
        node.is_cued().hash(&mut hasher);
        node.param("seed")
            .unwrap_or(0.0)
            .to_bits()
            .hash(&mut hasher);
        form_text.hash(&mut hasher);
        form.signature.hash(&mut hasher);
        form.phrases.hash(&mut hasher);
        form.harmony.hash(&mut hasher);
        let key = hasher.finish();
        if self.unfolded.len() >= CACHED && !self.unfolded.contains_key(&key) {
            self.unfolded.clear();
        }
        self.unfolded
            .entry(key)
            .or_insert_with(|| Arc::new(Unfolded::new(node.pattern_in(form))))
            .clone()
    }
}

/// Piste de la frise : une source de notes du patch.
struct Track {
    /// Sous-patchs à traverser pour atteindre le module.
    path: Vec<NodeId>,
    id: NodeId,
    title: String,
    muted: bool,
    notes: Arc<Unfolded>,
    /// Longueur de ce que la source joue d'une traite, en temps.
    length: f64,
    /// Départs d'une source qui attend le sien ; `None` : elle tourne en
    /// boucle.
    cues: Option<Cues>,
    /// Texte lancé par un départ selon sa mesure (voir [`CueText`]), et
    /// ceux que lancent les départs posés d'avance.
    texts: Vec<CueText>,
    runs: Vec<CueRun>,
    /// Bande son : la piste montre son volume plutôt que des notes.
    sound: Option<SoundCurve>,
    /// Division où un départ de la piste prend effet, en temps.
    grain: f64,
    /// La ligne est l'en-tête d'un groupe de pistes : son numéro.
    head: Option<u32>,
    /// La piste est dans ce groupe, dont elle reçoit ces départs.
    member: Option<(u32, Cues)>,
}

/// Bouton de la « Box ».
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BoxItem {
    pub slot: BoxSlot,
    pub title: String,
    /// Nombre de pistes lancées par le bouton.
    pub tracks: usize,
    /// Son départ est tenu : le bouton est allumé.
    pub active: bool,
    pub muted: bool,
    /// Rang de son ruban : celui de sa ligne dans la frise.
    pub ribbon: usize,
}

/// Ce que la frise range de haut en bas : un groupe et ses pistes, ou une
/// piste seule.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Item {
    Group(u32, Vec<TrackKey>),
    Track(TrackKey),
}

/// Place de chaque ligne de la frise : son rang dans `items`, et, pour une
/// piste d'un groupe, son rang dans le groupe.
fn places(items: &[Item]) -> Vec<(usize, Option<usize>)> {
    let mut places = Vec::new();
    for (rank, item) in items.iter().enumerate() {
        places.push((rank, None));
        if let Item::Group(_, tracks) = item {
            places.extend((0..tracks.len()).map(|member| (rank, Some(member))));
        }
    }
    places
}

/// Ce que devient la frise quand la ligne `row` est lâchée devant la ligne
/// `slot` (ou après la dernière), le pointeur sur la ligne `over`. Une piste
/// lâchée sur un groupe y entre, lâchée ailleurs elle en sort ; un groupe se
/// déplace entier, et n'entre jamais dans un autre.
fn rearrange(items: &[Item], row: usize, slot: usize, over: Option<usize>) -> Vec<Item> {
    let places = places(items);
    let mut out = items.to_vec();
    let Some(&(from, member)) = places.get(row) else {
        return out;
    };
    // Rang, dans `items`, de ce qui se trouve à la ligne `slot` : une piste
    // d'un groupe renvoie après son groupe.
    let item_at = |slot: usize| match places.get(slot) {
        None => items.len(),
        Some(&(item, Some(_))) => item + 1,
        Some(&(item, None)) => item,
    };
    let key = match (&items[from], member) {
        (Item::Group(..), None) => {
            let target = item_at(slot);
            let moved = out.remove(from);
            let target = if target > from { target - 1 } else { target };
            out.insert(target.min(out.len()), moved);
            return out;
        }
        (Item::Group(_, tracks), Some(member)) => tracks[member].clone(),
        (Item::Track(key), _) => key.clone(),
    };
    // Dans un groupe : le pointeur est sur une de ses pistes, ou sur la
    // moitié basse de son en-tête.
    let into = over
        .and_then(|over| places.get(over).copied())
        .and_then(|(item, at)| {
            let head = places.iter().position(|place| *place == (item, None))?;
            let group = matches!(items[item], Item::Group(..));
            (group && (at.is_some() || slot > head)).then(|| (item, slot.saturating_sub(head + 1)))
        });
    match into {
        Some((item, at)) if item == from => {
            if let (Item::Group(_, tracks), Some(member)) = (&mut out[item], member) {
                let moved = tracks.remove(member);
                let at = if at > member { at - 1 } else { at };
                tracks.insert(at.min(tracks.len()), moved);
            }
            return out;
        }
        Some((item, at)) => {
            if let Item::Group(_, tracks) = &mut out[item] {
                tracks.insert(at.min(tracks.len()), key);
            }
        }
        None => out.insert(item_at(slot), Item::Track(key)),
    }
    // La piste quitte sa place d'avant, que l'ajout a pu décaler.
    let shifted = into.is_none() && item_at(slot) <= from;
    let from = from + usize::from(shifted);
    match (&mut out[from], member) {
        (Item::Group(_, tracks), Some(member)) => {
            tracks.remove(member);
            if tracks.is_empty() {
                out.remove(from);
            }
        }
        _ => {
            out.remove(from);
        }
    }
    out
}

/// Écrit dans le patch l'ordre et les groupes de `items`. Renvoie `true` si
/// une piste a changé de groupe.
fn apply_items(patch: &mut Patch, items: &[Item]) -> bool {
    let mut regrouped = false;
    let mut order = Vec::new();
    for item in items {
        match item {
            Item::Group(id, tracks) => {
                for key in tracks {
                    let inside = patch.group_of_track(key).map(|group| group.id) == Some(*id);
                    if !inside {
                        regrouped |= patch.add_track_to_group(*id, key, None);
                    }
                }
                patch.set_track_group_order(*id, tracks);
                order.extend(tracks.iter().cloned());
            }
            Item::Track(key) => {
                regrouped |= patch.ungroup_track(key);
                order.push(key.clone());
            }
        }
    }
    patch.set_track_order(order);
    regrouped
}

/// Ce que demande le menu d'une ligne de la frise (clic droit).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum MenuTarget {
    /// Une piste, et son groupe si elle en a un.
    Track(TrackKey, Option<u32>),
    Group(u32),
}

enum MenuAction {
    Group(TrackKey),
    AddTo(u32, TrackKey),
    Leave(TrackKey),
    Rename(u32),
    Dissolve(u32),
}

/// Volume d'une bande son au fil de ce qu'elle joue.
struct SoundCurve {
    region: SoundRegion,
    level: f32,
    /// Le fichier, s'il est lu : la piste suit alors le son lui-même.
    loaded: Option<Arc<ear_sound::Loaded>>,
    /// Secondes par temps, au tempo du morceau.
    beat: f64,
}

impl SoundCurve {
    /// Volume entre deux instants comptés en temps depuis le départ de la
    /// bande : ce que le fondu et le niveau laissent passer, et ce que le
    /// fichier y fait entendre.
    fn at(&self, from: f64, to: f64) -> (f32, f32) {
        let (from, to) = (from * self.beat, to * self.beat);
        let gain = self.region.gain((from + to) / 2.0) * self.level;
        let heard = match &self.loaded {
            Some(loaded) => {
                let (a, b) = (self.region.file_time(from), self.region.file_time(to));
                loaded.peaks.level(a, b)
            }
            None => 1.0,
        };
        (gain, gain * heard)
    }
}

impl Track {
    /// Ce qui désigne la piste dans l'ordre choisi : les groupes à
    /// traverser, puis le module.
    fn key(&self) -> Vec<NodeId> {
        let mut key = self.path.clone();
        key.push(self.id);
        key
    }

    /// Mesures qu'il faut à la piste pour jouer une fois, ou ses départs.
    fn bars(&self, bar: f64) -> u64 {
        let end = match (&self.cues, self.runs.last()) {
            (None, _) => self.length,
            (Some(_), Some(run)) => run.start + run.length,
            (Some(_), None) => bar,
        };
        (end / bar - 1e-9).ceil().max(1.0) as u64
    }
}

/// Pas d'un séquenceur, comme un motif : un do central pour un pas à zéro.
fn sequencer_pattern(node: &Node, bar: f64) -> Pattern {
    let rate = node.param("rate").unwrap_or(0.0).max(0.0) as usize;
    let per_beat = SEQUENCER_RATES.get(rate).map_or(4.0, |&(_, steps)| steps);
    let steps = (node.param("steps").unwrap_or(8.0).round() as usize).clamp(1, SEQUENCER_STEPS);
    let gate = f64::from(node.param("gate").unwrap_or(0.5));
    let step = |rank: usize, name: &str| node.param(&format!("{name}{}", rank + 1));
    let notes = (0..steps)
        .filter(|&rank| step(rank, "on").is_none_or(|on| on >= 0.5))
        .map(|rank| PatternNote {
            start: rank as f64 / per_beat,
            length: gate / per_beat,
            note: (60.0 + step(rank, "pitch").unwrap_or(0.0)).clamp(0.0, 127.0) as u8,
            velocity: 1.0,
            controls: [0.0; 3],
            expression: None,
            span: 0..0,
        })
        .collect();
    Pattern {
        notes,
        cycles: (steps as f64 / per_beat / bar).ceil().max(1.0) as u64,
        bar,
    }
}

/// Notes d'un piano roll, comme un motif qui boucle sur sa longueur.
fn roll_pattern(node: &Node, bar: f64) -> Pattern {
    let bars = node.param("bars").unwrap_or(0.0) as usize;
    Pattern {
        notes: node
            .notes()
            .iter()
            .map(|note| PatternNote {
                start: f64::from(note.start),
                length: f64::from(note.length),
                note: note.note,
                velocity: note.velocity,
                controls: note.controls,
                expression: None,
                span: 0..0,
            })
            .collect(),
        cycles: PIANO_ROLL_BARS.get(bars).copied().unwrap_or(1) as u64,
        bar,
    }
}

/// Sources de notes de `patch` et de ses groupes, de haut en bas comme sur
/// le plan de travail.
fn tracks(
    patch: &Patch,
    path: &[NodeId],
    prefix: &str,
    form: (&str, &Form),
    (cache, sounds, tempo): (&mut PatternCache, &Sounds, f32),
    out: &mut Vec<Track>,
) {
    let mut nodes: Vec<&Node> = patch.nodes().iter().collect();
    nodes.sort_by(|a, b| {
        let (a, b) = (a.position, b.position);
        a[1].total_cmp(&b[1]).then(a[0].total_cmp(&b[0]))
    });
    for node in nodes {
        let title = node.label.clone().unwrap_or_else(|| default_title(node));
        let title = format!("{prefix}{title}");
        if let Some(inner) = node.inner() {
            let mut path = path.to_vec();
            path.push(node.id);
            let seen = (&mut *cache, sounds, tempo);
            tracks(inner, &path, &format!("{title} › "), form, seen, out);
            continue;
        }
        let notes = match node.kind {
            kind if kind.plays_pattern() => cache.get(node, form.0, form.1),
            ModuleKind::PianoRoll => Arc::new(Unfolded::new(roll_pattern(node, form.1.bar()))),
            ModuleKind::Sequencer => Arc::new(Unfolded::new(sequencer_pattern(node, form.1.bar()))),
            _ if patch.plays_sound(node.id) => Arc::new(Unfolded::new(Pattern {
                notes: Vec::new(),
                cycles: 1,
                bar: form.1.bar(),
            })),
            _ => continue,
        };
        let sound = node.sound_region(None).map(|region| SoundCurve {
            region,
            level: node.param("level").unwrap_or(1.0),
            loaded: sounds.of(node).cloned(),
            beat: 60.0 / f64::from(tempo.max(1.0)),
        });
        let length = match (node.kind.plays_pattern(), &sound) {
            (true, _) => notes.pattern.length(),
            (false, Some(_)) => node.played_beats(form.1, tempo),
            (false, None) => node.cue_length(form.1),
        };
        let cues = node.is_cued().then(|| node.cues());
        let texts = node.cue_texts(form.1);
        let runs = match &cues {
            Some(cues) => cues.runs(&texts, length, form.1.bar(), MAX_SONG_BARS),
            None => Vec::new(),
        };
        out.push(Track {
            path: path.to_vec(),
            id: node.id,
            title,
            muted: node.muted,
            notes,
            length,
            cues,
            texts,
            runs,
            sound,
            grain: node.cue_grain(form.1.bar()),
            head: None,
            member: None,
        });
    }
}

/// Range les pistes par groupes : l'en-tête d'un groupe vient à la place de
/// sa première piste, et ses pistes le suivent. Une piste groupée joue
/// aussi sur les départs de son groupe.
fn arrange(patch: &Patch, shown: Vec<Track>, form: &Form) -> Vec<Track> {
    let keys: Vec<TrackKey> = shown.iter().map(Track::key).collect();
    let mut pool: Vec<Option<Track>> = shown.into_iter().map(Some).collect();
    let mut rows = Vec::new();
    for index in 0..pool.len() {
        let Some(track) = pool[index].take() else {
            continue;
        };
        let Some(group) = patch.group_of_track(&keys[index]) else {
            rows.push(track);
            continue;
        };
        pool[index] = Some(track);
        let cues = group.cues();
        let mut members = Vec::new();
        for key in &group.tracks {
            let at = keys.iter().position(|other| other == key);
            let Some(mut track) = at.and_then(|at| pool[at].take()) else {
                continue;
            };
            if let Some(own) = &track.cues {
                let all = own.union(&cues);
                track.runs = all.runs(&track.texts, track.length, form.bar(), MAX_SONG_BARS);
            }
            track.member = Some((group.id, cues.clone()));
            members.push(track);
        }
        rows.push(Track {
            path: Vec::new(),
            id: NodeId(0),
            title: group.name.clone(),
            muted: members.iter().all(|track| track.muted),
            notes: Arc::new(Unfolded::new(Pattern {
                notes: Vec::new(),
                cycles: 1,
                bar: form.bar(),
            })),
            length: form.bar(),
            cues: Some(cues),
            texts: Vec::new(),
            runs: Vec::new(),
            sound: None,
            grain: form.bar(),
            head: Some(group.id),
            member: None,
        });
        rows.extend(members);
    }
    rows
}

/// Ce que la frise range, d'après ses lignes.
fn items_of(rows: &[Track]) -> Vec<Item> {
    let mut items = Vec::new();
    for track in rows {
        match (track.head, &track.member, items.last_mut()) {
            (Some(id), ..) => items.push(Item::Group(id, Vec::new())),
            (None, Some(_), Some(Item::Group(_, tracks))) => tracks.push(track.key()),
            _ => items.push(Item::Track(track.key())),
        }
    }
    items
}

/// Rang du ruban de chaque ligne de la frise : un par groupe, que ses
/// pistes partagent, et un par piste sans groupe, de haut en bas.
fn ribbon_ranks(rows: &[Track]) -> Vec<usize> {
    let mut count = 0_usize;
    let rank = |track: &Track| {
        if track.member.is_none() {
            count += 1;
        }
        count.saturating_sub(1)
    };
    rows.iter().map(rank).collect()
}

/// Couleur de la section de rang `rank` parmi les sections du morceau.
fn section_color(rank: usize) -> Color32 {
    // Des teintes écartées de l'angle d'or : deux sections voisines ne se
    // confondent pas, même nombreuses.
    let hue = (0.08 + rank as f32 * 0.381_966).fract();
    egui::ecolor::Hsva::new(hue, 0.55, 0.62, 1.0).into()
}

/// Les pistes de rangs `kept` sont seules à jouer : toutes les autres sont
/// coupées, et il y en a d'autres.
fn alone(shown: &[Track], kept: &[usize]) -> bool {
    let tracks = || {
        shown
            .iter()
            .enumerate()
            .filter(|(_, track)| track.head.is_none())
    };
    tracks().count() > kept.len() && tracks().all(|(row, track)| track.muted != kept.contains(&row))
}

/// Pas des numéros de mesure : assez large pour qu'ils ne se touchent pas.
fn ruler_step(bar_width: f32) -> u64 {
    [1, 2, 4, 8, 16, 32, 64, 128]
        .into_iter()
        .find(|&step| step as f32 * bar_width >= 34.0)
        .unwrap_or(256)
}

/// Ce que montre la frise sous le pointeur.
#[derive(Clone, Debug, PartialEq)]
enum Spot {
    /// Une section de la forme, par son rang.
    Section(usize),
    /// Une mesure, comptée à partir de 0.
    Bar(u64),
    /// Une case d'une piste qui attend son départ : la piste, puis le début
    /// et la fin de la case, en temps.
    Cue(usize, f64, f64),
    Mute(usize),
    Solo(usize),
    /// Le nom d'une piste.
    Name(usize),
}

/// Glisser en cours dans la frise.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Gesture {
    /// Dans une piste qui attend son départ : la piste, et la case où le
    /// glisser a commencé, en temps.
    Cue(usize, f64, f64),
    /// Sur le nom d'une piste, pour la déplacer.
    Track(usize),
}

/// Ce qu'un glisser en cours ferait s'il s'arrêtait là.
#[derive(Clone, Copy)]
enum Pending {
    /// Le départ de la piste, tenu d'un instant à un autre, en temps.
    Cue(usize, f64, f64),
    /// La ligne, glissée devant celle de ce rang (ou après la dernière), le
    /// pointeur sur cette ligne-ci.
    Track(usize, usize, Option<usize>),
}

/// Place de la frise à l'écran.
struct Layout {
    /// Toute la frise, pistes défilées comprises.
    rect: Rect,
    /// Coin haut gauche de ce qui reste en place quand la frise défile : la
    /// colonne des noms et les lignes du haut.
    pinned: Pos2,
    bar_width: f32,
    bars: u64,
    /// Longueur d'une mesure, en temps.
    bar: f64,
    tracks: usize,
    sections: bool,
    /// Hauteur de la ligne des accords : nulle quand le morceau n'a pas de
    /// grille.
    chords: f32,
    /// Pistes qui attendent leur départ : la case où on le pose, en temps.
    /// C'est la division de la piste, ou la mesure quand la frise est trop
    /// petite pour la viser.
    cells: Vec<Option<f64>>,
}

/// Plus petite case où poser un départ, en points : en dessous, la frise
/// le pose à la mesure.
const CUE_CELL: f32 = 5.0;

impl Layout {
    /// Bord gauche des mesures.
    fn lanes_left(&self) -> f32 {
        self.rect.left() + GUTTER
    }

    fn x_of(&self, beats: f64) -> f32 {
        self.lanes_left() + (beats / self.bar) as f32 * self.bar_width
    }

    /// Hauteur des lignes du haut : sections, accords et règle des mesures.
    fn head(&self) -> f32 {
        HEADER + self.chords + RULER
    }

    fn row_top(&self, row: usize) -> f32 {
        self.rect.top() + self.head() + row as f32 * ROW
    }

    /// Boutons « M » et « S » de la piste `row`.
    fn buttons(&self, row: usize) -> [Rect; 2] {
        let top = self.row_top(row) + (ROW - BUTTON) / 2.0;
        [0.0, 1.0].map(|rank| {
            Rect::from_min_size(
                pos2(self.pinned.x + 4.0 + rank * (BUTTON + 3.0), top),
                vec2(BUTTON, BUTTON),
            )
        })
    }

    /// Ligne sous l'ordonnée `y`.
    fn row_at(&self, y: f32) -> Option<usize> {
        let row = ((y - self.row_top(0)) / ROW).floor();
        (row >= 0.0 && (row as usize) < self.tracks).then_some(row as usize)
    }

    /// Rang où tomberait une piste lâchée à l'ordonnée `y` : devant la piste
    /// de ce rang, ou après la dernière.
    fn slot_at(&self, y: f32) -> usize {
        let slot = ((y - self.row_top(0)) / ROW).round().max(0.0);
        (slot as usize).min(self.tracks)
    }

    /// Case de la piste `row` sous l'abscisse `x` : son début et sa fin, en
    /// temps, ramenés dans le morceau. La grille repart à chaque mesure.
    fn cell_at(&self, row: usize, x: f32) -> Option<(f64, f64)> {
        let cell = (*self.cells.get(row)?)?;
        let bar = self.bar_at(x) as f64 * self.bar;
        let beats = f64::from((x - self.lanes_left()) / self.bar_width) * self.bar;
        let inside = (beats - bar).clamp(0.0, self.bar - 1e-6);
        let from = bar + (inside / cell + 1e-9).floor() * cell;
        Some((from, (from + cell).min(bar + self.bar)))
    }

    /// Mesure sous l'abscisse `x`, ramenée dans le morceau.
    fn bar_at(&self, x: f32) -> u64 {
        let bar = ((x - self.lanes_left()) / self.bar_width).floor().max(0.0);
        (bar as u64).min(self.bars.saturating_sub(1))
    }

    fn spot(&self, at: Pos2, form: &Form) -> Option<Spot> {
        if !self.rect.contains(at) {
            return None;
        }
        let under_top = at.y >= self.pinned.y + self.head();
        let row = ((at.y - self.row_top(0)) / ROW).floor();
        let row = (under_top && row >= 0.0 && (row as usize) < self.tracks).then_some(row as usize);
        if at.x < self.pinned.x + GUTTER {
            let row = row?;
            let [mute, solo] = self.buttons(row);
            return Some(match () {
                () if mute.expand(1.5).contains(at) => Spot::Mute(row),
                () if solo.expand(1.5).contains(at) => Spot::Solo(row),
                () => Spot::Name(row),
            });
        }
        let bar = ((at.x - self.lanes_left()) / self.bar_width).floor();
        if bar < 0.0 || bar as u64 >= self.bars {
            return None;
        }
        let bar = bar as u64;
        if self.sections && at.y < self.pinned.y + HEADER {
            return form.part_at(bar).map(|(rank, _)| Spot::Section(rank));
        }
        if let Some((row, (from, to))) = row.and_then(|row| Some((row, self.cell_at(row, at.x)?))) {
            return Some(Spot::Cue(row, from, to));
        }
        Some(Spot::Bar(bar))
    }
}

impl PatchEditor {
    /// Dessine la frise du morceau, sur toute la largeur offerte. À appeler
    /// avant [`PatchEditor::show`], dans son propre panneau.
    pub fn timeline(&mut self, ui: &mut Ui, patch: &mut Patch) -> Vec<Change> {
        let mut changes = Vec::new();
        // Ce que la frise change au patch (forme, boucle, pistes coupées)
        // ne doit pas faire croire à `show` que le patch a changé sans lui.
        let synced = *patch == self.mirror;
        let before = (patch.form_text().to_owned(), patch.playback_loop());
        let groups_before = patch.track_groups().to_vec();
        self.form_field(ui, patch, &mut changes);
        self.chords_field(ui, patch, &mut changes);
        self.rename_group(ui, patch);
        let form = patch.form();
        let shown = self.track_rows(patch);
        if shown.is_empty() {
            ui.weak(
                "Aucune piste : ajoutez un module « Motif », « Percussions », « Piano roll », \
                 « Séquenceur » ou « Bande son ».",
            );
        }
        let playback_loop = patch.playback_loop();
        let bars = if form.is_empty() {
            let longest = shown.iter().map(|track| track.bars(form.bar())).max();
            let looped = u64::from(playback_loop.end) * u64::from(playback_loop.enabled);
            longest.unwrap_or(EMPTY_BARS).max(looped).max(EMPTY_BARS)
        } else {
            form.bars()
        }
        .min(MAX_SONG_BARS);
        let width = ui.available_width();
        // À 1, tout le morceau tient dans la largeur ; au plus fort, une
        // mesure fait `MAX_BAR`.
        let fit = ((width - GUTTER) / bars as f32).max(MIN_BAR);
        let most = (MAX_BAR / fit).max(1.0);
        self.timeline_zoom = self.timeline_zoom.clamp(1.0, most);
        let bar_width = fit * self.timeline_zoom;
        let step = self.timeline_zoom_step.take();
        let playing = self.playhead.map(|beats| {
            let song = bars as f64 * form.bar();
            (beats.rem_euclid(song) / form.bar()) as f32 * bar_width
        });
        let mut scroll = None;
        let mut zoomed = None;
        let chords = if form.harmony.has_grid() { CHORDS } else { 0.0 };
        let size = vec2(
            GUTTER + bar_width * bars as f32,
            HEADER + chords + RULER + ROW * shown.len() as f32,
        );
        let mut clicked = None;
        let mut double_clicked = None;
        let mut dropped = None;
        let mut menu_action = None;
        let mut area = egui::ScrollArea::both()
            .id_salt("ear-timeline")
            .auto_shrink([false, false]);
        if let Some(offset) = self.timeline_scroll.take() {
            area = area.horizontal_scroll_offset(offset);
        }
        area.show(ui, |ui| {
            let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
            let clip = ui.clip_rect();
            // Ce que la frise montre des mesures, en pixels depuis le
            // début du morceau.
            let offset = clip.left() - rect.left();
            self.timeline_offset = offset;
            let lanes = (clip.width() - GUTTER).max(1.0);
            // La lecture est sortie de ce qu'on voit : la frise la
            // ramène à gauche.
            if let Some(x) = playing
                && (x < offset - 1.0 || x > offset + lanes + 1.0)
            {
                scroll = Some((x - (bar_width / 2.0).min(40.0)).max(0.0));
            }
            // Grossir : Ctrl + molette ou pincement autour du pointeur,
            // boutons autour du milieu.
            let pointer = response.hover_pos().map(|at| at.x - clip.left() - GUTTER);
            let wheel = match pointer {
                Some(_) => ui.input(|i| i.zoom_delta()),
                None => 1.0,
            };
            let factor = step.unwrap_or(wheel);
            let wanted = (self.timeline_zoom * factor).clamp(1.0, most);
            if wanted != self.timeline_zoom {
                let anchor = match step {
                    Some(_) => lanes / 2.0,
                    None => pointer.unwrap_or(lanes / 2.0).max(0.0),
                };
                let ratio = wanted / self.timeline_zoom;
                scroll = Some(((offset + anchor) * ratio - anchor).max(0.0));
                zoomed = Some(wanted);
            }
            let layout = Layout {
                rect,
                pinned: pos2(rect.left().max(clip.left()), rect.top().max(clip.top())),
                bar_width,
                bars,
                bar: form.bar(),
                tracks: shown.len(),
                sections: !form.is_empty(),
                chords,
                cells: shown
                    .iter()
                    .map(|track| {
                        let fits =
                            track.grain / form.bar() * f64::from(bar_width) >= f64::from(CUE_CELL);
                        track.cues.as_ref().map(|_| match fits {
                            true => track.grain,
                            false => form.bar(),
                        })
                    })
                    .collect(),
            };
            let hovered = response.hover_pos().and_then(|at| layout.spot(at, &form));
            // Un glisser dans une piste qui attend son départ : le départ est
            // tenu de la mesure où il commence à celle où il finit. Un
            // glisser sur le nom d'une piste la déplace parmi les autres.
            if response.drag_started() {
                let origin = ui.input(|i| i.pointer.press_origin());
                let spot = origin.and_then(|at| layout.spot(at, &form));
                self.timeline_drag = match spot {
                    Some(Spot::Cue(row, from, to)) => Some(Gesture::Cue(row, from, to)),
                    Some(Spot::Name(row)) => Some(Gesture::Track(row)),
                    _ => None,
                };
            }
            let pointer = response.interact_pointer_pos();
            let pending =
                match (self.timeline_drag, pointer) {
                    (Some(Gesture::Cue(row, from, to)), Some(at)) if row < shown.len() => {
                        let (start, end) = layout.cell_at(row, at.x).unwrap_or((from, to));
                        Some(Pending::Cue(row, from.min(start), to.max(end)))
                    }
                    (Some(Gesture::Track(row)), Some(at)) if row < shown.len() => Some(
                        Pending::Track(row, layout.slot_at(at.y), layout.row_at(at.y)),
                    ),
                    _ => None,
                };
            if response.drag_stopped() {
                dropped = pending;
                self.timeline_drag = None;
            }
            let preview = pending.filter(|_| response.dragged());
            self.paint_timeline(
                ui,
                &layout,
                &form,
                &shown,
                playback_loop,
                hovered.as_ref(),
                preview,
            );
            if let Some(spot) = &hovered {
                let help = match spot {
                    Spot::Section(rank) => format!(
                        "Section « {} » : cliquer pour la jouer en boucle, cliquer encore \
                             pour libérer la lecture.",
                        form.parts[*rank].name
                    ),
                    Spot::Bar(bar) => {
                        format!("Cliquer : placer la lecture à la mesure {}.", bar + 1)
                    }
                    Spot::Cue(row, from, to) => {
                        let cues = shown[*row].cues.as_ref();
                        let bar = form.bar();
                        let action = match cues.and_then(|cues| cues.span_at(*from, bar)) {
                            Some(_) => "retirer ce départ".to_owned(),
                            None => {
                                let mut here = Cues::default();
                                here.stretch(*from, *to, bar);
                                format!("donner le départ en {}", here.write())
                            }
                        };
                        format!(
                            "{} attend son départ. Cliquer : {action}. Glisser : tenir le \
                             départ plus longtemps, le texte y reprend. La « Granularité » \
                             du module dit où un départ peut tomber ; grossir la frise pour \
                             viser les plus fines. Pour placer la lecture, cliquer dans la \
                             règle des mesures.",
                            shown[*row].title
                        )
                    }
                    Spot::Mute(row) if shown[*row].head.is_some() => {
                        "Couper toutes les pistes du groupe.".to_owned()
                    }
                    Spot::Name(row) if shown[*row].head.is_some() => format!(
                        "Groupe « {} » : ses départs, posés dans ses mesures, lancent toutes \
                         ses pistes. Double-clic : le renommer. Glisser : le déplacer. Clic \
                         droit : le renommer ou le défaire.",
                        shown[*row].title
                    ),
                    Spot::Mute(_) => "Couper cette piste.".to_owned(),
                    Spot::Solo(_) => {
                        "Solo : couper toutes les autres pistes ; cliquer encore pour les \
                             rendre."
                            .to_owned()
                    }
                    Spot::Name(row) => format!(
                        "{} : {}. Double-clic : montrer le module sur le plan de \
                         travail. Glisser : déplacer la piste, ou la poser dans un groupe. \
                         Clic droit : la grouper.",
                        shown[*row].title,
                        match &shown[*row].sound {
                            Some(sound) => format!(
                                "{} de son, dont on voit le volume",
                                crate::sound::clock(sound.region.length)
                            ),
                            None => format!("{} notes", shown[*row].notes.pattern.notes.len()),
                        }
                    ),
                };
                response.clone().on_hover_text_at_pointer(help);
            }
            let spot = response
                .interact_pointer_pos()
                .and_then(|at| layout.spot(at, &form));
            if response.double_clicked() {
                double_clicked = spot.clone();
            } else if response.clicked() {
                clicked = spot.clone();
            }
            // Clic droit sur une ligne : grouper, sortir du groupe, renommer.
            if response.secondary_clicked() {
                let row = match spot {
                    Some(Spot::Name(row) | Spot::Cue(row, ..)) => Some(row),
                    Some(Spot::Mute(row) | Spot::Solo(row)) => Some(row),
                    _ => response
                        .interact_pointer_pos()
                        .and_then(|at| layout.row_at(at.y)),
                };
                self.timeline_menu = row.map(|row| match shown[row].head {
                    Some(id) => MenuTarget::Group(id),
                    None => {
                        let group = shown[row].member.as_ref().map(|(id, _)| *id);
                        MenuTarget::Track(shown[row].key(), group)
                    }
                });
            }
            let target = self.timeline_menu.clone();
            let groups: Vec<(u32, String)> = shown
                .iter()
                .filter_map(|track| Some((track.head?, track.title.clone())))
                .collect();
            response.context_menu(|ui| match &target {
                Some(MenuTarget::Group(id)) => {
                    if ui.button("Renommer…").clicked() {
                        menu_action = Some(MenuAction::Rename(*id));
                        ui.close_menu();
                    }
                    if ui.button("Dégrouper").clicked() {
                        menu_action = Some(MenuAction::Dissolve(*id));
                        ui.close_menu();
                    }
                }
                Some(MenuTarget::Track(key, group)) => {
                    if ui.button("Grouper").clicked() {
                        menu_action = Some(MenuAction::Group(key.clone()));
                        ui.close_menu();
                    }
                    for (id, name) in groups.iter().filter(|(id, _)| Some(*id) != *group) {
                        if ui.button(format!("Ajouter à « {name} »")).clicked() {
                            menu_action = Some(MenuAction::AddTo(*id, key.clone()));
                            ui.close_menu();
                        }
                    }
                    if group.is_some() && ui.button("Sortir du groupe").clicked() {
                        menu_action = Some(MenuAction::Leave(key.clone()));
                        ui.close_menu();
                    }
                }
                None => {
                    ui.weak("Clic droit sur une piste pour la grouper.");
                }
            });
        });
        if let Some(zoom) = zoomed {
            self.timeline_zoom = zoom;
        }
        if scroll.is_some() {
            self.timeline_scroll = scroll;
            ui.ctx().request_repaint();
        }
        let beats = form.bar();
        let mute = |patch: &mut Patch, track: &Track, muted: bool| {
            if track.head.is_none()
                && let Some(level) = patch.subpatch_mut(&track.path)
            {
                let _ = level.set_muted(track.id, muted);
            }
        };
        // Les pistes d'une ligne : la sienne, ou celles de son groupe.
        let covered = |row: usize| -> Vec<usize> {
            match shown[row].head {
                Some(id) => (0..shown.len())
                    .filter(|&other| shown[other].member.as_ref().is_some_and(|m| m.0 == id))
                    .collect(),
                None => vec![row],
            }
        };
        let set_cues = |patch: &mut Patch, track: &Track, cues: &Cues| {
            if let Some(id) = track.head {
                return patch.set_track_group_cues(id, cues);
            }
            let level = patch.subpatch_mut(&track.path);
            level.is_some_and(|level| level.set_cues(track.id, &cues.write()).is_ok())
        };
        let mut reordered = false;
        match menu_action {
            Some(MenuAction::Group(key)) => {
                // Le groupe prend la place de la piste.
                patch.set_track_order(
                    shown
                        .iter()
                        .filter(|t| t.head.is_none())
                        .map(Track::key)
                        .collect(),
                );
                if patch.group_tracks(&[key]).is_some() {
                    changes.push(Change::Structure);
                }
            }
            Some(MenuAction::AddTo(id, key)) => {
                if patch.add_track_to_group(id, &key, None) {
                    changes.push(Change::Structure);
                }
            }
            Some(MenuAction::Leave(key)) => {
                if patch.ungroup_track(&key) {
                    changes.push(Change::Structure);
                }
            }
            Some(MenuAction::Dissolve(id)) => {
                if patch.remove_track_group(id) {
                    changes.push(Change::Structure);
                }
            }
            Some(MenuAction::Rename(id)) => self.start_group_rename(id, patch),
            None => {}
        }
        match dropped {
            Some(Pending::Cue(row, from, to)) => {
                if let Some(mut cues) = shown[row].cues.clone() {
                    cues.stretch(from, to, form.bar());
                    if set_cues(patch, &shown[row], &cues) {
                        changes.push(Change::Structure);
                    }
                }
            }
            // Lâchée là où elle était : rien ne bouge.
            Some(Pending::Track(row, slot, over)) => {
                let before = items_of(&shown);
                let after = rearrange(&before, row, slot, over);
                if after != before {
                    if apply_items(patch, &after) {
                        changes.push(Change::Structure);
                    }
                    reordered = true;
                }
            }
            _ => {}
        }
        // Double-clic sur le nom d'une piste : le plan de travail montre son
        // module ; sur celui d'un groupe : il se renomme.
        if let Some(Spot::Name(row)) = double_clicked {
            match shown[row].head {
                Some(id) => self.start_group_rename(id, patch),
                None => self.focus = Some((shown[row].path.clone(), shown[row].id)),
            }
        }
        match clicked {
            Some(Spot::Cue(row, from, to)) => {
                if let Some(mut cues) = shown[row].cues.clone() {
                    cues.toggle(from, to, form.bar());
                    if set_cues(patch, &shown[row], &cues) {
                        changes.push(Change::Structure);
                    }
                }
            }
            Some(Spot::Section(rank)) => {
                let part = &form.parts[rank];
                let wanted = PlaybackLoop {
                    enabled: true,
                    start: part.start as u32 + 1,
                    end: (part.start + part.bars) as u32,
                    whole: false,
                };
                if playback_loop == wanted {
                    patch.set_playback_loop(PlaybackLoop {
                        enabled: false,
                        ..wanted
                    });
                } else {
                    patch.set_playback_loop(wanted);
                    self.seek(part.start as f64 * beats, &mut changes);
                }
            }
            Some(Spot::Bar(bar)) => self.seek(bar as f64 * beats, &mut changes),
            Some(Spot::Mute(row)) => {
                for other in covered(row) {
                    mute(patch, &shown[other], !shown[row].muted);
                }
                changes.push(Change::Structure);
            }
            Some(Spot::Solo(row)) => {
                // Déjà seule : toutes les pistes reviennent.
                let kept = covered(row);
                let alone = alone(&shown, &kept);
                for (other, track) in shown.iter().enumerate() {
                    mute(patch, track, !alone && !kept.contains(&other));
                }
                changes.push(Change::Structure);
            }
            Some(Spot::Name(_)) | None => {}
        }
        let changed = before != (patch.form_text().to_owned(), patch.playback_loop())
            || reordered
            || groups_before != patch.track_groups()
            || changes.contains(&Change::Structure);
        if synced && changed {
            self.mirror = patch.clone();
        }
        changes
    }

    /// Lignes de la frise : les pistes du morceau dans l'ordre choisi (les
    /// autres suivent, de haut en bas), rangées par groupes.
    fn track_rows(&mut self, patch: &Patch) -> Vec<Track> {
        let form_text = patch.form_text().to_owned();
        let form = patch.form();
        let mut shown = Vec::new();
        tracks(
            patch,
            &[],
            "",
            (&form_text, &form),
            (&mut self.patterns, &self.sounds, patch.tempo()),
            &mut shown,
        );
        let order = patch.track_order();
        if !order.is_empty() {
            let rank = |track: &Track| {
                let key = track.key();
                order.iter().position(|other| *other == key)
            };
            shown.sort_by_key(|track| rank(track).unwrap_or(usize::MAX));
        }
        arrange(patch, shown, &form)
    }

    /// Les pistes de la frise, de haut en bas : ce qui les désigne, leur
    /// titre, et si elles sont coupées.
    pub(crate) fn track_titles(&mut self, patch: &Patch) -> Vec<(TrackKey, String, bool)> {
        let rows = self.track_rows(patch);
        let tracks = rows.iter().filter(|track| track.head.is_none());
        tracks
            .map(|track| (track.key(), track.title.clone(), track.muted))
            .collect()
    }

    /// Rang du ruban de chaque piste du morceau (voir [`ribbon_ranks`]).
    pub(crate) fn track_ribbons(&mut self, patch: &Patch) -> HashMap<TrackKey, usize> {
        let rows = self.track_rows(patch);
        let ranks = ribbon_ranks(&rows);
        let tracks = rows.iter().zip(ranks);
        tracks
            .filter(|(track, _)| track.head.is_none())
            .map(|(track, rank)| (track.key(), rank))
            .collect()
    }

    /// Boutons de la « Box » : un par groupe de pistes et un par piste sans
    /// groupe, dans l'ordre de la frise.
    pub(crate) fn box_items(&mut self, patch: &Patch) -> Vec<BoxItem> {
        let rows = self.track_rows(patch);
        let ranks = ribbon_ranks(&rows);
        let mut items = Vec::new();
        for (row, track) in rows.iter().enumerate() {
            if track.member.is_some() {
                continue;
            }
            let Some(id) = track.head else {
                let key = track.key();
                let node = patch.track_node(&key);
                let cued = node.is_some_and(|node| node.is_cued());
                let held = node.is_some_and(|node| node.param("start").unwrap_or(0.0) >= 0.5);
                items.push(BoxItem {
                    active: !cued || held || patch.launched().contains(&key),
                    slot: BoxSlot::Track(key),
                    title: track.title.clone(),
                    tracks: 1,
                    muted: track.muted,
                    ribbon: ranks[row],
                });
                continue;
            };
            let members = rows[row + 1..].iter().take_while(|t| t.member.is_some());
            items.push(BoxItem {
                slot: BoxSlot::Group(id),
                title: track.title.clone(),
                tracks: members.count(),
                active: patch.track_group(id).is_some_and(|group| group.live),
                muted: track.muted,
                ribbon: ranks[row],
            });
        }
        items
    }

    /// Ouvre le champ où se renomme le groupe de pistes `id`.
    fn start_group_rename(&mut self, id: u32, patch: &Patch) {
        if let Some(group) = patch.track_group(id) {
            self.group_rename = Some((id, group.name.clone(), true));
        }
    }

    /// Champ où se renomme un groupe de pistes : Entrée applique, Échap
    /// abandonne.
    fn rename_group(&mut self, ui: &mut Ui, patch: &mut Patch) {
        let Some((id, mut name, fresh)) = self.group_rename.take() else {
            return;
        };
        let mut open = true;
        let mut done = false;
        egui::Window::new("Nom du groupe")
            .id(egui::Id::new("ear-track-group-name"))
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ui.ctx(), |ui| {
                ui.horizontal(|ui| {
                    let field = ui.add(egui::TextEdit::singleline(&mut name).desired_width(180.0));
                    if fresh {
                        field.request_focus();
                    }
                    let entered =
                        field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if ui.button("Renommer").clicked() || entered {
                        patch.rename_track_group(id, &name);
                        done = true;
                    }
                });
            });
        let escaped = ui.input(|i| i.key_pressed(egui::Key::Escape));
        if open && !done && !escaped {
            self.group_rename = Some((id, name, false));
        }
    }

    /// Place la lecture à `beats` temps du début du morceau.
    fn seek(&mut self, beats: f64, changes: &mut Vec<Change>) {
        self.playback_start = beats;
        changes.push(Change::Seek(beats));
    }

    /// Champ où s'écrit la forme : elle s'applique à Entrée ou en quittant
    /// le champ, si elle se lit.
    fn form_field(&mut self, ui: &mut Ui, patch: &mut Patch, changes: &mut Vec<Change>) {
        let memory = ui.id().with("ear-form");
        let applied = patch.form_text().to_owned();
        let mut draft = ui
            .data(|d| d.get_temp::<String>(memory))
            .unwrap_or_else(|| applied.clone());
        let error = parse_form(&draft).err();
        let mut composed = None;
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Forme").strong())
                .on_hover_text(FORM_SYNTAX);
            let form = patch.form();
            let summary = if form.is_empty() {
                "pas de forme : chaque motif tourne en boucle".to_owned()
            } else {
                let seconds = form.beats() as f32 * 60.0 / patch.tempo();
                format!(
                    "{} mesures · {}:{:02}",
                    form.bars(),
                    seconds as u32 / 60,
                    seconds as u32 % 60
                )
            };
            // Le résumé à droite, le champ sur ce qui reste.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let zoom = "Grossir ou réduire la frise. Aussi : Ctrl + molette (⌘ + molette), \
                            ou pincer, sur la frise.";
                if ui.small_button("+").on_hover_text(zoom).clicked() {
                    self.timeline_zoom_step = Some(ZOOM_STEP);
                }
                if ui.small_button("−").on_hover_text(zoom).clicked() {
                    self.timeline_zoom_step = Some(1.0 / ZOOM_STEP);
                }
                let mut open = false;
                let composing = ui.menu_button("Composer", |ui| {
                    let host = crate::compose::Host {
                        song: patch,
                        listening: self.audition_available.then(|| self.composition_heard()),
                        playhead: self.audition_playhead,
                        accent: ribbon(1),
                    };
                    composed = crate::compose::panel(ui, memory.with("compose"), &host);
                    open = true;
                });
                // Un menu ouvert ne rend rien : c'est son contenu qui le dit.
                self.composing = open;
                composing.response.on_hover_text(
                    "Écrire les pistes du morceau d'après sa forme, sa grille et un style : \
                     batterie, basse, accords, arpège, mélodie.",
                );
                ui.weak(summary);
                if let Some(error) = &error {
                    ui.colored_label(ui.visuals().error_fg_color, &error.message);
                } else if draft != applied {
                    ui.weak("Entrée : appliquer");
                }
                let field = ui.add(
                    egui::TextEdit::singleline(&mut draft)
                        .id(memory.with("edit"))
                        .font(egui::TextStyle::Monospace)
                        .desired_width(f32::INFINITY)
                        .hint_text(theme::hint("vide · ex. : intro@4 A@8 A B@8 A").italics()),
                );
                if field.lost_focus() && draft != applied && patch.set_form(draft.clone()).is_ok() {
                    changes.push(Change::Structure);
                }
            });
        });
        match composed {
            Some(crate::compose::Action::Keep(plan)) => {
                self.hear_composition(None, patch);
                changes.extend(self.keep_composition(&plan, patch));
                // La forme a pu être écrite : le champ la montre.
                draft = patch.form_text().to_owned();
            }
            Some(crate::compose::Action::Listen(plan)) => self.hear_composition(Some(plan), patch),
            Some(crate::compose::Action::Stop) => self.hear_composition(None, patch),
            None => {}
        }
        ui.data_mut(|d| {
            if draft == patch.form_text() {
                d.remove::<String>(memory);
            } else {
                d.insert_temp(memory, draft);
            }
        });
    }

    /// Champ où s'écrit la grille d'accords, sous la forme : elle s'applique
    /// à ⌘ + Entrée ou en quittant le champ, si elle se lit.
    fn chords_field(&mut self, ui: &mut Ui, patch: &mut Patch, changes: &mut Vec<Change>) {
        let memory = ui.id().with("ear-chords");
        let edit = memory.with("edit");
        let applied = patch.chords_text().to_owned();
        let mut draft = ui
            .data(|d| d.get_temp::<String>(memory))
            .unwrap_or_else(|| applied.clone());
        let error = ear_patch::check_chords(&draft).err();
        // Dans un champ de plusieurs lignes, Entrée passe à la ligne.
        let typing = ui.memory(|m| m.has_focus(edit));
        let entered =
            typing && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter));
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Grille").strong())
                .on_hover_text(GRID_SYNTAX);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                ui.weak(format!("en {}", patch.key().name().to_lowercase()))
                    .on_hover_text(
                        "La tonalité du morceau, réglée dans la barre du haut : c'est elle \
                         que suivent les accords écrits en degrés (I, vi, bVII).",
                    );
                if let Some(error) = &error {
                    ui.colored_label(ui.visuals().error_fg_color, &error.message);
                } else if draft != applied {
                    ui.weak("⌘ + Entrée : appliquer");
                }
                let field = ui.add(
                    egui::TextEdit::multiline(&mut draft)
                        .id(edit)
                        .font(egui::TextStyle::Monospace)
                        .desired_rows(1)
                        .desired_width(f32::INFINITY)
                        .hint_text(theme::hint("vide · ex. : C Am F G7").italics()),
                );
                let left = field.lost_focus() || entered;
                if left && draft != applied && patch.set_chords(draft.clone()).is_ok() {
                    changes.push(Change::Structure);
                }
            });
        });
        ui.data_mut(|d| {
            if draft == patch.chords_text() {
                d.remove::<String>(memory);
            } else {
                d.insert_temp(memory, draft);
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_timeline(
        &self,
        ui: &Ui,
        layout: &Layout,
        form: &Form,
        shown: &[Track],
        playback_loop: PlaybackLoop,
        hovered: Option<&Spot>,
        pending: Option<Pending>,
    ) {
        let visuals = ui.visuals();
        let painter = ui.painter_at(layout.rect.intersect(ui.clip_rect()));
        let clip = painter.clip_rect();
        let beats_per_bar = layout.bar;
        let lanes = Rect::from_min_max(
            pos2(layout.lanes_left(), layout.row_top(0)),
            layout.rect.max,
        );
        let names = form.names();
        let color_of =
            |name: &str| section_color(names.iter().position(|other| *other == name).unwrap_or(0));
        let small = FontId::proportional(10.5);
        // Le ruban de chaque ligne : éteint quand elle est coupée.
        let ranks = ribbon_ranks(shown);
        let ribbon_of = |row: usize| match shown[row].muted {
            true => OFF,
            false => ribbon(ranks[row]),
        };

        // Fond des pistes, une sur deux un peu plus claire ; l'en-tête d'un
        // groupe se détache.
        for (row, track) in shown.iter().enumerate() {
            let top = layout.row_top(row);
            let fill = if track.head.is_some() {
                visuals.widgets.inactive.bg_fill.gamma_multiply(0.45)
            } else if row % 2 == 0 {
                visuals.extreme_bg_color
            } else {
                visuals
                    .extreme_bg_color
                    .lerp_to_gamma(visuals.panel_fill, 0.6)
            };
            painter.rect_filled(
                Rect::from_min_max(pos2(lanes.left(), top), pos2(lanes.right(), top + ROW)),
                0.0,
                fill,
            );
        }
        // Chaque section teinte ses mesures, sur toute la hauteur.
        for part in &form.parts {
            let (start, end) = form.span(part);
            let rect = Rect::from_min_max(
                pos2(layout.x_of(start), lanes.top()),
                pos2(layout.x_of(end), lanes.bottom()),
            );
            painter.rect_filled(rect, 0.0, color_of(&part.name).gamma_multiply(0.07));
        }
        // Les notes : leur place dans le temps, leur hauteur dans la piste.
        let first_beat = f64::from((clip.left() - lanes.left()) / layout.bar_width) * beats_per_bar;
        let last_beat = f64::from((clip.right() - lanes.left()) / layout.bar_width) * beats_per_bar;
        let song = layout.bars as f64 * beats_per_bar;
        for (row, track) in shown.iter().enumerate() {
            let pattern = &track.notes.pattern;
            let length = track.length.max(1e-3);
            let top = layout.row_top(row);
            let empty = pattern.notes.is_empty() && track.sound.is_none();
            if empty || top > clip.bottom() || top + ROW < clip.top() {
                continue;
            }
            let (low, high) = track.notes.range;
            let span = f32::from(high - low).max(1.0);
            let color = ribbon_of(row);
            // La source tourne d'un bout à l'autre du morceau ; celle qui
            // attend son départ ne joue que là où il est donné, et là où un
            // départ donné à la main la fait jouer en ce moment.
            let mut turns = Vec::new();
            // Une bande son sans boucle ne joue qu'une fois.
            let once = track.sound.as_ref().filter(|sound| !sound.region.looped);
            match &track.cues {
                None if once.is_some() => turns.push(CueRun {
                    start: 0.0,
                    offset: 0.0,
                    length,
                }),
                None => {
                    let mut turn = (first_beat.max(0.0) / length).floor() * length;
                    while turn < song.min(last_beat) {
                        turns.push(CueRun {
                            start: turn,
                            offset: 0.0,
                            length,
                        });
                        turn += length;
                    }
                }
                Some(_) => {
                    turns.extend(track.runs.iter().copied());
                    let here = track.path == self.path;
                    let at = self.pattern_positions.get(&track.id).filter(|_| here);
                    if let (Some(&at), Some(playhead)) = (at, self.playhead) {
                        // Le texte en cours : celui où se trouve la lecture
                        // du module.
                        let inside = |text: &&CueText| {
                            (text.offset..text.offset + text.length).contains(&at)
                        };
                        let (offset, length) = match track.texts.iter().find(inside) {
                            Some(text) => (text.offset, text.length),
                            None => (0.0, length),
                        };
                        let start = playhead.rem_euclid(song) - (at - offset);
                        if turns.iter().all(|turn| (turn.start - start).abs() > 0.05) {
                            turns.push(CueRun {
                                start,
                                offset,
                                length,
                            });
                        }
                    }
                }
            }
            for turn in turns {
                if turn.start > last_beat || turn.start + turn.length < first_beat {
                    continue;
                }
                // Une source qui ne suit pas la forme : ses reprises en
                // retrait.
                let color = if turn.start > 0.0 && track.cues.is_none() {
                    color.gamma_multiply(0.55)
                } else {
                    color
                };
                let end = (turn.start + turn.length).min(song);
                if let Some(sound) = &track.sound {
                    // Le volume, colonne par colonne : le son en plein, et
                    // au-dessus la courbe que dessinent le niveau et les
                    // fondus.
                    let middle = top + ROW / 2.0;
                    let half = ROW / 2.0 - 3.0;
                    let per_point = beats_per_bar / f64::from(layout.bar_width);
                    let from = layout.x_of(turn.start.max(first_beat)).floor();
                    let to = layout.x_of(end.min(last_beat)).ceil();
                    let mut x = from;
                    let mut curve = Vec::new();
                    while x < to {
                        let at = f64::from(x - layout.x_of(turn.start)) * per_point;
                        let (gain, heard) = sound.at(at, at + per_point);
                        let reach = (heard.min(1.0) * half).max(0.5);
                        painter.rect_filled(
                            Rect::from_min_max(
                                pos2(x, middle - reach),
                                pos2(x + 1.0, middle + reach),
                            ),
                            0.0,
                            color.gamma_multiply(0.75),
                        );
                        curve.push(pos2(x + 0.5, middle - gain.min(1.0) * half));
                        x += 1.0;
                    }
                    if sound.loaded.is_some() {
                        let stroke = Stroke::new(1.0, color.gamma_multiply(0.9));
                        painter.add(egui::Shape::line(curve, stroke));
                    }
                    continue;
                }
                // Les notes sont triées par début : on saute celles qui
                // finissent avant le bord gauche, même la plus longue, et
                // celles des textes rangés avant celui-ci.
                let reach = turn.offset + first_beat - turn.start - track.notes.longest;
                let reach = reach.max(turn.offset - 1e-9);
                let from = pattern.notes.partition_point(|note| note.start < reach);
                for note in &pattern.notes[from..] {
                    let start = turn.start + note.start - turn.offset;
                    if start > last_beat || start >= end - 1e-9 {
                        break;
                    }
                    let (left, right) = (
                        layout.x_of(start),
                        layout.x_of(end.min(start + note.length)),
                    );
                    let y = top + 3.0 + (1.0 - f32::from(note.note - low) / span) * (ROW - 8.0);
                    painter.rect_filled(
                        Rect::from_min_max(
                            pos2(left, y),
                            pos2((right - 0.5).max(left + 1.0), y + 2.0),
                        ),
                        0.0,
                        color,
                    );
                }
            }
        }
        // Les départs : leurs mesures cernées de la couleur du ruban ; et
        // celles qu'un glisser est en train de prendre.
        for (row, track) in shown.iter().enumerate() {
            let Some(cues) = &track.cues else {
                continue;
            };
            let top = layout.row_top(row);
            let song = layout.bars as f64 * beats_per_bar;
            let band = |from: f64, to: f64, strength: f32| {
                let left = layout.x_of(from);
                let right = layout.x_of(to.min(song)).max(left + 4.0);
                let zone = Rect::from_min_max(
                    pos2(left + 1.0, top + 1.5),
                    pos2(right - 1.0, top + ROW - 1.5),
                );
                let color = ribbon_of(row).gamma_multiply(strength);
                let stroke = Stroke::new(1.5, color);
                painter.rect_stroke(zone, 3.0, stroke, egui::StrokeKind::Inside);
            };
            // Les départs de son groupe, en retrait derrière les siens.
            if let Some((_, group)) = &track.member {
                for (start, end) in group.spans(beats_per_bar) {
                    band(start, end, 0.45);
                }
            }
            for (start, end) in cues.spans(beats_per_bar) {
                band(start, end, 1.0);
            }
            if let Some(Pending::Cue(dragged, from, to)) = pending
                && dragged == row
            {
                band(from, to, 0.6);
            } else if let Some(Spot::Cue(over, from, to)) = hovered
                && *over == row
            {
                // La case visée, avant le clic.
                band(*from, *to, 0.25);
            }
        }
        // Boucle de lecture : ses mesures éclairées.
        let looped = playback_loop.beats(layout.bar).map(|(start, end)| {
            Rect::from_min_max(
                pos2(layout.x_of(start), layout.pinned.y),
                pos2(layout.x_of(end.min(song)), lanes.bottom()),
            )
        });
        if let Some(looped) = looped {
            painter.rect_filled(looped, 0.0, INK.gamma_multiply(0.05));
        }

        // Lignes du haut : elles restent en place quand les pistes défilent.
        let top = layout.pinned.y;
        let head = Rect::from_min_max(
            pos2(layout.rect.left(), top),
            pos2(layout.rect.right(), top + layout.head()),
        );
        painter.rect_filled(head, 0.0, visuals.panel_fill);
        for (rank, part) in form.parts.iter().enumerate() {
            let (start, end) = form.span(part);
            let rect = Rect::from_min_max(
                pos2(layout.x_of(start) + 0.5, top + 1.0),
                pos2(layout.x_of(end) - 0.5, top + HEADER - 1.0),
            );
            let color = color_of(&part.name);
            let lit = hovered == Some(&Spot::Section(rank));
            painter.rect_filled(
                rect,
                3.0,
                color.gamma_multiply(if lit { 0.75 } else { 0.5 }),
            );
            painter.with_clip_rect(rect.intersect(clip)).text(
                rect.left_center() + vec2(4.0, 0.0),
                Align2::LEFT_CENTER,
                &part.name,
                FontId::proportional(11.5),
                visuals.strong_text_color(),
            );
            // La limite de la section traverse les pistes.
            painter.line_segment(
                [
                    pos2(rect.left() - 0.5, top + HEADER),
                    pos2(rect.left() - 0.5, lanes.bottom()),
                ],
                Stroke::new(1.0, color.gamma_multiply(0.35)),
            );
        }
        // Les accords de la grille, qui reprend après sa fin.
        let song = layout.bars as f64 * beats_per_bar;
        let turn = form.harmony.bars() as f64 * beats_per_bar;
        let turns = if layout.chords > 0.0 && turn > 0.0 {
            (song / turn).ceil() as u64
        } else {
            0
        };
        let spans = (0..turns).flat_map(|rank| {
            let from = rank as f64 * turn;
            let spans = form.harmony.spans().iter();
            spans.map(move |span| (from + span.start, from + span.end, &span.chord))
        });
        for (start, end, chord) in spans {
            let (left, right) = (layout.x_of(start), layout.x_of(end.min(song)));
            let Some(chord) = chord.as_ref().filter(|_| start < song) else {
                continue;
            };
            if right < clip.left() || left > clip.right() {
                continue;
            }
            let line = Rect::from_min_max(
                pos2(left, top + HEADER),
                pos2(right - 1.0, top + HEADER + CHORDS),
            );
            painter.line_segment(
                [line.left_top() + vec2(0.0, 2.0), line.left_bottom()],
                Stroke::new(1.0, visuals.weak_text_color().gamma_multiply(0.6)),
            );
            painter.with_clip_rect(line.intersect(clip)).text(
                line.left_center() + vec2(3.0, 0.0),
                Align2::LEFT_CENTER,
                chord.name(),
                small.clone(),
                visuals.text_color(),
            );
        }
        let ruler = top + HEADER + layout.chords;
        let step = ruler_step(layout.bar_width);
        for bar in (0..layout.bars).step_by(step as usize) {
            let x = layout.x_of(bar as f64 * beats_per_bar);
            if x < clip.left() - 40.0 || x > clip.right() {
                continue;
            }
            painter.line_segment(
                [pos2(x, ruler + 2.0), pos2(x, ruler + RULER)],
                Stroke::new(1.0, visuals.weak_text_color().gamma_multiply(0.6)),
            );
            painter.text(
                pos2(x + 3.0, ruler + RULER / 2.0),
                Align2::LEFT_CENTER,
                (bar + 1).to_string(),
                small.clone(),
                visuals.weak_text_color(),
            );
        }
        if let Some(looped) = looped {
            let bracket = Rect::from_min_max(
                pos2(looped.left(), ruler + RULER - 3.0),
                pos2(looped.right(), ruler + RULER),
            );
            painter.rect_filled(bracket, 0.0, INK);
        }
        // Position de lecture, en rouge : c'est ce qui joue. À l'arrêt, celle
        // d'où elle partira.
        let (position, color) = match self.playhead {
            Some(playing) => (playing.rem_euclid(song), LIVE),
            None => (self.playback_start.min(song), visuals.weak_text_color()),
        };
        let x = layout.x_of(position);
        painter.line_segment(
            [pos2(x, top + HEADER), pos2(x, lanes.bottom())],
            Stroke::new(1.5, color),
        );
        painter.add(egui::Shape::convex_polygon(
            vec![
                pos2(x - 4.0, top + HEADER),
                pos2(x + 4.0, top + HEADER),
                pos2(x, top + HEADER + 6.0),
            ],
            color,
            Stroke::NONE,
        ));

        // Colonne des noms, par-dessus les notes qui défilent dessous.
        let gutter = Rect::from_min_max(
            pos2(layout.pinned.x, layout.rect.top()),
            pos2(layout.pinned.x + GUTTER, layout.rect.bottom()),
        );
        painter.rect_filled(gutter, 0.0, visuals.panel_fill);
        for (row, track) in shown.iter().enumerate() {
            let center = layout.row_top(row) + ROW / 2.0;
            let kept: Vec<usize> = match track.head {
                Some(id) => (0..shown.len())
                    .filter(|&other| shown[other].member.as_ref().is_some_and(|m| m.0 == id))
                    .collect(),
                None => vec![row],
            };
            let alone = alone(shown, &kept);
            // L'en-tête d'un groupe se détache ; ses pistes sont en retrait.
            if track.head.is_some() {
                let band = Rect::from_min_max(
                    pos2(gutter.left(), layout.row_top(row)),
                    pos2(gutter.right(), layout.row_top(row) + ROW),
                );
                painter.rect_filled(
                    band,
                    0.0,
                    visuals.widgets.inactive.bg_fill.gamma_multiply(0.6),
                );
            }
            let indent = if track.member.is_some() { 10.0 } else { 0.0 };
            let states = [
                ("M", track.muted, Spot::Mute(row)),
                ("S", alone, Spot::Solo(row)),
            ];
            for (rect, (letter, active, spot)) in layout.buttons(row).into_iter().zip(states) {
                let fill = match (active, hovered == Some(&spot)) {
                    (true, _) => INK,
                    (false, true) => visuals.widgets.hovered.bg_fill,
                    (false, false) => visuals.widgets.inactive.bg_fill,
                };
                painter.rect_filled(rect, 3.0, fill);
                painter.text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    letter,
                    small.clone(),
                    if active {
                        BACKGROUND
                    } else {
                        visuals.text_color()
                    },
                );
            }
            // Le nom, dans une étiquette au contour de son ruban.
            let left = layout.buttons(row)[1].right() + 5.0 + indent;
            let tag = Rect::from_min_max(
                pos2(left, layout.row_top(row) + 2.0),
                pos2(gutter.right() - 4.0, layout.row_top(row) + ROW - 2.0),
            );
            let outline = Stroke::new(1.5, ribbon_of(row));
            painter.rect_stroke(tag, 3.0, outline, egui::StrokeKind::Inside);
            // Trop long, il finit par des points de suspension ; d'une piste
            // coupée, il est barré.
            let name = tag.shrink2(vec2(5.0, 0.0));
            let ink = match (track.muted, track.head.is_some()) {
                (true, _) => visuals.weak_text_color(),
                (false, true) => visuals.strong_text_color(),
                (false, false) => visuals.text_color(),
            };
            let font = FontId::proportional(if track.head.is_some() { 12.5 } else { 11.5 });
            let mut job = egui::text::LayoutJob::simple_singleline(track.title.clone(), font, ink);
            job.wrap = egui::text::TextWrapping::truncate_at_width(name.width());
            if track.muted {
                job.sections[0].format.strikethrough = Stroke::new(1.0, ink);
            }
            let galley = painter.layout_job(job);
            let at = pos2(name.left(), center - galley.size().y / 2.0);
            painter.with_clip_rect(clip).galley(at, galley, ink);
        }
        // Une piste qu'on déplace : un trait là où elle tomberait.
        if let Some(Pending::Track(_, slot, _)) = pending {
            let y = layout.row_top(slot);
            painter.line_segment(
                [pos2(layout.pinned.x, y), pos2(clip.right(), y)],
                Stroke::new(2.0, INK),
            );
        }
        // Le coin, au-dessus de tout.
        let corner = Rect::from_min_size(pos2(layout.pinned.x, top), vec2(GUTTER, layout.head()));
        painter.rect_filled(corner, 0.0, visuals.panel_fill);
        painter.text(
            corner.left_center() + vec2(6.0, 0.0),
            Align2::LEFT_CENTER,
            if form.is_empty() {
                "Mesures"
            } else {
                "Sections"
            },
            small,
            visuals.weak_text_color(),
        );
        painter.line_segment(
            [gutter.right_top(), gutter.right_bottom()],
            Stroke::new(1.0, visuals.widgets.noninteractive.bg_stroke.color),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ear_patch::PortRef;
    use egui::{Event, Modifiers, PointerButton};

    /// Image dessinée : ce que la frise et l'éditeur ont changé, et les
    /// textes à l'écran avec leur place.
    struct Drawn {
        changes: Vec<Change>,
        texts: Vec<(String, Pos2)>,
    }

    impl Drawn {
        /// Place du texte `wanted`, le plus bas à l'écran s'il y est deux
        /// fois : la frise est sous le plan de travail.
        fn find(&self, wanted: &str) -> Pos2 {
            let found = self.texts.iter().filter(|(text, _)| text == wanted);
            found
                .max_by(|a, b| a.1.y.total_cmp(&b.1.y))
                .unwrap_or_else(|| panic!("« {wanted} » n'est pas dessiné : {:?}", self.texts))
                .1
        }

        fn has(&self, wanted: &str) -> bool {
            self.texts.iter().any(|(text, _)| text == wanted)
        }
    }

    fn draw(
        ctx: &egui::Context,
        editor: &mut PatchEditor,
        patch: &mut Patch,
        events: Vec<Event>,
    ) -> Drawn {
        // Le temps avance d'une image à l'autre : deux clics de suite ne
        // font pas un double clic.
        let frame = ctx.data_mut(|d| {
            let frames = d.get_temp_mut_or_default::<u32>(egui::Id::new("ear-test-frames"));
            *frames += 1;
            *frames
        });
        let mut changes = Vec::new();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 900.0))),
            time: Some(f64::from(frame) * 0.4),
            events,
            ..Default::default()
        };
        let output = ctx.run(input, |ctx| {
            egui::TopBottomPanel::bottom("ear-timeline")
                .default_height(200.0)
                .show(ctx, |ui| changes.extend(editor.timeline(ui, patch)));
            egui::CentralPanel::default().show(ctx, |ui| changes.extend(editor.show(ui, patch)));
        });
        let texts = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some((text.galley.text().to_owned(), text.pos)),
                _ => None,
            })
            .collect();
        Drawn { changes, texts }
    }

    /// Clic à cet endroit ; rend ce que l'image du relâchement a changé.
    fn click(
        ctx: &egui::Context,
        editor: &mut PatchEditor,
        patch: &mut Patch,
        at: Pos2,
    ) -> Vec<Change> {
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        draw(ctx, editor, patch, vec![Event::PointerMoved(at)]);
        draw(ctx, editor, patch, vec![button(true)]);
        let released = draw(ctx, editor, patch, vec![button(false)]);
        let mut changes = released.changes;
        changes.extend(draw(ctx, editor, patch, Vec::new()).changes);
        changes
    }

    /// Un morceau de trois pistes : deux motifs, dont un par sections, et
    /// des percussions.
    fn song() -> (Patch, [NodeId; 3]) {
        let mut patch = Patch::new();
        let bass = patch.add_node(ModuleKind::Pattern, [0.0, 0.0]);
        let lead = patch.add_node(ModuleKind::Pattern, [0.0, 300.0]);
        let drums = patch.add_node(ModuleKind::Percussion, [0.0, 600.0]);
        patch.set_program(bass, "c2 g2".to_owned()).unwrap();
        patch
            .set_program(lead, "A: c4 e4\nB: g4*4".to_owned())
            .unwrap();
        patch.set_program(drums, "bd sd".to_owned()).unwrap();
        patch.set_label(bass, Some("Basse".to_owned())).unwrap();
        patch.set_label(lead, Some("Chant".to_owned())).unwrap();
        patch.set_form("A@4 B@2 A".to_owned()).unwrap();
        (patch, [bass, lead, drums])
    }

    fn editor(patch: &Patch) -> PatchEditor {
        PatchEditor::new(patch, std::env::temp_dir().join("ear-timeline-tests"))
    }

    #[test]
    fn the_timeline_shows_the_sections_and_a_row_for_each_note_source() {
        let (mut patch, _) = song();
        let mut editor = editor(&patch);
        let ctx = egui::Context::default();
        draw(&ctx, &mut editor, &mut patch, Vec::new());
        let drawn = draw(&ctx, &mut editor, &mut patch, Vec::new());
        assert_eq!(drawn.changes, []);
        assert!(drawn.has("10 mesures · 0:20"), "{:?}", drawn.texts);
        // Les trois passages, de gauche à droite, au prorata de leur durée.
        let sections: Vec<(f32, &str)> = drawn
            .texts
            .iter()
            .filter(|(text, at)| ["A", "B"].contains(&text.as_str()) && at.y > 450.0)
            .map(|(text, at)| (at.x, text.as_str()))
            .collect();
        let names: Vec<&str> = sections.iter().map(|(_, name)| *name).collect();
        assert_eq!(names, ["A", "B", "A"]);
        let bar = (sections[1].0 - sections[0].0) / 4.0;
        assert!((sections[2].0 - sections[1].0 - 2.0 * bar).abs() < 0.5);
        // Les pistes, de haut en bas comme sur le plan de travail.
        let rows = ["Basse", "Chant", "Percussions"].map(|title| drawn.find(title).y);
        assert!(rows[0] < rows[1] && rows[1] < rows[2], "{rows:?}");
        assert!((rows[1] - rows[0] - ROW).abs() < 0.5);
    }

    #[test]
    fn a_soundtrack_has_a_track_that_shows_its_volume() {
        let mut patch = Patch::new();
        patch.set_tempo(120.0);
        let track = patch.add_node(ModuleKind::Soundtrack, [0.0, 0.0]);
        // Sans nom donné, elle porte celui de son fichier.
        assert_eq!(default_title(patch.node(track).unwrap()), "Bande son");
        patch
            .set_sample(track, Some("/sons/Pluie d'été.ogg".to_owned()))
            .unwrap();
        assert_eq!(default_title(patch.node(track).unwrap()), "Pluie d'été");
        patch.set_label(track, Some("Ambiance".to_owned())).unwrap();
        // Six secondes après deux secondes de silence : seize temps.
        patch.set_param(track, "offset", -2.0).unwrap();
        patch.set_param(track, "length", 6.0).unwrap();
        patch.set_param(track, "fade_in", 2.0).unwrap();
        let mut editor = editor(&patch);
        let mut shown = Vec::new();
        let form = patch.form();
        let seen = (&mut editor.patterns, &editor.sounds, patch.tempo());
        tracks(&patch, &[], "", ("", &form), seen, &mut shown);
        assert_eq!(shown.len(), 1);
        assert_eq!(
            (shown[0].title.as_str(), shown[0].length),
            ("Ambiance", 16.0)
        );
        assert_eq!(shown[0].bars(form.bar()), 4);
        // Le silence, la montée du fondu, puis le plein niveau.
        let curve = shown[0].sound.as_ref().unwrap();
        let gains = [1.0, 6.0, 12.0, 17.0].map(|beat| curve.at(beat, beat + 0.01).0);
        assert_eq!(gains[0], 0.0);
        assert!((gains[1] - 0.5).abs() < 0.01, "{gains:?}");
        assert_eq!((gains[2], gains[3]), (1.0, 0.0));
        // Elle attend son départ : il la lance pour des mesures entières.
        patch.set_param(track, "length", 5.0).unwrap();
        patch.set_param(track, "cued", 1.0).unwrap();
        patch.set_cues(track, "3-4").unwrap();
        let mut shown = Vec::new();
        let seen = (&mut editor.patterns, &editor.sounds, patch.tempo());
        tracks(&patch, &[], "", ("", &form), seen, &mut shown);
        assert_eq!(shown[0].length, 16.0);
        assert_eq!(shown[0].runs.len(), 1);
        assert_eq!(shown[0].runs[0].start, 8.0);
        // Et la frise la dessine.
        let ctx = egui::Context::default();
        draw(&ctx, &mut editor, &mut patch, Vec::new());
        let drawn = draw(&ctx, &mut editor, &mut patch, Vec::new());
        assert!(drawn.has("Ambiance"), "{:?}", drawn.texts);
    }

    #[test]
    fn a_click_places_playback_and_a_section_is_looped_by_a_click() {
        let (mut patch, _) = song();
        let mut editor = editor(&patch);
        let ctx = egui::Context::default();
        draw(&ctx, &mut editor, &mut patch, Vec::new());
        let drawn = draw(&ctx, &mut editor, &mut patch, Vec::new());
        // Dans une piste, sous le numéro de la mesure 5 : la lecture s'y place.
        let lane = pos2(drawn.find("5").x + 2.0, drawn.find("Chant").y + 4.0);
        assert_eq!(
            click(&ctx, &mut editor, &mut patch, lane),
            [Change::Seek(16.0)]
        );
        assert_eq!(editor.playback_start, 16.0);
        assert!(!patch.playback_loop().enabled);
        // Sur la section B : elle tourne en boucle, et la lecture s'y place.
        let b = drawn.find("B") + vec2(3.0, 3.0);
        assert_eq!(
            click(&ctx, &mut editor, &mut patch, b),
            [Change::Seek(16.0)]
        );
        let looped = PlaybackLoop {
            enabled: true,
            start: 5,
            end: 6,
            whole: false,
        };
        assert_eq!(patch.playback_loop(), looped);
        // Encore : la lecture est libérée, la boucle garde ses mesures.
        assert_eq!(click(&ctx, &mut editor, &mut patch, b), []);
        assert_eq!(
            patch.playback_loop(),
            PlaybackLoop {
                enabled: false,
                ..looped
            }
        );
    }

    #[test]
    fn cues_are_set_by_a_click_and_held_by_a_drag_on_a_waiting_track() {
        let (mut patch, [bass, lead, _]) = song();
        patch.set_param(bass, "cued", 1.0).unwrap();
        let mut editor = editor(&patch);
        let ctx = egui::Context::default();
        draw(&ctx, &mut editor, &mut patch, Vec::new());
        let drawn = draw(&ctx, &mut editor, &mut patch, Vec::new());
        let cues = |patch: &Patch, node| patch.node(node).unwrap().cues().write();
        let bar = |number: &str| drawn.find(number).x + 2.0;
        let (waiting, looping) = (drawn.find("Basse").y + 4.0, drawn.find("Chant").y + 4.0);
        // Sur la piste qui attend : un départ à la mesure 5, sans déplacer la
        // lecture. Sur une autre, le clic place toujours la lecture.
        let changes = click(&ctx, &mut editor, &mut patch, pos2(bar("5"), waiting));
        assert_eq!(changes, [Change::Structure]);
        assert_eq!(cues(&patch, bass), "5");
        let changes = click(&ctx, &mut editor, &mut patch, pos2(bar("5"), looping));
        assert_eq!(changes, [Change::Seek(16.0)]);
        assert_eq!(cues(&patch, lead), "");
        // Un glisser de la mesure 7 à la mesure 9 : le départ y est tenu.
        let button = |at: Pos2, pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let (from, to) = (pos2(bar("7"), waiting), pos2(bar("9"), waiting));
        draw(
            &ctx,
            &mut editor,
            &mut patch,
            vec![Event::PointerMoved(from)],
        );
        draw(&ctx, &mut editor, &mut patch, vec![button(from, true)]);
        draw(&ctx, &mut editor, &mut patch, vec![Event::PointerMoved(to)]);
        draw(&ctx, &mut editor, &mut patch, vec![Event::PointerMoved(to)]);
        let released = draw(&ctx, &mut editor, &mut patch, vec![button(to, false)]);
        assert_eq!(released.changes, [Change::Structure]);
        assert_eq!(cues(&patch, bass), "5 7-9");
        // Un clic dans la suite la retire ; Annuler la rend.
        click(&ctx, &mut editor, &mut patch, pos2(bar("8"), waiting));
        assert_eq!(cues(&patch, bass), "5");
        editor.undo(&mut patch);
        assert_eq!(cues(&patch, bass), "5 7-9");

        // Au temps : la frise pose le départ sur le temps visé, et un
        // glisser le tient jusqu'au temps où il s'arrête.
        patch.set_cues(bass, "").unwrap();
        patch.set_param(bass, "grain", 2.0).unwrap();
        editor.rebuild(&patch);
        let width = bar("6") - bar("5");
        assert!(width / 4.0 >= CUE_CELL, "{width}");
        let beat = |number: &str, beat: f32| bar(number) + (beat - 0.5) * width / 4.0;
        click(&ctx, &mut editor, &mut patch, pos2(beat("5", 3.0), waiting));
        assert_eq!(cues(&patch, bass), "5.3");
        let (from, to) = (pos2(beat("7", 4.0), waiting), pos2(beat("8", 2.0), waiting));
        draw(
            &ctx,
            &mut editor,
            &mut patch,
            vec![Event::PointerMoved(from)],
        );
        draw(&ctx, &mut editor, &mut patch, vec![button(from, true)]);
        draw(&ctx, &mut editor, &mut patch, vec![Event::PointerMoved(to)]);
        draw(&ctx, &mut editor, &mut patch, vec![Event::PointerMoved(to)]);
        draw(&ctx, &mut editor, &mut patch, vec![button(to, false)]);
        assert_eq!(cues(&patch, bass), "5.3 7.4-8.2");
        click(&ctx, &mut editor, &mut patch, pos2(beat("8", 1.0), waiting));
        assert_eq!(cues(&patch, bass), "5.3");
    }

    #[test]
    fn a_dropped_row_enters_a_group_leaves_it_or_moves_it_whole() {
        let key = |id: u64| vec![NodeId(id)];
        // Lignes : 0 « a », 1 groupe 7, 2 « b », 3 « c », 4 « d ».
        let items = vec![
            Item::Track(key(1)),
            Item::Group(7, vec![key(2), key(3)]),
            Item::Track(key(4)),
        ];
        // Lâchée là où elle est, devant ou derrière elle : rien ne bouge.
        assert_eq!(rearrange(&items, 0, 0, Some(0)), items);
        assert_eq!(rearrange(&items, 0, 1, Some(0)), items);
        assert_eq!(rearrange(&items, 4, 5, Some(4)), items);
        assert_eq!(rearrange(&items, 2, 2, Some(2)), items);
        // Une piste seule, sur une piste du groupe : elle y entre, à cette
        // place ; sur le bas de l'en-tête, en tête du groupe.
        let inside = rearrange(&items, 4, 3, Some(2));
        let group = Item::Group(7, vec![key(2), key(4), key(3)]);
        assert_eq!(inside, [Item::Track(key(1)), group]);
        let first = rearrange(&items, 0, 2, Some(1));
        assert_eq!(
            first,
            [
                Item::Group(7, vec![key(1), key(2), key(3)]),
                Item::Track(key(4))
            ]
        );
        // Sur le haut de l'en-tête : devant le groupe, sans y entrer.
        let before = rearrange(&items, 4, 1, Some(1));
        assert_eq!(before[..2], [Item::Track(key(1)), Item::Track(key(4))]);
        // Une piste du groupe change de rang, ou en sort.
        let swapped = rearrange(&items, 2, 4, Some(3));
        assert_eq!(swapped[1], Item::Group(7, vec![key(3), key(2)]));
        let out = rearrange(&items, 3, 5, Some(4));
        assert_eq!(
            out,
            [
                Item::Track(key(1)),
                Item::Group(7, vec![key(2)]),
                Item::Track(key(4)),
                Item::Track(key(3)),
            ]
        );
        let top = rearrange(&items, 2, 0, Some(0));
        assert_eq!(top[0], Item::Track(key(2)));
        assert_eq!(top[2], Item::Group(7, vec![key(3)]));
        // La dernière piste sortie, le groupe disparaît.
        let single = vec![Item::Group(7, vec![key(2)]), Item::Track(key(4))];
        assert_eq!(
            rearrange(&single, 1, 3, Some(2)),
            [Item::Track(key(4)), Item::Track(key(2))]
        );
        // Un groupe se déplace entier, et n'entre pas dans un autre.
        let moved = rearrange(&items, 1, 5, Some(4));
        assert_eq!(moved[2], Item::Group(7, vec![key(2), key(3)]));
        let two = vec![
            Item::Group(7, vec![key(2), key(3)]),
            Item::Group(8, vec![key(5)]),
        ];
        // Lâché au milieu d'un autre, il reste après lui ; devant lui, il
        // passe devant.
        assert_eq!(rearrange(&two, 3, 2, Some(1)), two);
        assert_eq!(
            rearrange(&two, 3, 0, Some(0)),
            [two[1].clone(), two[0].clone()]
        );
        assert_eq!(
            rearrange(&two, 0, 4, Some(4)),
            [two[1].clone(), two[0].clone()]
        );
    }

    #[test]
    fn grouped_tracks_share_the_cues_set_on_their_group() {
        let (mut patch, [bass, lead, drums]) = song();
        patch.set_form(String::new()).unwrap();
        let group = patch.group_tracks(&[vec![bass], vec![lead]]).unwrap();
        let mut editor = editor(&patch);
        let ctx = egui::Context::default();
        draw(&ctx, &mut editor, &mut patch, Vec::new());
        let drawn = draw(&ctx, &mut editor, &mut patch, Vec::new());
        // L'en-tête du groupe, ses pistes, puis la piste restée seule.
        let rows = ["Groupe 1", "Basse", "Chant", "Percussions"].map(|title| drawn.find(title));
        assert!(
            rows.windows(2).all(|pair| pair[0].y < pair[1].y),
            "{rows:?}"
        );
        assert!(
            rows[1].x > rows[3].x,
            "les pistes du groupe sont en retrait"
        );
        // Un clic dans les mesures du groupe : son départ, que ses pistes
        // suivent.
        let bar = |number: &str| drawn.find(number).x + 2.0;
        let changes = click(
            &ctx,
            &mut editor,
            &mut patch,
            pos2(bar("3"), rows[0].y + 4.0),
        );
        assert_eq!(changes, [Change::Structure]);
        assert_eq!(patch.track_group(group).unwrap().cues().write(), "3");
        let shown = editor.track_rows(&patch);
        assert_eq!(shown[0].head, Some(group));
        assert_eq!(shown[1].runs.len(), 1);
        assert_eq!(shown[1].runs[0].start, 8.0);
        // Les percussions, glissées par leur nom sur une piste du groupe : elles
        // y entrent, et attendent désormais son départ.
        let button = |at: Pos2, pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let mut drag = |patch: &mut Patch, from: Pos2, to: Pos2| {
            draw(&ctx, &mut editor, patch, vec![Event::PointerMoved(from)]);
            draw(&ctx, &mut editor, patch, vec![button(from, true)]);
            draw(&ctx, &mut editor, patch, vec![Event::PointerMoved(to)]);
            draw(&ctx, &mut editor, patch, vec![Event::PointerMoved(to)]);
            draw(&ctx, &mut editor, patch, vec![button(to, false)]).changes
        };
        let name = |at: Pos2| pos2(at.x + 3.0, at.y + 4.0);
        let changes = drag(&mut patch, name(rows[3]), pos2(rows[2].x, rows[2].y + 4.0));
        assert_eq!(changes, [Change::Structure]);
        let tracks = &patch.track_group(group).unwrap().tracks;
        assert_eq!(tracks, &[vec![bass], vec![drums], vec![lead]]);
        assert!(patch.node(drums).unwrap().is_cued());
        // La basse, glissée sous la dernière ligne : elle sort du groupe.
        let changes = drag(
            &mut patch,
            name(rows[1]),
            pos2(rows[1].x, rows[3].y + ROW + 6.0),
        );
        assert_eq!(changes, [Change::Structure]);
        let tracks = &patch.track_group(group).unwrap().tracks;
        assert_eq!(tracks, &[vec![drums], vec![lead]]);
        assert_eq!(patch.track_order().last(), Some(&vec![bass]));
    }

    #[test]
    fn the_box_has_a_button_for_each_group_and_each_lone_track() {
        let (mut patch, [bass, lead, drums]) = song();
        let group = patch.group_tracks(&[vec![bass], vec![lead]]).unwrap();
        let mut editor = editor(&patch);
        let items = editor.box_items(&patch);
        let slots: Vec<&BoxSlot> = items.iter().map(|item| &item.slot).collect();
        assert_eq!(
            slots,
            [&BoxSlot::Group(group), &BoxSlot::Track(vec![drums])]
        );
        assert_eq!((items[0].title.as_str(), items[0].tracks), ("Groupe 1", 2));
        // Le groupe attend ; les percussions tournent en boucle : leur
        // bouton est allumé.
        assert_eq!((items[0].active, items[1].active), (false, true));
        // Un clic sur le groupe tient son départ, un autre le lâche.
        crate::launch::toggle(&mut patch, &items[0]);
        assert!(patch.track_group(group).unwrap().live);
        let items = editor.box_items(&patch);
        assert!(items[0].active);
        crate::launch::toggle(&mut patch, &items[0]);
        assert!(!patch.track_group(group).unwrap().live);
        // Un clic sur la piste allumée l'arrête : elle attend désormais. Un
        // autre la relance.
        crate::launch::toggle(&mut patch, &items[1]);
        assert!(patch.node(drums).unwrap().is_cued());
        let items = editor.box_items(&patch);
        assert!(!items[1].active);
        crate::launch::toggle(&mut patch, &items[1]);
        assert_eq!(patch.launched(), [vec![drums]]);
        assert!(editor.box_items(&patch)[1].active);

        // Dessinée, un clic sur un bouton le lance ; Annuler le rend.
        let ctx = egui::Context::default();
        let show = |editor: &mut PatchEditor, patch: &mut Patch, events: Vec<Event>| {
            let mut changes = Vec::new();
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 900.0))),
                events,
                ..Default::default()
            };
            let output = ctx.run(input, |ctx| {
                egui::SidePanel::right("ear-box")
                    .default_width(800.0)
                    .show(ctx, |ui| changes.extend(editor.launch_box(ui, patch)));
                egui::CentralPanel::default()
                    .show(ctx, |ui| changes.extend(editor.show(ui, patch)));
            });
            let texts = output.shapes.iter().filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some((text.galley.text().to_owned(), text.pos)),
                _ => None,
            });
            (changes, texts.collect::<Vec<_>>())
        };
        show(&mut editor, &mut patch, Vec::new());
        let (_, texts) = show(&mut editor, &mut patch, Vec::new());
        let at = texts.iter().find(|(text, _)| text == "Groupe 1").unwrap().1 + vec2(2.0, 2.0);
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        show(&mut editor, &mut patch, vec![Event::PointerMoved(at)]);
        show(&mut editor, &mut patch, vec![button(true)]);
        let (changes, _) = show(&mut editor, &mut patch, vec![button(false)]);
        assert_eq!(changes, [Change::Structure]);
        assert!(patch.track_group(group).unwrap().live);
        show(&mut editor, &mut patch, Vec::new());
        editor.undo(&mut patch);
        assert!(!patch.track_group(group).unwrap().live);
    }

    #[test]
    fn rows_are_moved_by_their_name_and_a_double_click_shows_the_module() {
        let (mut patch, [bass, ..]) = song();
        // Un séquenceur, dans un groupe : il a sa piste lui aussi.
        let sequencer = patch.add_node(ModuleKind::Sequencer, [0.0, 900.0]);
        patch
            .set_label(sequencer, Some("Arpège".to_owned()))
            .unwrap();
        let group = patch.group(&[sequencer]).unwrap();
        patch.set_label(group, Some("Boîte".to_owned())).unwrap();
        let inner = patch.node(group).unwrap().inner().unwrap().nodes()[0].id;
        let mut editor = editor(&patch);
        let ctx = egui::Context::default();
        draw(&ctx, &mut editor, &mut patch, Vec::new());
        let drawn = draw(&ctx, &mut editor, &mut patch, Vec::new());
        let (moved, first) = (drawn.find("Boîte › Arpège"), drawn.find("Basse"));
        assert!(moved.y > first.y);
        // Glissée par son nom au-dessus de la première, elle passe devant.
        let button = |at: Pos2, pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let (from, to) = (moved + vec2(3.0, 3.0), pos2(moved.x + 3.0, first.y - 2.0));
        draw(
            &ctx,
            &mut editor,
            &mut patch,
            vec![Event::PointerMoved(from)],
        );
        draw(&ctx, &mut editor, &mut patch, vec![button(from, true)]);
        draw(&ctx, &mut editor, &mut patch, vec![Event::PointerMoved(to)]);
        draw(&ctx, &mut editor, &mut patch, vec![Event::PointerMoved(to)]);
        let released = draw(&ctx, &mut editor, &mut patch, vec![button(to, false)]);
        assert!(released.changes.is_empty(), "le moteur n'a rien à refaire");
        assert_eq!(patch.track_order()[0], [group, inner]);
        assert_eq!(patch.track_order()[1], [bass]);
        let drawn = draw(&ctx, &mut editor, &mut patch, Vec::new());
        let (moved, second) = (drawn.find("Boîte › Arpège"), drawn.find("Basse"));
        assert!(moved.y < second.y);
        // L'ordre se garde avec le projet, et s'annule.
        assert_eq!(Patch::from_json(&patch.to_json()).unwrap(), patch);
        // Double-clic sur le nom : le plan de travail ouvre le groupe du
        // module pour le montrer.
        assert!(editor.path().is_empty());
        let at = moved + vec2(3.0, 3.0);
        draw(&ctx, &mut editor, &mut patch, vec![Event::PointerMoved(at)]);
        let twice = vec![
            button(at, true),
            button(at, false),
            button(at, true),
            button(at, false),
        ];
        draw(&ctx, &mut editor, &mut patch, twice);
        draw(&ctx, &mut editor, &mut patch, Vec::new());
        assert_eq!(editor.path(), [group]);
    }

    #[test]
    fn the_timeline_counts_bars_in_the_time_signature_of_the_song() {
        // En 3/4, la mesure 5 commence au treizième temps.
        let (mut patch, [_, lead, _]) = song();
        patch.set_time_signature("3/4".parse().unwrap());
        let mut editor = editor(&patch);
        let ctx = egui::Context::default();
        draw(&ctx, &mut editor, &mut patch, Vec::new());
        let drawn = draw(&ctx, &mut editor, &mut patch, Vec::new());
        let lane = pos2(drawn.find("5").x + 2.0, drawn.find("Chant").y + 4.0);
        assert_eq!(
            click(&ctx, &mut editor, &mut patch, lane),
            [Change::Seek(12.0)]
        );
        let b = drawn.find("B") + vec2(3.0, 3.0);
        assert_eq!(
            click(&ctx, &mut editor, &mut patch, b),
            [Change::Seek(12.0)]
        );
        assert_eq!(patch.playback_loop().beats(patch.bar()), Some((12.0, 18.0)));
        // Le motif déroulé change avec le chiffrage : il n'est pas repris
        // de celui du 4/4.
        let mut cache = PatternCache::default();
        let mut unfolded = |patch: &Patch| {
            let form = patch.form();
            let notes = cache.get(patch.node(lead).unwrap(), patch.form_text(), &form);
            notes.pattern.length()
        };
        // Dix mesures (A dure quatre mesures à chaque passage).
        assert_eq!(unfolded(&patch), 30.0);
        patch.set_time_signature("4/4".parse().unwrap());
        assert_eq!(unfolded(&patch), 40.0);
    }

    #[test]
    fn rows_are_muted_and_soloed_from_the_timeline_and_undo_gives_them_back() {
        let (mut patch, [bass, lead, drums]) = song();
        // Une piste rangée dans un groupe se coupe aussi.
        let extra = patch.add_node(ModuleKind::Pattern, [0.0, 900.0]);
        let group = patch.group(&[extra]).unwrap();
        let before = patch.clone();
        let mut editor = editor(&patch);
        let ctx = egui::Context::default();
        draw(&ctx, &mut editor, &mut patch, Vec::new());
        let drawn = draw(&ctx, &mut editor, &mut patch, Vec::new());
        let muted = |patch: &Patch| {
            let inner = patch.node(group).unwrap().inner().unwrap();
            [
                patch.node(bass).unwrap().muted,
                patch.node(lead).unwrap().muted,
                patch.node(drums).unwrap().muted,
                inner.node(extra).unwrap().muted,
            ]
        };
        // Boutons de la piste « Chant » : à gauche de son nom.
        let name = drawn.find("Chant");
        let button = |rank: f32| {
            pos2(
                name.x - 6.0 - (2.0 - rank) * (BUTTON + 3.0) + 8.0,
                name.y + 5.0,
            )
        };
        let changes = click(&ctx, &mut editor, &mut patch, button(0.0));
        assert_eq!(changes, [Change::Structure]);
        assert_eq!(muted(&patch), [false, true, false, false]);
        click(&ctx, &mut editor, &mut patch, button(0.0));
        assert_eq!(muted(&patch), [false; 4]);
        // Solo : les autres se taisent, groupe compris ; encore : tout revient.
        click(&ctx, &mut editor, &mut patch, button(1.0));
        assert_eq!(muted(&patch), [true, false, true, true]);
        click(&ctx, &mut editor, &mut patch, button(1.0));
        assert_eq!(muted(&patch), [false; 4]);
        assert_eq!(patch, before);
        // Chaque geste est une étape de l'historique.
        click(&ctx, &mut editor, &mut patch, button(0.0));
        assert_eq!(muted(&patch), [false, true, false, false]);
        editor.undo(&mut patch);
        assert_eq!(patch, before);
    }

    #[test]
    fn the_form_is_typed_in_the_timeline_and_applied_when_it_reads() {
        let mut patch = Patch::new();
        let pattern = patch.add_node(ModuleKind::Pattern, [0.0, 0.0]);
        let output = patch.add_node(ModuleKind::Output, [300.0, 0.0]);
        let _ = patch.connect(PortRef::new(pattern, "pitch"), PortRef::new(output, "in"));
        let mut editor = editor(&patch);
        let ctx = egui::Context::default();
        draw(&ctx, &mut editor, &mut patch, Vec::new());
        let drawn = draw(&ctx, &mut editor, &mut patch, Vec::new());
        assert!(drawn.has("pas de forme : chaque motif tourne en boucle"));
        let field = drawn.find("vide · ex. : intro@4 A@8 A B@8 A") + vec2(20.0, 5.0);
        click(&ctx, &mut editor, &mut patch, field);
        let key = |key| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        // Une forme illisible : l'erreur s'affiche, rien ne s'applique.
        draw(
            &ctx,
            &mut editor,
            &mut patch,
            vec![Event::Text("A@".to_owned())],
        );
        let drawn = draw(&ctx, &mut editor, &mut patch, vec![key(egui::Key::Enter)]);
        assert_eq!(drawn.changes, []);
        assert!(patch.form().is_empty());
        let drawn = draw(&ctx, &mut editor, &mut patch, Vec::new());
        assert!(
            drawn
                .texts
                .iter()
                .any(|(text, _)| text.starts_with("longueur attendue")),
            "{:?}",
            drawn.texts
        );
        // Complétée : elle s'applique à Entrée, et la frise s'allonge. Le
        // clic, plus loin que le texte, pose le curseur au bout.
        click(&ctx, &mut editor, &mut patch, field + vec2(300.0, 0.0));
        draw(
            &ctx,
            &mut editor,
            &mut patch,
            vec![Event::Text("6 B".to_owned())],
        );
        let drawn = draw(&ctx, &mut editor, &mut patch, vec![key(egui::Key::Enter)]);
        assert_eq!(drawn.changes, [Change::Structure]);
        assert_eq!(patch.form_text(), "A@6 B");
        let drawn = draw(&ctx, &mut editor, &mut patch, Vec::new());
        assert!(drawn.has("10 mesures · 0:20"), "{:?}", drawn.texts);
        editor.undo(&mut patch);
        assert!(patch.form().is_empty());
    }

    #[test]
    fn the_chords_are_written_under_the_form_and_shown_over_the_bars() {
        let (mut patch, _) = song();
        let mut editor = editor(&patch);
        let ctx = egui::Context::default();
        draw(&ctx, &mut editor, &mut patch, Vec::new());
        let drawn = draw(&ctx, &mut editor, &mut patch, Vec::new());
        assert!(!drawn.has("Am"), "{:?}", drawn.texts);
        let tracks = drawn.find("Basse").y;
        let field = drawn.find("vide · ex. : C Am F G7") + vec2(20.0, 5.0);
        click(&ctx, &mut editor, &mut patch, field);
        let enter = |modifiers| Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        // Une grille illisible : l'erreur s'affiche, rien ne s'applique.
        draw(
            &ctx,
            &mut editor,
            &mut patch,
            vec![Event::Text("C H".to_owned())],
        );
        let drawn = draw(
            &ctx,
            &mut editor,
            &mut patch,
            vec![enter(Modifiers::COMMAND)],
        );
        assert_eq!(drawn.changes, []);
        assert_eq!(patch.chords_text(), "");
        // Corrigée : elle s'applique à ⌘ + Entrée, et ses accords se lisent
        // sous les sections ; les pistes descendent d'une ligne.
        draw(
            &ctx,
            &mut editor,
            &mut patch,
            vec![
                Event::Key {
                    key: egui::Key::Backspace,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                },
                Event::Text("Am".to_owned()),
            ],
        );
        let drawn = draw(
            &ctx,
            &mut editor,
            &mut patch,
            vec![enter(Modifiers::COMMAND)],
        );
        assert_eq!(drawn.changes, [Change::Structure]);
        assert_eq!(patch.chords_text(), "C Am");
        let drawn = draw(&ctx, &mut editor, &mut patch, Vec::new());
        assert!(drawn.has("Am"), "{:?}", drawn.texts);
        assert_eq!(drawn.find("Basse").y, tracks + CHORDS);
        editor.undo(&mut patch);
        assert_eq!(patch.chords_text(), "");
    }

    #[test]
    fn a_song_is_composed_from_the_timeline_listened_to_and_kept() {
        let mut patch = Patch::new();
        patch.set_tempo(120.0);
        let mut editor = editor(&patch);
        editor.set_audition_available(true);
        let ctx = egui::Context::default();
        draw(&ctx, &mut editor, &mut patch, Vec::new());
        let drawn = draw(&ctx, &mut editor, &mut patch, Vec::new());
        let inside = vec2(4.0, 4.0);

        // Le bouton de la frise ouvre le panneau : les styles, les pistes,
        // les réglages, et ce que le style donne à un morceau vide.
        click(
            &ctx,
            &mut editor,
            &mut patch,
            drawn.find("Composer") + inside,
        );
        let drawn = draw(&ctx, &mut editor, &mut patch, Vec::new());
        let shown = [
            "Ballade",
            "Ambiance",
            "Batterie",
            "Mélodie",
            "Densité",
            "Surprise",
            "Autre tirage",
            "▶ Écouter",
            "Garder",
        ];
        for text in shown {
            assert!(drawn.has(text), "{text} : {:?}", drawn.texts);
        }
        assert!(drawn.has(ear_patch::Style::Pop.form()), "{:?}", drawn.texts);
        assert!(
            drawn.has("5 pistes · 52 mesures · 1:44"),
            "{:?}",
            drawn.texts
        );
        assert_eq!(patch, Patch::new(), "rien n'est encore écrit");

        // Un autre style : ses pistes et sa forme.
        click(
            &ctx,
            &mut editor,
            &mut patch,
            drawn.find("Ballade") + inside,
        );
        let drawn = draw(&ctx, &mut editor, &mut patch, Vec::new());
        assert!(
            drawn.has("5 pistes · 40 mesures · 1:20"),
            "{:?}",
            drawn.texts
        );
        assert!(drawn.has("Contrebasse") && drawn.has("Flûte"));

        // L'écoute : le morceau composé, seul, par le second moteur.
        let heard = |editor: &PatchEditor| {
            let (played, run) = editor.audition().expect("une écoute");
            let texts: Vec<String> = played
                .nodes()
                .iter()
                .filter(|node| node.kind.plays_pattern())
                .map(|node| node.program().to_owned())
                .collect();
            (texts, played.form_text().to_owned(), run)
        };
        let changes = click(
            &ctx,
            &mut editor,
            &mut patch,
            drawn.find("▶ Écouter") + inside,
        );
        assert!(changes.contains(&Change::Audition), "{changes:?}");
        let drawn = draw(&ctx, &mut editor, &mut patch, Vec::new());
        let (first, form, run) = heard(&editor);
        assert_eq!(first.len(), 5);
        assert_eq!(form, ear_patch::Style::Ballad.form());
        assert!(drawn.has("■ Arrêter"));
        assert_eq!(patch, Patch::new(), "le morceau n'a pas changé");

        // Un autre tirage : d'autres pistes, dans la même écoute.
        click(
            &ctx,
            &mut editor,
            &mut patch,
            drawn.find("Autre tirage") + inside,
        );
        let drawn = draw(&ctx, &mut editor, &mut patch, Vec::new());
        let (second, _, again) = heard(&editor);
        assert_eq!(again, run);
        assert_ne!(second, first);

        // Sans la batterie : quatre pistes. Sa case est au-dessus de sa
        // ligne dans l'aperçu.
        let named = drawn.texts.iter().filter(|(text, _)| text == "Batterie");
        let boxes = named.map(|(_, at)| *at);
        let checkbox = boxes.min_by(|a, b| a.y.total_cmp(&b.y)).unwrap();
        click(&ctx, &mut editor, &mut patch, checkbox + inside);
        let drawn = draw(&ctx, &mut editor, &mut patch, Vec::new());
        let (third, _, _) = heard(&editor);
        assert_eq!(third.len(), 4);
        assert!(
            drawn.has("4 pistes · 40 mesures · 1:20"),
            "{:?}",
            drawn.texts
        );

        // Gardé : la forme, la grille et les pistes sont écrites ; le
        // panneau est fermé, l'écoute arrêtée, la frise montre les pistes.
        let changes = click(&ctx, &mut editor, &mut patch, drawn.find("Garder") + inside);
        assert!(changes.contains(&Change::Structure), "{changes:?}");
        let drawn = draw(&ctx, &mut editor, &mut patch, Vec::new());
        assert!(editor.audition().is_none());
        assert!(!drawn.has("Autre tirage"));
        assert_eq!(patch.form_text(), ear_patch::Style::Ballad.form());
        assert!(patch.chords_text().contains("couplet: I vi IV V"));
        let kept: Vec<String> = patch
            .nodes()
            .iter()
            .filter(|node| node.kind.plays_pattern())
            .map(|node| node.program().to_owned())
            .collect();
        assert_eq!(kept, third);
        assert!(drawn.has("Contrebasse") && drawn.has("40 mesures · 1:20"));
        let status = editor.status.clone().unwrap_or_default();
        assert!(
            status.contains("Ballade") && status.contains("4 pistes"),
            "{status}"
        );

        // « Annuler » retire le tout, forme et grille comprises.
        editor.undo(&mut patch);
        assert_eq!(patch, Patch::new());
    }

    #[test]
    fn a_composition_that_is_listened_to_stops_when_its_panel_closes() {
        let (mut patch, _) = song();
        let before = patch.clone();
        let mut editor = editor(&patch);
        editor.set_audition_available(true);
        let ctx = egui::Context::default();
        draw(&ctx, &mut editor, &mut patch, Vec::new());
        let drawn = draw(&ctx, &mut editor, &mut patch, Vec::new());
        let inside = vec2(4.0, 4.0);
        click(
            &ctx,
            &mut editor,
            &mut patch,
            drawn.find("Composer") + inside,
        );
        let drawn = draw(&ctx, &mut editor, &mut patch, Vec::new());
        // Le morceau a sa forme : le style n'apporte que la grille.
        assert!(!drawn.has(ear_patch::Style::Pop.form()));
        assert!(
            drawn.has("5 pistes · 10 mesures · 0:20"),
            "{:?}",
            drawn.texts
        );
        click(
            &ctx,
            &mut editor,
            &mut patch,
            drawn.find("▶ Écouter") + inside,
        );
        let (played, _) = editor.audition().expect("une écoute");
        assert_eq!(played.form_text(), "A@4 B@2 A");
        // Un clic ailleurs ferme le panneau : l'écoute s'arrête, et rien
        // n'est écrit.
        click(&ctx, &mut editor, &mut patch, Pos2::new(800.0, 300.0));
        let drawn = draw(&ctx, &mut editor, &mut patch, Vec::new());
        assert!(!drawn.has("Autre tirage"), "{:?}", drawn.texts);
        assert!(editor.audition().is_none());
        assert_eq!(patch, before);
    }

    #[test]
    fn the_timeline_zooms_and_follows_the_playhead() {
        let (mut patch, _) = song();
        let mut editor = editor(&patch);
        let ctx = egui::Context::default();
        draw(&ctx, &mut editor, &mut patch, Vec::new());
        let drawn = draw(&ctx, &mut editor, &mut patch, Vec::new());
        // Largeur d'une mesure : de la section A à la section B, quatre mesures.
        let bar = |drawn: &Drawn| {
            let mut sections: Vec<f32> = drawn
                .texts
                .iter()
                .filter(|(text, at)| ["A", "B"].contains(&text.as_str()) && at.y > 450.0)
                .map(|(_, at)| at.x)
                .collect();
            sections.sort_by(f32::total_cmp);
            (sections[1] - sections[0]) / 4.0
        };
        let whole = bar(&drawn);
        assert!((whole - (1600.0 - GUTTER) / 10.0).abs() < 3.0, "{whole}");
        // « + » grossit d'un pas, « − » revient ; pas plus petit que le tout.
        let plus = drawn.find("+") + vec2(3.0, 5.0);
        let minus = drawn.find("−") + vec2(3.0, 5.0);
        click(&ctx, &mut editor, &mut patch, plus);
        let drawn = draw(&ctx, &mut editor, &mut patch, Vec::new());
        assert!(
            (bar(&drawn) - whole * ZOOM_STEP).abs() < 0.5,
            "{}",
            bar(&drawn)
        );
        click(&ctx, &mut editor, &mut patch, minus);
        click(&ctx, &mut editor, &mut patch, minus);
        let drawn = draw(&ctx, &mut editor, &mut patch, Vec::new());
        assert!((bar(&drawn) - whole).abs() < 0.5, "{}", bar(&drawn));
        // Grossie au plus fort, la frise ne montre plus que le début.
        for _ in 0..8 {
            click(&ctx, &mut editor, &mut patch, plus);
        }
        assert!(editor.timeline_zoom > 1.6);
        let visible = |editor: &mut PatchEditor, patch: &mut Patch, beats: f64| {
            draw(&ctx, editor, patch, Vec::new());
            draw(&ctx, editor, patch, Vec::new());
            let offset = editor.timeline_offset;
            let x = (beats / 4.0) as f32 * MAX_BAR;
            (offset..=offset + 1600.0 - GUTTER).contains(&x)
        };
        editor.timeline_scroll = Some(0.0);
        assert!(!visible(&mut editor, &mut patch, 34.0));
        // La lecture arrive à la mesure 9 : la frise y va, puis revient au
        // début quand le morceau reboucle.
        editor.set_playhead(Some(34.0));
        assert!(visible(&mut editor, &mut patch, 34.0));
        editor.set_playhead(Some(40.5));
        assert!(visible(&mut editor, &mut patch, 0.5));
    }

    #[test]
    fn unfolded_patterns_are_kept_until_their_text_or_the_form_changes() {
        let (mut patch, [_, lead, _]) = song();
        let mut cache = PatternCache::default();
        let unfold = |cache: &mut PatternCache, patch: &Patch| {
            cache.get(patch.node(lead).unwrap(), patch.form_text(), &patch.form())
        };
        let first = unfold(&mut cache, &patch);
        assert_eq!(first.pattern.cycles, 10);
        assert_eq!(first.range, (60, 67));
        assert!(Arc::ptr_eq(&first, &unfold(&mut cache, &patch)));
        patch.set_form("A@1 B@1".to_owned()).unwrap();
        assert_eq!(unfold(&mut cache, &patch).pattern.cycles, 2);
        patch.set_program(lead, "A: c4".to_owned()).unwrap();
        assert_eq!(unfold(&mut cache, &patch).pattern.notes.len(), 1);
        // Un piano roll boucle sur sa longueur.
        let mut roll = Patch::new();
        let id = roll.add_node(ModuleKind::PianoRoll, [0.0, 0.0]);
        roll.set_param(id, "bars", 2.0).unwrap();
        assert_eq!(roll_pattern(roll.node(id).unwrap(), 4.0).cycles, 4);
        assert_eq!(ruler_step(40.0), 1);
        assert_eq!(ruler_step(10.0), 4);
    }
}
