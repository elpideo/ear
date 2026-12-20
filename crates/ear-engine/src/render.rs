//! Rendu hors ligne, pour les tests et l'écoute de contrôle.

use std::path::Path;

use ear_patch::{NodeId, Patch, PatchError};

use crate::engine::{Engine, Transport, engine};
use crate::flatten::flat_id_at;
use crate::graph::compile;
use crate::meters::meter_layout;
use crate::midi::{DEFAULT_VELOCITY, MidiMessage};
use crate::surround::CHANNELS;

/// Événement de note dans un rendu hors ligne.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct NoteEvent {
    /// Instant, en secondes depuis le début du rendu.
    pub time: f64,
    pub note: u8,
    /// `true` pour un enfoncement, `false` pour un relâchement.
    pub on: bool,
}

impl NoteEvent {
    pub fn on(time: f64, note: u8) -> Self {
        Self {
            time,
            note,
            on: true,
        }
    }

    pub fn off(time: f64, note: u8) -> Self {
        Self {
            time,
            note,
            on: false,
        }
    }
}

/// Rend `duration` secondes du patch (mono), hôte à l'arrêt. Le résultat
/// est déterministe.
pub fn render(
    patch: &Patch,
    sample_rate: u32,
    duration: f64,
    events: &[NoteEvent],
) -> Result<Vec<f32>, PatchError> {
    render_with(patch, sample_rate, duration, events, Transport::default())
}

/// Comme [`render`], avec la position de lecture de départ : pour les patchs
/// calés sur le tempo (séquenceur).
pub fn render_with(
    patch: &Patch,
    sample_rate: u32,
    duration: f64,
    events: &[NoteEvent],
    transport: Transport,
) -> Result<Vec<f32>, PatchError> {
    let [left, right] = render_stereo(patch, sample_rate, duration, events, transport)?;
    // Même moyenne que `Engine::process` : un patch mono est rendu tel quel.
    Ok(left
        .iter()
        .zip(&right)
        .map(|(l, r)| (l + r) * 0.5)
        .collect())
}

/// Comme [`render_with`], en gardant les deux canaux : gauche, puis droite.
pub fn render_stereo(
    patch: &Patch,
    sample_rate: u32,
    duration: f64,
    events: &[NoteEvent],
    transport: Transport,
) -> Result<[Vec<f32>; 2], PatchError> {
    render_channels(
        patch,
        sample_rate,
        duration,
        events,
        transport,
        |engine, [left, right]| engine.process_stereo(left, right),
    )
}

/// Comme [`render_stereo`], sur les six canaux du 5.1 : gauche, droite,
/// centre, graves (LFE), arrière gauche, arrière droite.
pub fn render_surround(
    patch: &Patch,
    sample_rate: u32,
    duration: f64,
    events: &[NoteEvent],
    transport: Transport,
) -> Result<[Vec<f32>; CHANNELS], PatchError> {
    render_channels(
        patch,
        sample_rate,
        duration,
        events,
        transport,
        Engine::process_surround,
    )
}

/// Rend le patch sur `N` canaux, calculés par `process`.
fn render_channels<const N: usize>(
    patch: &Patch,
    sample_rate: u32,
    duration: f64,
    events: &[NoteEvent],
    transport: Transport,
    process: impl Fn(&mut Engine, [&mut [f32]; N]),
) -> Result<[Vec<f32>; N], PatchError> {
    let (_handle, mut engine) = engine(sample_rate as f32);
    engine.install(compile(patch)?);
    engine.set_transport(transport);

    let mut events = events.to_vec();
    events.sort_by(|a, b| a.time.total_cmp(&b.time));

    let total = (duration * f64::from(sample_rate)).round() as usize;
    let mut channels: [Vec<f32>; N] = std::array::from_fn(|_| vec![0.0; total]);
    let mut position = 0;
    for event in events {
        let at = ((event.time * f64::from(sample_rate)).round() as usize).min(total);
        if at > position {
            let block = channels.each_mut().map(|c| &mut c[position..at]);
            process(&mut engine, block);
            position = at;
        }
        if event.on {
            engine.midi(MidiMessage::NoteOn {
                channel: 0,
                note: event.note,
                velocity: DEFAULT_VELOCITY,
            });
        } else {
            engine.midi(MidiMessage::NoteOff {
                channel: 0,
                note: event.note,
            });
        }
    }
    let block = channels.each_mut().map(|c| &mut c[position..]);
    process(&mut engine, block);
    Ok(channels)
}

