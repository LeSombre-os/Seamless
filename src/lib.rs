//! Cœur applicatif de Seamless V2.
//!
//! Ce crate expose les briques partagées entre l'interface et le moteur audio.
//! La Phase 0 ne contient que le socle de compilation et de tests.

#![deny(missing_docs)]

/// Version de l'application, issue de `Cargo.toml`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Nom commercial du produit.
pub fn product_name() -> &'static str {
    "Seamless"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_is_not_empty() {
        assert!(!VERSION.is_empty());
    }

    #[test]
    fn product_name_is_seamless() {
        assert_eq!(product_name(), "Seamless");
    }
}
