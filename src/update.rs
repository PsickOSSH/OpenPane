//! Mises à jour : on lit la dernière publication (« release ») du dépôt GitHub et on la compare à
//! la version en cours. Rien n'est téléchargé ni installé sans un clic.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::Duration;

use eframe::egui;

use crate::i18n::tr;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const HOST: &str = "api.github.com";
const LATEST: &str = "/repos/PsickOSSH/OpenPane/releases/latest";
/// Seules les adresses du dépôt sont ouvertes dans le navigateur.
const TRUSTED: &str = "https://github.com/PsickOSSH/OpenPane/";

#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub version: String,
    pub notes: String,
    /// Installateur, ou à défaut la page de la publication.
    pub download: String,
}

#[derive(Default)]
pub struct Updates {
    waiting: Option<Receiver<Result<Release, String>>>,
    /// La personne l'a demandé : on répond même s'il n'y a rien de neuf.
    asked: bool,
    /// Réponse à montrer dès qu'aucune autre fenêtre n'est ouverte.
    pub ready: Option<Result<Release, String>>,
}

impl Updates {
    pub fn check(&mut self, ctx: &egui::Context, asked: bool) {
        self.asked |= asked;
        if self.waiting.is_some() {
            return;
        }
        let (send, receive) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = send.send(latest());
            ctx.request_repaint();
        });
        self.waiting = Some(receive);
    }

    pub fn poll(&mut self) {
        let Some(waiting) = &self.waiting else { return };
        let answer = match waiting.try_recv() {
            Ok(a) => a,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(tr("La vérification a échoué").to_string()),
        };
        self.waiting = None;
        let worth = std::mem::take(&mut self.asked) || answer.as_ref().is_ok_and(|r| newer(&r.version, VERSION));
        if worth {
            self.ready = Some(answer);
        }
    }
}

/// « v0.10.0 » est plus récent que « 0.9.1 ».
pub fn newer(candidate: &str, current: &str) -> bool {
    let parts = |v: &str| {
        let mut n: Vec<u64> = v.trim_start_matches(['v', 'V']).split(['.', '-']).map_while(|p| p.parse().ok()).collect();
        n.resize(3, 0);
        n
    };
    parts(candidate) > parts(current)
}

fn latest() -> Result<Release, String> {
    let fail = |e: &dyn std::fmt::Display| tf!("Impossible de joindre GitHub : {e}");
    let address = (HOST, 443).to_socket_addrs().map_err(|e| fail(&e))?.next().ok_or_else(|| fail(&HOST))?;
    let wait = Duration::from_secs(10);
    let tcp = TcpStream::connect_timeout(&address, wait).map_err(|e| fail(&e))?;
    tcp.set_read_timeout(Some(wait)).map_err(|e| fail(&e))?;
    tcp.set_write_timeout(Some(wait)).map_err(|e| fail(&e))?;
    let connector = native_tls::TlsConnector::new().map_err(|e| fail(&e))?;
    let mut tls = connector.connect(HOST, tcp).map_err(|e| fail(&e))?;
    // HTTP 1.0 : la réponse arrive d'un bloc, puis la connexion se ferme. Rien d'autre que le
    // nom de l'application n'est envoyé.
    let request = format!("GET {LATEST} HTTP/1.0\r\nHost: {HOST}\r\nUser-Agent: OpenPane\r\nAccept: application/vnd.github+json\r\n\r\n");
    tls.write_all(request.as_bytes()).map_err(|e| fail(&e))?;
    let mut answer = Vec::new();
    let read = tls.take(2 << 20).read_to_end(&mut answer);
    if answer.is_empty() {
        read.map_err(|e| fail(&e))?;
    }
    parse(&answer)
}

fn parse(answer: &[u8]) -> Result<Release, String> {
    let text = String::from_utf8_lossy(answer);
    let (head, body) = text.split_once("\r\n\r\n").ok_or_else(|| tr("Réponse de GitHub illisible").to_string())?;
    let status = head.split_whitespace().nth(1).unwrap_or("");
    if status == "404" {
        return Err(tr("Aucune version publiée pour le moment").to_string());
    }
    if status != "200" {
        return Err(tf!("GitHub a refusé la demande (code {status})"));
    }
    let json: serde_json::Value = serde_json::from_str(body).map_err(|_| tr("Réponse de GitHub illisible").to_string())?;
    let version = json["tag_name"].as_str().ok_or_else(|| tr("Réponse de GitHub illisible").to_string())?;
    let trusted = |v: &serde_json::Value| v.as_str().filter(|u| u.starts_with(TRUSTED)).map(String::from);
    let installer = json["assets"].as_array().and_then(|assets| {
        assets.iter().filter_map(|a| trusted(&a["browser_download_url"])).find(|u| u.to_lowercase().ends_with(".exe"))
    });
    let download = installer.or_else(|| trusted(&json["html_url"])).unwrap_or_else(|| format!("{TRUSTED}releases"));
    Ok(Release {
        version: version.trim_start_matches(['v', 'V']).to_string(),
        notes: json["body"].as_str().unwrap_or("").replace("\r\n", "\n").trim().to_string(),
        download,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions() {
        assert!(newer("v0.2.0", "0.1.0"));
        assert!(newer("0.10.0", "0.9.9"));
        assert!(!newer("v0.1.0", "0.1.0"));
        assert!(!newer("0.1", "0.2.0"));
    }

    #[test]
    fn reads_a_release() {
        let json = r#"{"tag_name":"v0.3.0","body":"- un\r\n- deux","html_url":"https://github.com/PsickOSSH/OpenPane/releases/tag/v0.3.0",
            "assets":[{"browser_download_url":"https://github.com/PsickOSSH/OpenPane/releases/download/v0.3.0/Setup.exe"}]}"#;
        let found = parse(format!("HTTP/1.1 200 OK\r\nX: y\r\n\r\n{json}").as_bytes()).unwrap();
        assert_eq!((found.version.as_str(), found.notes.as_str()), ("0.3.0", "- un\n- deux"));
        assert!(found.download.ends_with("Setup.exe"));
        // Une adresse hors du dépôt n'est pas suivie.
        let other = json.replace("github.com/PsickOSSH", "example.com/x");
        let found = parse(format!("HTTP/1.1 200 OK\r\n\r\n{other}").as_bytes()).unwrap();
        assert_eq!(found.download, format!("{TRUSTED}releases"));
        assert!(parse(b"HTTP/1.1 404 Not Found\r\n\r\n{}").is_err());
    }

    /// Demande réellement à GitHub : `cargo test real_release -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real_release() {
        println!("{:?}", latest());
    }
}
