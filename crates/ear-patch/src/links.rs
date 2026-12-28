//! Liens d'un patch vers des fichiers : sons, images et dossiers
//! d'enregistrement.
//!
//! Un lien s'écrit de trois façons : un chemin absolu ; un chemin relatif au
//! dossier du fichier du projet ; ou `sons:nom`, un fichier de la
//! bibliothèque de sons de l'utilisateur.

use std::path::{Component, Path, PathBuf};

use crate::{Node, NodeId, Patch};

/// Début d'un lien vers la bibliothèque de sons.
pub const LIBRARY_PREFIX: &str = "sons:";

/// Façon dont un lien désigne son fichier.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum LinkKind {
    Absolute,
    /// Relatif au dossier du projet.
    Relative,
    /// Dans la bibliothèque de sons.
    Library,
}

pub fn link_kind(link: &str) -> LinkKind {
    if link.starts_with(LIBRARY_PREFIX) {
        LinkKind::Library
    } else if Path::new(link).has_root() {
        LinkKind::Absolute
    } else {
        LinkKind::Relative
    }
}

/// Ce à quoi sert un lien.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum FileUse {
    Sound,
    Image,
    /// Dossier où un enregistreur écrit ses fichiers.
    Folder,
}

/// Dossiers dont partent les liens d'un patch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Links {
    /// Dossier du fichier du projet, s'il a été enregistré.
    pub project: Option<PathBuf>,
    /// Bibliothèque de sons de l'utilisateur.
    pub library: Option<PathBuf>,
}

impl Links {
    /// Fichier que désigne `link`. Sans le dossier dont il part, le lien
    /// reste tel quel.
    pub fn resolve(&self, link: &str) -> PathBuf {
        if let Some(name) = link.strip_prefix(LIBRARY_PREFIX) {
            return match &self.library {
                Some(library) => tidy(&library.join(name)),
                None => PathBuf::from(link),
            };
        }
        match &self.project {
            Some(project) if link_kind(link) == LinkKind::Relative => tidy(&project.join(link)),
            _ => PathBuf::from(link),
        }
    }

    /// Lien relatif au dossier du projet qui mène à `file`, avec des « .. »
    /// s'il est ailleurs. `None` sans projet, ou d'un disque à l'autre.
    pub fn relative(&self, file: &Path) -> Option<String> {
        let (base, file) = (tidy(self.project.as_deref()?), tidy(file));
        if !file.has_root() || file.components().next() != base.components().next() {
            return None;
        }
        let shared = base
            .components()
            .zip(file.components())
            .take_while(|(a, b)| a == b)
            .count();
        let up = base.components().skip(shared).map(|_| "..".into());
        let down = file
            .components()
            .skip(shared)
            .map(|part| part.as_os_str().to_string_lossy().into_owned());
        let parts: Vec<String> = up.chain(down).collect();
        // Le séparateur « / » se lit sur tous les systèmes.
        (!parts.is_empty()).then(|| parts.join("/"))
    }

    /// Lien à écrire pour un fichier qu'on vient de choisir : relatif s'il
    /// est dans le dossier du projet, absolu sinon.
    pub fn link_for(&self, file: &Path) -> String {
        let inside = self
            .project
            .as_deref()
            .is_some_and(|project| tidy(file).starts_with(tidy(project)));
        match self.relative(file) {
            Some(relative) if inside => relative,
            _ => file.to_string_lossy().into_owned(),
        }
    }
}

/// Le chemin sans ses « . » ni ses « .. », sans interroger le disque.
fn tidy(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir
                if matches!(out.components().next_back(), Some(Component::Normal(_))) =>
            {
                out.pop();
            }
            part => out.push(part),
        }
    }
    out
}

impl Node {
    fn for_each_link(&mut self, visit: &mut impl FnMut(FileUse, &mut String)) {
        if let Some(link) = &mut self.sample {
            visit(FileUse::Sound, link);
        }
        if let Some(link) = &mut self.image {
            visit(FileUse::Image, link);
        }
        if let Some(link) = &mut self.folder {
            visit(FileUse::Folder, link);
        }
    }
}

impl Patch {
    /// Passe par tous les liens du patch, groupes compris, qu'on peut
    /// réécrire au passage.
    pub fn for_each_link(&mut self, visit: &mut impl FnMut(FileUse, &mut String)) {
        for node in self.nodes_mut() {
            node.for_each_link(visit);
            if let Some(inner) = node.inner_mut() {
                inner.for_each_link(visit);
            }
        }
    }

