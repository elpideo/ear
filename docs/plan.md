# Ear : plan de développement

Voir [decisions.md](decisions.md) pour le contexte et les choix de départ.

## Architecture cible

```
ear/
├── crates/
│   ├── ear-patch/    # Description du graphe : nœuds, ports, câbles, paramètres (serde)
│   ├── ear-engine/   # Compilation du patch en graphe exécutable, DSP, temps réel
│   ├── ear-ui/       # Éditeur de nœuds (egui + egui-snarl)
│   ├── ear-host/     # Liaison éditeur ↔ moteur, écriture des enregistrements
│   ├── ear-plugin/   # Enveloppe nih-plug : CLAP, VST3
│   └── ear-app/      # Application autonome « ear » : eframe, cpal, midir
└── docs/
```

Flux de données :

1. L'interface modifie un `Patch` (`ear-patch`).
2. Le `Patch` est compilé hors du thread audio en un graphe exécutable
   (ordre topologique, tampons pré-alloués).
3. Le graphe compilé est transmis au thread audio par un canal sans verrou ;
   l'ancien est libéré hors du thread audio.
4. Les changements de paramètres passent par des messages, sans recompilation.

Règle absolue dans le thread audio : ni allocation, ni verrou, ni E/S.

## Jalon 1 : prototype jouable dans un DAW

Objectif : valider le moteur, le remplacement du graphe à chaud et la
sensation de l'éditeur avant d'investir dans le reste.

### Étape 0 : socle du projet

- [x] Workspace Cargo avec les quatre crates
- [x] CI (build, `cargo test`, `clippy`, `rustfmt`) sur Linux, macOS, Windows
- [x] Choix de la licence : GPLv3 (voir « Points à trancher »)

### Étape 1 : modèle de patch (`ear-patch`)

- [x] Types `Patch`, `Node`, `Port`, `Cable`, `Param` avec identifiants stables
- [x] Validation : types de ports compatibles, absence de cycle sans retard
- [x] Sérialisation et désérialisation, avec un numéro de version du format
- [x] Tests unitaires de validation et d'aller-retour de sérialisation

### Étape 2 : moteur audio (`ear-engine`)

- [x] Compilation `Patch` → graphe exécutable
- [x] Six modules : oscillateur, filtre, enveloppe ADSR, LFO, VCA, sortie
- [x] Remplacement du graphe à chaud, sans clic audible
- [x] Rendu hors ligne vers un fichier WAV pour les tests
- [x] Tests : rendu déterministe d'un patch de référence, absence
      d'allocation dans le thread audio

### Étape 3 : enveloppe plugin (`ear-plugin`)

- [x] Plugin `nih-plug` exporté en CLAP, VST3 et autonome
- [x] Entrée MIDI (note on/off) vers les enveloppes et oscillateurs, par un
      module « Clavier » câblé dans le graphe
- [x] État du plugin = patch sérialisé (sauvegardé avec le projet du DAW)
- [ ] Vérifié dans au moins deux DAW (par exemple Reaper et Bitwig) : reste à
      faire à la main, aucun hôte CLAP ou VST3 n'était disponible lors du
      développement

### Étape 4 : éditeur de nœuds (`ear-ui`)

- [x] Ajout, suppression et déplacement de modules
- [x] Câblage à la souris, avec refus des connexions invalides
- [x] Potentiomètres sur chaque module, liés aux paramètres
- [x] Annuler / refaire (historique de patchs ou de commandes)
- [x] Sauvegarde et chargement de presets

**Critère de fin du jalon 1** : dans un DAW, un musicien crée un son simple
(oscillateur → filtre → VCA piloté par une enveloppe), le joue au clavier MIDI,
modifie le câblage pendant la lecture sans coupure, et retrouve son patch en
rouvrant le projet.

