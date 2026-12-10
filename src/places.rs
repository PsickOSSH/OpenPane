//! Emplacements fournis par Windows : épinglés, réseau, Linux, cloud, bibliothèques.

use crate::i18n::tr;
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc::{channel, Receiver, Sender};

use eframe::egui;

use crate::fs::{home_dir, trash_path, TRASH_SHELL_NAME};

/// (libellé, chemin)
pub type Places = Vec<(String, PathBuf)>;

#[derive(Clone, PartialEq, Eq, Hash)]
pub enum Query {
    /// Dossiers épinglés à l'accès rapide de l'Explorateur.
    Pinned,
    /// Ordinateurs visibles sur le réseau.
    Network,
    /// Partages d'un ordinateur (« \\nom »).
    Shares(String),
    /// Distributions Linux (WSL) installées.
    Linux,
    /// Téléphones et appareils photo branchés en USB.
    Phones,
    /// Fichiers ouverts récemment.
    Recent,
}

/// Résultats obtenus en arrière-plan, pour ne jamais bloquer la fenêtre.
pub struct Lookups {
    cache: HashMap<Query, Option<Places>>,
    send: Sender<(Query, Places, bool)>,
    receive: Receiver<(Query, Places, bool)>,
}

impl Lookups {
    pub fn new() -> Lookups {
        let (send, receive) = channel();
        Lookups { cache: HashMap::new(), send, receive }
    }

    /// `None` tant que la réponse n'est pas arrivée.
    pub fn get(&mut self, query: Query, ctx: &egui::Context) -> Option<Places> {
        while let Ok((q, places, last)) = self.receive.try_recv() {
            // Un résultat provisoire ne remplace jamais un résultat complet.
            if last || !matches!(self.cache.get(&q), Some(Some(_))) {
                self.cache.insert(q, Some(places));
            }
        }
        if let Some(found) = self.cache.get(&query) {
            return found.clone();
        }
        self.cache.insert(query.clone(), None);
        let (send, ctx) = (self.send.clone(), ctx.clone());
        if query == Query::Network {
            // La découverte du réseau peut durer une demi-minute : on montre tout de suite
            // ce qu'on connaît déjà (dernière recherche, Freebox) puis la liste complète.
            let (send, ctx) = (send.clone(), ctx.clone());
            std::thread::spawn(move || {
                let mut quick = read_known_network();
                for (label, path) in probe_freebox() {
                    let replaced = quick.iter().any(|(n, _)| n.to_lowercase().contains("freebox"));
                    if !replaced && !quick.iter().any(|(_, p)| *p == path) {
                        quick.push((label, path));
                    }
                }
                if !quick.is_empty() {
                    let _ = send.send((Query::Network, quick, false));
                    ctx.request_repaint();
                }
            });
        }
        std::thread::spawn(move || {
            let places = run(&query);
            if query == Query::Network && !places.is_empty() {
                write_known_network(&places);
            }
            let _ = send.send((query, places, true));
            ctx.request_repaint();
        });
        None
    }

    /// Les fichiers récents seront relus.
    pub fn forget_recent(&mut self) {
        self.cache.remove(&Query::Recent);
    }

    /// Oublie les partages déjà lus (après une connexion, par exemple).
    pub fn forget_shares(&mut self) {
        self.cache.retain(|q, _| !matches!(q, Query::Shares(_)));
    }

    pub fn clear(&mut self) {
        self.cache.clear();
    }
}

fn hidden_command(program: &str) -> Command {
    let mut c = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    c
}

/// Interroge l'interface de l'Explorateur ; le script est fixe, les valeurs
/// variables passent par l'environnement.
fn shell_items(script: &str, host: &str) -> Places {
    let script = format!(
        "[Console]::OutputEncoding=[Text.Encoding]::UTF8; $s=New-Object -ComObject Shell.Application; \
         {script} | ForEach-Object {{ $_.Name + \"`t\" + $_.Path }}"
    );
    let out = hidden_command("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .env("OPENPANE_HOST", host)
        .output();
    let Ok(out) = out else { return Vec::new() };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| line.trim_start_matches('\u{feff}').split_once('\t'))
        .filter_map(|(name, path)| {
            let path = if path.eq_ignore_ascii_case(TRASH_SHELL_NAME) {
                trash_path()
            } else if path.starts_with("::") {
                // Les autres objets virtuels ne sont pas des dossiers parcourables.
                return None;
            } else {
                PathBuf::from(path)
            };
            Some((name.to_string(), path))
        })
        .collect()
}

/// La sortie de wsl.exe est en UTF-16.
fn parse_wsl(bytes: &[u8]) -> Places {
    let wide: Vec<u16> = bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
    String::from_utf16_lossy(&wide)
        .lines()
        .map(|l| l.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}' || c == '\0'))
        .filter(|l| !l.is_empty())
        .map(|name| (name.to_string(), PathBuf::from(format!("\\\\wsl.localhost\\{name}\\"))))
        .collect()
}

