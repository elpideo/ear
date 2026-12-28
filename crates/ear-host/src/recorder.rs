//! Écriture sur disque de ce que reçoivent les modules « Enregistreur ».
//!
//! Le moteur dépose le signal de chaque enregistreur dans un anneau de sa
//! banque de mesures ; un fil d'écriture le relève régulièrement et l'écrit
//! dans un fichier WAV. Le fil audio ne fait ainsi jamais d'entrée-sortie.

use std::collections::HashMap;
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

use ear_engine::{
    MeterBank, flat_id_at, meter_layout, render_recorder, render_song, write_wav_channels,
};

use crate::encode::write_sound;
use ear_patch::{Links, Patch};
use ear_ui::{RecorderKey, RecorderRequest, RecorderStatus};

/// Intervalle entre deux relevés : bien moins que ce que l'anneau contient.
const POLL: Duration = Duration::from_millis(20);
/// Fréquence des rendus hors ligne quand aucune sortie n'est ouverte.
const DEFAULT_RATE: u32 = 48_000;

/// Durée d'un export quand rien ne dit où le morceau finit, en secondes.
const EXPORT_SECONDS: f64 = 30.0;

/// Dossier où vont les enregistrements quand l'enregistreur n'en choisit
/// pas : Musique/Ear.
pub fn default_folder() -> PathBuf {
    dirs::audio_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(std::env::temp_dir)
        .join("Ear")
}

/// Premier nom libre de la forme « Ear – prise 3.wav » dans `folder`.
/// Premier nom libre du dossier. Avec `name`, le nom choisi dans le
/// module : « nom.wav », puis « nom 2.wav »… ; sinon « Ear – prise 1.wav »,
/// « Ear – prise 2.wav »…
fn free_file(folder: &Path, name: Option<&str>, stem: &str) -> PathBuf {
    (1..)
        .map(|n| match name {
            Some(name) if n == 1 => folder.join(format!("{name}.wav")),
            Some(name) => folder.join(format!("{name} {n}.wav")),
            None => folder.join(format!("Ear – {stem} {n}.wav")),
        })
        .find(|path| !path.exists())
        .expect("il reste toujours un nom libre")
}

/// Prise en cours.
struct Take {
    key: RecorderKey,
    slot: usize,
    /// Nombre de canaux : deux, ou six en 5.1.
    channels: usize,
    writer: hound::WavWriter<BufWriter<File>>,
    /// Prochaine image à lire dans l'anneau.
    next: u64,
    written: u64,
    file: PathBuf,
}

#[derive(Default)]
struct Shared {
    meters: Option<Arc<MeterBank>>,
    sample_rate: u32,
    takes: Vec<Take>,
    status: HashMap<RecorderKey, RecorderStatus>,
    /// Un export du morceau est en cours, et ce qu'il y a à en dire.
    exporting: bool,
    export_message: Option<String>,
    /// Dossiers dont partent les liens de fichiers du patch.
    links: Links,
    quit: bool,
}

impl Shared {
    /// Écrit ce que les enregistreurs ont reçu depuis le dernier relevé.
    fn drain(&mut self) {
        let Some(meters) = self.meters.clone() else {
            return;
        };
        let mut frames = Vec::new();
        let mut failed = Vec::new();
        for (index, take) in self.takes.iter_mut().enumerate() {
            let head = meters.record_head(take.slot);
            frames.clear();
            meters.read_record(take.slot, take.channels, take.next, head, &mut frames);
            take.next = head;
            if frames
                .iter()
                .try_for_each(|&x| take.writer.write_sample(x))
                .is_err()
            {
                failed.push(index);
                continue;
            }
            take.written += (frames.len() / take.channels) as u64;
            let status = self.status.entry(take.key.clone()).or_default();
            status.seconds = take.written as f64 / f64::from(self.sample_rate.max(1));
        }
        for index in failed.into_iter().rev() {
            let take = self.takes.remove(index);
            let status = self.status.entry(take.key).or_default();
            status.recording = false;
            status.message = Some("Écriture impossible : disque plein ?".to_owned());
        }
    }

