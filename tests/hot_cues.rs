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