/// Ce qu'un rendu garde au plus après la fin du morceau, en secondes : le
/// temps qu'une note ou une réverbération s'éteigne.
const RENDER_TAIL: f64 = 8.0;

/// En dessous de ce niveau, la fin d'un rendu est tenue pour du silence.
const RENDER_SILENCE: f32 = 1e-4;

/// Durée qu'un rendu ne dépasse pas, en secondes : il tient en mémoire.
const RENDER_LIMIT: f64 = 1800.0;

/// Rend le signal qui arrive à l'enregistreur `node`, atteint par les
/// groupes `path`. La lecture est lancée au début, au tempo donné : les
/// séquenceurs et les piano rolls jouent, aucune note n'est jouée au
/// clavier. Avec `end`, la fin du morceau en temps, le rendu va jusqu'à
/// elle, puis jusqu'au silence (au plus [`RENDER_TAIL`] secondes) ; sinon
/// il dure `duration` secondes. Renvoie les canaux de l'enregistreur :
/// deux, ou six en 5.1.
pub fn render_recorder(
    patch: &Patch,
    path: &[NodeId],
    node: NodeId,
    sample_rate: u32,
    duration: f64,
    end: Option<f64>,
    tempo: f64,
) -> Result<Vec<Vec<f32>>, PatchError> {
    let count = patch
        .subpatch(path)
        .and_then(|level| level.node(node))
        .and_then(|node| node.kind.recorded_channels())
        .ok_or(PatchError::UnknownNode(node))?;
    let slot = meter_layout(patch)?
        .record_slot(flat_id_at(path, node))
        .ok_or(PatchError::UnknownNode(node))?;
    let (mut handle, mut engine) = engine(sample_rate as f32);
    engine.install(compile(patch)?);
    engine.set_transport(Transport {
        playing: true,
        tempo,
        beats: 0.0,
    });
    let end = end.filter(|end| end.is_finite() && *end > 0.0);
    let samples = |seconds: f64| (seconds * f64::from(sample_rate)).round() as u64;
    let total = match end {
        Some(_) => samples(RENDER_LIMIT),
        None => samples(duration),
    };
    if end.is_some() {
        // La file est vide : le moteur vient d'être créé.
        let _ = handle.set_end(end);
    }
    let mut scratch = [vec![0.0; 1024], vec![0.0; 1024]];
    let mut frames = Vec::new();
    let mut done = 0;
    // Images rendues depuis la fin du morceau.
    let mut tail = None;
    while done < total {
        let len = (total - done).min(1024) as usize;
        let [left, right] = &mut scratch;
        engine.process_stereo(&mut left[..len], &mut right[..len]);
        let head = handle.meters().record_head(slot);
        let before = frames.len();
        handle
            .meters()
            .read_record(slot, count, head - len as u64, head, &mut frames);
        done += len as u64;
        if tail.is_none() && handle.meters().take_ended() {
            tail = Some(0);
        }
        if let Some(tail) = &mut tail {
            *tail += len as u64;
            let quiet = frames[before..].iter().all(|x| x.abs() < RENDER_SILENCE);
            if quiet || *tail >= samples(RENDER_TAIL) {
                break;
            }
        }
    }
    let channel = |c| frames.iter().skip(c).step_by(count).copied().collect();
    Ok((0..count).map(channel).collect())
}