État : les étapes 0 à 4 sont codées et couvertes par des tests automatiques
(moteur, remplacement à chaud, persistance, logique de l'éditeur). Le critère
ci-dessus reste à valider à la main dans un DAW, de même que l'ergonomie de
l'éditeur à l'écran.

## Jalon 2 : instrument utilisable

- [x] Polyphonie (allocation de voix, mode mono / legato)
- [x] Modules supplémentaires : bruit, échantillonneur, délai, réverbe,
  distorsion, mixeur, utilitaires mathématiques
- [x] Séquenceur à pas sous forme de nœud, synchronisé sur le tempo du DAW
- [x] Macros : exposer quelques paramètres au DAW pour l'automation
- [x] Bibliothèque de presets fournie

## Jalon 3 : finition et ouverture

- [x] Piano roll intégré (module monophonique, boucle de 1 à 4 mesures)
- [x] Sous-patchs (un groupe de nœuds devient un module réutilisable)
- [x] Visualisation sur les câbles (niveau) et module « Oscilloscope »
- [x] Évaluation de `Vizia` ou d'un rendu sur mesure pour un look « instrument » :
  voir [evaluation-interface.md](evaluation-interface.md)
- [x] Mode script pour utilisateurs avancés, qui produit le même `Patch`

État des jalons 2 et 3 : tout est codé et couvert par des tests automatiques,
mais rien n'a encore été essayé à la main dans un DAW ni à l'écran. Restent
à vérifier ainsi : l'automation des macros par l'hôte, la synchronisation du
séquenceur et du piano roll sur le tempo, et l'ergonomie des nouveaux
modules dans l'éditeur.

## Jalon 4 : consolidation, stéréo, palette sonore

Contenu choisi une fois le jalon 3 terminé : lever les limites connues des
jalons précédents, passer en stéréo et élargir la palette sonore.

### Consolidation

- [x] Accords dans le piano roll (une à huit voix) et le séquenceur (un
  accord par pas)
- [x] Bouton « Couper les notes », pour une note restée bloquée
- [x] Boîte de dialogue pour choisir le fichier d'un échantillonneur
- [x] Macros sur les réglages situés dans un sous-patch
- [x] Touches du clavier à l'écran allumées par le clavier MIDI

### Stéréo

- [x] Moteur à deux canaux : la sortie générale a une entrée gauche et une
  entrée droite (voir « Stéréo » dans [decisions.md](decisions.md))
- [x] Module « Panoramique », réverbe et chorus stéréo
- [x] Son 5.1 : modules « Panoramique 5.1 » et « Sortie 5.1 », réduits en
  stéréo sur une sortie à deux canaux, et « Enregistreur 5.1 » (WAV à six
  canaux). Jamais essayé sur une vraie installation 5.1

### Nouveaux modules

- [x] Chorus, phaser, compresseur
- [x] Oscillateur à table d'ondes
- [x] Modulation de fréquence : entrée « FM » de l'oscillateur

État du jalon 4 : tout est codé et couvert par des tests automatiques. Comme
pour les jalons 2 et 3, rien n'a été essayé à la main dans un DAW ni à
l'écran ; la boîte de dialogue de choix d'un fichier, en particulier, n'a
pu être ouverte par aucun test.

Limites connues :

- un réglage tourné dans un sous-patch recompile le graphe, au lieu d'un
  simple message de paramètre ;
- regrouper des modules libère les macros qui les pilotaient ;
- le délai reste mono.

## Jalon 5 : l'application autonome

L'usage principal devient la version autonome (voir la révision du jalon 5
dans [decisions.md](decisions.md), « Plugin plutôt qu'application
autonome »).

### Sorties définies par des nœuds

- [x] Application autonome `ear` à part entière, à la place de celle de
  nih-plug : fenêtre redimensionnable, lecture et tempo, session gardée
  d'un lancement à l'autre
- [x] Module « Tempo » : tempo du patch, modulable, repris par la barre du
  haut ; sorties « Temps » et « Mesure »
