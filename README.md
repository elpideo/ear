# Ear

Environnement de création sonore et musicale à base de nœuds, écrit en Rust et
distribué comme plugin CLAP / VST3 (avec une version autonome).

- [Décisions de départ](docs/decisions.md)
- [Plan de développement](docs/plan.md)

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
