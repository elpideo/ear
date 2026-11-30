//! Éditeur de nœuds : lit et modifie un patch, sans connaître le moteur.

#[cfg(test)]
mod tests {
    #[test]
    fn socle() {
        assert_eq!(env!("CARGO_PKG_NAME"), "ear-ui");
    }
}
