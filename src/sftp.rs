//! Connexion SFTP (fichiers par SSH). L'identité du serveur est vérifiée AVANT d'envoyer le mot
//! de passe : à la première connexion on montre son empreinte et on demande confirmation ; si
//! elle change ensuite, la connexion est refusée.

use crate::i18n::tr;
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::time::Duration;

use ssh2::{HashType, OpenFlags, OpenType, RenameFlags, Sftp};

use crate::fs::Entry;

const TIMEOUT: Duration = Duration::from_secs(20);

/// Début du message quand le serveur n'a jamais été accepté ; l'empreinte suit.
const UNKNOWN: &str = "Serveur SFTP jamais vu. Son empreinte : ";

/// Empreinte contenue dans un message « serveur jamais vu ».
pub fn unknown_fingerprint(error: &str) -> Option<&str> {
    error.strip_prefix(crate::i18n::tr(UNKNOWN))
}

fn hosts_file() -> PathBuf {
    // Pendant les essais, on ne touche pas aux serveurs acceptés par la personne.
    if cfg!(test) {
        return std::env::temp_dir().join(format!("openpane-sftp-hosts-{}.txt", std::process::id()));
    }
    crate::app::config_file().with_file_name("sftp-hosts.txt")
}

fn address_of(site: &str) -> Result<(String, u16), String> {
    let (_, host, port, _) = crate::ftp::parse(site).ok_or(tr("Adresse SFTP invalide"))?;
    Ok((host, port))
}

fn accepted(host: &str) -> Option<String> {
    let text = std::fs::read_to_string(hosts_file()).ok()?;
    text.lines().filter_map(|l| l.split_once(' ')).find(|(h, _)| *h == host).map(|(_, f)| f.to_string())
}

/// Retient l'empreinte d'un serveur que la personne a accepté.
pub fn trust(site: &str, fingerprint: &str) -> Result<(), String> {
    let (host, port) = address_of(site)?;
    let key = format!("{host}:{port}");
    let file = hosts_file();
    let old = std::fs::read_to_string(&file).unwrap_or_default();
    let mut lines: Vec<String> = old.lines().filter(|l| l.split_once(' ').is_none_or(|(h, _)| h != key)).map(String::from).collect();
    lines.push(format!("{key} {fingerprint}"));
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(file, lines.join("\n") + "\n").map_err(|e| e.to_string())
}

pub struct Client {
    sftp: Sftp,
    // La session doit vivre aussi longtemps que le canal SFTP.
    _session: ssh2::Session,
}

impl Client {
    pub fn open(site: &str, user: &str, password: &str) -> Result<Client, String> {
        let (host, port) = address_of(site)?;
        let address = (host.as_str(), port)
            .to_socket_addrs()
            .map_err(|e| tf!("Serveur introuvable : {e}"))?
            .next()
            .ok_or(tr("Serveur introuvable"))?;
        let stream = TcpStream::connect_timeout(&address, TIMEOUT).map_err(|e| tf!("Connexion impossible : {e}"))?;
        let mut session = ssh2::Session::new().map_err(|e| e.to_string())?;
        session.set_tcp_stream(stream);
        session.set_timeout(TIMEOUT.as_millis() as u32);
        session.handshake().map_err(|e| tf!("Le serveur ne parle pas SSH : {e}"))?;
        let hash = session.host_key_hash(HashType::Sha256).ok_or(tr("Le serveur ne donne pas son identité"))?;
        let fingerprint: String = hash.iter().map(|b| format!("{b:02x}")).collect();
        match accepted(&format!("{host}:{port}")) {
            None => return Err(format!("{}{fingerprint}", crate::i18n::tr(UNKNOWN))),
            Some(known) if known != fingerprint => {
                return Err(tf!(
                    "ATTENTION : l'identité du serveur {host} a changé ; connexion refusée. Si c'est normal (serveur réinstallé), retirez sa ligne du fichier {}",
                    hosts_file().display()
                ));
            }
            Some(_) => {}
        }
        session.userauth_password(user, password).map_err(|e| tf!("Identification refusée : {e}"))?;
        let sftp = session.sftp().map_err(|e| tf!("Le serveur n'offre pas le SFTP : {e}"))?;
        Ok(Client { sftp, _session: session })
    }

