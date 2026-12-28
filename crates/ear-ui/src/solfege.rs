//! Page « Solfège » de l'aide : les signes d'une partition, dessinés, et la
//! façon d'écrire chacun dans un module « Motif ».
//!
//! Chaque exemple de motif est une mesure à quatre temps (ou plusieurs,
//! quand il le dit). Le dessin montre ce que joue l'exemple : les tests les
//! comparent note à note.

use egui::{Align, Color32, RichText, Sense, Ui, vec2};

use crate::engrave::{PAPER, SPACE, Sketch};
use crate::score::{self, Score};

/// Ce qu'on écrit pour un signe.
pub(crate) enum Code {
    /// Le texte d'un module « Motif ».
    Motif(&'static str),
    /// Le programme d'un module « Tempo ».
    Tempo(&'static str),
    /// Des passages rangés dans un module « Phrases », et le motif qui les
    /// appelle.
    Phrases(&'static str, &'static str),
    /// Un motif par main : la droite, puis la gauche.
    Hands(&'static str, &'static str),
    /// Des mesures de chiffrages différents, chacune dans son patch.
    Meters(&'static [(&'static str, &'static str)]),
}

/// Un signe : son dessin, son nom, ce qu'il demande et ce qu'on en écrit.
pub(crate) struct Sign {
    pub name: &'static str,
    pub text: &'static str,
    pub code: Code,
    /// La partition, dans la notation de [`crate::score`].
    pub score: &'static str,
}

pub(crate) struct Section {
    pub title: &'static str,
    intro: &'static str,
    pub signs: &'static [Sign],
}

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
                text: "Une note sans « @ » vaut une croche quand la mesure en compte huit ; \
                       « @2 » une noire, « @4 » une blanche. Ici 2 + 1 + 1 + 4 = 8. Sans les \
                       crochets, chaque note prendrait une mesure entière. « // » note le \
                       numéro de la mesure.",
                code: Code::Motif("<\n  [c5@2 d5 e5 g5@4] // 1\n  [f5@4 ~@4] // 2\n>"),
                score: "4/4 #1 c5:4 [ d5:8 e5:8 ] g5:2 | #2 f5:2 r:2",
            },
            Sign {
                name: "L'accolade : les deux mains du piano",
                text: "Les deux portées réunies se jouent ensemble : celle du haut par la \
                       main droite, celle du bas par la gauche. Faites un motif par main, \
                       nommés « Main droite » et « Main gauche », avec autant de mesures l'un \
                       que l'autre.",
                code: Code::Hands(
                    "<\n  [c5@4 e5@4]\n  [d5]\n>",
                    "<\n  [c3,e3,g3]\n  [g2,b2,d3]\n>",
                ),
                score: "c5:2 e5:2 | d5:1\nc3+e3+g3:1 | g2+b2+d3:1",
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
                text: "Elle s'enroule autour de la deuxième ligne, celle du sol (g4). Main \
                       droite, le plus souvent. Sur les lignes, de bas en haut : e4 g4 b4 d5 \
                       f5 ; dans les interlignes : f4 a4 c5 e5.",
                code: Code::Motif("[c4 d4 e4 f4 g4 a4 b4 c5]"),
                score: "[ c4:8=c4 d4:8=d4 e4:8=e4 f4:8=f4 ] [ g4:8=g4 a4:8=a4 b4:8=b4 c5:8=c5 ]",
            },
            Sign {
                name: "Clé de fa",
                text: "Ses deux points encadrent la quatrième ligne, celle du fa (f3). Main \
                       gauche. Sur les lignes : g2 b2 d3 f3 a3 ; dans les interlignes : a2 c3 \
                       e3 g3.",
                code: Code::Motif("[c3 d3 e3 f3 g3 a3 b3 c4]"),
                score: "bass [ c3:8=c3 d3:8=d3 e3:8=e3 f3:8=f3 ] [ g3:8=g3 a3:8=a3 b3:8=b3 c4:8=c4 ]",
            },
            Sign {
                name: "Lignes supplémentaires et do central",
                text: "Au-dessus ou au-dessous de la portée, de petites lignes continuent \
                       l'alphabet. Le do central (c4) s'écrit sur la première ligne ajoutée \
                       sous la clé de sol, ou au-dessus de la clé de fa : c'est la même \
                       touche.",
                code: Code::Motif("[c4@4 c4@4]"),
                score: "c4:2=c4 s:2\ns:2 c4:2=c4",
            },
            Sign {
                name: "Hampes, crochets et barres",
                text: "La hampe est le trait vertical d'une note ; elle monte ou descend \
                       selon la place, ce qui ne change rien au son. Des croches voisines \
                       échangent leurs crochets contre une barre commune : c'est la même \
                       chose.",
                code: Code::Motif("[c5 d5 e5 f5 g5 f5 e5 d5]"),
                score: "c5:8 d5:8 [ e5:8 f5:8 ] [ g5:8 f5:8 ] [ e5:8 d5:8 ]",
            },
            Sign {
                name: "Barre de mesure, numéro et barre finale",
                text: "Un trait vertical sépare deux mesures. Le petit chiffre au début d'une \
                       ligne est le numéro de sa première mesure : reportez-le en « // » pour \
                       vous y retrouver. Deux traits dont un épais : le morceau est fini.",
                code: Code::Motif("<\n  [c5] // 9\n  [e5] // 10\n>"),
                score: "#9 c5:1 | #10 e5:1 |.",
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
                text: "Un demi-ton plus haut : « # » (ou « s ») après la lettre.",
                code: Code::Motif("[c#5@4 f#5@4]"),
                score: "c#5:2 f#5:2",
            },
            Sign {
                name: "Bémol",
                text: "Un demi-ton plus bas : « b » après la lettre. « bb4 » est un si bémol.",
                code: Code::Motif("[eb5@4 bb4@4]"),
                score: "eb5:2 bb4:2",
            },
            Sign {
                name: "Bécarre",
                text: "Il annule un dièse ou un bémol : écrivez la lettre seule.",
                code: Code::Motif("[bb4@4 b4@4]"),
                score: "bb4:2 b4:2",
            },
            Sign {
                name: "Armure (à la clé)",
                text: "Les dièses ou bémols placés juste après la clé valent pour tout le \
                       morceau, à toutes les octaves : avec un bémol sur la ligne du si, \
                       chaque si s'écrit « bb ». Les bémols arrivent dans l'ordre si, mi, la, \
                       ré, sol, do, fa ; les dièses dans l'ordre fa, do, sol, ré, la, mi, si.",
                code: Code::Motif("[bb4@2 d5@2 f5@2 bb5@2]"),
                score: "key:b1 4/4 bb4:4 d5:4 f5:4 bb5:4",
            },
            Sign {
                name: "Altération dans la mesure",
                text: "Un dièse ou un bémol écrit devant une note vaut aussi pour les notes \
                       de même hauteur qui la suivent, jusqu'à la barre de mesure. Ici les \
                       deux premiers fa sont des dièses, le troisième non.",
                code: Code::Motif("<\n  [f#5@4 f#5@4]\n  [f5]\n>"),
                score: "f#5:2 f#5:2 | f5:1",
            },
            Sign {
                name: "Altération entre parenthèses",
                text: "Un rappel : la note a déjà cette hauteur, le graveur le précise pour \
                       éviter le doute. Écrivez-la comme indiqué.",
                code: Code::Motif("[c5]"),
                score: "c5:1?",
            },
            Sign {
                name: "Double dièse et double bémol",
                text: "Deux demi-tons vers le haut ou vers le bas : doublez le signe.",
                code: Code::Motif("[f##5@4 bbb4@4]"),
                score: "f##5:2 bbb4:2",
            },
            Sign {
                name: "8va : à l'octave",
                text: "« 8va » au-dessus : jouez une octave plus haut que ce qui est écrit \
                       (ajoutez 1 au chiffre) ; « 8vb » au-dessous : une octave plus bas.",
                code: Code::Motif("[c6@2 d6@2 e6@4]"),
                score: "8va{ c5:4 d5:4 e5:2 }",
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
                text: "Toute la mesure : la note seule entre crochets (ou « @8 »).",
                code: Code::Motif("[c5]"),
                score: "c5:1",
            },
            Sign {
                name: "Blanche : 2 temps",
                text: "« @4 » : la moitié de la mesure.",
                code: Code::Motif("[c5@4 e5@4]"),
                score: "c5:2 e5:2",
            },
            Sign {
                name: "Noire : 1 temps",
                text: "« @2 ».",
                code: Code::Motif("[c5@2 d5@2 e5@2 f5@2]"),
                score: "c5:4 d5:4 e5:4 f5:4",
            },
            Sign {
                name: "Croche : un demi-temps",
                text: "La note seule : c'est le pas de référence.",
                code: Code::Motif("[c5 d5 e5 f5 g5 a5 b5 c6]"),
                score: "[ c5:8 d5:8 e5:8 f5:8 ] [ g5:8 a5:8 b5:8 c6:8 ]",
            },
            Sign {
                name: "Double croche : un quart de temps",
                text: "Deux barres. Deux doubles croches tiennent dans la place d'une croche : \
                       mettez-les entre crochets.",
                code: Code::Motif("[[c5 d5] [e5 f5] g5@2 e5@4]"),
                score: "[ c5:16 d5:16 e5:16 f5:16 ] g5:4 e5:2",
            },
            Sign {
                name: "Triple croche : un huitième de temps",
                text: "Trois barres : quatre dans la place d'une croche.",
                code: Code::Motif("[[c5 d5 e5 f5] g5 a5@2 g5@4]"),
                score: "[ c5:32 d5:32 e5:32 f5:32 g5:8 ] a5:4 g5:2",
            },
            Sign {
                name: "Point : la moitié en plus",
                text: "Un point à droite d'une note l'allonge de moitié : noire pointée « @3 », \
                       blanche pointée « @6 ». Croche pointée et double croche se partagent un \
                       temps : « [c5@3 d5]@2 ».",
                code: Code::Motif("<\n  [c5@3 d5 e5@4]\n  [g5@6 [c5@3 d5]@2]\n>"),
                score: "c5:4. d5:8 e5:2 | g5:2. [ c5:8. d5:16 ]",
            },
            Sign {
                name: "Pause et demi-pause",
                text: "Silence d'une ronde (la pause pend sous la quatrième ligne ; elle vaut \
                       aussi toute une mesure vide) et d'une blanche (la demi-pause est posée \
                       sur la troisième) : « ~@8 » et « ~@4 ».",
                code: Code::Motif("<\n  [~]\n  [~@4 c5@4]\n>"),
                score: "r:1 | r:2 c5:2",
            },
            Sign {
                name: "Soupir, demi-soupir, quart de soupir",
                text: "Silences d'une noire (« ~@2 »), d'une croche (« ~ ») et d'une double \
                       croche (« [~ c5] » : silence puis note).",
                code: Code::Motif("[~@2 c5@2 ~ d5 [~ e5] f5]"),
                score: "r:4 c5:4 r:8 d5:8 r:16 e5:16 f5:8",
            },
            Sign {
                name: "Triolet : trois à la place de deux",
                text: "Un « 3 » sur un groupe : trois notes égales dans la durée de deux. Trois \
                       croches en triolet valent une noire, donc « @2 ».",
                code: Code::Motif("[[c5 d5 e5]@2 f5@2 g5@4]"),
                score: "3{ [ c5:8 d5:8 e5:8 ] } f5:4 g5:2",
            },
            Sign {
                name: "Sextolet : six à la place de quatre",
                text: "Même principe avec un « 6 » : six doubles croches dans un temps.",
                code: Code::Motif("[[c5 d5 e5 f5 g5 a5]@2 g5@2 c5@4]"),
                score: "6{ [ c5:16 d5:16 e5:16 f5:16 g5:16 a5:16 ] } g5:4 c5:2",
            },
            Sign {
                name: "Liaison de prolongation",
                text: "Un arc entre deux notes de même hauteur : la seconde ne se rejoue pas, \
                       elle prolonge la première. Additionnez leurs durées. Par-dessus une \
                       barre, réunissez les deux mesures dans un groupe suivi de « @2 », \
                       entre « < > » : ses durées font alors 16.",
                code: Code::Motif("<[c5@2 d5@14]@2> // deux mesures"),
                score: "c5:4 d5:2.~ | d5:1",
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
                text: "Quatre noires, soit 8 croches. « C » veut dire la même chose ; « C » \
                       barré veut dire 2/2 : deux blanches, 8 croches encore.",
                code: Code::Motif("<\n  [c5@2 d5@2 e5@2 f5@2]\n  [g5@2 f5@2 e5@2 d5@2]\n>"),
                score: "4/4 c5:4 d5:4 e5:4 f5:4 | C g5:4 f5:4 e5:4 d5:4",
            },
            Sign {
                name: "3/4 et 2/4",
                text: "Trois noires (6 croches), ou deux (4 croches).",
                code: Code::Meters(&[
                    ("3/4", "[c5@2 e5@2 g5@2] // 6 croches"),
                    ("2/4", "[c5@2 e5@2] // 4 croches"),
                ]),
                score: "3/4 c5:4 e5:4 g5:4 | 2/4 c5:4 e5:4",
            },
            Sign {
                name: "6/8",
                text: "Six croches en deux fois trois. Un « ♩. = 60 » (noire pointée) se règle \
                       dans Ear à 90, car son tempo compte les noires.",
                code: Code::Motif("[c5 d5 e5 g5@3] // 6 croches"),
                score: "6/8 [ c5:8 d5:8 e5:8 ] g5:4.",
            },
            Sign {
                name: "Levée (anacrouse)",
                text: "Une première mesure incomplète. Dans Ear, complétez-la par un silence au \
                       début.",
                code: Code::Motif("<\n  [~@6 g4 b4]\n  [c5]\n>"),
                score: "4/4 r:2 r:4 [ g4:8 b4:8 ] | c5:1",
            },
            Sign {
                name: "Indication de tempo : ♩ = 75",
                text: "75 noires par minute : réglez le bouton « bpm » d'Ear sur 75. Sans \
                       chiffre, un mot italien en donne l'ordre de grandeur : Largo 50, Adagio \
                       70, Andante 90, Moderato 110, Allegro 130, Presto 180.",
                code: Code::Tempo("75"),
                score: "tempo:75",
            },
        ],
    },
    Section {
        title: "Plusieurs notes à la fois",
        intro: "Entre crochets, la virgule sépare des couches qui jouent en même temps.",
        signs: &[
            Sign {
                name: "Accord : des notes empilées",
                text: "Les notes alignées à la verticale sonnent ensemble : « [c4,e4,g4] ». Deux \
                       notes voisines ne tiennent pas l'une sur l'autre : le graveur en décale \
                       une, elles se jouent quand même ensemble.",
                code: Code::Motif("[[c4,e4,g4]@4 [d4,f4,g4,b4]@4]"),
                score: "c4+e4+g4:2 d4+f4+g4+b4:2",
            },
            Sign {
                name: "Deux voix sur une portée",
                text: "Hampes en haut pour une voix, en bas pour l'autre : chacune a son \
                       rythme. Écrivez une couche par voix, chacune remplissant la mesure.",
                code: Code::Motif("[e5, c4@2 d4@2 e4@4]"),
                score: "e5:1 & c4:4 d4:4 e4:2",
            },
            Sign {
                name: "Arpège : le trait ondulé",
                text: "Les notes de l'accord partent l'une après l'autre, de la plus grave à la \
                       plus aiguë, et restent tenues. Retardez chaque couche d'un peu : ici \
                       d'un seizième, puis d'un huitième de la durée.",
                code: Code::Motif("[[c4, ~ e4@15, ~@2 g4@14]@4 c5@4]"),
                score: "c4+e4+g4:2!arp c5:2",
            },
            Sign {
                name: "Accompagnement qui se répète",
                text: "Basse puis accord, mesure après mesure ? Écrivez-le une fois dans un \
                       module « Phrases » (« acc: c3 [e3,g3,c4] c3 [e3,g3,c4] … ») et appelez-le \
                       par « $acc » à chaque mesure où il revient ; « $acc+2 » le joue un ton \
                       plus haut.",
                code: Code::Phrases(
                    "acc:\n[c3 [e3,g3,c4] c3 [e3,g3,c4]]",
                    "<\n  $acc // 1\n  $acc // 2\n>",
                ),
                score: "bass c3:4 e3+g3+c4:4 c3:4 e3+g3+c4:4 | c3:4 e3+g3+c4:4 c3:4 e3+g3+c4:4",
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
                text: "La nuance d'un groupe vaut pour ses notes qui n'ont pas la leur.",
                code: Code::Motif("<\n  [c5@4 e5@4]:v0.4 // p\n  [g5 f5:v0.7 e5@6]:v0.55\n>"),
                score: "c5:2@p e5:2 | [ g5:8@mp f5:8@mf ] e5:2.@mp",
            },
            Sign {
                name: "Soufflet qui s'ouvre : crescendo",
                text: "De plus en plus fort, sur toute la longueur du signe, jusqu'à la nuance \
                       suivante (ou d'un cran) : montez « :v » note après note. Pour un son \
                       qui enfle sans palier, sur une note tenue, « :vol(0.4..1) » avec la \
                       sortie « Volume » du Motif câblée sur le « Niveau » d'un VCA.",
                code: Code::Motif(
                    "[c5:v0.4 d5:v0.45 e5:v0.5 f5:v0.55 g5:v0.6 a5:v0.65 b5:v0.7 c6:v0.75]",
                ),
                score: "cresc{ [ c5:8@p d5:8 e5:8 f5:8 ] [ g5:8 a5:8 b5:8 c6:8 ] }",
            },
            Sign {
                name: "Soufflet qui se ferme : decrescendo",
                text: "De moins en moins fort. Les mots « cresc. » et « dim. » (ou « decresc. ») \
                       demandent la même chose que les soufflets, souvent sur plusieurs \
                       mesures. Sur une note tenue qui s'éteint : « :vol(1..0.4) », avec la \
                       sortie « Volume ».",
                code: Code::Motif("[g5:v0.7 f5:v0.62 e5:v0.55 d5:v0.48 c5@4:v0.4]"),
                score: "dim{ [ g5:8@mf f5:8 e5:8 d5:8 ] c5:2@p }",
            },
            Sign {
                name: "Accent « > »",
                text: "Cette note-là plus fort que ses voisines : ajoutez environ 0.2.",
                code: Code::Motif("[c5@2:v0.75 d5@2 e5@2 f5@2]:v0.55"),
                score: "c5:4!acc@mp d5:4 e5:4 f5:4",
            },
            Sign {
                name: "Marcato « ^ »",
                text: "Accent appuyé et détaché : plus fort, et un peu plus court.",
                code: Code::Motif("[c5@2:v0.85:d0.75 d5@2 e5@4]:v0.6"),
                score: "c5:4!marc@mp d5:4 e5:2",
            },
            Sign {
                name: "sf, sfz et fp",
                text: "« sf » ou « sfz » : un coup soudain et fort sur une seule note. « fp » : \
                       fort, puis aussitôt doux sur ce qui suit. Si le « fp » porte sur une note \
                       tenue : « :vol(1@1 0.4@7) », avec la sortie « Volume ».",
                code: Code::Motif("[c5@2:v1 d5@2 e5@2:v0.85 f5@2]:v0.4"),
                score: "c5:4@sfz d5:4@p e5:4@fp f5:4",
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
                text: "Un arc au-dessus de notes différentes : enchaînez-les, et respirez à la \
                       fin de l'arc. Ne rien écrire les enchaîne déjà ; « :d1.1 » lie \
                       davantage, « :d0.8 » sur la dernière marque la respiration.",
                code: Code::Motif("[c5:d1.1 d5:d1.1 e5:d1.1 g5:d0.8 f5@4]"),
                score: "( [ c5:8 d5:8 e5:8 g5:8 ] ) f5:2",
            },
            Sign {
                name: "Staccato : un point dessus ou dessous",
                text: "Détaché, la moitié de la valeur. Ne pas confondre avec le point à droite \
                       de la note, qui l'allonge.",
                code: Code::Motif("[c5@2:d0.5 d5@2:d0.5 e5@4]"),
                score: "c5:4!stac d5:4!stac e5:2",
            },
            Sign {
                name: "Staccatissimo : un petit coin",
                text: "Très sec.",
                code: Code::Motif("[c5@2:d0.25 d5@2:d0.25 e5@4]"),
                score: "c5:4!wedge d5:4!wedge e5:2",
            },
            Sign {
                name: "Tenuto : un trait",
                text: "Tenez toute la valeur, et appuyez un peu.",
                code: Code::Motif("[c5@2:d1:v0.65 d5@2 e5@4]:v0.55"),
                score: "c5:4!ten@mp d5:4 e5:2",
            },
            Sign {
                name: "Point d'orgue",
                text: "La note ou l'accord dure plus longtemps qu'écrit, à votre goût : souvent \
                       le double. Sous la portée, le signe est renversé. Sur le dernier accord, \
                       donnez-lui une mesure de plus.",
                code: Code::Motif("<[c4,e4,g4,c5]@2> // deux mesures"),
                score: "c4+e4+g4+c5:1!ferm!fermb",
            },
            Sign {
                name: "Pédale : Ped. puis ✱",
                text: "Du « Ped. » à l'étoile, les notes continuent de sonner : allongez-les \
                       avec « :d » (jusqu'à 16 fois leur pas).",
                code: Code::Motif("[c3 g3 c4 e4 g4 e4 c4 g3]:d4"),
                score: "bass ped [ c3:8 g3:8 c4:8 e4:8 ] [ g4:8 e4:8 c4:8 g3:8 ] *",
            },
            Sign {
                name: "Glissando, port de voix : un trait d'une note à l'autre",
                text: "La hauteur glisse jusqu'à la note suivante (« gliss. », « port. »). Sur \
                       la première, « :b » avec l'écart en demi-tons, ici 7, de do à sol : \
                       « 0@3 >7@1 » ne glisse qu'à la fin, « 0..7 » tout du long. Un piano ne \
                       glisse pas : écrivez-y les notes une à une.",
                code: Code::Motif("[c5@4:b(0@3 >7@1) g5@4]"),
                score: "^gliss. c5:2!gliss g5:2",
            },
            Sign {
                name: "Vibrato : « vib. », souvent avec un trait ondulé",
                text: "La hauteur ondule autour de la note. « :vib0.3 » : un vibrato ordinaire ; \
                       « :vib(0.3,5.5,0.25) » règle aussi sa vitesse et le fait entrer après un \
                       quart de seconde, comme le fait un chanteur. « Senza vib. » : n'écrivez \
                       rien.",
                code: Code::Motif("[c5@4:vib(0.3,5.5,0.25) e5@4:vib0.3]"),
                score: "^vib. c5:2!vib e5:2!vib",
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
                text: "Jouées très vite avant la note. Mettez-les dans un groupe avec elle : la \
                       note garde la plus grande part. Au premier passage, vous pouvez les \
                       laisser de côté.",
                code: Code::Motif("[[[a4 b4] c5@6]@2 d5@2 e5@4]"),
                score: "a4:g b4:g c5:4 d5:4 e5:2",
            },
            Sign {
                name: "Petite note barrée (acciaccature)",
                text: "Une seule, la plus brève possible.",
                code: Code::Motif("[[d5 c5@7]@4 e5@4]"),
                score: "d5:g/ c5:2 e5:2",
            },
            Sign {
                name: "Trille « tr »",
                text: "Alternance rapide de la note et de celle du dessus, pendant toute sa \
                       valeur.",
                code: Code::Motif("[[c5 d5]*4@4 e5@4]"),
                score: "c5:2!tr e5:2",
            },
            Sign {
                name: "Mordant",
                text: "Un aller-retour très bref : vers la note du dessus, ou du dessous quand \
                       le signe est barré.",
                code: Code::Motif("[[c5 d5 c5@6]@4 [c5 b4 c5@6]@4]"),
                score: "c5:2!mord c5:2!lmord",
            },
            Sign {
                name: "Grupetto",
                text: "Quatre notes qui tournent autour : au-dessus, la note, au-dessous, la \
                       note.",
                code: Code::Motif("[[d5 c5 b4 c5]@4 e5@4]"),
                score: "c5:2!turn e5:2",
            },
            Sign {
                name: "Trémolo : des barres sur la hampe",
                text: "La même note répétée très vite.",
                code: Code::Motif("[c5*8@4 e5@4]"),
                score: "c5:2!trem e5:2",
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
                text: "De plus en plus lent. Ici sept mesures à 75, puis la huitième ralentit \
                       jusqu'à 60.",
                code: Code::Tempo("75@7m >60@1m"),
                score: "tempo:75 multi:7 | ^Ralentir… c5:4 d5:4 e5:4 f5:4",
            },
            Sign {
                name: "Pressez, accel.",
                text: "De plus en plus vite.",
                code: Code::Tempo("75@7m >90@1m"),
                score: "tempo:75 multi:7 | ^Pressez… c5:4 d5:4 e5:4 f5:4",
            },
            Sign {
                name: "A tempo",
                text: "Retour à la vitesse d'avant, d'un coup : redonnez-la sans « > ».",
                code: Code::Tempo("75@7m >60@1m 75@8m"),
                score: "tempo:75 multi:7 | ^Ralentir… c5:4 d5:4 e5:4 f5:4 | ^A_tempo multi:8",
            },
            Sign {
                name: "m.g., m.d., « légère »",
                text: "Main gauche, main droite. « Légère » ou « en dehors » jouent sur la \
                       nuance d'une seule main : baissez ou montez son « :v » d'un cran.",
                code: Code::Motif("[c3 [e3,g3] c3 [e3,g3] c3 [e3,g3] c3 [e3,g3]]:v0.35"),
                score: "bass _m.g._légère [ c3:8 e3+g3:8 c3:8 e3+g3:8 ] [ c3:8 e3+g3:8 c3:8 e3+g3:8 ]",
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
                text: "Le passage entre les deux barres à points se joue deux fois. Pour une \
                       seule mesure, « !2 » suffit.",
                code: Code::Phrases("theme:\n[e5@4 g5@4]", "<\n  $theme\n  $theme\n  [c5]!2\n>"),
                score: "|: e5:2 g5:2 :| c5:1 | c5:1",
            },
            Sign {
                name: "1re et 2e fois",
                text: "La fin change à la reprise : écrivez le passage commun, la première \
                       fin, le passage, puis la seconde.",
                code: Code::Phrases(
                    "theme:\n[e5@4 c5@4]",
                    "<\n  $theme\n  [g5] // 1re fois\n  $theme\n  [c5] // 2e fois\n>",
                ),
                score: "|: e5:2 c5:2 | 1.{ g5:1 } :| 2.{ c5:1 }",
            },
            Sign {
                name: "D.C., D.S., segno, coda, Fine",
                text: "« D.C. » : reprenez au début ; « D.S. » : au signe « segno » ; « al \
                       coda » : sautez au signe de la coda ; « al Fine » : arrêtez-vous à \
                       « Fine ». Écrivez les phrases dans l'ordre réel.",
                code: Code::Phrases("a:\n[c5]\nb:\n[e5]\ncoda:\n[g5]", "<$a $b $a $coda>"),
                score: "segno c5:1 tocoda | e5:1 >D.S._al_coda | coda g5:1",
            },
            Sign {
                name: "Doigtés : les petits chiffres près des notes",
                text: "1 pour le pouce, 5 pour l'auriculaire : une aide au pianiste, sans \
                       effet sur le son. Ignorez-les.",
                code: Code::Motif("[c5@2 e5@2 g5@4]"),
                score: "c5:4*1 e5:4*3 g5:2*5",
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
    // Les tests lisent toutes les partitions.
    let Ok(score) = Score::parse(sign.score) else {
        return;
    };
    let size = score::size(&score);
    let beside = ui.available_width() - size.0 * SPACE >= TEXT_WIDTH;
    let picture = |ui: &mut Ui| card(ui, size, |s| score::draw(&score, s));
    let words = |ui: &mut Ui| {
        ui.vertical(|ui| {
            ui.label(sign.text);
            show_code(ui, &sign.code);
        });
    };
    if beside {
        ui.horizontal_top(|ui| {
            picture(ui);
            words(ui);
        });
    } else {
        picture(ui);
        words(ui);
    }
}

fn show_code(ui: &mut Ui, code: &Code) {
    match *code {
        Code::Motif(text) => show_text(ui, None, "Motif", text),
        Code::Tempo(text) => show_text(ui, None, "Tempo", text),
        Code::Phrases(phrases, motif) => {
            show_text(ui, Some("Module « Phrases »"), "Phrases", phrases);
            show_text(ui, Some("Module « Motif »"), "Motif", motif);
        }
        Code::Hands(right, left) => {
            show_text(ui, Some("Motif « Main droite »"), "Motif", right);
            show_text(ui, Some("Motif « Main gauche »"), "Motif", left);
        }
        Code::Meters(meters) => {
            for (signature, text) in meters {
                let title = format!("Motif, mesure réglée sur {signature}");
                show_text(ui, Some(&title), "Motif", text);
            }
        }
    }
}

/// Le texte d'un module, sous `title`, et de quoi le copier.
fn show_text(ui: &mut Ui, title: Option<&str>, module: &str, text: &str) {
    if let Some(title) = title {
        ui.label(RichText::new(title).weak());
    }
    ui.horizontal(|ui| {
        egui::Frame::new()
            .fill(Color32::from_black_alpha(90))
            .corner_radius(4.0)
            .inner_margin(6.0)
            .show(ui, |ui| {
                ui.set_max_width((ui.available_width() - 60.0).max(120.0));
                ui.add(egui::Label::new(RichText::new(text).monospace()).wrap());
            });
        if ui
            .small_button("Copier")
            .on_hover_text(format!("Texte d'un module « {module} »."))
            .clicked()
        {
            ui.ctx().copy_text(text.to_owned());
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
    use ear_patch::{ModuleKind, Patch, TimeSignature, parse_pattern, parse_program};

    use super::*;

    fn signs() -> impl Iterator<Item = &'static Sign> {
        SECTIONS.iter().flat_map(|section| section.signs)
    }

    /// Une note entendue : son début en unités de partition, sa hauteur et sa
    /// vélocité.
    #[derive(Debug, Clone, Copy)]
    struct Heard {
        at: u32,
        note: u8,
        velocity: f32,
    }

    /// Ce que joue le Motif `text` dans un patch chiffré `signature`, avec
    /// les phrases `phrases` ; et la longueur de sa boucle.
    fn played(signature: &str, phrases: Option<&str>, text: &str) -> (Vec<Heard>, u32) {
        let (count, unit) = signature.split_once('/').unwrap();
        let signature = TimeSignature::new(count.parse().unwrap(), unit.parse().unwrap()).unwrap();
        let mut patch = Patch::new();
        patch.set_time_signature(signature);
        if let Some(phrases) = phrases {
            let module = patch.add_node(ModuleKind::Phrases, [0.0, 0.0]);
            patch.set_program(module, phrases.to_owned()).unwrap();
        }
        let module = patch.add_node(ModuleKind::Pattern, [0.0, 0.0]);
        patch.set_program(module, text.to_owned()).unwrap();
        let pattern = patch.node(module).unwrap().pattern_in(&patch.form());
        // Un temps vaut 48 unités.
        let units = |beats: f64| (beats * 48.0).round() as u32;
        let notes = pattern.notes.iter().map(|note| Heard {
            at: units(note.start),
            note: note.note,
            velocity: note.velocity,
        });
        (notes.collect(), units(pattern.length()))
    }

    /// Les notes de `staff` entendues telles qu'elles sont écrites : retire
    /// de `heard` celles qu'elles expliquent.
    fn explain(name: &str, staff: &crate::score::Staff, heard: &mut Vec<Heard>) {
        for voice in &staff.voices {
            let mut tied = false;
            for note in voice {
                let again = std::mem::replace(&mut tied, note.tied);
                if again {
                    continue;
                }
                let pitches: Vec<u8> = note
                    .pitches
                    .iter()
                    .map(|pitch| pitch.midi() + 12 * note.octave as u8)
                    .collect();
                if pitches.is_empty() {
                    continue;
                }
                let ornament = ["tr", "mord", "lmord", "turn", "trem"];
                let ornament = note.marks.iter().any(|mark| ornament.contains(mark));
                if ornament || !note.graces.is_empty() {
                    // Plusieurs notes, dans la place de celle qui est écrite.
                    let within = |h: &Heard| h.at >= note.at && h.at < note.at + note.length;
                    let inside: Vec<Heard> = heard.iter().copied().filter(|h| within(h)).collect();
                    assert!(inside.len() > 1, "{name} : {inside:?}");
                    assert!(inside.iter().any(|h| h.at == note.at), "{name}");
                    let wanted = note.graces.iter().map(|grace| grace.0.midi());
                    for pitch in wanted.chain(pitches) {
                        assert!(inside.iter().any(|h| h.note == pitch), "{name} : {pitch}");
                    }
                    heard.retain(|h| !within(h));
                    continue;
                }
                // Un arpège égrène l'accord sur le début de la note.
                let late = if note.marks.contains(&"arp") { 47 } else { 0 };
                for pitch in pitches {
                    let found = heard
                        .iter()
                        .position(|h| h.note == pitch && h.at >= note.at && h.at <= note.at + late);
                    let Some(found) = found else {
                        panic!("{name} : {pitch} à {} manque dans l'exemple", note.at);
                    };
                    let found = heard.remove(found);
                    // Une nuance écrite est celle qu'on entend.
                    let accented = ["acc", "marc", "ten"];
                    let accented = note.marks.iter().any(|mark| accented.contains(mark));
                    let velocity =
                        note.dynamic
                            .filter(|_| !accented)
                            .map(|dynamic| match dynamic {
                                "sfz" => 1.0,
                                "fp" => 0.85,
                                _ => {
                                    let known = DYNAMICS.iter().find(|d| d.0 == dynamic);
                                    known.expect(name).2.parse().unwrap()
                                }
                            });
                    if let Some(velocity) = velocity {
                        assert!(
                            (found.velocity - velocity).abs() < 0.01,
                            "{name} : {} au lieu de {velocity}",
                            found.velocity
                        );
                    }
                }
            }
        }
    }

    /// Ordre dans lequel les mesures écrites se jouent, quand des renvois
    /// les font revenir.
    fn order(name: &str) -> Option<&'static [usize]> {
        match name {
            "Barres de reprise" => Some(&[0, 0, 1, 2]),
            "1re et 2e fois" | "D.C., D.S., segno, coda, Fine" => Some(&[0, 1, 0, 2]),
            _ => None,
        }
    }

    /// La partition avec ses mesures dans l'ordre où on les joue.
    fn unfolded(score: &Score, order: &[usize]) -> Score {
        let mut unfolded = score.clone();
        for staff in &mut unfolded.staves {
            for voice in &mut staff.voices {
                let written = voice.clone();
                let measure = crate::score::WHOLE;
                *voice = order
                    .iter()
                    .enumerate()
                    .flat_map(|(place, &bar)| {
                        let notes = written.iter();
                        let notes = notes.filter(move |n| n.at / measure == bar as u32);
                        notes.map(move |note| {
                            let mut note = note.clone();
                            note.at = note.at % measure + place as u32 * measure;
                            note
                        })
                    })
                    .collect();
            }
        }
        unfolded
    }

    #[test]
    fn every_score_shows_what_its_example_plays() {
        for sign in signs() {
            let name = sign.name;
            let score = Score::parse(sign.score).unwrap_or_else(|e| panic!("{name} : {e}"));
            let score = order(name).map_or_else(|| score.clone(), |o| unfolded(&score, o));
            let signature = ["6/8", "3/4"]
                .into_iter()
                .find(|signature| sign.score.contains(signature))
                .unwrap_or("4/4");
            // Pour chaque portée écrite, ce qu'on en entend.
            let mut heard: Vec<(Vec<Heard>, u32)> = match sign.code {
                Code::Motif(text) => vec![played(signature, None, text)],
                Code::Phrases(phrases, motif) => vec![played("4/4", Some(phrases), motif)],
                Code::Hands(right, left) => {
                    vec![played("4/4", None, right), played("4/4", None, left)]
                }
                Code::Meters(meters) => {
                    // Les mesures se suivent sur une portée.
                    let mut notes = Vec::new();
                    let mut length = 0;
                    for (signature, text) in meters {
                        let (found, long) = played(signature, None, text);
                        notes.extend(found.into_iter().map(|mut h| {
                            h.at += length;
                            h
                        }));
                        length += long;
                    }
                    vec![(notes, length)]
                }
                Code::Tempo(program) => {
                    // Autant de mesures que le programme en compte.
                    let bars: u32 = program
                        .split_whitespace()
                        .filter_map(|step| step.split_once('@'))
                        .map(|(_, long)| long.trim_end_matches('m').parse::<u32>().unwrap())
                        .sum();
                    assert_eq!(score.length(), bars * crate::score::WHOLE, "{name}");
                    continue;
                }
            };
            // Deux portées d'un seul motif se partagent ce qu'on entend.
            let staves = score.staves.chunks(score.staves.len() / heard.len());
            assert_eq!(staves.len(), heard.len(), "{name}");
            for (staves, (notes, length)) in staves.zip(&mut heard) {
                // Le point d'orgue dure plus qu'écrit.
                if name != "Point d'orgue" {
                    assert_eq!(*length, score.length(), "{name} : durée");
                }
                for staff in staves {
                    explain(name, staff, notes);
                }
                assert!(
                    notes.is_empty(),
                    "{name} : jouées sans être écrites {notes:?}"
                );
            }
        }
    }

    #[test]
    fn every_example_is_accepted_by_its_module() {
        for sign in signs() {
            let texts = match sign.code {
                Code::Motif(text) | Code::Phrases(_, text) => vec![text],
                Code::Hands(right, left) => vec![right, left],
                Code::Meters(meters) => meters.iter().map(|meter| meter.1).collect(),
                Code::Tempo(text) => {
                    let read = parse_program(text, 20.0..300.0);
                    assert!(read.is_ok(), "{} : {text} → {read:?}", sign.name);
                    Vec::new()
                }
            };
            for text in texts {
                let read = parse_pattern(text, 0);
                assert!(read.is_ok(), "{} : {text} → {read:?}", sign.name);
            }
        }
    }

    #[test]
    fn every_sign_is_drawn() {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                vec2(900.0, 40_000.0),
            )),
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, show);
        });
    }
}
