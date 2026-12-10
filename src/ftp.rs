//! Client FTP / FTPS. Les mots de passe restent en mémoire, jamais sur le disque.

use crate::i18n::tr;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::net::ToSocketAddrs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use suppaftp::native_tls::TlsConnector;
use suppaftp::types::FileType;
use suppaftp::{NativeTlsConnector, NativeTlsFtpStream};

use crate::fs::Entry;

const TIMEOUT: Duration = Duration::from_secs(20);

static PASSWORDS: Mutex<Option<HashMap<String, (String, String)>>> = Mutex::new(None);

pub fn remember(site: &str, user: &str, password: &str) {
    if let Ok(mut map) = PASSWORDS.lock() {
        map.get_or_insert_with(HashMap::new).insert(site.to_string(), (user.to_string(), password.to_string()));
    }
}

pub fn forget(site: &str) {
    if let Ok(mut map) = PASSWORDS.lock() {
        if let Some(map) = map.as_mut() {
            map.remove(site);
        }
    }
}

/// Serveurs dont les identifiants ont été saisis depuis l'ouverture de l'application.
pub fn connected_sites() -> Vec<String> {
    let mut sites: Vec<String> = PASSWORDS.lock().ok().and_then(|m| m.as_ref().map(|m| m.keys().cloned().collect())).unwrap_or_default();
    sites.sort();
    sites
}

pub fn credentials(site: &str) -> Option<(String, String)> {
    PASSWORDS.lock().ok()?.as_ref()?.get(site).cloned()
}

/// (chiffré, nom du serveur, port, utilisateur indiqué dans l'adresse)
pub fn parse(site: &str) -> Option<(bool, String, u16, Option<String>)> {
    let (scheme, rest) = site.split_once("://")?;
    let authority = rest.split('/').next()?;
    let (user, host) = match authority.rsplit_once('@') {
        Some((u, h)) => (Some(u.to_string()), h),
        None => (None, authority),
    };
    let usual = if scheme.eq_ignore_ascii_case("sftp") { 22 } else { 21 };
    let (host, port) = match host.rsplit_once(':') {
        Some((h, p)) => (h, p.parse().ok()?),
        None => (host, usual),
    };
    Some((scheme.eq_ignore_ascii_case("ftps"), host.to_string(), port, user))
}

fn error(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Une connexion à un serveur : FTP / FTPS, ou SFTP.
pub enum Session {
    Ftp(Box<NativeTlsFtpStream>),
    Sftp(crate::sftp::Client),
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Session::Ftp(stream) = self {
            let _ = stream.quit();
        }
    }
}

impl Session {
    pub fn open(site: &str) -> Result<Session, String> {
        let (secure, host, port, _) = parse(site).ok_or(tr("Adresse FTP invalide"))?;
        let (user, password) = credentials(site).ok_or(tr("Identifiants requis"))?;
        if site.to_ascii_lowercase().starts_with("sftp://") {
            return crate::sftp::Client::open(site, &user, &password).map(Session::Sftp);
        }
        let address = (host.as_str(), port)
            .to_socket_addrs()
            .map_err(|e| tf!("Serveur introuvable : {e}"))?
            .next()
            .ok_or(tr("Serveur introuvable"))?;
        let mut stream = NativeTlsFtpStream::connect_timeout(address, TIMEOUT).map_err(|e| tf!("Connexion impossible : {e}"))?;
        stream.get_ref().set_read_timeout(Some(TIMEOUT)).map_err(error)?;
        stream.get_ref().set_write_timeout(Some(TIMEOUT)).map_err(error)?;
        if secure {
            let connector = NativeTlsConnector::from(TlsConnector::new().map_err(error)?);
            stream = stream.into_secure(connector, &host).map_err(|e| tf!("Chiffrement refusé : {e}"))?;
        }
        stream.login(user.as_str(), password.as_str()).map_err(|e| tf!("Identification refusée : {e}"))?;
        stream.transfer_type(FileType::Binary).map_err(error)?;
        Ok(Session::Ftp(Box::new(stream)))
    }