/// Cherche un serveur de fichiers Freebox (partage Windows, port 445) sous ses noms habituels.
fn probe_freebox() -> Places {
    use std::net::{TcpStream, ToSocketAddrs};
    use std::time::Duration;
    // Les adresses habituelles d'une Freebox d'abord : le nom « mafreebox.freebox.fr » peut
    // pointer vers Internet quand on n'est pas sur son réseau.
    let names = ["192.168.1.254", "192.168.0.254", "freebox-server", "freebox_server", "mafreebox.freebox.fr"];
    let handles: Vec<_> = names
        .iter()
        .map(|name| {
            let name = name.to_string();
            std::thread::spawn(move || {
                let addr = (name.as_str(), 445).to_socket_addrs().ok()?.next()?;
                TcpStream::connect_timeout(&addr, Duration::from_millis(900)).ok()?;
                Some(name)
            })
        })
        .collect();
    for h in handles {
        if let Ok(Some(name)) = h.join() {
            return vec![("Freebox Server".to_string(), PathBuf::from(format!("\\\\{name}")))];
        }
    }
    Vec::new()
}

/// Partages d'un serveur d'après « net view » (secours quand l'interface de l'Explorateur ne répond pas).
fn net_view(host: &str) -> Places {
    let host = host.trim_end_matches('\\');
    let Ok(out) = hidden_command("net.exe").args(["view", host]).output() else { return Vec::new() };
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    // La sortie est dans la page de codes de la console : on ne garde que les lignes « nom   type ».
    text.lines()
        .filter_map(|l| {
            let mut parts = l.split("  ").map(str::trim).filter(|p| !p.is_empty());
            let (name, kind) = (parts.next()?, parts.next()?);
            let disk = kind.eq_ignore_ascii_case("disque") || kind.eq_ignore_ascii_case("disk");
            (disk && !name.ends_with('$')).then(|| (name.to_string(), PathBuf::from(format!("{host}\\{name}"))))
        })
        .collect()
}

/// Ordinateurs du réseau (recherche complète, peut durer une demi-minute).
pub fn network_places() -> Places {
    run(&Query::Network)
}

/// Partages d'un ordinateur (« \\nom »).
pub fn shares_of(host: String) -> Places {
    run(&Query::Shares(host))
}

/// Distributions Linux (WSL).
pub fn linux_places() -> Places {
    run(&Query::Linux)
}

/// Enregistre un identifiant dans le gestionnaire d'identifiants de Windows (utilisé ensuite
/// automatiquement pour ce serveur).
pub fn save_login(host: &str, user: &str, password: &str) -> Result<(), String> {
    let out = hidden_command("cmdkey.exe")
        .args([format!("/add:{host}"), format!("/user:{user}"), format!("/pass:{password}")])
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(tr("Windows a refusé d'enregistrer cet identifiant").into())
    }
}

fn known_network_file() -> PathBuf {
    std::env::temp_dir().join("openpane-network.txt")
}

fn read_known_network() -> Places {
    let Ok(text) = std::fs::read_to_string(known_network_file()) else { return Vec::new() };
    text.lines().filter_map(|l| l.split_once('\t')).map(|(n, p)| (n.to_string(), PathBuf::from(p))).collect()
}

fn write_known_network(places: &Places) {
    let text: String = places.iter().map(|(n, p)| format!("{n}\t{}\n", p.display())).collect();
    let _ = std::fs::write(known_network_file(), text);
}

fn run(query: &Query) -> Places {
    match query {
        Query::Pinned => shell_items(
            "$s.Namespace('shell:::{679f85cb-0220-4080-b29b-5540cc05aab6}').Items() | \
             Where-Object { ($_.IsFolder -or $_.Path -like '::*') -and $_.ExtendedProperty('System.Home.IsPinned') }",
            "",
        ),
        Query::Network => {
            let mut found = shell_items(
                "$s.Namespace(18).Items() | Where-Object { $_.IsFolder -and $_.Path.StartsWith('\\\\') }",
                "",
            );
            // Windows ne montre pas toujours une Freebox : on la cherche aussi directement.
            for (label, path) in probe_freebox() {
                // Le nom « Freebox_Server » vu par Windows ne se résout pas toujours : on garde
                // son nom mais on y accède par l'adresse qui répond.
                let replaced = found.iter().any(|(n, _)| n.to_lowercase().contains("freebox"));
                if !replaced && !found.iter().any(|(_, p)| *p == path) {
                    found.push((label, path));
                }
            }
            found
        }
        Query::Shares(host) => {
            let shares = shell_items("$s.Namespace($env:OPENPANE_HOST).Items() | Where-Object { $_.IsFolder }", host);
            // Même chemin que l'Explorateur : on ouvre l'élément du dossier « Réseau » lui-même,
            // qui profite de la connexion déjà ouverte par Windows (aucun nouveau mot de passe).
            let shares = if shares.is_empty() {
                shell_items(
                    "$h=$env:OPENPANE_HOST.TrimStart([char]92);                      $it=$s.Namespace(18).Items() | Where-Object { $_.Path -like ('*' + $h) } | Select-Object -First 1;                      if ($it) { $it.GetFolder.Items() | Where-Object { $_.IsFolder } }",
                    host,
                )
            } else {
                shares
            };
            if shares.is_empty() {
                net_view(host)
            } else {
                shares
            }
        }
        Query::Phones => crate::phone::devices(),
        Query::Recent => crate::recent::files(),
        Query::Linux => match hidden_command("wsl.exe").args(["-l", "-q"]).output() {
            Ok(out) if out.status.success() => parse_wsl(&out.stdout),
            _ => Vec::new(),
        },
    }
}

