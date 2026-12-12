//! Sortie audio : un flux cpal qui fait tourner le moteur. Entrée audio :
//! un autre flux, qui donne au moteur le son du micro.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use ear_engine::{Engine, EngineHandle, InputFeed, audio_input, compile, engine};
use ear_patch::Patch;
use parking_lot::Mutex;

/// Côté entrée de la file qui mène le son du micro au moteur. Elle change
/// à chaque ouverture d'une sortie (moteur neuf) ; l'entrée audio, elle,
/// reste ouverte.
pub type SharedFeed = Arc<Mutex<Option<InputFeed>>>;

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
/// sortie et la télécommande du moteur ; `feed` reçoit de quoi lui donner
/// le son du micro.
pub fn open_output(
    name: Option<&str>,
    patch: &Patch,
    feed: &SharedFeed,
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
    let (input, tap) = audio_input(sample_rate as f32);
    engine.set_input(tap);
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
    *feed.lock() = Some(input);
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

/// Noms des entrées audio disponibles.
pub fn input_names() -> Vec<String> {
    let host = cpal::default_host();
    let Ok(devices) = host.input_devices() else {
        return Vec::new();
    };
    devices.filter_map(|device| device.name().ok()).collect()
}

/// Entrée audio ouverte. Le micro se ferme quand elle est libérée.
pub struct AudioInput {
    _stream: cpal::Stream,
    /// Nom de l'entrée ouverte.
    pub name: String,
    /// Passe à `true` si l'entrée disparaît.
    pub failed: Arc<AtomicBool>,
}

/// Ouvre l'entrée `name` (`None` : celle du système) : la moyenne de ses
/// canaux, ramenée à la fréquence du moteur, part dans `feed`.
pub fn open_input(name: Option<&str>, feed: SharedFeed) -> Result<AudioInput, String> {
    let host = cpal::default_host();
    let device = match name {
        Some(name) => host
            .input_devices()
            .map_err(|e| e.to_string())?
            .find(|device| device.name().is_ok_and(|found| found == name))
            .ok_or_else(|| format!("entrée « {name} » introuvable"))?,
        None => host
            .default_input_device()
            .ok_or_else(|| "aucune entrée audio".to_owned())?,
    };
    let device_name = device.name().unwrap_or_else(|_| "Entrée audio".to_owned());
    let config = device.default_input_config().map_err(|e| e.to_string())?;
    let failed = Arc::new(AtomicBool::new(false));
    let format = config.sample_format();
    let config = config.config();
    let stream = match format {
        SampleFormat::F32 => build_input::<f32>(&device, &config, feed, failed.clone()),
        SampleFormat::I16 => build_input::<i16>(&device, &config, feed, failed.clone()),
        SampleFormat::U16 => build_input::<u16>(&device, &config, feed, failed.clone()),
        SampleFormat::I32 => build_input::<i32>(&device, &config, feed, failed.clone()),
        other => return Err(format!("format d'échantillon {other} non pris en charge")),
    }?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(AudioInput {
        _stream: stream,
        name: device_name,
        failed,
    })
}

/// Ramène un son à une autre fréquence, par interpolation linéaire : assez
/// pour une voix ou un instrument qu'on écoute ou qu'on transcrit.
#[derive(Debug, Default)]
struct Resampler {
    /// Dernier échantillon reçu.
    last: f32,
    /// Place du prochain échantillon à produire, entre le dernier reçu (0)
    /// et le suivant (1).
    position: f64,
}

impl Resampler {
    /// Reçoit `sample` ; `step` est la fréquence d'arrivée divisée par celle
    /// de départ. Chaque échantillon produit passe à `emit`.
    fn push(&mut self, sample: f32, step: f64, mut emit: impl FnMut(f32)) {
        while self.position < 1.0 {
            let t = self.position as f32;
            emit(self.last + (sample - self.last) * t);
            self.position += step;
        }
        self.position -= 1.0;
        self.last = sample;
    }
}

/// Crée le flux d'entrée.
fn build_input<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    feed: SharedFeed,
    failed: Arc<AtomicBool>,
) -> Result<cpal::Stream, String>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels.max(1));
    let rate = f64::from(config.sample_rate.0);
    let mut resampler = Resampler::default();
    device
        .build_input_stream(
            config,
            move |data: &[T], _| {
                // Le verrou n'est disputé qu'à l'ouverture d'une sortie :
                // le son reçu à ce moment-là est perdu.
                let Some(mut feed) = feed.try_lock() else {
                    return;
                };
                let Some(feed) = feed.as_mut() else {
                    return;
                };
                let step = rate / f64::from(feed.sample_rate());
                for frame in data.chunks(channels) {
                    let sum: f32 = frame
                        .iter()
                        .map(|&x| <f32 as FromSample<T>>::from_sample_(x))
                        .sum();
                    let sample = sum / frame.len() as f32;
                    resampler.push(sample, step, |x| feed.push(x));
                }
            },
            move |_error| failed.store(true, Ordering::Relaxed),
            None,
        )
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resample(input: &[f32], step: f64) -> Vec<f32> {
        let mut resampler = Resampler::default();
        let mut out = Vec::new();
        for &x in input {
            resampler.push(x, step, |y| out.push(y));
        }
        out
    }

    #[test]
    fn the_input_is_brought_to_the_engine_rate() {
        let ramp: Vec<f32> = (0..1000).map(|i| i as f32).collect();
        // Même fréquence : rien ne change (un échantillon de retard).
        let same = resample(&ramp, 1.0);
        assert_eq!(same.len(), 1000);
        assert_eq!(same[10], 9.0);
        // 24 kHz vers 48 kHz : deux fois plus d'échantillons, interpolés.
        let up = resample(&ramp, 0.5);
        assert!((up.len() as i32 - 2000).abs() <= 2);
        assert_eq!(up[21], 9.5);
        // 48 kHz vers 24 kHz : moitié moins.
        let down = resample(&ramp, 2.0);
        assert!((down.len() as i32 - 500).abs() <= 1);
    }
}
