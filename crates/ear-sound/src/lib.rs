//! Lecture des fichiers son : WAV, MP3, Ogg Vorbis et FLAC, ramenés à deux
//! canaux en mémoire, et leur aperçu pour le dessin.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, DecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// Extensions des fichiers que [`decode`] sait lire.
pub const EXTENSIONS: &[&str] = &["wav", "wave", "mp3", "ogg", "oga", "flac"];

/// Durée qu'un fichier ne dépasse pas en mémoire, en secondes : au-delà,
/// la suite n'est pas lue.
pub const MAX_SECONDS: f64 = 1800.0;

/// Un son en mémoire, sur deux canaux. Un fichier mono est le même des
/// deux côtés ; d'un fichier de plus de deux canaux, seuls les deux
/// premiers sont gardés.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sound {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    /// Fréquence d'échantillonnage du fichier.
    pub rate: f32,
}

impl Sound {
    /// Nombre d'images.
    pub fn frames(&self) -> usize {
        self.left.len()
    }

    /// Durée, en secondes.
    pub fn seconds(&self) -> f64 {
        match self.rate > 0.0 {
            true => self.frames() as f64 / f64::from(self.rate),
            false => 0.0,
        }
    }

    /// Aperçu du son, pour le dessiner.
    pub fn peaks(&self) -> Peaks {
        let bin = |(left, right): (&[f32], &[f32])| {
            let mix = left.iter().zip(right).map(|(l, r)| (l + r) * 0.5);
            mix.fold((0.0f32, 0.0f32), |(low, high), x| (low.min(x), high.max(x)))
        };
        let pairs = self
            .left
            .chunks(PEAK_FRAMES)
            .zip(self.right.chunks(PEAK_FRAMES));
        Peaks {
            bins: pairs.map(bin).collect(),
            seconds: self.seconds(),
        }
    }
}

/// Images résumées par une case de [`Peaks`].
const PEAK_FRAMES: usize = 64;

/// Aperçu d'un son : le plus bas et le plus haut de chaque petite tranche,
/// les deux canaux mêlés.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Peaks {
    bins: Vec<(f32, f32)>,
    /// Durée du son, en secondes.
    pub seconds: f64,
}

impl Peaks {
    /// Le plus bas et le plus haut du son entre deux instants, en secondes ;
    /// zéro hors du son.
    pub fn range(&self, from: f64, to: f64) -> (f32, f32) {
        if self.seconds <= 0.0 || self.bins.is_empty() || to <= 0.0 || from >= self.seconds {
            return (0.0, 0.0);
        }
        let per_second = self.bins.len() as f64 / self.seconds;
        let last = self.bins.len() - 1;
        let first = ((from.max(0.0) * per_second) as usize).min(last);
        let end = ((to * per_second).ceil() as usize).clamp(first + 1, self.bins.len());
        let bins = self.bins[first..end].iter();
        bins.fold((0.0f32, 0.0f32), |(low, high), &(l, h)| {
            (low.min(l), high.max(h))
        })
    }

    /// Niveau du son entre deux instants : sa plus grande amplitude.
    pub fn level(&self, from: f64, to: f64) -> f32 {
        let (low, high) = self.range(from, to);
        high.max(-low)
    }
}

/// Un fichier lu : le son, pour le moteur, et son aperçu, pour le dessin.
#[derive(Debug, Default, PartialEq)]
pub struct Loaded {
    pub sound: Sound,
    pub peaks: Peaks,
}

/// Résultat d'une lecture, attendu par ceux qui la demandent en même temps.
type Slot = Arc<OnceLock<Result<Arc<Loaded>, String>>>;

/// Fichiers déjà lus, par chemin et date de modification.
/// Ce qui désigne un fichier lu : son chemin et sa date.
type Key = (PathBuf, Option<SystemTime>);

static LOADED: Mutex<Vec<(Key, Slot)>> = Mutex::new(Vec::new());

/// Lit le fichier `path`, ou rend ce qui en a déjà été lu : le moteur et
/// l'éditeur partagent le même son en mémoire. Un fichier modifié depuis
/// est relu ; un son que plus personne ne tient est oublié à la lecture
/// suivante. Bloque le temps de la lecture, même faite par un autre fil.
pub fn load(path: &Path) -> Result<Arc<Loaded>, String> {
    let modified = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    let key = (path.to_path_buf(), modified);
    let slot = {
        let mut loaded = LOADED.lock().unwrap_or_else(|e| e.into_inner());
        let unused = |slot: &Slot| match slot.get() {
            Some(Ok(sound)) => Arc::strong_count(sound) == 1 && Arc::strong_count(slot) == 1,
            Some(Err(_)) => Arc::strong_count(slot) == 1,
            None => false,
        };
        loaded.retain(|(other, slot)| *other == key || !unused(slot));
        match loaded.iter().find(|(other, _)| *other == key) {
            Some((_, slot)) => slot.clone(),
            None => {
                let slot = Slot::default();
                loaded.push((key, slot.clone()));
                slot
            }
        }
    };
    slot.get_or_init(|| {
        let sound = decode(path)?;
        let peaks = sound.peaks();
        Ok(Arc::new(Loaded { sound, peaks }))
    })
    .clone()
}