- [x] Programme de tempo, écrit en texte à la manière de Strudel (valeurs,
  durées en secondes, temps ou mesures, rampes, groupes répétés), joué dès
  la lecture, en boucle ou non ; segment joué allumé dans le texte
- [x] Horloges multiples : chaque module « Tempo » autre que le premier est
  une horloge à part ; sa sortie « Position » cadence séquenceurs et piano
  rolls par leur entrée « Horloge »
- [x] Module « Courbe » : valeurs dans le temps écrites dans le langage des
  programmes, lancées par la lecture ou un déclencheur ; sur la prise d'un
  réglage, elle en donne la valeur dans son unité
- [x] Module « Motif » : séquenceur écrit dans la mini-notation de Strudel
  (suites, groupes, alternances, accords, `*`, `/`, `!`, `@`, `_`, rythmes
  euclidiens), voix selon les accords, notes jouées allumées dans le texte
- [x] Motif : hasard (`?`, `?0.3`, `|`) tiré d'une graine réglable et
  répété tous les 16 cycles, polymétrie (`{ }`, `%n`), poids dans `< >`
- [x] Motif : vélocité (`:v`, sortie « Vélocité ») et durée par note (`:d`) ;
  entrée « Vélocité » de l'enveloppe, qui règle la hauteur du pic
- [x] Motif : trois réglages libres par note (`:x`, `:y`, `:z`, de -1 à 1) avec
  leurs sorties « X », « Y » et « Z »
- [x] Modules « Harmoniques » (oscillateur additif à six niveaux) et « Bruit
  filtré » (deux bandes de bruit blanc autour de la note, réglées par leur
  écart en pourcentage et leur niveau)
- [x] Module « Percussions » : quatorze percussions de synthèse (808 ou 909)
  jouées par la mini-notation de Strudel (`bd sd, hh*8`), rythmes tout prêts
- [x] Module « Instrument » : les 128 instruments de General MIDI, joués par
  une banque d'échantillons intégrée (MuseScore_General, crate `ear-bank`)
- [x] Module « Batterie MIDI » : les 47 percussions de General MIDI, choisies
  par la hauteur reçue, en sept batteries de la même banque
- [x] Vélocité du clavier MIDI, du Clavier (hauteur du clic sur la touche), du
  Séquenceur (réglage et accents) et du Piano roll (⌥ + glisser une note) :
  sortie « Vélocité » sur les trois modules
- [x] Tempo et boucle de lecture en mesures (barre du haut), gardés avec le
  projet
- [x] Métronome : le bouton de lecture s'allume à chaque temps
- [x] Claviers MIDI branchés en cours de route trouvés (boucle d'événements
  CoreMIDI sur un fil à part) ; bouton « ↻ » pour les rechercher
- [x] Prise au clavier : enregistrée pendant la lecture, copiée en texte de
  Motif ou transformée en module « Motif »
- [x] Serveur MCP `ear-mcp` : pilotage de l'application ouverte par une
  connexion locale
- [x] Motif et Percussions : réglage « Humain » (petits écarts de temps et de
  vélocité, reproductibles)
- [x] Import d'un fichier MIDI en Motifs (une piste par motif), et de ses
  changements de tempo en programme du module Tempo
- [x] Import MIDI : chiffrage, changements d'instrument en cours de piste,
  volume, expression et panoramique des canaux, pitch bend, pédale de
  maintien, envoi de réverbération, marqueurs en sections ; un morceau trop
  long pour un motif est découpé en sections au lieu d'être coupé
- [x] Import MIDI : un VCA par partie, à son nom, après l'instrument et
  avant le panoramique, la réverbération et la sortie ; un vu-mètre devant
  chaque entrée câblée de la sortie
- [x] Module « Phrases » : des suites de notes nommées, écrites une fois,
  que les motifs et les percussions appellent (`$theme`, `$theme+12`)
- [x] Phrases : aperçu de la phrase dans son module (grille de ses notes,
  longueur, étendue), en lecture seule
