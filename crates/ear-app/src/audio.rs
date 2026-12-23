//! Sortie audio : un flux cpal qui fait tourner le moteur. Entrée audio :
//! un autre flux, qui donne au moteur le son du micro.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{
    FromSample, SampleFormat, SizedSample, SupportedStreamConfig, SupportedStreamConfigRange,
};
use ear_engine::{
    Engine, EngineHandle, InputFeed, SURROUND_CHANNELS, audio_input, compile, engine,
};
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
    /// Nombre de canaux ouverts.
    pub channels: u16,
    /// La sortie peut s'ouvrir en 5.1 : elle l'est déjà, ou elle le serait
    /// en la rouvrant.
    pub surround_capable: bool,
    /// Passe à `true` si la sortie disparaît (casque débranché, par exemple).
    pub failed: Arc<AtomicBool>,
}

impl AudioOutput {
    /// La sortie reçoit les six canaux du 5.1 ; sinon, il est réduit en
    /// stéréo.
    pub fn is_surround(&self) -> bool {
        usize::from(self.channels) >= SURROUND_CHANNELS
    }
}

/// Formats d'échantillon que le moteur sait écrire.
fn is_supported(format: SampleFormat) -> bool {
    matches!(
        format,
        SampleFormat::F32 | SampleFormat::I16 | SampleFormat::U16 | SampleFormat::I32
    )
}

/// Parmi les réglages d'une sortie, le plus petit qui a au moins six canaux
/// à la fréquence de `current` ; `None` si elle n'en a pas.
fn surround_config(
    current: &SupportedStreamConfig,
    ranges: impl Iterator<Item = SupportedStreamConfigRange>,
) -> Option<SupportedStreamConfig> {
    if usize::from(current.channels()) >= SURROUND_CHANNELS {
        return Some(current.clone());
    }
    ranges
        .filter(|range| usize::from(range.channels()) >= SURROUND_CHANNELS)
        .filter(|range| is_supported(range.sample_format()))
        .filter_map(|range| range.try_with_sample_rate(current.sample_rate()))
        .min_by_key(|config| {
            let other_format = config.sample_format() != current.sample_format();
            (config.channels(), other_format)
        })
}

/// Ouvre la sortie `name` (`None` : celle du système) à sa fréquence
/// actuelle, et y fait jouer un moteur neuf chargé de `patch`. Avec
/// `surround`, la sortie s'ouvre en 5.1 si elle le peut. Renvoie la sortie
/// et les télécommandes de ses moteurs ; `feed` reçoit de quoi donner au
/// premier le son du micro.
pub fn open_output(
    name: Option<&str>,
    surround: bool,
    patch: &Patch,
    feed: &SharedFeed,
) -> Result<(AudioOutput, Engines), String> {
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
    let current = device.default_output_config().map_err(|e| e.to_string())?;
    let wide = device
        .supported_output_configs()
        .ok()
        .and_then(|ranges| surround_config(&current, ranges));
    if let Some(wide) = wide {
        let config = if surround { &wide } else { &current };
        match start(&device, &device_name, config, patch, feed) {
            Ok((mut output, engines)) => {
                output.surround_capable = true;
                return Ok((output, engines));
            }
            // Six canaux annoncés mais refusés : on se contente du réglage
            // actuel.
            Err(_) if surround && wide != current => {}
            Err(error) => return Err(error),
        }
    }
    start(&device, &device_name, &current, patch, feed)
}

/// Télécommandes des moteurs d'une sortie.
pub struct Engines {
    /// Le moteur qui joue le patch.
    pub patch: EngineHandle,
    /// Celui qui joue une phrase seule, par-dessus (voir
    /// [`ear_host::Auditioner`]).
    pub audition: EngineHandle,
}

/// Fait jouer un moteur neuf sur `device`, réglé par `config`, et un second
/// pour l'écoute d'une phrase seule.
fn start(
    device: &cpal::Device,
    name: &str,
    config: &SupportedStreamConfig,
    patch: &Patch,
    feed: &SharedFeed,
) -> Result<(AudioOutput, Engines), String> {
    let sample_rate = config.sample_rate().0;
    let (audition, extra) = engine(sample_rate as f32);
    let (handle, mut engine) = engine(sample_rate as f32);
    engine.install(compile(patch).map_err(|e| e.to_string())?);
    let (input, tap) = audio_input(sample_rate as f32);
    engine.set_input(tap);
    let engine = (engine, extra);
    let failed = Arc::new(AtomicBool::new(false));
    let format = config.sample_format();
    let config = config.config();
    let stream = match format {
        SampleFormat::F32 => build::<f32>(device, &config, engine, failed.clone()),
        SampleFormat::I16 => build::<i16>(device, &config, engine, failed.clone()),
        SampleFormat::U16 => build::<u16>(device, &config, engine, failed.clone()),
        SampleFormat::I32 => build::<i32>(device, &config, engine, failed.clone()),
        other => return Err(format!("format d'échantillon {other} non pris en charge")),
    }?;
    stream.play().map_err(|e| e.to_string())?;
    *feed.lock() = Some(input);
    Ok((
        AudioOutput {
            _stream: stream,
            name: name.to_owned(),
            sample_rate,
            channels: config.channels,
            surround_capable: usize::from(config.channels) >= SURROUND_CHANNELS,
            failed,
        },
        Engines {
            patch: handle,
            audition,
        },
    ))
}

