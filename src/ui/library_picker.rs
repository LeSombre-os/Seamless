//! Sélection interne de fichiers audio et de dossiers pour l'import bibliothèque.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use eframe::egui;

use crate::library::import::is_audio_file;

/// Entrée affichée dans le sélecteur de bibliothèque.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PickerEntry {
    pub(crate) path: PathBuf,
    pub(crate) name: String,
    pub(crate) is_dir: bool,
}

/// Résultat d'une interaction avec la fenêtre de sélection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LibraryPickerOutcome {
    /// Fenêtre toujours ouverte.
    Open,
    /// Fenêtre fermée sans ajout.
    Close,
    /// Chemins choisis à ajouter au champ d'import.
    Add(Vec<PathBuf>),
}

/// Sélecteur modal interne pour fichiers audio et dossiers.
pub(crate) struct LibraryPicker {
    current_dir: PathBuf,
    entries: Vec<PickerEntry>,
    selected: BTreeSet<PathBuf>,
    error: Option<String>,
}

impl LibraryPicker {
    /// Ouvre le sélecteur dans `start_dir` (ou affiche l'erreur de lecture).
    pub(crate) fn open(start_dir: PathBuf) -> Self {
        let mut picker = Self {
            current_dir: start_dir,
            entries: Vec::new(),
            selected: BTreeSet::new(),
            error: None,
        };
        picker.refresh();
        picker
    }

    fn refresh(&mut self) {
        match list_entries(&self.current_dir) {
            Ok(entries) => {
                self.entries = entries;
                self.error = None;
            }
            Err(error) => {
                self.entries.clear();
                self.error = Some(error);
            }
        }
    }

    fn navigate(&mut self, dir: PathBuf) {
        self.current_dir = dir;
        self.refresh();
    }

    /// Affiche la fenêtre et retourne l'action demandée par l'utilisateur.
    pub(crate) fn show(&mut self, ctx: &egui::Context) -> LibraryPickerOutcome {
        let mut open = true;
        let mut navigate_to = None;
        let mut outcome = LibraryPickerOutcome::Open;
        egui::Window::new("Sélectionner des fichiers ou dossiers")
            .collapsible(false)
            .resizable(true)
            .default_width(620.0)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(format!(
                    "Dossier courant : {}",
                    self.current_dir.display()
                ));
                ui.horizontal(|ui| {
                    let parent = self
                        .current_dir
                        .parent()
                        .filter(|parent| !parent.as_os_str().is_empty())
                        .map(Path::to_path_buf);
                    if ui
                        .add_enabled(parent.is_some(), egui::Button::new("← Parent"))
                        .clicked()
                    {
                        navigate_to = parent;
                    }
                    if ui.button("Choisir ce dossier").clicked() {
                        outcome = LibraryPickerOutcome::Add(vec![self.current_dir.clone()]);
                    }
                    if ui.button("Fermer").clicked() {
                        outcome = LibraryPickerOutcome::Close;
                    }
                });
                ui.separator();
                if let Some(error) = &self.error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                ui.label(
                    "Cliquez sur un dossier pour l'ouvrir ; cochez des éléments puis « Ajouter la sélection ».",
                );
                egui::ScrollArea::vertical()
                    .max_height(360.0)
                    .show(ui, |ui| {
                        if self.entries.is_empty() && self.error.is_none() {
                            ui.label("Aucun dossier ni fichier audio dans ce dossier.");
                        }
                        let entries = self.entries.clone();
                        for entry in entries {
                            ui.push_id(&entry.path, |ui| {
                                ui.horizontal(|ui| {
                                    let mut checked = self.selected.contains(&entry.path);
                                    if entry.is_dir {
                                        if ui.button(entry.name.as_str()).clicked() {
                                            navigate_to = Some(entry.path.clone());
                                        }
                                        if ui
                                            .checkbox(&mut checked, "Inclure ce dossier")
                                            .changed()
                                        {
                                            if checked {
                                                self.selected.insert(entry.path.clone());
                                            } else {
                                                self.selected.remove(&entry.path);
                                            }
                                        }
                                    } else if ui
                                        .checkbox(&mut checked, entry.name.as_str())
                                        .changed()
                                    {
                                        if checked {
                                            self.selected.insert(entry.path.clone());
                                        } else {
                                            self.selected.remove(&entry.path);
                                        }
                                    }
                                });
                            });
                        }
                    });
                ui.separator();
                ui.horizontal(|ui| {
                    let count = self.selected.len();
                    if ui
                        .add_enabled(
                            count > 0,
                            egui::Button::new(format!("Ajouter la sélection ({count})")),
                        )
                        .clicked()
                    {
                        outcome = LibraryPickerOutcome::Add(
                            self.selected.iter().cloned().collect::<Vec<_>>(),
                        );
                    }
                    if ui.button("Tout désélectionner").clicked() {
                        self.selected.clear();
                    }
                });
            });
        if !open {
            return LibraryPickerOutcome::Close;
        }
        if let Some(dir) = navigate_to {
            self.navigate(dir);
            return LibraryPickerOutcome::Open;
        }
        outcome
    }
}