- [x] Phrases : dans une alternance, une phrase tient toutes ses mesures
  (`<$couplet $refrain>`)
- [x] Phrases : écoute d'une phrase seule depuis son module (▶, en boucle ou
  une fois, et le choix de l'instrument ou d'une boîte à rythmes), jouée par
  un second moteur dans l'application
- [ ] Phrases : écoute d'une phrase seule dans le plugin
- [x] Import MIDI : les passages qui reviennent deviennent des phrases,
  écrites une fois et appelées par les motifs
- [ ] Import MIDI : reconnaître un passage transposé ou joué à une autre
  vélocité (`$theme+12`, `$theme:v0.6`)
- [ ] Segment joué allumé dans le texte des courbes et des horloges autres
  que le tempo du patch
- [x] Module « Sortie » : choix de la sortie audio, ouverte à sa fréquence
  propre ; retour à la sortie du système si elle disparaît
- [x] Module « Clavier » : choix du clavier MIDI écouté (tous par défaut),
  claviers branchés en cours de route pris en compte
- [x] Modules « Entrée MIDI » (vélocité, pédale, molettes, canal, instrument
  choisi sur le clavier) et « Sortie MIDI » (appareil, canal, instrument,
  octave). Sortie essayée avec un Roland T-8 ; entrée, avec un appareil
  virtuel seulement
- [x] Module « Enregistreur » : prise en direct en WAV stéréo, et rendu hors
  ligne d'une durée réglée

### Groupes à la manière de Blender

- [x] Tab pour entrer dans le groupe sélectionné ou en sortir, ⌘G ou clic
  droit « Grouper » pour grouper
- [x] Connecteurs : chaque prise reliée à l'extérieur devient un port du
  groupe (entrées audio à gauche, sorties à droite, contrôles en bas, bulle
  « module · prise ») ; dans le groupe, un T marque les prises montrées, et
  « Connecteur groupe » (clic droit sur une prise) en ajoute ou en retire.
  Les anciens modules « Entrées » et « Sorties » sont convertis à la lecture
- [x] Dégrouper, en gardant câbles et macros
- [x] Exporter un groupe dans un fichier, l'importer dans n'importe quel
  niveau ; les groupes s'imbriquent
- [x] Ouvrir et enregistrer un patch entier dans un fichier
- [x] Projets : « Enregistrer » (⌘S) réécrit le fichier du projet, « Enregistrer
  sous… » (⇧⌘S), « Ouvrir… » (⌘O), « Nouveau projet » ; le nom du projet et
  ses modifications non enregistrées (•) s'affichent dans la barre et le titre
  de la fenêtre, et le projet ouvert est repris au lancement suivant

### Éditeur

- [x] Fenêtre redimensionnable, dans l'application comme dans le plugin
- [x] Bouton « ? » sur chaque module : rôle, branchement, rôle de chaque
  port et réglage ; aide générale et explication des couleurs des broches
- [x] Bouton « − / + » pour masquer ou afficher les réglages d'un module
- [x] Haut-parleur dans la barre de chaque module : un clic le coupe
- [x] Prise « Couper » sur le bord bas de chaque module et de chaque groupe :
  un signal à 1 le coupe pendant le jeu
- [x] Bouton de contournement (bypass) des modules qui traitent le son
- [x] Forme des prises selon la valeur : continue, entière, oui ou non,
  impulsion
- [x] Étape jouée allumée dans le programme du module « Courbe »
- [x] Potentiomètre câblé qui suit la valeur reçue, en rouge hors limites
- [x] Clic droit sur une prise : son menu (« Débrancher », « Connecteur
  groupe »)

### Composition

- [x] Forme du morceau : ses sections dans l'ordre, écrites en texte
  (`intro@4 A@8 A B@8 A!2`) et gardées avec le projet
- [x] Motifs et percussions écrits par sections (`A: c3 e3`), déroulés sur
  la forme : la changer réarrange le morceau
