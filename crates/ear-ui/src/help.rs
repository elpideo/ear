//! Aide intégrée : à quoi sert chaque module, comment le brancher, et, dans
//! l'aide générale, ce que veulent dire les couleurs des broches.

use ear_patch::{MIXER_SLOTS, ModuleKind, Port, SignalKind, ValueKind};
use egui::{RichText, Ui};

use crate::viewer::{AUDIO_COLOR, CONTROL_COLOR, draw_shape};

/// Aide d'un module.
pub(crate) struct ModuleHelp {
    /// À quoi sert le module.
    pub summary: &'static str,
    /// Comment le brancher, avec un exemple.
    pub wiring: &'static str,
}

/// Aide d'un module.
pub(crate) fn module_help(kind: ModuleKind) -> ModuleHelp {
    let (summary, wiring) = match kind {
        ModuleKind::Tempo => (
            "Tempo du patch : il cadence séquenceurs et piano rolls, et bat les temps et \
             les mesures. Il remplace le tempo de la barre du haut, qui le reprend ; sa \
             prise permet de faire varier le tempo. Seul le premier module « Tempo » du \
             patch principal règle le tempo ; dans un hôte, la position de lecture reste \
             celle de l'hôte. Les autres modules « Tempo » sont des horloges à part : ils \
             battent leur propre tempo, et leur sortie « Position » cadence les \
             séquenceurs et piano rolls qu'on y branche (entrée « Horloge »). Deux \
             tempos peuvent ainsi jouer ensemble, par exemple pour une transition.\n\n\
             Programme : un texte à la manière de Strudel, appliqué par Ctrl+Entrée \
             (⌘+Entrée) ou en quittant le champ. « 60@20s 120@10s >40@5s » : 20 \
             secondes à 60, 10 secondes à 120, puis une rampe jusqu'à 40 en 5 secondes. \
             Une durée se donne en secondes (s), en temps (t) ou en mesures (m) ; sans \
             durée, une mesure. « 90..140@2m » part de 90 et monte à 140 ; « [ … ]!4 » \
             joue un groupe quatre fois ; « // » commence un commentaire. Dès la \
             lecture, le tempo suit le programme, et le segment joué s'allume dans le \
             texte. À la fin, « En boucle », il recommence ; « Une fois », il garde son dernier tempo. \
             Écrit tout entier en temps ou en mesures, le programme du tempo du patch \
             suit la position de lecture : la placer dans la frise ou boucler un passage \
             donne le tempo de l'endroit. Avec des durées en secondes, il compte le temps \
             écoulé depuis le lancement.",
            "« Temps » vaut 1 pendant la première moitié de chaque temps, « Mesure » \
             pendant celle du premier temps de chaque mesure du morceau, lecture \
             lancée : branchez-les sur le gate d'une enveloppe ou d'un échantillonneur \
             pour jouer en rythme.",
        ),
        ModuleKind::Curve => (
            "Des valeurs dans le temps, écrites comme le programme du module « Tempo » : \
             « 0..1@2s 1@1m >0@4t » monte de 0 à 1 en 2 secondes, tient 1 pendant une \
             mesure, puis redescend à 0 en 4 temps. Écrite tout entière en temps ou en \
             mesures, elle suit la position de lecture : placer la lecture dans la frise \
             ou boucler un passage donne la valeur de l'endroit. Avec des durées en \
             secondes, elle part du début à chaque lecture et compte le temps écoulé. Si \
             son entrée « Déclencheur » est câblée, chaque front montant la relance, \
             lecture lancée ou non. À la fin, « En boucle », elle recommence ; « Une fois », \
             elle garde sa dernière valeur. Pendant qu'elle joue, l'étape en cours s'allume dans le \
             texte.",
            "Branchée sur la prise d'un réglage, elle en donne la valeur même, dans son \
             unité (Hz, bpm, secondes…), au lieu de déplacer le potentiomètre : « 880 » \
             sur la coupure d'un filtre la met à 880 Hz. Branchée sur une autre entrée, \
             elle donne sa valeur telle quelle.",
        ),
        ModuleKind::Keyboard => (
            "Point d'entrée des notes : celles du clavier MIDI et celles du clavier à \
             l'écran, jouable à la souris (plus bas sur la touche : plus fort). Les notes jouées s'écrivent à droite, en notation \
             anglo-saxonne (C4 : do central) et classique (Do), décalage d'octave compris. Il \
             règle aussi la polyphonie. « ● Enregistrer » \
             note ce qui est joué pendant la lecture (elle attend qu'on la lance), calé sur \
             la double croche ; après « ■ Arrêter », « Copier » met le texte du motif dans \
             le presse-papier, et « Créer un Motif » ajoute un module « Motif » qui le \
             rejoue, branché à la place du clavier.",
            "Branchez « Hauteur » sur l'entrée « Hauteur » d'un oscillateur, et « Gate » \
             sur l'entrée « Gate » d'une enveloppe. « Vélocité », branchée sur l'entrée du \
             même nom d'une enveloppe ou d'un instrument, fait jouer plus ou moins fort selon \
             la frappe. Sans clavier, aucune note jouée ne \
             parvient au patch.",
        ),
        ModuleKind::MidiInput => (
            "Reçoit un clavier MIDI en entier : les notes, leur force, la pédale de maintien, \
             les molettes de hauteur et de modulation. « Reçoit » montre les notes tenues. \
             Quand on choisit un instrument sur le clavier, les modules « Instrument » \
             branchés ici le prennent (« Suivre l'instrument »). Les voix sont communes à \
             toutes les entrées de notes du patch : c'est le plus grand nombre qui compte.",
            "« Hauteur », « Gate » et « Vélocité » vers un module « Instrument », ou vers un \
             oscillateur et une enveloppe. « Modulation » vers la prise d'un réglage : la \
             coupure d'un filtre, par exemple. Une seule entrée de notes suffit : « Entrée \
             MIDI » ou « Clavier ». Dans le plugin, les molettes, la pédale et le choix de \
             l'instrument ne sont pas transmis.",
        ),
        ModuleKind::MidiOutput => (
            "Fait jouer un appareil MIDI branché à l'ordinateur, avec ses propres sons : un \
             clavier, un synthétiseur. Le menu choisit l'instrument sur l'appareil, parmi les \
             128 de General MIDI ; « Son choisi : Sur l'appareil » lui laisse le sien. Le son \
             sort de l'appareil, pas d'Ear : il n'est ni traité ni enregistré.",
            "« Hauteur », « Gate » et « Vélocité » depuis un motif, un séquenceur, un piano \
             roll ou une entrée MIDI. Pour plusieurs instruments à la fois, un module et un \
             canal pour chacun ; le canal 10 est souvent celui de la batterie. Si le clavier joue en \
             double ce que vous y jouez, coupez son « Local Control ». Le module n'envoie rien \
             dans le plugin.",
        ),
        ModuleKind::Sequencer => (
            "Joue en boucle une suite de huit pas, au tempo. Chaque pas a sa note et peut \
             être éteint ; un accord peut être joué sur chaque pas. « Vélocité » règle la \
             force des pas, et « Accent » ceux qui jouent à pleine force. En tête du module, « À la demande » : il ne joue plus de lui-même, un départ le lance au \
             début de la mesure suivante (voir « Granularité »), il joue ses pas une fois, et il ne \
             reprend que si le départ est encore donné à sa fin. Le gros bouton donne le départ, puis \
             compte en clignotant les temps qui restent ; plein, il joue, et un nouveau clic retire le \
             départ : le bouton passe au noir, le module va au bout puis se tait. Sa prise, à gauche, \
             reçoit un câble, une macro ou la commande à distance. Le départ se donne aussi d'avance, \
             dans la frise. « En boucle », il tourne sans fin.",
            "Se branche comme un clavier : « Hauteur » vers un oscillateur, « Gate » vers \
             une enveloppe. Il ne joue que pendant la lecture (bouton ▶ de la version \
             autonome, ou lecture de l'hôte).",
        ),
        ModuleKind::PianoRoll => (
            "Mélodie dessinée sur une grille et jouée en boucle au tempo : une ligne par \
             demi-ton, une case par double croche. La grille montre deux octaves ; la \
             ligne du do 3 (C3) est colorée. Option + glisser une note vers le haut ou le bas \
             règle sa vélocité : plus elle est claire, plus elle est forte. En tête du module, « À la demande » : il ne joue plus de lui-même, un départ le lance au \
             début de la mesure suivante (voir « Granularité »), il joue sa boucle une fois, et il ne \
             reprend que si le départ est encore donné à sa fin. Le gros bouton donne le départ, puis \
             compte en clignotant les temps qui restent ; plein, il joue, et un nouveau clic retire le \
             départ : le bouton passe au noir, le module va au bout puis se tait. Sa prise, à gauche, \
             reçoit un câble, une macro ou la commande à distance. Le départ se donne aussi d'avance, \
             dans la frise. « En boucle », il tourne sans fin.",
            "Se branche comme un clavier : « Hauteur » vers un oscillateur, « Gate » vers \
             une enveloppe. Il ne joue que pendant la lecture.",
        ),
        ModuleKind::Pattern => (
            "Séquenceur écrit en texte, dans la mini-notation de Strudel. Le texte \
             s'applique par Ctrl+Entrée (⌘+Entrée) ou en quittant le champ. Pendant la \
             lecture, les notes jouées s'allument dans le texte. Le motif boucle dès \
             qu'il se répète, et il a autant de voix que de notes jouées ensemble. Les \
             règles d'écriture sont listées plus bas. Tab, dans le texte (ou le bouton \
             « Notes »), ouvre au bas de l'écran les notes de la section où se \
             trouve le curseur, comme elles seront jouées : glisser une note de haut en \
             bas change sa hauteur, et la fait entendre ; de gauche à droite, sa durée \
             (« :d »), sans déplacer les autres. Seul son mot change dans le texte, resté \
             visible : une note écrite une fois et jouée plusieurs fois change partout. \
             Les notes d'une phrase appelée, plus ternes, se règlent de la même façon : \
             elles sont réécrites dans leur module « Phrases », et changent partout où \
             la phrase est jouée. Restent grises celles d'une phrase écrite dans un \
             autre niveau du patch. Tab passe du texte aux notes et retour. Les notes tiennent \
             le tiers bas de l'écran ; ouvertes depuis d'autres modules, elles s'y rangent \
             côte à côte. La dernière touchée est entourée, et « Échap » ou « × » la \
             ferme. Pincer, ou ⌘ + molette, étire le temps ; la même chose avec Option (Alt) étire les \
             hauteurs. Les mesures sont numérotées au bas de la grille, et une tête de \
             lecture rouge la parcourt quand le motif joue. Le bouton « Proposer » tire \
             un texte tout écrit : une basse, des accords, un arpège ou une mélodie, \
             d'après quatre réglages (« Densité », « Ambitus », « Mouvement », \
             « Surprise »). La basse, les accords et l'arpège sont écrits en degrés de \
             l'accord (« °1 », « ° ») : ils suivent la grille du morceau ; la mélodie \
             est écrite dans la tonalité, sur les accords de la section choisie. Le \
             panneau montre les notes et le texte ; « Autre tirage » en tire un autre \
             avec les mêmes réglages, « ◀ » revient au précédent. Dans l'application, \
             « ▶ Écouter » fait entendre la proposition seule, en boucle, sans rien \
             changer au morceau, par l'instrument de General MIDI branché sur le module \
             ou, à défaut, une basse ou un piano ; elle suit les réglages. « Garder » \
             l'écrit dans le module, à la place du texte de la section choisie (celle \
             où se trouvait le curseur) : c'est un texte ordinaire, à retoucher à la \
             main, et « Annuler » rend l'ancien. Le bouton « Varier » tire une autre \
             version d'un texte déjà écrit (une section, ou tout le texte), d'après trois \
             réglages : « Ornements » (notes de passage, broderies, notes redites), \
             « Rythme » (notes déplacées, tenues, pointées ou tues) et « Notes » (des \
             hauteurs retirées de proche en proche, à la manière des motifs du morceau ; \
             la première note reste). Seuls les pas touchés changent : le reste du \
             texte, sa mise en page et sa façon d'écrire les notes (par leur nom, en \
             degrés) restent. « Origine » montre et fait entendre le texte de départ, \
             pour comparer. « Remplacer » écrit la variation à sa place ; « À la suite » \
             garde les deux, qui jouent à tour de rôle (« <[texte] [variation]> »). En tête du module, « À la demande » : il ne joue plus de lui-même, un départ le lance au \
             début de la mesure suivante (voir « Granularité »), il joue son texte une fois, et il ne \
             reprend que si le départ est encore donné à sa fin. Le gros bouton donne le départ, puis \
             compte en clignotant les temps qui restent ; plein, il joue, et un nouveau clic retire le \
             départ : le bouton passe au noir, le module va au bout puis se tait. Sa prise, à gauche, \
             reçoit un câble, une macro ou la commande à distance. Le départ se donne aussi d'avance, \
             dans la frise. Écrit par sections, il joue la section où le départ est donné. « En boucle », \
             il tourne sans fin.",
            "Se branche comme un clavier : « Hauteur » vers un oscillateur, « Gate » vers \
             une enveloppe. Pour les nuances, « Vélocité » vers l'entrée de même nom de \
             l'enveloppe. Il ne joue que pendant la lecture ; branché sur la sortie \
             « Position » d'un module « Tempo », il joue à ce tempo.",
        ),
        ModuleKind::Text => (
            "Un commentaire posé dans le patch : ce que fait une partie, un réglage à \
             essayer, une idée à reprendre. Il n'a ni prise ni effet sur le son.",
            "Écrivez dans le champ. La poignée en bas à droite l'étire ; un double-clic \
             dessus lui rend sa taille d'origine.",
        ),
        ModuleKind::Image => (
            "Une image affichée dans le patch : schéma, photo, décor. Elle n'a ni prise \
             ni effet sur le son, et reste derrière les câbles et les autres modules.",
            "Choisissez un fichier PNG, JPEG ou BMP (bouton « Choisir… »). La poignée en bas à \
             droite l'étire sans la déformer. Elle se saisit par sa barre de titre ; \
             ailleurs, l'image se comporte comme le fond. Le projet retient le chemin \
             du fichier, pas l'image elle-même : le menu « Lien » le rend relatif au \
             projet ou absolu.",
        ),
        ModuleKind::Phrases => (
            "Phrases du morceau : des suites de notes écrites une fois, que les modules \
             « Motif » et « Percussions » appellent par leur nom. Chaque ligne « nom: » \
             ouvre une phrase, jusqu'à la suivante ; son texte s'écrit comme un motif, ou \
             comme un rythme pour une phrase de percussions. Dans un motif, « $nom » joue \
             la phrase, « $nom+12 » la transpose de douze demi-tons vers le haut, et tout \
             ce qui vaut pour un groupe vaut pour elle (« $nom*2 », « $nom:v0.5 »). Dans \
             une alternance, elle tient toutes ses mesures : « <$couplet $refrain> » les \
             enchaîne. Une phrase peut en appeler une autre. Corriger une phrase la corrige partout où \
             elle est appelée. Le texte s'applique par Ctrl+Entrée (⌘+Entrée) ou en \
             quittant le champ. Sous le texte, un aperçu dessine la phrase où se trouve \
             le curseur, ou celle dont on clique le nom : ses notes sur une grille, sa \
             longueur et l'étendue de ses notes ; il ne se modifie pas. Tab, dans le \
             texte (ou le bouton « Notes »), ouvre au bas de l'écran les notes de cette \
             phrase, qui se règlent à la souris, comme celles d'un motif : de haut en bas leur \
             hauteur, de gauche à droite leur durée. Une note déplacée s'entend si un \
             motif câblé appelle la phrase : c'est lui qui la joue. Une phrase de \
             percussions n'a rien à y régler. Dans \
             l'application, « ▶ » joue cette phrase seule, sans lancer la lecture ni \
             toucher au reste du patch ; « ■ » l'arrête. « En boucle », choisi d'office, \
             la fait reprendre sans fin ; « Une fois », elle joue une fois. Le menu d'à côté \
             choisit ce qui la joue : un instrument de General MIDI, ou une boîte à \
             rythmes du module « Percussions » (808, 909). Une phrase écrite pour ce \
             module (« bd sd ») est toujours jouée par une boîte à rythmes ; une phrase \
             en notes qu'une « Batterie MIDI » joue dans le morceau garde sa batterie, et \
             une boîte à rythmes joue des notes par la batterie qui lui ressemble. Le \
             bouton « Varier » tire une autre version de la phrase où se trouve le \
             curseur : ornements, rythme déplacé, notes retirées à la manière des motifs \
             du morceau. Elle s'écoute avant d'être gardée ; « Remplacer » l'écrit à la \
             place de la phrase, « Nouvelle phrase » l'écrit à sa suite sous un nom \
             voisin (« theme2 »), qu'un motif appelle comme les autres.",
            "Aucun câble : le module ne joue rien lui-même. Posez-le près des motifs qui \
             s'en servent. Ses phrases valent pour tout le morceau, groupes compris ; un \
             nom écrit dans deux modules désigne la première phrase. Coupé, le module \
             retire ses phrases : les motifs qui les appellent les jouent muettes.",
        ),
        ModuleKind::Percussion => (
            "Boîte à rythmes écrite en texte, dans la mini-notation de Strudel : « bd sd, \
             hh*8 ». Les sons sont synthétisés dans le module, à la manière d'une 808 ou \
             d'une 909, sans fichier à fournir. Le bouton « Rythmes » propose des motifs \
             tout prêts, à modifier ensuite. Le bouton « Proposer » en tire un d'après \
             quatre réglages : « Densité » (peu de coups, ou beaucoup), « Instruments » \
             (de la grosse caisse et de la caisse claire seules à la batterie entière), \
             « Mouvement » (notes fantômes, charleston ouverte) et « Surprise » \
             (contretemps, mesures qui diffèrent). « Autre tirage » en tire un autre, \
             « ▶ Écouter » le fait entendre seul dans l'application, sans rien changer \
             au morceau, et « Garder » l'écrit dans le module, à la place du texte de la \
             section choisie. Le bouton « Varier » tire une autre version du rythme déjà \
             écrit, d'après deux réglages : « Ornements » (coups doublés, notes fantômes) \
             et « Rythme » (coups déplacés, tenus ou tus) ; « Remplacer » l'écrit à sa \
             place, « À la suite » garde les deux, qui jouent à tour de rôle. Le texte s'applique par Ctrl+Entrée \
             (⌘+Entrée) ou en quittant le champ ; pendant la lecture, les coups joués \
             s'allument. Un charleston fermé étouffe l'ouvert. Les noms et les règles \
             d'écriture sont listés plus bas. En tête du module, « À la demande » : il ne joue plus de lui-même, un départ le lance au \
             début de la mesure suivante (voir « Granularité »), il joue son texte une fois, et il ne \
             reprend que si le départ est encore donné à sa fin. Le gros bouton donne le départ, puis \
             compte en clignotant les temps qui restent ; plein, il joue, et un nouveau clic retire le \
             départ : le bouton passe au noir, le module va au bout puis se tait. Sa prise, à gauche, \
             reçoit un câble, une macro ou la commande à distance. Le départ se donne aussi d'avance, \
             dans la frise. Écrit par sections, il joue la section où le départ est donné. « En boucle », \
             il tourne sans fin.",
            "Sa sortie est un son : branchez-la directement sur la sortie générale, un \
             mixeur ou un effet, sans oscillateur ni enveloppe. Il ne joue que pendant la \
             lecture ; branché sur la sortie « Position » d'un module « Tempo », il joue à \
             ce tempo. Pour traiter la grosse caisse à part, mettez-la dans un second \
             module.",
        ),
        ModuleKind::Transcriber => (
            "Écoute un son, le micro par exemple, et en tire des notes, une à la fois : \
             il cherche la hauteur de ce qu'il entend et la ramène au demi-ton le plus \
             proche. Une voix qui chante un peu trop haut ou trop bas garde ses \
             intervalles : il se règle sur son diapason. Le module affiche la note entendue. « Seuil » : en dessous de ce \
             niveau, il n'entend rien ; « Tenue » : le temps qu'une hauteur doit tenir \
             pour devenir une note (plus long, moins de fausses notes, plus de retard) ; \
             une voix glisse vers sa note : comptez 0,15 à 0,2 s pour elle. Une voix \
             d'homme sonne une octave sous la note du même nom chantée par une femme : \
             remontez l'instrument de 12 demi-tons s'il le faut. \
             « ● Enregistrer » note ce qu'il entend pendant la lecture (elle attend qu'on \
             la lance) et le rapproche du tempo : chaque note est remise à sa place \
             (il l'entend avec un peu de retard), posée sur la double croche la plus \
             proche, et les hésitations plus courtes qu'une triple croche rejoignent la \
             note voisine. Les sorties, elles, jouent ce qu'il entend sans attendre. \
             Après « ■ Arrêter », « Copier » met \
             le texte du motif dans le presse-papier, et « Créer un Motif » ajoute un \
             module « Motif » qui le rejoue.",
            "Branchez la sortie d'un micro (ou d'un échantillonneur) sur « Entrée ». Ses \
             sorties se branchent comme celles d'un clavier : « Hauteur » vers un \
             oscillateur, « Gate » vers une enveloppe, « Vélocité » vers l'entrée de même \
             nom de l'enveloppe, et l'oscillateur double ce qui est chanté. Il marche \
             mieux sur une voix ou un instrument seul, qui joue une note à la fois.",
        ),
        ModuleKind::Microphone => (
            "Son du micro, ou d'une autre entrée audio de l'ordinateur, choisie dans le \
             module. Le système demande l'autorisation d'utiliser le micro la première \
             fois. Seule l'application autonome a une entrée : dans un plugin, il reste \
             muet. « ● Enregistrer » capte ce qu'il entend dans un fichier WAV, comme un \
             enregistreur (dossier et nom au choix). Une fois la prise faite, le micro la \
             rejoue comme une « Bande son » : début, durée, fondus, mode de lecture et \
             départs, sa piste sur la frise et son bouton dans la Box ; d'ici là, ces \
             contrôles sont inactifs. Une nouvelle prise remplace l'ancienne, et « ✕ » \
             l'oublie : le micro s'entend de nouveau en direct.",
            "Branchez « Sortie » sur un transcripteur pour en tirer des notes, sur un \
             enregistreur pour l'enregistrer, ou dans une chaîne d'effets. Vers la sortie \
             générale, prenez un casque : avec des haut-parleurs, le micro reprend ce \
             qu'ils jouent, et le son s'emballe (larsen).",
        ),
        ModuleKind::Oscillator => (
            "Source sonore de base : produit une onde (sinus, scie, carré, triangle) à la \
             hauteur demandée.",
            "Entrée « Hauteur » : la sortie « Hauteur » d'un clavier. Sortie : vers un \
             filtre, un VCA ou directement la sortie. Sans câble de hauteur, il joue le do \
             central en continu. Pour de la FM, branchez un second oscillateur sur \
             l'entrée « FM » et montez l'indice FM.",
        ),
        ModuleKind::Wavetable => (
            "Oscillateur dont le timbre se déplace entre plusieurs formes d'onde d'une \
             table, selon la position.",
            "Comme un oscillateur : « Hauteur » depuis un clavier, sortie vers un filtre ou \
             un VCA. Branchez un LFO ou une enveloppe sur « Position » pour que le timbre \
             évolue.",
        ),
        ModuleKind::Harmonics => (
            "Oscillateur additif : à partir d'une hauteur, une sinusoïde (la fondamentale) \
             et ses cinq harmoniques suivantes, à 2, 3, 4, 5 et 6 fois sa fréquence. \
             Chacune a son niveau, comme les tirettes d'un orgue : c'est leur dosage qui \
             fait le timbre. Au-delà d'un total de 1, le volume est ramené à 1.",
            "Comme un oscillateur : « Hauteur » depuis un clavier ou un motif, sortie vers \
             un VCA. Branchez une enveloppe sur la prise d'un niveau pour qu'une harmonique \
             s'éteigne avant les autres.",
        ),
        ModuleKind::FilteredNoise => (
            "Deux bandes de bruit blanc centrées sur la note reçue (le do central sans \
             câble), chacune réglée par son écart à la note et son niveau. Très serrée \
             (0,3 %), une bande chante comme une flûte, ou comme une corne de brume dans \
             le grave, sans gargouillis ; large (30 % et plus), elle fait un souffle. La \
             première donne ainsi la note, la seconde le souffle autour. Entre les deux \
             (1 à 10 %), le bruit bouillonne, comme dans l'eau. Le volume d'une bande ne \
             dépend que de son niveau.",
            "« Hauteur » depuis un clavier ou un motif (facultatif), sortie vers un VCA \
             piloté par une enveloppe. Pour un vent, la première bande muette et un LFO \
             lent sur « Hauteur ».",
        ),
        ModuleKind::Noise => (
            "Bruit blanc : un souffle qui contient toutes les fréquences. Utile pour les \
             percussions, le vent, les attaques.",
            "Sortie vers un filtre (pour colorer le souffle) puis un VCA piloté par une \
             enveloppe.",
        ),
        ModuleKind::DrumKit => (
            "Batterie de General MIDI : chaque note reçue frappe une percussion, la même que \
             sur la plupart des appareils et des logiciels (36 : grosse caisse, 38 : caisse \
             claire, 42 : charleston fermé…). Les sons sont de vraies percussions \
             enregistrées, fournies avec Ear, en sept batteries. Les charlestons s'étouffent \
             l'un l'autre. La liste des notes est plus bas ; les autres se taisent, ou jouent \
             un son propre à la batterie.",
            "« Hauteur » depuis un motif écrit en numéros (« 36 38 [36 36] 38, 42*8 »), un \
             séquenceur, un piano roll ou une entrée MIDI. Ce seul câble suffit : le module \
             prend aussi le gate et la vélocité de cette source. Sa sortie est un son : \
             branchez-la directement sur la sortie générale, un mixeur ou un effet.",
        ),
        ModuleKind::Instrument => (
            "Joue l'un des 128 instruments de General MIDI, la liste commune à tous les \
             synthétiseurs et claviers MIDI : pianos, orgues, guitares, cordes, cuivres… \
             Les sons sont de vraies notes enregistrées, fournies avec Ear. Le nom de \
             l'instrument ouvre le menu, rangé par familles. Un instrument qu'on vient de \
             choisir se charge en arrière-plan : ses premières notes peuvent tarder un \
             instant.",
            "« Hauteur » et « Gate » depuis un clavier, un motif ou un piano roll ; \
             « Vélocité » depuis un motif (facultatif). Sortie directement vers la sortie \
             générale ou un effet : l'instrument a déjà son enveloppe. Pour un accord, \
             réglez plusieurs voix sur le clavier.",
        ),
        ModuleKind::Sound => (
            "Un son, et trois façons de s'en servir. On l'ouvre dans un fichier (WAV, MP3, \
             Ogg Vorbis, FLAC) avec « Choisir… », ou on l'enregistre : « Micro » ouvre \
             l'entrée audio, qui s'entend en direct tant que le module n'a pas de son, et \
             « ● Enregistrer » la capte dans un fichier WAV, que le module rejoue aussitôt. \
             « ✏ Éditer… », « Début », « Durée », les fondus et « Vitesse » le taillent, \
             l'accélèrent ou le ralentissent, comme pour une « Bande son ». Sans câble sur \
             « Hauteur », « Gate » et « Vélocité », il est calé sur le morceau : il a sa \
             piste sur la frise, « À la demande » et ses départs. Dès qu'un câble arrive sur \
             l'une de ces prises, ce sont les notes qui le jouent, comme un \
             échantillonneur : chaque note le reprend à son début, plus aigu ou plus grave \
             selon sa hauteur, et il quitte la frise. « Note du son » dit quelle note il \
             donne tel quel (« ▶ » la fait entendre au piano, pour comparer), et « Accord \
             fin » rattrape jusqu'à un demi-ton : une note de cette hauteur le joue sans le \
             transposer. Plus haut, le son passe plus vite et dure moins ; « Garde la \
             durée » lui laisse celle de sa note, au prix d'un peu de netteté.",
            "Seul, branchez « Gauche » et « Droite » sur la sortie générale ou un effet. \
             Pour le jouer en notes : « Hauteur » et « Gate » depuis un clavier, un motif \
             ou un séquenceur, « Vélocité » pour la force de chaque note (facultatif). \
             « En boucle », le son tourne tant que la note est tenue ; « Une fois », chaque \
             note le joue jusqu'au bout.",
        ),
        ModuleKind::Sampler => (
            "Lit un fichier WAV à chaque déclenchement, transposé selon la hauteur.",
            "« Gate » depuis un clavier ou un séquenceur, « Hauteur » depuis la même \
             source. Choisissez le fichier avec « Parcourir… », ou dans la bibliothèque par \
             le menu « Lien » de sa barre de titre. La note de référence est le do central : \
             le fichier y est lu à sa hauteur d'origine.",
        ),
        ModuleKind::Soundtrack => (
            "Joue un fichier son (WAV, MP3, Ogg Vorbis, FLAC) calé sur le morceau : une \
             ambiance, une voix, une prise, un bruitage. Le son commence avec le morceau et \
             suit la lecture quand on la déplace. « Début » dit où il commence dans le \
             fichier ; négatif, c'est un silence laissé avant lui, d'une mesure au plus. \
             « Durée » dit ce qui en est joué : d'office, jusqu'à la fin du fichier. Les \
             deux fondus adoucissent son entrée et sa sortie. « Vitesse » le fait passer \
             plus ou moins vite, à la même hauteur. « ▶ » l'écoute seul, sans le \
             reste du patch. « ✏ Éditer… » ouvre la bande : elle défile sous une tête de \
             lecture fixe, on la glisse en l'écoutant, on la grossit à la molette, et \
             « Placer le début » et « Placer la fin » retiennent l'endroit ; « Écouter le \
             résultat » y joue ce que le morceau jouera. En tête du module, trois modes. « Une fois » : le son suit le morceau et ne reprend pas. « \
             En boucle » : il reprend à sa fin. « À la demande » : un départ le lance au début de la \
             mesure suivante, il joue une fois, et un départ encore donné après lui le relance au début \
             d'une mesure. Le gros bouton donne ce départ, comme sa prise, à gauche, et la frise, où la \
             bande a sa piste : on y voit son volume. Le son ne change pas de vitesse avec le tempo.",
            "« Gauche » et « Droite » vers un mixeur ou la sortie ; un fichier mono sort des \
             deux côtés. « Horloge », facultative, reçoit la « Position » d'un module \
             « Tempo » : sans câble, la bande suit la lecture du morceau.",
        ),
        ModuleKind::Filter => (
            "Filtre passe-bas résonant : retire les aigus au-dessus de la fréquence de \
             coupure. C'est lui qui rend un son plus sombre ou plus brillant.",
            "« Entrée » : le son d'un oscillateur. « Coupure » : une modulation, par \
             exemple une enveloppe ou un LFO, dosée par le réglage « Modulation ». Sortie \
             vers un VCA.",
        ),
        ModuleKind::Envelope => (
            "Enveloppe ADSR : une courbe qui monte quand une touche est enfoncée (attaque, \
             déclin, maintien) et redescend quand elle est relâchée (relâche).",
            "« Gate » depuis un clavier. Sortie vers l'entrée « Niveau » d'un VCA pour \
             façonner le volume, ou vers « Coupure » d'un filtre pour façonner le timbre. \
             « Vélocité » depuis un motif : les notes jouées plus doucement montent moins \
             haut.",
        ),
        ModuleKind::Lfo => (
            "Oscillateur lent (moins de 50 Hz) : il ne s'entend pas, il fait bouger un \
             autre réglage (vibrato, trémolo, filtre qui ondule).",
            "Sortie vers une entrée bleue : « Coupure » d'un filtre, « Niveau » d'un VCA, \
             « Position » d'un panoramique ou d'une table d'ondes.",
        ),
        ModuleKind::Vca => (
            "Amplificateur commandé : règle le volume d'un son selon un signal de contrôle.",
            "« Entrée » : le son. « Niveau » : une enveloppe, pour que le son ne joue que \
             pendant la note. Sans câble de niveau, le son passe en permanence, au niveau \
             réglé.",
        ),
        ModuleKind::Mixer => (
            "Additionne des sons, chacun avec son niveau. « Master » règle ensuite le \
             niveau de leur somme, de 0 à 2. Il a deux entrées quand on le pose ; dès \
             qu'elles sont toutes branchées, une entrée de plus apparaît, puis son niveau \
             quand on la branche, et ainsi de suite jusqu'à 32.",
            "Branchez une source par entrée, et la sortie vers un effet ou la sortie \
             générale. Chaque entrée, et son niveau, porte le nom du module branché. \
             Débranchée, une entrée disparaît avec son niveau, et les suivantes prennent sa \
             place ; elle reste si un câble commande son niveau.",
        ),
        ModuleKind::Pan => (
            "Place un son mono entre la gauche et la droite.",
            "« Entrée » : le son. Les deux sorties vont vers « Gauche » et « Droite » de la \
             sortie générale (ou d'un enregistreur). Un LFO sur « Position » fait \
             voyager le son.",
        ),
        ModuleKind::SurroundPan => (
            "Place un son mono autour de vous, sur les six canaux du 5.1.",
            "« Entrée » : le son. Chaque sortie va vers l'entrée de même nom du module \
             « Sortie 5.1 » : tirez un câble dans le vide et choisissez « Sortie 5.1 », les six \
             se branchent d'un coup. Un LFO en scie sur « Rotation » fait tourner le son.",
        ),
        ModuleKind::Math => (
            "Combine deux signaux (somme, différence, produit, minimum, maximum), puis \
             applique un gain et un décalage. Sert autant à l'audio qu'aux modulations.",
            "« A » et « B » acceptent tout signal. Exemple : un LFO sur A et une enveloppe \
             sur B, opération « A × B », pour une modulation qui suit la note.",
        ),
        ModuleKind::Distortion => (
            "Sature le son : l'écrête doucement pour lui ajouter des harmoniques.",
            "À placer après un oscillateur ou un filtre, avant le VCA ou la sortie.",
        ),
        ModuleKind::Compressor => (
            "Réduit l'écart entre les passages forts et faibles. L'entrée « Détection » \
             permet de faire baisser un son quand un autre joue (effet de pompe).",
            "« Entrée » : le son à compresser. « Détection » (facultative) : le son qui \
             commande la compression ; sans câble, c'est l'entrée elle-même.",
        ),
        ModuleKind::Chorus => (
            "Double le son avec de légers décalages qui varient : il paraît plus large, \
             plus riche. Sortie stéréo.",
            "À placer en fin de chaîne : les deux sorties vers « Gauche » et « Droite » de \
             la sortie générale.",
        ),
        ModuleKind::Phaser => (
            "Creuse dans le spectre des encoches qui se déplacent : un son qui tourne, \
             qui « respire ».",
            "Entre la source et la sortie, souvent après un filtre.",
        ),
        ModuleKind::Delay => (
            "Écho : répète le son après un temps réglable, chaque répétition plus faible.",
            "Entre la source et la sortie. Le dosage règle la part d'écho.",
        ),
        ModuleKind::Reverb => (
            "Réverbération : donne l'impression d'une pièce, d'une salle. Sortie stéréo.",
            "En fin de chaîne : les deux sorties vers « Gauche » et « Droite » de la \
             sortie générale.",
        ),
        ModuleKind::Meter => (
            "Vu-mètre : montre le niveau du son qui le traverse, en décibels. À 0 dB, le \
             son est au plein niveau ; au-delà, dans le rouge, il sera écrêté à la sortie. \
             La barre suit le niveau crête, un trait garde un moment la crête la plus forte, \
             et les deux sont écrits en chiffres. Il ne change rien au son.",
            "Branchez la sortie à mesurer sur son entrée, en plus de ses autres câbles : une \
             sortie peut alimenter plusieurs entrées. Ou intercalez-le dans une chaîne, le \
             son ressort tel quel par sa sortie.",
        ),
        ModuleKind::Scope => (
            "Oscilloscope : dessine la forme du signal qui lui arrive. Il ne produit aucun \
             son.",
            "Branchez n'importe quelle sortie sur son entrée, en plus de ses autres câbles : \
             une sortie peut alimenter plusieurs entrées.",
        ),
        ModuleKind::Recorder => (
            "Enregistre sur disque, en fichier WAV stéréo, ce qui lui arrive. « ● Enregistrer » \
             capte en direct : le son sort des haut-parleurs, ce que vous jouez au clavier \
             est pris, et trois minutes de musique prennent trois minutes. « Rendre hors \
             ligne » fabrique le fichier par le calcul, sans passer par la carte son : le \
             morceau entier est joué du début à la fin, quelle que soit la boucle de \
             lecture, puis ce qu'il faut aux dernières notes et à la réverbération pour \
             s'éteindre (huit secondes au plus), et écrit en quelques secondes sans qu'on \
             l'entende. Sans forme ni source de notes, rien ne dit où le morceau finit : \
             le rendu dure alors la « Durée » réglée. Il ne contient que ce que le patch \
             joue de lui-même (motifs, percussions, piano rolls, séquenceurs, courbes), \
             pas le clavier : c'est l'export d'un morceau fini, d'une demi-heure au plus. \
             Ce qu'il vient d'enregistrer ou de rendre, il le rejoue ensuite comme une \
             « Bande son », avec les mêmes contrôles (inactifs tant qu'il n'a rien \
             enregistré) ; « ✕ » oublie la prise.",
            "Branchez sur « Gauche » (et « Droite ») ce que vous voulez enregistrer, en plus \
             de la sortie générale : par exemple les deux sorties d'une réverbe. Une sortie \
             peut alimenter plusieurs entrées. Les fichiers vont dans le dossier choisi \
             (Musique/Ear par défaut), sous le « Nom » donné : « nom.wav », puis \
             « nom 2.wav » s'il existe déjà, rien n'est écrasé. Sans nom : « Ear – prise \
             1 », « Ear – rendu 1 »… Branchez ses sorties « Gauche » et « Droite » pour \
             entendre ce qu'il rejoue : il a alors sa piste sur la frise et son bouton \
             dans la Box, comme une bande son. « Horloge », facultative, le cale sur un \
             module « Tempo ».",
        ),
        ModuleKind::SurroundRecorder => (
            "Enregistre sur disque ce qui lui arrive en 5.1 : un fichier WAV à six canaux, quelle \
             que soit la sortie audio. « ● Enregistrer » capte en direct, pendant que le son \
             sort. « Rendre hors ligne » fabrique le fichier par le calcul, sans passer par \
             la carte son : le morceau entier est joué du début à la fin, puis ce qu'il \
             faut aux dernières notes pour s'éteindre, et écrit en quelques secondes sans \
             qu'on l'entende (sans forme ni source de notes : la « Durée » réglée) ; il \
             ne contient que ce que le patch joue de lui-même, pas le clavier. « Nom » \
             nomme le fichier. Le module ne produit aucun son.",
            "Branchez-y les six sorties d'un « Panoramique 5.1 », en plus de la sortie 5.1 : un \
             câble tiré du panoramique dans le vide, puis « Enregistreur 5.1 », les branche d'un \
             coup. Une entrée sans câble donne un canal muet. Les fichiers vont dans le dossier \
             choisi (Musique/Ear par défaut).",
        ),
        ModuleKind::Output => (
            "Sortie générale : ce qui y arrive part vers les haut-parleurs (ou vers l'hôte, \
             dans un plugin). Dans la version autonome, c'est aussi là qu'on choisit la \
             sortie audio.",
            "Branchez le dernier module de la chaîne sur « Gauche ». Sans câble sur \
             « Droite », la gauche est envoyée des deux côtés.",
        ),
        ModuleKind::SurroundOutput => (
            "Sortie générale en 5.1 : six canaux, vers une sortie audio qui les a (ampli home \
             cinéma en HDMI, carte son multicanal). Sur une sortie stéréo, au casque ou dans un \
             plugin, le son est réduit à deux canaux.",
            "Branchez-y un « Panoramique 5.1 », ou un son par canal. Une entrée sans câble reste \
             muette. Plusieurs sources peuvent arriver sur la même entrée : elles s'ajoutent.",
        ),
        ModuleKind::SubPatch => (
            "Groupe de modules rangés dans un seul nœud, comme les groupes de nœuds de \
             Blender. « Ouvrir » (ou Tab) pour entrer dedans, « Dégrouper » pour remettre \
             les modules à plat, « Exporter » pour le réutiliser ailleurs.",
            "Ses prises sont des connecteurs : des prises de ses modules, montrées sur le \
             groupe. À gauche les entrées audio, à droite les sorties, en bas les entrées de \
             contrôle ; la bulle de chacune donne le module et la prise qu'elle montre. En \
             regroupant des modules, chaque prise reliée à l'extérieur devient un connecteur. \
             Dans le groupe, une prise montrée porte un T ; clic droit sur une prise, \
             « Connecteur groupe », pour en montrer une autre ou la retirer. Un câble lâché \
             sur un groupe l'ouvre : cliquez la prise à brancher, elle devient un connecteur \
             (un clic sur un groupe y entre à son tour ; Échap, ou un clic sur le fond, \
             abandonne). Un groupe peut contenir d'autres groupes.",
        ),
        ModuleKind::SubInput => (
            "Ancien module « Entrées » d'un groupe : les connecteurs l'ont remplacé.",
            "À la lecture d'un ancien fichier, ses câbles deviennent des connecteurs.",
        ),
        ModuleKind::SubOutput => (
            "Ancien module « Sorties » d'un groupe : les connecteurs l'ont remplacé.",
            "À la lecture d'un ancien fichier, ses câbles deviennent des connecteurs.",
        ),
    };
    ModuleHelp { summary, wiring }
}

