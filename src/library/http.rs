//! Transport HTTP minimal, injectable pour les tests sans réseau.

use std::io::Read;
use std::time::Duration;

use crate::library::LibraryError;

/// Réponse HTTP brute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    /// Code de statut HTTP.
    pub status: u16,
    /// Corps de la réponse.
    pub body: Vec<u8>,
}

impl HttpResponse {
    /// Retourne le corps décodé en UTF-8 avec remplacement des octets invalides.
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// Client HTTP abstrait, remplaçable dans les tests.
pub trait HttpTransport: Send + Sync {
    /// Exécute une requête HTTP et renvoie le statut et le corps.
    fn request(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, &str)],
        body: Option<&[u8]>,
    ) -> Result<HttpResponse, LibraryError>;
}

/// Client HTTP réel basé sur `ureq` avec TLS.
#[derive(Debug, Clone)]
pub struct UreqHttp {
    agent: ureq::Agent,
}

impl Default for UreqHttp {
    fn default() -> Self {
        Self::new(30)
    }
}

impl UreqHttp {
    /// Crée un client avec un délai de lecture de `timeout_seconds`.
    pub fn new(timeout_seconds: u64) -> Self {
        let timeout = Duration::from_secs(timeout_seconds);
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(timeout)
            .timeout_read(timeout)
            .timeout_write(timeout)
            .build();
        Self { agent }
    }
}

impl HttpTransport for UreqHttp {
    fn request(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, &str)],
        body: Option<&[u8]>,
    ) -> Result<HttpResponse, LibraryError> {
        let mut request = self.agent.request(method, url);
        for (name, value) in headers {
            request = request.set(name, value);
        }
        let result = match body {
            Some(bytes) => request.send_bytes(bytes),
            None => request.call(),
        };
        match result {
            Ok(response) | Err(ureq::Error::Status(_, response)) => {
                let status = response.status();
                let mut response_body = Vec::new();
                response
                    .into_reader()
                    .read_to_end(&mut response_body)
                    .map_err(|error| LibraryError::Network(error.to_string()))?;
                Ok(HttpResponse {
                    status,
                    body: response_body,
                })
            }
            Err(ureq::Error::Transport(error)) => Err(LibraryError::Network(error.to_string())),
        }
    }
}