- [x] Frise : sections, une ligne par source de notes, position de lecture
- [x] Lecture placée d'un clic dans la frise, section bouclée d'un clic
- [x] Pistes coupées ou seules (« M », « S ») depuis la frise
- [x] Motifs, percussions, piano rolls et séquenceurs qui attendent leur
  départ : bouton ▶ / ⏸ et sa prise, départs posés d'avance dans la frise
  (clic, glisser) ; un motif par sections joue la section du départ
- [x] Séquenceur dans la frise ; pistes rangées en glissant leur nom,
  double-clic pour montrer le module
- [x] Lecture en une fois, arrêtée à la fin du morceau ; « Tout » boucle le
  morceau entier
- [x] Copier / coller un module avec ses réglages (menu, ⌘C / ⌘V)
- [x] Souris : molette sur le fond pour grossir, sur un potentiomètre pour
  le régler
- [ ] Départs : un bouton pour un seul départ ; l'ordre des pistes dans le
  script ; copier plusieurs modules avec leurs câbles
- [x] Tonalité et grille d'accords partagées : la tonalité dans la barre de
  lecture, la grille dans la frise ; dans un Motif, degrés de la tonalité
  (`I`, `V`) et de l'accord du moment (`°1`, `°5`, `°`) ; changer la
  tonalité transpose ce qui est écrit en degrés
- [ ] Récrire en degrés les notes et les accords écrits par leur nom, pour
  transposer un morceau qui n'a pas été écrit ainsi
- [x] Générateurs, sans écran encore (`generate.rs`) : basse, accords,
  arpège, mélodie et batterie proposés en texte de Motif ou de Percussions
  ordinaire, à partir de quatre réglages (densité, ambitus, mouvement,
  surprise) et d'une graine ; la basse, les accords et l'arpège suivent la
  grille (`°1`, `°`), la mélodie est écrite sur ses accords en degrés de la
  tonalité
- [x] « Proposer » dans les modules « Motif » et « Percussions »
  (`propose.rs`) : la voix, les quatre réglages, un autre tirage et le
  retour au précédent, les notes et le texte proposés, l'écoute seule par
  le second moteur avant de garder ; gardé, le texte remplace celui de la
  section choisie
- [x] « Varier » un motif, des percussions ou une phrase (`vary.rs`) : le
  texte déjà écrit est récrit par endroits, d'après trois réglages
  (ornements, rythme, notes) et une graine ; les notes retirées suivent une
  chaîne de Markov apprise sur les motifs du morceau ; la variation
  s'écoute, se compare à son texte, puis le remplace, le suit
  (`<[texte] [variation]>`) ou devient une nouvelle phrase
- [x] « Composer » un morceau entier depuis la frise (`compose.rs`) : six
  styles (un ensemble, ses instruments, sa façon de jouer) ; chaque piste
  écrite section par section d'après le rôle de la section (introduction,
  couplet, refrain, pont, fin), lu dans son nom ; la forme et la grille du
  style pour un morceau qui n'en a pas ; l'aperçu des pistes par sections,
  l'écoute à part par le second moteur ; gardées, les pistes s'ajoutent au
  patch avec leurs instruments, un mixeur et un vu-mètre
- [x] Un outil de génération pour le serveur MCP (`ear_generate`) : une
  voix pour une section, une variation, ou les pistes d'un morceau entier ;
  le texte tiré est renvoyé à l'assistant, et écrit dans le morceau
  seulement à sa demande ; une graine redonne le même tirage ; la forme, la
  tonalité et la grille se lisent par `ear_status`
- [x] Chiffrage de mesure du morceau (3/4, 6/8, 7/8…), réglé dans la barre
  de lecture et gardé avec le projet
- [ ] Changements de chiffrage en cours de morceau
- [ ] Export MIDI et rendu audio du morceau hors temps réel
- [x] Courbes et tempo du patch écrits en temps ou en mesures : ils suivent
  la position de lecture, et non le temps écoulé
