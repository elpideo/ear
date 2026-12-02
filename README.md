# Ear

Environnement de création sonore et musicale à base de nœuds, écrit en Rust et
distribué comme plugin CLAP / VST3 (avec une version autonome).

- [Décisions de départ](docs/decisions.md)
- [Plan de développement](docs/plan.md)
- [Évaluation de l'interface : Vizia ou rendu sur mesure](docs/evaluation-interface.md)

## Utilisation

- Clic droit sur le fond : ajouter un module (oscillateur, filtre, enveloppe,
  LFO, VCA, sortie).
- Glisser d'une sortie vers une entrée pour câbler ; clic droit sur une
  broche pour la débrancher. Les connexions invalides sont refusées.
- Glisser un potentiomètre pour le régler (Maj : réglage fin, double-clic :
  valeur par défaut).
- Le bouton × d'un module le supprime. « Annuler » et « Rétablir » couvrent
  toutes les modifications.
- Les notes entrent dans le graphe par le module « Clavier » : sa sortie
  « Hauteur » se branche sur un oscillateur, sa sortie « Gate » sur une
  enveloppe. Il reçoit les notes du clavier MIDI et celles de son clavier à
  l'écran, jouable à la souris ; les touches tenues au clavier MIDI s'y
  allument.
- « Couper les notes » relâche toutes les notes, y compris une note restée
  bloquée.
- Un oscillateur sans câble de hauteur joue le do central en continu ; une
  enveloppe sans câble de gate reste fermée.
- Le module « Clavier » règle aussi le nombre de voix (jusqu'à 8) et le
  mode legato.
- Le module « Séquenceur » joue huit pas, calés sur le tempo de l'hôte ; il
  ne joue que pendant la lecture. Son réglage « Accord » fait jouer un accord
  sur chaque pas.
- Clic droit sur un potentiomètre : le confier à l'une des huit macros, que
  l'hôte peut automatiser. Cela vaut aussi à l'intérieur d'un sous-patch.
- Le module « Piano roll » joue en boucle une mélodie dessinée sur sa
  grille : un clic pose ou retire une note, glisser vers la droite l'allonge.
  Les notes superposées forment des accords, dans la limite de son nombre
  de voix.
- Le signal d'un câble est mono. La sortie générale a une entrée gauche et
  une entrée droite ; sans câble à droite, la gauche alimente les deux
  canaux. Le panoramique, la réverbe et le chorus ont une sortie par canal.
- L'entrée « FM » d'un oscillateur module sa phase : on y branche un autre
  oscillateur, et « Indice FM » dose l'effet.
- Le bouton « Parcourir… » de l'échantillonneur ouvre le sélecteur de
  fichiers ; le chemin peut aussi être saisi à la main.
- « Grouper la sélection » range les modules sélectionnés (Maj + glisser sur
  le fond) dans un sous-patch. Son bouton « Ouvrir » montre son contenu ;
  « Enregistrer » en fait un module réutilisable, proposé dans le menu
  d'ajout.
- Les câbles s'éclairent selon le niveau du signal qu'ils portent, et le
  module « Oscilloscope » en montre la forme.
- Le menu « Presets » propose des presets fournis ; les vôtres sont des
  fichiers JSON rangés dans le dossier de données de l'utilisateur
  (`Ear/Presets`).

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
  gauche).
- Un sous-patch s'écrit `nom = sub_patch "Titre" { … }`, avec `sub_input()`
  et `sub_output()` pour ses frontières.
- Une macro s'écrit `macro 1 = module.réglage`, toujours au niveau principal ;
  pour un module rangé dans un sous-patch, `macro 1 = groupe.module.réglage`.
- Les erreurs sont signalées avec leur numéro de ligne, et un script fautif
  ne modifie pas le patch.

Les types de module sont ceux du format de fichier : `keyboard`,
`sequencer`, `piano_roll`, `oscillator`, `wavetable`, `noise`, `sampler`,
`filter`, `envelope`, `lfo`, `vca`, `mixer`, `pan`, `math`, `distortion`,
`compressor`, `chorus`, `phaser`, `delay`, `reverb`, `scope`, `output`.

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

Pour lancer la version autonome :

```sh
cargo run --release -p ear-plugin
```

Pour y brancher un clavier MIDI, donner son nom (une valeur inconnue, par
exemple `"?"`, affiche la liste des claviers disponibles) :

```sh
cargo run --release -p ear-plugin -- --midi-input "Nom du clavier"
```

## Licence

Ear est distribué sous licence [GPLv3 ou ultérieure](LICENSE).
