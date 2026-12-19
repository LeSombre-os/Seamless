//! YouTube Music : OAuth 2.0 PKCE, jetons chiffrés libsodium, cache AES-GCM et `yt-dlp`.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use aes_gcm::aead::{Aead, AeadCore, KeyInit, OsRng};
use aes_gcm::Aes256Gcm;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use crypto_secretbox::XSalsa20Poly1305;
use rand::distributions::Alphanumeric;
use rand::Rng as _;
use rusqlite::{params, OptionalExtension};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::library::http::HttpTransport;
use crate::library::{Library, LibraryError};

/// Avertissement affiché avant toute connexion ou lecture YouTube Music.
pub const YOUTUBE_MUSIC_TERMS_WARNING: &str = "YouTube Music n'est pas affilié à Seamless. En vous connectant, vous acceptez les conditions d'utilisation de YouTube Music et de Google ; l'accès se fait uniquement avec votre compte et peut être révoqué à tout moment.";

/// Configuration d'une application OAuth 2.0 (Google par défaut).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OAuthConfig {
    /// Identifiant client OAuth.
    pub client_id: String,
    /// Secret client optionnel (applications installées).
    pub client_secret: Option<String>,
    /// URI de redirection déclarée.
    pub redirect_uri: String,
    /// Endpoint d'autorisation.
    pub auth_endpoint: String,
    /// Endpoint d'échange de jeton.
    pub token_endpoint: String,
    /// Portée demandée.
    pub scope: String,
}

impl OAuthConfig {
    /// Construit la configuration Google avec lecture seule YouTube Music.
    pub fn google(client_id: &str, client_secret: Option<&str>, redirect_uri: &str) -> Self {
        Self {
            client_id: client_id.to_string(),
            client_secret: client_secret.map(str::to_string),
            redirect_uri: redirect_uri.to_string(),
            auth_endpoint: "https://accounts.google.com/o/oauth2/v2/auth".to_string(),
            token_endpoint: "https://oauth2.googleapis.com/token".to_string(),
            scope: "https://www.googleapis.com/auth/youtube.readonly".to_string(),
        }
    }
}

/// Paire PKCE (verifier secret et challenge S256).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PkcePair {
    /// Secret aléatoire base64url sans remplissage.
    pub verifier: String,
    /// Empreinte SHA-256 base64url sans remplissage du verifier.
    pub challenge: String,
}

/// Jeton OAuth stocké et manipulé par l'application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OAuthToken {
    /// Jeton d'accès porteur.
    pub access_token: String,
    /// Jeton de rafraîchissement si fourni.
    pub refresh_token: Option<String>,
    /// Expiration en secondes Unix.
    pub expires_at: i64,
}

/// Résultat de recherche YouTube Music.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchResult {
    /// Identifiant vidéo YouTube.
    pub video_id: String,
    /// Titre affiché.
    pub title: String,
    /// Chaîne ou artiste.
    pub channel: String,
}

/// Résumé de playlist YouTube Music.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistSummary {
    /// Identifiant de la playlist.
    pub playlist_id: String,
    /// Titre de la playlist.
    pub title: String,
    /// Chaîne propriétaire.
    pub channel: String,
}

/// Exécute `yt-dlp` dans un sous-processus, sans passer par un shell.
pub trait YtDlpRunner: Send + Sync {
    /// Exécute `yt-dlp` avec des arguments séparés et renvoie sa sortie standard.
    fn run(&self, args: &[String]) -> Result<String, String>;
}

/// Lanceur réel de `yt-dlp` depuis un répertoire de travail temporaire.
#[derive(Debug, Clone)]
pub struct ProcessYtDlp {
    working_directory: PathBuf,
}

impl ProcessYtDlp {
    /// Utilise le répertoire de travail fourni.
    pub fn new(working_directory: PathBuf) -> Self {
        Self { working_directory }
    }
}

impl Default for ProcessYtDlp {
    fn default() -> Self {
        Self {
            working_directory: std::env::temp_dir(),
        }
    }
}

