# Ear

Environnement de création sonore et musicale à base de nœuds, écrit en Rust :
une application autonome, et un plugin CLAP / VST3 pour les DAW.

- [Décisions de départ](docs/decisions.md)
- [Plan de développement](docs/plan.md)
- [Évaluation de l'interface : Vizia ou rendu sur mesure](docs/evaluation-interface.md)

## Utilisation

Le menu « Aide » ouvre « Gestes et broches » (les gestes de l'éditeur et la
couleur des broches) et « Solfège » ; le bouton « ? » de chaque module ouvre son
aide (rôle, branchement, réglages).

La page « Solfège » aide à recopier une partition dans des modules « Motif » :
chaque signe est dessiné, expliqué et accompagné de ce qu'on écrit pour lui —
clés et noms des notes, armure et altérations, durées et silences, mesure et
tempo, accords et voix, nuances (de *ppp*, `:v0.15`, à *fff*, `:v1`), liaisons et
articulations, ornements, « Retenir » ou « Pressez » (module « Tempo »),
reprises et renvois. Le sommaire du haut mène à chaque partie, et « Copier »
prend l'exemple.

- Couleur des broches : claire pour l'audio, bleu pâle pour le contrôle
  (hauteur, gate, enveloppe, LFO). Une sortie claire peut alimenter une
  entrée bleue, pas l'inverse. Le câble du son est épais et plein, celui du
  contrôle fin et en tirets.
- Couleur des modules : chaque piste de la frise sans groupe, et chaque
  groupe de pistes, a sa couleur, celle de son ruban (six couleurs, dans
  l'ordre de la frise). Elle cerne le nom de ses pistes dans la frise, leurs
  notes et leurs départs, son bouton dans la Box, et dans le plan de travail
  le module de la piste et ceux qui en descendent, par le son ou par le
  contrôle. Un module où se rejoignent des pistes de rubans différents (un
  mixeur, par exemple), ce qui le suit, et un module qui ne descend
  d'aucune piste restent clairs. Le rouge est gardé à ce qui joue.
- « − » / « + » en haut d'un module masque ou affiche ses réglages.
- Clic droit sur le fond : ajouter un module (oscillateur, filtre, enveloppe,
  LFO, VCA, sortie).
- Glisser d'une sortie vers une entrée pour câbler ; clic droit sur un câble
  pour le supprimer, sur une broche pour la débrancher. Ctrl + glisser sur
  le fond coupe tous les câbles que le trait traverse. Un câble lâché dans
  le vide propose d'ajouter un module déjà branché ; taper quelques lettres
  ne montre que les modules de ce nom (Entrée prend le premier, Échap
  revient à toute la liste, un second Échap ferme le menu). La hauteur d'un
  clavier, d'un motif, d'un séquenceur, d'un piano roll ou d'un
  transcripteur, câblée sur
  un module qui a les trois entrées « Hauteur », « Gate » et « Vélocité »,
  emmène les deux autres câbles. Les connexions invalides sont refusées.
- Chaque réglage a sa prise juste en dessous, à cheval sur le bord bas du
  module : un câble qui y arrive le module autour de la valeur du
  potentiomètre (un signal de 1 parcourt toute la plage). Dans le
  séquenceur, chaque pas a deux prises côte à côte : celle de sa case, puis
  celle de sa note. Le nombre de voix, le legato et l'accord du séquenceur,
  qui changent la forme du graphe, n'en ont pas. Un module replié garde à
  gauche ses prises câblées.
- La forme d'une prise bleue dit ce qu'elle donne ou attend : rond pour une
  valeur continue, hexagone pour une valeur entière ou un choix dans une
  liste, carré pour oui ou non (case, gate), triangle pour une impulsion
  (temps, mesure, déclencheur). Elle n'interdit aucun câblage.
- Un potentiomètre câblé suit la valeur qu'il reçoit ; il devient rouge si
  elle sort de ses limites, où le module s'arrête. Un point sur son arc
  marque la valeur réglée à la main. Les entrées « Coupure » du filtre,
  « Position » et « Rotation » font bouger de même leur potentiomètre.
- Glisser le fond déplace le plan de travail ; la molette sur le fond le
  grossit ou le réduit autour du pointeur (aussi : Ctrl + molette, ou
  pincer).
- Clic droit sur un module, « Copier » (ou ⌘C / Ctrl+C) : les modules
  sélectionnés sont copiés avec leurs réglages, leurs textes, leurs notes, le
  contenu des groupes et les câbles qui les relient entre eux. « Coller » :
  clic droit sur le fond, ou ⌘V / Ctrl+V. Les copies arrivent sélectionnées,
  sans câble vers le reste du patch ; les panneaux et les macros ne suivent
  pas.
- Glisser un potentiomètre, ou tourner la molette dessus, pour le régler
  (Maj : réglage fin, double-clic : valeur par défaut). Un double-clic sur la valeur affichée dessous permet
  de la saisir au clavier (« 2k » ou « 2 kHz » pour 2 000 Hz) ; Entrée
  valide, Échap annule.
- L'icône 🗁 de la barre d'un module ouvre ses préréglages : ceux de son type,
  à appliquer d'un clic, et « Enregistrer un nouveau préréglage ». Ils sont
  rangés en JSON dans `Presets de modules/<nom du module>/`, à côté du
  dossier `Presets` des patchs.
- Le module « Instrument » prend le nom de l'instrument choisi, tant qu'on
  ne l'a pas renommé.
- Le bouton × d'un module le supprime. « Annuler » et « Rétablir » couvrent
  toutes les modifications.
- Les notes entrent dans le graphe par le module « Clavier » : sa sortie
  « Hauteur » se branche sur un oscillateur, sa sortie « Gate » sur une
  enveloppe. Il reçoit les notes du clavier MIDI et celles de son clavier à
  l'écran, jouable à la souris ; les touches tenues au clavier MIDI s'y
  allument. Sa sortie « Vélocité » donne la force de chaque note : celle de
  la frappe au clavier MIDI ; à l'écran, plus on clique bas sur la touche,
  plus elle est forte. Branchez-la sur l'entrée « Vélocité » d'une enveloppe
  ou d'un instrument. Les notes jouées s'écrivent à droite, en notation anglo-saxonne
  et classique (« C4 Do »), décalage d'octave compris : ce sont celles qui
  s'entendent, donc une seule à la fois quand « Voix » vaut 1.
- « Couper les notes » relâche toutes les notes, y compris une note restée
  bloquée.
- Un oscillateur sans câble de hauteur joue le do central en continu ; une
  enveloppe sans câble de gate reste fermée.
- Le module « Clavier » règle aussi le nombre de voix (jusqu'à 8) et le
  mode legato.
- Le module « Séquenceur » joue huit pas, calés sur le tempo de l'hôte ; il
  ne joue que pendant la lecture. Son réglage « Accord » fait jouer un accord
  sur chaque pas. « Vélocité » règle la force des pas, que donne la sortie du
  même nom, et « Accent » ceux qui jouent à pleine force.
- Le module « Motif » est un séquenceur écrit en texte, dans la
  mini-notation de Strudel. Un cycle dure une mesure, que ses pas partagent :
  `c3 e3 g3 ~` joue trois notes et un silence. `[e3 g3]` met deux notes dans
  un pas, `<c3 eb3>` en prend une par cycle, `[c3,e3,g3]` joue un accord,
  `c3*2` double un pas, `c3/2` ne le joue qu'un cycle sur deux, `c3!3` le
  répète, `c3@3` (ou `c3 _ _`) l'allonge, `c2(3,8)` répartit trois coups sur
  huit pas. `<c3@3 e3>` tient c3 trois cycles, `{c3 e3 g3, c2 g2}` joue la
  seconde couche au pas de la première (polymétrie, `%4` pour quatre pas
  par cycle). Hasard : `c3?` ne joue qu'une fois sur deux (`c3?0.2` saute
  une fois sur cinq), `[c3 | e3]` tire l'un ou l'autre à chaque cycle ; le
  tirage se répète tous les 16 cycles, et le réglage « Hasard » en donne un
  autre. Nuances et articulation : `c3:v0.5` donne une vélocité de 0 à 1,
  sur la sortie « Vélocité » (à brancher sur l'entrée de même nom d'une
  enveloppe, dont le pic suit), et `c3:d0.3` fait sonner la note 0,3 de son
  pas (au-delà de 1, elle chevauche la suivante) ; sur un groupe,
  `[c3 e3]:v0.4` vaut pour ses notes qui n'ont pas les leurs. Réglages libres :
  `c3:x0.5:y-1:z0.2` donne des valeurs de -1 à 1 (0 par défaut) sur les
  sorties « X », « Y » et « Z », à câbler où l'on veut (filtre, panoramique,
  dosage d'un vibrato). Variations pendant la note, qui la suivent quand on
  insère des mesures : `c3:b(0..2)` fait glisser sa hauteur de deux
  demi-tons, `c3:b(0@3 >2@1)` la garde droite aux trois quarts avant de la
  monter (`@` compte des parts de la durée, comme dans « Tempo ») ;
  `c3:vib0.3` la fait vibrer de 0,3 demi-ton, `c3:vib(0.3,6,0.25)` six fois
  par seconde après un quart de seconde, `c3:vib(0..0.5)` de plus en plus
  large ; `c3:vol(0.3..1)` monte son volume (sortie « Volume », à câbler sur
  le « Niveau » d'un VCA) et `c3:pan(-1..1)` la promène de gauche à droite
  (sortie « Panoramique », à câbler sur la « Position » d'un module
  Panoramique). Sur un groupe, `[c3 e3 g3]:vol(0..1)`, la forme le couvre
  d'un bout à l'autre ; chaque note d'un accord peut avoir la sienne.
  « Hauteur » porte le glissement et le vibrato sans autre câble. Les notes s'écrivent `c3`, `eb4`, `f#2` (octave 3 par défaut) ou
  par leur numéro MIDI. Le motif boucle dès qu'il se répète, prend autant de
  voix que de notes jouées ensemble, et ses notes jouées s'allument dans le
  texte. Ses réglages : la durée du gate, une transposition, la graine du
  hasard, et « Humain », qui retarde et adoucit un peu chaque note, au
  hasard, pour un jeu moins mécanique (aussi sur le module « Percussions »).
  Tab, dans le texte (ou le bouton « Notes »), ouvre les notes au bas de
  l'écran, où la souris règle leur hauteur et leur durée. Elles tiennent un
  tiers de l'écran ; celles d'autres modules s'y rangent côte à côte, les
  dernières touchées sont entourées, et Échap ou « × » les ferme. Pincer (ou
  ⌘ + molette) zoome sur le temps, avec Option sur les hauteurs. Les mesures sont
  numérotées, et une tête de lecture parcourt la grille quand le motif joue.
- Le module « Instrument » joue les 128 instruments de General MIDI (pianos,
  orgues, guitares, cordes, cuivres…) avec de vraies notes enregistrées,
  fournies avec Ear. Branchez-y le gate et la hauteur d'un clavier ou d'un
  motif, et sa sortie directement sur la sortie générale.
- Le module « Batterie MIDI » joue les percussions de General MIDI avec de
  vrais sons enregistrés : chaque note y est une percussion (36 grosse
  caisse, 38 caisse claire, 42 charleston fermé, 46 ouvert, 49 crash… ; la
  liste complète est dans son aide). Branchez-y la hauteur d'un motif, par
  exemple `36 38 [36 36] 38, 42*8` : ce câble suffit, le gate et la vélocité
  suivent. Sept batteries au choix : Standard, Salle, Puissante,
  Électronique, TR-808, Jazz et Balais, ramenées au même niveau : un même
  rythme sonne aussi fort de l'une à l'autre. Le même motif peut jouer aussi
  un appareil, par une « Sortie MIDI ».
- Le module « Harmoniques » est un oscillateur additif : une sinusoïde et ses
  cinq harmoniques suivantes, dont les six niveaux se règlent.
- Le module « Bruit filtré » joue deux bandes de bruit blanc centrées sur la
  note reçue, chacune réglée par son écart à la note (en pourcentage) et son
  niveau. Très serrée (0,3 %), une bande chante comme une flûte ou une corne
  de brume, sans gargouillis ; large (30 % et plus), elle fait un souffle
  autour. Le volume d'une bande ne dépend que de son niveau.
- Le module « Percussions » est une boîte à rythmes écrite dans la même
  mini-notation : `bd sd [bd bd] sd, hh*8`. Les noms sont ceux de Strudel :
  `bd` grosse caisse, `sd` caisse claire, `rim`, `cp`, `hh` et `oh`
  charlestons, `lt`, `mt`, `ht` toms, `cr`, `rd` cymbales, `cb`, `sh`, `tb`.
  Les sons sont synthétisés, à la manière d'une 808 ou d'une 909, et la sortie
  se branche directement sur la sortie générale. `bd:v0.5` règle la vélocité,
  `oh:d0.3` la résonance, `bd:3` choisit une des huit variantes ; le bouton
  « Rythmes » propose des motifs tout prêts.
- Le module « Tempo » règle le tempo du patch : il remplace celui de la barre
  du haut, qui le reprend et le modifie, et sa prise permet de le faire
  varier. Ses sorties « Temps » et « Mesure » battent chaque temps et le
  premier temps de chaque mesure, pendant la lecture. Seul le
  premier module « Tempo » du patch principal règle le tempo ; dans un hôte,
  la position de lecture reste celle de l'hôte.
- Les autres modules « Tempo » sont des horloges à part : chacun bat son
  propre tempo (et son propre programme). Leur sortie « Position », branchée
  sur l'entrée « Horloge » d'un séquenceur ou d'un piano roll, le fait jouer
  à ce tempo : deux tempos peuvent jouer ensemble, le temps d'une transition
  par exemple.
- Le module « Courbe » écrit des valeurs dans le temps avec le même langage :
  `0..1@2s 1@1m >0@4t` monte de 0 à 1 en 2 s, tient une mesure, redescend
  en 4 temps. Écrit tout entier en temps ou en mesures, il suit la position
  de lecture (la placer dans la frise ou boucler un passage donne la valeur
  de l'endroit), comme le programme du tempo du patch ; avec des durées en
  secondes, il part à chaque lecture et compte le temps écoulé. Câblée, son
  entrée « Déclencheur » le relance à chaque front. Branché sur la prise d'un réglage, il en donne la valeur
  même, dans son unité : `880` sur la coupure d'un filtre la met à 880 Hz,
  `60@20s 120@10s` sur le tempo le pilote. L'étape jouée s'allume dans le
  texte.
- Son programme s'écrit en texte, à la manière de la mini-notation de
  Strudel : `60@20s 120@10s >40@5s` joue 20 s à 60 bpm, 10 s à 120, puis
  descend vers 40 en 5 s. Une durée se donne en secondes (`s`), en temps
  (`t`) ou en mesures (`m`), une mesure par défaut ; `90..140@2m` monte de
  90 à 140, `[60@4t 120@4t]!8` répète un groupe, `//` commente. Ctrl+Entrée
  (⌘+Entrée) applique le texte ; pendant la lecture, le segment joué
  s'allume et la barre du haut montre le tempo joué. À la fin, le programme
  recommence (« En boucle ») ou garde son dernier tempo (« Une fois »).
- Clic droit sur un potentiomètre : le confier à l'une des huit macros, que
  l'hôte peut automatiser. Cela vaut aussi à l'intérieur d'un sous-patch.
- Le module « Piano roll » joue en boucle une mélodie dessinée sur sa
  grille : un clic pose ou retire une note, glisser vers la droite l'allonge.
  Les notes superposées forment des accords, dans la limite de son nombre
  de voix. ⌥ + glisser une note vers le haut ou le bas règle sa vélocité,
  que donne la sortie « Vélocité » : plus la note est claire, plus elle est
  forte.
- Le signal d'un câble est mono. La sortie générale a une entrée gauche et
  une entrée droite ; sans câble à droite, la gauche alimente les deux
  canaux. Le panoramique, la réverbe et le chorus ont une sortie par canal.
- Son 5.1 : le module « Panoramique 5.1 » place un son autour de l'auditeur
  (« Angle » : 0° devant, 90° à droite, ±180° derrière ; « Étendue » : d'un
  point à partout ; « Graves » : part envoyée au caisson), et le module
  « Sortie 5.1 » reçoit les six canaux. Un câble tiré du panoramique dans le
  vide, puis « Sortie 5.1 », branche les six d'un coup. La scie d'un LFO sur
  l'entrée « Rotation » fait tourner le son (preset « Manège 5.1 »).
  L'application ouvre six canaux si la sortie audio les a, dans l'ordre
  gauche, droite, centre, graves, arrière gauche, arrière droite. Ailleurs
  (casque, plugin), il est réduit en stéréo, et la barre du haut l'indique.
  Le module « Enregistreur 5.1 » écrit les six canaux dans un fichier WAV,
  même sans sortie audio 5.1.
- L'entrée « FM » d'un oscillateur module sa phase : on y branche un autre
  oscillateur, et « Indice FM » dose l'effet.
- Le bouton « Parcourir… » de l'échantillonneur ouvre le sélecteur de
  fichiers ; le chemin peut aussi être saisi à la main.
- Groupes, à la manière de Blender : sélectionnez des modules (Maj + clic,
  ou Maj + glisser sur le fond ; un clic sur un module le sélectionne
  seul), puis clic droit sur l'un d'eux, « Grouper » (ou ⌘G). Chaque prise qu'un câble reliait à l'extérieur devient un
  connecteur du groupe, et le câble y passe : à gauche les entrées audio, à
  droite les sorties, en bas les entrées de contrôle. La bulle d'un
  connecteur donne le module et la prise qu'il montre. Tab entre dans le
  groupe sélectionné et en ressort ; à l'intérieur, une prise montrée sur le
  groupe porte un T, et clic droit sur une prise, « Connecteur groupe », en
  montre une autre ou la retire. Deux gestes font un connecteur en câblant :
  dans un groupe, un câble lâché sur le fond propose d'abord « Connecteur
  groupe », puis les modules ; dehors, un câble lâché sur un groupe l'ouvre
  et suit le pointeur jusqu'à la prise cliquée, qui devient un connecteur où
  il se branche (un clic sur un groupe y entre à son tour ; Échap, ou un
  clic sur le fond, abandonne le câble et ressort). « Dégrouper » remet ses
  modules à plat.
- Panneaux, pour s'y retrouver : clic droit sur un module, ou sur l'un des
  modules sélectionnés, « Nouveau panneau » demande un nom, puis les
  entoure d'un cadre dessiné derrière les modules et les groupes. Le nom
  est écrit sur le bord haut, à gauche, et en grand sur le fond du panneau. Le cadre suit ses modules :
  il s'étire et se resserre quand on les déplace. « Placer dans un
  panneau » les ajoute à un panneau qui existe (un module peut être dans
  plusieurs), « Sortir des panneaux » les en retire, et le nom de chaque
  panneau du module se change dans ce même menu. Un panneau ne change rien
  au son ; vidé, il disparaît.
  « Exporter… » l'écrit dans un fichier, que « Importer un groupe… » insère
  ailleurs ; « Ajouter à mes modules » le propose dans le menu d'ajout. Un
  groupe peut en contenir d'autres. Les anciens groupes, avec leurs modules
  « Entrées » et « Sorties », sont convertis à la lecture.
- Clic droit sur une prise : « Débrancher » retire tous ses câbles.
- À droite de la barre de chaque module, un haut-parleur : un clic coupe le
  module, qui devient gris, un autre le rétablit. Tout se passe alors comme
  si rien n'était branché à ses sorties : un filtre coupé ne laisse plus rien
  passer, un réglage piloté par une courbe coupée revient à sa valeur. Un
  groupe coupé l'est avec tout son contenu ; le module « Tempo », lui, règle
  toujours le tempo du patch.
- À l'aplomb du haut-parleur, sur le bord bas du module ou du groupe, une
  prise carrée avec un haut-parleur rouge barré le coupe par câble : coupé
  tant qu'elle reçoit 1 (en fait dès 0,5), rétabli à 0. Le module est alors
  grisé et son haut-parleur rouge. Une « Courbe » dont le programme est
  `1@8m 0@1m`, jouée « Une fois », fait ainsi entrer un instrument à la
  neuvième mesure ; un LFO carré hache le son. Le son s'éteint et revient en 5 ms, sans claquement,
  et ce qui ne servait qu'au module coupé n'est plus calculé. Le
  haut-parleur et la prise s'ajoutent : le module joue si ni l'un ni l'autre
  ne le coupe.
- À gauche du haut-parleur, les modules qui ont une entrée et une sortie
  audio (filtre, VCA, délai… et les groupes) ont un bouton de contournement
  (bypass), deux points reliés par un trait. Le module contourné est grisé et
  n'est plus calculé ; une ligne claire, de son entrée à sa sortie, montre
  qu'il donne le son tel qu'il le reçoit. Un son mono va alors à gauche et à
  droite, un mixeur additionne ses entrées sans les doser, et le panoramique
  5.1 ne joue que devant.
- Un mixeur a deux entrées, leurs niveaux et son niveau général quand on le
  pose. Dès que toutes ses entrées sont branchées, une entrée de plus
  apparaît, sans potentiomètre ; branchée, elle prend le sien, et une autre
  la suit, jusqu'à 32. Chaque entrée porte le nom du module branché, que
  rappelle son potentiomètre. Débranchée, une entrée disparaît avec son
  potentiomètre et les suivantes prennent sa place ; elle reste si un câble
  ou une macro commande son niveau.
- Une sortie audio dont le signal dépasse 1 (et serait écrêté à la sortie
  générale) devient rouge pendant 3 secondes.
- Le moteur ne calcule que les modules qui mènent quelque part (sortie,
  enregistreur, oscilloscope, tempo). Un module coupé,
  ou dont aucune sortie n'est branchée, ne l'est pas, ni, de proche en
  proche, ceux qui ne servaient qu'à lui. Rétablie, une courbe reprend où
  elle en serait sans la coupure. Une voix silencieuse depuis un
  instant, sans note tenue, s'endort : sa chaîne n'est plus calculée
  jusqu'à la note suivante. Une chaîne qui ne retombe jamais au silence
  (un oscillateur branché sans enveloppe) reste éveillée.
- « Fichier › Importer un fichier MIDI… » fait d'un fichier `.mid` un
  nouveau projet : un module « Motif » par piste, qui joue un « Instrument »
  réglé sur le son de la piste, ou une « Batterie MIDI » pour le canal 10,
  tous vers une même sortie. Chaque partie passe par un « VCA » à son nom,
  juste après son instrument : c'est là qu'on la dose à la main, car le
  volume écrit sur les notes y arrive aussi, sur sa prise « Niveau ». Le
  panoramique et les envois vers les effets
  viennent après ce VCA : le baisser baisse la partie entière. Un
  « Vu-mètre » précède chaque entrée câblée de la sortie (« Gauche » et
  « Droite » dès qu'une partie est placée ou passe par un effet) et montre le
  niveau de la somme. Juste avant lui, un « Mixeur » reçoit tout ce qui va
  à cette entrée : chaque partie, et chaque effet commun, y a son entrée à
  son nom et son niveau ; au-delà de 32, un second mixeur prend la suite
  devant le même vu-mètre. Les notes sont calées sur la double croche (ou
  sur une grille plus fine quand la piste a des triolets), les mesures
  pareilles réunies (`[…]!4`), et les changements de tempo écrits dans le
  programme d'un module « Tempo ». Les passages qui reviennent, dans une
  partie ou d'une partie à l'autre, sont écrits une fois dans un module
  « Phrases », à gauche des motifs, qui les appellent (`$Basse_1`) : deux
  passages sont les mêmes quand leurs mesures s'écrivent pareil, notes,
  durées et vélocités comprises ; un passage transposé n'est pas reconnu.
  L'import reprend aussi :
  - le chiffrage de mesure du fichier, qui devient celui du morceau ;
  - les changements d'instrument en cours de piste : un « Motif » et un
    « Instrument » par instrument joué ;
  - le volume et l'expression de chaque canal (contrôleurs 7 et 11), dans
    le « Niveau » de son instrument, et son panoramique (contrôleur 10),
    dans un module « Panoramique ». Quand ils bougent en cours de morceau,
    ils sont écrits sur les notes, en `:vol` et `:pan`, que les sorties du
    « Motif » portent au VCA et au « Panoramique » de la partie ;
  - le pitch bend, avec son étendue, en `:b` sur les notes ; une oscillation
    régulière devient un vibrato `:vib`. Un pitch bend qui ne bouge pas
    règle l'« Accord » de l'instrument ;
  - la molette de modulation (contrôleur 1) et la pression du canal, en
    `:vib` (un demi-ton à fond), avec la vitesse, la profondeur et le retard
    des contrôleurs 76 à 78 ;
  - les pédales : de maintien (contrôleur 64), les notes relâchées sous
    elle durent jusqu'à ce qu'elle remonte ; sostenuto (66), de même pour
    les seules notes enfoncées quand elle descend ; douce (67), les notes
    jouées sous elle perdent 30 % de leur vélocité ;
  - le portamento (contrôleurs 65, 5 et 84) : chaque note part de la
    hauteur de la précédente, en `:b`. Le format MIDI ne fixe pas la durée
    du glissement : Ear compte jusqu'à deux secondes, au carré du réglage ;
  - les envois vers la réverbération et le chorus (contrôleurs 91 et 93),
    tels qu'ils sont à la première note du canal : les canaux qui en ont
    alimentent une « Réverbération » et un « Chorus » communs ;
  - les marqueurs, qui deviennent les sections de la forme.
  Un motif tient au plus 256 mesures et 4 096 notes d'un trait : c'est un
  garde-fou contre un motif qui se déroulerait sans fin, pas une limite du
  morceau. Un morceau plus long ou plus dense est donc découpé en sections
  (`partie1`, `partie2`…), coupées là où le moins de notes sont tenues, et
  sa forme les enchaîne : il s'importe en entier, jusqu'à 1 024 mesures.
  Ne sont pas repris : les changements de chiffrage en cours de morceau, la
  pression de chaque touche, les autres contrôleurs (timbre, trémolo…), le choix de banque et les messages exclusifs, les paroles et
  la tonalité.
- Le menu « Fichier » gère le projet, c'est-à-dire le patch écrit dans un
  fichier : « Nouveau projet », « Ouvrir… » (⌘O), « Enregistrer » (⌘S, qui
  réécrit le fichier du projet) et « Enregistrer sous… » (⇧⌘S). Le nom du
  projet s'affiche dans la barre du haut et le titre de la fenêtre, suivi
  de « • » tant qu'il reste des modifications à enregistrer.
- **Liens de fichiers.** Un patch ne contient ni ses sons ni ses images : il
  retient où les trouver. Le menu « Lien » de la barre de titre d'un module
  choisit comment :
  - « Relatif au projet » : le chemin part du dossier du fichier du projet
    (`sounds/pluie.wav`, `../boucles/pluie.wav`). C'est d'office le cas d'un
    fichier choisi dans ce dossier, une fois le projet enregistré ;
  - « Absolu » : le chemin complet, d'office pour les autres fichiers ;
  - la **bibliothèque de sons**, rangée avec les presets (`Ear/Sons`, à côté
    de `Ear/Presets` et `Ear/Modules`) : « Garder dans la bibliothèque » y
    copie le son du module, et « Sons de la bibliothèque » en reprend un dans
    n'importe quel projet. Le patch l'écrit `sons:nom.wav`.

  Ce qui s'écrit hors du projet (presets, « Mes modules », groupes exportés,
  copier-coller) reçoit des chemins complets.
- **Version autonome.** « Fichier › Créer une version autonome… » demande un
  nom et une place, et crée un dossier à ce nom : le patch, ses sons (ceux de
  la bibliothèque compris) dans `sounds`, ses images dans `resources`, et des
  liens relatifs. Le dossier se déplace ou se copie d'un seul bloc. L'éditeur
  passe sur cette version ; le projet d'avant et ses fichiers ne changent
  pas. Les dossiers des enregistreurs qui en avaient un deviennent `sounds`.
  Un fichier introuvable garde son chemin complet, et il est signalé.
  « Enregistrer sous… » fait de même dès qu'un lien du patch est relatif, car
  il ne mènerait plus nulle part depuis une autre place.
- « Fichier › Créer une archive (.zip)… » met cette version autonome dans un
  seul fichier, à envoyer ou à ranger, sans toucher au projet ouvert.
- Les câbles s'éclairent selon le niveau du signal qu'ils portent, et le
  module « Oscilloscope » en montre la forme. Le module « Vu-mètre » en
  donne le niveau en décibels, avec la crête la plus forte : branchez-y la
  sortie à mesurer, ou intercalez-le dans une chaîne, il ne change rien au
  son.
- Deux modules de la famille **Annotations** n'agissent pas sur le son. Le
  module « Texte » porte un commentaire, dans un champ qu'on étire. Le module
  « Image » affiche un fichier PNG, JPEG ou BMP, qu'on étire à volonté par sa
  poignée sans le déformer. L'image reste derrière les câbles, les panneaux et
  les autres modules ; elle se saisit par sa barre de titre, et se comporte
  ailleurs comme le fond (déplacer la vue, zoomer, ajouter un module). Le
  projet retient le chemin du fichier, pas l'image elle-même (voir les
  liens de fichiers).
- Le bouton « 4/4 » de la barre de lecture règle le **chiffrage de
  mesure** : les chiffrages courants (2/4, 3/4, 6/8, 7/8…), ou un nombre de
  temps (1 à 32) et la valeur de chacun (ronde, blanche, noire, croche,
  double croche). Un cycle de motif, une mesure de piano roll, de boucle,
  de frise ou de programme (`@2m`) durent alors une mesure de ce
  chiffrage ; le tempo reste donné à la noire, et le métronome du bouton
  de lecture bat les temps du chiffrage. Le chiffrage est gardé avec le
  projet, et vaut pour tout le morceau.
- Un morceau a une **forme** : ses sections, dans l'ordre où elles se
  jouent, avec leur longueur en mesures. Elle s'écrit dans la frise
  (« ▤ Frise », en haut à droite) : `intro@4 A@8 A B@8 A!2 fin@2`.
  Une longueur donnée une fois vaut pour les autres passages de la section
  (4 mesures par défaut), et `!2` la joue deux fois de suite. Chaque module
  « Motif » ou « Percussions » dit alors ce qu'il joue dans chaque section :

  ```text
  c2 ~ c2 ~            // avant la première section : pour les autres
  A: c3 e3 g3 e3
  B, pont:             // un même texte pour deux sections
    <[f3 a3] [g3 b3]>
  fin: ~               // rien dans cette section
  ```

  À chaque passage d'une section, son texte repart du début et tourne
  jusqu'à la fin du passage. Réarranger le morceau, c'est réécrire la
  forme : aucun motif n'est à toucher. Un module sans ligne `nom:` ne suit
  pas la forme et tourne en boucle d'un bout à l'autre. Arrivée à la fin du
  morceau, la lecture s'arrête, ou reprend au début avec « ⟲ Boucle » et
  « Tout ». Un morceau tient au plus 1 024 mesures.
- Un morceau a une **tonalité** et, si on l'écrit, une **grille
  d'accords**. La tonalité se règle par le bouton « Do majeur » de la barre
  de lecture : les douze toniques, en majeur et en mineur. La grille
  s'écrit dans la frise, sous la forme, un accord par mesure :

  ```text
  A: C Am F G7         // un accord par mesure
  B: [F G] Em Am@2     // deux accords dans une mesure ; Am tient deux mesures
  ```

  Un accord s'écrit par son nom, à l'anglaise (`C`, `F#m7`, `Bb`, `C/E` avec
  sa basse) ou à la française (`Do`, `Fa#m7`, `Sib`), ou par son degré dans
  la tonalité (`I`, `vi`, `IV`, `V7`, `bVII` ; en minuscules, l'accord est
  mineur). `C _` ou `C@2` le tient deux mesures, `C!4` l'écrit quatre fois,
  `~` laisse la mesure sans accord, et `| F G | C |` vaut `[F G] C`. Une
  ligne `A:` ouvre la grille de la section A, qui tourne jusqu'à la fin de
  la section ; sans forme, la grille tourne en boucle. Les accords se lisent
  dans la frise, sous les sections.

  Un « Motif » écrit alors en degrés plutôt qu'en notes :

  ```text
  I III V III          // la tonique, la tierce et la quinte de la tonalité
  °1 °3 °5 °3          // les mêmes degrés de l'accord du moment
  °:d0.9               // l'accord entier
  ```

  `I` à `VII` sont les notes de la gamme de la tonalité (`bVII`, `#IV` pour
  les altérer, `V-12` une octave plus bas). `°1`, `°3`, `°5`, `°7`… sont
  celles de l'accord que la grille donne à cet endroit, comptées depuis sa
  fondamentale, et `°` seul joue l'accord entier ; là où la grille ne dit
  rien, c'est l'accord de la tonalité. Une basse en `°1`, un arpège en
  `°1 °3 °5 °8` suivent ainsi la grille sans qu'on les réécrive, et changer
  un accord change tout ce qui le joue. Changer la tonalité transpose ce
  qui est écrit en degrés, dans la grille comme dans les motifs ; les notes
  et les accords écrits par leur nom (`c3`, `Am`) ne bougent pas. Un module
  « À la demande » lit la grille depuis le début de son texte, et non
  depuis l'endroit où son départ est donné.
- Le bouton **« Proposer »** des modules « Motif » et « Percussions » tire
  un texte tout écrit : une basse, des accords, un arpège ou une mélodie
  pour un motif, un rythme de batterie pour des percussions. Quatre
  potentiomètres le règlent : « Densité » (peu de notes, ou beaucoup),
  « Ambitus » (des notes resserrées ou étalées ; pour la batterie,
  « Instruments » : de la grosse caisse seule à la batterie entière),
  « Mouvement » (notes tenues et voisines, ou détachées et qui sautent) et
  « Surprise » (contretemps, notes inattendues, mesures qui diffèrent). Le
  panneau montre les notes et le texte ; « Autre tirage » en tire un autre
  avec les mêmes réglages, et « ◀ » revient au précédent. Dans
  l'application, « ▶ Écouter » fait entendre la proposition seule, en
  boucle, sans rien changer au morceau : par l'instrument de General MIDI
  branché sur le module ou, à défaut, une basse ou un piano. « Garder »
  l'écrit dans le module, à la place du texte de la section choisie (celle
  où se trouvait le curseur). Rien n'est caché : c'est un texte ordinaire,
  qui se retouche à la main, et « Annuler » rend l'ancien. La basse, les
  accords et l'arpège sont écrits en degrés de l'accord (`°1`, `°`) et
  suivent donc la grille ; la mélodie est écrite dans la tonalité, sur les
  accords de sa section.
- Le bouton **« Varier »** des modules « Motif », « Percussions » et
  « Phrases » tire une autre version d'un texte déjà écrit : une section
  d'un motif (ou tout son texte), ou la phrase où se trouve le curseur.
  Trois potentiomètres la dosent : « Ornements » (notes de passage,
  broderies, notes redites ; pour des percussions, coups doublés et notes
  fantômes), « Rythme » (notes déplacées, tenues, pointées, ou remplacées
  par un silence) et « Notes » (des hauteurs retirées de proche en proche,
  à la manière des motifs du morceau : chaque note est tirée d'après celle
  qui la précède, selon les enchaînements que le morceau emploie le plus ;
  la première note reste, et des percussions n'ont pas ce réglage). Seuls
  les pas touchés changent : le reste du texte, sa mise en page, ses
  commentaires et sa façon d'écrire les notes (par leur nom, en degrés de
  la tonalité ou de l'accord) restent ceux de l'auteur. « Autre tirage » en
  tire une autre, « ▶ Écouter » la fait entendre seule, et « Origine »
  montre et fait entendre le texte de départ, pour comparer.
  « Remplacer » écrit la variation à la place du texte ; « À la suite »
  garde les deux, qui jouent à tour de rôle (`<[texte] [variation]>`) ;
  dans un module « Phrases », « Nouvelle phrase » l'écrit sous un nom
  voisin (`theme2`), que les motifs appellent comme les autres.
- Le bouton **« Composer »** de la frise, à droite de la forme, écrit d'un
  coup les pistes d'un morceau entier, d'après sa forme, sa grille et un
  style : « Ballade », « Pop », « Rock », « Funk », « Électro » ou
  « Ambiance ». Un style est un ensemble (batterie, basse, accords, arpège,
  mélodie, chacun avec son instrument) et une façon de jouer. Les sections
  ne jouent pas toutes la même chose : l'introduction et la fin se passent
  de batterie et de mélodie, le refrain est plus fourni que le couplet, le
  pont allégé. Le rôle d'une section se lit dans son nom : `intro`,
  `couplet` ou `A`, `refrain` ou `B`, `pont` ou `C`, `fin` ; des noms qui
  ne disent rien sont tour à tour couplet et refrain. Un morceau sans forme
  reçoit celle du style (`intro@4 couplet@8 refrain@8 …`) ; un morceau sans
  grille, une grille écrite en degrés (`couplet: I V vi IV`), qui suit sa
  tonalité, majeure ou mineure. « Pistes » choisit celles à écrire (on
  décoche la mélodie pour garder la sienne), « Densité » et « Surprise »
  dosent l'ensemble, « Autre tirage » tire d'autres pistes. L'aperçu montre
  une ligne par piste et, sous chaque passage de la forme, si elle y joue ;
  son texte se lit sous la souris. Dans l'application, « ▶ Écouter » fait
  entendre le tout à part, du début à la fin, sans rien changer au
  morceau. « Garder » ajoute les pistes sous les modules du patch : un
  « Motif » et son « Instrument » par piste, des « Percussions » pour la
  batterie, un « Mixeur » où chacune a son entrée et un « Vu-mètre », vers
  la sortie du patch. Ce sont des modules et des textes ordinaires : chaque
  piste se retouche à la main, se remplace section par section avec
  « Proposer » ou se varie ; « Annuler » retire le tout. La basse, les
  accords et l'arpège, écrits en degrés de l'accord, suivent la grille
  quand on la corrige ensuite.
- Le module **« Phrases »** garde les suites de notes qui reviennent à
  plusieurs endroits : on les écrit une fois, et les motifs les appellent
  par leur nom. Chaque ligne `nom:` ouvre une phrase, écrite comme un motif
  (ou comme un rythme, pour des percussions) :

  ```text
  theme:
    <[c4 e4 g4 c5] [b3 d4 g4 b4]>
  basse: c2 ~ g2 ~
  ```

  Dans un « Motif » ou des « Percussions », `$theme` joue la phrase comme
  un groupe écrit à cet endroit : seule, elle garde sa longueur (deux
  mesures ici) ; `$theme+12` la transpose de douze demi-tons vers le haut,
  `$theme-5` de cinq vers le bas, et `$theme*2`, `$theme:v0.5` ou
  `[$theme, $basse]` valent comme pour tout groupe. Dans une alternance,
  une phrase tient toutes ses mesures : `<$couplet $refrain $couplet>` les
  enchaîne, et `$couplet!2` la joue deux fois. Une phrase peut en
  appeler une autre. Corriger une phrase la corrige partout où elle est
  appelée. Le module n'a pas de câble ; ses phrases valent pour tout le
  morceau, groupes compris, et l'on peut en poser plusieurs. Un motif qui
  appelle une phrase absente le signale et la joue muette. Sous le texte,
  le module dessine la phrase où se trouve le curseur, ou celle dont on
  clique le nom : ses notes sur une grille, sa longueur en mesures et
  l'étendue de ses notes, les phrases qu'elle appelle comprises. Cet aperçu
  ne se modifie pas. Dans l'application, **▶** joue cette phrase seule, sans
  lancer la lecture ni toucher au reste du patch, et **■** l'arrête ;
  « En boucle », choisi d'office, la fait reprendre sans fin ; « Une fois »,
  elle joue une fois. Le menu d'à côté choisit ce qui la joue : un instrument de
  General MIDI, ou une boîte à rythmes du module « Percussions » (808, 909).
  Une phrase écrite en `bd sd` est toujours jouée par une boîte à rythmes ;
  une phrase en notes qu'une « Batterie MIDI » joue dans le morceau garde sa
  batterie, et une boîte à rythmes joue des notes par la batterie de General
  MIDI qui lui ressemble. L'écoute suit le tempo et la mesure du morceau. Le
  plugin ne l'a pas encore.
- Un « Motif », des « Percussions », un « Piano roll » ou un « Séquenceur »
  peuvent **attendre leur départ**, comme un musicien attend le geste du
  chef. En tête du module, un sélecteur empilé choisit « À la demande » ou
  « En boucle ». À la demande, le module ne joue plus de lui-même : un départ
  le lance au début de la mesure suivante (ou à une division plus fine, selon
  « Granularité ») ; il joue une fois (son texte, sa boucle, ses pas), et ne
  reprend que si le départ est encore donné à sa fin. Un motif écrit par
  sections joue le texte de la section où le départ est donné.

  Le gros bouton dit où le module en est, sans un mot : contour seul, il
  attend ; il clignote en comptant les temps jusqu'au départ, plus vite sur
  le dernier ; plein, il joue et la barre se remplit ; noir, il finit puis se
  tait. « En boucle » et « Une fois » n'ont pas de bouton : leur logo en tient
  la place, sans se cliquer, et le sélecteur ne bouge pas. Le départ se donne de deux façons, qui s'ajoutent :
  - par ce bouton : un clic le donne, un second le retire (avant le départ,
    il est annulé) ; sa prise, à gauche, reçoit un câble (une touche de
    clavier, une courbe, un autre motif), une macro, ou la commande à
    distance (`set_param`, réglage `start`) ;
  - d'avance, mesure par mesure : dans la frise, un clic sur la piste pose ou
    retire un départ et un glisser le tient sur plusieurs mesures. En
    script : `cues="1 5-12"`.

  La frise ne dessine les notes d'un tel module que là où il joue, et
  souligne les mesures où son départ est donné. Dans ses pistes, le clic
  pose les départs : la lecture se place alors par la règle des mesures.
- La **frise** (« ▤ Frise », en haut à droite) montre le morceau dans le
  temps : en haut ses sections, puis une ligne par « Motif »,
  « Percussions », « Piano roll » ou « Séquenceur » (ceux des groupes
  compris), avec ses notes là où elles jouent. Un clic dans la frise place
  la lecture, qui repartira de là ; un clic sur une section la joue en
  boucle, un second clic la libère. « M » coupe une piste, « S » la laisse
  seule. Un double-clic sur le nom d'une piste montre son module sur le
  plan de travail, en ouvrant son groupe s'il le faut ; glisser ce nom
  déplace la piste parmi les autres, et l'ordre est gardé avec le projet.
  Un clic droit sur une piste, « Grouper », la met dans un **groupe de
  pistes** dont l'en-tête se place au-dessus d'elle ; glisser le nom d'une
  autre piste sur le groupe l'y ajoute, le glisser ailleurs l'en sort (un
  groupe ne contient pas d'autre groupe). Un double-clic sur le nom du
  groupe le renomme, un clic droit le renomme ou le défait. Une piste
  groupée attend son départ : les départs posés dans les mesures du groupe
  lancent toutes ses pistes, en plus des leurs, et « M » et « S » de
  l'en-tête coupent ou isolent le groupe entier.
  « − » et « + », ou Ctrl + molette (⌘ + molette) sur la frise, la
  réduisent ou la grossissent ; pendant la lecture, elle défile pour garder
  la position de lecture à l'écran. La frise s'affiche d'elle-même dès que
  le morceau a une forme. Le preset fourni « Morceau » en donne un exemple
  entier : une forme de sept passages, une basse, des accords, une mélodie
  et une batterie écrits par sections, un tempo et un mixage.
- Application autonome : le module « Sortie » choisit la sortie audio, le
  module « Clavier » le clavier MIDI écouté (tous, par défaut). Le bouton
  « ▶ Lecture » (ou Espace) lance séquenceurs et piano rolls au tempo réglé ;
  en lecture, il s'allume à chaque temps (métronome), plus fort au premier
  de la mesure. Le haut-parleur, près du tempo, fait entendre ce métronome,
  en lecture comme à l'arrêt ; la lecture part alors au début d'une mesure du
  métronome, après un compte à rebours d'au moins cinq temps, affiché au
  milieu de la fenêtre (Espace ou le même bouton l'annulent). Son coupé, elle
  part aussitôt. « ⟲ Boucle », à côté du tempo, rejoue en boucle les mesures
  choisies (de la mesure 5 à la mesure 8, par exemple) : la lecture part du
  début de la boucle. Avec « Tout », à sa droite, c'est le morceau entier
  qui est rejoué, sans tenir compte de ces mesures. Sans « ⟲ Boucle », le
  morceau est joué une fois, puis la lecture s'arrête ; sans forme, il dure
  ce qu'il faut à sa plus longue source de notes pour jouer une fois. Le
  tempo et la boucle sont gardés avec le projet. Un clavier
  MIDI branché en cours de route est trouvé tout seul ; le bouton « ↻ »
  relance la recherche et reconnecte les claviers.
  Le patch est gardé d'un lancement à l'autre, avec le projet ouvert.
- Le module « Clavier » note ce qui y est joué : « ● Enregistrer » (la prise
  commence avec la lecture), « ■ Arrêter », puis « Copier » met le motif
  joué, calé sur la double croche, dans le presse-papier, et « Créer un
  Motif » ajoute un module « Motif » qui le rejoue, branché à la place du
  clavier.
- Le module « Entrée MIDI » reçoit un clavier MIDI en entier : notes et leur
  force, pédale de maintien, molettes de hauteur et de modulation. Un
  instrument choisi sur le clavier l'est aussi dans les modules
  « Instrument » branchés sur lui. Le module « Sortie MIDI » fait jouer les
  sons d'un appareil MIDI : il choisit son instrument, parmi les 128 de
  General MIDI, et lui envoie les notes d'un motif, d'un séquenceur ou d'un
  clavier. « Octave » décale ces notes pour l'appareil seul. S'il reste
  muet ou joue un autre son que prévu, essayez un autre « Canal ». Si un
  clavier joue alors chaque note en double, coupez son
  « Local Control ». Application autonome seulement, pour la sortie.
- Le module « Enregistreur » écrit en WAV stéréo ce qui lui arrive :
  « ● Enregistrer » capte en direct, clavier compris. « Rendre hors
  ligne » fabrique le fichier par le calcul, en quelques secondes et sans
  rien faire entendre : le morceau entier, du début à la fin, puis ce qu'il
  faut aux dernières notes pour s'éteindre (sans forme ni source de notes,
  la « Durée » réglée) ; le clavier n'y est pas. Les fichiers vont dans
  Musique/Ear, ou dans le dossier choisi, sous le « Nom » donné :
  `nom.wav`, puis `nom 2.wav` s'il existe déjà. En script : `file="nom"`.
- « Fichier › Exporter en WAV… » écrit dans un fichier WAV stéréo ce qui
  arrive aux modules « Sortie », d'un bout à l'autre du morceau, puis ce
  qu'il faut aux dernières notes pour s'éteindre : c'est le rendu hors
  ligne de l'enregistreur, sans module à poser. « Exporter en MP3… » et
  « Exporter en Ogg Vorbis… » écrivent le même morceau dans un fichier
  compressé, bien plus léger (MP3 à 256 kbit/s, Ogg Vorbis de qualité
  équivalente). « Exporter en 5.1… » fait de même que le WAV, sur six
  canaux, pour la « Sortie 5.1 ». Sans forme ni source de
  notes, l'export dure trente secondes. Application autonome seulement.
- La **Box** (« ▦ Box », à côté de « ▤ Frise ») occupe la moitié droite du
  plan de travail, et s'élargit en tirant son bord. Elle montre un bouton
  carré par groupe de pistes et par piste sans groupe, à la manière d'une
  grille de lancement. Un clic allume le bouton : ses pistes partent au
  début de la prochaine mesure et reprennent tant qu'il est allumé ; un clic
  sur un bouton allumé les arrête au début de la prochaine mesure. Une piste
  lancée ou arrêtée ainsi passe « À la demande ». Les boutons se rangent en les glissant, et leur ordre est gardé
  avec le projet. Le preset fourni « Ambiant » en donne un exemple : six
  boutons, dont deux groupes, sur quatre mesures qui tournent. Application
  autonome seulement.
- Le module « Bande son » joue un fichier son (WAV, MP3, Ogg Vorbis, FLAC)
  calé sur le morceau : une ambiance, une voix, une prise. « Choisir… »
  ouvre le sélecteur de fichiers. « Début » dit où le son commence dans le
  fichier, en secondes ; négatif, c'est un silence laissé avant lui, d'une
  mesure au plus. « Durée » dit ce qui en est joué : d'office, tout le
  fichier. « Fondu ↗ » et « Fondu ↘ » adoucissent son entrée et sa sortie,
  En tête du module, « Une fois » suit le morceau, « En boucle » reprend à
  la fin. Le son garde sa vitesse quel que
  soit le tempo. Dans l'application, **▶** écoute la bande seule, et
  « ✏ Éditer… » ouvre sa fenêtre : la bande y défile sous une tête de
  lecture fixe, au milieu ; ▶ / ⏸ la joue, on la glisse à la souris en
  l'entendant, on la grossit à la molette ou avec − et +. « Placer le
  début » et « Placer la fin » retiennent l'endroit sous la tête de
  lecture, les deux fondus se règlent à côté, et « Écouter le résultat »
  joue ce que le morceau jouera. « À la demande », la bande se lance comme
  un motif : gros bouton, prise « Départ » et frise ;
  elle joue une fois par départ et compte pour des mesures entières. Dans
  la frise, sa piste montre son volume (le son, et la courbe que dessinent
  le niveau et les fondus) plutôt que des notes. En script :
  `soundtrack(sample="/chemin/son.mp3", offset=-2, length=12.5, fade_in=1)`.
  Un fichier de plus de trente minutes est coupé.
- « Fichier › Nouveau projet » ouvre un projet vide et propose de partir
  d'un preset. « Défaut » est l'ancienne scène de départ, menée jusqu'à une
  sortie stéréo : clavier, oscillateur, filtre et enveloppe, puis un
  panoramique et, de chaque côté, un VCA, un mixeur et un vu-mètre.
  L'application s'ouvre de la même façon quand elle n'a pas de session à
  reprendre.
- Le menu « Presets » propose des presets fournis ; les vôtres sont des
  fichiers `.ear` rangés dans le dossier de données de l'utilisateur
  (`Ear/Presets`).
- Un projet ou un preset est un fichier `.ear`, un groupe exporté un
  fichier `.eargroup` ; ce sont des fichiers JSON. Les anciens `.json`
  s'ouvrent toujours, et un preset d'avant passe en `.ear` quand on
  l'enregistre de nouveau.

## Mode script

Le bouton « Script » affiche le patch sous forme de texte. On peut le lire,
le modifier, ou en écrire un autre, puis « Appliquer » :

```text
clavier = keyboard(voices=4)
osc = oscillator(waveform="Scie", tune=-12)
filtre = filter(cutoff=800, resonance=0.5)
env = envelope()
ampli = vca()
sortie = output(volume=0.3)

clavier.pitch -> osc.pitch
clavier.gate -> env          # port implicite : l'enveloppe n'a qu'une entrée
osc -> filtre.in
filtre -> ampli.in
env -> ampli.cv
ampli -> sortie
macro 1 = filtre.cutoff
```

- Un module s'écrit `nom = type(réglage=valeur, …)`. Les réglages omis
  gardent leur valeur par défaut ; une position `@ x, y` est facultative.
- Un câble s'écrit `source.sortie -> cible.entrée`. Le port peut être omis
  quand le module n'en a qu'un, ou une paire gauche / droite (c'est alors la
  gauche). La prise d'un réglage s'écrit `cible.param.réglage`, par exemple
  `lfo -> filtre.param.resonance`.
- Un groupe s'écrit `nom = sub_patch "Titre" { … }`. À l'intérieur,
  `expose in1 = module.port` montre une prise sur le groupe sous le nom
  `in1` ; dehors, on la câble comme `nom.in1`.
- Le programme d'un module « Tempo » s'écrit entre guillemets :
  `tempo(program="60@20s 120@10s >40@5s")` ; `\n` y passe à la ligne.
- Une macro s'écrit `macro 1 = module.réglage`, toujours au niveau principal ;
  pour un module rangé dans un sous-patch, `macro 1 = groupe.module.réglage`.
- Les erreurs sont signalées avec leur numéro de ligne, et un script fautif
  ne modifie pas le patch.

Les types de module sont ceux du format de fichier : `keyboard`,
`midi_input`, `midi_output`,
`sequencer`, `piano_roll`, `oscillator`, `wavetable`, `noise`, `sampler`,
`filter`, `envelope`, `lfo`, `vca`, `mixer`, `pan`, `surround_pan`, `math`,
`distortion`, `compressor`, `chorus`, `phaser`, `delay`, `reverb`, `scope`,
`recorder`, `surround_recorder`, `output`, `surround_output`, `text`, `image`.
Un commentaire s'écrit `text(text="…")`, une image
`image(image="/chemin.png", width=640, height=360)`. Le périphérique d'une sortie, d'un clavier ou d'un module MIDI s'écrit
`device="Nom"`, le dossier d'un enregistreur `folder="/chemin"`.

## Développement

Le projet est un workspace Cargo (`crates/`). Les vérifications lancées par la
CI se reproduisent en local :

```sh
cargo fmt --all --check
cargo build --workspace --all-targets
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

Pour assembler les plugins CLAP et VST3 dans `target/bundled/` :

```sh
cargo xtask bundle ear-plugin --release
```

Pour lancer l'application autonome :

```sh
cargo run --release -p ear-app
```

La sortie audio et le clavier MIDI se choisissent dans les modules
« Sortie » et « Clavier ».

### Serveur MCP

`ear-mcp` permet à un assistant (Claude, par exemple) de piloter
l'application ouverte : lire et remplacer le patch (au format script),
régler un module ou écrire un Motif (jusque dans les groupes de modules), lancer la lecture, régler le tempo, la
boucle, la tonalité et la grille d'accords, grouper des pistes, poser leurs départs, allumer ou éteindre les
boutons de la Box, exporter le morceau (WAV, MP3, Ogg Vorbis, 5.1), et
lire la documentation des modules. Un patch remplacé par script garde ses
groupes de pistes et sa Box. Il passe par une connexion
locale qu'ouvre Ear (`ear.sock`, dans le dossier de données d'Ear, réservée
à l'utilisateur) : Ear doit être lancé. Ses modifications s'annulent dans
Ear.

L'outil `ear_generate` donne à l'assistant ce que font les boutons
« Proposer », « Varier » et « Composer » : une basse, des accords, un
arpège, une mélodie ou une batterie pour une section du morceau, une
variation d'un texte déjà écrit (à sa place, à sa suite, ou sous un autre
nom de section ou de phrase), ou les pistes d'un morceau entier dans un
style. Il renvoie le texte tiré, que l'assistant lit, retouche ou écrit
lui-même ; il ne l'écrit dans le morceau que si on le lui demande
(`apply`). Une graine (`seed`) redonne le même tirage. La forme, la
tonalité et la grille du morceau se lisent par `ear_status`.

```sh
cargo build --release -p ear-mcp
claude mcp add ear -- "$PWD/target/release/ear-mcp"
```

### Stream Deck

`streamdeck/fr.elpideo.ear.sdPlugin` est un plugin pour l'application
Stream Deck d'Elgato (macOS) : le Stream Deck devient la Box d'Ear, avec
les commandes de lecture. Ses actions sont dans la catégorie « Ear » :

- « Bouton de la Box » montre un bouton de la Box : plein quand il est
  allumé, cerné sinon, de la couleur que ses pistes ont dans la frise. Un
  appui le lance à la prochaine mesure, un autre l'arrête. Rien à
  régler : les touches qui portent cette action se remplissent dans l'ordre
  de la Box, de gauche à droite puis de haut en bas, et suivent ce qui
  change dans Ear (boutons rangés, renommés, pistes ajoutées).
- « Lecture / Arrêt » lance ou arrête la lecture ; en lecture, la touche
  montre la mesure et le temps joués, et s'allume au premier temps.
- « Arrêt » arrête la lecture.

Il passe par la même connexion locale que le serveur MCP (`ear.sock`) : Ear
doit être lancé ; sinon les touches affichent « Ear fermé », et le
retrouvent seules à son ouverture. Pour l'installer, le lier dans le
dossier des plugins, puis relancer l'application Stream Deck :

```sh
ln -s "$PWD/streamdeck/fr.elpideo.ear.sdPlugin" "$HOME/Library/Application Support/com.elgato.StreamDeck/Plugins/"
```

Il n'a ni dépendance ni étape de construction ; ses tests :
`node --test streamdeck/test/`.

## Licence

Ear est distribué sous licence [GPLv3 ou ultérieure](LICENSE).

Les sons des modules « Instrument » et « Batterie MIDI » viennent de la banque MuseScore_General, de
S. Christian Collins, d'après FluidR3 de Frank Wen et FluidR3Mono de Michael
Cowgill, sous [licence MIT](crates/ear-bank/data/MuseScore_General_License.md).
