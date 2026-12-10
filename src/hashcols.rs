//! Colonnes d'empreintes (MD5, SHA-1, SHA-256, CRC32) calculées en arrière-plan,
//! seulement pour les fichiers que l'on voit à l'écran.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use eframe::egui;

use crate::fs::Entry;
use crate::hashing::{hash_file, Algorithm};

/// Au-delà, le calcul serait trop long pour une colonne : on affiche un tiret.
pub const SIZE_LIMIT: u64 = 1024 * 1024 * 1024;

type Stamp = (u64, Option<SystemTime>);

/// Chaque fichier est lu une seule fois pour toutes les empreintes.
const SET: [Algorithm; 4] = [Algorithm::Md5, Algorithm::Sha1, Algorithm::Sha256, Algorithm::Crc32];

#[derive(Clone)]
enum State {
    Done(Stamp, Vec<(Algorithm, String)>),
    Failed(Stamp),
}

pub struct HashColumns {
    results: Arc<Mutex<HashMap<PathBuf, State>>>,
    asked: HashSet<(PathBuf, Stamp)>,
    send: Sender<(PathBuf, Stamp)>,
}

impl HashColumns {
    pub fn new(ctx: &egui::Context) -> HashColumns {
        let results: Arc<Mutex<HashMap<PathBuf, State>>> = Arc::default();
        let (send, receive) = channel::<(PathBuf, Stamp)>();
        let (shared, ctx) = (results.clone(), ctx.clone());
        // Un seul fil : les fichiers se lisent l'un après l'autre.
        std::thread::spawn(move || {
            for (path, stamp) in receive {
                let state = match hash_file(&path, &SET, &mut |_| true) {
                    Ok(Some(digests)) => State::Done(stamp, digests),
                    _ => State::Failed(stamp),
                };
                if let Ok(mut map) = shared.lock() {
                    map.insert(path, state);
                }
                ctx.request_repaint();
            }
        });
        HashColumns { results, asked: HashSet::new(), send }
    }

    /// Texte à afficher : l'empreinte, « … » en attendant, « — » si impossible.
    pub fn value(&mut self, entry: &Entry, algorithm: Algorithm) -> String {
        if entry.is_dir {
            return String::new();
        }
        if entry.size > SIZE_LIMIT {
            return "—".into();
        }
        let stamp: Stamp = (entry.size, entry.modified);
        if let Some(state) = self.results.lock().ok().and_then(|m| m.get(&entry.path).cloned()) {
            match state {
                State::Done(s, digests) if s == stamp => {
                    return digests.iter().find(|(a, _)| *a == algorithm).map(|(_, d)| d.clone()).unwrap_or_default();
                }
                State::Failed(s) if s == stamp => return "—".into(),
                _ => {}
            }
        }
        // Une seule demande par version du fichier.
        if self.asked.insert((entry.path.clone(), stamp)) {
            if self.asked.len() > 20_000 {
                self.asked.clear();
            }
            let _ = self.send.send((entry.path.clone(), stamp));
        }
        "…".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_once_and_follows_changes() {
        let path = std::env::temp_dir().join(format!("openpane-hashcol-{}.txt", std::process::id()));
        std::fs::write(&path, "abc").unwrap();
        let mut columns = HashColumns::new(&egui::Context::default());
        let mut entry = Entry::stat(&path).unwrap();
        assert_eq!(columns.value(&entry, Algorithm::Md5), "…");
        let wait = |columns: &mut HashColumns, entry: &Entry, algorithm| {
            for _ in 0..300 {
                let v = columns.value(entry, algorithm);
                if v != "…" {
                    return v;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            panic!("jamais calculé");
        };
        assert_eq!(wait(&mut columns, &entry, Algorithm::Md5), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(columns.value(&entry, Algorithm::Crc32), "352441c2");
        // Le fichier change : la valeur est recalculée.
        std::fs::write(&path, "abcd").unwrap();
        entry = Entry::stat(&path).unwrap();
        assert_ne!(wait(&mut columns, &entry, Algorithm::Md5), "900150983cd24fb0d6963f7d28e17f72");
        // Un dossier n'a pas d'empreinte ; un gros fichier non plus.
        let mut folder = entry.clone();
        folder.is_dir = true;
        assert_eq!(columns.value(&folder, Algorithm::Md5), "");
        let mut big = entry.clone();
        big.size = SIZE_LIMIT + 1;
        assert_eq!(columns.value(&big, Algorithm::Md5), "—");
        std::fs::remove_file(path).unwrap();
    }
}