    /// Contenu d'un dossier distant ; `base` sert à fabriquer les chemins.
    pub fn list(&mut self, remote: &str, base: &Path) -> Result<Vec<Entry>, String> {
        let stream = match self {
            Session::Sftp(client) => return client.list(remote, base),
            Session::Ftp(stream) => stream,
        };
        let (lines, machine) = match stream.mlsd(Some(remote)) {
            Ok(lines) => (lines, true),
            // Vieux serveurs : format « ls » ou DOS.
            Err(_) => (stream.list(Some(remote)).map_err(error)?, false),
        };
        let mut out = Vec::new();
        for line in lines {
            let parsed = if machine { suppaftp::list::File::from_mlsx_line(&line) } else { line.parse() };
            let Ok(file) = parsed else { continue };
            let name = file.name().to_string();
            // Un serveur ne doit pas pouvoir désigner un autre dossier.
            if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\', ':']) {
                continue;
            }
            let dir = file.is_directory();
            out.push(Entry {
                path: base.join(&name),
                is_dir: dir,
                is_link: file.is_symlink(),
                size: if dir { 0 } else { file.size() as u64 },
                modified: Some(file.modified()),
                created: None,
                accessed: None,
                attrs: 0,
                hidden: name.starts_with('.'),
                system: false,
                name,
            });
        }
        Ok(out)
    }

    /// Télécharge un fichier ; la cible n'apparaît qu'une fois complète.
    #[cfg(test)]
    pub fn download(&mut self, remote: &str, target: &Path, step: &mut dyn FnMut(u64) -> bool) -> Result<bool, String> {
        let result = self.fetch(remote, target, false, step);
        if result.is_err() {
            discard_partial(target);
        }
        result
    }

    /// Comme `download`, mais en cas de coupure ce qui est arrivé est gardé ; avec `resume`,
    /// on reprend là où ça s'était arrêté.
    pub fn fetch(&mut self, remote: &str, target: &Path, resume: bool, step: &mut dyn FnMut(u64) -> bool) -> Result<bool, String> {
        let temp = partial(target);
        let mut start = if resume { fs::metadata(&temp).map_or(0, |m| m.len()) } else { 0 };
        // Le serveur doit accepter de reprendre au milieu ; sinon on recommence du début.
        if start > 0 {
            if let Session::Ftp(stream) = self {
                if stream.resume_transfer(start as usize).is_err() {
                    start = 0;
                }
            }
        }
        let mut save = |input: &mut dyn Read| -> io::Result<bool> {
            let mut out = if start > 0 {
                fs::OpenOptions::new().append(true).open(&temp)?
            } else {
                File::create(&temp)?
            };
            let mut buffer = vec![0u8; 64 * 1024];
            loop {
                let n = input.read(&mut buffer)?;
                if n == 0 {
                    return Ok(true);
                }
                io::Write::write_all(&mut out, &buffer[..n])?;
                if !step(n as u64) {
                    return Ok(false);
                }
            }
        };
        let result = match self {
            Session::Sftp(client) => client.reader(remote).and_then(|mut input| {
                io::Seek::seek(&mut input, io::SeekFrom::Start(start)).map_err(error)?;
                save(&mut input).map_err(error)
            }),
            Session::Ftp(stream) => {
                let mut input = stream.retr_as_stream(remote).map_err(error)?;
                match save(&mut input) {
                    Ok(true) => stream.finalize_retr_stream(input).map(|_| true).map_err(error),
                    other => {
                        drop(input);
                        other.map_err(error)
                    }
                }
            }
        };
        match result {
            Ok(true) => {
                fs::rename(&temp, target).map_err(error)?;
                Ok(true)
            }
            Ok(false) => {
                // Arrêt demandé : rien ne reste.
                let _ = fs::remove_file(&temp);
                Ok(false)
            }
            Err(e) => Err(e),
        }
    }

    pub fn upload(&mut self, local: &Path, remote: &str, step: &mut dyn FnMut(u64) -> bool) -> Result<bool, String> {
        struct Counting<'a> {
            file: File,
            step: &'a mut dyn FnMut(u64) -> bool,
            stopped: bool,
        }
        impl Read for Counting<'_> {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                let n = self.file.read(buf)?;
                if !(self.step)(n as u64) {
                    self.stopped = true;
                    return Ok(0);
                }
                Ok(n)
            }
        }
        let mut input = Counting { file: File::open(local).map_err(error)?, step, stopped: false };
        match self {
            Session::Sftp(client) => {
                let mut out = client.writer(remote)?;
                io::copy(&mut input, &mut out).map_err(error)?;
            }
            Session::Ftp(stream) => {
                stream.put_file(remote, &mut input).map_err(error)?;
            }
        }
        if input.stopped {
            // Envoi interrompu : le fichier partiel est retiré.
            let _ = self.remove_file(remote);
        }
        Ok(!input.stopped)
    }

    pub fn make_dir(&mut self, remote: &str) -> Result<(), String> {
        match self {
            Session::Sftp(client) => client.make_dir(remote),
            Session::Ftp(stream) => stream.mkdir(remote).map_err(error),
        }
    }

    pub fn rename(&mut self, from: &str, to: &str) -> Result<(), String> {
        match self {
            Session::Sftp(client) => client.rename(from, to),
            Session::Ftp(stream) => stream.rename(from, to).map_err(error),
        }
    }

    /// Retire un dossier seulement s'il est vide.
    pub fn remove_empty_dir(&mut self, remote: &str) -> Result<(), String> {
        match self {
            Session::Sftp(client) => client.remove_dir(remote),
            Session::Ftp(stream) => stream.rmdir(remote).map_err(error),
        }
    }

    pub fn remove_file(&mut self, remote: &str) -> Result<(), String> {
        match self {
            Session::Sftp(client) => client.remove_file(remote),
            Session::Ftp(stream) => stream.rm(remote).map_err(error),
        }
    }

    pub fn delete(&mut self, remote: &str, dir: bool, step: &mut dyn FnMut(&str) -> bool) -> Result<(), String> {
        if !step(remote) {
            return Ok(());
        }
        if !dir {
            return self.remove_file(remote);
        }
        for child in self.list(remote, Path::new(""))? {
            self.delete(&join(remote, &child.name), child.is_dir && !child.is_link, step)?;
        }
        if !step(remote) {
            return Ok(());
        }
        match self {
            Session::Sftp(client) => client.remove_dir(remote),
            Session::Ftp(stream) => stream.rmdir(remote).map_err(error),
        }
    }
}