/// Règles d'écriture d'un module à programme, par thème : chaque règle est
/// un exemple et ce qu'il fait.
pub(crate) type Rules = &'static [(&'static str, &'static [(&'static str, &'static str)])];

/// Règles d'écriture du module « Percussions ».
const PERCUSSION_RULES: Rules = &[
    (
        "Percussions",
        &[
            ("bd", "Grosse caisse."),
            ("sd", "Caisse claire."),
            ("rim", "Cercle de la caisse claire."),
            ("cp", "Claquement de mains."),
            ("hh  oh", "Charleston fermé, charleston ouvert."),
            ("lt  mt  ht", "Toms grave, médium et aigu."),
            ("cr  rd", "Cymbales crash et ride."),
            ("cb  sh  tb", "Cloche à vache, shaker, tambourin."),
            ("~  -", "Silence."),
        ],
    ),
    (
        "Rythme",
        &[
            (
                "bd sd bd sd",
                "Les pas se partagent la mesure : ici, un par temps.",
            ),
            ("bd [sd sd]", "Deux coups dans un même pas."),
            ("hh*8", "Huit coups dans la mesure."),
            ("bd sd, hh*8", "Deux lignes jouées ensemble."),
            ("<bd cp> sd", "Un coup différent à chaque mesure."),
            ("bd@3 sd", "Un pas trois fois plus long."),
            ("bd!3 sd", "Un pas répété trois fois."),
            (
                "bd(3,8)",
                "Rythme euclidien : trois coups répartis sur huit pas.",
            ),
            ("bd(3,8,2)", "Le même, décalé de deux pas."),
        ],
    ),
    (
        "Nuances et variantes",
        &[
            (
                "sd:v0.4",
                "Vélocité de 0 à 1 (1 sans suffixe) : un coup fantôme.",
            ),
            (
                "oh:d0.3",
                "Résonance : le coup s'éteint plus vite (au-delà de 1, moins vite).",
            ),
            (
                "bd:3",
                "Variante du son, de 0 à 7 : plus grave, plus aiguë, plus courte ou plus \
                 longue.",
            ),
            (
                "[hh hh:v1]*4:v0.5",
                "Sur un groupe : pour ses coups qui n'ont pas la leur.",
            ),
        ],
    ),
    (
        "Hasard",
        &[
            ("hh?", "Joue une fois sur deux."),
            ("hh*8?0.2", "Chaque coup saute une fois sur cinq."),
            ("[bd | cp]", "L'un ou l'autre, tiré à chaque mesure."),
        ],
    ),
    (
        "Phrases",
        &[
            (
                "$rythme",
                "La phrase « rythme » d'un module « Phrases », jouée comme un groupe écrit à \
                 cet endroit. Corrigée dans son module, elle l'est partout où elle est appelée.",
            ),
            (
                "$rythme*2  [$rythme, hh*8]  $rythme:v0.5",
                "Tout ce qui vaut pour un groupe vaut pour une phrase.",
            ),
        ],
    ),
    (
        "Sections du morceau",
        &[
            (
                "A: bd sd",
                "Une ligne « nom: » ouvre ce que le module joue dans la section de ce nom, \
                 jusqu'à la ligne « nom: » suivante. La forme du morceau s'écrit dans la frise.",
            ),
            ("B, pont:", "Le même texte pour deux sections."),
            ("fin: ~", "Rien dans cette section."),
            (
                "",
                "À chaque passage d'une section, son texte repart du début et tourne jusqu'à \
                 la fin du passage. Ce qui précède la première ligne « nom: » se joue dans les \
                 sections qui n'ont pas leur texte. Sans aucune ligne « nom: », le module \
                 tourne en boucle d'un bout à l'autre du morceau.",
            ),
        ],
    ),
];

