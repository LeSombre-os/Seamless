//! Cœur applicatif de Seamless V2.
//!
//! Ce crate expose les briques partagées entre l'interface et le moteur audio.
//! Les modules DSP et d'analyse sont indépendants des backends et de l'UI.

#![deny(missing_docs)]

pub mod analysis;
pub mod config;
pub mod deck;
pub mod dsp;

#[cfg(feature = "library")]
pub mod library;

#[cfg(feature = "audio")]
pub mod audio;

#[cfg(feature = "audio")]
pub mod diagnostics;

#[cfg(feature = "broadcast")]
pub mod broadcast;

#[cfg(feature = "karaoke")]
pub mod karaoke;

#[cfg(feature = "ui")]
pub mod ui;

#[cfg(feature = "controllers")]
pub mod controller;

#[cfg(feature = "controllers")]
pub mod dvs;

#[cfg(feature = "video")]
pub mod video;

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
