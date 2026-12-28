//! Chargement des fichiers d'échantillons.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use ear_bank::Instrument;
use ear_patch::{Links, ModuleKind, Node, Patch};

pub use crate::effects::SampleData;

/// Lit un fichier WAV et le ramène en mono.
pub fn load_wav(path: &Path) -> Result<SampleData, hound::Error> {
    let mut reader = hound::WavReader::open(path)?;
    let spec = reader.spec();
    let channels = usize::from(spec.channels.max(1));
    let interleaved: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<_, _>>()?,
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1u64 << (spec.bits_per_sample.max(1) - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|sample| sample.map(|s| s as f32 * scale))
                .collect::<Result<_, _>>()?
        }
    };
    let samples = interleaved
        .chunks(channels)
        .map(|frame| frame.iter().sum::<f32>() / channels as f32)
        .collect();
    Ok(SampleData {
        samples,
        rate: spec.sample_rate as f32,
    })
}

/// Échantillons déjà chargés, par chemin : un patch recompilé à chaque geste
/// de l'éditeur ne relit pas ses fichiers.
#[derive(Default)]
pub struct SampleCache {
    loaded: HashMap<String, Arc<SampleData>>,
    /// Fichiers des « Bandes son », par chemin.
    sounds: HashMap<String, Arc<ear_sound::Loaded>>,
    /// Instruments et batteries du patch.
    instruments: HashMap<Sound, Arc<Instrument>>,
    /// Attendre que les instruments soient entièrement décompressés.
    complete: bool,
    /// Dossiers dont partent les liens du patch.
    links: Links,
}

/// Son de la banque que joue un module.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
enum Sound {
    /// Numéro de programme d'un module « Instrument ».
    Program(usize),
    /// Rang de la batterie d'un module « Batterie MIDI ».
    Kit(usize),
}

fn sound(node: &Node) -> Option<Sound> {
    let choice = |id: &str| node.param(id).unwrap_or(0.0).max(0.0) as usize;
    match node.kind {
        ModuleKind::Instrument => Some(Sound::Program(choice("program"))),
        ModuleKind::DrumKit => Some(Sound::Kit(choice("kit"))),
        _ => None,
    }
}

impl SampleCache {
    /// Cache d'un rendu hors ligne, qui attend que les instruments soient
    /// prêts au lieu de les laisser arriver pendant la lecture.
    pub fn complete() -> Self {
        Self {
            complete: true,
            ..Self::default()
        }
    }

    /// Dit d'où partent les liens : les fichiers lus jusque-là sont
    /// oubliés, un même lien pouvant en désigner d'autres.
    pub fn set_links(&mut self, links: &Links) {
        if self.links != *links {
            self.links = links.clone();
            self.loaded.clear();
            self.sounds.clear();
        }
    }

    pub fn links(&self) -> &Links {
        &self.links
    }

    /// Instrument d'un module « Instrument », ou batterie d'un module
    /// « Batterie MIDI » ; `None` pour les autres.
    pub fn instrument(&mut self, node: &Node) -> Option<Arc<Instrument>> {
        let sound = sound(node)?;
        let instrument = self
            .instruments
            .entry(sound)
            .or_insert_with(|| match sound {
                Sound::Program(program) => Instrument::load(program),
                Sound::Kit(kit) => Instrument::load_kit(kit),
            });
        if self.complete {
            instrument.wait();
        }
        Some(instrument.clone())
    }

    /// Renvoie l'échantillon du fichier `path`, ou `None` s'il est illisible.
    pub fn get(&mut self, path: &str) -> Option<Arc<SampleData>> {
        if let Some(data) = self.loaded.get(path) {
            return Some(data.clone());
        }
        let data = Arc::new(load_wav(&self.links.resolve(path)).ok()?);
        self.loaded.insert(path.to_owned(), data.clone());
        Some(data)
    }

    /// Renvoie le son du fichier `path` d'une « Bande son », ou `None` s'il
    /// est illisible. La première lecture d'un long fichier prend du temps.
    pub fn sound(&mut self, path: &str) -> Option<Arc<ear_sound::Loaded>> {
        if let Some(sound) = self.sounds.get(path) {
            return Some(sound.clone());
        }
        let sound = ear_sound::load(&self.links.resolve(path)).ok()?;
        self.sounds.insert(path.to_owned(), sound.clone());
        Some(sound)
    }

    /// Oublie les fichiers que le patch n'utilise plus.
    pub fn retain_used_by(&mut self, patch: &Patch) {
        self.loaded.retain(|path, _| {
            patch
                .nodes()
                .iter()
                .any(|n| n.kind == ModuleKind::Sampler && n.sample.as_deref() == Some(path))
        });
        // Comme les instruments, une bande son peut être au fond d'un groupe :
        // elle sert tant qu'un graphe la tient, en plus de ce cache et de
        // celui des fichiers lus.
        self.sounds.retain(|_, sound| Arc::strong_count(sound) > 2);
        // Un instrument sert tant qu'un graphe le tient, même au fond d'un
        // groupe.
        self.instruments
            .retain(|_, instrument| Arc::strong_count(instrument) > 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_wav(
        name: &str,
        spec: hound::WavSpec,
        write: impl FnOnce(&mut hound::WavWriter<std::io::BufWriter<std::fs::File>>),
    ) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("ear-{name}-{}.wav", std::process::id()));
        let mut writer = hound::WavWriter::create(&path, spec).unwrap();
        write(&mut writer);
        writer.finalize().unwrap();
        path
    }

    #[test]
    fn stereo_integer_files_are_read_as_mono_floats() {
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 44_100,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let path = temp_wav("stereo", spec, |writer| {
            for (left, right) in [(16_384i16, 0i16), (-32_768, -32_768), (0, 0)] {
                writer.write_sample(left).unwrap();
                writer.write_sample(right).unwrap();
            }
        });
        let data = load_wav(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(data.rate, 44_100.0);
        assert_eq!(data.samples, [0.25, -1.0, 0.0]);
    }

    #[test]
    fn the_cache_loads_each_file_once_and_reports_missing_files() {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let path = temp_wav("cache", spec, |writer| writer.write_sample(0.5f32).unwrap());
        let name = path.to_str().unwrap().to_owned();
        let mut cache = SampleCache::default();
        let first = cache.get(&name).unwrap();
        std::fs::remove_file(&path).unwrap();
        // Le fichier a disparu, mais il est déjà en mémoire.
        assert!(Arc::ptr_eq(&first, &cache.get(&name).unwrap()));
        assert!(cache.get("/chemin/qui/n/existe/pas.wav").is_none());

        cache.retain_used_by(&Patch::new());
        assert!(cache.get(&name).is_none(), "oublié, donc relu sans succès");
    }

    #[test]
    fn a_relative_sample_is_read_from_the_project_folder() {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let path = temp_wav("relative", spec, |writer| {
            writer.write_sample(0.5f32).unwrap()
        });
        let name = path.file_name().unwrap().to_str().unwrap().to_owned();
        let mut cache = SampleCache::default();
        assert!(cache.get(&name).is_none());
        cache.set_links(&Links {
            project: Some(std::env::temp_dir()),
            library: None,
        });
        assert!(cache.get(&name).is_some());
        std::fs::remove_file(&path).unwrap();
    }
}
