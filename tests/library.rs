//! Test d'intégration du socle SQLite : migration et persistance sur fichier.

#![cfg(feature = "library")]

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use seamless::analysis::BeatGrid;
use seamless::deck::{save_hot_cues, HotCueBank};
use seamless::library::automix::{plan_automix, TransitionMode};
use seamless::library::background::{BackgroundImporter, ImportUpdate};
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

fn temp_import_directory(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let directory = std::env::temp_dir().join(format!(
        "seamless-library-{label}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).expect("dossier temporaire");
    directory
}

fn collect_background_updates(importer: &BackgroundImporter) -> Vec<ImportUpdate> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut updates = Vec::new();
    loop {
        match importer.try_recv() {
            Some(update) => {
                let terminal =
                    matches!(update, ImportUpdate::Finished(_) | ImportUpdate::Failed(_));
                updates.push(update);
                if terminal {
                    return updates;
                }
            }
            None => {
                assert!(
                    Instant::now() < deadline,
                    "import en arrière-plan trop long"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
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
fn collection_rename_rules_and_members_persist_on_disk() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let directory = std::env::temp_dir().join(format!(
        "seamless-library-collections-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).expect("dossier temporaire");
    let database = directory.join("collections.db");
    fs::write(directory.join("a-quiet.wav"), b"audio quiet").expect("fichier a");
    fs::write(directory.join("b-peak.wav"), b"audio peak").expect("fichier b");

    let (quiet, peak);
    let crate_id;
    let smart_id;
    let manual_id;
    {
        let mut library = Library::open(&database).expect("ouverture");
        let report = library
            .import_directory(&directory)
            .expect("import du dossier");
        assert_eq!(report.imported, 2);
        let tracks = library.list_tracks().expect("liste");
        quiet = tracks
            .iter()
            .find(|track| track.path.ends_with("a-quiet.wav"))
            .expect("piste quiet")
            .id;
        peak = tracks
            .iter()
            .find(|track| track.path.ends_with("b-peak.wav"))
            .expect("piste peak")
            .id;
        library
            .update_track_analysis(quiet, Some(120.0), Some("8A"), Some(4))
            .expect("analyse quiet");
        library
            .update_track_analysis(peak, Some(128.0), Some("8A"), Some(9))
            .expect("analyse peak");

        crate_id = library.create_crate("Warmup").expect("crate");
        library
            .rename_crate(crate_id, "Chaud")
            .expect("renommage crate");
        library
            .add_track_to_crate(crate_id, quiet)
            .expect("ajout crate");
        assert!(library.rename_crate(crate_id, " ").is_err());
        assert!(library.rename_crate(999_999, "Inconnu").is_err());

        smart_id = library
            .create_playlist("Filtre", PlaylistKind::Smart, Some("energy >= 8"))
            .expect("smart playlist");
        assert_eq!(
            library
                .playlist_tracks(smart_id)
                .expect("pistes smart")
                .iter()
                .map(|track| track.id)
                .collect::<Vec<_>>(),
            vec![peak]
        );
        library
            .rename_playlist(smart_id, "Filtre 2")
            .expect("renommage playlist");
        library
            .update_playlist_rules(smart_id, "energy <= 5")
            .expect("règles mises à jour");
        assert!(library
            .update_playlist_rules(smart_id, "BPM BETWEEN")
            .is_err());
        assert_eq!(
            library
                .playlist_tracks(smart_id)
                .expect("pistes smart")
                .iter()
                .map(|track| track.id)
                .collect::<Vec<_>>(),
            vec![quiet]
        );

        manual_id = library
            .create_playlist("Manuelle", PlaylistKind::Manual, None)
            .expect("manuelle");
        library
            .add_track_to_playlist(manual_id, peak)
            .expect("ajout playlist");
        assert!(library
            .update_playlist_rules(manual_id, "energy >= 8")
            .is_err());
        assert!(library.rename_playlist(manual_id, "  ").is_err());
        assert!(library.rename_playlist(999_999, "X").is_err());
    }
    {
        let mut library = Library::open(&database).expect("réouverture");
        let crates = library.list_crates().expect("crates");
        assert_eq!(crates.len(), 1);
        assert_eq!(crates[0].name, "Chaud");
        assert_eq!(
            library
                .crate_tracks(crate_id)
                .expect("pistes crate")
                .iter()
                .map(|track| track.id)
                .collect::<Vec<_>>(),
            vec![quiet]
        );
        let playlists = library.list_playlists().expect("playlists");
        let smart = playlists
            .iter()
            .find(|playlist| playlist.id == smart_id)
            .expect("smart persistée");
        assert_eq!(smart.name, "Filtre 2");
        assert_eq!(smart.rules.as_deref(), Some("energy <= 5"));
        assert_eq!(
            library
                .playlist_tracks(smart_id)
                .expect("pistes smart")
                .iter()
                .map(|track| track.id)
                .collect::<Vec<_>>(),
            vec![quiet]
        );
        assert_eq!(
            library
                .playlist_tracks(manual_id)
                .expect("pistes manuelles")
                .iter()
                .map(|track| track.id)
                .collect::<Vec<_>>(),
            vec![peak]
        );
        library.delete_crate(crate_id).expect("suppression crate");
        library
            .delete_playlist(manual_id)
            .expect("suppression playlist");
    }
    {
        let library = Library::open(&database).expect("troisième ouverture");
        assert!(library.list_crates().expect("crates").is_empty());
        assert_eq!(
            library
                .list_playlists()
                .expect("playlists")
                .iter()
                .filter(|playlist| playlist.id == manual_id)
                .count(),
            0
        );
    }
    let _ = fs::remove_dir_all(&directory);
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
    let crate_id;
    let playlist_id;
    let manual_id;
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
        crate_id = library.create_crate("Peak").expect("crate");
        library
            .add_track_to_crate(crate_id, track_id)
            .expect("ajout crate");
        assert_eq!(
            library.crate_tracks(crate_id).expect("crate_tracks").len(),
            1
        );
        playlist_id = library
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
        manual_id = library
            .create_playlist("Ouverture", PlaylistKind::Manual, None)
            .expect("playlist manuelle");
        library
            .add_track_to_playlist(manual_id, track_id)
            .expect("ajout playlist manuelle");
        assert_eq!(
            library
                .playlist_tracks(manual_id)
                .expect("pistes playlist manuelle")
                .len(),
            1
        );
        library
            .record_history(track_id, 0)
            .expect("historique platine 0");
        library
            .record_history(track_id, 1)
            .expect("historique platine 1");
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

        let tracks = library.list_tracks().expect("pistes persistées");
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].id, track_id);
        assert_eq!(tracks[0].title, "Nuit Électrique");
        assert_eq!(tracks[0].artist, "DJ Test");
        assert_eq!(tracks[0].bpm, Some(124.0));
        assert_eq!(tracks[0].musical_key.as_deref(), Some("8A"));
        assert_eq!(tracks[0].energy, Some(7));

        let crates = library.list_crates().expect("crates persistés");
        assert_eq!(crates.len(), 1);
        assert_eq!(crates[0].id, crate_id);
        assert_eq!(crates[0].name, "Peak");
        let crate_tracks = library
            .crate_tracks(crate_id)
            .expect("membres crate persistés");
        assert_eq!(crate_tracks.len(), 1);
        assert_eq!(crate_tracks[0].id, track_id);

        let playlists = library.list_playlists().expect("playlists persistées");
        assert_eq!(playlists.len(), 2);
        let smart = playlists
            .iter()
            .find(|playlist| playlist.id == playlist_id)
            .expect("smart playlist persistée");
        assert_eq!(smart.name, "Compatible");
        assert_eq!(smart.kind, PlaylistKind::Smart);
        assert_eq!(
            smart.rules.as_deref(),
            Some("bpm BETWEEN 120 AND 126 AND key == \"8A\"")
        );
        let smart_tracks = library
            .playlist_tracks(playlist_id)
            .expect("pistes smart persistées");
        assert_eq!(smart_tracks.len(), 1);
        assert_eq!(smart_tracks[0].id, track_id);

        let manual = playlists
            .iter()
            .find(|playlist| playlist.id == manual_id)
            .expect("playlist manuelle persistée");
        assert_eq!(manual.name, "Ouverture");
        assert_eq!(manual.kind, PlaylistKind::Manual);
        assert_eq!(manual.rules, None);
        let manual_tracks = library
            .playlist_tracks(manual_id)
            .expect("membres playlist manuelle persistés");
        assert_eq!(manual_tracks.len(), 1);
        assert_eq!(manual_tracks[0].id, track_id);

        let history = library.recent_history(10).expect("historique persisté");
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].deck, 1);
        assert_eq!(history[1].deck, 0);
        assert_eq!(
            history[0].track.as_ref().map(|track| track.id),
            Some(track_id)
        );
        assert_eq!(
            history[1].track.as_ref().map(|track| track.id),
            Some(track_id)
        );
    }
    let _ = fs::remove_dir_all(&directory);
}

#[test]
#[cfg_attr(miri, ignore = "système de fichiers non supporté par Miri")]
fn legacy_tsv_import_persists_once_across_sqlite_reopens() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let directory = std::env::temp_dir().join(format!(
        "seamless-library-legacy-tsv-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).expect("dossier temporaire");
    let database = directory.join("legacy.db");
    let store = directory.join("hot_cues.tsv");
    let track_a = directory.join("legacy-a.wav");
    let track_b = directory.join("legacy-b.wav");

    let mut bank_a = HotCueBank::new();
    assert!(bank_a.set(0, 12.5));
    assert!(bank_a.rename(0, "Intro été".to_string()));
    assert!(bank_a.set(2, 42.0));
    assert!(bank_a.rename(2, "Drop".to_string()));
    let mut bank_b = HotCueBank::new();
    assert!(bank_b.set(1, 7.25));
    assert!(bank_b.rename(1, "Break".to_string()));
    save_hot_cues(&store, &track_a, &bank_a).expect("TSV piste A");
    save_hot_cues(&store, &track_b, &bank_b).expect("TSV piste B");

    {
        let mut library = Library::open(&database).expect("ouverture");
        assert_eq!(
            library.import_legacy_hot_cues(&store).expect("import TSV"),
            3
        );
        assert_eq!(
            library.load_hot_cues(&track_a).expect("chargement A"),
            bank_a
        );
        assert_eq!(
            library.load_hot_cues(&track_b).expect("chargement B"),
            bank_b
        );
    }
    {
        let mut library = Library::open(&database).expect("réouverture après import");
        assert_eq!(
            library.load_hot_cues(&track_a).expect("A persistée"),
            bank_a
        );
        assert_eq!(
            library.load_hot_cues(&track_b).expect("B persistée"),
            bank_b
        );
        assert_eq!(
            library
                .import_legacy_hot_cues(&store)
                .expect("import idempotent"),
            0
        );
        let mut modified_a = bank_a.clone();
        assert!(modified_a.rename(0, "Départ".to_string()));
        assert!(modified_a.clear(2));
        library
            .save_hot_cues(&track_a, &modified_a)
            .expect("modification après import");
    }
    {
        let mut library = Library::open(&database).expect("deuxième réouverture");
        let reloaded_a = library.load_hot_cues(&track_a).expect("A modifiée");
        assert_eq!(
            reloaded_a.get(0).map(|cue| cue.name.as_str()),
            Some("Départ")
        );
        assert!(reloaded_a.get(2).is_none());
        assert_eq!(
            library.load_hot_cues(&track_b).expect("B préservée"),
            bank_b
        );
        assert_eq!(
            library
                .import_legacy_hot_cues(&store)
                .expect("marqueur persistant"),
            0
        );
        assert_eq!(
            library.load_hot_cues(&track_a).expect("A inchangée"),
            reloaded_a
        );
    }
    let _ = fs::remove_dir_all(&directory);
}

#[test]
#[cfg_attr(miri, ignore = "système de fichiers non supporté par Miri")]
fn background_import_reports_ordered_progress_and_persists_tracks() {
    let directory = temp_import_directory("background-progress");
    let database = temp_database_path();
    for index in 0..40 {
        fs::write(
            directory.join(format!("morceau-{index:02}.wav")),
            format!("audio-arriere-plan-{index}"),
        )
        .expect("fichier audio");
    }

    let importer = BackgroundImporter::spawn(database.clone(), vec![directory.clone()]);
    let updates = collect_background_updates(&importer);
    let progress: Vec<_> = updates
        .iter()
        .filter_map(|update| match update {
            ImportUpdate::Progress(progress) => Some(progress),
            _ => None,
        })
        .collect();
    assert!(!progress.is_empty(), "progression attendue");
    assert_eq!(progress.first().expect("début").scanned, 0);
    assert_eq!(progress.first().expect("début").total, 40);
    assert!(progress
        .windows(2)
        .all(|pair| pair[0].scanned <= pair[1].scanned));
    let last_progress = progress.last().expect("fin de progression");
    assert_eq!(last_progress.scanned, 40);
    assert_eq!(last_progress.imported, 40);
    assert_eq!(last_progress.duplicates, 0);
    assert_eq!(last_progress.failed, 0);

    match updates.last().expect("message terminal") {
        ImportUpdate::Finished(report) => {
            assert_eq!(report.scanned, 40);
            assert_eq!(report.imported, 40);
            assert_eq!(report.duplicates, 0);
            assert_eq!(report.failed, 0);
            assert!(report.errors.is_empty());
        }
        other => panic!("import terminé attendu, reçu {other:?}"),
    }

    let library = Library::open(&database).expect("réouverture après import");
    let tracks = library.list_tracks().expect("pistes persistées");
    assert_eq!(tracks.len(), 40);

    let _ = fs::remove_file(&database);
    let _ = fs::remove_dir_all(&directory);
}

#[test]
#[cfg_attr(miri, ignore = "système de fichiers non supporté par Miri")]
fn background_import_aggregates_valid_and_invalid_paths() {
    let directory = temp_import_directory("background-mixed");
    let database = temp_database_path();
    fs::write(directory.join("valide.wav"), b"audio valide").expect("fichier audio");
    let notes = directory.join("notes.txt");
    fs::write(&notes, b"pas audio").expect("fichier texte");
    let missing = directory.join("absent.mp3");

    let importer = BackgroundImporter::spawn(
        database.clone(),
        vec![directory.clone(), missing.clone(), notes.clone()],
    );
    let updates = collect_background_updates(&importer);
    match updates.last().expect("message terminal") {
        ImportUpdate::Finished(report) => {
            assert_eq!(report.scanned, 1);
            assert_eq!(report.imported, 1);
            assert_eq!(report.duplicates, 0);
            assert_eq!(report.failed, 2);
            assert_eq!(report.errors.len(), 2);
            assert!(report
                .errors
                .iter()
                .any(|error| error.contains("absent.mp3")));
            assert!(report
                .errors
                .iter()
                .any(|error| error.contains("notes.txt")));
        }
        other => panic!("import terminé attendu, reçu {other:?}"),
    }

    let library = Library::open(&database).expect("réouverture après import");
    assert_eq!(library.list_tracks().expect("pistes").len(), 1);

    let _ = fs::remove_file(&database);
    let _ = fs::remove_dir_all(&directory);
}

#[test]
#[cfg_attr(miri, ignore = "système de fichiers non supporté par Miri")]
fn background_import_reports_sqlite_open_failure() {
    let directory = temp_import_directory("background-failure");
    // Un dossier comme chemin de base force l'échec d'ouverture SQLite.
    let importer = BackgroundImporter::spawn(directory.clone(), vec![directory.clone()]);
    let updates = collect_background_updates(&importer);
    match updates.last().expect("message terminal") {
        ImportUpdate::Failed(error) => assert!(!error.is_empty()),
        other => panic!("échec attendu, reçu {other:?}"),
    }
    let _ = fs::remove_dir_all(&directory);
}

#[test]
#[cfg_attr(miri, ignore = "système de fichiers non supporté par Miri")]
fn collections_backup_roundtrips_through_disk_between_databases() {
    use seamless::library::backup::CollectionBackup;

    let directory = temp_import_directory("collections-backup");
    let source_database = directory.join("source.db");
    let target_database = directory.join("target.db");
    let backup_file = directory.join("collections.json");
    let track_a = Path::new("backup-integration-a.wav");
    let track_b = Path::new("backup-integration-b.wav");

    let source_export = {
        let mut source = Library::open(&source_database).expect("base source");
        source
            .save_hot_cues(track_a, &HotCueBank::new())
            .expect("piste A");
        source
            .save_hot_cues(track_b, &HotCueBank::new())
            .expect("piste B");
        let crate_id = source.create_crate("Warmup").expect("crate");
        let tracks = source.list_tracks().expect("pistes");
        let id_a = tracks
            .iter()
            .find(|track| track.path == track_a.to_string_lossy())
            .expect("piste A listée")
            .id;
        let id_b = tracks
            .iter()
            .find(|track| track.path == track_b.to_string_lossy())
            .expect("piste B listée")
            .id;
        source.add_track_to_crate(crate_id, id_b).expect("membre B");
        source.add_track_to_crate(crate_id, id_a).expect("membre A");
        let manual = source
            .create_playlist("Soirée", PlaylistKind::Manual, None)
            .expect("playlist manuelle");
        source
            .add_track_to_playlist(manual, id_b)
            .expect("membre playlist");
        source
            .create_playlist("Peak", PlaylistKind::Smart, Some("energy >= 8"))
            .expect("playlist intelligente");
        let export = source.export_collections().expect("export");
        let json = export.to_json().expect("json");
        fs::write(&backup_file, json).expect("écriture sauvegarde");
        export
    };

    let decoded =
        CollectionBackup::from_json(&fs::read_to_string(&backup_file).expect("lecture sauvegarde"))
            .expect("décodage sauvegarde");
    assert_eq!(decoded, source_export);

    let mut target = Library::open(&target_database).expect("base cible");
    target
        .save_hot_cues(track_a, &HotCueBank::new())
        .expect("piste A cible");
    target
        .save_hot_cues(track_b, &HotCueBank::new())
        .expect("piste B cible");
    let report = target
        .import_collections(&decoded, true)
        .expect("import fichiers");
    assert_eq!(report.crates, 1);
    assert_eq!(report.playlists, 2);
    assert_eq!(report.members, 3);
    assert_eq!(report.skipped_tracks, 0);
    assert_eq!(
        target.export_collections().expect("ré-export"),
        source_export
    );

    let invalid_file = directory.join("invalid.json");
    fs::write(&invalid_file, br#"{"version":1,"crates":[],"playlists":[{"name":"X","kind":"smart","rules":"BPM BETWEEN","tracks":[]}]}"#)
        .expect("fichier invalide");
    assert!(
        CollectionBackup::from_json(&fs::read_to_string(&invalid_file).expect("lecture")).is_err()
    );
    let _ = fs::remove_dir_all(&directory);
}