    pub fn list(&mut self, remote: &str, base: &Path) -> Result<Vec<Entry>, String> {
        let items = self.sftp.readdir(Path::new(remote)).map_err(|e| e.to_string())?;
        Ok(items
            .into_iter()
            .filter_map(|(path, stat)| {
                let name = path.file_name()?.to_string_lossy().into_owned();
                // Un serveur ne doit pas pouvoir désigner un autre dossier.
                if name == "." || name == ".." || name.contains(['/', '\\', ':']) {
                    return None;
                }
                let link = stat.file_type().is_symlink();
                let dir = stat.is_dir();
                Some(Entry {
                    path: base.join(&name),
                    is_dir: dir,
                    is_link: link,
                    size: if dir { 0 } else { stat.size.unwrap_or(0) },
                    modified: stat.mtime.map(|s| std::time::UNIX_EPOCH + Duration::from_secs(s)),
                    created: None,
                    accessed: None,
                    attrs: 0,
                    hidden: name.starts_with('.'),
                    system: false,
                    name,
                })
            })
            .collect())
    }

    pub fn reader(&mut self, remote: &str) -> Result<ssh2::File, String> {
        self.sftp.open(Path::new(remote)).map_err(|e| e.to_string())
    }

    pub fn writer(&mut self, remote: &str) -> Result<ssh2::File, String> {
        let flags = OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::TRUNCATE;
        self.sftp.open_mode(Path::new(remote), flags, 0o644, OpenType::File).map_err(|e| e.to_string())
    }

    pub fn make_dir(&mut self, remote: &str) -> Result<(), String> {
        self.sftp.mkdir(Path::new(remote), 0o755).map_err(|e| e.to_string())
    }

    /// Ne remplace jamais un élément existant.
    pub fn rename(&mut self, from: &str, to: &str) -> Result<(), String> {
        self.sftp.rename(Path::new(from), Path::new(to), Some(RenameFlags::empty())).map_err(|e| e.to_string())
    }

    pub fn remove_file(&mut self, remote: &str) -> Result<(), String> {
        self.sftp.unlink(Path::new(remote)).map_err(|e| e.to_string())
    }

    pub fn remove_dir(&mut self, remote: &str) -> Result<(), String> {
        self.sftp.rmdir(Path::new(remote)).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use crate::ftp::{remember, Session};
    use std::path::Path;

    /// Contre un serveur SFTP local (utilisateur « moi », mot de passe « secret ») :
    /// OPENPANE_SFTP=port OPENPANE_SFTP_ROOT=dossier cargo test real_sftp -- --ignored
    #[test]
    #[ignore]
    fn real_sftp() {
        let port = std::env::var("OPENPANE_SFTP").expect("port du serveur d'essai");
        let served = std::path::PathBuf::from(std::env::var("OPENPANE_SFTP_ROOT").expect("dossier servi"));
        let _ = std::fs::remove_file(super::hosts_file());
        let site = format!("sftp://moi@127.0.0.1:{port}");
        remember(&site, "moi", "secret");
        // Serveur jamais vu : refusé avant d'envoyer le mot de passe, avec son empreinte.
        let first = Session::open(&site).err().expect("doit demander confirmation");
        let fingerprint = super::unknown_fingerprint(&first).expect(&first).to_string();
        super::trust(&site, &fingerprint).unwrap();
        remember(&site, "moi", "faux");
        assert!(Session::open(&site).is_err(), "mauvais mot de passe");
        remember(&site, "moi", "secret");
        let mut s = Session::open(&site).unwrap();

        let root = crate::archive::temp_dir("sftp").unwrap();
        // Assez gros pour être transféré en plusieurs fois.
        let content: Vec<u8> = (0..700_000u32).map(|i| (i % 251) as u8).collect();
        let local = root.join("gros.bin");
        std::fs::write(&local, &content).unwrap();
        s.make_dir("/neuf").unwrap();
        assert!(s.upload(&local, "/neuf/b.bin", &mut |_| true).unwrap());
        assert_eq!(std::fs::read(served.join("neuf/b.bin")).unwrap(), content);
        s.rename("/neuf/b.bin", "/neuf/c.bin").unwrap();
        let list = s.list("/neuf", Path::new("x")).unwrap();
        assert_eq!((list.len(), list[0].name.as_str(), list[0].size), (1, "c.bin", 700_000));
        let back = root.join("retour.bin");
        assert!(s.download("/neuf/c.bin", &back, &mut |_| true).unwrap());
        assert_eq!(std::fs::read(&back).unwrap(), content);
        s.delete("/neuf", true, &mut |_| true).unwrap();
        assert!(!served.join("neuf").exists());

        // L'identité change : refus, même avec le bon mot de passe.
        super::trust(&site, "0000").unwrap();
        let changed = Session::open(&site).err().expect("identité différente");
        assert!(changed.contains("a changé"), "{changed}");
        let _ = std::fs::remove_file(super::hosts_file());
        std::fs::remove_dir_all(root).unwrap();
    }
}
