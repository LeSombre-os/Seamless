//! Import massif de la bibliothèque : hachage parallèle, ID3, doublons et pochettes.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, OptionalExtension};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::http::HttpTransport;
use super::id3::{read_id3v2, CoverArt};
use super::{Library, LibraryError};

const AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "flac", "wav", "wave", "aiff", "aif", "ogg", "oga", "m4a", "mp4", "opus", "aac",
];

/// Rapport d'un import de fichiers dans la bibliothèque.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportReport {
    /// Nombre de fichiers audio examinés.
    pub scanned: usize,
    /// Nombre de pistes ajoutées.
    pub imported: usize,
    /// Nombre de doublons ignorés (chemin, empreinte SHA-256 ou artiste/titre).
    pub duplicates: usize,
    /// Nombre de fichiers illisibles ou non importables.
    pub failed: usize,
    /// Messages d'erreur par fichier.
    pub errors: Vec<String>,
    /// Avertissements non bloquants (pochette, métadonnées).
    pub warnings: Vec<String>,
}

/// Fournisseur de pochette en ligne ; toute erreur est non bloquante à l'import.
pub trait CoverArtProvider: Send + Sync {
    /// Cherche une pochette ; `Ok(None)` signifie aucune pochette trouvée.
    fn fetch_cover(&self, artist: &str, title: &str) -> Result<Option<(String, Vec<u8>)>, String>;
}

/// Recherche de pochette via MusicBrainz puis Cover Art Archive.
pub struct MusicBrainzCoverProvider<'a> {
    http: &'a dyn HttpTransport,
    user_agent: String,
}

impl<'a> MusicBrainzCoverProvider<'a> {
    /// Construit le fournisseur avec un agent HTTP et un User-Agent descriptif.
    pub fn new(http: &'a dyn HttpTransport, user_agent: &str) -> Self {
        Self {
            http,
            user_agent: user_agent.to_string(),
        }
    }
}

impl CoverArtProvider for MusicBrainzCoverProvider<'_> {
    fn fetch_cover(&self, artist: &str, title: &str) -> Result<Option<(String, Vec<u8>)>, String> {
        let query = format!(
            "recording:{} AND artist:{}",
            escape_query(title),
            escape_query(artist)
        );
        let search_url = format!(
            "https://musicbrainz.org/ws/2/recording?query={}&fmt=json&limit=1",
            url_encode(&query)
        );
        let (status, body) = http_get(self.http, &search_url, &self.user_agent)?;
        if status != 200 {
            return Err(format!("MusicBrainz a répondu HTTP {status}"));
        }
        let json: Value = serde_json::from_slice(&body)
            .map_err(|error| format!("JSON MusicBrainz invalide : {error}"))?;
        let Some(release_id) = json
            .get("recordings")
            .and_then(Value::as_array)
            .and_then(|recordings| recordings.first())
            .and_then(|recording| recording.get("releases"))
            .and_then(Value::as_array)
            .and_then(|releases| releases.first())
            .and_then(|release| release.get("id"))
            .and_then(Value::as_str)
        else {
            return Ok(None);
        };
        let cover_url = format!("https://coverartarchive.org/release/{release_id}/front");
        let (status, body) = http_get(self.http, &cover_url, &self.user_agent)?;
        if status == 404 {
            return Ok(None);
        }
        if status != 200 || body.is_empty() {
            return Err(format!("Cover Art Archive a répondu HTTP {status}"));
        }
        Ok(Some((guess_image_mime(&body).to_string(), body)))
    }
}

fn http_get(
    http: &dyn HttpTransport,
    url: &str,
    user_agent: &str,
) -> Result<(u16, Vec<u8>), String> {
    let response = http
        .request("GET", url, &[("User-Agent", user_agent)], None)
        .map_err(|error| error.to_string())?;
    Ok((response.status, response.body))
}

fn escape_query(value: &str) -> String {
    value.replace(['"', '\\'], " ")
}

