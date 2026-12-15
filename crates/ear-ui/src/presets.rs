//! Presets : des patchs enregistrés en JSON dans un dossier, et préréglages
//! de modules, rangés dans un dossier par type de module.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use ear_patch::{ModuleKind, NodePreset, Patch, PatchError};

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
        file_path(&self.dir, name)
    }

    /// Noms des presets disponibles, triés.
    pub fn list(&self) -> Vec<String> {
        list(&self.dir)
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

/// Chemin du fichier `name` de `dir`, après vérification que le nom ne peut
/// pas sortir du dossier.
fn file_path(dir: &Path, name: &str) -> Result<PathBuf, PresetError> {
    let name = name.trim();
    let allowed = |c: char| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_');
    if name.is_empty() || !name.chars().all(allowed) {
        return Err(PresetError::InvalidName);
    }
    Ok(dir.join(format!("{name}.{EXTENSION}")))
}

/// Noms des fichiers JSON de `dir` aux noms valides, triés.
fn list(dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == EXTENSION))
        .filter_map(|path| Some(path.file_stem()?.to_str()?.to_owned()))
        .filter(|name| file_path(dir, name).is_ok())
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    names
}

/// Préréglages de modules : un dossier par type de module, qui porte son nom
/// (« Bruit filtré », « Motif »…).
#[derive(Clone, Debug)]
pub struct NodePresetStore {
    root: PathBuf,
}

impl NodePresetStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Dossier des préréglages des modules de type `kind`.
    pub fn dir(&self, kind: ModuleKind) -> PathBuf {
        // Un nom de module ne doit pas créer de sous-dossier.
        self.root.join(kind.label().replace(['/', '\\', ':'], "-"))
    }

    /// Noms des préréglages d'un type de module, triés.
    pub fn list(&self, kind: ModuleKind) -> Vec<String> {
        list(&self.dir(kind))
    }

    /// Enregistre un préréglage sous `name`, en remplaçant celui du même nom.
    pub fn save(&self, name: &str, preset: &NodePreset) -> Result<(), PresetError> {
        let dir = self.dir(preset.kind);
        let path = file_path(&dir, name)?;
        fs::create_dir_all(&dir).map_err(PresetError::Io)?;
        fs::write(path, preset.to_json()).map_err(PresetError::Io)
    }

    pub fn load(&self, kind: ModuleKind, name: &str) -> Result<NodePreset, PresetError> {
        let json =
            fs::read_to_string(file_path(&self.dir(kind), name)?).map_err(PresetError::Io)?;
        NodePreset::from_json(&json).map_err(PresetError::Patch)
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
    fn node_presets_are_filed_by_module() {
        let store = temp_store("modules");
        let modules = NodePresetStore::new(store.dir().join("Modules"));
        let mut patch = Patch::new();
        let noise = patch.add_node(ModuleKind::FilteredNoise, [0.0, 0.0]);
        patch.set_param(noise, "width", 12.0).unwrap();
        let preset = patch.node_preset(noise).unwrap();
        modules.save("Vent doux", &preset).unwrap();

        let dir = modules.dir(ModuleKind::FilteredNoise);
        assert!(dir.ends_with("Bruit filtré"));
        assert!(dir.join("Vent doux.json").is_file());
        assert_eq!(modules.list(ModuleKind::FilteredNoise), ["Vent doux"]);
        assert!(modules.list(ModuleKind::Lfo).is_empty());
        let loaded = modules
            .load(ModuleKind::FilteredNoise, "Vent doux")
            .unwrap();
        assert_eq!(loaded, preset);
        assert!(matches!(
            modules.save("../ailleurs", &preset),
            Err(PresetError::InvalidName)
        ));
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
