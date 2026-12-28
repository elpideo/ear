//! Fichiers d'un projet : les rassembler à côté de lui (version autonome),
//! les mettre dans une archive, et la bibliothèque de sons.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use ear_patch::{FileUse, LIBRARY_PREFIX, LinkKind, Links, Patch, link_kind};

use crate::PATCH_EXTENSION;

/// Sous-dossiers d'un projet autonome.
const SOUNDS: &str = "sounds";
const RESOURCES: &str = "resources";

/// Un projet autonome, avant d'être écrit.
pub(crate) struct Gathered {
    /// Le patch, où les fichiers rassemblés ont des liens relatifs.
    pub patch: Patch,
    /// Fichiers à copier : leur source, et leur place dans le dossier.
    pub copies: Vec<(PathBuf, String)>,
    /// Fichiers introuvables : leur lien reste où il menait.
    pub missing: Vec<PathBuf>,
}

/// Rassemble les fichiers de `patch`. `folder` : le dossier où il sera
/// écrit, dont les fichiers déjà là ne sont pas remplacés.
pub(crate) fn gather(patch: &Patch, links: &Links, folder: Option<&Path>) -> Gathered {
    let mut patch = patch.clone();
    let mut copies: Vec<(PathBuf, String)> = Vec::new();
    let mut missing = Vec::new();
    patch.for_each_link(&mut |used, link| {
        let sub = match used {
            FileUse::Sound => SOUNDS,
            FileUse::Image => RESOURCES,
            // Les prochaines prises iront avec les sons du projet.
            FileUse::Folder => {
                *link = SOUNDS.to_owned();
                return;
            }
        };
        let source = links.resolve(link);
        if !source.is_file() {
            *link = source.to_string_lossy().into_owned();
            if !missing.contains(&source) {
                missing.push(source);
            }
            return;
        }
        if let Some((_, place)) = copies.iter().find(|(known, _)| same_file(known, &source)) {
            link.clone_from(place);
            return;
        }
        let place = free_name(&source, |name| {
            let place = format!("{sub}/{name}");
            // Les disques d'un Mac confondent majuscules et minuscules.
            let taken =
                |(_, other): &(PathBuf, String)| other.to_lowercase() == place.to_lowercase();
            let target = folder.map(|folder| folder.join(&place));
            !copies.iter().any(taken)
                && target.is_none_or(|target| !target.exists() || same_content(&target, &source))
        });
        let place = format!("{sub}/{place}");
        copies.push((source, place.clone()));
        *link = place;
    });
    Gathered {
        patch,
        copies,
        missing,
    }
}

/// Liens d'un état d'avant du patch, une fois ses fichiers rassemblés : ceux
/// qui ont été copiés désignent la copie, les autres ne bougent pas.
pub(crate) fn relocate(patch: &Patch, old: &Links, copies: &[(PathBuf, String)]) -> Patch {
    let mut patch = patch.clone();
    patch.for_each_link(&mut |used, link| {
        let source = old.resolve(link);
        let copied = (used != FileUse::Folder)
            .then(|| copies.iter().find(|(known, _)| same_file(known, &source)))
            .flatten();
        match copied {
            Some((_, place)) => link.clone_from(place),
            None if link_kind(link) == LinkKind::Relative => {
                *link = source.to_string_lossy().into_owned();
            }
            None => {}
        }
    });
    patch
}

/// Fichier du projet autonome quand on demande `chosen` : dans un dossier à
/// son nom. Un projet déjà là, autre que `current`, n'est pas remplacé : le
/// dossier prend alors un numéro.
pub(crate) fn autonomous_file(chosen: &Path, current: Option<&Path>) -> PathBuf {
    let name = project_name(chosen);
    let parent = chosen.parent().unwrap_or(Path::new("."));
    let mut number = 1;
    loop {
        let name = match number {
            1 => name.clone(),
            number => format!("{name} {number}"),
        };
        // Choisi dans un dossier qui porte déjà son nom : il y reste.
        let inside = parent.file_name().is_some_and(|n| n == name.as_str());
        let folder = match inside {
            true => parent.to_owned(),
            false => parent.join(&name),
        };
        let file = folder.join(format!("{name}.{PATCH_EXTENSION}"));
        if !file.exists() || file == chosen || current == Some(&file) {
            return file;
        }
        number += 1;
    }
}

/// Nom d'un projet d'après le fichier choisi, sans l'extension d'Ear : les
/// autres points en font partie.
fn project_name(chosen: &Path) -> String {
    let name = chosen.file_name().unwrap_or_default().to_string_lossy();
    let extension = format!(".{PATCH_EXTENSION}");
    name.strip_suffix(&extension).unwrap_or(&name).to_owned()
}

