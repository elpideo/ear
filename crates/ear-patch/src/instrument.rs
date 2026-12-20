//! Instruments de General MIDI, la liste commune à tous les synthétiseurs et
//! claviers MIDI : 128 programmes, en familles de huit.

/// Instruments, dans l'ordre des programmes de General MIDI (le premier,
/// numéro 1 pour un musicien, a le rang 0).
pub const INSTRUMENTS: &[&str] = &[
    // Pianos.
    "Piano à queue",
    "Piano brillant",
    "Piano électro-acoustique",
    "Piano bastringue",
    "Piano électrique à lames",
    "Piano électrique FM",
    "Clavecin",
    "Clavinet",
    // Percussions à clavier.
    "Célesta",
    "Glockenspiel",
    "Boîte à musique",
    "Vibraphone",
    "Marimba",
    "Xylophone",
    "Cloches tubulaires",
    "Tympanon",
    // Orgues.
    "Orgue à tirettes",
    "Orgue percussif",
    "Orgue rock",
    "Orgue d'église",
    "Harmonium",
    "Accordéon",
    "Harmonica",
    "Bandonéon",
    // Guitares.
    "Guitare nylon",
    "Guitare folk",
    "Guitare jazz",
    "Guitare claire",
    "Guitare étouffée",
    "Guitare saturée",
    "Guitare distorsion",
    "Harmoniques de guitare",
    // Basses.
    "Contrebasse jazz",
    "Basse aux doigts",
    "Basse au médiator",
    "Basse fretless",
    "Basse slap",
    "Basse pop",
    "Basse synthé 1",
    "Basse synthé 2",
    // Cordes.
    "Violon",
    "Alto",
    "Violoncelle",
    "Contrebasse à l'archet",
    "Cordes trémolo",
    "Cordes pizzicato",
    "Harpe",
    "Timbales",
    // Ensembles.
    "Cordes rapides",
    "Cordes lentes",
    "Cordes synthé 1",
    "Cordes synthé 2",
    "Chœur « ah »",
    "Voix « ou »",
    "Voix synthé",
    "Coup d'orchestre",
    // Cuivres.
    "Trompette",
    "Trombone",
    "Tuba",
    "Trompette bouchée",
    "Cors d'harmonie",
    "Section de cuivres",
    "Cuivres synthé 1",
    "Cuivres synthé 2",
    // Anches.
    "Saxophone soprano",
    "Saxophone alto",
    "Saxophone ténor",
    "Saxophone baryton",
    "Hautbois",
    "Cor anglais",
    "Basson",
    "Clarinette",
    // Flûtes.
    "Piccolo",
    "Flûte traversière",
    "Flûte à bec",
    "Flûte de Pan",
    "Bouteille soufflée",
    "Shakuhachi",
    "Sifflet",
    "Ocarina",
    // Synthés solo.
    "Solo carré",
    "Solo scie",
    "Solo calliope",
    "Solo soufflé",
    "Solo charang",
    "Solo voix",
    "Solo quintes",
    "Solo et basse",
    // Nappes de synthé.
    "Nappe fantaisie",
    "Nappe chaude",
    "Polysynthé",
    "Nappe voix",
    "Nappe verre frotté",
    "Nappe métallique",
    "Nappe halo",
    "Nappe balayée",
    // Effets de synthé.
    "Pluie de glace",
    "Bande originale",
    "Cristal",
    "Atmosphère",
    "Brillance",
    "Gobelins",
    "Gouttes d'écho",
    "Thème stellaire",
    // Instruments du monde.
    "Sitar",
    "Banjo",
    "Shamisen",
    "Koto",
    "Kalimba",
    "Cornemuse",
    "Violon folk",
    "Shehnai",
    // Percussions.
    "Clochette",
    "Agogo",
    "Tambour d'acier",
    "Wood-block",
    "Taïko",
    "Tom mélodique",
    "Tambour synthé",
    "Cymbale inversée",
    // Bruitages.
    "Frette de guitare",
    "Souffle",
    "Bord de mer",
    "Chant d'oiseau",
    "Téléphone",
    "Hélicoptère",
    "Applaudissements",
    "Coup de feu",
];

/// Familles d'instruments, de huit programmes chacune.
pub const INSTRUMENT_FAMILIES: &[&str] = &[
    "Pianos",
    "Percussions à clavier",
    "Orgues",
    "Guitares",
    "Basses",
    "Cordes",
    "Ensembles",
    "Cuivres",
    "Anches",
    "Flûtes",
    "Synthés solo",
    "Nappes de synthé",
    "Effets de synthé",
    "Instruments du monde",
    "Percussions",
    "Bruitages",
];

/// Sons qui jouent une phrase écoutée seule (voir
/// [`crate::Patch::audition`]) : les instruments, puis les boîtes à rythmes
/// du module « Percussions », dans l'ordre de [`crate::DRUM_KITS`].
pub const PHRASE_SOUNDS: &[&str] = &{
    let mut sounds = [""; 130];
    let mut rank = 0;
    while rank < INSTRUMENTS.len() {
        sounds[rank] = INSTRUMENTS[rank];
        rank += 1;
    }
    sounds[128] = "Percussions 808";
    sounds[129] = "Percussions 909";
    sounds
};

/// Instruments d'une famille : leur rang et leur nom.
pub fn instrument_family(family: usize) -> impl Iterator<Item = (usize, &'static str)> {
    INSTRUMENTS
        .iter()
        .copied()
        .enumerate()
        .skip(8 * family)
        .take(8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_complete_and_names_are_distinct() {
        assert_eq!(INSTRUMENTS.len(), 128);
        assert_eq!(INSTRUMENT_FAMILIES.len(), 16);
        // Le format script désigne un instrument par son nom.
        let names: std::collections::HashSet<String> =
            INSTRUMENTS.iter().map(|name| name.to_lowercase()).collect();
        assert_eq!(names.len(), 128);
        assert_eq!(instrument_family(5).next(), Some((40, "Violon")));
        // Les sons d'une phrase écoutée : les mêmes, puis une boîte à
        // rythmes par choix du module « Percussions ».
        assert_eq!(PHRASE_SOUNDS[..128], *INSTRUMENTS);
        let kits: Vec<String> = crate::DRUM_KITS
            .iter()
            .map(|kit| format!("Percussions {kit}"))
            .collect();
        assert_eq!(PHRASE_SOUNDS[128..], kits);
    }
}
