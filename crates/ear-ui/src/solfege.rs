//! Page « Solfège » de l'aide : les signes d'une partition, dessinés, et la
//! façon d'écrire chacun dans un module « Motif ».
//!
//! Chaque exemple de motif est une mesure à quatre temps (ou plusieurs,
//! quand il le dit) ; les tests les relisent tous.

use egui::{Align, Color32, RichText, Sense, Ui, vec2};

use crate::engrave::{Accidental, Clef, Figure, PAPER, SPACE, Sketch};

/// Ce qu'on écrit pour un signe.
pub(crate) enum Code {
    None,
    /// Le texte d'un module « Motif ».
    Motif(&'static str),
    /// Le programme d'un module « Tempo ».
    Tempo(&'static str),
}

/// Un signe : son dessin, son nom, ce qu'il demande et ce qu'on en écrit.
pub(crate) struct Sign {
    pub name: &'static str,
    /// Taille du dessin, en interlignes.
    size: (f32, f32),
    pub text: &'static str,
    pub code: Code,
    draw: fn(&mut Sketch),
}

pub(crate) struct Section {
    pub title: &'static str,
    intro: &'static str,
    pub signs: &'static [Sign],
}

/// Dessin d'une portée, et de deux.
const ONE: f32 = 11.0;
const TWO: f32 = 19.0;

/// Nuances : le signe, son nom, sa vélocité.
pub(crate) const DYNAMICS: [(&str, &str, &str); 8] = [
    ("ppp", "pianississimo : à peine audible", "0.15"),
    ("pp", "pianissimo : très doux", "0.25"),
    ("p", "piano : doux", "0.4"),
    ("mp", "mezzo piano : moyennement doux", "0.55"),
    ("mf", "mezzo forte : moyennement fort", "0.7"),
    ("f", "forte : fort", "0.85"),
    ("ff", "fortissimo : très fort", "0.95"),
    ("fff", "fortississimo : le plus fort", "1"),
];

/// Portée en clé de sol, prête à recevoir des notes après l'abscisse 5.
fn treble(s: &mut Sketch) {
    s.staff();
    s.clef(Clef::Treble, 2.8);
}

fn bass(s: &mut Sketch) {
    s.staff();
    s.clef(Clef::Bass, 2.8);
}

/// Les deux portées du piano.
fn grand(s: &mut Sketch) {
    for (staff, clef) in [(0, Clef::Treble), (1, Clef::Bass)] {
        s.on(staff).staff();
        s.clef(clef, 4.0);
    }
    s.brace(1.4);
}

/// Des notes nommées, pour lire une portée.
fn named(s: &mut Sketch, first: i32, names: &[&str]) {
    for (i, name) in names.iter().enumerate() {
        let x = 6.5 + i as f32 * 3.0;
        s.note(x, first + i as i32, Figure::Quarter);
        s.label(x, -6.5, name);
    }
}

pub(crate) const SECTIONS: &[Section] = &[
    Section {
        title: "La méthode",
        intro: "Posez un module « Motif » par main, réglez le tempo et la mesure dans la \
                barre du haut, et reliez les trois sorties « Hauteur », « Gate » et \
                « Vélocité » à un « Instrument ». Dans le motif, les mesures se suivent \
                entre « < » et « > », et chacune tient dans ses propres crochets « [ ] ». \
                Comptez en croches : à quatre temps, les durées d'une mesure font 8.",
        signs: &[
            Sign {
                name: "Une mesure, un groupe entre crochets",
                size: (34.0, ONE),
                text: "Une note sans « @ » vaut une croche quand la mesure en compte huit ; \
                       « @2 » une noire, « @4 » une blanche. Ici 2 + 1 + 1 + 4 = 8. Sans les \
                       crochets, chaque note prendrait une mesure entière. « // » note le \
                       numéro de la mesure.",
                code: Code::Motif("<\n  [c5@2 d5 e5 g5@4] // 1\n  [f5@4 ~@4] // 2\n>"),
                draw: |s| {
                    treble(s);
                    s.time(6.5, 4, 4);
                    s.note(10.0, 5, Figure::Quarter);
                    s.beamed(&[(14.0, 6), (17.0, 7)], 1);
                    s.note(21.0, 9, Figure::Half);
                    s.bar(25.0);
                    s.note(28.0, 8, Figure::Half);
                    s.rest(Figure::Half, 31.5);
                },
            },
            Sign {
                name: "L'accolade : les deux mains du piano",
                size: (26.0, TWO),
                text: "Les deux portées réunies se jouent ensemble : celle du haut par la \
                       main droite, celle du bas par la gauche. Faites un motif par main, \
                       nommés « Main droite » et « Main gauche », avec autant de mesures l'un \
                       que l'autre.",
                code: Code::None,
                draw: |s| {
                    grand(s);
                    s.on(0).note(10.0, 7, Figure::Whole);
                    s.on(1).chord(10.0, &[3, 5, 7], Figure::Whole);
                    s.on(0).bar(15.0);
                    s.on(1).bar(15.0);
                },
            },
        ],
    },
    Section {
        title: "La portée et le nom des notes",
        intro: "Plus une note est haute sur la portée, plus elle est aiguë : une ligne, un \
                interligne, et ainsi de suite dans l'ordre des lettres. Ear nomme les notes \
                à l'anglaise : c d e f g a b pour do ré mi fa sol la si, suivies de \
                l'octave. « c4 » est le do du milieu du piano.",
        signs: &[
            Sign {
                name: "Clé de sol",
                size: (43.0, 13.0),
                text: "Elle s'enroule autour de la deuxième ligne, celle du sol (g4). Main \
                       droite, le plus souvent. Sur les lignes, de bas en haut : e4 g4 b4 d5 \
                       f5 ; dans les interlignes : f4 a4 c5 e5.",
                code: Code::Motif("[c4 d4 e4 f4 g4 a4 b4 c5]"),
                draw: |s| {
                    treble(s);
                    named(
                        s,
                        -2,
                        &[
                            "c4", "d4", "e4", "f4", "g4", "a4", "b4", "c5", "d5", "e5", "f5", "g5",
                        ],
                    );
                },
            },
            Sign {
                name: "Clé de fa",
                size: (43.0, 13.0),
                text: "Ses deux points encadrent la quatrième ligne, celle du fa (f3). Main \
                       gauche. Sur les lignes : g2 b2 d3 f3 a3 ; dans les interlignes : a2 c3 \
                       e3 g3.",
                code: Code::Motif("[c3 d3 e3 f3 g3 a3 b3 c4]"),
                draw: |s| {
                    bass(s);
                    named(
                        s,
                        -2,
                        &[
                            "e2", "f2", "g2", "a2", "b2", "c3", "d3", "e3", "f3", "g3", "a3", "b3",
                        ],
                    );
                },
            },
            Sign {
                name: "Lignes supplémentaires et do central",
                size: (26.0, TWO),
                text: "Au-dessus ou au-dessous de la portée, de petites lignes continuent \
                       l'alphabet. Le do central (c4) s'écrit sur la première ligne ajoutée \
                       sous la clé de sol, ou au-dessus de la clé de fa : c'est la même \
                       touche.",
                code: Code::Motif("[c4@4 c4@4]"),
                draw: |s| {
                    grand(s);
                    s.on(0).note(10.0, -2, Figure::Half);
                    s.label(10.0, -5.5, "c4");
                    s.on(1).note_stem(17.0, 10, Figure::Half, false);
                    s.label(21.0, 10.0, "c4");
                },
            },
            Sign {
                name: "Hampes, crochets et barres",
                size: (30.0, ONE),
                text: "La hampe est le trait vertical d'une note ; elle monte ou descend \
                       selon la place, ce qui ne change rien au son. Des croches voisines \
                       échangent leurs crochets contre une barre commune : c'est la même \
                       chose.",
                code: Code::Motif("[c5 d5 e5 f5 g5 f5 e5 d5]"),
                draw: |s| {
                    treble(s);
                    s.note(8.0, 5, Figure::Eighth);
                    s.note(12.0, 6, Figure::Eighth);
                    s.beamed(&[(17.0, 7), (20.0, 8)], 1);
                    s.beamed(&[(23.5, 2), (26.5, 1)], 1);
                },
            },
            Sign {
                name: "Barre de mesure, numéro et barre finale",
                size: (30.0, ONE),
                text: "Un trait vertical sépare deux mesures. Le petit chiffre au début d'une \
                       ligne est le numéro de sa première mesure : reportez-le en « // » pour \
                       vous y retrouver. Deux traits dont un épais : le morceau est fini.",
                code: Code::Motif("<\n  [c5] // 9\n  [e5] // 10\n>"),
                draw: |s| {
                    treble(s);
                    s.label(1.5, 11.0, "9");
                    s.note(10.0, 5, Figure::Whole);
                    s.bar(16.0);
                    s.note(21.0, 7, Figure::Whole);
                    s.final_bar(28.8);
                },
            },
        ],
    },
    Section {
        title: "Dièses, bémols et armure",
        intro: "Une altération déplace la note d'un demi-ton. Dans le motif, elle se colle \
                à la lettre, avant l'octave.",
        signs: &[
            Sign {
                name: "Dièse",
                size: (18.0, ONE),
                text: "Un demi-ton plus haut : « # » (ou « s ») après la lettre.",
                code: Code::Motif("[c#5@4 f#5@4]"),
                draw: |s| {
                    treble(s);
                    s.accidental(Accidental::Sharp, 8.0, 5);
                    s.note(10.5, 5, Figure::Half);
                },
            },
            Sign {
                name: "Bémol",
                size: (18.0, ONE),
                text: "Un demi-ton plus bas : « b » après la lettre. « bb4 » est un si bémol.",
                code: Code::Motif("[eb5@4 bb4@4]"),
                draw: |s| {
                    treble(s);
                    s.accidental(Accidental::Flat, 8.0, 7);
                    s.note(10.5, 7, Figure::Half);
                },
            },
            Sign {
                name: "Bécarre",
                size: (18.0, ONE),
                text: "Il annule un dièse ou un bémol : écrivez la lettre seule.",
                code: Code::Motif("[bb4@4 b4@4]"),
                draw: |s| {
                    treble(s);
                    s.accidental(Accidental::Natural, 8.0, 4);
                    s.note(10.5, 4, Figure::Half);
                },
            },
            Sign {
                name: "Armure (à la clé)",
                size: (18.0, ONE),
                text: "Les dièses ou bémols placés juste après la clé valent pour tout le \
                       morceau, à toutes les octaves : avec un bémol sur la ligne du si, \
                       chaque si s'écrit « bb ». Les bémols arrivent dans l'ordre si, mi, la, \
                       ré, sol, do, fa ; les dièses dans l'ordre fa, do, sol, ré, la, mi, si.",
                code: Code::Motif("[bb4@2 d5@2 f5@2 bb5@2]"),
                draw: |s| {
                    treble(s);
                    s.key(Clef::Treble, Accidental::Flat, 1, 6.5);
                    s.time(10.5, 4, 4);
                },
            },
            Sign {
                name: "Altération dans la mesure",
                size: (28.0, ONE),
                text: "Un dièse ou un bémol écrit devant une note vaut aussi pour les notes \
                       de même hauteur qui la suivent, jusqu'à la barre de mesure. Ici les \
                       deux premiers fa sont des dièses, le troisième non.",
                code: Code::Motif("<\n  [f#5@4 f#5@4]\n  [f5]\n>"),
                draw: |s| {
                    treble(s);
                    s.accidental(Accidental::Sharp, 7.0, 8);
                    s.note(9.5, 8, Figure::Half);
                    s.note(14.5, 8, Figure::Half);
                    s.bar(18.5);
                    s.note(22.0, 8, Figure::Whole);
                },
            },
            Sign {
                name: "Altération entre parenthèses",
                size: (18.0, ONE),
                text: "Un rappel : la note a déjà cette hauteur, le graveur le précise pour \
                       éviter le doute. Écrivez-la comme indiqué.",
                code: Code::Motif("[c5]"),
                draw: |s| {
                    treble(s);
                    s.label(6.5, 5.0, "(");
                    s.accidental(Accidental::Natural, 8.2, 5);
                    s.label(9.8, 5.0, ")");
                    s.note(12.5, 5, Figure::Whole);
                },
            },
            Sign {
                name: "Double dièse et double bémol",
                size: (22.0, ONE),
                text: "Deux demi-tons vers le haut ou vers le bas : doublez le signe.",
                code: Code::Motif("[f##5@4 bbb4@4]"),
                draw: |s| {
                    treble(s);
                    s.accidental(Accidental::DoubleSharp, 7.5, 8);
                    s.note(10.0, 8, Figure::Half);
                    s.accidental(Accidental::DoubleFlat, 15.0, 4);
                    s.note(18.0, 4, Figure::Half);
                },
            },
            Sign {
                name: "8va : à l'octave",
                size: (26.0, ONE),
                text: "« 8va » au-dessus : jouez une octave plus haut que ce qui est écrit \
                       (ajoutez 1 au chiffre) ; « 8vb » au-dessous : une octave plus bas.",
                code: Code::Motif("[c6@2 d6@2 e6@4]"),
                draw: |s| {
                    treble(s);
                    s.word(8.0, 11.5, "8va");
                    s.dashes(10.5, 23.0, 11.5);
                    s.note(9.5, 5, Figure::Quarter);
                    s.note(14.0, 6, Figure::Quarter);
                    s.note(19.0, 7, Figure::Half);
                },
            },
        ],
    },
    Section {
        title: "Les durées et les silences",
        intro: "La forme d'une note dit combien de temps elle dure. Chaque exemple remplit \
                une mesure à quatre temps : les « @ » s'y additionnent pour faire 8 croches.",
        signs: &[
            Sign {
                name: "Ronde : 4 temps",
                size: (16.0, ONE),
                text: "Toute la mesure : la note seule entre crochets (ou « @8 »).",
                code: Code::Motif("[c5]"),
                draw: |s| {
                    treble(s);
                    s.note(10.0, 5, Figure::Whole);
                },
            },
            Sign {
                name: "Blanche : 2 temps",
                size: (16.0, ONE),
                text: "« @4 » : la moitié de la mesure.",
                code: Code::Motif("[c5@4 e5@4]"),
                draw: |s| {
                    treble(s);
                    s.note(10.0, 5, Figure::Half);
                },
            },
            Sign {
                name: "Noire : 1 temps",
                size: (16.0, ONE),
                text: "« @2 ».",
                code: Code::Motif("[c5@2 d5@2 e5@2 f5@2]"),
                draw: |s| {
                    treble(s);
                    s.note(10.0, 5, Figure::Quarter);
                },
            },
            Sign {
                name: "Croche : un demi-temps",
                size: (16.0, ONE),
                text: "La note seule : c'est le pas de référence.",
                code: Code::Motif("[c5 d5 e5 f5 g5 a5 b5 c6]"),
                draw: |s| {
                    treble(s);
                    s.note(10.0, 5, Figure::Eighth);
                },
            },
            Sign {
                name: "Double croche : un quart de temps",
                size: (18.0, ONE),
                text: "Deux barres. Deux doubles croches tiennent dans la place d'une croche : \
                       mettez-les entre crochets.",
                code: Code::Motif("[[c5 d5] [e5 f5] g5@2 e5@4]"),
                draw: |s| {
                    treble(s);
                    s.beamed(&[(9.0, 5), (12.5, 6)], 2);
                },
            },
            Sign {
                name: "Triple croche : un huitième de temps",
                size: (22.0, ONE),
                text: "Trois barres : quatre dans la place d'une croche.",
                code: Code::Motif("[[c5 d5 e5 f5] g5 a5@2 g5@4]"),
                draw: |s| {
                    treble(s);
                    s.beamed(&[(9.0, 5), (12.0, 6), (15.0, 7), (18.0, 8)], 3);
                },
            },
            Sign {
                name: "Point : la moitié en plus",
                size: (26.0, ONE),
                text: "Un point à droite d'une note l'allonge de moitié : noire pointée « @3 », \
                       blanche pointée « @6 ». Croche pointée et double croche se partagent un \
                       temps : « [c5@3 d5]@2 ».",
                code: Code::Motif("<\n  [c5@3 d5 e5@4]\n  [g5@6 [c5@3 d5]@2]\n>"),
                draw: |s| {
                    treble(s);
                    s.note(8.0, 5, Figure::Quarter);
                    s.dot(8.0, 5);
                    s.note(12.0, 6, Figure::Eighth);
                    s.bar(15.0);
                    s.note(18.0, 9, Figure::Half);
                    s.dot(18.0, 9);
                },
            },
            Sign {
                name: "Pause et demi-pause",
                size: (22.0, ONE),
                text: "Silence d'une ronde (la pause pend sous la quatrième ligne ; elle vaut \
                       aussi toute une mesure vide) et d'une blanche (la demi-pause est posée \
                       sur la troisième) : « ~@8 » et « ~@4 ».",
                code: Code::Motif("<\n  [~]\n  [~@4 c5@4]\n>"),
                draw: |s| {
                    treble(s);
                    s.rest(Figure::Whole, 10.0);
                    s.bar(13.5);
                    s.rest(Figure::Half, 17.0);
                },
            },
            Sign {
                name: "Soupir, demi-soupir, quart de soupir",
                size: (24.0, ONE),
                text: "Silences d'une noire (« ~@2 »), d'une croche (« ~ ») et d'une double \
                       croche (« [~ c5] » : silence puis note).",
                code: Code::Motif("[~@2 c5@2 ~ d5 [~ e5] f5]"),
                draw: |s| {
                    treble(s);
                    s.rest(Figure::Quarter, 9.0);
                    s.rest(Figure::Eighth, 14.0);
                    s.rest(Figure::Sixteenth, 19.0);
                },
            },
            Sign {
                name: "Triolet : trois à la place de deux",
                size: (20.0, ONE),
                text: "Un « 3 » sur un groupe : trois notes égales dans la durée de deux. Trois \
                       croches en triolet valent une noire, donc « @2 ».",
                code: Code::Motif("[[c5 d5 e5]@2 f5@2 g5@4]"),
                draw: |s| {
                    treble(s);
                    s.beamed(&[(8.0, 5), (11.5, 6), (15.0, 7)], 1);
                    s.tuplet(8.0, 15.0, 11.0, 3);
                },
            },
            Sign {
                name: "Sextolet : six à la place de quatre",
                size: (26.0, ONE),
                text: "Même principe avec un « 6 » : six doubles croches dans un temps.",
                code: Code::Motif("[[c5 d5 e5 f5 g5 a5]@2 g5@2 c5@4]"),
                draw: |s| {
                    treble(s);
                    s.beamed(
                        &[
                            (8.0, 5),
                            (11.0, 6),
                            (14.0, 7),
                            (17.0, 8),
                            (20.0, 9),
                            (23.0, 10),
                        ],
                        2,
                    );
                    s.label(15.5, -2.5, "6");
                },
            },
            Sign {
                name: "Liaison de prolongation",
                size: (26.0, ONE),
                text: "Un arc entre deux notes de même hauteur : la seconde ne se rejoue pas, \
                       elle prolonge la première. Additionnez leurs durées. Par-dessus une \
                       barre, réunissez les deux mesures dans un groupe suivi de « @2 », \
                       entre « < > » : ses durées font alors 16.",
                code: Code::Motif("<[c5@2 d5@14]@2> // deux mesures"),
                draw: |s| {
                    treble(s);
                    s.note(8.0, 5, Figure::Quarter);
                    s.note(12.0, 6, Figure::Half);
                    s.dot(12.0, 6);
                    s.bar(17.0);
                    s.note(21.0, 6, Figure::Whole);
                    let from = s.at(12.5, 4.5);
                    let to = s.at(20.5, 4.5);
                    s.slur(from, to, false);
                },
            },
        ],
    },
    Section {
        title: "La mesure et le tempo",
        intro: "Les deux chiffres après l'armure disent combien une mesure compte de temps \
                (en haut) et quelle figure vaut un temps (en bas : 2 la blanche, 4 la \
                noire, 8 la croche). Réglez la même mesure avec le bouton « 4/4 » d'Ear.",
        signs: &[
            Sign {
                name: "4/4, ou le signe C",
                size: (14.0, ONE),
                text: "Quatre noires, soit 8 croches. « C » veut dire la même chose ; « C » \
                       barré veut dire 2/2 : deux blanches, 8 croches encore.",
                code: Code::Motif("[c5@2 d5@2 e5@2 f5@2]"),
                draw: |s| {
                    treble(s);
                    s.time(7.0, 4, 4);
                    s.text(s.at(11.5, 4.0), "C", 3.4, false, true);
                },
            },
            Sign {
                name: "3/4 et 2/4",
                size: (18.0, ONE),
                text: "Trois noires (6 croches), ou deux (4 croches).",
                code: Code::Motif("[c5@2 e5@2 g5@2] // 3/4 : 6 croches"),
                draw: |s| {
                    treble(s);
                    s.time(7.5, 3, 4);
                    s.time(12.0, 2, 4);
                },
            },
            Sign {
                name: "6/8",
                size: (14.0, ONE),
                text: "Six croches en deux fois trois. Un « ♩. = 60 » (noire pointée) se règle \
                       dans Ear à 90, car son tempo compte les noires.",
                code: Code::Motif("[c5 d5 e5 g5@3] // 6 croches"),
                draw: |s| {
                    treble(s);
                    s.time(8.0, 6, 8);
                },
            },
            Sign {
                name: "Levée (anacrouse)",
                size: (24.0, ONE),
                text: "Une première mesure incomplète. Dans Ear, complétez-la par un silence au \
                       début.",
                code: Code::Motif("<\n  [~@6 g4 b4]\n  [c5]\n>"),
                draw: |s| {
                    treble(s);
                    s.time(7.0, 4, 4);
                    s.beamed(&[(10.5, 2), (13.5, 4)], 1);
                    s.bar(17.0);
                    s.note(20.5, 5, Figure::Whole);
                },
            },
            Sign {
                name: "Indication de tempo : ♩ = 75",
                size: (20.0, ONE),
                text: "75 noires par minute : réglez le bouton « bpm » d'Ear sur 75. Sans \
                       chiffre, un mot italien en donne l'ordre de grandeur : Largo 50, Adagio \
                       70, Andante 90, Moderato 110, Allegro 130, Presto 180.",
                code: Code::Tempo("75"),
                draw: |s| {
                    s.note_stem(5.0, 1, Figure::Quarter, true);
                    s.text(s.at(11.0, 3.0), "= 75", 2.4, false, false);
                },
            },
        ],
    },
    Section {
        title: "Plusieurs notes à la fois",
        intro: "Entre crochets, la virgule sépare des couches qui jouent en même temps.",
        signs: &[
            Sign {
                name: "Accord : des notes empilées",
                size: (18.0, ONE),
                text: "Les notes alignées à la verticale sonnent ensemble : « [c4,e4,g4] ». Deux \
                       notes voisines ne tiennent pas l'une sur l'autre : le graveur en décale \
                       une, elles se jouent quand même ensemble.",
                code: Code::Motif("[[c4,e4,g4]@4 [d4,f4,g4,b4]@4]"),
                draw: |s| {
                    treble(s);
                    s.chord(8.5, &[0, 2, 4], Figure::Half);
                    s.chord(14.0, &[2, 3, 6], Figure::Half);
                },
            },
            Sign {
                name: "Deux voix sur une portée",
                size: (22.0, 13.0),
                text: "Hampes en haut pour une voix, en bas pour l'autre : chacune a son \
                       rythme. Écrivez une couche par voix, chacune remplissant la mesure.",
                code: Code::Motif("[e5, c4@2 d4@2 e4@4]"),
                draw: |s| {
                    treble(s);
                    s.note_stem(8.5, 7, Figure::Whole, true);
                    s.note_stem(8.5, -2, Figure::Quarter, false);
                    s.note_stem(12.5, -1, Figure::Quarter, false);
                    s.note_stem(16.5, 0, Figure::Half, false);
                },
            },
            Sign {
                name: "Arpège : le trait ondulé",
                size: (16.0, ONE),
                text: "Les notes de l'accord partent l'une après l'autre, de la plus grave à la \
                       plus aiguë, et restent tenues. Retardez chaque couche d'un peu : ici \
                       d'un seizième, puis d'un huitième de la durée.",
                code: Code::Motif("[[c4, ~ e4@15, ~@2 g4@14]@4 c5@4]"),
                draw: |s| {
                    treble(s);
                    s.arpeggio(8.0, -0.5, 6.0);
                    s.chord(10.5, &[0, 2, 4], Figure::Half);
                },
            },
            Sign {
                name: "Accompagnement qui se répète",
                size: (30.0, 13.0),
                text: "Basse puis accord, mesure après mesure ? Écrivez-le une fois dans un \
                       module « Phrases » (« acc: c3 [e3,g3,c4] c3 [e3,g3,c4] … ») et appelez-le \
                       par « $acc » à chaque mesure où il revient ; « $acc+2 » le joue un ton \
                       plus haut.",
                code: Code::Motif("<\n  $acc // 1\n  $acc // 2\n>"),
                draw: |s| {
                    bass(s);
                    for i in 0..4 {
                        let x = 6.5 + i as f32 * 6.0;
                        s.beamed(&[(x, 3)], 0);
                        s.chord(x + 3.0, &[5, 7, 10], Figure::Quarter);
                    }
                },
            },
        ],
    },
    Section {
        title: "Les nuances",
        intro: "La force du jeu s'écrit « :v » suivi d'un nombre de 0 à 1, sur une note ou \
                sur un groupe entier. Sur la partition, une nuance vaut jusqu'à la suivante ; \
                dans le motif, une note sans « :v » joue à 1, le plus fort : reportez donc la \
                nuance sur chaque mesure.",
        signs: &[
            Sign {
                name: "Sur une note, un groupe, une mesure",
                size: (24.0, 13.0),
                text: "La nuance d'un groupe vaut pour ses notes qui n'ont pas la leur.",
                code: Code::Motif("<\n  [c5@4 e5@4]:v0.4 // p\n  [g5 f5:v0.7 e5@6]:v0.55\n>"),
                draw: |s| {
                    treble(s);
                    s.note(9.0, 5, Figure::Half);
                    s.note(15.0, 7, Figure::Half);
                    s.dynamic(9.5, -4.0, "p");
                },
            },
            Sign {
                name: "Soufflet qui s'ouvre : crescendo",
                size: (26.0, 13.0),
                text: "De plus en plus fort, sur toute la longueur du signe, jusqu'à la nuance \
                       suivante (ou d'un cran) : montez « :v » note après note. Pour un son \
                       qui enfle sans palier, sur une note tenue, « :vol(0.4..1) » avec la \
                       sortie « Volume » du Motif câblée sur le « Niveau » d'un VCA.",
                code: Code::Motif(
                    "[c5:v0.4 d5:v0.45 e5:v0.5 f5:v0.55 g5:v0.6 a5:v0.65 b5:v0.7 c6:v0.75]",
                ),
                draw: |s| {
                    treble(s);
                    s.beamed(&[(7.0, 5), (10.0, 6), (13.0, 7), (16.0, 8)], 1);
                    s.hairpin(6.0, 22.0, -4.5, true);
                },
            },
            Sign {
                name: "Soufflet qui se ferme : decrescendo",
                size: (26.0, 13.0),
                text: "De moins en moins fort. Les mots « cresc. » et « dim. » (ou « decresc. ») \
                       demandent la même chose que les soufflets, souvent sur plusieurs \
                       mesures. Sur une note tenue qui s'éteint : « :vol(1..0.4) », avec la \
                       sortie « Volume ».",
                code: Code::Motif("[g5:v0.7 f5:v0.62 e5:v0.55 d5:v0.48 c5@4:v0.4]"),
                draw: |s| {
                    treble(s);
                    s.beamed(&[(7.0, 9), (10.0, 8), (13.0, 7), (16.0, 6)], 1);
                    s.hairpin(6.0, 22.0, -4.5, false);
                },
            },
            Sign {
                name: "Accent « > »",
                size: (18.0, 13.0),
                text: "Cette note-là plus fort que ses voisines : ajoutez environ 0.2.",
                code: Code::Motif("[c5@2:v0.75 d5@2 e5@2 f5@2]:v0.55"),
                draw: |s| {
                    treble(s);
                    s.note(10.0, 5, Figure::Quarter);
                    s.accent(10.0, -3.5);
                },
            },
            Sign {
                name: "Marcato « ^ »",
                size: (18.0, 13.0),
                text: "Accent appuyé et détaché : plus fort, et un peu plus court.",
                code: Code::Motif("[c5@2:v0.85:d0.75 d5@2 e5@4]:v0.6"),
                draw: |s| {
                    treble(s);
                    s.note(10.0, 5, Figure::Quarter);
                    s.marcato(10.0, 10.5);
                },
            },
            Sign {
                name: "sf, sfz et fp",
                size: (20.0, 13.0),
                text: "« sf » ou « sfz » : un coup soudain et fort sur une seule note. « fp » : \
                       fort, puis aussitôt doux sur ce qui suit. Si le « fp » porte sur une note \
                       tenue : « :vol(1@1 0.4@7) », avec la sortie « Volume ».",
                code: Code::Motif("[c5@2:v1 d5@2 e5@2:v0.85 f5@2]:v0.4"),
                draw: |s| {
                    treble(s);
                    s.note(9.0, 5, Figure::Quarter);
                    s.dynamic(9.0, -4.0, "sfz");
                    s.note(15.0, 7, Figure::Quarter);
                    s.dynamic(15.0, -4.0, "fp");
                },
            },
        ],
    },
    Section {
        title: "Liaisons et articulation",
        intro: "La durée « :d » dit quelle part de son pas une note sonne : 1 par défaut, \
                moins pour détacher, plus pour chevaucher la suivante.",
        signs: &[
            Sign {
                name: "Liaison de phrasé (legato)",
                size: (26.0, ONE),
                text: "Un arc au-dessus de notes différentes : enchaînez-les, et respirez à la \
                       fin de l'arc. Ne rien écrire les enchaîne déjà ; « :d1.1 » lie \
                       davantage, « :d0.8 » sur la dernière marque la respiration.",
                code: Code::Motif("[c5:d1.1 d5:d1.1 e5:d1.1 g5:d0.8 f5@4]"),
                draw: |s| {
                    treble(s);
                    for (i, step) in [5, 6, 7, 9].into_iter().enumerate() {
                        s.note_stem(8.0 + i as f32 * 4.5, step, Figure::Quarter, false);
                    }
                    let from = s.at(8.0, 7.0);
                    let to = s.at(21.5, 11.0);
                    s.slur(from, to, true);
                },
            },
            Sign {
                name: "Staccato : un point dessus ou dessous",
                size: (18.0, ONE),
                text: "Détaché, la moitié de la valeur. Ne pas confondre avec le point à droite \
                       de la note, qui l'allonge.",
                code: Code::Motif("[c5@2:d0.5 d5@2:d0.5 e5@4]"),
                draw: |s| {
                    treble(s);
                    s.note(10.0, 3, Figure::Quarter);
                    s.staccato(10.0, 1.0);
                },
            },
            Sign {
                name: "Staccatissimo : un petit coin",
                size: (18.0, ONE),
                text: "Très sec.",
                code: Code::Motif("[c5@2:d0.25 d5@2:d0.25 e5@4]"),
                draw: |s| {
                    treble(s);
                    s.note(10.0, 3, Figure::Quarter);
                    s.wedge(10.0, 0.5);
                },
            },
            Sign {
                name: "Tenuto : un trait",
                size: (18.0, ONE),
                text: "Tenez toute la valeur, et appuyez un peu.",
                code: Code::Motif("[c5@2:d1:v0.65 d5@2 e5@4]:v0.55"),
                draw: |s| {
                    treble(s);
                    s.note(10.0, 3, Figure::Quarter);
                    s.tenuto(10.0, 1.0);
                },
            },
            Sign {
                name: "Point d'orgue",
                size: (18.0, 13.0),
                text: "La note ou l'accord dure plus longtemps qu'écrit, à votre goût : souvent \
                       le double. Sous la portée, le signe est renversé. Sur le dernier accord, \
                       donnez-lui une mesure de plus.",
                code: Code::Motif("<[c4,e4,g4,c5]@2> // deux mesures"),
                draw: |s| {
                    treble(s);
                    s.chord(10.0, &[0, 2, 5], Figure::Whole);
                    s.fermata(10.0, 10.5, false);
                    s.fermata(10.0, -3.0, true);
                },
            },
            Sign {
                name: "Pédale : Ped. puis ✱",
                size: (26.0, 13.0),
                text: "Du « Ped. » à l'étoile, les notes continuent de sonner : allongez-les \
                       avec « :d » (jusqu'à 16 fois leur pas).",
                code: Code::Motif("[c3 g3 c4 e4 g4 e4 c4 g3]:d4"),
                draw: |s| {
                    bass(s);
                    s.beamed(&[(7.0, 3), (10.0, 7), (13.0, 10), (16.0, 12)], 1);
                    s.word(8.0, -5.0, "Ped.");
                    s.text(s.at(21.0, -5.0), "*", 3.0, false, true);
                },
            },
            Sign {
                name: "Glissando, port de voix : un trait d'une note à l'autre",
                size: (26.0, 13.0),
                text: "La hauteur glisse jusqu'à la note suivante (« gliss. », « port. »). Sur \
                       la première, « :b » avec l'écart en demi-tons, ici 7, de do à sol : \
                       « 0@3 >7@1 » ne glisse qu'à la fin, « 0..7 » tout du long. Un piano ne \
                       glisse pas : écrivez-y les notes une à une.",
                code: Code::Motif("[c5@4:b(0@3 >7@1) g5@4]"),
                draw: |s| {
                    treble(s);
                    s.note(9.0, 5, Figure::Half);
                    s.note(20.0, 9, Figure::Half);
                    s.glissando(s.at(10.8, 5.4), s.at(18.8, 8.6));
                    s.word(12.0, 10.5, "gliss.");
                },
            },
            Sign {
                name: "Vibrato : « vib. », souvent avec un trait ondulé",
                size: (26.0, 13.0),
                text: "La hauteur ondule autour de la note. « :vib0.3 » : un vibrato ordinaire ; \
                       « :vib(0.3,5.5,0.25) » règle aussi sa vitesse et le fait entrer après un \
                       quart de seconde, comme le fait un chanteur. « Senza vib. » : n'écrivez \
                       rien.",
                code: Code::Motif("[c5@4:vib(0.3,5.5,0.25) e5@4:vib0.3]"),
                draw: |s| {
                    treble(s);
                    s.note(9.0, 5, Figure::Half);
                    s.note(18.0, 7, Figure::Half);
                    s.word(8.0, 11.5, "vib.");
                    s.wavy(12.0, 23.0, 11.5);
                },
            },
        ],
    },
    Section {
        title: "Les ornements",
        intro: "Ces petits signes ne comptent pas dans la mesure : leurs notes prennent leur \
                temps sur la note qu'ils décorent.",
        signs: &[
            Sign {
                name: "Petites notes (appoggiatures)",
                size: (22.0, ONE),
                text: "Jouées très vite avant la note. Mettez-les dans un groupe avec elle : la \
                       note garde la plus grande part. Au premier passage, vous pouvez les \
                       laisser de côté.",
                code: Code::Motif("[[[a4 b4] c5@6]@2 d5@2 e5@4]"),
                draw: |s| {
                    treble(s);
                    s.graces(&[(8.0, 3), (10.5, 4)]);
                    s.note(15.0, 5, Figure::Quarter);
                },
            },
            Sign {
                name: "Petite note barrée (acciaccature)",
                size: (20.0, ONE),
                text: "Une seule, la plus brève possible.",
                code: Code::Motif("[[d5 c5@7]@4 e5@4]"),
                draw: |s| {
                    treble(s);
                    s.grace(8.5, 6, true);
                    s.note(13.0, 5, Figure::Half);
                },
            },
            Sign {
                name: "Trille « tr »",
                size: (18.0, 13.0),
                text: "Alternance rapide de la note et de celle du dessus, pendant toute sa \
                       valeur.",
                code: Code::Motif("[[c5 d5]*4@4 e5@4]"),
                draw: |s| {
                    treble(s);
                    s.note(10.0, 5, Figure::Half);
                    s.text(s.at(10.0, 11.0), "tr", 2.4, true, true);
                },
            },
            Sign {
                name: "Mordant",
                size: (22.0, 13.0),
                text: "Un aller-retour très bref : vers la note du dessus, ou du dessous quand \
                       le signe est barré.",
                code: Code::Motif("[[c5 d5 c5@6]@4 [c5 b4 c5@6]@4]"),
                draw: |s| {
                    treble(s);
                    s.note(9.0, 5, Figure::Half);
                    s.mordent(9.0, 11.0, false);
                    s.note(16.0, 5, Figure::Half);
                    s.mordent(16.0, 11.0, true);
                },
            },
            Sign {
                name: "Grupetto",
                size: (18.0, 13.0),
                text: "Quatre notes qui tournent autour : au-dessus, la note, au-dessous, la \
                       note.",
                code: Code::Motif("[[d5 c5 b4 c5]@4 e5@4]"),
                draw: |s| {
                    treble(s);
                    s.note(10.0, 5, Figure::Half);
                    s.turn(10.0, 11.0);
                },
            },
            Sign {
                name: "Trémolo : des barres sur la hampe",
                size: (18.0, ONE),
                text: "La même note répétée très vite.",
                code: Code::Motif("[c5*8@4 e5@4]"),
                draw: |s| {
                    treble(s);
                    s.note(10.0, 3, Figure::Half);
                    s.tremolo(10.0, 3);
                },
            },
        ],
    },
    Section {
        title: "Les mots sur la partition",
        intro: "Les changements d'allure s'écrivent dans un module « Tempo », une durée en \
                mesures (« m ») après chaque valeur ; « > » mène peu à peu à la suivante.",
        signs: &[
            Sign {
                name: "Retenir, ralentir, rit., rall.",
                size: (18.0, ONE),
                text: "De plus en plus lent. Ici sept mesures à 75, puis la huitième ralentit \
                       jusqu'à 60.",
                code: Code::Tempo("75@7m >60@1m"),
                draw: |s| {
                    treble(s);
                    s.word(10.0, -3.5, "Ralentir…");
                },
            },
            Sign {
                name: "Pressez, accel.",
                size: (18.0, ONE),
                text: "De plus en plus vite.",
                code: Code::Tempo("75@7m >90@1m"),
                draw: |s| {
                    treble(s);
                    s.word(10.0, -3.5, "Pressez…");
                },
            },
            Sign {
                name: "A tempo",
                size: (18.0, ONE),
                text: "Retour à la vitesse d'avant, d'un coup : redonnez-la sans « > ».",
                code: Code::Tempo("75@7m >60@1m 75@8m"),
                draw: |s| {
                    treble(s);
                    s.word(10.0, -3.5, "A tempo");
                },
            },
            Sign {
                name: "m.g., m.d., « légère »",
                size: (18.0, 13.0),
                text: "Main gauche, main droite. « Légère » ou « en dehors » jouent sur la \
                       nuance d'une seule main : baissez ou montez son « :v » d'un cran.",
                code: Code::Motif("[c3 [e3,g3] c3 [e3,g3] c3 [e3,g3] c3 [e3,g3]]:v0.35"),
                draw: |s| {
                    bass(s);
                    s.word(10.0, -4.5, "m.g. légère");
                },
            },
        ],
    },
    Section {
        title: "Reprises, renvois et autres repères",
        intro: "Plutôt que de recopier un passage, donnez-lui un nom dans un module \
                « Phrases », et appelez-le dans l'ordre où on le joue.",
        signs: &[
            Sign {
                name: "Barres de reprise",
                size: (28.0, ONE),
                text: "Le passage entre les deux barres à points se joue deux fois. Pour une \
                       seule mesure, « !2 » suffit.",
                code: Code::Motif("<\n  $theme\n  $theme\n  [c5]!2\n>"),
                draw: |s| {
                    treble(s);
                    s.repeat(7.0, true);
                    s.note(14.0, 5, Figure::Whole);
                    s.repeat(24.0, false);
                },
            },
            Sign {
                name: "1re et 2e fois",
                size: (32.0, 13.0),
                text: "La fin change à la reprise : écrivez le passage commun, la première \
                       fin, le passage, puis la seconde.",
                code: Code::Motif(
                    "<\n  $theme\n  [g5] // 1re fois\n  $theme\n  [c5] // 2e fois\n>",
                ),
                draw: |s| {
                    treble(s);
                    s.bar(8.0);
                    s.dashes(9.0, 18.0, 12.0);
                    s.label(10.0, 10.5, "1.");
                    s.note(13.5, 9, Figure::Whole);
                    s.repeat(19.0, false);
                    s.dashes(20.5, 30.0, 12.0);
                    s.label(21.5, 10.5, "2.");
                    s.note(25.0, 5, Figure::Whole);
                },
            },
            Sign {
                name: "D.C., D.S., segno, coda, Fine",
                size: (28.0, 13.0),
                text: "« D.C. » : reprenez au début ; « D.S. » : au signe « segno » ; « al \
                       coda » : sautez au signe de la coda ; « al Fine » : arrêtez-vous à \
                       « Fine ». Écrivez les phrases dans l'ordre réel.",
                code: Code::Motif("<$a $b $a $coda>"),
                draw: |s| {
                    treble(s);
                    s.segno(8.5, 11.0);
                    s.coda(16.0, 11.0);
                    s.word(17.0, -3.5, "D.S. al coda");
                },
            },
            Sign {
                name: "Doigtés : les petits chiffres près des notes",
                size: (20.0, ONE),
                text: "1 pour le pouce, 5 pour l'auriculaire : une aide au pianiste, sans \
                       effet sur le son. Ignorez-les.",
                code: Code::None,
                draw: |s| {
                    treble(s);
                    s.note(8.5, 3, Figure::Quarter);
                    s.label(8.5, 10.0, "1");
                    s.note(14.0, 5, Figure::Quarter);
                    s.label(14.0, 10.0, "3");
                },
            },
        ],
    },
];

const HEADING: f32 = 17.0;
/// Largeur de texte au-dessous de laquelle il passe sous le dessin.
const TEXT_WIDTH: f32 = 230.0;

/// Le contenu de la fenêtre « Solfège ».
pub(crate) fn show(ui: &mut Ui) {
    let wanted = egui::Id::new("ear-solfege-section");
    let mut jump = None;
    ui.horizontal_wrapped(|ui| {
        for (index, section) in SECTIONS.iter().enumerate() {
            if ui.small_button(section.title).clicked() {
                jump = Some(index);
            }
        }
    });
    if let Some(index) = jump {
        ui.data_mut(|d| d.insert_temp(wanted, index));
    }
    ui.separator();
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show(ui, |ui| {
            let target: Option<usize> = ui.data_mut(|d| d.remove_temp(wanted));
            for (index, section) in SECTIONS.iter().enumerate() {
                let heading = ui.label(RichText::new(section.title).strong().size(HEADING));
                if target == Some(index) {
                    heading.scroll_to_me(Some(Align::TOP));
                }
                ui.label(section.intro);
                ui.add_space(6.0);
                for sign in section.signs {
                    show_sign(ui, sign);
                    ui.add_space(10.0);
                }
                if section.title == "Les nuances" {
                    show_dynamics(ui);
                }
                ui.add_space(10.0);
            }
        });
}

/// Dessine un extrait de taille `size`, en interlignes.
fn card(ui: &mut Ui, size: (f32, f32), draw: impl FnOnce(&mut Sketch)) {
    let (rect, _) = ui.allocate_exact_size(vec2(size.0, size.1) * SPACE, Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    painter.rect_filled(rect, 4.0, PAPER);
    draw(&mut Sketch::new(&painter, rect));
}

fn show_sign(ui: &mut Ui, sign: &Sign) {
    ui.label(RichText::new(sign.name).strong());
    let beside = ui.available_width() - sign.size.0 * SPACE >= TEXT_WIDTH;
    let words = |ui: &mut Ui| {
        ui.vertical(|ui| {
            ui.label(sign.text);
            show_code(ui, &sign.code);
        });
    };
    if beside {
        ui.horizontal_top(|ui| {
            card(ui, sign.size, sign.draw);
            words(ui);
        });
    } else {
        card(ui, sign.size, sign.draw);
        words(ui);
    }
}

fn show_code(ui: &mut Ui, code: &Code) {
    let (module, text) = match code {
        Code::None => return,
        Code::Motif(text) => ("Motif", text),
        Code::Tempo(text) => ("Tempo", text),
    };
    ui.horizontal(|ui| {
        egui::Frame::new()
            .fill(Color32::from_black_alpha(90))
            .corner_radius(4.0)
            .inner_margin(6.0)
            .show(ui, |ui| {
                ui.set_max_width((ui.available_width() - 60.0).max(120.0));
                ui.add(egui::Label::new(RichText::new(*text).monospace()).wrap());
            });
        if ui
            .small_button("Copier")
            .on_hover_text(format!("Texte d'un module « {module} »."))
            .clicked()
        {
            ui.ctx().copy_text((*text).to_owned());
        }
    });
}

/// Le tableau des nuances.
fn show_dynamics(ui: &mut Ui) {
    ui.label(RichText::new("Les nuances, de la plus douce à la plus forte").strong());
    egui::Grid::new("ear-solfege-dynamics")
        .striped(true)
        .spacing([14.0, 6.0])
        .show(ui, |ui| {
            for (sign, name, velocity) in DYNAMICS {
                card(ui, (7.0, 4.0), |s| {
                    // Au milieu de la vignette, sans portée.
                    s.dynamic(3.5, 11.0, sign);
                });
                ui.label(name);
                ui.monospace(format!(":v{velocity}"));
                ui.end_row();
            }
        });
}

#[cfg(test)]
mod tests {
    use ear_patch::{parse_pattern, parse_program};

    use super::*;

    fn signs() -> impl Iterator<Item = &'static Sign> {
        SECTIONS.iter().flat_map(|section| section.signs)
    }

    #[test]
    fn every_example_is_accepted_by_its_module() {
        for sign in signs() {
            match sign.code {
                Code::None => {}
                Code::Motif(text) => {
                    let read = parse_pattern(text, 0);
                    assert!(read.is_ok(), "{} : {text} → {read:?}", sign.name);
                }
                Code::Tempo(text) => {
                    let read = parse_program(text, 20.0..300.0);
                    assert!(read.is_ok(), "{} : {text} → {read:?}", sign.name);
                }
            }
        }
    }

    /// Débuts et longueurs des notes de l'exemple `name`, en croches.
    fn eighths(name: &str) -> Vec<(f64, f64)> {
        let sign = signs().find(|sign| sign.name == name).expect(name);
        let Code::Motif(text) = sign.code else {
            panic!("{name} n'a pas de motif");
        };
        let mut notes: Vec<_> = parse_pattern(text, 0)
            .unwrap()
            .notes
            .iter()
            .map(|n| (n.start * 2.0, n.length * 2.0))
            .collect();
        notes.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
        notes
    }

    fn close(found: &[(f64, f64)], wanted: &[(f64, f64)]) {
        assert_eq!(found.len(), wanted.len(), "{found:?}");
        for (a, b) in found.iter().zip(wanted) {
            assert!(
                (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6,
                "{found:?}"
            );
        }
    }

    #[test]
    fn the_examples_last_what_their_text_says() {
        close(
            &eighths("Une mesure, un groupe entre crochets"),
            &[(0.0, 2.0), (2.0, 1.0), (3.0, 1.0), (4.0, 4.0), (8.0, 4.0)],
        );
        // La liaison par-dessus la barre : une seule note longue.
        close(
            &eighths("Liaison de prolongation"),
            &[(0.0, 2.0), (2.0, 14.0)],
        );
        close(
            &eighths("Triolet : trois à la place de deux"),
            &[
                (0.0, 2.0 / 3.0),
                (2.0 / 3.0, 2.0 / 3.0),
                (4.0 / 3.0, 2.0 / 3.0),
                (2.0, 2.0),
                (4.0, 4.0),
            ],
        );
        // L'arpège : les notes entrent l'une après l'autre et finissent
        // ensemble.
        close(
            &eighths("Arpège : le trait ondulé"),
            &[(0.0, 4.0), (0.25, 3.75), (0.5, 3.5), (4.0, 4.0)],
        );
        // Deux voix : la ronde dure pendant que l'autre avance.
        close(
            &eighths("Deux voix sur une portée"),
            &[(0.0, 2.0), (0.0, 8.0), (2.0, 2.0), (4.0, 4.0)],
        );
    }

    #[test]
    fn every_sign_is_drawn() {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                vec2(900.0, 20_000.0),
            )),
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, show);
        });
    }
}
