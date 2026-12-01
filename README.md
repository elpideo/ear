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
  l'écran, jouable à la souris (une voix, priorité à la dernière note).
- Un oscillateur sans câble de hauteur joue le do central en continu ; une
  enveloppe sans câble de gate reste fermée.
- Le module « Clavier » règle aussi le nombre de voix (jusqu'à 8) et le
  mode legato.
- Le module « Séquenceur » joue huit pas, calés sur le tempo de l'hôte ; il
  ne joue que pendant la lecture.
- Clic droit sur un potentiomètre : le confier à l'une des huit macros, que
  l'hôte peut automatiser.
- Le module « Piano roll » joue en boucle une mélodie dessinée sur sa
  grille : un clic pose ou retire une note, glisser vers la droite l'allonge.
- « Grouper la sélection » range les modules sélectionnés (Maj + glisser sur
  le fond) dans un sous-patch. Son bouton « Ouvrir » montre son contenu ;
  « Enregistrer » en fait un module réutilisable, proposé dans le menu
  d'ajout.
- Les câbles s'éclairent selon le niveau du signal qu'ils portent, et le
  module « Oscilloscope » en montre la forme.
- Le menu « Presets » propose des presets fournis ; les vôtres sont des
  fichiers JSON rangés dans le dossier de données de l'utilisateur
  (`Ear/Presets`).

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
