//! Historique annuler / refaire, par instantanés du patch.

use ear_patch::Patch;

/// Nombre maximal d'étapes conservées.
const LIMIT: usize = 200;

/// Historique des états successifs du patch.
#[derive(Clone, Debug)]
pub struct History {
    /// Dernier état enregistré.
    current: Patch,
    undo: Vec<Patch>,
    redo: Vec<Patch>,
}

impl History {
    pub fn new(patch: &Patch) -> Self {
        Self {
            current: patch.clone(),
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    /// Enregistre `patch` comme nouvelle étape s'il diffère du dernier état
    /// enregistré. Renvoie `true` si une étape a été créée.
    pub fn commit(&mut self, patch: &Patch) -> bool {
        if *patch == self.current {
            return false;
        }
        let previous = std::mem::replace(&mut self.current, patch.clone());
        self.undo.push(previous);
        if self.undo.len() > LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
        true
    }

    /// Récrit tous les états gardés : quand le projet change de dossier,
    /// leurs liens de fichiers doivent continuer de mener au même endroit.
    pub fn rewrite(&mut self, change: impl Fn(&Patch) -> Patch) {
        self.current = change(&self.current);
        for patch in self.undo.iter_mut().chain(&mut self.redo) {
            *patch = change(patch);
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Revient à l'étape précédente et la renvoie.
    pub fn undo(&mut self) -> Option<&Patch> {
        let previous = self.undo.pop()?;
        self.redo
            .push(std::mem::replace(&mut self.current, previous));
        Some(&self.current)
    }

    /// Rétablit l'étape annulée et la renvoie.
    pub fn redo(&mut self) -> Option<&Patch> {
        let next = self.redo.pop()?;
        self.undo.push(std::mem::replace(&mut self.current, next));
        Some(&self.current)
    }
}

#[cfg(test)]
mod tests {
    use ear_patch::ModuleKind;

    use super::*;

    #[test]
    fn undo_and_redo_walk_through_committed_states() {
        let mut patch = Patch::new();
        let mut history = History::new(&patch);
        assert!(!history.can_undo() && !history.can_redo());
        assert!(!history.commit(&patch), "rien n'a changé");

        let empty = patch.clone();
        patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
        let one = patch.clone();
        assert!(history.commit(&patch));
        patch.add_node(ModuleKind::Output, [0.0, 0.0]);
        let two = patch.clone();
        assert!(history.commit(&patch));

        assert_eq!(history.undo(), Some(&one));
        assert_eq!(history.undo(), Some(&empty));
        assert_eq!(history.undo(), None);
        assert_eq!(history.redo(), Some(&one));
        assert_eq!(history.redo(), Some(&two));
        assert_eq!(history.redo(), None);
    }

    #[test]
    fn a_new_edit_discards_the_redo_branch() {
        let mut patch = Patch::new();
        let mut history = History::new(&patch);
        patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
        history.commit(&patch);
        let mut patch = history.undo().unwrap().clone();
        assert!(history.can_redo());
        patch.add_node(ModuleKind::Filter, [0.0, 0.0]);
        history.commit(&patch);
        assert!(!history.can_redo());
        assert!(history.can_undo());
    }

    #[test]
    fn history_is_bounded() {
        let mut patch = Patch::new();
        let mut history = History::new(&patch);
        for _ in 0..LIMIT + 50 {
            patch.add_node(ModuleKind::Lfo, [0.0, 0.0]);
            history.commit(&patch);
        }
        let mut steps = 0;
        while history.undo().is_some() {
            steps += 1;
        }
        assert_eq!(steps, LIMIT);
    }
}
