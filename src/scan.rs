//! Recherche, doublons et synchronisation (calculs, sans interface).

use crate::i18n::tr;
use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use md5::{Digest, Md5};

use crate::fs::{walk, Entry};
use crate::rules::Matcher;

pub const MAX_RESULTS: usize = 20_000;

#[derive(Clone)]
pub struct FindSpec {
    pub root: PathBuf,
    pub name: String,
    pub containing: String,
    pub recurse: bool,
    pub hidden: bool,
}

/// Cherche un texte (sans tenir compte de la casse) dans les 8 premiers Mo.
fn file_contains(path: &Path, needle: &str) -> bool {
    let Ok(bytes) = crate::ops::read_head(path, 8 * 1024 * 1024) else { return false };
    String::from_utf8_lossy(&bytes).to_lowercase().contains(needle)
}

pub fn find(spec: &FindSpec, stop: &dyn Fn() -> bool) -> Vec<Entry> {
    let matcher = Matcher::new(&spec.name);
    let needle = spec.containing.to_lowercase();
    let mut out = Vec::new();
    walk(&spec.root, spec.recurse, &mut |e| {
        if (spec.hidden || !e.hidden)
            && matcher.matches(&e.name)
            && (needle.is_empty() || (!e.is_dir && file_contains(&e.path, &needle)))
        {
            out.push(e.clone());
        }
        out.len() < MAX_RESULTS && !stop()
    });
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DupeMode {
    Content,
    Name,
    NameNoExt,
    Size,
}

#[derive(Clone)]
pub struct DupeSpec {
    pub roots: Vec<PathBuf>,
    pub mode: DupeMode,
    pub recurse: bool,
    pub min_size: u64,
    /// Part de chaque fichier prise dans l'empreinte MD5 (1 à 100 %).
    pub percent: u32,
}

fn md5_part(path: &Path, size: u64, percent: u32) -> Option<[u8; 16]> {
    let mut left = if percent >= 100 { u64::MAX } else { (size as u128 * percent as u128 / 100).max(1) as u64 };
    let mut f = File::open(path).ok()?;
    let mut hash = Md5::new();
    let mut buf = vec![0u8; 64 * 1024];
    while left > 0 {
        let want = (buf.len() as u64).min(left) as usize;
        let n = f.read(&mut buf[..want]).ok()?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
        left -= n as u64;
    }
    Some(hash.finalize().into())
}

pub fn duplicates(spec: &DupeSpec, stop: &dyn Fn() -> bool) -> Vec<Vec<Entry>> {
    let mut files: BTreeMap<PathBuf, Entry> = BTreeMap::new();
    for root in &spec.roots {
        walk(root, spec.recurse, &mut |e| {
            if !e.is_dir && !e.is_link && e.size >= spec.min_size {
                files.insert(e.path.clone(), e.clone());
            }
            files.len() < 200_000 && !stop()
        });
    }
    let mut first: HashMap<String, Vec<Entry>> = HashMap::new();
    for e in files.into_values() {
        let key = match spec.mode {
            DupeMode::Content | DupeMode::Size => e.size.to_string(),
            DupeMode::Name => e.name.to_lowercase(),
            DupeMode::NameNoExt => crate::rules::split_ext(&e.name).0.to_lowercase(),
        };
        first.entry(key).or_default().push(e);
    }
    let mut groups = Vec::new();
    for group in first.into_values().filter(|g| g.len() > 1) {
        if spec.mode != DupeMode::Content {
            groups.push(group);
            continue;
        }
        let mut by_hash: HashMap<[u8; 16], Vec<Entry>> = HashMap::new();
        for e in group {
            if stop() {
                return Vec::new();
            }
            if let Some(h) = md5_part(&e.path, e.size, spec.percent) {
                by_hash.entry(h).or_default().push(e);
            }
        }
        groups.extend(by_hash.into_values().filter(|g| g.len() > 1));
    }
    groups.sort_by(|a, b| b[0].size.cmp(&a[0].size).then_with(|| a[0].path.cmp(&b[0].path)));
    groups
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Compare {
    DateAndSize,
    Newer,
    Size,
    Content,
    NameOnly,
}

#[derive(Clone)]
pub struct SyncSpec {
    pub from: PathBuf,
    pub to: PathBuf,
    pub compare: Compare,
    pub both_ways: bool,
    pub delete: bool,
    pub recurse: bool,
    pub ignore_seconds: bool,
    pub dst_compensation: bool,
    pub only_existing: bool,
    pub exclude_hidden: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    CopyRight,
    CopyLeft,
    DeleteRight,
}

#[derive(Clone)]
pub struct SyncItem {
    pub rel: PathBuf,
    pub action: Action,
    pub size: u64,
    pub enabled: bool,
}

/// Écart toléré entre deux dates (estimé : précision des disques FAT).
pub const TIME_TOLERANCE_SECS: i64 = 2;

fn secs(t: Option<SystemTime>) -> i64 {
    t.and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Différence a - b en secondes, 0 si les dates sont jugées égales.
pub fn time_diff(a: i64, b: i64, ignore_seconds: bool, dst: bool) -> i64 {
    let (a, b) = if ignore_seconds { (a - a.rem_euclid(60), b - b.rem_euclid(60)) } else { (a, b) };
    let d = a - b;
    if d.abs() <= TIME_TOLERANCE_SECS || (dst && (d.abs() - 3600).abs() <= TIME_TOLERANCE_SECS) {
        0
    } else {
        d
    }
}

fn index(root: &Path, spec: &SyncSpec, stop: &dyn Fn() -> bool) -> Result<BTreeMap<String, (PathBuf, Entry)>, String> {
    let mut out = BTreeMap::new();
    let mut error = None;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if stop() {
            return Err(tr("annulé").into());
        }
        match crate::fs::read_dir(&dir) {
            Ok(list) => {
                for e in list {
                    if e.is_link || (spec.exclude_hidden && e.hidden) {
                        continue;
                    }
                    if e.is_dir {
                        if spec.recurse {
                            stack.push(e.path.clone());
                        }
                    } else if let Ok(rel) = e.path.strip_prefix(root) {
                        out.insert(rel.to_string_lossy().to_lowercase(), (rel.to_path_buf(), e));
                    }
                }
            }
            // Un dossier illisible ne doit pas passer pour vide (risque de suppression).
            Err(e) => error = Some(format!("{} : {e}", dir.display())),
        }
    }
    match error {
        Some(e) => Err(e),
        None => Ok(out),
    }
}

fn same_content(a: &Entry, b: &Entry) -> bool {
    a.size == b.size
        && matches!((md5_part(&a.path, a.size, 100), md5_part(&b.path, b.size, 100)), (Some(x), Some(y)) if x == y)
}

pub fn compare_trees(spec: &SyncSpec, stop: &dyn Fn() -> bool) -> Result<Vec<SyncItem>, String> {
    if !spec.from.is_dir() || !spec.to.is_dir() {
        return Err(tr("Les deux dossiers doivent exister").into());
    }
    if crate::ops::is_inside(&spec.to, &spec.from) || crate::ops::is_inside(&spec.from, &spec.to) {
        return Err(tr("Les deux dossiers ne doivent pas se contenir").into());
    }
    let left = index(&spec.from, spec, stop)?;
    let right = index(&spec.to, spec, stop)?;
    let mut out = Vec::new();
    let item = |rel: &Path, action, size| SyncItem { rel: rel.to_path_buf(), action, size, enabled: true };
    for (key, (rel, a)) in &left {
        match right.get(key) {
            None => {
                if !spec.only_existing {
                    out.push(item(rel, Action::CopyRight, a.size));
                }
            }
            Some((_, b)) => {
                let d = time_diff(secs(a.modified), secs(b.modified), spec.ignore_seconds, spec.dst_compensation);
                let differs = match spec.compare {
                    Compare::DateAndSize => d != 0 || a.size != b.size,
                    Compare::Newer => d > 0 || (spec.both_ways && d < 0),
                    Compare::Size => a.size != b.size,
                    Compare::Content => !same_content(a, b),
                    Compare::NameOnly => false,
                };
                if differs {
                    if spec.both_ways && d < 0 {
                        out.push(item(rel, Action::CopyLeft, b.size));
                    } else {
                        out.push(item(rel, Action::CopyRight, a.size));
                    }
                }
            }
        }
    }
    for (key, (rel, b)) in &right {
        if !left.contains_key(key) {
            if spec.both_ways {
                if !spec.only_existing {
                    out.push(item(rel, Action::CopyLeft, b.size));
                }
            // Jamais de suppression si le fichier existe (caché ou ignoré) côté « De ».
            } else if spec.delete && std::fs::symlink_metadata(spec.from.join(rel)).is_err() {
                out.push(item(rel, Action::DeleteRight, b.size));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times() {
        assert_eq!(time_diff(100, 101, false, false), 0);
        assert_eq!(time_diff(7200, 3600, false, true), 0);
        assert_eq!(time_diff(119, 61, true, false), 0);
        assert!(time_diff(200, 100, false, false) > 0);
    }

    #[test]
    fn sync_and_dupes() {
        let root = std::env::temp_dir().join(format!("openpane-scan-{}", std::process::id()));
        let (a, b) = (root.join("a"), root.join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join("x.txt"), "same").unwrap();
        std::fs::write(a.join("y.txt"), "same").unwrap();
        std::fs::write(b.join("z.txt"), "other file").unwrap();
        let groups = duplicates(
            &DupeSpec { roots: vec![a.clone()], mode: DupeMode::Content, recurse: true, min_size: 0, percent: 100 },
            &|| false,
        );
        assert_eq!(groups.len(), 1);
        let spec = SyncSpec {
            from: a,
            to: b,
            compare: Compare::DateAndSize,
            both_ways: false,
            delete: true,
            recurse: true,
            ignore_seconds: false,
            dst_compensation: false,
            only_existing: false,
            exclude_hidden: false,
        };
        let plan = compare_trees(&spec, &|| false).unwrap();
        assert_eq!(plan.iter().filter(|i| i.action == Action::CopyRight).count(), 2);
        assert_eq!(plan.iter().filter(|i| i.action == Action::DeleteRight).count(), 1);
        std::fs::remove_dir_all(root).unwrap();
    }
}