    /// Passe par les liens du module `id` de ce niveau, et de son contenu.
    pub fn for_each_link_of(&mut self, id: NodeId, visit: &mut impl FnMut(FileUse, &mut String)) {
        let Some(node) = self.nodes_mut().find(|node| node.id == id) else {
            return;
        };
        node.for_each_link(visit);
        if let Some(inner) = node.inner_mut() {
            inner.for_each_link(visit);
        }
    }

    /// Un lien au moins est relatif au dossier du projet.
    pub fn has_relative_link(&self) -> bool {
        let mut found = false;
        self.clone()
            .for_each_link(&mut |_, link| found |= link_kind(link) == LinkKind::Relative);
        found
    }

    /// Le même patch, où les liens relatifs au projet sont devenus
    /// absolus : ce qu'on écrit hors du projet (presets, presse-papiers).
    pub fn with_absolute_links(&self, links: &Links) -> Patch {
        self.rewritten(links, &[LinkKind::Relative])
    }

    /// Le même patch, où tous les liens sont des chemins : ce qu'on donne à
    /// qui lit les fichiers sans connaître le projet.
    pub fn resolved(&self, links: &Links) -> Patch {
        self.rewritten(links, &[LinkKind::Relative, LinkKind::Library])
    }

    fn rewritten(&self, links: &Links, kinds: &[LinkKind]) -> Patch {
        let mut patch = self.clone();
        patch.for_each_link(&mut |_, link| {
            if kinds.contains(&link_kind(link)) {
                *link = links.resolve(link).to_string_lossy().into_owned();
            }
        });
        patch
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ModuleKind;

    fn links() -> Links {
        Links {
            project: Some(PathBuf::from("/musique/morceau")),
            library: Some(PathBuf::from("/ear/Sons")),
        }
    }

    #[test]
    fn links_are_read_from_the_project_or_the_library() {
        let links = links();
        let at = |link| links.resolve(link);
        assert_eq!(at("/ailleurs/a.wav"), Path::new("/ailleurs/a.wav"));
        assert_eq!(
            at("sounds/a.wav"),
            Path::new("/musique/morceau/sounds/a.wav")
        );
        assert_eq!(at("../boucles/a.wav"), Path::new("/musique/boucles/a.wav"));
        assert_eq!(at("sons:a.wav"), Path::new("/ear/Sons/a.wav"));
        assert_eq!(
            Links::default().resolve("sounds/a.wav"),
            Path::new("sounds/a.wav")
        );
    }

    #[test]
    fn a_chosen_file_is_linked_relatively_inside_the_project_folder() {
        let links = links();
        let inside = Path::new("/musique/morceau/sounds/a.wav");
        let outside = Path::new("/musique/boucles/b.wav");
        assert_eq!(links.link_for(inside), "sounds/a.wav");
        assert_eq!(links.link_for(outside), "/musique/boucles/b.wav");
        // On peut pourtant demander un lien relatif.
        assert_eq!(links.relative(outside).as_deref(), Some("../boucles/b.wav"));
        assert_eq!(Links::default().relative(inside), None);
    }

    #[test]
    fn links_are_found_and_rewritten_down_to_the_groups() {
        let mut patch = Patch::new();
        let group = patch.add_node(ModuleKind::SubPatch, [0.0, 0.0]);
        let inner = patch.subpatch_mut(&[group]).unwrap();
        let sampler = inner.add_node(ModuleKind::Sampler, [0.0, 0.0]);
        inner
            .set_sample(sampler, Some("sons:caisse.wav".to_owned()))
            .unwrap();
        assert!(!patch.has_relative_link());
        let image = patch.add_node(ModuleKind::Image, [0.0, 0.0]);
        patch
            .set_image(image, Some("resources/plan.png".to_owned()))
            .unwrap();
        assert!(patch.has_relative_link());

        let absolute = patch.with_absolute_links(&links());
        assert!(!absolute.has_relative_link());
        assert_eq!(
            absolute.node(image).unwrap().image.as_deref(),
            Some("/musique/morceau/resources/plan.png")
        );
        let inner_link = |patch: &Patch| {
            let inner = patch.node(group).unwrap().inner().unwrap();
            inner.node(sampler).unwrap().sample.clone().unwrap()
        };
        assert_eq!(inner_link(&absolute), "sons:caisse.wav");
        assert_eq!(
            inner_link(&patch.resolved(&links())),
            "/ear/Sons/caisse.wav"
        );
    }
}