impl YtDlpRunner for ProcessYtDlp {
    fn run(&self, args: &[String]) -> Result<String, String> {
        let output = Command::new("yt-dlp")
            .args(args)
            .current_dir(&self.working_directory)
            .stdin(Stdio::null())
            .output()
            .map_err(|error| format!("lancement yt-dlp impossible : {error}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let first = stderr
                .lines()
                .find(|line| !line.trim().is_empty())
                .unwrap_or("échec yt-dlp");
            return Err(format!("yt-dlp ({}) : {first}", output.status));
        }
        String::from_utf8(output.stdout).map_err(|_| "sortie yt-dlp UTF-8 invalide".into())
    }
}

/// Génère une paire PKCE aléatoire pour le flux OAuth.
pub fn create_pkce_pair() -> PkcePair {
    let mut rng = rand::thread_rng();
    let verifier: String = (0..64)
        .map(|_| char::from(rng.sample(Alphanumeric)))
        .collect();
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    PkcePair {
        verifier,
        challenge,
    }
}

impl OAuthConfig {
    /// Construit l'URL d'autorisation Google avec PKCE, `state` et accès hors ligne.
    pub fn authorization_url(&self, pkce: &PkcePair, state: &str) -> String {
        let parameters = [
            ("response_type", "code".to_string()),
            ("client_id", self.client_id.clone()),
            ("redirect_uri", self.redirect_uri.clone()),
            ("scope", self.scope.clone()),
            ("code_challenge", pkce.challenge.clone()),
            ("code_challenge_method", "S256".to_string()),
            ("state", state.to_string()),
            ("access_type", "offline".to_string()),
            ("prompt", "consent".to_string()),
        ];
        let query = parameters
            .iter()
            .map(|(key, value)| format!("{key}={}", url_encode(value)))
            .collect::<Vec<_>>()
            .join("&");
        format!("{}?{query}", self.auth_endpoint.trim_end_matches('?'))
    }

    /// Échange un code d'autorisation contre un jeton d'accès.
    pub fn exchange_code(
        &self,
        http: &dyn HttpTransport,
        pkce: &PkcePair,
        code: &str,
    ) -> Result<OAuthToken, LibraryError> {
        let mut form = vec![
            ("grant_type", "authorization_code"),
            ("code", code),
            ("client_id", &self.client_id),
            ("redirect_uri", &self.redirect_uri),
            ("code_verifier", &pkce.verifier),
        ];
        if let Some(secret) = self.client_secret.as_deref() {
            form.push(("client_secret", secret));
        }
        let response = self.token_request(http, &form)?;
        parse_token_response(&response, None)
    }

    /// Rafraîchit un jeton d'accès à partir du jeton de rafraîchissement.
    pub fn refresh_access_token(
        &self,
        http: &dyn HttpTransport,
        refresh_token: &str,
    ) -> Result<OAuthToken, LibraryError> {
        let mut form = vec![
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
            ("client_id", &self.client_id),
        ];
        if let Some(secret) = self.client_secret.as_deref() {
            form.push(("client_secret", secret));
        }
        let response = self.token_request(http, &form)?;
        parse_token_response(&response, Some(refresh_token.to_string()))
    }

