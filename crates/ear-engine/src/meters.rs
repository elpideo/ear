//! Mesures remontées du moteur vers l'interface : niveau de chaque sortie
//! de module, et traces des oscilloscopes.
//!
//! Le moteur écrit dans des cases atomiques, l'interface les lit : aucun
//! verrou, aucune allocation, et une lecture légèrement décalée est sans
//! conséquence pour un affichage.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use ear_patch::{ModuleKind, Patch, PatchError};

use crate::flatten::{FlatId, flatten};

/// Nombre de sorties dont le niveau est mesuré.
pub const METER_SLOTS: usize = 512;
/// Nombre d'oscilloscopes affichables.
pub const SCOPE_SLOTS: usize = 4;
/// Nombre de points d'une trace d'oscilloscope.
pub const SCOPE_POINTS: usize = 256;

/// Cases partagées entre le moteur et l'interface.
pub struct MeterBank {
    levels: Vec<AtomicU32>,
    scopes: Vec<AtomicU32>,
    /// Prochain point écrit de chaque oscilloscope.
    scope_heads: Vec<AtomicUsize>,
}

impl Default for MeterBank {
    fn default() -> Self {
        let zeros = |count| (0..count).map(|_| AtomicU32::new(0)).collect();
        Self {
            levels: zeros(METER_SLOTS),
            scopes: zeros(SCOPE_SLOTS * SCOPE_POINTS),
            scope_heads: (0..SCOPE_SLOTS).map(|_| AtomicUsize::new(0)).collect(),
        }
    }
}

impl MeterBank {
    pub(crate) fn set_level(&self, slot: usize, level: f32) {
        if let Some(cell) = self.levels.get(slot) {
            cell.store(level.to_bits(), Ordering::Relaxed);
        }
    }

    /// Niveau crête récent de la sortie `slot`.
    pub fn level(&self, slot: usize) -> f32 {
        self.levels
            .get(slot)
            .map_or(0.0, |cell| f32::from_bits(cell.load(Ordering::Relaxed)))
    }

    pub(crate) fn push_scope(&self, scope: usize, value: f32) {
        let Some(head) = self.scope_heads.get(scope) else {
            return;
        };
        let position = head.load(Ordering::Relaxed) % SCOPE_POINTS;
        self.scopes[scope * SCOPE_POINTS + position].store(value.to_bits(), Ordering::Relaxed);
        head.store((position + 1) % SCOPE_POINTS, Ordering::Relaxed);
    }

    /// Trace de l'oscilloscope `scope`, du point le plus ancien au plus
    /// récent.
    pub fn scope(&self, scope: usize) -> Vec<f32> {
        let Some(head) = self.scope_heads.get(scope) else {
            return Vec::new();
        };
        let head = head.load(Ordering::Relaxed) % SCOPE_POINTS;
        (0..SCOPE_POINTS)
            .map(|i| {
                let cell = &self.scopes[scope * SCOPE_POINTS + (head + i) % SCOPE_POINTS];
                f32::from_bits(cell.load(Ordering::Relaxed))
            })
            .collect()
    }

    /// Remet tout à zéro.
    pub fn clear(&self) {
        for cell in self.levels.iter().chain(&self.scopes) {
            cell.store(0, Ordering::Relaxed);
        }
    }
}

/// Où lire, dans une [`MeterBank`], les mesures d'un patch compilé.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeterLayout {
    /// Case du niveau de chaque sortie : (module, rang de la sortie).
    levels: HashMap<(FlatId, usize), usize>,
    /// Rang de l'oscilloscope de chaque module « Oscilloscope ».
    scopes: HashMap<FlatId, usize>,
}

impl MeterLayout {
    /// Case du niveau de la sortie `output` du module `id`.
    pub fn level_slot(&self, id: FlatId, output: usize) -> Option<usize> {
        self.levels.get(&(id, output)).copied()
    }

    /// Rang de l'oscilloscope du module `id`.
    pub fn scope_slot(&self, id: FlatId) -> Option<usize> {
        self.scopes.get(&id).copied()
    }
}

/// Répartition des mesures d'un patch, identique à celle que suit le graphe
/// compilé du même patch.
pub fn meter_layout(patch: &Patch) -> Result<MeterLayout, PatchError> {
    let mut layout = MeterLayout::default();
    let mut next_level = 0;
    let mut next_scope = 0;
    for node in flatten(patch)? {
        for output in 0..node.node.kind.outputs().len() {
            if next_level < METER_SLOTS {
                layout.levels.insert((node.id, output), next_level);
            }
            next_level += 1;
        }
        if node.node.kind == ModuleKind::Scope {
            if next_scope < SCOPE_SLOTS {
                layout.scopes.insert(node.id, next_scope);
            }
            next_scope += 1;
        }
    }
    Ok(layout)
}
