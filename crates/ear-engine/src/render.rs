//! Rendu hors ligne, pour les tests et l'écoute de contrôle.

use std::path::Path;

use ear_patch::{Patch, PatchError};

use crate::engine::{Transport, engine};
use crate::graph::compile;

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
    let (_handle, mut engine) = engine(sample_rate as f32);
    engine.install(compile(patch)?);
    engine.set_transport(transport);

    let mut events = events.to_vec();
    events.sort_by(|a, b| a.time.total_cmp(&b.time));

    let total = (duration * f64::from(sample_rate)).round() as usize;
    let mut left = vec![0.0; total];
    let mut right = vec![0.0; total];
    let mut position = 0;
    for event in events {
        let at = ((event.time * f64::from(sample_rate)).round() as usize).min(total);
        if at > position {
            engine.process_stereo(&mut left[position..at], &mut right[position..at]);
            position = at;
        }
        if event.on {
            engine.note_on(event.note);
        } else {
            engine.note_off(event.note);
        }
    }
    engine.process_stereo(&mut left[position..], &mut right[position..]);
    Ok([left, right])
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