/// Règles d'écriture du module « Motif ».
const PATTERN_RULES: Rules = &[
    (
        "Notes",
        &[
            (
                "c3",
                "Do de l'octave 3 : une lettre de a à g (ou de A à G), puis l'octave.",
            ),
            ("c", "Sans octave : octave 3."),
            ("c#3  cs3", "Dièse : # ou s après la lettre."),
            ("eb3", "Bémol : b après la lettre."),
            (
                "c##3  ebb3",
                "Les altérations se cumulent : double dièse, double bémol.",
            ),
            ("60", "Une note par son numéro MIDI (60 : do central)."),
            ("~  -", "Silence."),
        ],
    ),
    (
        "Rythme",
        &[
            (
                "c3 e3 g3",
                "Un cycle dure une mesure ; ses pas le partagent à parts égales.",
            ),
            ("[e3 g3]", "Plusieurs notes dans un seul pas."),
            ("<c3 eb3>", "Une note par cycle, chacune à son tour."),
            (
                "c3*2",
                "Joue le pas deux fois plus vite (deux fois dans le pas).",
            ),
            (
                "c3/2",
                "Joue le pas deux fois plus lentement : un cycle sur deux.",
            ),
            (
                "c3!3",
                "Répète le pas trois fois ; « ! » seul répète le pas précédent.",
            ),
            (
                "c3@3",
                "Donne au pas un poids de 3 : il dure trois fois plus.",
            ),
            (
                "c3 _ _",
                "Prolonge la note sur les pas suivants (comme « c3@3 »).",
            ),
            (
                "<c3@3 e3>",
                "Dans « < > », le poids compte en cycles : c3 tient trois cycles.",
            ),
            (
                "c2(3,8)",
                "Rythme euclidien : trois coups répartis sur huit pas.",
            ),
            ("c2(3,8,2)", "Le même, décalé de deux pas."),
        ],
    ),
    (
        "Nuances et articulation",
        &[
            (
                "c3:v0.5",
                "Vélocité de 0 à 1 (1 sans suffixe), sur la sortie « Vélocité ».",
            ),
            (
                "c3:d0.3",
                "Durée : la note sonne 0,3 de son pas (staccato).",
            ),
            (
                "c3:d1.5",
                "Au-delà de 1, la note chevauche la suivante (legato).",
            ),
            ("c3:v0.5:d0.3", "Les deux à la fois."),
            (
                "[c3 e3:v1]:v0.4",
                "Sur un groupe : pour ses notes qui n'ont pas la leur.",
            ),
            (
                "",
                "Le réglage « Durée » multiplie encore la durée de chaque note.",
            ),
        ],
    ),
    (
        "Pendant la note",
        &[
            (
                "c3:b(0..2)",
                "La hauteur glisse de 0 à +2 demi-tons pendant que la note sonne.",
            ),
            (
                "c3:b(0@3 >2@1)",
                "Droite aux trois quarts, puis monte : « @ » compte des parts de la durée.",
            ),
            (
                "c3:vib0.3",
                "Vibrato de 0,3 demi-ton de part et d'autre, à 5,5 ondulations par seconde.",
            ),
            (
                "c3:vib(0.3,6,0.25)",
                "Amplitude, ondulations par seconde, retard en secondes.",
            ),
            ("c3:vib(0..0.5)", "Le vibrato grandit."),
            (
                "c3:vol(0.3..1)",
                "Volume pendant la note (1 : normal), sur la sortie « Volume », à câbler \
                 sur le « Niveau » d'un VCA.",
            ),
            (
                "c3:pan(-1..1)",
                "De gauche à droite, sur la sortie « Panoramique », à câbler sur la \
                 « Position » d'un module Panoramique.",
            ),
            (
                "[c3 e3 g3]:vol(0..1)",
                "Sur un groupe, la forme le couvre d'un bout à l'autre.",
            ),
            (
                "",
                "Écrites sur les notes, ces variations les suivent quand on insère des mesures.",
            ),
        ],
    ),
    (
        "Réglages libres",
        &[
            (
                "c3:x0.5",
                "Valeur de -1 à 1 (0 sans suffixe), sur la sortie « X », à câbler où l'on \
                 veut : filtre, panoramique, dosage d'un vibrato…",
            ),
            ("c3:y-1:z0.2", "De même pour les sorties « Y » et « Z »."),
            (
                "[c3 e3:x1]:x0.2",
                "Sur un groupe : pour ses notes qui n'ont pas la leur.",
            ),
            (
                "",
                "La valeur change au début de la note et tient jusqu'à la suivante.",
            ),
        ],
    ),
    (
        "Superposer",
        &[
            (
                "[c3,e3,g3]",
                "Accord : les couches séparées par des virgules jouent ensemble.",
            ),
            ("c3 e3, g2", "Deux couches au niveau du motif entier."),
            (
                "{c3 e3 g3, c2 g2}",
                "Polymétrie : chaque couche avance au pas de la première.",
            ),
            ("{c3 e3 g3}%4", "Polymétrie à quatre pas par cycle."),
        ],
    ),
    (
        "Hasard",
        &[
            ("c3?", "Joue la note une fois sur deux."),
            ("c3?0.2", "Saute la note une fois sur cinq."),
            ("[c3 | e3]", "Tire l'une ou l'autre couche à chaque cycle."),
            (
                "",
                "Le tirage se répète tous les 16 cycles ; le réglage « Hasard » en donne un autre.",
            ),
        ],
    ),
    (
        "Phrases",
        &[
            (
                "$theme",
                "La phrase « theme » d'un module « Phrases », jouée comme un groupe écrit à \
                 cet endroit. Corrigée dans son module, elle l'est partout où elle est appelée.",
            ),
            (
                "$theme+12  $theme-5",
                "Transposée, en demi-tons, vers le haut ou vers le bas.",
            ),
            (
                "$theme*2  [$theme, $basse]  $theme:v0.5",
                "Tout ce qui vaut pour un groupe vaut pour une phrase.",
            ),
            (
                "<$couplet $refrain!2>",
                "Dans une alternance, chaque phrase tient toutes ses mesures : elles \
                 s'enchaînent.",
            ),
        ],
    ),
    (
        "Tonalité et accords",
        &[
            (
                "I III V",
                "Degrés de la tonalité du morceau, en chiffres romains : sa tonique, sa tierce, \
                 sa quinte. La tonalité se règle dans la barre du haut ; la changer transpose \
                 ces notes.",
            ),
            (
                "bVII  #IV  V-12",
                "Un degré abaissé ou haussé d'un demi-ton ; « -12 » : une octave plus bas.",
            ),
            (
                "°1 °3 °5",
                "La fondamentale, la tierce et la quinte de l'accord que la grille donne à cet \
                 endroit ; « °7 » sa septième, « °8 » son octave. La grille s'écrit dans la \
                 frise ; sans elle, l'accord est celui de la tonalité.",
            ),
            ("°", "L'accord entier."),
            (
                "°1-12  °:v0.5  °(3,8)",
                "Transposés, nuancés ou rythmés comme une note.",
            ),
            (
                "",
                "Un module « À la demande » lit la grille depuis le début de son texte, et \
                 non depuis l'endroit du morceau où son départ est donné.",
            ),
        ],
    ),
    (
        "Sections du morceau",
        &[
            (
                "A: c3 e3 g3",
                "Une ligne « nom: » ouvre ce que le module joue dans la section de ce nom, \
                 jusqu'à la ligne « nom: » suivante. La forme du morceau s'écrit dans la frise.",
            ),
            ("B, pont:", "Le même texte pour deux sections."),
            ("fin: ~", "Rien dans cette section."),
            (
                "",
                "À chaque passage d'une section, son texte repart du début et tourne jusqu'à \
                 la fin du passage. Ce qui précède la première ligne « nom: » se joue dans les \
                 sections qui n'ont pas leur texte. Sans aucune ligne « nom: », le module \
                 tourne en boucle d'un bout à l'autre du morceau.",
            ),
        ],
    ),
    (
        "Divers",
        &[("// texte", "Commentaire, jusqu'à la fin de la ligne.")],
    ),
];

