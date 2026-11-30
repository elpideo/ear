# Ear

Environnement de création sonore et musicale à base de nœuds, écrit en Rust et
distribué comme plugin CLAP / VST3 (avec une version autonome).

- [Décisions de départ](docs/decisions.md)
- [Plan de développement](docs/plan.md)

## Utilisation

- Clic droit sur le fond : ajouter un module (oscillateur, filtre, enveloppe,
  LFO, VCA, sortie).
- Glisser d'une sortie vers une entrée pour câbler ; clic droit sur une
  broche pour la débrancher. Les connexions invalides sont refusées.
- Glisser un potentiomètre pour le régler (Maj : réglage fin, double-clic :
  valeur par défaut).
- Le bouton × d'un module le supprime. « Annuler » et « Rétablir » couvrent
  toutes les modifications.
- Les notes MIDI pilotent la hauteur des oscillateurs et déclenchent les
  enveloppes (une voix, priorité à la dernière note).
- Les presets sont des fichiers JSON rangés dans le dossier de données de
  l'utilisateur (`Ear/Presets`).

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

## Licence

Ear est distribué sous licence [GPLv3 ou ultérieure](LICENSE).
