# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

## Users

Des musiciens, pas forcément codeurs (docs/decisions.md). Ils vivent deux
moments, à parts égales (confirmé le 21 décembre 2026) :

- composer : assis devant l'écran, de longues séances à câbler des modules,
  régler des potentiomètres, écrire des motifs ;
- jouer : lancer des groupes et des pistes en rythme depuis la Box, à
  l'écran ou depuis un Stream Deck, avec des coups d'œil rapides.

## Product Purpose

Ear est un environnement de création sonore et musicale à base de nœuds. On
y construit un son en câblant des modules (sources, filtres, enveloppes,
effets, mixage), on y écrit le temps musical (séquenceur, motifs en texte,
piano roll, bande son), et on y joue le morceau depuis la frise et la Box.

## Positioning

Le temps musical est dans le graphe : les sources de notes sont des modules
du patch, câblés comme les autres ; la frise et la Box sont deux vues des
mêmes pistes. Un seul patch porte le son, l'écriture et le jeu. (Déduit du
dépôt, non confirmé comme argument de positionnement.)

## Operating Context

- Application autonome de bureau d'abord (binaire `ear`), avec un plugin
  CLAP / VST3 qui montre le même éditeur dans un DAW.
- Autour d'elle : un clavier MIDI, un Stream Deck (plugin fourni, qui
  reprend la Box), un serveur MCP, un mode script (le patch en texte).
- Les projets, presets et préréglages de modules sont des fichiers JSON.

## Capabilities and Constraints

- Application native écrite en Rust, dessinée avec egui / eframe. La valeur
  « web » de la section Platform ne vaut que pour les maquettes : toute
  direction retenue se réalise en egui.
- Quatre zones : la barre du haut (lecture, tempo, menus), le plan de
  travail (modules, prises, câbles), la frise (pistes, mesures, départs,
  forme du morceau), la Box (un bouton par groupe de pistes et par piste
  seule).
- Un seul affichage aujourd'hui, sombre. Rien de l'habillage actuel n'est
  imposé (confirmé le 21 décembre 2026) : seuls le contenu et les fonctions
  restent.
- Les prises distinguent l'audio du contrôle, et le genre de valeur d'une
  prise de contrôle (continue, entière ou choix, oui / non, impulsion).
  Aujourd'hui : orange et bleu, et quatre formes.
- Termes fixés, en français : module, prise, câble, potentiomètre, motif,
  frise, Box, piste, groupe, départ, « À la demande », « En boucle »,
  « Une fois », « Granularité », preset, préréglage.
- Non décidé : un affichage clair, la densité de l'interface dans un DAW.

## Brand Commitments

- Nom : Ear. Aucun logo ni identité graphique arrêtés.
- Voix : française, sobre, qui explique un geste sans jargon de programmeur.
- À éviter (confirmé le 21 décembre 2026) : l'allure d'un outil de
  développeur ; un décor qui gêne la lecture des réglages et des câbles.

## Evidence on Hand

- README.md : tout le mode d'emploi, geste par geste.
- Presets fournis (`crates/ear-patch/src/factory.rs`) : douze sons et
  morceaux, dont « Morceau » (une forme, quatre pistes) et « Ambiant »
  (six boutons de Box, dont deux groupes).
- Thème actuel : `crates/ear-ui/src/theme.rs`.
- Aucune capture d'écran dans le dépôt.

## Product Principles

- Un musicien qui ne code pas s'y retrouve.
- On manipule directement : potentiomètres, câbles, découverte par
  exploration.
- La lecture d'abord : un réglage, un câble ou un état se lit d'un coup
  d'œil, y compris en jouant.
- Le même patch sert à composer et à jouer.