/// Gestes propres à un module : le geste, et ce qu'il fait.
pub(crate) fn module_gestures(kind: ModuleKind) -> &'static [(&'static str, &'static str)] {
    match kind {
        ModuleKind::PianoRoll => &[
            (
                "Clic sur une case vide",
                "Ajouter une note d'une double croche.",
            ),
            (
                "Clic sur une note",
                "La supprimer, où qu'on clique sur sa longueur.",
            ),
            (
                "Glisser depuis une case vide",
                "Ajouter une note et l'étirer vers la droite jusqu'au pointeur.",
            ),
            (
                "Glisser une note",
                "L'étirer ou la raccourcir : sa fin suit le pointeur (une double croche au \
                 moins).",
            ),
            (
                "▲ / ▼",
                "Montrer l'octave du dessus ou du dessous ; « C3 » revient au do 3. Une note \
                 hors de vue est signalée par un triangle en haut ou en bas de la grille.",
            ),
            (
                "Réglage « Mesures »",
                "Longueur de la boucle ; les notes au-delà restent gardées mais ne jouent pas.",
            ),
        ],
        _ => &[],
    }
}

/// Notes du module « Batterie MIDI » : les percussions de General MIDI.
const DRUM_KIT_RULES: Rules = &[
    (
        "Grosses caisses et caisses claires",
        &[
            ("35", "Grosse caisse acoustique."),
            ("36", "Grosse caisse."),
            ("37", "Cercle de la caisse claire."),
            ("38", "Caisse claire."),
            ("39", "Claquement de mains."),
            ("40", "Caisse claire électrique."),
        ],
    ),
    (
        "Toms",
        &[
            ("41", "Tom basse grave."),
            ("43", "Tom basse aigu."),
            ("45", "Tom grave."),
            ("47", "Tom médium grave."),
            ("48", "Tom médium aigu."),
            ("50", "Tom aigu."),
        ],
    ),
    (
        "Charlestons et cymbales",
        &[
            ("42", "Charleston fermé."),
            ("44", "Charleston au pied."),
            ("46", "Charleston ouvert."),
            ("49", "Cymbale crash."),
            ("57", "Seconde cymbale crash."),
            ("51", "Cymbale ride."),
            ("59", "Seconde cymbale ride."),
            ("53", "Cloche de la ride."),
            ("52", "Cymbale chinoise."),
            ("55", "Cymbale splash."),
        ],
    ),
    (
        "Percussions",
        &[
            ("54", "Tambourin."),
            ("56", "Cloche à vache."),
            ("58", "Vibraslap."),
            ("60", "Bongo aigu."),
            ("61", "Bongo grave."),
            ("62", "Conga aiguë étouffée."),
            ("63", "Conga aiguë ouverte."),
            ("64", "Conga grave."),
            ("65", "Timbale aiguë."),
            ("66", "Timbale grave."),
            ("67", "Agogo aigu."),
            ("68", "Agogo grave."),
            ("69", "Cabasa."),
            ("70", "Maracas."),
            ("71", "Sifflet court."),
            ("72", "Sifflet long."),
            ("73", "Güiro court."),
            ("74", "Güiro long."),
            ("75", "Claves."),
            ("76", "Wood-block aigu."),
            ("77", "Wood-block grave."),
            ("78", "Cuica étouffée."),
            ("79", "Cuica ouverte."),
            ("80", "Triangle étouffé."),
            ("81", "Triangle ouvert."),
        ],
    ),
];

/// Règles d'écriture d'un module, ou liste de ses notes, s'il en a.
pub(crate) fn module_rules(kind: ModuleKind) -> Rules {
    match kind {
        ModuleKind::Pattern => PATTERN_RULES,
        ModuleKind::Percussion => PERCUSSION_RULES,
        ModuleKind::DrumKit => DRUM_KIT_RULES,
        _ => &[],
    }
}

/// Titre des règles d'un module.
fn rules_title(kind: ModuleKind) -> &'static str {
    match kind {
        ModuleKind::DrumKit => "Notes",
        _ => "Écriture",
    }
}