    /// Termine la prise de `key`, s'il y en a une.
    fn finish(&mut self, key: &RecorderKey, reason: Option<&str>) {
        self.drain();
        let Some(index) = self.takes.iter().position(|t| &t.key == key) else {
            return;
        };
        let take = self.takes.remove(index);
        let status = self.status.entry(take.key).or_default();
        status.recording = false;
        let name = take.file.display().to_string();
        let written = take.writer.finalize();
        if written.is_ok() {
            status.written = Some(name.clone());
        }
        status.message = Some(match (written, reason) {
            (Ok(()), None) => format!("Enregistré : {name}"),
            (Ok(()), Some(reason)) => format!("{reason}. Enregistré : {name}"),
            (Err(error), _) => format!("Fichier incomplet : {error}"),
        });
    }
}

/// Service d'enregistrement : un fil d'écriture et l'état de chaque
/// enregistreur.
pub struct Recorders {
    shared: Arc<Mutex<Shared>>,
    thread: Option<JoinHandle<()>>,
}

impl Default for Recorders {
    fn default() -> Self {
        Self::new()
    }
}

impl Recorders {
    pub fn new() -> Self {
        let shared = Arc::new(Mutex::new(Shared {
            sample_rate: DEFAULT_RATE,
            ..Shared::default()
        }));
        let writer = shared.clone();
        let thread = std::thread::spawn(move || {
            loop {
                std::thread::sleep(POLL);
                let mut shared = writer.lock().unwrap_or_else(|e| e.into_inner());
                if shared.quit {
                    return;
                }
                shared.drain();
            }
        });
        Self {
            shared,
            thread: Some(thread),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Suit un nouveau moteur. Les prises en cours sur l'ancien s'arrêtent.
    pub fn set_engine(&self, meters: Arc<MeterBank>, sample_rate: u32) {
        let mut shared = self.lock();
        let keys: Vec<RecorderKey> = shared.takes.iter().map(|t| t.key.clone()).collect();
        for key in keys {
            shared.finish(&key, Some("Sortie audio changée"));
        }
        shared.meters = Some(meters);
        shared.sample_rate = sample_rate;
    }

    /// Dit d'où partent les liens de fichiers du patch.
    pub fn set_links(&self, links: &Links) {
        self.lock().links = links.clone();
    }

    /// État de chaque enregistreur, pour l'éditeur.
    pub fn status(&self) -> HashMap<RecorderKey, RecorderStatus> {
        self.lock().status.clone()
    }

    /// Arrête les prises des enregistreurs qui ont disparu du patch.
    pub fn sync(&self, patch: &Patch) {
        let mut shared = self.lock();
        let gone: Vec<RecorderKey> = shared
            .takes
            .iter()
            .map(|t| t.key.clone())
            .filter(|(path, node)| {
                patch
                    .subpatch(path)
                    .and_then(|level| level.node(*node))
                    .is_none_or(|n| n.kind.recorded_channels().is_none())
            })
            .collect();
        for key in gone {
            shared.finish(&key, Some("Enregistreur supprimé"));
        }
    }

    /// Donne suite à une demande de l'éditeur. `tempo` sert aux rendus hors
    /// ligne.
    pub fn handle(&self, request: RecorderRequest, patch: &Patch, tempo: f64) {
        match request {
            RecorderRequest::Start(key) => self.start(key, patch),
            RecorderRequest::Stop(key) => self.lock().finish(&key, None),
            RecorderRequest::Render(key) => self.render(key, patch, tempo),
            RecorderRequest::Export { file, surround } => self.export(file, surround, patch, tempo),
        }
    }

    /// Dossier de l'enregistreur `key`, créé au besoin.
    fn folder(key: &RecorderKey, patch: &Patch, links: &Links) -> Result<PathBuf, String> {
        let (path, node) = key;
        let node = patch
            .subpatch(path)
            .and_then(|level| level.node(*node))
            .ok_or("enregistreur introuvable")?;
        // Un dossier relatif sans projet ne mène nulle part de connu.
        let folder = node
            .folder
            .as_ref()
            .map(|folder| links.resolve(folder))
            .filter(|folder| folder.is_absolute())
            .unwrap_or_else(default_folder);
        std::fs::create_dir_all(&folder).map_err(|e| format!("dossier inaccessible : {e}"))?;
        Ok(folder)
    }

    /// Nom choisi pour les fichiers de l'enregistreur `key`.
    fn file_name(key: &RecorderKey, patch: &Patch) -> Option<String> {
        let level = patch.subpatch(&key.0)?;
        level.node(key.1)?.file_name.clone()
    }

    fn start(&self, key: RecorderKey, patch: &Patch) {
        let mut shared = self.lock();
        if shared.takes.iter().any(|t| t.key == key) {
            return;
        }
        let result = (|| {
            let meters = shared.meters.clone().ok_or("aucune sortie audio ouverte")?;
            let slot = meter_layout(patch)
                .ok()
                .and_then(|layout| layout.record_slot(flat_id_at(&key.0, key.1)))
                .ok_or("quatre enregistreurs au plus enregistrent à la fois")?;
            let channels = patch
                .subpatch(&key.0)
                .and_then(|level| level.node(key.1))
                .and_then(|node| node.kind.recorded_channels())
                .ok_or("enregistreur introuvable")?;
            let name = Self::file_name(&key, patch);
            let file = free_file(
                &Self::folder(&key, patch, &shared.links)?,
                name.as_deref(),
                "prise",
            );
            let spec = hound::WavSpec {
                channels: channels as u16,
                sample_rate: shared.sample_rate,
                bits_per_sample: 32,
                sample_format: hound::SampleFormat::Float,
            };
            let writer = hound::WavWriter::create(&file, spec).map_err(|e| e.to_string())?;
            Ok::<_, String>(Take {
                key: key.clone(),
                slot,
                channels,
                writer,
                // On part de maintenant, pas de ce que l'anneau contient déjà.
                next: meters.record_head(slot),
                written: 0,
                file,
            })
        })();
        let status = shared.status.entry(key).or_default();
        match result {
            Ok(take) => {
                *status = RecorderStatus {
                    recording: true,
                    message: Some(format!("Enregistrement dans {}", take.file.display())),
                    ..RecorderStatus::default()
                };
                shared.takes.push(take);
            }
            Err(error) => status.message = Some(format!("Enregistrement impossible : {error}")),
        }
    }

    /// Un export du morceau est en cours.
    pub fn is_exporting(&self) -> bool {
        self.lock().exporting
    }

    /// Ce qu'il y a de neuf à dire du dernier export, une fois.
    pub fn take_export_message(&self) -> Option<String> {
        self.lock().export_message.take()
    }

    /// Écrit dans `file` ce qui arrive aux sorties du patch, d'un bout à
    /// l'autre du morceau ; sans fin connue, [`EXPORT_SECONDS`] secondes.
    /// L'extension du fichier dit le format : WAV, MP3 ou Ogg Vorbis.
    fn export(&self, file: PathBuf, surround: bool, patch: &Patch, tempo: f64) {
        let mut shared = self.lock();
        if shared.exporting {
            shared.export_message = Some("Un export est déjà en cours.".to_owned());
            return;
        }
        shared.exporting = true;
        let sample_rate = shared.sample_rate;
        let patch = patch.resolved(&shared.links);
        drop(shared);
        let end = patch.song_bars().map(|bars| bars as f64 * patch.bar());
        let shared = self.shared.clone();
        // Le rendu peut prendre plusieurs secondes : hors du fil de
        // l'interface.
        std::thread::spawn(move || {
            let result = render_song(&patch, sample_rate, EXPORT_SECONDS, end, tempo, surround)
                .map_err(|e| e.to_string())
                .and_then(|channels| write_sound(&file, &channels, sample_rate));
            let mut shared = shared.lock().unwrap_or_else(|e| e.into_inner());
            shared.exporting = false;
            shared.export_message = Some(match result {
                Ok(()) => format!("Exporté : {}", file.display()),
                Err(error) => format!("Export impossible : {error}"),
            });
        });
    }

    fn render(&self, key: RecorderKey, patch: &Patch, tempo: f64) {
        let mut shared = self.lock();
        let folder = Self::folder(&key, patch, &shared.links);
        let sample_rate = shared.sample_rate;
        let status = shared.status.entry(key.clone()).or_default();
        if status.rendering {
            return;
        }
        let folder = match folder {
            Ok(folder) => folder,
            Err(error) => {
                status.message = Some(format!("Rendu impossible : {error}"));
                return;
            }
        };
        let duration = patch
            .subpatch(&key.0)
            .and_then(|level| level.node(key.1))
            .and_then(|node| node.param("render").or(node.param("length")))
            .unwrap_or(30.0);
        // Le morceau entier, s'il a une fin ; sinon la durée réglée.
        let end = patch.song_bars().map(|bars| bars as f64 * patch.bar());
        status.rendering = true;
        status.message = Some(match end {
            Some(_) => "Rendu du morceau en cours…".to_owned(),
            None => format!("Rendu de {duration} s en cours…"),
        });
        let name = Self::file_name(&key, patch);
        let patch = patch.resolved(&shared.links);
        drop(shared);
        let shared = self.shared.clone();
        // Le rendu peut prendre plusieurs secondes : hors du fil de
        // l'interface.
        std::thread::spawn(move || {
            let file = free_file(&folder, name.as_deref(), "rendu");
            let result = render_recorder(
                &patch,
                &key.0,
                key.1,
                sample_rate,
                f64::from(duration),
                end,
                tempo,
            )
            .map_err(|e| e.to_string())
            .and_then(|channels| {
                write_wav_channels(&file, &channels, sample_rate).map_err(|e| e.to_string())
            });
            let mut shared = shared.lock().unwrap_or_else(|e| e.into_inner());
            let status = shared.status.entry(key).or_default();
            status.rendering = false;
            if result.is_ok() {
                status.written = Some(file.display().to_string());
            }
            status.message = Some(match result {
                Ok(()) => format!("Rendu : {}", file.display()),
                Err(error) => format!("Rendu impossible : {error}"),
            });
        });
    }
}

impl Drop for Recorders {
    fn drop(&mut self) {
        {
            let mut shared = self.lock();
            let keys: Vec<RecorderKey> = shared.takes.iter().map(|t| t.key.clone()).collect();
            for key in keys {
                shared.finish(&key, None);
            }
            shared.quit = true;
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use ear_engine::{compile, engine};
    use ear_patch::{ModuleKind, NodeId, PortRef};

    use super::*;

    /// Oscillateur relié à la sortie et à un enregistreur rangé dans un
    /// dossier temporaire.
    fn patch_with_recorder(folder: &Path) -> (Patch, NodeId) {
        let mut patch = Patch::new();
        let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
        let out = patch.add_node(ModuleKind::Output, [200.0, 0.0]);
        let recorder = patch.add_node(ModuleKind::Recorder, [200.0, 200.0]);
        for to in [out, recorder] {
            patch
                .connect(PortRef::new(osc, "out"), PortRef::new(to, "in"))
                .unwrap();
        }
        patch
            .set_folder(recorder, Some(folder.display().to_string()))
            .unwrap();
        patch.set_param(recorder, "render", 2.0).unwrap();
        (patch, recorder)
    }

    fn wait_for(recorders: &Recorders, key: &RecorderKey, done: impl Fn(&RecorderStatus) -> bool) {
        for _ in 0..500 {
            if recorders.status().get(key).is_some_and(&done) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("état jamais atteint : {:?}", recorders.status().get(key));
    }

    #[test]
    fn a_live_take_is_written_to_a_stereo_wav_file() {
        let folder = std::env::temp_dir().join(format!("ear-take-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let (patch, recorder) = patch_with_recorder(&folder);
        let (handle, mut engine) = engine(48_000.0);
        engine.install(compile(&patch).unwrap());
        let recorders = Recorders::new();
        recorders.set_engine(handle.shared_meters(), 48_000);
        let key = (Vec::new(), recorder);

        // Ce qui précède le lancement n'est pas enregistré.
        engine.process(&mut [0.0; 4800]);
        recorders.handle(RecorderRequest::Start(key.clone()), &patch, 120.0);
        assert!(recorders.status()[&key].recording);
        for _ in 0..10 {
            engine.process(&mut [0.0; 4800]);
            std::thread::sleep(Duration::from_millis(5));
        }
        recorders.handle(RecorderRequest::Stop(key.clone()), &patch, 120.0);
        let status = &recorders.status()[&key];
        assert!(!status.recording);
        assert!(status.message.as_deref().unwrap().starts_with("Enregistré"));

        let file = folder.join("Ear – prise 1.wav");
        let reader = hound::WavReader::open(&file).unwrap();
        assert_eq!(reader.spec().channels, 2);
        assert_eq!(reader.duration(), 48_000, "une seconde, ni plus ni moins");
        let samples: Vec<f32> = reader.into_samples().map(Result::unwrap).collect();
        assert!(samples.iter().any(|&x| x.abs() > 0.1), "le son est là");

        // Une seconde prise ne remplace pas la première.
        recorders.handle(RecorderRequest::Start(key.clone()), &patch, 120.0);
        recorders.handle(RecorderRequest::Stop(key.clone()), &patch, 120.0);
        assert!(folder.join("Ear – prise 2.wav").exists());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_surround_recorder_writes_six_channels_live_and_offline() {
        let folder = std::env::temp_dir().join(format!("ear-surround-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        // Un son à l'arrière droit, dans un enregistreur 5.1.
        let mut patch = Patch::new();
        let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
        let pan = patch.add_node(ModuleKind::SurroundPan, [200.0, 0.0]);
        let recorder = patch.add_node(ModuleKind::SurroundRecorder, [400.0, 0.0]);
        patch.set_param(pan, "angle", 110.0).unwrap();
        patch.set_param(recorder, "length", 1.0).unwrap();
        patch
            .connect(PortRef::new(osc, "out"), PortRef::new(pan, "in"))
            .unwrap();
        let outputs = ModuleKind::SurroundPan.outputs().iter();
        for (from, to) in outputs.zip(ModuleKind::SurroundRecorder.inputs()) {
            patch
                .connect(PortRef::new(pan, from.id), PortRef::new(recorder, to.id))
                .unwrap();
        }
        patch
            .set_folder(recorder, Some(folder.display().to_string()))
            .unwrap();

        let (handle, mut engine) = engine(48_000.0);
        engine.install(compile(&patch).unwrap());
        let recorders = Recorders::new();
        recorders.set_engine(handle.shared_meters(), 48_000);
        let key = (Vec::new(), recorder);
        recorders.handle(RecorderRequest::Start(key.clone()), &patch, 120.0);
        for _ in 0..10 {
            engine.process(&mut [0.0; 4800]);
        }
        recorders.handle(RecorderRequest::Stop(key.clone()), &patch, 120.0);
        recorders.handle(RecorderRequest::Render(key.clone()), &patch, 120.0);
        wait_for(&recorders, &key, |s| !s.rendering);

        for name in ["Ear – prise 1.wav", "Ear – rendu 1.wav"] {
            let path = folder.join(name);
            // Disposition annoncée par l'en-tête : les six haut-parleurs du
            // 5.1, un bit chacun.
            let header = std::fs::read(&path).unwrap();
            assert_eq!(header[40..44], [0x3F, 0, 0, 0], "{name}");
            let reader = hound::WavReader::open(&path).unwrap();
            assert_eq!(reader.spec().channels, 6, "{name}");
            assert_eq!(reader.duration(), 48_000, "{name}");
            let mut peaks = [0.0f32; 6];
            for (i, x) in reader.into_samples::<f32>().enumerate() {
                peaks[i % 6] = peaks[i % 6].max(x.unwrap().abs());
            }
            assert!(peaks[5] > 0.5, "{name} : {peaks:?}");
            assert!(peaks[..5].iter().all(|&p| p < 1e-3), "{name} : {peaks:?}");
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_recorder_removed_while_recording_stops_its_take() {
        let folder = std::env::temp_dir().join(format!("ear-gone-{}", std::process::id()));
        let (mut patch, recorder) = patch_with_recorder(&folder);
        let (handle, _engine) = engine(48_000.0);
        let recorders = Recorders::new();
        recorders.set_engine(handle.shared_meters(), 48_000);
        let key = (Vec::new(), recorder);
        recorders.handle(RecorderRequest::Start(key.clone()), &patch, 120.0);
        patch.remove_node(recorder).unwrap();
        recorders.sync(&patch);
        let status = &recorders.status()[&key];
        assert!(!status.recording);
        assert!(status.message.as_deref().unwrap().contains("supprimé"));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn without_an_engine_recording_is_refused_but_rendering_works() {
        let folder = std::env::temp_dir().join(format!("ear-render-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let (patch, recorder) = patch_with_recorder(&folder);
        let recorders = Recorders::new();
        let key = (Vec::new(), recorder);
        recorders.handle(RecorderRequest::Start(key.clone()), &patch, 120.0);
        let status = &recorders.status()[&key];
        assert!(!status.recording);
        assert!(status.message.as_deref().unwrap().contains("aucune sortie"));

        recorders.handle(RecorderRequest::Render(key.clone()), &patch, 120.0);
        wait_for(&recorders, &key, |s| !s.rendering);
        let message = recorders.status()[&key].message.clone().unwrap();
        assert!(message.starts_with("Rendu :"), "{message}");
        let reader = hound::WavReader::open(folder.join("Ear – rendu 1.wav")).unwrap();
        assert_eq!(reader.duration(), 2 * DEFAULT_RATE, "la durée réglée");

        // Avec une source de notes, le morceau entier : une mesure de quatre
        // temps à 120, deux secondes, puis ce que l'oscillateur, qui ne
        // s'éteint pas, laisse garder. Le fichier porte le nom choisi, et
        // n'écrase pas celui qui existe.
        let mut song = patch.clone();
        let pattern = song.add_node(ModuleKind::Pattern, [0.0, 400.0]);
        song.set_program(pattern, "c3 e3".to_owned()).unwrap();
        song.set_param(recorder, "render", 1.0).unwrap();
        song.set_file_name(recorder, Some("Morceau".to_owned()))
            .unwrap();
        for name in ["Morceau.wav", "Morceau 2.wav"] {
            recorders.handle(RecorderRequest::Render(key.clone()), &song, 120.0);
            wait_for(&recorders, &key, |s| !s.rendering);
            let reader = hound::WavReader::open(folder.join(name)).unwrap();
            let seconds = reader.duration() / DEFAULT_RATE;
            assert!((2..11).contains(&seconds), "{name} : {seconds} s");
        }

        // L'export du menu Fichier : ce qui arrive aux sorties, d'un bout à
        // l'autre du morceau, en stéréo ou sur six canaux.
        for (name, surround, channels) in [("tout.wav", false, 2), ("large.wav", true, 6)] {
            let file = folder.join(name);
            let request = RecorderRequest::Export {
                file: file.clone(),
                surround,
            };
            recorders.handle(request, &song, 120.0);
            let message = loop {
                if let Some(message) = recorders.take_export_message() {
                    break message;
                }
                std::thread::sleep(Duration::from_millis(5));
            };
            assert!(message.starts_with("Exporté :"), "{message}");
            let reader = hound::WavReader::open(&file).unwrap();
            assert_eq!(reader.spec().channels, channels, "{name}");
            let seconds = reader.duration() / DEFAULT_RATE;
            assert!((2..11).contains(&seconds), "{name} : {seconds} s");
            let peak = reader.into_samples::<f32>().map(|x| x.unwrap().abs());
            assert!(peak.fold(0.0, f32::max) > 0.1, "{name}");
        }
        // Les formats compressés : un fichier que le lecteur de la bande son
        // relit, de la durée du morceau et bien plus léger que le WAV.
        let wav = std::fs::metadata(folder.join("tout.wav")).unwrap().len();
        for name in ["tout.mp3", "tout.ogg"] {
            let file = folder.join(name);
            let request = RecorderRequest::Export {
                file: file.clone(),
                surround: false,
            };
            recorders.handle(request, &song, 120.0);
            let message = loop {
                if let Some(message) = recorders.take_export_message() {
                    break message;
                }
                std::thread::sleep(Duration::from_millis(5));
            };
            assert!(message.starts_with("Exporté :"), "{message}");
            let size = std::fs::metadata(&file).unwrap().len();
            assert!(size > 10_000 && size < wav / 3, "{name} : {size}");
            let loaded = ear_sound::load(&file).unwrap();
            let sound = &loaded.sound;
            let seconds = sound.seconds();
            assert!((2.0..11.0).contains(&seconds), "{name} : {seconds} s");
            let peak = |channel: &[f32]| channel.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            assert!(
                peak(&sound.left) > 0.1 && peak(&sound.right) > 0.1,
                "{name}"
            );
        }
        std::fs::remove_dir_all(folder).unwrap();
    }
}
