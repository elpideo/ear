//! Enveloppe plugin : CLAP, VST3 et version autonome.

#[cfg(test)]
mod tests {
    #[test]
    fn socle() {
        assert_eq!(env!("CARGO_PKG_NAME"), "ear-plugin");
    }
}