/// Rôle d'un port : la description propre au module, ou à défaut celle que
/// partagent les ports de même identifiant.
pub(crate) fn port_help(kind: ModuleKind, port: &str, input: bool) -> Option<&'static str> {
    let specific = match (kind, port, input) {
        (
            ModuleKind::Keyboard
            | ModuleKind::MidiInput
            | ModuleKind::Sequencer
            | ModuleKind::PianoRoll
            | ModuleKind::Pattern
            | ModuleKind::Transcriber,
            "pitch",
            false,
        ) => "Hauteur de la note jouée, en octaves par rapport au do central.",
        (
            ModuleKind::Keyboard
            | ModuleKind::MidiInput
            | ModuleKind::Sequencer
            | ModuleKind::PianoRoll
            | ModuleKind::Pattern
            | ModuleKind::Transcriber,
            "gate",
            false,
        ) => "Vaut 1 tant que la note est tenue, 0 sinon : déclenche les enveloppes.",
        (ModuleKind::MidiInput, "velocity", false) => "Force de la dernière note jouée, de 0 à 1.",
        (ModuleKind::Keyboard, "velocity", false) => {
            "Force de la dernière note jouée, de 0 à 1 : celle de la frappe au clavier MIDI ; \
             à l'écran, plus on clique bas sur la touche, plus elle est forte. À brancher sur \
             l'entrée « Vélocité » d'une enveloppe ou d'un instrument."
        }
        (ModuleKind::Sequencer, "velocity", false) => {
            "Force du pas joué, de 0 à 1 : le réglage « Vélocité », ou 1 sur un pas accentué."
        }
        (ModuleKind::PianoRoll, "velocity", false) => {
            "Force de la note jouée, de 0 à 1 : Option + glisser une note de haut en bas la règle."
        }
        (ModuleKind::MidiInput, "modulation", false) => {
            "Position de la molette de modulation, de 0 à 1."
        }
        (ModuleKind::MidiOutput, "gate", true) => {
            "La note commence quand il passe à 1 et s'arrête quand il retombe. Sans câble, \
             rien n'est joué."
        }
        (ModuleKind::MidiOutput, "pitch", true) => {
            "Hauteur, arrondie au demi-ton. Si elle change pendant la note, la nouvelle note \
             prend la suite."
        }
        (ModuleKind::MidiOutput, "velocity", true) => {
            "Force de la note, de 0 à 1, lue à son début. Sans câble, 0,79 (100 en MIDI)."
        }
        (ModuleKind::Tempo, "beat", false) => {
            "Vaut 1 pendant la première moitié de chaque temps, pendant la lecture."
        }
        (ModuleKind::Tempo, "bar", false) => {
            "Vaut 1 pendant la première moitié du premier temps de chaque mesure."
        }
        (ModuleKind::Curve, "trigger", true) => {
            "Un front montant (un gate, un temps) relance la courbe depuis le début."
        }
        (ModuleKind::Curve, "out", false) => {
            "Valeur du programme. Sur la prise d'un réglage, elle en devient la valeur."
        }
        (ModuleKind::Tempo, "position", false) => {
            "Nombre de temps écoulés depuis le début de la lecture, à virgule : 2,5 au \
             milieu du troisième temps. Il avance en continu, au rythme du tempo, et \
             repart de zéro après 256 temps (64 mesures). Branchez-la sur l'entrée « Horloge » d'un séquenceur ou d'un \
             piano roll pour le cadencer à ce tempo."
        }
        (
            ModuleKind::Sequencer
            | ModuleKind::PianoRoll
            | ModuleKind::Pattern
            | ModuleKind::Percussion,
            "clock",
            true,
        ) => {
            "Sortie « Position » d'un module « Tempo » : il joue à ce tempo. Sans câble, \
             au tempo du patch."
        }
        (kind, "clock", true) if kind.plays_sound() => {
            "Sortie « Position » d'un module « Tempo » : la bande se cale sur cette \
             horloge, ses mesures et ses départs. Sans câble, sur la lecture du morceau. \
             Le son, lui, garde sa vitesse."
        }
        (ModuleKind::Soundtrack | ModuleKind::Recorder | ModuleKind::Sound, "out", false) => {
            "Le son, côté gauche."
        }
        (ModuleKind::Soundtrack | ModuleKind::Recorder | ModuleKind::Sound, "right", false) => {
            "Le son, côté droit."
        }
        (ModuleKind::Sound, "pitch", true) => {
            "Hauteur de la note qui joue le son : à la « Note du son », il passe tel \
             quel ; une octave plus haut, deux fois plus vite. Un câble ici, sur « Gate » \
             ou sur « Vélocité », et le module n'est plus calé sur le morceau."
        }
        (ModuleKind::Sound, "gate", true) => {
            "Chaque front montant reprend le son à son début. « En boucle », il tourne \
             tant que le gate est tenu."
        }
        (ModuleKind::Sound, "velocity", true) => {
            "Force de la note, de 0 à 1, lue à son début : elle règle le volume. Sans \
             câble, 1."
        }
        (ModuleKind::Oscillator, "fm", true) => {
            "Modulation de phase : un second oscillateur, dosé par l'indice FM."
        }
        (ModuleKind::Wavetable, "position", true) => {
            "Déplace le timbre dans la table, en plus du réglage « Position »."
        }
        (ModuleKind::Filter, "cutoff", true) => {
            "Modulation de la coupure (enveloppe, LFO), dosée par le réglage « Modulation »."
        }
        (ModuleKind::Vca, "cv", true) => "Niveau : multiplie le son, d'ordinaire une enveloppe.",
        (ModuleKind::Compressor, "sidechain", true) => {
            "Son qui commande la compression ; sans câble, l'entrée elle-même."
        }
        (ModuleKind::Pan, "pan", true) => "Déplace le son, en plus du réglage « Position ».",
        (ModuleKind::SurroundPan, "angle", true) => {
            "Fait tourner le son, en plus du réglage « Angle » : 1 vaut un demi-tour. Un LFO en \
             scie fait donc un tour complet par période."
        }
        (ModuleKind::SurroundPan, "out", false)
        | (ModuleKind::SurroundOutput | ModuleKind::SurroundRecorder, "in", true) => {
            "Haut-parleur avant gauche (-30°)."
        }
        (ModuleKind::SurroundPan, "right", false)
        | (ModuleKind::SurroundOutput | ModuleKind::SurroundRecorder, "right", true) => {
            "Haut-parleur avant droit (30°)."
        }
        (_, "center", _) => "Haut-parleur central, juste devant.",
        (_, "lfe", _) => {
            "Canal des effets graves, pour le caisson de basses. Il n'est pas repris quand le \
             son est réduit en stéréo."
        }
        (_, "surround_left", _) => "Haut-parleur arrière gauche (-110°).",
        (_, "surround_right", _) => "Haut-parleur arrière droit (110°).",
        (ModuleKind::Math, "a" | "b", true) => "Signal à combiner, audio ou contrôle.",
        (ModuleKind::Scope, "in", true) => "Signal à afficher, audio ou contrôle.",
        (ModuleKind::Meter, "in", true) => "Son à mesurer.",
        (ModuleKind::Meter, "out", false) => "Le même son, inchangé.",
        (ModuleKind::Transcriber, "in", true) => {
            "Son à écouter : un micro, un échantillon, un instrument."
        }
        (ModuleKind::Transcriber, "clock", true) => {
            "Facultative : la « Position » d'un module « Tempo ». Ce qu'on enregistre se \
             cale sur elle au lieu de la lecture du patch."
        }
        (ModuleKind::Transcriber, "velocity", false) => {
            "Force de la note entendue, de 0,3 à 1 : vers l'entrée « Vélocité » d'une \
             enveloppe."
        }
        (ModuleKind::Microphone, "out", false) => {
            "Son reçu par l'entrée audio ; une fois une prise faite, cette prise."
        }
        (ModuleKind::Output, "in", true) => "Canal gauche ; seul, il alimente les deux canaux.",
        (ModuleKind::Output, "right", true) => "Canal droit.",
        (ModuleKind::Recorder, "in", true) => {
            "Canal gauche ; seul, il est enregistré des deux côtés."
        }
        (ModuleKind::Recorder, "right", true) => "Canal droit.",
        (ModuleKind::DrumKit, "pitch", true) => {
            "Note qui choisit la percussion : 36 pour la grosse caisse, 38 pour la caisse \
             claire… La liste est dans l'aide du module (« ? »)."
        }
        (ModuleKind::DrumKit, "gate", true) => {
            "La percussion est frappée quand il passe à 1, ou quand la note change pendant \
             qu'il y est. Elle résonne ensuite d'elle-même. Sans câble : le gate de la source \
             branchée sur « Hauteur » ; si elle n'en a pas, chaque changement de note frappe."
        }
        (ModuleKind::DrumKit, "velocity", true) => {
            "Force du coup, de 0 à 1. Sans câble : la vélocité de la source branchée sur \
             « Hauteur », ou 0,79 (100 en MIDI) si elle n'en a pas."
        }
        (ModuleKind::Instrument, "gate", true) => {
            "La note commence quand il passe à 1 et s'éteint quand il retombe. Sans câble, \
             chaque changement de hauteur d'un demi-ton ou plus rejoue une note, et le son \
             ne s'arrête que s'il s'éteint de lui-même."
        }
        (ModuleKind::Instrument, "pitch", true) => {
            "Hauteur, suivie tant que la note est tenue : un LFO ajouté ici fait un vibrato. \
             Deux sources de notes s'y additionnent (l'une transpose l'autre) : la prise \
             est alors entourée d'orange."
        }
        (ModuleKind::Instrument, "velocity", true) => {
            "Force de la note, de 0 à 1, lue à son début : elle change le volume et, pour \
             certains instruments, le timbre. Sans câble, 0,79 (100 en MIDI)."
        }
        (ModuleKind::Sampler, "gate", true) => "Chaque front montant relance la lecture.",
        (ModuleKind::Envelope, "gate", true) => {
            "La courbe monte quand il passe à 1 et redescend quand il retombe."
        }
        (ModuleKind::Envelope, "velocity", true) => {
            "Hauteur du pic, lue à chaque attaque, et maintien à proportion : la sortie \
             « Vélocité » d'un motif. Sans câble, le pic monte à 1."
        }
        (ModuleKind::Pattern, "velocity", false) => {
            "Vélocité de la note jouée, de 0 à 1 (« :v » dans le texte, 1 sinon) : vers \
             l'entrée « Vélocité » d'une enveloppe."
        }
        (ModuleKind::Pattern, "x" | "y" | "z", false) => {
            "Réglage libre de la note jouée, de -1 à 1 (« :x », « :y » ou « :z » dans le \
             texte, 0 sinon), tenu jusqu'à la note suivante : vers l'entrée à régler note \
             par note."
        }
        (ModuleKind::Pattern, "volume", false) => {
            "Volume de la note jouée, au fil de sa durée (« :vol » dans le texte, 1 sinon) : \
             vers l'entrée « Niveau » d'un VCA, placé après l'instrument."
        }
        (ModuleKind::Pattern, "pan", false) => {
            "Position stéréo de la note jouée, de -1 à 1 (« :pan » dans le texte, 0 sinon) : \
             vers la prise « Position » d'un module Panoramique. Elle s'ajoute à son bouton, \
             qu'on laisse au centre."
        }
        (ModuleKind::Envelope | ModuleKind::Lfo, "out", false) => {
            "Signal de modulation, de 0 à 1 pour l'enveloppe, de -1 à 1 pour le LFO."
        }
        (ModuleKind::SubPatch, _, true) => "Entrée du groupe : une prise d'un module intérieur.",
        (ModuleKind::SubPatch, _, false) => "Sortie du groupe : une prise d'un module intérieur.",
        (ModuleKind::SubInput, _, false) => "Ce qui arrivait sur l'entrée de même rang du groupe.",
        (ModuleKind::SubOutput, _, true) => {
            "Ce qui repartait par la sortie de même rang du groupe."
        }
        (ModuleKind::Mixer, _, true) => "Son à mêler aux autres.",
        (_, "in" | "in1" | "in2" | "in3" | "in4", true) => "Son à traiter.",
        (_, "pitch", true) => {
            "Hauteur : la sortie « Hauteur » d'un clavier, d'un séquenceur, d'un piano roll \
             ou d'un motif. Deux sources de notes sur la même entrée s'additionnent (l'une \
             transpose l'autre) : la prise est alors entourée d'orange."
        }
        (_, "out", false) => "Signal produit par le module (canal gauche s'il est stéréo).",
        (_, "right", false) => {
            "Canal droit. Seule, la sortie gauche se câble comme une sortie mono."
        }
        _ => return None,
    };
    Some(specific)
}

