//! Écriture d'un morceau rendu dans un fichier son, au format que dit son
//! extension : WAV, MP3 ou Ogg Vorbis.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::num::{NonZeroU8, NonZeroU32};
use std::path::Path;

use ear_engine::write_wav_channels;
use mp3lame_encoder::{Bitrate, Builder, DualPcm, FlushNoGap, Quality};
use vorbis_rs::{VorbisBitrateManagementStrategy, VorbisEncoderBuilder};

/// Échantillons donnés à l'encodeur en une fois.
const CHUNK: usize = 16_384;
/// Qualité de l'Ogg Vorbis, de −0,2 à 1 : autour de 190 kbit/s en stéréo.
const VORBIS_QUALITY: f32 = 0.6;

/// Écrit `channels`, de même longueur, dans `file`. L'extension « mp3 » ou
/// « ogg » choisit le format ; toute autre donne un WAV.
pub fn write_sound(file: &Path, channels: &[Vec<f32>], sample_rate: u32) -> Result<(), String> {
    let extension = file
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match extension.as_deref() {
        Some("mp3") => write_mp3(file, channels, sample_rate),
        Some("ogg" | "oga") => write_ogg(file, channels, sample_rate),
        _ => write_wav_channels(file, channels, sample_rate).map_err(|e| e.to_string()),
    }
}

/// Les deux canaux d'un son stéréo ; un son mono va des deux côtés.
fn stereo(channels: &[Vec<f32>]) -> Result<(&[f32], &[f32]), String> {
    match channels {
        [mono] => Ok((mono, mono)),
        [left, right] => Ok((left, right)),
        _ => Err("ce format ne porte que deux canaux".to_owned()),
    }
}

/// MP3 à débit constant de 256 kbit/s. Au-delà de 48 kHz, l'encodeur
/// ramène de lui-même le son à une fréquence que le format connaît.
fn write_mp3(file: &Path, channels: &[Vec<f32>], sample_rate: u32) -> Result<(), String> {
    let (left, right) = stereo(channels)?;
    let failed = |e: &dyn std::fmt::Display| format!("encodeur MP3 : {e}");
    let mut builder = Builder::new().ok_or("encodeur MP3 indisponible")?;
    builder.set_num_channels(2).map_err(|e| failed(&e))?;
    builder
        .set_sample_rate(sample_rate)
        .map_err(|e| failed(&e))?;
    builder
        .set_brate(Bitrate::Kbps256)
        .map_err(|e| failed(&e))?;
    builder
        .set_quality(Quality::NearBest)
        .map_err(|e| failed(&e))?;
    let mut encoder = builder.build().map_err(|e| failed(&e))?;
    let mut writer = BufWriter::new(File::create(file).map_err(|e| e.to_string())?);
    let mut bytes = Vec::new();
    for (left, right) in left.chunks(CHUNK).zip(right.chunks(CHUNK)) {
        bytes.clear();
        bytes.reserve(mp3lame_encoder::max_required_buffer_size(left.len()));
        encoder
            .encode_to_vec(DualPcm { left, right }, &mut bytes)
            .map_err(|e| failed(&e))?;
        writer.write_all(&bytes).map_err(|e| e.to_string())?;
    }
    bytes.clear();
    bytes.reserve(7200);
    encoder
        .flush_to_vec::<FlushNoGap>(&mut bytes)
        .map_err(|e| failed(&e))?;
    writer.write_all(&bytes).map_err(|e| e.to_string())?;
    writer.flush().map_err(|e| e.to_string())
}

/// Ogg Vorbis à qualité constante.
fn write_ogg(file: &Path, channels: &[Vec<f32>], sample_rate: u32) -> Result<(), String> {
    let (left, right) = stereo(channels)?;
    let failed = |e: vorbis_rs::VorbisError| format!("encodeur Ogg Vorbis : {e}");
    let rate = NonZeroU32::new(sample_rate).ok_or("fréquence nulle")?;
    let writer = BufWriter::new(File::create(file).map_err(|e| e.to_string())?);
    let mut encoder = VorbisEncoderBuilder::new(rate, NonZeroU8::MIN.saturating_add(1), writer)
        .map_err(failed)?
        .bitrate_management_strategy(VorbisBitrateManagementStrategy::QualityVbr {
            target_quality: VORBIS_QUALITY,
        })
        .build()
        .map_err(failed)?;
    for (left, right) in left.chunks(CHUNK).zip(right.chunks(CHUNK)) {
        encoder.encode_audio_block([left, right]).map_err(failed)?;
    }
    let mut writer = encoder.finish().map_err(failed)?;
    writer.flush().map_err(|e| e.to_string())
}
