//! Taille des dossiers affichée en permanence (si on le souhaite), calculée en arrière-plan :
//! la fenêtre reste fluide et les tailles apparaissent au fur et à mesure.
//!
//! Les tailles sont gardées en mémoire. Windows prévient quand quelque chose change sur un
//! disque : seuls les dossiers touchés sont recalculés, les autres s'affichent tout de suite.
//! Pour les disques amovibles et le réseau (pas surveillés), tout est relu après un changement.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use eframe::egui;
use notify::event::{EventKind, ModifyKind};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};

/// Un dossier qui change sans arrêt n'est pas recalculé plus souvent que ça.
const PAUSE: Duration = Duration::from_secs(5);

struct Known {
    size: u64,
    /// Quelque chose a changé dedans : à recalculer (l'ancienne taille reste affichée).
    stale: bool,
    at: Instant,
}

#[derive(Default)]
struct State {
    /// Dossiers à l'écran, dans l'ordre où les calculer.
    wanted: Vec<PathBuf>,
    done: HashMap<PathBuf, Known>,
    /// Dossier en cours de calcul, et s'il a changé pendant ce temps.
    measuring: Option<(PathBuf, bool)>,
    /// Augmente quand on oublie tout : un calcul commencé avant est jeté.
    generation: u64,
}

impl State {
    /// Un fichier ou dossier a changé : les dossiers qui le contiennent sont à recalculer.
    /// `moved` : créé, supprimé ou renommé, ce qu'on savait de son contenu ne vaut plus rien.
    fn changed(&mut self, path: &Path, moved: bool) {
        for folder in path.ancestors() {
            if let Some(k) = self.done.get_mut(folder) {
                k.stale = true;
            }
        }
        if moved {
            self.done.retain(|folder, _| !folder.starts_with(path));
        }
        if let Some((folder, spoiled)) = &mut self.measuring {
            *spoiled |= path.starts_with(folder);
        }
    }

    /// Prochain dossier à calculer.
    fn next(&self) -> Option<PathBuf> {
        let never = self.wanted.iter().find(|f| !self.done.contains_key(*f));
        let old = || self.wanted.iter().find(|f| self.done.get(*f).is_some_and(|k| k.stale && k.at.elapsed() >= PAUSE));
        never.or_else(old).cloned()
    }
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    work: Condvar,
}

/// Le calculateur ; son fil démarre à la première demande.
#[derive(Default)]
pub struct Sizes {
    shared: Arc<Shared>,
    started: bool,
    /// Disques surveillés ; `None` : ce disque ne peut pas l'être.
    watched: HashMap<PathBuf, Option<RecommendedWatcher>>,
}

/// Racine du disque (« C:\ ») s'il est fixe ; les autres ne sont pas surveillés (une
/// surveillance empêcherait par exemple d'éjecter une clé USB).
fn fixed_drive(path: &Path) -> Option<PathBuf> {
    let root = path.ancestors().last()?.to_path_buf();
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
        let wide: Vec<u16> = root.as_os_str().encode_wide().chain(Some(0)).collect();
        // SAFETY: chaîne terminée par zéro. 3 = disque fixe.
        if unsafe { GetDriveTypeW(wide.as_ptr()) } != 3 {
            return None;
        }
    }
    Some(root)
}

impl Sizes {
    /// Commence à surveiller le disque de ce dossier, avant de le mesurer.
    fn watch(&mut self, folder: &Path) {
        let Some(root) = fixed_drive(folder) else { return };
        if self.watched.contains_key(&root) {
            return;
        }
        let shared = self.shared.clone();
        let watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            let Ok(mut s) = shared.state.lock() else { return };
            match event {
                Ok(e) if !e.need_rescan() => {
                    if matches!(e.kind, EventKind::Access(_)) {
                        return;
                    }
                    let moved = matches!(e.kind, EventKind::Remove(_) | EventKind::Create(_) | EventKind::Modify(ModifyKind::Name(_)));
                    for path in &e.paths {
                        s.changed(path, moved);
                    }
                }
                // Trop de changements d'un coup : on ne sait plus, tout est à revoir.
                _ => s.done.values_mut().for_each(|k| k.stale = true),
            }
        })
        .and_then(|mut w| w.watch(&root, RecursiveMode::Recursive).map(|_| w))
        .ok();
        self.watched.insert(root, watcher);
    }

    fn is_watched(watched: &HashMap<PathBuf, Option<RecommendedWatcher>>, folder: &Path) -> bool {
        folder.ancestors().last().is_some_and(|root| watched.get(root).is_some_and(Option::is_some))
    }

    /// Les dossiers dont on veut la taille maintenant ; les anciennes demandes sont abandonnées.
    pub fn want(&mut self, folders: Vec<PathBuf>, ctx: &egui::Context) {
        if !self.started && !folders.is_empty() {
            self.started = true;
            let (shared, ctx) = (self.shared.clone(), ctx.clone());
            std::thread::spawn(move || work(shared, move || ctx.request_repaint()));
        }
        let new = self.shared.state.lock().is_ok_and(|s| s.wanted != folders);
        if new {
            for folder in &folders {
                self.watch(folder);
            }
            if let Ok(mut s) = self.shared.state.lock() {
                s.wanted = folders;
                self.shared.work.notify_one();
            }
        }
    }

    pub fn get(&self, folder: &Path) -> Option<u64> {
        self.shared.state.lock().ok()?.done.get(folder).map(|k| k.size)
    }

    /// Les fichiers ont peut-être changé là où Windows ne prévient pas (clé USB, réseau).
    pub fn forget_unwatched(&mut self) {
        let watched = &self.watched;
        if let Ok(mut s) = self.shared.state.lock() {
            s.done.retain(|folder, _| Self::is_watched(watched, folder));
            s.wanted.clear();
        }
    }

    /// Tout recalculer (F5).
    pub fn forget(&mut self) {
        if let Ok(mut s) = self.shared.state.lock() {
            s.done.clear();
            s.wanted.clear();
            s.generation += 1;
        }
    }
}