/// Rôle d'un réglage.
pub(crate) fn param_help(kind: ModuleKind, param: &str) -> Option<&'static str> {
    if kind == ModuleKind::Sequencer {
        if param.starts_with("pitch") {
            return Some("Note du pas, en demi-tons au-dessus ou au-dessous du do central.");
        }
        if param.starts_with("on") {
            return Some("Le pas joue (case cochée) ou reste muet.");
        }
    }
    let text = match (kind, param) {
        (ModuleKind::Tempo, "bpm") => {
            "Battements par minute de tout le patch. Avec un programme, tempo de départ \
             de la première rampe."
        }
        (ModuleKind::Curve, "loop") => {
            "Fin du programme : cochée, il recommence ; sinon, il garde sa dernière valeur."
        }
        (ModuleKind::Tempo, "loop") => {
            "Fin du programme : cochée, il recommence ; sinon, il garde son dernier tempo."
        }
        (ModuleKind::Keyboard | ModuleKind::MidiInput, "octave") => {
            "Décale toutes les notes d'une à trois octaves."
        }
        (ModuleKind::Keyboard | ModuleKind::MidiInput | ModuleKind::PianoRoll, "voices") => {
            "Nombre de notes jouées à la fois. Au-delà de 1, les modules qui suivent sont \
             dupliqués, un par voix."
        }
        (ModuleKind::MidiInput, "channel") => {
            "Canal MIDI écouté : utile si le clavier joue son accompagnement sur d'autres canaux."
        }
        (ModuleKind::MidiInput, "bend") => {
            "Course de la molette de hauteur, en demi-tons de chaque côté."
        }
        (ModuleKind::MidiInput, "follow") => {
            "Cochée : un instrument choisi sur le clavier l'est aussi dans les modules \
             « Instrument » branchés directement ici (Annuler pour revenir)."
        }
        (ModuleKind::MidiOutput, "program") => {
            "Instrument choisi sur l'appareil, dans l'ordre de General MIDI : le rang 0 est le \
             programme 1."
        }
        (ModuleKind::MidiOutput, "choose") => {
            "« Dans Ear » : le menu choisit l'instrument de l'appareil. « Sur l'appareil » : \
             Ear n'y touche pas."
        }
        (ModuleKind::MidiOutput, "channel") => {
            "Canal MIDI où jouer, d'ordinaire un par instrument ; le 10 est souvent celui de la \
             batterie. À changer si l'appareil reste muet ou joue un autre son que prévu."
        }
        (ModuleKind::MidiOutput, "level") => "Multiplie la force des notes.",
        (ModuleKind::MidiOutput, "octave") => {
            "Décale les notes envoyées d'une à trois octaves, sans toucher aux autres modules."
        }
        (ModuleKind::Keyboard | ModuleKind::MidiInput, "legato") => {
            "En monophonie : une note jouée sans relâcher la précédente ne relance pas les \
             enveloppes."
        }
        (ModuleKind::Sequencer, "rate") => "Durée d'un pas, en fraction de ronde.",
        (ModuleKind::Sequencer, "steps") => "Nombre de pas joués avant de reboucler.",
        (ModuleKind::Sequencer, "gate") => "Part du pas pendant laquelle la note est tenue.",
        (ModuleKind::Sequencer, "chord") => "Accord joué au-dessus de la note de chaque pas.",
        (ModuleKind::Sequencer, "velocity") => {
            "Force des pas, donnée par la sortie « Vélocité ». Sa prise permet de la faire \
             varier, par un LFO ou un hasard."
        }
        (ModuleKind::Sequencer, "accent") => {
            "Pas joués à pleine force, quel que soit le réglage « Vélocité »."
        }
        (ModuleKind::Pattern, "gate") => {
            "Part de chaque note pendant laquelle le gate reste ouvert : à 1, les notes se \
             touchent. Elle multiplie la durée « :d » écrite dans le texte."
        }
        (ModuleKind::Pattern, "transpose") => "Transpose tout le motif, en demi-tons.",
        (ModuleKind::Pattern | ModuleKind::Percussion, "seed") => {
            "Graine du hasard (« ? », « | ») : chaque valeur donne un autre tirage, \
             toujours le même pour une valeur donnée."
        }
        (kind, "cued") if kind.takes_cues() => {
            "« À la demande » : le module ne joue plus de lui-même. Il attend qu'on lui donne le départ, \
             joue alors une fois à partir de la mesure suivante, et ne reprend que si le départ est \
             encore donné à sa fin. Les départs se posent aussi d'avance, dans la frise."
        }
        (kind, "grain") if kind.takes_cues() => {
            "« Granularité » : où un départ prend effet. D'office, au début d'une mesure ; \
             sinon tous les quarts de temps, demi-temps, temps, deux temps ou quatre \
             temps, comptés depuis le début de chaque mesure. Elle vaut pour le bouton \
             « Départ », la Box et la frise, où les départs se posent alors à cette \
             division (en la grossissant assez). Un départ lâché arrête le module à la \
             division suivante, et un son compte pour des divisions entières avant de \
             reprendre. Un départ déjà posé reste où il est."
        }
        (kind, "start") if kind.takes_cues() => {
            "Le bouton de départ d'un module « À la demande », tant qu'il est donné. Le module commence à \
             la mesure suivante et reprend à chaque fin. Sa prise reçoit un câble (un clavier, une \
             courbe, un autre motif) : au-dessus de la moitié, le départ est donné. « En boucle », il ne \
             change rien."
        }
        (ModuleKind::Pattern | ModuleKind::Percussion, "human") => {
            "Jeu moins mécanique : chaque note part un peu en retard (jusqu'à 20 ms à 120 à \
             la noire) et un peu moins fort, par des écarts tirés au hasard. Ils sont les \
             mêmes à chaque tour de la boucle ; « Hasard » en donne d'autres."
        }
        (ModuleKind::PianoRoll, "bars") => "Longueur de la boucle, en mesures du morceau.",
        (ModuleKind::Oscillator | ModuleKind::Lfo, "waveform") => "Forme de l'onde.",
        (ModuleKind::Oscillator, "fm") => "Profondeur de la modulation reçue sur l'entrée « FM ».",
        (ModuleKind::Harmonics, "level1") => "Niveau de la fondamentale, la note elle-même.",
        (ModuleKind::Harmonics, "level2") => "Niveau à 2 fois la fréquence : l'octave.",
        (ModuleKind::Harmonics, "level3") => {
            "Niveau à 3 fois la fréquence : une octave et une quinte."
        }
        (ModuleKind::Harmonics, "level4") => "Niveau à 4 fois la fréquence : deux octaves.",
        (ModuleKind::Harmonics, "level5") => {
            "Niveau à 5 fois la fréquence : deux octaves et une tierce majeure."
        }
        (ModuleKind::Harmonics, "level6") => {
            "Niveau à 6 fois la fréquence : deux octaves et une quinte."
        }
        (ModuleKind::FilteredNoise, "width") => {
            "Largeur de la première bande, de part et d'autre de la note : à 0,3 %, une \
             note de flûte ; à 100 %, d'une octave en dessous à une octave au-dessus."
        }
        (ModuleKind::FilteredNoise, "level") => "Volume de la première bande.",
        (ModuleKind::FilteredNoise, "width2") => {
            "Largeur de la seconde bande, de part et d'autre de la note : un souffle \
             autour de la première, à partir de 30 % environ."
        }
        (ModuleKind::FilteredNoise, "level2") => "Volume de la seconde bande ; à 0, elle se tait.",
        (ModuleKind::FilteredNoise, "tracking") => {
            "Part de la hauteur suivie par les deux bandes : à 1, elles sont centrées sur \
             la note ; à 0, elles restent calées sur le do central."
        }
        (ModuleKind::Phrases, "program") => {
            "Ce qui joue une phrase écoutée seule (« ▶ » sous le texte) : un instrument de \
             General MIDI, ou une boîte à rythmes du module « Percussions ». Il ne change \
             rien au son du morceau."
        }
        (ModuleKind::Phrases, "loop") => {
            "Cochée, la phrase écoutée seule reprend jusqu'à « ■ » ; sinon, elle joue une \
             fois."
        }
        (ModuleKind::Instrument, "program") => {
            "Instrument joué, dans l'ordre de General MIDI : le rang 0 est le programme 1."
        }
        (ModuleKind::Instrument, "release") => {
            "Multiplie la durée d'extinction de la note relâchée : 1 garde celle de \
             l'instrument."
        }
        (ModuleKind::Wavetable, "table") => "Famille de formes d'onde parcourue.",
        (ModuleKind::Wavetable, "position") => "Point de la table : du premier au dernier timbre.",
        (ModuleKind::Percussion, "kit") => {
            "Boîte à rythmes imitée : 808 (ronde, longue) ou 909 (claquante, sèche)."
        }
        (ModuleKind::DrumKit, "kit") => "Batterie jouée. Toutes ont les mêmes notes.",
        (ModuleKind::DrumKit, "tune") => {
            "Transpose le son des percussions, en demi-tons, sans changer la note qui les \
             choisit : à partir du coup suivant."
        }
        (ModuleKind::Percussion, "tune") => "Transpose toutes les percussions, en demi-tons.",
        (ModuleKind::Percussion, "decay") => {
            "Durée des coups, multipliée par celle du texte (« :d ») : à partir du coup \
             suivant."
        }
        (_, "tune") => "Transposition, en demi-tons.",
        (ModuleKind::Sound, "fine") => {
            "Rattrape la hauteur du son, d'un demi-ton au plus vers le haut ou le bas, \
             quand il n'est pas juste sur sa note."
        }
        (_, "fine") => "Accord fin, en centièmes de demi-ton.",
        (ModuleKind::Filter, "cutoff") => "Fréquence au-dessus de laquelle les aigus sont retirés.",
        (ModuleKind::Filter, "resonance") => "Accentue les fréquences proches de la coupure.",
        (ModuleKind::Filter, "mod_amount") => {
            "Effet de l'entrée « Coupure », en octaves ; négatif, la modulation ferme le filtre."
        }
        (ModuleKind::Envelope, "attack") => "Temps de montée, à l'enfoncement.",
        (ModuleKind::Envelope, "decay") => "Temps de descente vers le maintien.",
        (ModuleKind::Envelope, "sustain") => "Niveau tenu tant que la touche est enfoncée.",
        (ModuleKind::Envelope, "release") => "Temps de retombée, au relâchement.",
        (ModuleKind::Lfo, "rate") | (ModuleKind::Chorus | ModuleKind::Phaser, "rate") => {
            "Vitesse de l'oscillation."
        }
        (ModuleKind::Lfo, "depth") => "Amplitude de la modulation produite.",
        (ModuleKind::Chorus | ModuleKind::Phaser, "depth") => "Ampleur du mouvement.",
        (ModuleKind::Vca, "gain") => {
            "Volume, multiplié par l'entrée « Niveau ». À 1, le son sort tel quel ; au-delà, \
             il est amplifié, jusqu'à deux fois."
        }
        (ModuleKind::Output | ModuleKind::SurroundOutput, "volume") => "Volume général.",
        (
            ModuleKind::Noise
            | ModuleKind::Percussion
            | ModuleKind::DrumKit
            | ModuleKind::Instrument
            | ModuleKind::Sampler
            | ModuleKind::Soundtrack
            | ModuleKind::Recorder
            | ModuleKind::Distortion,
            "level",
        ) => "Volume en sortie.",
        (ModuleKind::Sound, "level") => {
            "Amplifie (ou baisse) le son, et celui du micro quand il est ouvert."
        }
        (ModuleKind::Sound, "root") => {
            "Note que donne le son tel qu'il est dans son fichier, en numéro MIDI (60 : \
             le do central). Une note de cette hauteur le joue sans le transposer."
        }
        (ModuleKind::Sound, "keep") => {
            "Joué plus haut ou plus bas par une note, le son garde la durée que lui donne \
             « Vitesse ». Sans cela, il passe plus vite dans l'aigu et plus lentement dans \
             le grave. Loin de sa note, il perd en netteté."
        }
        (ModuleKind::Sound, "listen") => {
            "Ouvre l'entrée audio, pour enregistrer un son ici. Fermé, le système ne \
             demande pas l'accès au micro."
        }
        (kind, "speed") if kind.plays_sound() => {
            "Vitesse de lecture, sans changer la hauteur : à 2, le son passe deux fois \
             plus vite et dure deux fois moins longtemps ; à 0,5, deux fois plus. « Début », \
             « Durée » et les fondus se comptent toujours dans le fichier. Loin de 1, le \
             son perd en netteté. Sa prise reçoit un câble : la vitesse varie alors \
             pendant que le son joue, qui continue de là où il en est."
        }
        (kind, "offset") if kind.plays_sound() => {
            "Où le son commence dans le fichier, en secondes. Négatif : le silence laissé \
             avant le son, d'une mesure au plus."
        }
        (kind, "length") if kind.plays_sound() => {
            "Durée jouée du fichier, en secondes, à partir du début choisi. D'office, \
             jusqu'à la fin du fichier."
        }
        (kind, "fade_in") if kind.plays_sound() => {
            "Temps que met le son à monter du silence à son niveau, en secondes."
        }
        (kind, "fade_out") if kind.plays_sound() => {
            "Temps que met le son à retomber au silence, à la fin, en secondes."
        }
        (kind, "loop") if kind.plays_sound() => {
            "Arrivé à la fin, le son reprend. Sans effet sur une bande qui attend son \
             départ : c'est le départ, tenu, qui la relance."
        }
        (ModuleKind::Sampler, "loop") => "Relit le fichier en boucle tant que la note est tenue.",
        (ModuleKind::Mixer, "master") => {
            "Niveau général : multiplie la somme des entrées. À 1, elle sort telle quelle ; \
             au-delà, elle est amplifiée, jusqu'à deux fois."
        }
        (ModuleKind::Mixer, _) => "Niveau de l'entrée de même numéro, dont il porte le nom.",
        (ModuleKind::Pan, "pan") => "Position : -1 à gauche, 0 au centre, 1 à droite.",
        (ModuleKind::SurroundPan, "angle") => {
            "Direction du son : 0° devant, 90° à droite, -90° à gauche, ±180° derrière."
        }
        (ModuleKind::SurroundPan, "spread") => {
            "De 0, un point précis, à 1, le son partout à la fois. Le volume reste le même."
        }
        (ModuleKind::SurroundPan, "lfe") => {
            "Part des graves (sous 120 Hz) envoyée en plus au caisson de basses."
        }
        (ModuleKind::Math, "op") => "Opération entre A et B.",
        (ModuleKind::Math, "scale") => "Gain appliqué au résultat.",
        (ModuleKind::Math, "offset") => "Valeur ajoutée au résultat.",
        (ModuleKind::Distortion, "drive") => "Force de la saturation.",
        (ModuleKind::Compressor, "threshold") => "Niveau au-dessus duquel le son est réduit.",
        (ModuleKind::Compressor, "ratio") => "Force de la réduction au-dessus du seuil.",
        (ModuleKind::Compressor, "attack") => "Rapidité de la réduction.",
        (ModuleKind::Compressor, "release") => "Rapidité du retour à la normale.",
        (ModuleKind::Compressor, "makeup") => "Gain ajouté après compression.",
        (ModuleKind::Phaser, "feedback") => "Accentue les encoches : son plus métallique.",
        (ModuleKind::Delay, "time") => "Temps entre deux répétitions.",
        (ModuleKind::Delay, "feedback") => "Part de chaque répétition réinjectée.",
        (ModuleKind::Reverb, "size") => "Taille de la pièce, donc durée de la réverbération.",
        (ModuleKind::Reverb, "damping") => "Absorbe les aigus des réflexions : son plus feutré.",
        (_, "mix") => "Dosage entre le son d'origine (0) et le son traité (1).",
        (ModuleKind::Recorder, "render") | (ModuleKind::SurroundRecorder, "length") => {
            "Durée du fichier que « Rendre hors ligne » calcule quand le morceau n'a pas \
             de fin connue : ni forme, ni motif, percussions, piano roll ou séquenceur. \
             Sinon le rendu prend le morceau entier. « ● Enregistrer » n'en tient pas compte."
        }
        (ModuleKind::Scope, "time") => "Durée affichée : courte pour l'audio, longue pour un LFO.",
        (ModuleKind::Microphone, "gain") => {
            "Amplifie (ou baisse) le son du micro, puis celui de sa prise."
        }
        (ModuleKind::Transcriber, "threshold") => {
            "Niveau en dessous duquel le son est tenu pour du silence : montez-le si le \
             bruit de la pièce fait jouer des notes."
        }
        (ModuleKind::Transcriber, "hold") => {
            "Temps qu'une hauteur doit tenir pour devenir une note."
        }
        _ => return None,
    };
    Some(text)
}

