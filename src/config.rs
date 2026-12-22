//! Chemins de configuration standard de l'OS et écriture atomique partagée.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Répertoire de configuration utilisateur standard pour Seamless.
///
/// Windows : `%APPDATA%/seamless`, macOS : `~/Library/Application Support/seamless`,
/// Linux : `$XDG_CONFIG_HOME/seamless` ou `~/.config/seamless`.
pub fn config_dir() -> Option<PathBuf> {
    let base = if cfg!(target_os = "windows") {
        std::env::var_os("APPDATA").map(PathBuf::from).or_else(|| {
            std::env::var_os("USERPROFILE")
                .map(|home| PathBuf::from(home).join("AppData").join("Roaming"))
        })
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|home| {
            PathBuf::from(home)
                .join("Library")
                .join("Application Support")
        })
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
    }?;
    Some(base.join("seamless"))
}

/// Écrit `bytes` dans un fichier temporaire voisin puis le renomme sur `path`.
///
/// Les répertoires parents sont créés si nécessaire ; en cas d'échec du
/// renommage, le fichier temporaire est supprimé.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)?;
    }
    let sequence = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temporary = path.with_extension(format!("{}-{sequence}.tmp", std::process::id()));
    fs::write(&temporary, bytes)?;
    fs::rename(&temporary, path).inspect_err(|_| {
        let _ = fs::remove_file(&temporary);
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_path(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        std::env::temp_dir().join(format!(
            "seamless-config-{label}-{}-{nanos}.json",
            std::process::id()
        ))
    }

    #[test]
    fn config_dir_points_to_seamless_directory() {
        if let Some(dir) = config_dir() {
            assert!(dir.ends_with("seamless"));
        }
    }

    #[test]
    fn atomic_write_creates_parents_and_replaces_existing_file() {
        let directory = temp_path("dir");
        let path = directory.join("nested").join("settings.json");
        write_atomic(&path, b"premier").expect("première écriture");
        assert_eq!(fs::read(&path).expect("lecture"), b"premier");
        write_atomic(&path, b"second").expect("remplacement");
        assert_eq!(fs::read(&path).expect("relecture"), b"second");
        let leftovers: Vec<_> = fs::read_dir(path.parent().expect("parent"))
            .expect("répertoire")
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty());
        let _ = fs::remove_dir_all(&directory);
    }
}