/// Dossiers de synchronisation présents sur cet ordinateur.
pub fn cloud_folders() -> Places {
    let home = home_dir();
    let mut candidates: Vec<(String, PathBuf)> = ["OneDrive", "OneDriveCommercial", "OneDriveConsumer"]
        .iter()
        .filter_map(|v| std::env::var_os(v))
        .map(PathBuf::from)
        .map(|p| (p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "OneDrive".into()), p))
        .collect();
    for (label, dir) in [("Dropbox", "Dropbox"), ("iCloud Drive", "iCloudDrive"), ("Google Drive", "Google Drive")] {
        candidates.push((label.into(), home.join(dir)));
    }
    let mut out: Places = Vec::new();
    for (label, path) in candidates {
        if path.is_dir() && !out.iter().any(|(_, p)| *p == path) {
            out.push((label, path));
        }
    }
    out
}

fn known_folder(url: &str) -> Option<PathBuf> {
    let Some(id) = url.strip_prefix("knownfolder:") else {
        return Some(PathBuf::from(url)).filter(|p| p.is_absolute());
    };
    let home = home_dir();
    let public = PathBuf::from(std::env::var_os("PUBLIC")?);
    let (base, dir) = match id.to_uppercase().as_str() {
        "{FDD39AD0-238F-46AF-ADB4-6C85480369C7}" => (home, tr("Documents")),
        "{4BD8D571-6D19-48D3-BE97-422220080E43}" => (home, "Music"),
        "{33E28130-4E1E-4676-835A-98395C3BC3BB}" => (home, "Pictures"),
        "{18989B1D-99B5-455B-841C-AB7C74E4DDFC}" => (home, "Videos"),
        "{ED4824AF-DCE4-45A8-81E2-FC7965083634}" => (public, tr("Documents")),
        "{3214FAB5-9757-4298-BB61-92A9DEAA44FF}" => (public, "Music"),
        "{B6EBFB86-6907-413C-9AF7-4FC2ABF07CC5}" => (public, "Pictures"),
        "{2400183A-6185-49FB-A2D8-4A392A602BA3}" => (public, "Videos"),
        _ => return None,
    };
    Some(base.join(dir))
}

/// Dossiers listés dans un fichier « .library-ms ».
fn library_folders(xml: &str) -> Vec<PathBuf> {
    xml.split("<url>")
        .skip(1)
        .filter_map(|part| part.split("</url>").next())
        .filter_map(|url| known_folder(&url.trim().replace("&amp;", "&")))
        .collect()
}

/// Bibliothèques Windows : (nom, dossiers qu'elle regroupe).
pub fn libraries() -> Vec<(String, Vec<PathBuf>)> {
    let Some(appdata) = std::env::var_os("APPDATA") else { return Vec::new() };
    let dir = PathBuf::from(appdata).join("Microsoft\\Windows\\Libraries");
    let Ok(files) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<(String, Vec<PathBuf>)> = files
        .flatten()
        .map(|f| f.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("library-ms")))
        .filter_map(|p| {
            let xml = std::fs::read_to_string(&p).ok()?;
            let stem = p.file_stem()?.to_string_lossy().into_owned();
            let name = match stem.as_str() {
                "Music" => tr("Musique").into(),
                "Pictures" => tr("Images").into(),
                "Videos" => tr("Vidéos").into(),
                _ => stem,
            };
            Some((name, library_folders(&xml)))
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_formats() {
        let bytes: Vec<u8> = "Ubuntu\r\nDebian\r\n".encode_utf16().flat_map(u16::to_le_bytes).collect();
        let names: Vec<String> = parse_wsl(&bytes).into_iter().map(|p| p.0).collect();
        assert_eq!(names, ["Ubuntu", "Debian"]);
        let xml = "<url>C:\\A &amp; B</url><url>knownfolder:{inconnu}</url>";
        assert_eq!(library_folders(xml), [PathBuf::from("C:\\A & B")]);
    }

    /// Lecture seule des épinglés et de Linux sur la machine : `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn this_machine() {
        println!("épinglés : {}", run(&Query::Pinned).len());
        println!("linux : {}", run(&Query::Linux).len());
        for (name, folders) in libraries() {
            println!("bibliothèque {name} : {} dossier(s)", folders.len());
        }
    }
}