/// Pastille d'une prise : sa couleur et sa forme, comme sur un module.
fn swatch(ui: &mut Ui, kind: SignalKind, value: ValueKind) {
    let color = match kind {
        SignalKind::Audio => AUDIO_COLOR,
        SignalKind::Control => CONTROL_COLOR,
    };
    let (rect, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
    let rect = egui::Rect::from_center_size(rect.center(), egui::vec2(10.0, 10.0));
    draw_shape(ui.painter(), rect, value, color, egui::Stroke::NONE);
}

/// Liste des ports d'un module, avec leur couleur et leur rôle.
fn ports(ui: &mut Ui, kind: ModuleKind, title: &str, ports: &[Port], input: bool) {
    if ports.is_empty() {
        return;
    }
    ui.add_space(6.0);
    ui.label(RichText::new(title).strong());
    // Les entrées d'un mixeur se ressemblent toutes : une seule ligne.
    let alike = input && kind == ModuleKind::Mixer;
    for port in ports.iter().take(if alike { 1 } else { ports.len() }) {
        ui.horizontal_wrapped(|ui| {
            swatch(ui, port.kind, port.value);
            let label = match alike {
                true => format!("Entrées 1 à {MIXER_SLOTS}"),
                false => port.label.to_owned(),
            };
            ui.label(RichText::new(label).strong());
            ui.label(port_help(kind, port.id, input).unwrap_or(""));
        });
    }
}

/// Explication des couleurs et des formes des prises, et des câbles.
pub(crate) fn color_legend(ui: &mut Ui) {
    ui.label(RichText::new("Couleur et forme des prises").strong());
    ui.horizontal_wrapped(|ui| {
        swatch(ui, SignalKind::Audio, ValueKind::Continuous);
        ui.label(
            "Clair : audio. Le son lui-même, qui vibre des centaines ou des milliers de \
             fois par seconde. Son câble est épais et plein.",
        );
    });
    ui.horizontal_wrapped(|ui| {
        swatch(ui, SignalKind::Control, ValueKind::Continuous);
        ui.label(
            "Bleu pâle : contrôle. Un signal qui commande un réglage : hauteur de note, \
             gate, enveloppe, LFO. Son câble est fin et en tirets.",
        );
    });
    ui.label(
        "La forme d'une prise bleue dit ce qu'elle donne ou attend. Elle n'interdit aucun \
         câblage.",
    );
    for value in ValueKind::ALL {
        ui.horizontal_wrapped(|ui| {
            swatch(ui, SignalKind::Control, value);
            ui.label(match value {
                ValueKind::Continuous => {
                    "Rond : une valeur continue (hauteur, enveloppe, coupure d'un filtre)."
                }
                ValueKind::Discrete => {
                    "Hexagone : une valeur entière ou un choix dans une liste (durée d'un pas, \
                     forme d'onde)."
                }
                ValueKind::Binary => "Carré : oui ou non (case à cocher, gate).",
                ValueKind::Pulse => {
                    "Triangle : une impulsion, dont seul l'instant compte (temps, mesure, \
                     déclencheur)."
                }
            });
        });
    }
    ui.label(
        "Une sortie claire peut aller vers une entrée claire ou bleue (le son peut moduler \
         un réglage, comme en FM). Une sortie bleue ne va que vers une entrée bleue : un \
         signal de contrôle n'est pas un son. Les entrées des modules Maths, Oscilloscope \
         et des groupes acceptent tout.",
    );
    ui.label(
        "Un câble s'éclaire avec le niveau du signal qu'il porte. Plusieurs câbles sur une \
         même entrée s'additionnent ; une entrée « Hauteur » qui reçoit plusieurs sources \
         de notes est entourée d'orange.",
    );
    ui.label(RichText::new("Couleur des modules").strong());
    ui.label(
        "Chaque piste de la frise sans groupe, et chaque groupe de pistes, a sa couleur : \
         celle du nom de ses pistes dans la frise, de leurs notes, de leurs départs et de \
         son bouton dans la Box. Le module de la piste la porte aussi, et avec lui ceux \
         qui en descendent, par le son ou par le contrôle. Un module où se rejoignent des \
         pistes de couleurs différentes (un mixeur, par exemple), ce qui le suit, et un \
         module qui ne descend d'aucune piste restent clairs. Le rouge est gardé à ce qui \
         joue.",
    );
}

/// Règles d'écriture, une par ligne : l'exemple en police de code, puis
/// ce qu'il fait.
fn rules(ui: &mut Ui, title: &str, rules: Rules) {
    if rules.is_empty() {
        return;
    }
    ui.add_space(6.0);
    ui.label(RichText::new(title).strong());
    for (index, (theme, lines)) in rules.iter().enumerate() {
        ui.add_space(4.0);
        ui.label(RichText::new(*theme).italics());
        egui::Grid::new(("ear-help-rules", index))
            .num_columns(2)
            .spacing([12.0, 3.0])
            .striped(true)
            .show(ui, |ui| {
                for (example, text) in *lines {
                    ui.label(RichText::new(*example).monospace().strong());
                    ui.add(egui::Label::new(*text).wrap());
                    ui.end_row();
                }
            });
    }
}

/// Description en texte de chaque module qu'on peut ajouter (ou du seul
/// module `only`, par son identifiant) : rôle, branchement, ports et
/// réglages avec leurs limites, et les règles d'écriture des modules à
/// programme. Pour un assistant qui pilote Ear.
pub fn describe_modules(only: Option<&str>) -> String {
    let mut out = String::new();
    for kind in ModuleKind::ALL {
        if only.is_some_and(|id| id != kind.id()) {
            continue;
        }
        let help = module_help(kind);
        out.push_str(&format!(
            "## {} ({})\n{}\n{}\n",
            kind.id(),
            kind.label(),
            help.summary,
            help.wiring
        ));
        for (title, ports, input) in [
            ("Entrées", kind.inputs(), true),
            ("Sorties", kind.outputs(), false),
        ] {
            if ports.is_empty() {
                continue;
            }
            out.push_str(&format!("{title} :\n"));
            if input && kind == ModuleKind::Mixer {
                // Toutes pareilles : une ligne pour les dire.
                let text = port_help(kind, ports[0].id, input).unwrap_or("");
                out.push_str(&format!(
                    "- in1 à in{MIXER_SLOTS} (Entrée 1 à {MIXER_SLOTS}) : {text} L'éditeur \
                     ne montre que celles qui servent, et une de plus.\n"
                ));
                continue;
            }
            for port in ports {
                let text = port_help(kind, port.id, input).unwrap_or("");
                out.push_str(&format!("- {} ({}) : {text}\n", port.id, port.label));
            }
        }
        out.push_str(
            "Entrée commune à tous les modules :\n- mute (Couper) : coupe le module tant \
             qu'elle reçoit 1, le rétablit à 0.\n",
        );
        if !kind.params().is_empty() {
            out.push_str("Réglages :\n");
            for (rank, param) in kind.params().iter().enumerate() {
                let text = param_help(kind, param.id).unwrap_or("");
                if kind == ModuleKind::Mixer && rank < MIXER_SLOTS {
                    // Un niveau par entrée : une ligne pour tous.
                    if rank == 0 {
                        out.push_str(&format!(
                            "- level1 à level{MIXER_SLOTS} (Niveau 1 à {MIXER_SLOTS}, {} à {}, \
                             défaut {}) : {text}\n",
                            param.min, param.max, param.default
                        ));
                    }
                    continue;
                }
                let range = if param.choices.is_empty() {
                    format!(
                        "{} à {} {}, défaut {}",
                        param.min, param.max, param.unit, param.default
                    )
                } else {
                    let choices: Vec<String> = param
                        .choices
                        .iter()
                        .enumerate()
                        .map(|(i, c)| format!("{}={c}", param.min as usize + i))
                        .collect();
                    format!("{}, défaut {}", choices.join(", "), param.default)
                };
                out.push_str(&format!(
                    "- {} ({}, {range}) : {text}\n",
                    param.id, param.label
                ));
            }
        }
        out.push_str("Réglages écrits en texte dans un script, entre guillemets :\n");
        for (name, text) in script_texts(kind) {
            out.push_str(&format!("- {name} : {text}\n"));
        }
        let gestures = module_gestures(kind);
        if !gestures.is_empty() {
            out.push_str("Gestes dans l'interface :\n");
            for (gesture, text) in gestures {
                out.push_str(&format!("- {gesture} : {text}\n"));
            }
        }
        for (theme, lines) in module_rules(kind) {
            out.push_str(&format!("{}, {theme} :\n", rules_title(kind)));
            for (example, text) in *lines {
                out.push_str(&format!("- {example} : {text}\n"));
            }
        }
        out.push('\n');
    }
    out
}

/// Ce qu'un script écrit en texte pour un module de ce type, en plus de
/// ses réglages chiffrés : le nom du réglage et son rôle.
fn script_texts(kind: ModuleKind) -> Vec<(&'static str, &'static str)> {
    let mut texts = vec![("label", "nom donné au module, par exemple label=\"Basse\".")];
    if kind.has_program() {
        texts.push((
            "program",
            "texte du module (voir ses règles d'écriture) ; « \\n » pour un saut de ligne.",
        ));
    }
    if kind.takes_cues() {
        texts.push((
            "cues",
            "mesures où le départ est donné, comptées de 1 : cues=\"1 5-12\" lance le module \
             à la mesure 1, puis de la mesure 5 à la mesure 12 comprise. Plus fin : « 3.2 » \
             est le deuxième temps de la mesure 3, « 3.2.4 » son dernier quart de temps, \
             « 3.2-3.4 » va du deuxième temps au quatrième compris. Sans effet si le \
             réglage « cued » (« À la demande ») n'est pas à 1.",
        ));
    }
    match kind {
        kind if kind == ModuleKind::Sampler || kind.plays_sound() => texts.push((
            "sample",
            "fichier son (WAV, MP3, Ogg Vorbis, FLAC pour la bande son) : chemin complet, \
             chemin relatif au dossier du projet, ou sons:nom pour un son de la \
             bibliothèque. Par exemple sample=\"/Users/moi/Sons/pluie.mp3\".",
        )),
        _ => {}
    }
    // Ceux qui enregistrent, y compris le micro et le module « Son ».
    if matches!(
        kind,
        ModuleKind::Recorder
            | ModuleKind::SurroundRecorder
            | ModuleKind::Microphone
            | ModuleKind::Sound
    ) {
        texts.push((
            "folder",
            "dossier où écrire les fichiers ; sans lui, Musique/Ear.",
        ));
        texts.push(("file", "nom des fichiers, sans extension."));
    }
    match kind {
        ModuleKind::Text => {
            texts.push((
                "text",
                "le commentaire affiché ; « \\n » pour un saut de ligne.",
            ));
            texts.push(("width", "sa largeur, un nombre sans guillemets."));
            texts.push(("height", "sa hauteur, un nombre sans guillemets."));
        }
        ModuleKind::Image => {
            texts.push((
                "image",
                "fichier PNG, JPEG ou BMP : chemin complet, ou relatif au dossier du projet.",
            ));
            texts.push(("width", "sa largeur, un nombre sans guillemets."));
            texts.push(("height", "sa hauteur, un nombre sans guillemets."));
        }
        ModuleKind::Output
        | ModuleKind::SurroundOutput
        | ModuleKind::Keyboard
        | ModuleKind::MidiInput
        | ModuleKind::MidiOutput => texts.push((
            "device",
            "nom de l'appareil audio ou MIDI du module ; sans lui, celui que l'application a choisi.",
        )),
        ModuleKind::PianoRoll => texts.push((
            "notes",
            "les notes, sans guillemets : notes=[début:durée:note, …], en temps et en numéros \
             MIDI, par exemple notes=[0:1:60, 1:0.5:64].",
        )),
        _ => {}
    }
    texts
}

/// Contenu de la fenêtre d'aide d'un module.
pub(crate) fn show_module_help(ui: &mut Ui, kind: ModuleKind) {
    let help = module_help(kind);
    ui.label(help.summary);
    ui.add_space(6.0);
    ui.label(RichText::new("Comment le brancher").strong());
    ui.label(help.wiring);
    let gestures = module_gestures(kind);
    if !gestures.is_empty() {
        ui.add_space(6.0);
        ui.label(RichText::new("Gestes").strong());
        egui::Grid::new("ear-help-gestures")
            .num_columns(2)
            .spacing([12.0, 3.0])
            .striped(true)
            .show(ui, |ui| {
                for (gesture, text) in gestures {
                    ui.label(RichText::new(*gesture).strong());
                    ui.add(egui::Label::new(*text).wrap());
                    ui.end_row();
                }
            });
    }
    rules(ui, rules_title(kind), module_rules(kind));
    ports(ui, kind, "Entrées", kind.inputs(), true);
    ports(ui, kind, "Sorties", kind.outputs(), false);
    let params = kind.params();
    if !params.is_empty() {
        ui.add_space(6.0);
        ui.label(RichText::new("Réglages").strong());
        // Les pas du séquenceur partagent une explication : une seule ligne
        // pour chaque famille.
        let mut seen = Vec::new();
        for param in params {
            let Some(text) = param_help(kind, param.id) else {
                continue;
            };
            if seen.contains(&text) {
                continue;
            }
            seen.push(text);
            let name = match param.id {
                id if kind == ModuleKind::Sequencer && id.starts_with("pitch") => "Notes",
                id if kind == ModuleKind::Sequencer && id.starts_with("on") => "Pas",
                id if kind == ModuleKind::Mixer && id.starts_with("level") => "Niveaux",
                _ => param.label,
            };
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(name).strong());
                ui.label(text);
            });
        }
    }
}