/// Écrit le projet autonome dans `file`, et copie ses fichiers à côté.
pub(crate) fn write_folder(gathered: &Gathered, file: &Path) -> io::Result<()> {
    let folder = file.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(folder)?;
    for (source, place) in &gathered.copies {
        let target = folder.join(place);
        if target.exists() && same_content(&target, source) {
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(source, target)?;
    }
    fs::write(file, gathered.patch.to_json())
}

/// Écrit le projet autonome dans l'archive `file` : un dossier à son nom,
/// comme [`write_folder`] l'écrit. Une archive inachevée n'est pas laissée.
pub(crate) fn write_zip(gathered: &Gathered, file: &Path) -> io::Result<()> {
    let name = file
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let mut partial = file.as_os_str().to_owned();
    partial.push(".part");
    let partial = PathBuf::from(partial);
    let written = zip_into(gathered, &name, &partial).and_then(|()| fs::rename(&partial, file));
    if written.is_err() {
        let _ = fs::remove_file(&partial);
    }
    written
}

fn zip_into(gathered: &Gathered, name: &str, file: &Path) -> io::Result<()> {
    use std::io::Write as _;
    use zip::write::SimpleFileOptions;

    let mut zip = zip::ZipWriter::new(File::create(file)?);
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    zip.start_file(format!("{name}/{name}.{PATCH_EXTENSION}"), options)?;
    zip.write_all(gathered.patch.to_json().as_bytes())?;
    for (source, place) in &gathered.copies {
        let mut source = File::open(source)?;
        let large = source.metadata()?.len() >= u64::from(u32::MAX);
        zip.start_file(format!("{name}/{place}"), options.large_file(large))?;
        io::copy(&mut source, &mut zip)?;
    }
    zip.finish()?;
    Ok(())
}

/// Sons de la bibliothèque, triés ; `wav_only` pour l'échantillonneur, qui
/// ne lit que le WAV.
pub(crate) fn library_sounds(library: &Path, wav_only: bool) -> Vec<String> {
    let Ok(entries) = fs::read_dir(library) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            let extension = extension.to_ascii_lowercase();
            path.is_file()
                && match wav_only {
                    true => matches!(extension.as_str(), "wav" | "wave"),
                    false => ear_sound::EXTENSIONS.contains(&extension.as_str()),
                }
        })
        .filter_map(|path| Some(path.file_name()?.to_str()?.to_owned()))
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    names
}

/// Copie le son `source` dans la bibliothèque et renvoie son lien. Un autre
/// son du même nom n'est pas remplacé.
pub(crate) fn keep_in_library(source: &Path, library: &Path) -> io::Result<String> {
    fs::create_dir_all(library)?;
    let name = free_name(source, |name| {
        let target = library.join(name);
        !target.exists() || same_content(&target, source)
    });
    let target = library.join(&name);
    if !target.exists() {
        fs::copy(source, target)?;
    }
    Ok(format!("{LIBRARY_PREFIX}{name}"))
}

/// Nom du fichier `source`, suivi au besoin d'un numéro jusqu'à ce que
/// `free` l'accepte.
fn free_name(source: &Path, free: impl Fn(&str) -> bool) -> String {
    let part = |part: Option<&std::ffi::OsStr>| part.map(|p| p.to_string_lossy().into_owned());
    let stem = part(source.file_stem()).unwrap_or_else(|| "fichier".to_owned());
    let extension = part(source.extension()).map_or_else(String::new, |e| format!(".{e}"));
    let mut name = format!("{stem}{extension}");
    let mut number = 2;
    while !free(&name) {
        name = format!("{stem} {number}{extension}");
        number += 1;
    }
    name
}

