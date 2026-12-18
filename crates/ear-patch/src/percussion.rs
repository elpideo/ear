//! Percussions du module « Percussions » : leurs noms, ceux de Strudel, et
//! des rythmes tout prêts écrits dans la mini-notation.

/// Une percussion, désignée dans le texte par un nom court.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Drum {
    /// Nom dans le texte, celui de Strudel.
    pub id: &'static str,
    pub label: &'static str,
    /// Note de la percussion dans la norme General MIDI.
    pub note: u8,
}

const fn drum(id: &'static str, label: &'static str, note: u8) -> Drum {
    Drum { id, label, note }
}

/// Percussions connues. Le moteur suit cet ordre.
pub const DRUMS: [Drum; 14] = [
    drum("bd", "grosse caisse", 36),
    drum("sd", "caisse claire", 38),
    drum("rim", "cercle de caisse claire", 37),
    drum("cp", "claquement de mains", 39),
    drum("hh", "charleston fermé", 42),
    drum("oh", "charleston ouvert", 46),
    drum("lt", "tom grave", 45),
    drum("mt", "tom médium", 47),
    drum("ht", "tom aigu", 50),
    drum("cr", "cymbale crash", 49),
    drum("rd", "cymbale ride", 51),
    drum("cb", "cloche à vache", 56),
    drum("sh", "shaker", 70),
    drum("tb", "tambourin", 54),
];

/// Nombre de variantes d'une percussion : `bd:0` à `bd:7`.
pub const DRUM_VARIANTS: u8 = 8;

/// Boîtes à rythmes imitées, dans l'ordre des valeurs du réglage `kit`.
pub const DRUM_KITS: &[&str] = &["808", "909"];

/// Batteries du module « Batterie MIDI », dans l'ordre des valeurs de son
/// réglage `kit` : celles qui suivent la liste des percussions de General
/// MIDI.
pub const MIDI_KITS: &[&str] = &[
    "Standard",
    "Salle",
    "Puissante",
    "Électronique",
    "TR-808",
    "Jazz",
    "Balais",
];

/// Notes des percussions de General MIDI, de la grosse caisse acoustique au
/// triangle ouvert.
pub const MIDI_DRUM_NOTES: std::ops::RangeInclusive<u8> = 35..=81;

/// Rythmes tout prêts : nom et texte. Le premier est celui d'un module neuf.
pub const RHYTHMS: &[(&str, &str)] = &[
    ("Rock", "[bd ~] sd [bd bd] sd,\nhh*8:v0.7"),
    ("House", "bd*4,\n[~ cp]*2,\n[~ oh]*4:v0.6"),
    (
        "Techno",
        "bd*4,\n[~ hh hh:v0.5 hh]*4:v0.7,\n~ cp ~ <cp [cp ~ ~ cp]>",
    ),
    (
        "Hip-hop",
        "[bd ~ ~ bd] sd [~ ~ bd ~] [sd ~ ~ bd:v0.6],\nhh*8:v0.6",
    ),
    (
        "Breakbeat",
        "[bd ~ bd ~] [sd ~ ~ sd:v0.4] [~ sd:v0.4 bd bd] [sd ~ ~ sd:v0.4],\nhh*8:v0.6",
    ),
    (
        "Trap",
        "[bd ~ ~ bd] [~ ~ bd ~] cp [~ ~ bd ~],\n[hh*4 hh*4 hh*6 <hh*8 [hh hh oh ~]>]:v0.6",
    ),
    (
        "Bossa nova",
        "[rim ~ ~ rim] [~ ~ rim ~] [~ ~ rim ~] [~ rim ~ ~],\n[bd ~ ~ bd:v0.6]*4,\nsh*16:v0.5",
    ),
    ("Tresillo", "bd(3,8),\n[~ cp]*2,\nhh*8:v0.6"),
    (
        "Au hasard",
        "bd [~ bd?] sd [bd? sd:v0.4?],\nhh*16?0.3:v0.6,\n<~ ~ ~ [~ lt mt ht]>",
    ),
];

/// Percussion de nom `id`.
pub fn drum_by_id(id: &str) -> Option<&'static Drum> {
    DRUMS.iter().find(|drum| drum.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_percussion;

    fn hits(text: &str) -> Vec<(f64, u8)> {
        let pattern = parse_percussion(text, 0).unwrap();
        pattern.notes.iter().map(|n| (n.start, n.note)).collect()
    }

    #[test]
    fn drums_are_named_as_in_strudel() {
        assert_eq!(hits("bd sd"), [(0.0, 36), (2.0, 38)]);
        assert_eq!(
            hits("bd [~ hh]*2, oh"),
            [(0.0, 36), (0.0, 46), (2.5, 42), (3.5, 42)]
        );
        assert_eq!(hits("bd(3,8)").len(), 3);
        for drum in DRUMS {
            assert_eq!(hits(drum.id), [(0.0, drum.note)]);
            assert_eq!(DRUMS.iter().filter(|d| d.note == drum.note).count(), 1);
        }
    }

    #[test]
    fn a_hit_has_a_velocity_a_decay_and_a_variant() {
        let pattern = parse_percussion("bd:3:v0.5 [sd hh:d2]:d0.3 cp*2:1", 0).unwrap();
        let shape: Vec<(f32, [f32; 3])> = pattern
            .notes
            .iter()
            .map(|n| (n.velocity, n.controls))
            .collect();
        assert_eq!(
            shape,
            [
                (0.5, [3.0, 1.0, 0.0]),
                (1.0, [0.0, 0.3, 0.0]),
                (1.0, [0.0, 2.0, 0.0]),
                (1.0, [1.0, 1.0, 0.0]),
                (1.0, [1.0, 1.0, 0.0]),
            ]
        );
        // La durée règle la résonance : le coup garde sa place dans le texte.
        assert!(pattern.notes[1].length > 0.6);
    }

    #[test]
    fn notes_are_not_drums() {
        let error = |text: &str| parse_percussion(text, 0).unwrap_err();
        let e = error("bd c3");
        assert_eq!(e.span, 3..5);
        assert!(e.message.contains("« c3 »") && e.message.contains("bd"));
        for bad in ["60", "bd2", "bdx", "bd:8", "bd:x1", "bd sd:", "bd [sd"] {
            assert!(parse_percussion(bad, 0).is_err(), "{bad}");
        }
        // Et l'inverse : le Motif n'a ni percussions ni variantes.
        assert!(crate::parse_pattern("sd", 0).is_err());
        assert!(crate::parse_pattern("c3:2", 0).is_err());
    }

    #[test]
    fn every_ready_made_rhythm_is_valid() {
        for (name, text) in RHYTHMS {
            let pattern = parse_percussion(text, 0);
            assert!(
                pattern.as_ref().is_ok_and(|p| p.notes.len() > 4),
                "{name} : {:?}",
                pattern.err()
            );
        }
    }
}