/// Ce qui est déjà lu du fichier `path`, sans attendre : `None` tant que la
/// lecture n'est pas finie, ou pas demandée.
pub fn loaded(path: &Path) -> Option<Result<Arc<Loaded>, String>> {
    let modified = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    let key = (path.to_path_buf(), modified);
    let loaded = LOADED.lock().unwrap_or_else(|e| e.into_inner());
    let slot = loaded.iter().find(|(other, _)| *other == key)?;
    slot.1.get().cloned()
}

/// Lit un fichier son en entier. Le format est reconnu à son contenu, pas
/// seulement à son extension.
pub fn decode(path: &Path) -> Result<Sound, String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(extension) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(extension);
    }
    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            stream,
            // Sans le silence qu'un MP3 ajoute à ses bouts.
            &FormatOptions {
                enable_gapless: true,
                ..Default::default()
            },
            &MetadataOptions::default(),
        )
        .map_err(|e| format!("format non reconnu ({e})"))?;
    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|track| track.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or("aucune piste son")?;
    let id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| format!("codec non pris en charge ({e})"))?;
    let mut sound = Sound::default();
    let mut buffer: Option<SampleBuffer<f32>> = None;
    loop {
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            // Fin du fichier.
            Err(Error::IoError(_) | Error::ResetRequired) => break,
            Err(error) => return Err(error.to_string()),
        };
        if packet.track_id() != id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            // Un paquet abîmé est sauté.
            Err(Error::DecodeError(_)) => continue,
            Err(Error::IoError(_) | Error::ResetRequired) => break,
            Err(error) => return Err(error.to_string()),
        };
        let spec = *decoded.spec();
        let channels = spec.channels.count().max(1);
        sound.rate = spec.rate as f32;
        let needed = decoded.capacity() * channels;
        if buffer.as_ref().is_none_or(|b| b.capacity() < needed) {
            buffer = Some(SampleBuffer::new(decoded.capacity() as u64, spec));
        }
        let Some(samples) = &mut buffer else {
            continue;
        };
        samples.copy_interleaved_ref(decoded);
        for frame in samples.samples().chunks_exact(channels) {
            sound.left.push(frame[0]);
            sound.right.push(frame[channels.min(2) - 1]);
        }
        if sound.seconds() >= MAX_SECONDS {
            break;
        }
    }
    if sound.frames() == 0 {
        return Err("aucun son dans le fichier".to_owned());
    }
    Ok(sound)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wav_file_is_read_on_two_channels_with_its_overview() {
        let path = std::env::temp_dir().join(format!("ear-sound-{}.wav", std::process::id()));
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 44_100,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&path, spec).unwrap();
        // Une demi-seconde de silence, puis une demi-seconde à gauche seule.
        for frame in 0..44_100 {
            let left = if frame < 22_050 { 0 } else { 16_384i16 };
            writer.write_sample(left).unwrap();
            writer.write_sample(0i16).unwrap();
        }
        writer.finalize().unwrap();
        let sound = decode(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!((sound.rate, sound.frames()), (44_100.0, 44_100));
        assert!((sound.seconds() - 1.0).abs() < 1e-9);
        assert!((sound.left[30_000] - 0.5).abs() < 1e-3 && sound.right[30_000] == 0.0);
        let peaks = sound.peaks();
        assert_eq!(peaks.level(0.0, 0.4), 0.0);
        assert!((peaks.level(0.6, 0.9) - 0.25).abs() < 1e-3);
        assert_eq!(peaks.level(2.0, 3.0), 0.0, "hors du son");
        assert!(decode(Path::new("/chemin/absent.mp3")).is_err());

        // Lu une fois, partagé ensuite.
        let path = std::env::temp_dir().join(format!("ear-shared-{}.wav", std::process::id()));
        let mut writer = hound::WavWriter::create(&path, spec).unwrap();
        writer.write_sample(8_192i16).unwrap();
        writer.write_sample(8_192i16).unwrap();
        writer.finalize().unwrap();
        assert!(loaded(&path).is_none());
        let first = load(&path).unwrap();
        assert!(Arc::ptr_eq(&first, &load(&path).unwrap()));
        assert!(loaded(&path).is_some());
        std::fs::remove_file(&path).unwrap();
        assert!(load(Path::new("/chemin/absent.mp3")).is_err());
    }
}
