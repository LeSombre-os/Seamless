//! Test d'intégration de la persistance des hot cues.

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use seamless::deck::{load_hot_cues, save_hot_cues, HotCueBank};

fn temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    std::env::temp_dir().join(format!(
        "seamless-hot-cues-integration-{}-{nanos}-{label}",
        std::process::id()
    ))
}

#[test]
fn hot_cues_survive_a_reload() {
    let dir = temp_dir("reload");
    let store = dir.join("hot_cues.tsv");
    let track = dir.join("morceau.wav");

    let mut bank = HotCueBank::new();
    assert!(bank.set(1, 33.25));
    assert!(bank.rename(1, "Break \"principal\"".to_string()));
    save_hot_cues(&store, &track, &bank).expect("enregistrement");

    let reloaded = load_hot_cues(&store, &track);
    assert_eq!(reloaded.get(1), bank.get(1));
    assert!(reloaded.get(0).is_none());

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn hot_cues_survive_three_reload_cycles_and_preserve_other_tracks() {
    let dir = temp_dir("cycles");
    let store = dir.join("hot_cues.tsv");
    let track_a = dir.join("a.wav");
    let track_b = dir.join("b.wav");

    // Cycle 1 : sauvegarde de plusieurs cues nommés sur deux pistes.
    let mut bank_a = HotCueBank::new();
    assert!(bank_a.set(0, 12.5));
    assert!(bank_a.rename(0, "Intro".to_string()));
    assert!(bank_a.set(3, 64.0));
    assert!(bank_a.rename(3, "Drop\tfinal\\A".to_string()));
    assert!(bank_a.set(7, 122.5));
    let mut bank_b = HotCueBank::new();
    assert!(bank_b.set(2, 5.0));
    assert!(bank_b.rename(2, "Break".to_string()));
    save_hot_cues(&store, &track_a, &bank_a).expect("cycle 1 piste A");
    save_hot_cues(&store, &track_b, &bank_b).expect("cycle 1 piste B");
    assert_eq!(load_hot_cues(&store, &track_a), bank_a);
    assert_eq!(load_hot_cues(&store, &track_b), bank_b);

    // Cycle 2 : relecture après redémarrage, renommage, effacement et ajout.
    let mut bank_a = load_hot_cues(&store, &track_a);
    assert!(bank_a.rename(0, "Intro été".to_string()));
    assert!(bank_a.clear(3));
    assert!(bank_a.set(2, 33.25));
    assert!(bank_a.rename(2, "Build".to_string()));
    save_hot_cues(&store, &track_a, &bank_a).expect("cycle 2 piste A");
    let mut bank_b = load_hot_cues(&store, &track_b);
    assert!(bank_b.clear(2));
    assert!(bank_b.set(5, 7.5));
    assert!(bank_b.rename(5, "Reprise".to_string()));
    save_hot_cues(&store, &track_b, &bank_b).expect("cycle 2 piste B");
    assert_eq!(load_hot_cues(&store, &track_a), bank_a);
    assert_eq!(load_hot_cues(&store, &track_b), bank_b);

    // Cycle 3 : effacement complet de la piste A, piste B intacte.
    let mut bank_a = load_hot_cues(&store, &track_a);
    assert!(bank_a.clear(0));
    assert!(bank_a.clear(2));
    assert!(bank_a.clear(7));
    save_hot_cues(&store, &track_a, &bank_a).expect("cycle 3 piste A");
    let reloaded_a = load_hot_cues(&store, &track_a);
    assert_eq!(reloaded_a, HotCueBank::new());
    let reloaded_b = load_hot_cues(&store, &track_b);
    assert_eq!(reloaded_b, bank_b);
    assert_eq!(reloaded_b.get(5).expect("cue 5").name, "Reprise");

    let _ = fs::remove_dir_all(dir);
}
