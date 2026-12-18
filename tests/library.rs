//! Test d'intégration du socle SQLite : migration et persistance sur fichier.

#![cfg(feature = "library")]

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use seamless::deck::HotCueBank;
use seamless::library::{Library, SCHEMA_VERSION};

fn temp_database_path() -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    std::env::temp_dir().join(format!(
        "seamless-library-integration-{}-{nanos}.db",
        std::process::id()
    ))
}

#[test]
#[cfg_attr(miri, ignore = "système de fichiers non supporté par Miri")]
fn sqlite_library_persists_hot_cues_between_connections() {
    let path = temp_database_path();
    let track = Path::new("phase3-integration-track.wav");
    let mut expected = HotCueBank::new();
    assert!(expected.set(1, 33.5));
    assert!(expected.rename(1, "Drop été".to_string()));
    {
        let mut library = Library::open(&path).expect("ouverture de la base");
        assert_eq!(library.schema_version().expect("version"), SCHEMA_VERSION);
        library
            .save_hot_cues(track, &expected)
            .expect("sauvegarde des hot cues");
    }
    {
        let library = Library::open(&path).expect("réouverture de la base");
        assert_eq!(
            library
                .load_hot_cues(track)
                .expect("chargement des hot cues"),
            expected
        );
    }
    let _ = fs::remove_file(&path);
}