    fn token_request(
        &self,
        http: &dyn HttpTransport,
        form: &[(&str, &str)],
    ) -> Result<Vec<u8>, LibraryError> {
        let body = form
            .iter()
            .map(|(key, value)| format!("{key}={}", url_encode(value)))
            .collect::<Vec<_>>()
            .join("&");
        let response = http.request(
            "POST",
            &self.token_endpoint,
            &[("Content-Type", "application/x-www-form-urlencoded")],
            Some(body.as_bytes()),
        )?;
        if response.status != 200 {
            return Err(LibraryError::Network(format!(
                "échange OAuth HTTP {}",
                response.status
            )));
        }
        Ok(response.body)
    }
}

fn parse_token_response(
    body: &[u8],
    previous_refresh: Option<String>,
) -> Result<OAuthToken, LibraryError> {
    let value: Value = serde_json::from_slice(body)
        .map_err(|error| LibraryError::Network(format!("réponse OAuth JSON invalide : {error}")))?;
    let access_token = value
        .get("access_token")
        .and_then(Value::as_str)
        .filter(|token| !token.is_empty())
        .ok_or_else(|| LibraryError::Network("jeton OAuth sans access_token".into()))?
        .to_string();
    let refresh_token = value
        .get("refresh_token")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or(previous_refresh);
    let expires_in = value.get("expires_in").and_then(Value::as_u64).unwrap_or(0);
    let expires_at =
        now_unix_seconds().saturating_add(i64::try_from(expires_in).unwrap_or(i64::MAX));
    Ok(OAuthToken {
        access_token,
        refresh_token,
        expires_at,
    })
}

impl Library {
    /// Enregistre un jeton OAuth chiffré XSalsa20-Poly1305 (compatible libsodium).
    pub fn save_oauth_token(
        &self,
        provider: &str,
        token: &OAuthToken,
        key: &[u8; 32],
    ) -> Result<(), LibraryError> {
        if provider.trim().is_empty() {
            return Err(LibraryError::Format("fournisseur OAuth vide".into()));
        }
        let payload = serde_json::json!({
            "access_token": token.access_token,
            "refresh_token": token.refresh_token,
            "expires_at": token.expires_at,
        });
        let plaintext = serde_json::to_vec(&payload)
            .map_err(|error| LibraryError::Format(format!("jeton OAuth invalide : {error}")))?;
        let cipher = XSalsa20Poly1305::new_from_slice(key)
            .map_err(|_| LibraryError::Crypto("clé XSalsa20 invalide".into()))?;
        let mut rng = OsRng;
        let nonce = XSalsa20Poly1305::generate_nonce(&mut rng);
        let ciphertext = cipher
            .encrypt(&nonce, plaintext.as_slice())
            .map_err(|_| LibraryError::Crypto("chiffrement OAuth impossible".into()))?;
        self.connection.execute(
            "INSERT INTO oauth_tokens (provider, nonce, ciphertext, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(provider) DO UPDATE SET
                 nonce = excluded.nonce,
                 ciphertext = excluded.ciphertext,
                 updated_at = excluded.updated_at",
            params![
                provider,
                nonce.as_slice().to_vec(),
                ciphertext,
                now_unix_seconds()
            ],
        )?;
        Ok(())
    }