/// Aide générale : les gestes de l'éditeur et les couleurs.
pub(crate) fn show_general_help(ui: &mut Ui) {
    ui.label(RichText::new("Gestes").strong());
    for line in [
        "Clic droit sur le fond : ajouter un module.",
        "Glisser le fond : déplacer le plan de travail. Molette sur le fond : le grossir ou \
         le réduire autour du pointeur (aussi : Ctrl + molette, ou pincer).",
        "Clic droit sur un module, « Copier » (ou ⌘C, Ctrl+C) : copier les modules \
         sélectionnés avec leurs réglages, leurs textes, leurs notes et les câbles qui les \
         relient. « Coller » : clic droit sur le fond, ou ⌘V (Ctrl+V). Les copies ne sont \
         pas câblées au reste.",
        "Glisser d'une sortie (à droite d'un module) vers une entrée (à gauche) : câbler.",
        "La hauteur d'un clavier, d'un motif, d'un séquenceur, d'un piano roll ou d'un \
         transcripteur, \
         câblée sur un module qui a les trois entrées « Hauteur », « Gate » et « Vélocité » : \
         les trois câbles se branchent d'un coup.",
        "Câble lâché dans le vide : un menu propose d'ajouter un module déjà branché ; \
         clic ailleurs ou clic droit pour annuler. Taper quelques lettres ne montre que les \
         modules de ce nom : Entrée prend le premier, Échap revient à toute la liste, un \
         second Échap ferme le menu.",
        "Sous chaque réglage, une prise sur le bord bas du module : un câble qui y arrive le \
         module (un signal de 1 parcourt toute la plage du réglage). Le potentiomètre suit \
         alors la valeur reçue, en rouge si elle sort de ses limites ; le point sur son arc \
         marque la valeur réglée à la main.",
        "Ctrl + glisser sur le fond : tirer un trait rouge qui coupe tous les câbles qu'il \
         traverse. Un câble caché derrière un module n'est pas coupé. « Annuler » les rend \
         tous d'un coup.",
        "Clic droit sur un câble (il s'épaissit sous la souris) : le supprimer.",
        "Clic droit sur une broche : son menu. « Débrancher » supprime tous ses câbles ; \
         dans un groupe, « Connecteur groupe » la montre sur le groupe (elle porte alors \
         un T), ou cesse de la montrer.",
        "Dans un groupe, un câble lâché sur le fond propose d'abord « Connecteur groupe » : \
         sa prise est alors montrée sur le groupe, du même côté. Les modules à créer \
         viennent ensuite.",
        "Un câble lâché sur un groupe l'ouvre, et suit le pointeur : un clic sur une prise \
         l'y branche et la montre sur le groupe, un clic sur un groupe y entre. Échap, ou \
         un clic sur le fond, abandonne le câble et ressort du groupe.",
        "Clic droit sur un module, « Nouveau panneau » : Ear demande un nom, puis un cadre \
         l'entoure, lui et les modules sélectionnés avec lui, derrière les modules. Le nom \
         est écrit sur son bord haut, et en grand sur son fond. Il suit ses modules quand \
         on les déplace. « Placer dans un panneau » les ajoute à un panneau qui existe (un \
         module peut être dans plusieurs), « Sortir des panneaux » les en retire ; le nom du \
         panneau se change dans le même menu. Un panneau ne change rien au son.",
        "Clic sur le haut-parleur, à droite de la barre d'un module : le couper, ou le \
         rétablir. Coupé, il est grisé, et tout se passe comme si rien n'était branché à ses \
         sorties. Un module coupé, ou dont aucune sortie n'est branchée, n'est plus calculé, \
         ni tout ce qui ne servait qu'à lui.",
        "Sur le bord bas de chaque module, sous le haut-parleur de sa barre, un haut-parleur \
         rouge barré dans un carré : la prise qui le coupe. Elle coupe le module tant qu'elle reçoit 1 (en fait dès 0,5), et \
         le rétablit à 0 : une « Courbe » « 1@8m 0@1m », jouée « Une fois », le fait entrer à la neuvième mesure, \
         un LFO carré le hache.",
        "Clic sur les deux points reliés, à gauche du haut-parleur : contourner un module qui \
         traite le son (bypass), ou le remettre dans le circuit. Contourné, il est grisé et \
         n'est plus calculé : une ligne claire montre que sa sortie donne le son qu'il \
         reçoit, tel quel.",
        "⌘ + glisser depuis une broche : déplacer ses câbles vers une autre broche ; lâchés \
         sur le fond, ils sont supprimés.",
        "Glisser un potentiomètre, ou tourner la molette dessus : le régler. Maj : réglage \
         fin. Double-clic : valeur par défaut. Clic droit : le confier à une macro.",
        "Maj + clic ou Maj + glisser sur le fond : sélectionner plusieurs modules ; clic \
         droit sur l'un d'eux, « Grouper » (ou ⌘G). Les câbles qui sortent de la sélection \
         passent par les connecteurs du groupe.",
        "Les modules sélectionnés se déplacent ensemble. Clic sur un autre module : le \
         sélectionner seul. ⌘ + clic sur l'un d'eux : le retirer de la sélection ; ⌘ + clic \
         sur le fond : tout désélectionner (un clic simple sur le fond ne désélectionne \
         pas).",
        "Double-clic sur le titre d'un module : le renommer (Entrée pour valider, Échap \
         pour annuler ; un nom vide rend celui du type).",
        "Poignée en bas à droite d'un champ de programme (Motif, Percussions, Tempo, Courbe) : le \
         glisser pour l'étirer ; double-clic : taille automatique. Un texte plus long que le \
         champ y défile, à la molette ou par l'ascenseur ; pendant la lecture, il suit la \
         note jouée.",
        "Tab : entrer dans le groupe sélectionné, ou en sortir.",
        "« ⌖ », en haut à gauche du plan de travail : recentrer la vue sur l'ensemble des \
         modules, à une échelle où ils tiennent tous.",
        "« ⟲ Boucle », dans la barre de lecture : enfoncé, la lecture reprend en boucle sur \
         les mesures choisies, ou sur tout le morceau avec « Tout » ; relâché, le morceau \
         est joué une fois, puis la lecture s'arrête. Sans forme, le morceau dure ce qu'il \
         faut à sa plus longue source de notes pour jouer une fois.",
        "« Fichier › Exporter en WAV… » : écrit dans un fichier WAV stéréo ce qui arrive aux \
         modules « Sortie », d'un bout à l'autre du morceau, puis ce qu'il faut aux dernières \
         notes pour s'éteindre ; le calcul prend quelques secondes et ne fait rien entendre. \
         « Exporter en MP3… » et « Exporter en Ogg Vorbis… » écrivent le même morceau dans \
         un fichier compressé, bien plus léger. \
         « Exporter en 5.1… » fait de même que le WAV, sur six canaux, pour la « Sortie 5.1 ». Ce qu'on \
         joue au clavier n'y est pas ; sans forme ni source de notes, l'export dure trente \
         secondes. Application autonome seulement.",
        "« ▤ Frise », en haut à droite : la frise du morceau, en bas. Sa première ligne \
         est la forme, à écrire dans le champ « Forme » : les sections dans l'ordre où elles \
         se jouent, avec leur longueur en mesures (« intro@4 A@8 A B@8 A!2 »). Dessous, une \
         ligne par Motif, Percussions, Piano roll ou Séquenceur montre où il joue. Double-clic \
         sur le nom d'une piste : le plan de travail montre son module. Glisser ce nom : \
         déplacer la piste parmi les autres. Un clic dans la frise \
         place la lecture ; un clic sur une section la joue en boucle, un second la libère. \
         « M » coupe une piste, « S » la laisse seule. « − » et « + », ou Ctrl + molette \
         (⌘ + molette) sur la frise, la réduisent ou la grossissent ; pendant la lecture, \
         elle défile pour garder la position de lecture à l'écran. Sur la piste d'un \
         module qui attend son départ, un clic pose ou retire un départ et un glisser le \
         tient sur plusieurs mesures ; la lecture se place alors par la règle des mesures.",
        "Groupes de pistes : un clic droit sur une piste de la frise, « Grouper », la met \
         dans un groupe neuf, dont l'en-tête prend place au-dessus d'elle. Glisser le nom \
         d'une autre piste sur le groupe l'y ajoute ; le glisser ailleurs l'en sort ; un \
         groupe ne contient pas d'autre groupe. Double-clic sur le nom du groupe : le \
         renommer ; clic droit : le renommer ou le défaire. Une piste groupée passe \
         « À la demande » : les départs posés dans les mesures du groupe \
         lancent toutes ses pistes, en plus des leurs. « M » et « S » de l'en-tête coupent \
         ou isolent tout le groupe.",
        "« ▦ Box », à côté de « ▤ Frise » : à droite du plan de travail, un bouton carré \
         par groupe de pistes et par piste sans groupe, de la couleur que ses pistes ont \
         dans la frise : plein quand il est allumé, cerné sinon. Un clic allume le bouton : ses \
         pistes partent au début de la prochaine mesure et reprennent tant qu'il est \
         allumé. Un clic sur un bouton allumé les arrête au début de la prochaine mesure. \
         Une piste lancée ou arrêtée ainsi passe « À la demande ». Glisser un bouton \
         le range parmi les autres ; le bord gauche du panneau se tire pour l'élargir.",
        "Dans un Motif ou des Percussions, une ligne « A: » ouvre ce que le module joue dans \
         la section A du morceau. Changer la forme suffit alors à réarranger le morceau.",
        "« Composer », dans la frise, à droite de la forme : écrit d'un coup les pistes du \
         morceau d'après sa forme, sa grille et un style (Ballade, Pop, Rock, Funk, Électro, \
         Ambiance) : batterie, basse, accords, arpège et mélodie, chacune avec son \
         instrument. Les sections ne jouent pas toutes la même chose : l'introduction et la \
         fin sans batterie ni mélodie, un refrain plus fourni que le couplet, un pont \
         allégé. Leur rôle se lit dans leur nom : intro, couplet ou A, refrain ou B, pont ou \
         C, fin. Un morceau sans forme reçoit celle du style ; un morceau sans grille, une \
         grille écrite en degrés, qui suit sa tonalité. « Pistes » choisit celles à écrire, \
         « Densité » et « Surprise » dosent l'ensemble, « Autre tirage » en tire d'autres ; \
         l'aperçu montre où chaque piste joue, et son texte sous la souris. Dans \
         l'application autonome, « ▶ Écouter » fait entendre le tout à part, du début à la \
         fin, sans rien changer au morceau. « Garder » ajoute les pistes sous les modules \
         du patch : un Motif et son Instrument par piste, des Percussions pour la batterie, \
         un Mixeur et un Vu-mètre vers la sortie. Ce sont des modules ordinaires : chaque \
         texte se retouche à la main, se remplace par « Proposer » ou se varie. « Annuler » \
         retire le tout.",
        "Le bouton « 4/4 » de la barre de lecture règle le chiffrage de mesure : les \
         chiffrages courants, ou un nombre de temps et la valeur de chacun. Motifs, piano \
         rolls, boucle, frise et durées en mesures des programmes comptent avec lui ; le \
         tempo reste donné à la noire. Un seul chiffrage par morceau.",
        "« Fichier › Importer un fichier MIDI… » : un nouveau projet tiré d'un fichier .mid, \
         avec un Motif par piste et par instrument, son Instrument (ou une Batterie MIDI \
         pour le canal 10), le chiffrage du fichier et un module Tempo si le tempo change. \
         Chaque partie sort par un VCA à son nom, pour la doser à la main. Un Mixeur \
         les réunit, chacune sur une entrée à son nom, devant le Vu-mètre qui montre \
         le niveau à chaque entrée de la sortie. \
         Volume, expression, panoramique, réverbération et chorus des canaux sont repris \
         en réglages ; ce qui bouge pendant les notes (pitch bend, portamento, molette, \
         pression, volume, panoramique) est écrit sur elles, en « :b », « :vib », « :vol » \
         et « :pan ». Les pédales de maintien, sostenuto et douce comptent dans la durée \
         et la force des notes. Les marqueurs du \
         fichier, ou la longueur d'un morceau trop long pour un seul motif, en font les \
         sections de la forme. Les passages qui reviennent sont écrits une fois dans un \
         module Phrases, et les motifs les appellent. « Annuler » rend le projet d'avant.",
        "« ? » en haut d'un module : son aide. « − » / « + » : masquer ou afficher ses \
         réglages. « × » : le supprimer.",
    ] {
        ui.label(format!("• {line}"));
    }
    ui.add_space(8.0);
    color_legend(ui);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un assistant ne connaît du script que ce que lui dit
    /// [`describe_modules`] : chaque nom qu'un module peut y écrire.
    #[test]
    fn every_setting_a_script_writes_is_described() {
        for kind in ModuleKind::ALL {
            let mut patch = ear_patch::Patch::new();
            let id = patch.add_node(kind, [0.0, 0.0]);
            // Chaque réglage en texte, là où le module en a un.
            let _ = patch.set_label(id, Some("Nom".to_owned()));
            let _ = patch.set_comment(id, "note".to_owned());
            let _ = patch.set_image(id, Some("image.png".to_owned()));
            if kind == ModuleKind::Sampler || kind.plays_sound() {
                let _ = patch.set_sample(id, Some("son.wav".to_owned()));
            }
            if matches!(
                kind,
                ModuleKind::Output
                    | ModuleKind::SurroundOutput
                    | ModuleKind::Keyboard
                    | ModuleKind::MidiInput
                    | ModuleKind::MidiOutput
            ) {
                let _ = patch.set_device(id, Some("appareil".to_owned()));
            }
            if matches!(
                kind,
                ModuleKind::Recorder
                    | ModuleKind::SurroundRecorder
                    | ModuleKind::Microphone
                    | ModuleKind::Sound
            ) {
                let _ = patch.set_folder(id, Some("dossier".to_owned()));
                let _ = patch.set_file_name(id, Some("prise".to_owned()));
            }
            let _ = patch.set_program_size(id, Some([200.0, 100.0]));
            let script = ear_patch::to_script(&patch);
            let line = script.lines().find(|line| line.contains(" = "));
            let line = line.expect("le module est écrit");
            let described = describe_modules(Some(kind.id()));
            for before in line.split("=\"").flat_map(|part| part.split('=')) {
                let name = before.rsplit(['(', ' ']).next().unwrap_or("");
                let settings =
                    line.contains(&format!("({name}=")) || line.contains(&format!(" {name}="));
                if settings && !name.is_empty() {
                    assert!(
                        described.contains(&format!("- {name} ")),
                        "{} : « {name} » n'est pas décrit\n{line}",
                        kind.id()
                    );
                }
            }
        }
    }

    #[test]
    fn every_example_of_the_pattern_rules_is_valid() {
        for kind in [ModuleKind::Pattern, ModuleKind::Percussion] {
            for (example, _) in module_rules(kind).iter().flat_map(|(_, lines)| *lines) {
                if example.is_empty() || example.starts_with("//") {
                    continue;
                }
                for text in example.split("  ") {
                    assert!(
                        ear_patch::read_program(kind, text).is_ok(),
                        "{text}: {:?}",
                        ear_patch::read_program(kind, text).err()
                    );
                }
            }
        }
    }

    #[test]
    fn every_port_and_setting_is_explained() {
        for kind in ModuleKind::EVERY {
            let help = module_help(kind);
            assert!(!help.summary.is_empty() && !help.wiring.is_empty());
            for port in kind.inputs() {
                assert!(
                    port_help(kind, port.id, true).is_some(),
                    "{kind:?} {}",
                    port.id
                );
            }
            for port in kind.outputs() {
                assert!(
                    port_help(kind, port.id, false).is_some(),
                    "{kind:?} {}",
                    port.id
                );
            }
            for param in kind.params() {
                assert!(
                    param_help(kind, param.id).is_some(),
                    "{kind:?} {}",
                    param.id
                );
            }
        }
    }
}
