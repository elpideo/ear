//! Ce qu'une « Bande son » joue de son fichier : où elle commence, combien
//! de temps, et ses fondus.

use crate::Node;

/// Partie jouée d'un fichier son, en secondes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SoundRegion {
    /// Silence laissé avant le son.
    pub lead: f64,
    /// Début du son dans le fichier.
    pub skip: f64,
    /// Durée jouée du fichier.
    pub length: f64,
    pub fade_in: f64,
    pub fade_out: f64,
    /// Arrivé à la fin, le tout reprend.
    pub looped: bool,
}

impl SoundRegion {
    /// Durée du tout : le silence, puis le son.
    pub fn total(&self) -> f64 {
        self.lead + self.length
    }

    /// Fin de la partie jouée, dans le fichier.
    pub fn end(&self) -> f64 {
        self.skip + self.length
    }

    /// Volume à l'instant `at`, compté depuis le début du silence : zéro
    /// avant le son et après lui, et les fondus entre les deux.
    pub fn gain(&self, at: f64) -> f32 {
        let inside = at - self.lead;
        if inside < 0.0 || inside >= self.length {
            return 0.0;
        }
        let rise = match self.fade_in > 0.0 {
            true => inside / self.fade_in,
            false => 1.0,
        };
        let fall = match self.fade_out > 0.0 {
            true => (self.length - inside) / self.fade_out,
            false => 1.0,
        };
        rise.min(fall).clamp(0.0, 1.0) as f32
    }

    /// Instant du fichier joué à l'instant `at`, compté depuis le début du
    /// silence.
    pub fn file_time(&self, at: f64) -> f64 {
        self.skip + at - self.lead
    }
}

impl crate::Patch {
    /// Le module `id` de ce niveau a sa piste dans le morceau pour le son
    /// qu'il joue : une « Bande son » toujours, un micro une fois sa prise
    /// faite, un enregistreur dès qu'un câble part de lui.
    pub fn plays_sound(&self, id: crate::NodeId) -> bool {
        let Some(node) = self.node(id) else {
            return false;
        };
        match node.kind {
            crate::ModuleKind::Microphone => node.sample.is_some(),
            crate::ModuleKind::Recorder => self.cables().iter().any(|c| c.from.node == id),
            kind => kind.plays_sound(),
        }
    }
}

impl Node {
    /// Partie de son fichier que joue une « Bande son », ou un module qui
    /// rejoue ce qu'il a enregistré ; `None` pour un autre module. `file` : la durée du fichier, quand on la connaît ; la
    /// partie jouée n'en sort pas. Sans elle, une durée réglée à zéro (tout
    /// le fichier) reste nulle.
    pub fn sound_region(&self, file: Option<f64>) -> Option<SoundRegion> {
        if !self.kind.plays_sound() {
            return None;
        }
        let param = |id: &str| f64::from(self.param(id).unwrap_or(0.0));
        let offset = param("offset");
        let skip = offset.max(0.0);
        let wanted = param("length").max(0.0);
        let length = match file {
            Some(file) => {
                let left = (file - skip).max(0.0);
                if wanted > 0.0 { wanted.min(left) } else { left }
            }
            None => wanted,
        };
        Some(SoundRegion {
            lead: (-offset).max(0.0),
            skip,
            length,
            fade_in: param("fade_in").clamp(0.0, length),
            fade_out: param("fade_out").clamp(0.0, length),
            looped: param("loop") >= 0.5,
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::{ModuleKind, Patch};

    #[test]
    fn a_microphone_and_a_recorder_replay_their_take_like_a_soundtrack() {
        use crate::PortRef;
        let mut patch = Patch::new();
        let mic = patch.add_node(ModuleKind::Microphone, [0.0, 0.0]);
        let recorder = patch.add_node(ModuleKind::Recorder, [0.0, 0.0]);
        let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
        // Les réglages et les départs d'une bande son.
        for id in [mic, recorder] {
            let node = patch.node(id).unwrap();
            assert!(node.kind.takes_cues());
            assert_eq!(node.sound_region(Some(10.0)).unwrap().total(), 10.0);
        }
        // Le micro a sa piste une fois sa prise faite ; l'enregistreur, dès
        // qu'un câble part de lui.
        assert!(!patch.plays_sound(mic) && !patch.plays_sound(recorder));
        patch
            .set_sample(mic, Some("/prises/voix.wav".into()))
            .unwrap();
        patch
            .connect(PortRef::new(recorder, "out"), PortRef::new(out, "in"))
            .unwrap();
        assert!(patch.plays_sound(mic) && patch.plays_sound(recorder));
        assert!(!patch.plays_sound(out));
    }

    #[test]
    fn an_older_recorder_keeps_the_length_of_its_render() {
        let mut patch = Patch::new();
        let recorder = patch.add_node(ModuleKind::Recorder, [0.0, 0.0]);
        let mut value = serde_json::to_value(&patch).unwrap();
        value["version"] = 20.into();
        value["nodes"][0]["params"] = serde_json::json!({ "length": 45.0 });
        let read: Patch = serde_json::from_value(value).unwrap();
        let node = read.node(recorder).unwrap();
        // La durée du rendu a changé de nom : « Durée » dit ce qui est joué.
        assert_eq!(node.param("render"), Some(45.0));
        assert_eq!(node.param("length"), Some(0.0));
    }

    #[test]
    fn a_soundtrack_plays_a_part_of_its_file_with_fades() {
        let mut patch = Patch::new();
        let id = patch.add_node(ModuleKind::Soundtrack, [0.0, 0.0]);
        // Tout le fichier, dès que sa durée est connue.
        let node = |patch: &Patch| patch.node(id).unwrap().clone();
        assert_eq!(node(&patch).sound_region(None).unwrap().total(), 0.0);
        assert_eq!(node(&patch).sound_region(Some(10.0)).unwrap().total(), 10.0);
        // Deux secondes de silence, puis quatre secondes du début.
        patch.set_param(id, "offset", -2.0).unwrap();
        patch.set_param(id, "length", 4.0).unwrap();
        patch.set_param(id, "fade_in", 1.0).unwrap();
        patch.set_param(id, "fade_out", 2.0).unwrap();
        let region = node(&patch).sound_region(Some(10.0)).unwrap();
        assert_eq!((region.lead, region.skip, region.total()), (2.0, 0.0, 6.0));
        let gains = [1.0, 2.5, 3.5, 5.0, 6.5].map(|at| region.gain(at));
        assert_eq!(gains, [0.0, 0.5, 1.0, 0.5, 0.0]);
        assert_eq!(region.file_time(3.0), 1.0);
        // À partir de la huitième seconde : il n'en reste que deux.
        patch.set_param(id, "offset", 8.0).unwrap();
        let region = node(&patch).sound_region(Some(10.0)).unwrap();
        assert_eq!((region.lead, region.skip, region.length), (0.0, 8.0, 2.0));
        assert_eq!(region.end(), 10.0);
        let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
        assert!(node(&patch).sound_region(None).is_some());
        assert!(patch.node(osc).unwrap().sound_region(None).is_none());
    }
}
