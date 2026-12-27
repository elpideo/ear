//! Ce qu'une « Bande son » joue de son fichier : où elle commence, combien
//! de temps, et ses fondus.

use crate::Node;

/// Partie jouée d'un fichier son, en secondes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoundRegion {
    /// Silence laissé avant le son.
    pub lead: f64,
    /// Début du son dans le fichier.
    pub skip: f64,
    /// Durée jouée du fichier, et ses fondus : comptés dans le fichier, ils
    /// passent plus ou moins vite selon la vitesse.
    pub length: f64,
    pub fade_in: f64,
    pub fade_out: f64,
    /// Arrivé à la fin, le tout reprend.
    pub looped: bool,
    /// Vitesse de lecture : à 2, le son dure deux fois moins longtemps.
    pub speed: f64,
}

impl Default for SoundRegion {
    fn default() -> Self {
        Self {
            lead: 0.0,
            skip: 0.0,
            length: 0.0,
            fade_in: 0.0,
            fade_out: 0.0,
            looped: false,
            speed: 1.0,
        }
    }
}

impl SoundRegion {
    /// Temps que met le son à passer, à sa vitesse.
    pub fn played(&self) -> f64 {
        self.length / self.speed
    }

    /// Durée du tout : le silence, puis le son.
    pub fn total(&self) -> f64 {
        self.lead + self.played()
    }

    /// Fin de la partie jouée, dans le fichier.
    pub fn end(&self) -> f64 {
        self.skip + self.length
    }

    /// Volume à l'instant `at`, compté depuis le début du silence : zéro
    /// avant le son et après lui, et les fondus entre les deux.
    pub fn gain(&self, at: f64) -> f32 {
        let inside = (at - self.lead) * self.speed;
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
        self.skip + (at - self.lead) * self.speed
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
            // Joué par des notes, le son n'a plus sa place dans le morceau.
            crate::ModuleKind::Sound => node.sample.is_some() && !self.sound_follows_notes(id),
            crate::ModuleKind::Recorder => self.cables().iter().any(|c| c.from.node == id),
            kind => kind.plays_sound(),
        }
    }
}

impl crate::Patch {
    /// Des notes jouent le module « Son » `id` de ce niveau : un câble
    /// arrive sur l'une de ses prises « Hauteur », « Gate » ou « Vélocité ».
    /// Il ne suit alors plus le morceau, et n'attend plus de départ.
    pub fn sound_follows_notes(&self, id: crate::NodeId) -> bool {
        let sound = self
            .node(id)
            .is_some_and(|node| node.kind == crate::ModuleKind::Sound);
        sound
            && self.cables().iter().any(|cable| {
                cable.to.node == id && crate::SOUND_NOTE_PORTS.contains(&cable.to.port.as_str())
            })
    }
}

impl Node {
    /// Le module écoute l'entrée audio : un micro, ou un module « Son »
    /// dont le réglage « Micro » est mis.
    pub fn listens(&self) -> bool {
        match self.kind {
            crate::ModuleKind::Sound => self.param("listen").is_some_and(|value| value >= 0.5),
            kind => kind.hears_input(),
        }
    }

    /// Nombre de canaux que le module donne à enregistrer ; `None` s'il
    /// n'enregistre rien : un module « Son » ne le fait que micro ouvert.
    pub fn recorded_channels(&self) -> Option<usize> {
        let channels = self.kind.recorded_channels()?;
        (self.kind != crate::ModuleKind::Sound || self.listens()).then_some(channels)
    }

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
            speed: Self::sound_speed(self.param("speed")),
        })
    }

    /// Vitesse de lecture d'après le réglage « Vitesse » : sans lui, ou
    /// hors de sa plage, celle du fichier.
    pub fn sound_speed(param: Option<f32>) -> f64 {
        match param {
            Some(speed) if speed.is_finite() && speed > 0.0 => f64::from(speed).clamp(0.25, 4.0),
            _ => 1.0,
        }
    }
}

#[cfg(test)]
mod sound_module {
    use crate::{ModuleKind, Patch, PortRef};

