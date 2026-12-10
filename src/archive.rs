//! Archives ZIP, 7z (bibliothèques Rust) et RAR (outil « tar » fourni avec Windows).

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::SystemTime;

use crate::fs::Entry;

#[derive(Clone)]
pub struct Item {
    /// Chemin dans l'archive, séparé par « / », sans « / » final.
    pub name: String,
    pub dir: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

fn extension(archive: &Path) -> String {
    archive.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn clean(name: &str) -> String {
    name.replace('\\', "/").trim_start_matches("./").trim_matches('/').to_string()
}

/// Un nom qui ne peut pas sortir du dossier de destination.
pub fn safe_relative(name: &str) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for part in name.split(['/', '\\']) {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." || part.contains(':') || part.ends_with(['.', ' ']) {
            return None;
        }
        out.push(part);
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

fn tar() -> Command {
    let system = std::env::var_os("SystemRoot").map(|r| PathBuf::from(r).join("System32\\tar.exe"));
    #[allow(unused_mut)]
    let mut c = Command::new(system.filter(|p| p.is_file()).unwrap_or_else(|| "tar".into()));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // sans fenêtre
    }
    c
}

fn read_zip(archive: &Path) -> Result<Vec<Item>, String> {
    let file = File::open(archive).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for i in 0..zip.len() {
        // Lecture « brute » : fonctionne aussi pour les entrées chiffrées.
        let f = zip.by_index_raw(i).map_err(|e| e.to_string())?;
        let modified = f.last_modified().and_then(|d| {
            let date = chrono::NaiveDate::from_ymd_opt(d.year().into(), d.month().into(), d.day().into())?;
            let time = date.and_hms_opt(d.hour().into(), d.minute().into(), d.second().into())?;
            time.and_local_timezone(chrono::Local).single().map(SystemTime::from)
        });
        out.push(Item { name: clean(f.name()), dir: f.is_dir(), size: f.size(), modified });
    }
    Ok(out)
}

fn read_7z(archive: &Path) -> Result<Vec<Item>, String> {
    let parsed = sevenz_rust2::Archive::open(archive).map_err(|e| e.to_string())?;
    Ok(parsed
        .files
        .iter()
        .map(|f| Item {
            name: clean(f.name()),
            dir: f.is_directory(),
            size: f.size(),
            modified: f.has_last_modified_date.then(|| SystemTime::from(f.last_modified_date)),
        })
        .collect())
}

fn read_rar(archive: &Path) -> Result<Vec<Item>, String> {
    let out = tar().arg("-tvf").arg(archive).output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(tf!("Windows ne sait pas lire cette archive : {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).lines().filter_map(parse_tar_line).collect())
}

/// « -rw-rw-rw-  0 0      0        7 Jan 01 12:00 dossier/nom avec espaces »
fn parse_tar_line(line: &str) -> Option<Item> {
    let mut rest = line;
    let mut fields = Vec::new();
    for _ in 0..8 {
        rest = rest.trim_start();
        let end = rest.find(char::is_whitespace)?;
        fields.push(&rest[..end]);
        rest = &rest[end..];
    }
    let name = rest.strip_prefix(' ').unwrap_or(rest);
    let dir = fields[0].starts_with('d') || name.ends_with('/');
    Some(Item { name: clean(name), dir, size: fields[4].parse().unwrap_or(0), modified: None })
}

type Cached = (PathBuf, Option<SystemTime>, Vec<Item>);

static CACHE: Mutex<Option<Cached>> = Mutex::new(None);

/// Contenu d'une archive (la dernière lue est gardée en mémoire).
pub fn list(archive: &Path) -> Result<Vec<Item>, String> {
    let stamp = fs::metadata(archive).and_then(|m| m.modified()).ok();
    if let Ok(cache) = CACHE.lock() {
        if let Some((path, when, items)) = cache.as_ref() {
            if path == archive && *when == stamp {
                return Ok(items.clone());
            }
        }
    }
    let items = match extension(archive).as_str() {
        "zip" => read_zip(archive),
        "7z" => read_7z(archive),
        _ => read_rar(archive),
    }
    .map_err(|e| tf!("Archive illisible : {e}"))?;
    if let Ok(mut cache) = CACHE.lock() {
        *cache = Some((archive.to_path_buf(), stamp, items.clone()));
    }
    Ok(items)
}

/// Éléments directement contenus dans `inner`, dossiers sous-entendus compris.
pub fn children(items: &[Item], inner: &str, base: &Path) -> Vec<Entry> {
    let prefix = if inner.is_empty() { String::new() } else { format!("{inner}/") };
    let mut found: BTreeMap<String, Entry> = BTreeMap::new();
    for item in items {
        let Some(rest) = item.name.strip_prefix(&prefix) else { continue };
        if safe_relative(rest).is_none() {
            continue;
        }
        let (name, deeper) = match rest.split_once('/') {
            Some((name, _)) => (name, true),
            None => (rest, false),
        };
        let entry = found.entry(name.to_string()).or_insert_with(|| Entry {
            name: name.to_string(),
            path: base.join(name),
            is_dir: deeper || item.dir,
            is_link: false,
            size: 0,
            modified: None,
            created: None,
            accessed: None,
            attrs: 0,
            hidden: false,
            system: false,
        });
        if deeper {
            entry.is_dir = true;
        } else {
            entry.modified = item.modified;
            if !item.dir {
                entry.size = item.size;
            }
        }
    }
    found.into_values().collect()
}

/// Nom relatif de `name` s'il fait partie de la sélection (`members` : chemins
/// complets dans l'archive ; vide = tout).
fn selected(name: &str, members: &[String]) -> Option<PathBuf> {
    if members.is_empty() {
        return safe_relative(name);
    }
    for member in members {
        let inside = name == member || name.strip_prefix(member.as_str()).is_some_and(|r| r.starts_with('/'));
        if inside {
            // On garde le nom de l'élément choisi, pas ses dossiers parents.
            let parent = member.rfind('/').map(|i| i + 1).unwrap_or(0);
            return safe_relative(&name[parent..]);
        }
    }
    None
}

pub struct Extraction<'a> {
    pub dest: &'a Path,
    /// Appelé avant chaque fichier ; faux pour arrêter.
    pub step: &'a mut dyn FnMut(&Path, u64) -> bool,
    /// Éléments de premier niveau créés (pour pouvoir annuler).
    pub created: Vec<PathBuf>,
    pub count: usize,
}

impl Extraction<'_> {
    /// Chemin où écrire `relative` sans jamais écraser un fichier existant.
    fn prepare(&mut self, relative: &Path, dir: bool) -> io::Result<PathBuf> {
        let target = self.dest.join(relative);
        let top = relative.components().next().map(|c| self.dest.join(c));
        if let Some(top) = top {
            if fs::symlink_metadata(&top).is_err() && !self.created.contains(&top) {
                self.created.push(top);
            }
        }
        if dir {
            fs::create_dir_all(&target)?;
            return Ok(target);
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        Ok(if fs::symlink_metadata(&target).is_ok() { crate::ops::free_name(&target) } else { target })
    }

    fn write(&mut self, relative: &Path, dir: bool, size: u64, input: &mut dyn io::Read) -> io::Result<bool> {
        if !(self.step)(relative, size) {
            return Ok(false);
        }
        let target = self.prepare(relative, dir)?;
        if !dir {
            let mut out = File::options().write(true).create_new(true).open(&target)?;
            if let Err(e) = io::copy(input, &mut out) {
                drop(out);
                let _ = fs::remove_file(&target);
                return Err(e);
            }
            self.count += 1;
        }
        Ok(true)
    }
}

pub fn extract(archive: &Path, members: &[String], x: &mut Extraction) -> Result<(), String> {
    fs::create_dir_all(x.dest).map_err(|e| e.to_string())?;
    match extension(archive).as_str() {
        "zip" => {
            let file = File::open(archive).map_err(|e| e.to_string())?;
            let mut zip = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
            for i in 0..zip.len() {
                let name = clean(zip.by_index_raw(i).map_err(|e| e.to_string())?.name());
                let Some(relative) = selected(&name, members) else { continue };
                let mut f = zip.by_index(i).map_err(|e| e.to_string())?;
                let (dir, size) = (f.is_dir(), f.size());
                if !x.write(&relative, dir, size, &mut f).map_err(|e| e.to_string())? {
                    break;
                }
            }
            Ok(())
        }
        "7z" => {
            let mut reader = sevenz_rust2::ArchiveReader::open(archive, sevenz_rust2::Password::empty())
                .map_err(|e| e.to_string())?;
            let mut failure = None;
            reader
                .for_each_entries(|entry, input| {
                    let Some(relative) = selected(&clean(entry.name()), members) else {
                        // Les archives « solides » doivent être lues en entier.
                        io::copy(input, &mut io::sink())?;
                        return Ok(true);
                    };
                    match x.write(&relative, entry.is_directory(), entry.size(), input) {
                        Ok(go) => Ok(go),
                        Err(e) => {
                            failure = Some(e.to_string());
                            Ok(false)
                        }
                    }
                })
                .map_err(|e| e.to_string())?;
            failure.map_or(Ok(()), Err)
        }
        _ => extract_rar(archive, members, x),
    }
}

/// « tar » décompresse tout dans un dossier temporaire, dont on prend la sélection.
fn extract_rar(archive: &Path, members: &[String], x: &mut Extraction) -> Result<(), String> {
    let temp = temp_dir("rar").map_err(|e| e.to_string())?;
    let run = tar().arg("-xf").arg(archive).arg("-C").arg(&temp).output().map_err(|e| e.to_string());
    let result = run.and_then(|out| {
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        let mut found = Vec::new();
        crate::fs::walk(&temp, true, &mut |e| {
            found.push(e.clone());
            true
        });
        found.sort_by(|a, b| a.path.cmp(&b.path));
        for e in found.into_iter().filter(|e| !e.is_link) {
            let Ok(name) = e.path.strip_prefix(&temp) else { continue };
            let name = clean(&name.to_string_lossy());
            let Some(relative) = selected(&name, members) else { continue };
            let written = if e.is_dir {
                x.write(&relative, true, 0, &mut io::empty())
            } else {
                File::open(&e.path).and_then(|mut f| x.write(&relative, false, e.size, &mut f))
            };
            if !written.map_err(|e| e.to_string())? {
                break;
            }
        }
        Ok(())
    });
    let _ = fs::remove_dir_all(&temp);
    result
}

/// Nouveau dossier vide dans le dossier temporaire de Windows.
pub fn temp_dir(kind: &str) -> io::Result<PathBuf> {
    let base = std::env::temp_dir().join("OpenPane");
    fs::create_dir_all(&base)?;
    for i in 0.. {
        let stamp = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
        let dir = base.join(format!("{kind}-{}-{stamp}-{i}", std::process::id()));
        match fs::create_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(archive: &Path, root: &Path) {
        let items = list(archive).unwrap();
        let top = children(&items, "", archive);
        assert_eq!(top.len(), 1, "{}", archive.display());
        assert!(top[0].is_dir);
        let inner = children(&items, "été", &archive.join("été"));
        assert!(inner.iter().any(|e| e.name == "à lire.txt" && e.size == 7), "{}", archive.display());
        let out = root.join(format!("out-{}", extension(archive)));
        let mut step = |_: &Path, _: u64| true;
        let mut x = Extraction { dest: &out, step: &mut step, created: Vec::new(), count: 0 };
        extract(archive, &["été/à lire.txt".to_string()], &mut x).unwrap();
        assert_eq!(fs::read_to_string(out.join("à lire.txt")).unwrap(), "bonjour");
        assert_eq!((x.count, x.created.len()), (1, 1));
    }

    #[test]
    fn zip_and_7z() {
        let root = temp_dir("test").unwrap();
        let source = root.join("été");
        fs::create_dir_all(&source).unwrap();
        fs::write(source.join("à lire.txt"), "bonjour").unwrap();

        let zip_path = root.join("a.zip");
        let mut zip = zip::ZipWriter::new(File::create(&zip_path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("été/à lire.txt", options).unwrap();
        io::Write::write_all(&mut zip, b"bonjour").unwrap();
        zip.finish().unwrap();
        check(&zip_path, &root);

        let seven = root.join("a.7z");
        let mut writer = sevenz_rust2::ArchiveWriter::create(&seven).unwrap();
        writer
            .push_archive_entry(
                sevenz_rust2::ArchiveEntry::new_file("été/à lire.txt"),
                Some(File::open(source.join("à lire.txt")).unwrap()),
            )
            .unwrap();
        writer.finish().unwrap();
        check(&seven, &root);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn tar_lines_and_unsafe_names() {
        let item = parse_tar_line("-rw-rw-rw-  0 0      0          7 Jan 01 12:00 d/nom avec espaces.txt").unwrap();
        assert_eq!((item.name.as_str(), item.size, item.dir), ("d/nom avec espaces.txt", 7, false));
        assert!(safe_relative("../x").is_none());
        assert!(safe_relative("C:/x").is_none());
        assert_eq!(selected("a/b/c", &["a/b".into()]).unwrap(), PathBuf::from("b").join("c"));
    }
}