fn work(shared: Arc<Shared>, changed: impl Fn()) {
    loop {
        let (folder, generation) = {
            let Ok(mut s) = shared.state.lock() else { return };
            loop {
                if let Some(next) = s.next() {
                    s.measuring = Some((next.clone(), false));
                    break (next, s.generation);
                }
                // Réveil régulier : un dossier périmé peut être à recalculer.
                let Ok((woken, _)) = shared.work.wait_timeout(s, Duration::from_secs(1)) else { return };
                s = woken;
            }
        };
        // On abandonne si le dossier n'est plus à l'écran.
        let still = || {
            shared.state.lock().is_ok_and(|s| s.generation == generation && (s.wanted.is_empty() || s.wanted.contains(&folder)))
        };
        let total = measure(&folder, &still);
        if let Ok(mut s) = shared.state.lock() {
            let spoiled = s.measuring.take().is_some_and(|m| m.1);
            if let Some(size) = total.filter(|_| s.generation == generation) {
                s.done.insert(folder, Known { size, stale: spoiled, at: Instant::now() });
                drop(s);
                changed();
            }
        }
    }
}

/// Taille totale d'un dossier, sans suivre les liens ; `None` si on a demandé d'arrêter.
pub fn measure(folder: &Path, keep_going: &dyn Fn() -> bool) -> Option<u64> {
    let mut total = 0u64;
    let mut todo = vec![folder.to_path_buf()];
    let mut seen = HashSet::new();
    let mut looked = 0u32;
    while let Some(dir) = todo.pop() {
        looked += 1;
        if looked % 64 == 1 && !keep_going() {
            return None;
        }
        if !seen.insert(dir.clone()) {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for e in entries.flatten() {
            // Sous Windows, ces informations viennent avec la liste : rien à relire.
            let Ok(meta) = e.metadata() else { continue };
            if meta.file_type().is_symlink() {
                continue;
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                if meta.file_attributes() & 0x400 != 0 && meta.is_dir() {
                    continue; // jonction
                }
            }
            if meta.is_dir() {
                todo.push(e.path());
            } else {
                total = total.saturating_add(meta.len());
            }
        }
    }
    Some(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_changed_folders_are_marked() {
        let mut s = State::default();
        for p in ["C:\\a", "C:\\a\\b", "C:\\c"] {
            s.done.insert(p.into(), Known { size: 1, stale: false, at: Instant::now() });
        }
        s.changed(Path::new("C:\\a\\fichier"), false);
        let stale = |s: &State, p: &str| s.done[Path::new(p)].stale;
        assert!(stale(&s, "C:\\a") && !stale(&s, "C:\\a\\b") && !stale(&s, "C:\\c"));
        // Un dossier renommé ou supprimé : son contenu est oublié.
        s.changed(Path::new("C:\\a"), true);
        assert_eq!(s.done.len(), 1);
    }

    /// La taille reste en mémoire, et se met à jour seule quand un fichier change.
    #[test]
    fn sizes_are_remembered_until_something_changes() {
        let root = crate::archive::temp_dir("tailles").unwrap();
        let a = root.join("a");
        std::fs::create_dir_all(a.join("b")).unwrap();
        std::fs::write(a.join("x"), vec![0u8; 100]).unwrap();
        std::fs::write(a.join("b").join("y"), vec![0u8; 50]).unwrap();
        let mut sizes = Sizes::default();
        let ctx = egui::Context::default();
        let wait = |sizes: &mut Sizes, expected: u64| {
            for _ in 0..1500 {
                sizes.want(vec![a.clone()], &ctx);
                if sizes.get(&a) == Some(expected) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("attendu {expected}, obtenu {:?}", sizes.get(&a));
        };
        wait(&mut sizes, 150);
        // Rien n'a changé : la réponse est immédiate, même après avoir regardé ailleurs.
        sizes.want(Vec::new(), &ctx);
        assert_eq!(sizes.get(&a), Some(150));
        // Un fichier ajouté : Windows prévient, la taille est refaite sans rien demander.
        std::fs::write(a.join("b").join("z"), vec![0u8; 7]).unwrap();
        wait(&mut sizes, 157);
        sizes.forget();
        wait(&mut sizes, 157);
        std::fs::remove_dir_all(root).unwrap();
    }
}