    /// Charge et déchiffre un jeton OAuth ; erreur si la clé ou les données sont altérées.
    pub fn load_oauth_token(
        &self,
        provider: &str,
        key: &[u8; 32],
    ) -> Result<Option<OAuthToken>, LibraryError> {
        let row: Option<(Vec<u8>, Vec<u8>)> = self
            .connection
            .query_row(
                "SELECT nonce, ciphertext FROM oauth_tokens WHERE provider = ?1",
                [provider],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((nonce_bytes, ciphertext)) = row else {
            return Ok(None);
        };
        if nonce_bytes.len() != 24 {
            return Err(LibraryError::Crypto("nonce OAuth invalide".into()));
        }
        let cipher = XSalsa20Poly1305::new_from_slice(key)
            .map_err(|_| LibraryError::Crypto("clé XSalsa20 invalide".into()))?;
        let nonce = crypto_secretbox::Nonce::from_slice(&nonce_bytes);
        let plaintext = cipher
            .decrypt(nonce, ciphertext.as_slice())
            .map_err(|_| LibraryError::Crypto("jeton OAuth corrompu ou clé invalide".into()))?;
        let value: Value = serde_json::from_slice(&plaintext)
            .map_err(|_| LibraryError::Crypto("contenu OAuth invalide".into()))?;
        let access_token = value
            .get("access_token")
            .and_then(Value::as_str)
            .ok_or_else(|| LibraryError::Crypto("jeton OAuth sans access_token".into()))?
            .to_string();
        Ok(Some(OAuthToken {
            access_token,
            refresh_token: value
                .get("refresh_token")
                .and_then(Value::as_str)
                .map(str::to_string),
            expires_at: value.get("expires_at").and_then(Value::as_i64).unwrap_or(0),
        }))
    }

    /// Chiffre et indexe une entrée de cache en AES-256-GCM.
    pub fn save_cache_entry(
        &self,
        cache_key: &str,
        plaintext: &[u8],
        key: &[u8; 32],
    ) -> Result<(), LibraryError> {
        if cache_key.trim().is_empty() {
            return Err(LibraryError::Format("clé de cache vide".into()));
        }
        let cipher = Aes256Gcm::new_from_slice(key)
            .map_err(|_| LibraryError::Crypto("clé AES invalide".into()))?;
        let mut rng = OsRng;
        let nonce = Aes256Gcm::generate_nonce(&mut rng);
        let ciphertext = cipher
            .encrypt(&nonce, plaintext)
            .map_err(|_| LibraryError::Crypto("chiffrement cache impossible".into()))?;
        self.connection.execute(
            "INSERT INTO cache_entries (cache_key, nonce, ciphertext, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(cache_key) DO UPDATE SET
                 nonce = excluded.nonce,
                 ciphertext = excluded.ciphertext,
                 updated_at = excluded.updated_at",
            params![
                cache_key,
                nonce.as_slice().to_vec(),
                ciphertext,
                now_unix_seconds()
            ],
        )?;
        Ok(())
    }

    /// Déchiffre une entrée de cache AES-256-GCM ; erreur si altérée ou mauvaise clé.
    pub fn load_cache_entry(
        &self,
        cache_key: &str,
        key: &[u8; 32],
    ) -> Result<Option<Vec<u8>>, LibraryError> {
        let row: Option<(Vec<u8>, Vec<u8>)> = self
            .connection
            .query_row(
                "SELECT nonce, ciphertext FROM cache_entries WHERE cache_key = ?1",
                [cache_key],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((nonce_bytes, ciphertext)) = row else {
            return Ok(None);
        };
        if nonce_bytes.len() != 12 {
            return Err(LibraryError::Crypto("nonce AES invalide".into()));
        }
        let cipher = Aes256Gcm::new_from_slice(key)
            .map_err(|_| LibraryError::Crypto("clé AES invalide".into()))?;
        let nonce = aes_gcm::Nonce::from_slice(&nonce_bytes);
        let plaintext = cipher
            .decrypt(nonce, ciphertext.as_slice())
            .map_err(|_| LibraryError::Crypto("cache corrompu ou clé invalide".into()))?;
        Ok(Some(plaintext))
    }
}

/// Client minimal YouTube Music Data API v3 et résolution de flux via `yt-dlp`.
pub struct YouTubeMusicClient<'a> {
    http: &'a dyn HttpTransport,
}

impl<'a> YouTubeMusicClient<'a> {
    /// Construit le client avec un transport HTTP.
    pub fn new(http: &'a dyn HttpTransport) -> Self {
        Self { http }
    }

    /// Recherche des vidéos musicales (1 à 50 résultats).
    pub fn search(
        &self,
        token: &OAuthToken,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SearchResult>, LibraryError> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let limit = limit.clamp(1, 50);
        let url = format!(
            "https://www.googleapis.com/youtube/v3/search?part=snippet&type=video&maxResults={limit}&q={}",
            url_encode(query)
        );
        let body = authorized_get(self.http, &url, &token.access_token, "recherche")?;
        let value: Value = serde_json::from_slice(&body).map_err(|error| {
            LibraryError::Network(format!("réponse YouTube invalide : {error}"))
        })?;
        let mut results = Vec::new();
        if let Some(items) = value.get("items").and_then(Value::as_array) {
            for item in items {
                let Some(video_id) = item
                    .get("id")
                    .and_then(|id| id.get("videoId"))
                    .and_then(Value::as_str)
                else {
                    continue;
                };
                let snippet = item.get("snippet");
                results.push(SearchResult {
                    video_id: video_id.to_string(),
                    title: snippet
                        .and_then(|snippet| snippet.get("title"))
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    channel: snippet
                        .and_then(|snippet| snippet.get("channelTitle"))
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                });
            }
        }
        Ok(results)
    }