    #[test]
    fn a_sound_leaves_the_song_when_notes_play_it_and_records_with_its_microphone_open() {
        let mut patch = Patch::new();
        let sound = patch.add_node(ModuleKind::Sound, [0.0, 0.0]);
        let keys = patch.add_node(ModuleKind::Keyboard, [0.0, 300.0]);
        // Sans son, pas de piste ; avec, celle d'une bande son.
        assert!(!patch.plays_sound(sound));
        patch
            .set_sample(sound, Some("/tmp/pluie.wav".into()))
            .unwrap();
        assert!(patch.plays_sound(sound) && !patch.sound_follows_notes(sound));
        // Micro fermé d'office : il n'écoute ni n'enregistre.
        let node = |patch: &Patch| patch.node(sound).unwrap().clone();
        assert!(!node(&patch).listens());
        assert_eq!(node(&patch).recorded_channels(), None);
        patch.set_param(sound, "listen", 1.0).unwrap();
        assert!(node(&patch).listens());
        assert_eq!(node(&patch).recorded_channels(), Some(2));
        // Un câble sur une prise de notes : il quitte le morceau.
        patch
            .connect(
                PortRef::new(keys, "velocity"),
                PortRef::new(sound, "velocity"),
            )
            .unwrap();
        assert!(patch.sound_follows_notes(sound) && !patch.plays_sound(sound));
        // Un autre module branché de même reste ce qu'il est.
        assert!(!patch.sound_follows_notes(keys));
    }

    #[test]
    fn the_note_of_a_sound_is_heard_alone_on_a_piano() {
        let mut patch = Patch::new();
        patch.set_tempo(90.0);
        let audition = patch.note_audition(69).unwrap();
        assert_eq!(audition.patch.tempo(), 90.0);
        assert_eq!(audition.length, patch.bar());
        let player = audition.patch.nodes().iter();
        let player = player.clone().find(|n| n.kind == ModuleKind::Pattern);
        let played = player.unwrap().pattern_in(&audition.patch.form());
        let notes: Vec<u8> = played.notes.iter().map(|n| n.note).collect();
        assert_eq!(notes, [69]);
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
    fn a_faster_soundtrack_lasts_less_and_plays_the_same_part() {
        let mut patch = Patch::new();
        let track = patch.add_node(ModuleKind::Soundtrack, [0.0, 0.0]);
        for (param, value) in [
            ("offset", -1.0),
            ("length", 4.0),
            ("fade_out", 2.0),
            ("speed", 2.0),
        ] {
            patch.set_param(track, param, value).unwrap();
        }
        let node = patch.node(track).unwrap();
        let region = node.sound_region(Some(10.0)).unwrap();
        // Une seconde de silence, puis quatre secondes du fichier en deux.
        assert_eq!((region.played(), region.total()), (2.0, 3.0));
        assert_eq!(region.file_time(2.0), 2.0);
        // Le fondu, compté dans le fichier, passe deux fois plus vite.
        assert_eq!(region.gain(2.0), 1.0);
        assert_eq!(region.gain(2.5), 0.5);
        assert_eq!(region.gain(3.0), 0.0);
        // À 120, trois secondes : six temps sur la frise.
        assert_eq!(node.played_beats(&patch.form(), 120.0), 6.0);
        // Sans le réglage, la vitesse du fichier.
        assert_eq!(crate::Node::sound_speed(None), 1.0);
    }

    #[test]
    fn a_cue_takes_effect_on_the_grain_chosen_for_the_module() {
        let mut patch = Patch::new();
        patch.set_tempo(120.0);
        let track = patch.add_node(ModuleKind::Soundtrack, [0.0, 0.0]);
        let filter = patch.add_node(ModuleKind::Filter, [0.0, 0.0]);
        patch.set_param(track, "cued", 1.0).unwrap();
        patch.set_param(track, "length", 0.6).unwrap();
        let form = patch.form();
        // D'office, la mesure : le son, de 1,2 temps, compte pour une mesure.
        let node = patch.node(track).unwrap();
        assert_eq!(node.cue_grain(4.0), 4.0);
        assert_eq!(node.played_beats(&form, 120.0), 4.0);
        // Au demi-temps : il compte pour trois demi-temps.
        patch.set_param(track, "grain", 1.0).unwrap();
        let node = patch.node(track).unwrap();
        assert_eq!(node.cue_grain(4.0), 0.5);
        assert_eq!(node.played_beats(&form, 120.0), 1.5);
        // Par quatre temps dans une mesure à trois : la mesure.
        patch.set_param(track, "grain", 4.0).unwrap();
        assert_eq!(patch.node(track).unwrap().cue_grain(3.0), 3.0);
        // Un module sans départ n'a pas de division.
        assert_eq!(patch.node(filter).unwrap().cue_grain(4.0), 4.0);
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