/// Crée le flux. Sur une sortie d'au moins six canaux, le moteur calcule les
/// canaux du 5.1, recopiés dans l'ordre sur les six premiers ; ailleurs, la
/// gauche et la droite, sur les deux premiers. Les autres restent muets. Le
/// second moteur, celui de l'écoute, s'ajoute à la gauche et à la droite.
fn build<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    (mut engine, mut audition): (Engine, Engine),
    failed: Arc<AtomicBool>,
) -> Result<cpal::Stream, String>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = usize::from(config.channels.max(1));
    // Alloués ici : le fil audio n'alloue jamais.
    let mut buffers: [Vec<f32>; SURROUND_CHANNELS] = std::array::from_fn(|_| vec![0.0; CHUNK]);
    let mut extra: [Vec<f32>; 2] = std::array::from_fn(|_| vec![0.0; CHUNK]);
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _| {
                for frames in data.chunks_mut(CHUNK * channels) {
                    let count = frames.len() / channels;
                    // En stéréo, les quatre derniers tampons restent muets.
                    if channels >= SURROUND_CHANNELS {
                        engine.process_surround(buffers.each_mut().map(|b| &mut b[..count]));
                    } else {
                        let [left, right, ..] = &mut buffers;
                        engine.process_stereo(&mut left[..count], &mut right[..count]);
                    }
                    let [left, right] = &mut extra;
                    audition.process_stereo(&mut left[..count], &mut right[..count]);
                    for (buffer, added) in buffers.iter_mut().zip(&extra) {
                        for (sample, added) in buffer.iter_mut().zip(&added[..count]) {
                            *sample += added;
                        }
                    }
                    for (i, frame) in frames.chunks_mut(channels).enumerate() {
                        for (channel, sample) in frame.iter_mut().enumerate() {
                            let value = buffers.get(channel).map_or(0.0, |buffer| buffer[i]);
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
    /// Nombre de fois où l'entrée a donné du son : s'il n'avance plus, elle
    /// s'est tue sans le dire (un casque Bluetooth qui change de mode).
    pub beats: Arc<AtomicU64>,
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
    let beats = Arc::new(AtomicU64::new(0));
    let format = config.sample_format();
    let config = config.config();
    let signs = (failed.clone(), beats.clone());
    let stream = match format {
        SampleFormat::F32 => build_input::<f32>(&device, &config, feed, signs),
        SampleFormat::I16 => build_input::<i16>(&device, &config, feed, signs),
        SampleFormat::U16 => build_input::<u16>(&device, &config, feed, signs),
        SampleFormat::I32 => build_input::<i32>(&device, &config, feed, signs),
        other => return Err(format!("format d'échantillon {other} non pris en charge")),
    }?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(AudioInput {
        _stream: stream,
        name: device_name,
        failed,
        beats,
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

/// Crée le flux d'entrée ; `signs` : ce qui dit qu'il a disparu, et le
/// compte de ses envois.
fn build_input<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    feed: SharedFeed,
    (failed, beats): (Arc<AtomicBool>, Arc<AtomicU64>),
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
                beats.fetch_add(1, Ordering::Relaxed);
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
    fn six_channels_are_opened_only_where_they_exist() {
        use cpal::{SampleRate, SupportedBufferSize};

        let range = |channels, min, max, format| {
            SupportedStreamConfigRange::new(
                channels,
                SampleRate(min),
                SampleRate(max),
                SupportedBufferSize::Unknown,
                format,
            )
        };
        let stereo = range(2, 44_100, 96_000, SampleFormat::F32);
        let current = stereo.with_sample_rate(SampleRate(48_000));
        assert_eq!(surround_config(&current, [stereo].into_iter()), None);

        // Le plus petit réglage qui convient, au format et à la fréquence en
        // cours : ni huit canaux, ni une autre fréquence.
        let ranges = [
            stereo,
            range(8, 44_100, 96_000, SampleFormat::F32),
            range(6, 96_000, 96_000, SampleFormat::F32),
            range(6, 44_100, 48_000, SampleFormat::I16),
            range(6, 44_100, 48_000, SampleFormat::F32),
            range(6, 44_100, 48_000, SampleFormat::F64),
        ];
        let found = surround_config(&current, ranges.into_iter()).unwrap();
        assert_eq!(found.channels(), 6);
        assert_eq!(found.sample_rate(), SampleRate(48_000));
        assert_eq!(found.sample_format(), SampleFormat::F32);

        // Déjà assez large : le réglage en cours ne change pas.
        let wide = range(8, 48_000, 48_000, SampleFormat::I32).with_max_sample_rate();
        assert_eq!(surround_config(&wide, ranges.into_iter()), Some(wide));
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