/// Rend ce qui arrive aux sorties du patch : deux canaux, ou les six du 5.1
/// avec `surround`. La lecture est lancée au début, au tempo donné ; aucune
/// note n'est jouée au clavier. Comme pour [`render_recorder`], le rendu va
/// jusqu'à `end`, la fin du morceau en temps, puis jusqu'au silence ; sans
/// elle, il dure `duration` secondes.
pub fn render_song(
    patch: &Patch,
    sample_rate: u32,
    duration: f64,
    end: Option<f64>,
    tempo: f64,
    surround: bool,
) -> Result<Vec<Vec<f32>>, PatchError> {
    let (mut handle, mut engine) = engine(sample_rate as f32);
    engine.install(compile(patch)?);
    engine.set_transport(Transport {
        playing: true,
        tempo,
        beats: 0.0,
    });
    let end = end.filter(|end| end.is_finite() && *end > 0.0);
    let samples = |seconds: f64| (seconds * f64::from(sample_rate)).round() as u64;
    let total = match end {
        Some(_) => samples(RENDER_LIMIT),
        None => samples(duration),
    };
    if end.is_some() {
        // La file est vide : le moteur vient d'être créé.
        let _ = handle.set_end(end);
    }
    let count = if surround { CHANNELS } else { 2 };
    let mut scratch: [Vec<f32>; CHANNELS] = std::array::from_fn(|_| vec![0.0; 1024]);
    let mut channels = vec![Vec::new(); count];
    let mut done = 0;
    // Images rendues depuis la fin du morceau.
    let mut tail = None;
    while done < total {
        let len = (total - done).min(1024) as usize;
        if surround {
            engine.process_surround(scratch.each_mut().map(|channel| &mut channel[..len]));
        } else {
            let [left, right, ..] = &mut scratch;
            engine.process_stereo(&mut left[..len], &mut right[..len]);
        }
        for (channel, block) in channels.iter_mut().zip(&scratch) {
            channel.extend_from_slice(&block[..len]);
        }
        done += len as u64;
        if tail.is_none() && handle.meters().take_ended() {
            tail = Some(0);
        }
        if let Some(tail) = &mut tail {
            *tail += len as u64;
            let blocks = scratch.iter().take(count);
            let quiet = blocks
                .flat_map(|block| &block[..len])
                .all(|x| x.abs() < RENDER_SILENCE);
            if quiet || *tail >= samples(RENDER_TAIL) {
                break;
            }
        }
    }
    Ok(channels)
}

/// Écrit des canaux de même longueur dans un fichier WAV 32 bits flottant.
/// Six canaux y sont marqués comme du 5.1, dans l'ordre de
/// [`render_surround`].
pub fn write_wav_channels(
    path: &Path,
    channels: &[Vec<f32>],
    sample_rate: u32,
) -> Result<(), hound::Error> {
    let spec = hound::WavSpec {
        channels: channels.len() as u16,
        sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec)?;
    for i in 0..channels.first().map_or(0, Vec::len) {
        for channel in channels {
            writer.write_sample(channel[i])?;
        }
    }
    writer.finalize()
}

/// Écrit des échantillons mono dans un fichier WAV 32 bits flottant.
pub fn write_wav(path: &Path, samples: &[f32], sample_rate: u32) -> Result<(), hound::Error> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec)?;
    for &sample in samples {
        writer.write_sample(sample)?;
    }
    writer.finalize()
}

/// Erreur de [`render_to_wav`].
#[derive(Debug)]
pub enum RenderError {
    Patch(PatchError),
    Wav(hound::Error),
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Patch(error) => error.fmt(f),
            Self::Wav(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for RenderError {}

/// Rend le patch et l'écrit dans un fichier WAV.
pub fn render_to_wav(
    path: &Path,
    patch: &Patch,
    sample_rate: u32,
    duration: f64,
    events: &[NoteEvent],
) -> Result<(), RenderError> {
    let samples = render(patch, sample_rate, duration, events).map_err(RenderError::Patch)?;
    write_wav(path, &samples, sample_rate).map_err(RenderError::Wav)
}
