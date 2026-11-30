//! Presets : des patchs enregistrés en JSON dans un dossier.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use ear_patch::{Patch, PatchError};

const EXTENSION: &str = "json";

#[derive(Debug)]
pub enum PresetError {
    InvalidName,
    Io(io::Error),
    Patch(PatchError),
}

impl fmt::Display for PresetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidName => write!(
                f,
                "nom de preset invalide (lettres, chiffres, espaces, - et _ uniquement)"
            ),
            Self::Io(error) => write!(f, "fichier de preset inaccessible : {error}"),
            Self::Patch(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for PresetError {}

/// Dossier de presets.
#[derive(Clone, Debug)]
pub struct PresetStore {
    dir: PathBuf,
}

impl PresetStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Chemin du preset `name`, après vérification que le nom ne peut pas
    /// sortir du dossier.
    fn path(&self, name: &str) -> Result<PathBuf, PresetError> {
        let name = name.trim();
        let allowed = |c: char| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_');
        if name.is_empty() || !name.chars().all(allowed) {
            return Err(PresetError::InvalidName);
        }
        Ok(self.dir.join(format!("{name}.{EXTENSION}")))
    }

    /// Noms des presets disponibles, triés.
    pub fn list(&self) -> Vec<String> {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|e| e == EXTENSION))
            .filter_map(|path| Some(path.file_stem()?.to_str()?.to_owned()))
            .filter(|name| self.path(name).is_ok())
            .collect();
        names.sort_by_key(|name| name.to_lowercase());
        names
    }

    /// Enregistre le patch sous `name`, en remplaçant un preset du même nom.
    pub fn save(&self, name: &str, patch: &Patch) -> Result<(), PresetError> {
        let path = self.path(name)?;
        fs::create_dir_all(&self.dir).map_err(PresetError::Io)?;
        fs::write(path, patch.to_json()).map_err(PresetError::Io)
    }

    pub fn load(&self, name: &str) -> Result<Patch, PresetError> {
        let json = fs::read_to_string(self.path(name)?).map_err(PresetError::Io)?;
        Patch::from_json(&json).map_err(PresetError::Patch)
    }
}

#[cfg(test)]
mod tests {
    use ear_patch::ModuleKind;

    use super::*;

    fn temp_store(tag: &str) -> PresetStore {
        let dir = std::env::temp_dir().join(format!("ear-presets-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        PresetStore::new(dir.join("Presets"))
    }

    #[test]
    fn presets_are_saved_listed_and_loaded() {
        let store = temp_store("round-trip");
        assert!(store.list().is_empty(), "dossier absent : liste vide");

        let mut patch = Patch::default_synth();
        patch.add_node(ModuleKind::Lfo, [5.0, 6.0]);
        store.save("Basse ronde", &patch).unwrap();
        store.save("accord_2", &Patch::new()).unwrap();
        fs::write(store.dir().join("notes.txt"), "pas un preset").unwrap();

        assert_eq!(store.list(), ["accord_2", "Basse ronde"]);
        assert_eq!(store.load("Basse ronde").unwrap(), patch);
        assert_eq!(store.load(" accord_2 ").unwrap(), Patch::new());

        // Enregistrer sous le même nom remplace le preset.
        store.save("Basse ronde", &Patch::new()).unwrap();
        assert_eq!(store.load("Basse ronde").unwrap(), Patch::new());
        fs::remove_dir_all(store.dir().parent().unwrap()).unwrap();
    }

    #[test]
    fn names_cannot_escape_the_folder() {
        let store = temp_store("names");
        for name in ["", "  ", "../ailleurs", "a/b", "a\\b", ".cache", "a.json"] {
            assert!(
                matches!(
                    store.save(name, &Patch::new()),
                    Err(PresetError::InvalidName)
                ),
                "{name:?}"
            );
            assert!(matches!(store.load(name), Err(PresetError::InvalidName)));
        }
        assert!(!store.dir().exists(), "rien ne doit avoir été écrit");
    }

    #[test]
    fn unreadable_presets_are_reported() {
        let store = temp_store("broken");
        fs::create_dir_all(store.dir()).unwrap();
        fs::write(store.dir().join("casse.json"), "{").unwrap();
        assert!(matches!(store.load("casse"), Err(PresetError::Patch(_))));
        assert!(matches!(store.load("absent"), Err(PresetError::Io(_))));
        fs::remove_dir_all(store.dir().parent().unwrap()).unwrap();
    }
}
