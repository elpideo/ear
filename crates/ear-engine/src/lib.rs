//! Compilation du patch en graphe exécutable, DSP, temps réel.
//!
//! Règle absolue dans le thread audio : ni allocation, ni verrou, ni E/S.

#[cfg(test)]
mod tests {
    #[test]
    fn socle() {
        assert_eq!(env!("CARGO_PKG_NAME"), "ear-engine");
    }
}