/// Fichier provisoire d'un téléchargement en cours.
fn partial(target: &Path) -> PathBuf {
    let mut temp = target.as_os_str().to_owned();
    temp.push(".openpane-tmp");
    PathBuf::from(temp)
}

/// Retire ce qui restait d'un téléchargement abandonné.
pub fn discard_partial(target: &Path) {
    let _ = fs::remove_file(partial(target));
}

pub fn join(dir: &str, name: &str) -> String {
    format!("{}/{name}", dir.trim_end_matches('/'))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::{TcpListener, TcpStream};

    /// Petit serveur FTP local qui sert le dossier `root`, pour les essais.
    pub fn server(root: PathBuf) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for client in listener.incoming().flatten() {
                let root = root.clone();
                std::thread::spawn(move || serve(client, root));
            }
        });
        port
    }

    fn serve(client: TcpStream, root: PathBuf) {
        let mut out = client.try_clone().unwrap();
        let mut say = move |text: &str| {
            let _ = out.write_all(format!("{text}\r\n").as_bytes());
        };
        say("220 essai");
        let mut data: Option<TcpListener> = None;
        let mut old = PathBuf::new();
        let mut skip = 0usize;
        for line in BufReader::new(client).lines() {
            let Ok(line) = line else { return };
            let (command, arg) = line.split_once(' ').unwrap_or((&line, ""));
            let path = root.join(arg.trim_start_matches('/'));
            match command {
                "USER" => say("331 mot de passe"),
                "PASS" => say(if arg == "secret" { "230 ok" } else { "530 non" }),
                "TYPE" => say("200 ok"),
                "PASV" => {
                    let l = TcpListener::bind("127.0.0.1:0").unwrap();
                    let p = l.local_addr().unwrap().port();
                    say(&format!("227 Entering Passive Mode (127,0,0,1,{},{})", p / 256, p % 256));
                    data = Some(l);
                }
                "MLSD" | "RETR" | "STOR" => {
                    say("150 transfert");
                    let (mut channel, _) = data.take().unwrap().accept().unwrap();
                    if command == "MLSD" {
                        for e in fs::read_dir(&path).unwrap().flatten() {
                            let meta = e.metadata().unwrap();
                            let kind = if meta.is_dir() { "dir" } else { "file" };
                            let name = e.file_name().to_string_lossy().into_owned();
                            let row = format!("type={kind};size={};modify=20260101120000; {name}\r\n", meta.len());
                            channel.write_all(row.as_bytes()).unwrap();
                        }
                    } else if command == "RETR" {
                        let bytes = fs::read(&path).unwrap();
                        channel.write_all(&bytes[std::mem::take(&mut skip).min(bytes.len())..]).unwrap();
                    } else {
                        let mut bytes = Vec::new();
                        channel.read_to_end(&mut bytes).unwrap();
                        fs::write(&path, bytes).unwrap();
                    }
                    drop(channel);
                    say("226 fini");
                }
                "REST" => {
                    skip = arg.parse().unwrap_or(0);
                    say("350 reprise");
                }
                "MKD" => say(if fs::create_dir(&path).is_ok() { "257 créé" } else { "550 non" }),
                "DELE" => say(if fs::remove_file(&path).is_ok() { "250 ok" } else { "550 non" }),
                "RMD" => say(if fs::remove_dir(&path).is_ok() { "250 ok" } else { "550 non" }),
                "RNFR" => {
                    old = path;
                    say("350 ensuite");
                }
                "RNTO" => say(if fs::rename(&old, &path).is_ok() { "250 ok" } else { "550 non" }),
                "QUIT" => {
                    say("221 au revoir");
                    return;
                }
                _ => say("502 inconnu"),
            }
        }
    }

    /// Un téléchargement coupé reprend là où il s'était arrêté.
    #[test]
    fn a_cut_download_resumes() {
        let root = crate::archive::temp_dir("ftp-reprise").unwrap();
        let remote = root.join("serveur");
        fs::create_dir_all(&remote).unwrap();
        fs::write(remote.join("film.bin"), b"0123456789").unwrap();
        let port = server(remote);
        let site = format!("ftp://reprise@127.0.0.1:{port}");
        remember(&site, "reprise", "secret");
        let local = root.join("film.bin");
        // Les 4 premiers octets sont déjà là (la fin est différente pour prouver la reprise).
        fs::write(partial(&local), b"abcd").unwrap();
        let mut s = Session::open(&site).unwrap();
        assert!(s.fetch("/film.bin", &local, true, &mut |_| true).unwrap());
        assert_eq!(fs::read(&local).unwrap(), b"abcd456789");
        drop(s);
        forget(&site);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn browse_transfer_and_delete() {
        let root = crate::archive::temp_dir("ftp-test").unwrap();
        let remote = root.join("serveur");
        fs::create_dir_all(remote.join("pub")).unwrap();
        fs::write(remote.join("pub/a.txt"), "bonjour").unwrap();
        let port = server(remote.clone());
        let site = format!("ftp://moi@127.0.0.1:{port}");
        assert!(Session::open(&site).is_err(), "sans identifiants");
        remember(&site, "moi", "faux");
        assert!(Session::open(&site).is_err(), "mauvais mot de passe");
        remember(&site, "moi", "secret");
        let mut s = Session::open(&site).unwrap();
        let list = s.list("/pub", Path::new("x")).unwrap();
        assert_eq!((list.len(), list[0].name.as_str(), list[0].size), (1, "a.txt", 7));
        let local = root.join("a.txt");
        assert!(s.download("/pub/a.txt", &local, &mut |_| true).unwrap());
        assert_eq!(fs::read_to_string(&local).unwrap(), "bonjour");
        s.make_dir("/pub/neuf").unwrap();
        assert!(s.upload(&local, "/pub/neuf/b.txt", &mut |_| true).unwrap());
        s.rename("/pub/neuf/b.txt", "/pub/neuf/c.txt").unwrap();
        assert!(remote.join("pub/neuf/c.txt").is_file());
        s.delete("/pub/neuf", true, &mut |_| true).unwrap();
        assert!(!remote.join("pub/neuf").exists());
        drop(s);
        forget(&site);
        fs::remove_dir_all(root).unwrap();
    }
}
