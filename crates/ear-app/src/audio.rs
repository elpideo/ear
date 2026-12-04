//! Sortie audio : un flux cpal qui fait tourner le moteur.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use ear_engine::{Engine, EngineHandle, compile, engine};
use ear_patch::Patch;

/// Nombre d'échantillons calculés d'un coup : le flux en demande parfois
/// davantage, ils sont alors calculés en plusieurs fois.
const CHUNK: usize = 4096;

/// Noms des sorties audio disponibles.
pub fn output_names() -> Vec<String> {
    let host = cpal::default_host();
    let Ok(devices) = host.output_devices() else {
        return Vec::new();
    };
    devices.filter_map(|device| device.name().ok()).collect()
}

/// Sortie audio ouverte. Le son s'arrête quand elle est libérée.
pub struct AudioOutput {
    _stream: cpal::Stream,
    /// Nom de la sortie ouverte.
    pub name: String,
    pub sample_rate: u32,
    /// Passe à `true` si la sortie disparaît (casque débranché, par exemple).
    pub failed: Arc<AtomicBool>,
}

/// Ouvre la sortie `name` (`None` : celle du système) à sa fréquence
/// actuelle, et y fait jouer un moteur neuf chargé de `patch`. Renvoie la
/// sortie et la télécommande du moteur.
pub fn open_output(
    name: Option<&str>,
    patch: &Patch,
) -> Result<(AudioOutput, EngineHandle), String> {
    let host = cpal::default_host();
    let device = match name {
        Some(name) => host
            .output_devices()
            .map_err(|e| e.to_string())?
            .find(|device| device.name().is_ok_and(|found| found == name))
            .ok_or_else(|| format!("sortie « {name} » introuvable"))?,
        None => host
            .default_output_device()
            .ok_or_else(|| "aucune sortie audio".to_owned())?,
    };
    let device_name = device.name().unwrap_or_else(|_| "Sortie audio".to_owned());
    let config = device.default_output_config().map_err(|e| e.to_string())?;
    let sample_rate = config.sample_rate().0;
    let (handle, mut engine) = engine(sample_rate as f32);
    engine.install(compile(patch).map_err(|e| e.to_string())?);
    let failed = Arc::new(AtomicBool::new(false));
    let format = config.sample_format();
    let config = config.config();
    let stream = match format {
        SampleFormat::F32 => build::<f32>(&device, &config, engine, failed.clone()),
        SampleFormat::I16 => build::<i16>(&device, &config, engine, failed.clone()),
        SampleFormat::U16 => build::<u16>(&device, &config, engine, failed.clone()),
        SampleFormat::I32 => build::<i32>(&device, &config, engine, failed.clone()),
        other => return Err(format!("format d'échantillon {other} non pris en charge")),
    }?;
    stream.play().map_err(|e| e.to_string())?;
    Ok((
        AudioOutput {
            _stream: stream,
            name: device_name,
            sample_rate,
            failed,
        },
        handle,
    ))
}

/// Crée le flux : le moteur calcule la gauche et la droite, recopiées sur
/// les deux premiers canaux de la sortie (les autres restent muets).
fn build<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    mut engine: Engine,
    failed: Arc<AtomicBool>,
) -> Result<cpal::Stream, String>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = usize::from(config.channels.max(1));
    // Alloués ici : le fil audio n'alloue jamais.
    let mut left = vec![0.0f32; CHUNK];
    let mut right = vec![0.0f32; CHUNK];
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _| {
                for frames in data.chunks_mut(CHUNK * channels) {
                    let count = frames.len() / channels;
                    let (left, right) = (&mut left[..count], &mut right[..count]);
                    engine.process_stereo(left, right);
                    for (i, frame) in frames.chunks_mut(channels).enumerate() {
                        for (channel, sample) in frame.iter_mut().enumerate() {
                            let value = match channel {
                                0 => left[i],
                                1 => right[i],
                                _ => 0.0,
                            };
                            *sample = T::from_sample(value);
                        }
                    }
                }
            },
            move |_error| failed.store(true, Ordering::Relaxed),
            None,
        )
        .map_err(|e| e.to_string())
}