    /// Liste les playlists du compte connecté.
    pub fn playlists(&self, token: &OAuthToken) -> Result<Vec<PlaylistSummary>, LibraryError> {
        let url =
            "https://www.googleapis.com/youtube/v3/playlists?part=snippet&mine=true&maxResults=50";
        let body = authorized_get(self.http, url, &token.access_token, "playlists")?;
        let value: Value = serde_json::from_slice(&body).map_err(|error| {
            LibraryError::Network(format!("réponse YouTube invalide : {error}"))
        })?;
        let mut results = Vec::new();
        if let Some(items) = value.get("items").and_then(Value::as_array) {
            for item in items {
                let Some(playlist_id) = item.get("id").and_then(Value::as_str) else {
                    continue;
                };
                let snippet = item.get("snippet");
                results.push(PlaylistSummary {
                    playlist_id: playlist_id.to_string(),
                    title: snippet
                        .and_then(|snippet| snippet.get("title"))
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    channel: snippet
                        .and_then(|snippet| snippet.get("channelTitle"))
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                });
            }
        }
        Ok(results)
    }

    /// Résout l'URL de flux audio d'une vidéo via `yt-dlp` (jamais dans le callback audio).
    pub fn resolve_stream(
        &self,
        runner: &dyn YtDlpRunner,
        video_id: &str,
    ) -> Result<String, LibraryError> {
        if video_id.is_empty()
            || video_id.starts_with('-')
            || !video_id.chars().all(|character| {
                character.is_ascii_alphanumeric() || character == '_' || character == '-'
            })
        {
            return Err(LibraryError::Format(format!(
                "identifiant vidéo invalide : {video_id}"
            )));
        }
        let args = vec![
            "--no-playlist".to_string(),
            "--no-warnings".to_string(),
            "--get-url".to_string(),
            "--format".to_string(),
            "bestaudio".to_string(),
            format!("https://music.youtube.com/watch?v={video_id}"),
        ];
        let stdout = runner
            .run(&args)
            .map_err(|error| LibraryError::Network(format!("yt-dlp : {error}")))?;
        let url = stdout
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .ok_or_else(|| LibraryError::Network("yt-dlp n'a renvoyé aucune URL".into()))?;
        if !url.starts_with("https://") && !url.starts_with("http://") {
            return Err(LibraryError::Network("URL de flux yt-dlp invalide".into()));
        }
        Ok(url.to_string())
    }
}

fn authorized_get(
    http: &dyn HttpTransport,
    url: &str,
    access_token: &str,
    label: &str,
) -> Result<Vec<u8>, LibraryError> {
    let authorization = format!("Bearer {access_token}");
    let response = http.request(
        "GET",
        url,
        &[
            ("Authorization", authorization.as_str()),
            ("Accept", "application/json"),
        ],
        None,
    )?;
    if response.status != 200 {
        return Err(LibraryError::Network(format!(
            "YouTube Music ({label}) HTTP {}",
            response.status
        )));
    }
    Ok(response.body)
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

fn now_unix_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::http::{HttpResponse, HttpTransport};
    use std::sync::Mutex;

    #[derive(Debug, Clone)]
    struct RecordedRequest {
        method: String,
        url: String,
        headers: Vec<(String, String)>,
        body: Option<Vec<u8>>,
    }

    struct MockHttp {
        responses: Mutex<Vec<HttpResponse>>,
        requests: Mutex<Vec<RecordedRequest>>,
    }

    impl MockHttp {
        fn new(responses: Vec<HttpResponse>) -> Self {
            Self {
                responses: Mutex::new(responses),
                requests: Mutex::new(Vec::new()),
            }
        }

        fn requests(&self) -> Vec<RecordedRequest> {
            self.requests.lock().unwrap().clone()
        }
    }

    impl HttpTransport for MockHttp {
        fn request(
            &self,
            method: &str,
            url: &str,
            headers: &[(&str, &str)],
            body: Option<&[u8]>,
        ) -> Result<HttpResponse, LibraryError> {
            self.requests.lock().unwrap().push(RecordedRequest {
                method: method.to_string(),
                url: url.to_string(),
                headers: headers
                    .iter()
                    .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
                    .collect(),
                body: body.map(|data| data.to_vec()),
            });
            let mut responses = self.responses.lock().unwrap();
            if responses.is_empty() {
                return Err(LibraryError::Network("pas de réponse mock".into()));
            }
            Ok(responses.remove(0))
        }
    }

    struct MockRunner {
        args: Mutex<Vec<Vec<String>>>,
        output: Result<String, String>,
    }

    impl YtDlpRunner for MockRunner {
        fn run(&self, args: &[String]) -> Result<String, String> {
            self.args.lock().unwrap().push(args.to_vec());
            self.output.clone()
        }
    }

    #[test]
    fn oauth_url_pkce_and_exchange() {
        assert!(YOUTUBE_MUSIC_TERMS_WARNING.contains("YouTube Music"));
        let pkce = create_pkce_pair();
        assert!((43..=128).contains(&pkce.verifier.len()));
        assert_eq!(pkce.challenge.len(), 43);
        assert_ne!(pkce, create_pkce_pair());
        let deterministic = PkcePair {
            verifier: "verifier-test".into(),
            challenge: URL_SAFE_NO_PAD.encode(Sha256::digest(b"verifier-test")),
        };
        let config = OAuthConfig::google("client-1", Some("secret-1"), "http://127.0.0.1/callback");
        let url = config.authorization_url(&deterministic, "state-42");
        assert!(url.starts_with("https://accounts.google.com/o/oauth2/v2/auth?"));
        assert!(url.contains("response_type=code"));
        assert!(url.contains("code_challenge_method=S256"));
        assert!(url.contains("state=state-42"));
        assert!(url.contains("redirect_uri=http%3A%2F%2F127.0.0.1%2Fcallback"));
        assert!(url.contains("access_type=offline"));

        let http = MockHttp::new(vec![HttpResponse {
            status: 200,
            body: br#"{"access_token":"acc","refresh_token":"ref","expires_in":3600}"#.to_vec(),
        }]);
        let token = config
            .exchange_code(&http, &deterministic, "code-xyz")
            .unwrap();
        assert_eq!(token.access_token, "acc");
        assert_eq!(token.refresh_token.as_deref(), Some("ref"));
        assert!(token.expires_at > now_unix_seconds());
        let requests = http.requests();
        assert_eq!(requests[0].method, "POST");
        assert_eq!(requests[0].url, "https://oauth2.googleapis.com/token");
        let body = String::from_utf8(requests[0].body.clone().unwrap()).unwrap();
        assert!(body.contains("grant_type=authorization_code"));
        assert!(body.contains("code=code-xyz"));
        assert!(body.contains("code_verifier=verifier-test"));
        assert!(body.contains("client_secret=secret-1"));

        let refresh_http = MockHttp::new(vec![HttpResponse {
            status: 200,
            body: br#"{"access_token":"acc2","expires_in":120}"#.to_vec(),
        }]);
        let refreshed = config.refresh_access_token(&refresh_http, "ref").unwrap();
        assert_eq!(refreshed.access_token, "acc2");
        assert_eq!(refreshed.refresh_token.as_deref(), Some("ref"));
        let failing = MockHttp::new(vec![HttpResponse {
            status: 401,
            body: Vec::new(),
        }]);
        assert!(matches!(
            config.exchange_code(&failing, &deterministic, "bad"),
            Err(LibraryError::Network(_))
        ));
    }

    #[test]
    fn oauth_tokens_are_encrypted_and_tamper_evident() {
        let library = Library::open_in_memory().unwrap();
        let key = [7_u8; 32];
        let token = OAuthToken {
            access_token: "access-secret".into(),
            refresh_token: Some("refresh-secret".into()),
            expires_at: 1234,
        };
        library.save_oauth_token("google", &token, &key).unwrap();
        assert_eq!(
            library.load_oauth_token("google", &key).unwrap(),
            Some(token.clone())
        );
        assert!(matches!(
            library.load_oauth_token("google", &[8_u8; 32]),
            Err(LibraryError::Crypto(_))
        ));
        library
            .connection
            .execute(
                "UPDATE oauth_tokens SET ciphertext = X'00' WHERE provider = 'google'",
                [],
            )
            .unwrap();
        assert!(matches!(
            library.load_oauth_token("google", &key),
            Err(LibraryError::Crypto(_))
        ));
        assert!(library.load_oauth_token("absent", &key).unwrap().is_none());
    }

    #[test]
    fn cache_is_encrypted_aes_gcm() {
        let library = Library::open_in_memory().unwrap();
        let key = [9_u8; 32];
        let plaintext = b"flux-audio-simule";
        library
            .save_cache_entry("track-1", plaintext, &key)
            .unwrap();
        assert_eq!(
            library.load_cache_entry("track-1", &key).unwrap(),
            Some(plaintext.to_vec())
        );
        let stored: Vec<u8> = library
            .connection
            .query_row(
                "SELECT ciphertext FROM cache_entries WHERE cache_key = 'track-1'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_ne!(stored, plaintext);
        assert!(matches!(
            library.load_cache_entry("track-1", &[1_u8; 32]),
            Err(LibraryError::Crypto(_))
        ));
        library
            .connection
            .execute(
                "UPDATE cache_entries SET ciphertext = X'00' WHERE cache_key = 'track-1'",
                [],
            )
            .unwrap();
        assert!(matches!(
            library.load_cache_entry("track-1", &key),
            Err(LibraryError::Crypto(_))
        ));
        assert!(library.load_cache_entry("absent", &key).unwrap().is_none());
    }

    #[test]
    fn search_playlists_and_stream_with_mocks() {
        let search_body = br#"{"items":[{"id":{"videoId":"vid123"},"snippet":{"title":"Titre","channelTitle":"Artiste"}}]}"#.to_vec();
        let playlists_body =
            br#"{"items":[{"id":"pl1","snippet":{"title":"Set du soir","channelTitle":"Moi"}}]}"#
                .to_vec();
        let http = MockHttp::new(vec![
            HttpResponse {
                status: 200,
                body: search_body,
            },
            HttpResponse {
                status: 200,
                body: playlists_body,
            },
        ]);
        let client = YouTubeMusicClient::new(&http);
        let token = OAuthToken {
            access_token: "jeton".into(),
            refresh_token: None,
            expires_at: 0,
        };
        let results = client.search(&token, "titre été", 5).unwrap();
        assert_eq!(
            results,
            vec![SearchResult {
                video_id: "vid123".into(),
                title: "Titre".into(),
                channel: "Artiste".into()
            }]
        );
        let playlists = client.playlists(&token).unwrap();
        assert_eq!(
            playlists,
            vec![PlaylistSummary {
                playlist_id: "pl1".into(),
                title: "Set du soir".into(),
                channel: "Moi".into()
            }]
        );
        let requests = http.requests();
        assert!(requests[0].url.contains("q=titre%20%C3%A9t%C3%A9"));
        assert_eq!(
            requests[0]
                .headers
                .iter()
                .find(|(key, _)| key == "Authorization")
                .map(|(_, value)| value.as_str()),
            Some("Bearer jeton")
        );
        assert!(requests[1].url.contains("playlists?part=snippet&mine=true"));
        assert!(client.search(&token, "x", 0).unwrap().is_empty());

        let runner = MockRunner {
            args: Mutex::new(Vec::new()),
            output: Ok("https://stream.example/audio\n".into()),
        };
        let stream = client.resolve_stream(&runner, "dQw4w9WgXcQ").unwrap();
        assert_eq!(stream, "https://stream.example/audio");
        let calls = runner.args.lock().unwrap();
        assert_eq!(calls[0][0], "--no-playlist");
        assert!(calls[0].contains(&"https://music.youtube.com/watch?v=dQw4w9WgXcQ".to_string()));
        assert!(client.resolve_stream(&runner, "-evil").is_err());
        assert!(client.resolve_stream(&runner, "bad/id").is_err());
    }
}