fn same_file(a: &Path, b: &Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

fn same_content(a: &Path, b: &Path) -> bool {
    let length = |path: &Path| path.metadata().map(|m| m.len()).ok();
    same_file(a, b)
        || (length(a) == length(b)
            && matches!((fs::read(a), fs::read(b)), (Ok(a), Ok(b)) if a == b))
}

#[cfg(test)]
mod tests {
    use std::io::Read as _;

    use ear_patch::ModuleKind;

    use super::*;

    /// Dossier neuf avec deux sons de même nom, et une image.
    fn files(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("ear-collect-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for (file, content) in [
            ("a/kick.wav", "un"),
            ("b/kick.wav", "deux"),
            ("morceau/plan.png", "image"),
        ] {
            let file = root.join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, content).unwrap();
        }
        root
    }

    fn song(root: &Path) -> (Patch, Links) {
        let mut patch = Patch::new();
        let group = patch.add_node(ModuleKind::SubPatch, [0.0, 0.0]);
        let inner = patch.subpatch_mut(&[group]).unwrap();
        for (kind, link) in [
            (ModuleKind::Sampler, root.join("a/kick.wav")),
            (ModuleKind::Sampler, root.join("b/kick.wav")),
            (ModuleKind::Soundtrack, root.join("a/kick.wav")),
            (ModuleKind::Soundtrack, root.join("absent.wav")),
        ] {
            let node = inner.add_node(kind, [0.0, 0.0]);
            inner
                .set_sample(node, Some(link.to_string_lossy().into_owned()))
                .unwrap();
        }
        let image = patch.add_node(ModuleKind::Image, [0.0, 0.0]);
        patch.set_image(image, Some("plan.png".to_owned())).unwrap();
        let recorder = patch.add_node(ModuleKind::Recorder, [0.0, 0.0]);
        patch
            .set_folder(recorder, Some("/enregistrements".to_owned()))
            .unwrap();
        let links = Links {
            project: Some(root.join("morceau")),
            library: None,
        };
        (patch, links)
    }

    fn all_links(patch: &Patch) -> Vec<String> {
        let mut found = Vec::new();
        patch
            .clone()
            .for_each_link(&mut |_, link| found.push(link.clone()));
        found
    }

    #[test]
    fn an_autonomous_project_keeps_its_files_beside_it() {
        let root = files("folder");
        let (patch, links) = song(&root);
        let file = autonomous_file(&root.join("out/Démo v1.2.ear"), None);
        assert_eq!(file, root.join("out/Démo v1.2/Démo v1.2.ear"));
        let gathered = gather(&patch, &links, file.parent());
        write_folder(&gathered, &file).unwrap();

        let absent = root.join("absent.wav").to_string_lossy().into_owned();
        assert_eq!(gathered.missing, [root.join("absent.wav")]);
        assert_eq!(
            all_links(&gathered.patch),
            [
                "sounds/kick.wav",
                "sounds/kick 2.wav",
                "sounds/kick.wav",
                &absent,
                "resources/plan.png",
                "sounds",
            ]
        );
        let folder = file.parent().unwrap();
        let read = |place: &str| fs::read_to_string(folder.join(place)).unwrap();
        assert_eq!(read("sounds/kick.wav"), "un");
        assert_eq!(read("sounds/kick 2.wav"), "deux");
        assert_eq!(read("resources/plan.png"), "image");
        assert_eq!(
            Patch::from_json(&read("Démo v1.2.ear")).unwrap(),
            gathered.patch
        );

        // Refait depuis lui-même, au même endroit : rien n'est perdu.
        let here = Links {
            project: Some(folder.to_owned()),
            library: None,
        };
        let again = autonomous_file(&file, Some(&file));
        assert_eq!(again, file);
        let second = gather(&gathered.patch, &here, Some(folder));
        write_folder(&second, &again).unwrap();
        assert_eq!(all_links(&second.patch), all_links(&gathered.patch));
        assert_eq!(read("sounds/kick 2.wav"), "deux");
        // Un autre projet du même nom n'est pas remplacé.
        assert_eq!(
            autonomous_file(&root.join("out/Démo v1.2.ear"), None),
            root.join("out/Démo v1.2 2/Démo v1.2 2.ear")
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_archive_holds_the_autonomous_project() {
        let root = files("zip");
        let (patch, links) = song(&root);
        let gathered = gather(&patch, &links, None);
        let file = root.join("Démo.zip");
        write_zip(&gathered, &file).unwrap();
        assert!(!root.join("Démo.zip.part").exists());

        let mut zip = zip::ZipArchive::new(File::open(&file).unwrap()).unwrap();
        let mut names: Vec<String> = zip.file_names().map(str::to_owned).collect();
        names.sort();
        assert_eq!(
            names,
            [
                "Démo/resources/plan.png",
                "Démo/sounds/kick 2.wav",
                "Démo/sounds/kick.wav",
                "Démo/Démo.ear",
            ]
            .map(str::to_owned)
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>()
        );
        let mut project = String::new();
        zip.by_name("Démo/Démo.ear")
            .unwrap()
            .read_to_string(&mut project)
            .unwrap();
        assert_eq!(Patch::from_json(&project).unwrap(), gathered.patch);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_sound_is_kept_in_the_library_without_replacing_another() {
        let root = files("library");
        let library = root.join("Sons");
        let keep = |file: &str| keep_in_library(&root.join(file), &library).unwrap();
        assert_eq!(keep("a/kick.wav"), "sons:kick.wav");
        assert_eq!(keep("a/kick.wav"), "sons:kick.wav");
        assert_eq!(keep("b/kick.wav"), "sons:kick 2.wav");
        assert_eq!(library_sounds(&library, true), ["kick 2.wav", "kick.wav"]);
        fs::remove_dir_all(root).unwrap();
    }
}