fn guess_image_mime(data: &[u8]) -> &'static str {
    if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if data.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else if data.starts_with(b"GIF8") {
        "image/gif"
    } else if data.len() >= 12 && &data[0..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        "image/webp"
    } else {
        "application/octet-stream"
    }
}

fn url_encode(input: &str) -> String {
    let mut encoded = String::new();
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

struct FileScan {
    path_key: String,
    title: String,
    artist: String,
    album: String,
    file_hash: String,
    cover: Option<(String, Vec<u8>)>,
}

impl Library {
    /// Importe des fichiers audio : hachage et ID3 en parallèle, insertion SQLite séquentielle.
    pub fn import_files(&mut self, paths: &[PathBuf]) -> Result<ImportReport, LibraryError> {
        self.import_files_with_covers(paths, None)
    }

    /// Importe des fichiers audio avec un fournisseur de pochettes optionnel et fail-safe.
    pub fn import_files_with_covers(
        &mut self,
        paths: &[PathBuf],
        covers: Option<&dyn CoverArtProvider>,
    ) -> Result<ImportReport, LibraryError> {
        let mut report = ImportReport {
            scanned: paths.len(),
            ..ImportReport::default()
        };
        if paths.is_empty() {
            return Ok(report);
        }
        let workers = std::thread::available_parallelism()
            .map_or(1, |count| count.get())
            .min(paths.len())
            .max(1);
        let chunk_size = paths.len().div_ceil(workers);
        let mut scans = Vec::with_capacity(paths.len());
        std::thread::scope(|scope| {
            let handles: Vec<_> = paths
                .chunks(chunk_size)
                .map(|chunk| {
                    scope.spawn(move || {
                        chunk
                            .iter()
                            .map(|path| (path.clone(), scan_file(path)))
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            for handle in handles {
                match handle.join() {
                    Ok(results) => scans.extend(results),
                    Err(_) => {
                        report.failed += chunk_size.min(paths.len());
                        report.errors.push("worker d'import interrompu".into());
                    }
                }
            }
        });

        let transaction = self.connection.transaction()?;
        let now = now_unix_seconds();
        for (path, outcome) in scans {
            let scan = match outcome {
                Ok(scan) => scan,
                Err(error) => {
                    report.failed += 1;
                    report.errors.push(format!("{} : {error}", path.display()));
                    continue;
                }
            };
            let duplicate: Option<i64> = transaction
                .query_row(
                    "SELECT id FROM tracks
                     WHERE path = ?1 OR file_hash = ?2
                        OR (trim(artist) <> '' AND trim(title) <> ''
                            AND lower(trim(artist)) = lower(?3)
                            AND lower(trim(title)) = lower(?4))
                     LIMIT 1",
                    params![scan.path_key, scan.file_hash, scan.artist, scan.title],
                    |row| row.get(0),
                )
                .optional()?;
            if duplicate.is_some() {
                report.duplicates += 1;
                continue;
            }
            transaction.execute(
                "INSERT INTO tracks
                 (path, title, artist, album, file_hash, added_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
                params![
                    scan.path_key,
                    scan.title,
                    scan.artist,
                    scan.album,
                    scan.file_hash,
                    now
                ],
            )?;
            let track_id = transaction.last_insert_rowid();
            let mut cover = scan.cover;
            if cover.is_none() {
                if let Some(provider) = covers {
                    if !scan.artist.is_empty() && !scan.title.is_empty() {
                        match provider.fetch_cover(&scan.artist, &scan.title) {
                            Ok(found) => cover = found,
                            Err(error) => report
                                .warnings
                                .push(format!("{} : pochette ignorée : {error}", path.display())),
                        }
                    }
                }
            }
            if let Some((mime, data)) = cover {
                if let Err(error) = transaction.execute(
                    "INSERT INTO covers (track_id, mime, data) VALUES (?1, ?2, ?3)
                     ON CONFLICT(track_id) DO UPDATE SET mime = excluded.mime, data = excluded.data",
                    params![track_id, mime, data],
                ) {
                    report
                        .warnings
                        .push(format!("{} : pochette non enregistrée : {error}", path.display()));
                }
            }
            report.imported += 1;
        }
        transaction.commit()?;
        Ok(report)
    }

    /// Importe récursivement les fichiers audio d'un répertoire.
    pub fn import_directory(&mut self, root: &Path) -> Result<ImportReport, LibraryError> {
        self.import_directory_with_covers(root, None)
    }

    /// Importe récursivement un répertoire avec un fournisseur de pochettes optionnel.
    pub fn import_directory_with_covers(
        &mut self,
        root: &Path,
        covers: Option<&dyn CoverArtProvider>,
    ) -> Result<ImportReport, LibraryError> {
        let files = collect_audio_files(root)?;
        self.import_files_with_covers(&files, covers)
    }
}

/// Dossier audio collecté récursivement pour l'import.
pub(crate) fn collect_audio_files(root: &Path) -> Result<Vec<PathBuf>, LibraryError> {
    let mut files = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(&directory)? {
            let entry = entry?;
            let file_type = entry.file_type()?;
            let path = entry.path();
            if file_type.is_dir() {
                pending.push(path);
            } else if file_type.is_file() && is_audio_file(&path) {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

/// Indique si l'extension du chemin correspond à un format audio importable.
pub(crate) fn is_audio_file(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            AUDIO_EXTENSIONS
                .iter()
                .any(|candidate| candidate.eq_ignore_ascii_case(extension))
        })
}

fn scan_file(path: &Path) -> Result<FileScan, String> {
    let file_hash = sha256_file(path)?;
    let tag = read_id3v2(path).ok().flatten();
    let fallback_title = path
        .file_stem()
        .map(|name| name.to_string_lossy().trim().to_string())
        .unwrap_or_default();
    let cover = tag
        .as_ref()
        .and_then(|tag| tag.cover.clone())
        .map(|CoverArt { mime, data }| (mime, data));
    let title = tag
        .as_ref()
        .and_then(|tag| tag.title.clone())
        .filter(|value| !value.trim().is_empty())
        .unwrap_or(fallback_title);
    let artist = tag
        .as_ref()
        .and_then(|tag| tag.artist.clone())
        .unwrap_or_default()
        .trim()
        .to_string();
    let album = tag
        .as_ref()
        .and_then(|tag| tag.album.clone())
        .unwrap_or_default()
        .trim()
        .to_string();
    Ok(FileScan {
        path_key: path_key(path),
        title: title.trim().to_string(),
        artist,
        album,
        file_hash,
        cover,
    })
}

fn path_key(path: &Path) -> String {
    fs::canonicalize(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(|error| format!("lecture impossible : {error}"))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 16 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|error| format!("lecture impossible : {error}"))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let digest = hasher.finalize();
    Ok(digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>())
}

fn now_unix_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::http::HttpResponse;
    use crate::library::id3::{write_id3v2, Id3Tag};
    use std::sync::Mutex;

    struct MockHttp {
        responses: Mutex<Vec<HttpResponse>>,
        requests: Mutex<Vec<String>>,
    }

    impl HttpTransport for MockHttp {
        fn request(
            &self,
            _method: &str,
            url: &str,
            _headers: &[(&str, &str)],
            _body: Option<&[u8]>,
        ) -> Result<HttpResponse, LibraryError> {
            self.requests.lock().unwrap().push(url.to_string());
            let mut responses = self.responses.lock().unwrap();
            if responses.is_empty() {
                return Err(LibraryError::Network("pas de réponse simulée".into()));
            }
            Ok(responses.remove(0))
        }
    }

    fn temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        let directory = std::env::temp_dir().join(format!(
            "seamless-import-{label}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&directory).unwrap();
        directory
    }

    fn tagged_track(path: &Path, title: &str, artist: &str) {
        fs::write(path, b"FAKE-AUDIO-DATA").unwrap();
        write_id3v2(
            path,
            &Id3Tag {
                title: Some(title.into()),
                artist: Some(artist.into()),
                album: Some("Album".into()),
                cover: None,
            },
        )
        .unwrap();
    }

    #[test]
    fn imports_files_extracts_id3_and_skips_duplicates() {
        let directory = temp_dir("dedup");
        let first = directory.join("first.mp3");
        let copy = directory.join("copy.mp3");
        let text = directory.join("notes.txt");
        fs::write(&first, b"AUDIO-IDENTIQUE").unwrap();
        write_id3v2(
            &first,
            &Id3Tag {
                title: Some("Titre été".into()),
                artist: Some("Artiste".into()),
                album: Some("Album".into()),
                cover: Some(CoverArt {
                    mime: "image/png".into(),
                    data: vec![1, 2, 3],
                }),
            },
        )
        .unwrap();
        fs::copy(&first, &copy).unwrap();
        fs::write(&text, b"pas audio").unwrap();

        let mut library = Library::open_in_memory().unwrap();
        let report = library.import_directory(&directory).unwrap();
        assert_eq!(report.scanned, 2);
        assert_eq!(report.imported, 1);
        assert_eq!(report.duplicates, 1);
        assert_eq!(report.failed, 0);
        let tracks = library.list_tracks().unwrap();
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].title, "Titre été");
        assert_eq!(tracks[0].artist, "Artiste");
        assert_eq!(
            library.load_cover(tracks[0].id).unwrap(),
            Some(("image/png".into(), vec![1, 2, 3]))
        );

        let again = library.import_directory(&directory).unwrap();
        assert_eq!(again.imported, 0);
        assert_eq!(again.duplicates, 2);
        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn cover_provider_failure_is_fail_safe() {
        struct Failing;
        impl CoverArtProvider for Failing {
            fn fetch_cover(&self, _: &str, _: &str) -> Result<Option<(String, Vec<u8>)>, String> {
                Err("réseau indisponible".into())
            }
        }
        let directory = temp_dir("covers-fail");
        let path = directory.join("track.mp3");
        tagged_track(&path, "Titre", "Artiste");
        let mut library = Library::open_in_memory().unwrap();
        let report = library
            .import_files_with_covers(&[path], Some(&Failing))
            .unwrap();
        assert_eq!(report.imported, 1);
        assert_eq!(report.failed, 0);
        assert_eq!(report.warnings.len(), 1);
        assert!(report.warnings[0].contains("pochette ignorée"));
        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn musicbrainz_provider_fetches_cover_art_with_mock() {
        let http = MockHttp {
            responses: Mutex::new(vec![
                HttpResponse {
                    status: 200,
                    body: br#"{"recordings":[{"releases":[{"id":"release-1"}]}]}"#.to_vec(),
                },
                HttpResponse {
                    status: 200,
                    body: vec![0x89, b'P', b'N', b'G', 1, 2],
                },
            ]),
            requests: Mutex::new(Vec::new()),
        };
        let provider = MusicBrainzCoverProvider::new(&http, "Seamless/0.1 (test)");
        let cover = provider
            .fetch_cover("Artiste", "Titre été")
            .unwrap()
            .unwrap();
        assert_eq!(cover.0, "image/png");
        assert_eq!(cover.1, vec![0x89, b'P', b'N', b'G', 1, 2]);
        let requests = http.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        assert!(requests[0].starts_with("https://musicbrainz.org/ws/2/recording?query="));
        assert!(requests[1].ends_with("/release/release-1/front"));
    }

    #[test]
    fn imports_many_files_with_parallel_scan() {
        let directory = temp_dir("many");
        let mut paths = Vec::new();
        for index in 0..40 {
            let path = directory.join(format!("track-{index:02}.wav"));
            fs::write(&path, format!("audio-{index}")).unwrap();
            paths.push(path);
        }
        let mut library = Library::open_in_memory().unwrap();
        let report = library.import_files(&paths).unwrap();
        assert_eq!(report.scanned, 40);
        assert_eq!(report.imported, 40);
        assert_eq!(report.failed, 0);
        assert_eq!(library.list_tracks().unwrap().len(), 40);
        let _ = fs::remove_dir_all(&directory);
    }
}
