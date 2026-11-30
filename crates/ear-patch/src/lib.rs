//! Description du graphe : nœuds, ports, câbles, paramètres.
//!
//! Le patch sérialisé est la seule source de vérité du projet : le moteur
//! audio ne connaît que lui, l'interface ne fait que le lire et le modifier.

#[cfg(test)]
mod tests {
    #[test]
    fn socle() {
        assert_eq!(env!("CARGO_PKG_NAME"), "ear-patch");
    }
}
