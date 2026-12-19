//! Test d'intégration du socle SQLite : migration et persistance sur fichier.

#![cfg(feature = "library")]

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use seamless::analysis::BeatGrid;
use seamless::deck::HotCueBank;
use seamless::library::automix::{plan_automix, TransitionMode};
use seamless::library::id3::{write_id3v2, CoverArt, Id3Tag};
use seamless::library::{Library, PlaylistKind, TrackField, TrackSort, SCHEMA_VERSION};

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

#[test]
#[cfg_attr(miri, ignore = "système de fichiers non supporté par Miri")]
fn library_import_search_playlists_and_beatgrid_on_disk() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let directory = std::env::temp_dir().join(format!(
        "seamless-library-flow-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).expect("dossier temporaire");
    let database = directory.join("flow.db");
    let track_path = directory.join("track.mp3");
    fs::write(&track_path, b"charge audio factice pour import").expect("fichier audio");
    write_id3v2(
        &track_path,
        &Id3Tag {
            title: Some("Nuit Électrique".into()),
            artist: Some("DJ Test".into()),
            album: Some("Démo".into()),
            cover: Some(CoverArt {
                mime: "image/png".into(),
                data: vec![1, 2, 3, 4],
            }),
        },
    )
    .expect("tag ID3");
    fs::copy(&track_path, directory.join("copie.mp3")).expect("doublon");

    let track_id;
    let saved_path;
    let grid = BeatGrid::new(0.25, 124.0).expect("beatgrid");
    {
        let mut library = Library::open(&database).expect("ouverture");
        let report = library
            .import_directory(&directory)
            .expect("import du dossier");
        assert_eq!(report.scanned, 2);
        assert_eq!(report.imported, 1);
        assert_eq!(report.duplicates, 1);
        let tracks = library.list_tracks().expect("liste");
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].title, "Nuit Électrique");
        assert_eq!(tracks[0].artist, "DJ Test");
        track_id = tracks[0].id;
        saved_path = tracks[0].path.clone();
        library
            .update_track_analysis(track_id, Some(124.0), Some("8A"), Some(7))
            .expect("analyse");
        let found = library
            .search_tracks(
                "nuit",
                &[TrackSort {
                    field: TrackField::Bpm,
                    descending: false,
                }],
            )
            .expect("recherche");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].bpm, Some(124.0));
        let crate_id = library.create_crate("Peak").expect("crate");
        library
            .add_track_to_crate(crate_id, track_id)
            .expect("ajout crate");
        assert_eq!(
            library.crate_tracks(crate_id).expect("crate_tracks").len(),
            1
        );
        let playlist_id = library
            .create_playlist(
                "Compatible",
                PlaylistKind::Smart,
                Some("bpm BETWEEN 120 AND 126 AND key == \"8A\""),
            )
            .expect("smart playlist");
        assert_eq!(
            library
                .playlist_tracks(playlist_id)
                .expect("playlist_tracks")
                .len(),
            1
        );
        let (mime, data) = library
            .load_cover(track_id)
            .expect("pochette")
            .expect("pochette présente");
        assert_eq!(mime, "image/png");
        assert_eq!(data, vec![1, 2, 3, 4]);
        let imported_path = PathBuf::from(&saved_path);
        library
            .save_beatgrid(&imported_path, &grid)
            .expect("beatgrid SQLite");
        assert!(library
            .load_beatgrid(&imported_path)
            .expect("relecture directe")
            .is_some());
        let plan = plan_automix(&found, TransitionMode::Cut, 0.0).expect("plan");
        assert!(plan.transitions.is_empty());
    }
    {
        let library = Library::open(&database).expect("réouverture");
        let loaded = library
            .load_beatgrid(Path::new(&saved_path))
            .expect("chargement beatgrid")
            .expect("beatgrid persistée");
        assert_eq!(loaded.bpm(), grid.bpm());
        assert_eq!(loaded.anchors(), grid.anchors());
        assert_eq!(library.schema_version().expect("version"), SCHEMA_VERSION);
    }
    let _ = fs::remove_dir_all(&directory);
}
