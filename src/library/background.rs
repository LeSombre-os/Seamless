//! Import de bibliothèque en arrière-plan : scan des chemins et import SQLite par lots.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;

use super::import::{collect_audio_files, is_audio_file, ImportReport};
use super::{Library, LibraryError};

const IMPORT_BATCH_SIZE: usize = 32;

/// Progression d'un import en arrière-plan.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportProgress {
    /// Fichiers audio déjà analysés.
    pub scanned: usize,
    /// Nombre total de fichiers audio découverts.
    pub total: usize,
    /// Pistes ajoutées jusqu'ici.
    pub imported: usize,
    /// Doublons ignorés jusqu'ici.
    pub duplicates: usize,
    /// Échecs constatés jusqu'ici (chemins invalides, fichiers illisibles).
    pub failed: usize,
}

/// Message envoyé par le worker d'import en arrière-plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportUpdate {
    /// Avancement courant de l'import.
    Progress(ImportProgress),
    /// Import terminé, avec le rapport agrégé.
    Finished(ImportReport),
    /// Échec global (ouverture SQLite, worker interrompu).
    Failed(String),
}

/// Handle non bloquant sur un import en arrière-plan.
///
/// Le worker ouvre sa propre connexion SQLite sur le fichier de la base ;
/// l'appelant continue d'utiliser sa connexion pour l'interface.
pub struct BackgroundImporter {
    receiver: Receiver<ImportUpdate>,
}

impl BackgroundImporter {
    /// Démarre le scan et l'import en arrière-plan des fichiers et dossiers donnés.
    pub fn spawn(database_path: PathBuf, paths: Vec<PathBuf>) -> Self {
        let (sender, receiver) = mpsc::channel();
        let worker_sender = sender.clone();
        if let Err(error) = thread::Builder::new()
            .name("seamless-library-import".to_string())
            .spawn(move || {
                let update = match run_import(&database_path, &paths, &worker_sender) {
                    Ok(report) => ImportUpdate::Finished(report),
                    Err(error) => ImportUpdate::Failed(error.to_string()),
                };
                let _ = worker_sender.send(update);
            })
        {
            let _ = sender.send(ImportUpdate::Failed(format!(
                "démarrage du worker d'import : {error}"
            )));
        }
        Self { receiver }
    }

    /// Dépile le prochain message sans bloquer ; `None` si l'import progresse encore.
    ///
    /// Après `Finished` ou `Failed`, le handle doit être abandonné : une
    /// déconnexion du worker produit un `Failed` répété.
    pub fn try_recv(&self) -> Option<ImportUpdate> {
        match self.receiver.try_recv() {
            Ok(update) => Some(update),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(ImportUpdate::Failed(
                "worker d'import interrompu".to_string(),
            )),
        }
    }
}

fn run_import(
    database_path: &Path,
    paths: &[PathBuf],
    sender: &Sender<ImportUpdate>,
) -> Result<ImportReport, LibraryError> {
    let mut library = Library::open(database_path)?;
    let mut report = ImportReport::default();
    let mut files = Vec::new();
    let mut rejected = Vec::new();
    for path in paths {
        if path.is_dir() {
            match collect_audio_files(path) {
                Ok(mut found) => files.append(&mut found),
                Err(error) => rejected.push(format!("{} : {error}", path.display())),
            }
        } else if !path.exists() {
            rejected.push(format!("{} : chemin introuvable", path.display()));
        } else if is_audio_file(path) {
            files.push(path.clone());
        } else {
            rejected.push(format!("{} : fichier non audio ignoré", path.display()));
        }
    }
    for error in rejected {
        report.failed += 1;
        report.errors.push(error);
    }

    let total = files.len();
    let _ = sender.send(ImportUpdate::Progress(ImportProgress {
        total,
        failed: report.failed,
        ..ImportProgress::default()
    }));
    for chunk in files.chunks(IMPORT_BATCH_SIZE) {
        let batch = library.import_files(chunk)?;
        report.scanned += batch.scanned;
        report.imported += batch.imported;
        report.duplicates += batch.duplicates;
        report.failed += batch.failed;
        report.errors.extend(batch.errors);
        report.warnings.extend(batch.warnings);
        let _ = sender.send(ImportUpdate::Progress(ImportProgress {
            scanned: report.scanned,
            total,
            imported: report.imported,
            duplicates: report.duplicates,
            failed: report.failed,
        }));
    }
    Ok(report)
}