/// Découpe une liste de chemins saisis un par ligne, retire les guillemets
/// englobants et ignore les lignes vides et les doublons.
pub(crate) fn parse_import_paths(input: &str) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for line in input.lines() {
        let trimmed = line.trim();
        let unquoted = trimmed
            .strip_prefix('"')
            .and_then(|value| value.strip_suffix('"'))
            .or_else(|| {
                trimmed
                    .strip_prefix('\'')
                    .and_then(|value| value.strip_suffix('\''))
            })
            .unwrap_or(trimmed)
            .trim();
        if unquoted.is_empty() {
            continue;
        }
        let path = PathBuf::from(unquoted);
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    paths
}

/// Fusionne les chemins existants et les ajouts du sélecteur sans doublon.
pub(crate) fn merge_import_paths(existing: &str, additions: &[PathBuf]) -> String {
    let mut paths = parse_import_paths(existing);
    for path in additions {
        if !path.as_os_str().is_empty() && !paths.contains(path) {
            paths.push(path.clone());
        }
    }
    paths
        .iter()
        .map(|path| path.display().to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Choisit le dossier d'ouverture du sélecteur à partir du champ d'import.
pub(crate) fn picker_start_dir(import_text: &str) -> PathBuf {
    for path in parse_import_paths(import_text) {
        if path.is_dir() {
            return path;
        }
        if path.is_file() {
            if let Some(parent) = path.parent().filter(|parent| parent.is_dir()) {
                return parent.to_path_buf();
            }
        }
    }
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .filter(|path| path.is_dir())
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."))
}

fn list_entries(dir: &Path) -> Result<Vec<PickerEntry>, String> {
    let read_dir =
        fs::read_dir(dir).map_err(|error| format!("Lecture du dossier impossible : {error}"))?;
    let mut entries = Vec::new();
    for item in read_dir.flatten() {
        let path = item.path();
        let is_dir = path.is_dir();
        if !is_dir && !(path.is_file() && is_audio_file(&path)) {
            continue;
        }
        let name = item.file_name().to_string_lossy().into_owned();
        entries.push(PickerEntry { path, name, is_dir });
    }
    entries.sort_by(|left, right| {
        right
            .is_dir
            .cmp(&left.is_dir)
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
            .then_with(|| left.name.cmp(&right.name))
    });
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    fn temp_picker_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("horloge")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "seamless-picker-{label}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("dossier temporaire");
        dir
    }

    #[test]
    fn parse_import_paths_ignores_blanks_and_strips_quotes() {
        let input = "  C:\\Music\\a.mp3 \r\n\r\n\"/tmp/My Track.flac\"\n'/tmp/folder'\nC:\\Music\\a.mp3\nC:\\Music\\b.wav\n";
        let paths = parse_import_paths(input);
        assert_eq!(
            paths,
            vec![
                PathBuf::from("C:\\Music\\a.mp3"),
                PathBuf::from("/tmp/My Track.flac"),
                PathBuf::from("/tmp/folder"),
                PathBuf::from("C:\\Music\\b.wav"),
            ]
        );
    }

    #[test]
    fn merge_import_paths_appends_without_duplicates() {
        let existing = "C:\\a.mp3\n\"C:\\b.flac\"\n";
        let merged = merge_import_paths(
            existing,
            &[
                PathBuf::from("C:\\b.flac"),
                PathBuf::from("C:\\Dossier"),
                PathBuf::new(),
            ],
        );
        assert_eq!(merged, "C:\\a.mp3\nC:\\b.flac\nC:\\Dossier");
    }

    #[test]
    fn picker_start_dir_uses_existing_dir_or_file_parent() {
        let root = temp_picker_dir("start");
        let file = root.join("My Track.mp3");
        fs::write(&file, b"audio").expect("fichier");
        assert_eq!(picker_start_dir(root.to_string_lossy().as_ref()), root);
        let quoted_file = format!("\"{}\"", file.display());
        assert_eq!(picker_start_dir(&quoted_file), root);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn list_entries_filters_audio_and_sorts_dirs_first() {
        let root = temp_picker_dir("entries");
        fs::create_dir(root.join("zeta")).expect("dossier");
        fs::create_dir(root.join("Alpha")).expect("dossier");
        fs::write(root.join("song.mp3"), b"x").expect("fichier");
        fs::write(root.join("track.WAV"), b"x").expect("fichier");
        fs::write(root.join("notes.txt"), b"x").expect("fichier");

        let entries = list_entries(&root).expect("listing");
        let names: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
        assert_eq!(names, vec!["Alpha", "zeta", "song.mp3", "track.WAV"]);
        assert!(entries[0].is_dir);
        assert!(entries[1].is_dir);
        assert!(!entries[2].is_dir);
        assert_eq!(entries[2].path, root.join("song.mp3"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn list_entries_reports_missing_directory() {
        let root = temp_picker_dir("missing");
        let missing = root.join("absent");
        assert!(list_entries(&missing).is_err());
        let _ = fs::remove_dir_all(&root);
    }
}