- [ ] Courbes et tempo écrits en secondes, et horloges à part : ils
  comptent encore le temps écoulé depuis le lancement

### Charge du moteur

- [x] Les modules qui ne mènent à aucune sortie, aucun enregistreur, aucun
  oscilloscope ni aucun tempo ne sont pas calculés, ni ceux qu'un module
  coupé sépare du reste
- [x] Voix endormies : une voix silencieuse sans note tenue cesse d'être
  calculée, toute sa chaîne avec elle, jusqu'à la note suivante
- [x] Module « Bande son » : un fichier WAV, MP3, Ogg Vorbis ou FLAC joué
  calé sur le morceau (crate `ear-sound`, décodage par symphonia),
  avec début, durée, fondus, boucle et départs comme un motif ; écoute
  seule, fenêtre d'édition (bande qui défile sous la tête de lecture,
  glisser sonore, placer le début et la fin) et piste de volume dans la
  frise
- [x] Groupes de pistes dans la frise (clic droit « Grouper », glisser une
  piste dans un groupe, nom modifiable, pas de groupe dans un groupe) : les
  départs posés sur le groupe lancent toutes ses pistes
- [x] « Box » : à droite du plan de travail, un bouton carré par groupe et
  par piste seule ; un clic lance à la prochaine mesure et tient le départ,
  un autre arrête à la prochaine mesure ; boutons rangés en les glissant

État du jalon 5 : tout est couvert par des tests automatiques, sauf ce qui
demande un écran ou un périphérique : l'application a été lancée sans
erreur, mais ni sa fenêtre, ni le choix des périphériques, ni une prise
réelle n'ont été vérifiés à la main.

Limites connues :

- quatre enregistreurs au plus enregistrent à la fois ;
- changer de sortie audio arrête les prises en cours ;
- le rendu hors ligne ne joue aucune note au clavier : il sert aux patchs
  qui jouent seuls ;
- tous les modules « Clavier » reçoivent les notes de tous les claviers MIDI
  écoutés.

Manques de l'import MIDI :

- un seul chiffrage par morceau : si le fichier en change, le premier est
  repris et les mesures suivantes ne tombent plus sur celles du fichier
  (la musique, elle, est intacte) ;
- la molette de modulation (contrôleur 1), la pression du canal et celle
  des touches ne sont pas reprises : l'« Instrument » n'a pas de vibrato à
  piloter ;
- l'envoi de chorus (contrôleur 93), le portamento, les pédales douce et
  de soutien (66 et 67), les contrôleurs de timbre (71 à 74) et les
  paramètres non enregistrés (NRPN) sont ignorés ;
- l'envoi de réverbération est celui de la première note du canal : ses
  changements en cours de morceau ne sont pas suivis ;
- le choix de banque (contrôleurs 0 et 32) et les messages exclusifs (GS,
  XG) sont ignorés : seuls les 128 instruments de General MIDI et le canal
  10 pour les percussions sont reconnus ;
- les paroles, la tonalité, les textes et les repères de montage ne sont
  pas repris ; au-delà de 64 marqueurs, ceux-ci ne font plus de sections ;
- un fichier dont la base de temps est en images par seconde (SMPTE) est
  refusé ; les suites d'un fichier de format 2 sont superposées comme les
  pistes d'un format 1 ;
- dans un morceau découpé en sections, une note tenue par-dessus une
  coupe s'arrête à la coupe (les coupes sont placées là où le moins de
  notes sont tenues) ;
- un morceau de plus de 1 024 mesures, ou qui demande plus de 256
  sections, perd sa fin ;
- une courbe tirée d'un contrôleur garde au plus 400 points : au-delà, les
  points les plus serrés sont réunis ;
- pas encore d'export MIDI.

## Points à trancher

- **Granularité des modules** : modules de haut niveau façon Eurorack, ou
  primitives plus fines. Le public visé pousse vers le haut niveau.
- **Nom définitif** du projet et des crates.
