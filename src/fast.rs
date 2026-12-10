//! Copie et suppression rapides : sur un SSD, traiter plusieurs petits fichiers en même temps
//! va bien plus vite que l'un après l'autre.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// Nombre de fichiers traités en même temps.
pub fn threads() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(2, 8)
}

/// Applique `work` à chaque élément, plusieurs à la fois ; les résultats gardent leur numéro.
pub fn parallel<T: Sync, R: Send>(items: &[T], count: usize, work: impl Fn(&T) -> R + Sync) -> Vec<(usize, R)> {
    let next = AtomicUsize::new(0);
    let done = Mutex::new(Vec::with_capacity(items.len()));
    std::thread::scope(|scope| {
        for _ in 0..count.min(items.len()).max(1) {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(item) = items.get(i) else { break };
                let result = work(item);
                if let Ok(mut list) = done.lock() {
                    list.push((i, result));
                }
            });
        }
    });
    let mut out = done.into_inner().unwrap_or_default();
    out.sort_by_key(|r| r.0);
    out
}

/// Ce que contient un dossier, sans suivre les liens.
#[derive(Default)]
pub struct Tree {
    /// Dossiers, les parents avant leurs enfants (le dossier de départ compris).
    pub folders: Vec<PathBuf>,
    /// (fichier, taille)
    pub files: Vec<(PathBuf, u64)>,
    /// Liens et jonctions : jamais parcourus.
    pub links: Vec<PathBuf>,
    /// Dossiers illisibles, avec la raison.
    pub unreadable: Vec<(PathBuf, String)>,
}

pub fn walk(root: &Path) -> Tree {
    let mut tree = Tree::default();
    let mut todo = vec![root.to_path_buf()];
    while let Some(folder) = todo.pop() {
        tree.folders.push(folder.clone());
        let entries = match crate::fs::read_dir(&folder) {
            Ok(e) => e,
            Err(e) => {
                tree.unreadable.push((folder, e));
                continue;
            }
        };
        for e in entries {
            if e.is_link {
                tree.links.push(e.path);
            } else if e.is_dir {
                todo.push(e.path);
            } else {
                tree.files.push((e.path, e.size));
            }
        }
    }
    tree
}

/// Supprime définitivement un dossier et son contenu. `keep_going` : pause et arrêt.
/// Rend faux si on a demandé d'arrêter.
pub fn remove_folder(root: &Path, keep_going: &(dyn Fn() -> bool + Sync)) -> Result<bool, String> {
    let tree = walk(root);
    parallel(&tree.files, threads(), |(file, _)| {
        if keep_going() {
            // Un échec est repris plus bas, avec son message.
            let _ = fs::remove_file(file);
        }
    });
    if !keep_going() {
        return Ok(false);
    }
    // Les enfants d'abord.
    for folder in tree.folders.iter().rev() {
        let _ = fs::remove_dir(folder);
    }
    if fs::symlink_metadata(root).is_err() {
        return Ok(true);
    }
    // Reste des liens ou des fichiers protégés : Rust sait les retirer sans suivre les liens.
    fs::remove_dir_all(root).map(|_| true).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn make(root: &Path, folders: usize, files: usize, size: usize) {
        let content = vec![7u8; size];
        for d in 0..folders {
            let dir = root.join(format!("dossier {d}"));
            fs::create_dir_all(&dir).unwrap();
            for f in 0..files {
                fs::write(dir.join(format!("f{f}.dat")), &content).unwrap();
            }
        }
    }

    #[test]
    fn removes_everything_but_never_follows_a_link() {
        let root = crate::archive::temp_dir("rapide").unwrap();
        let victim = root.join("a supprimer");
        let outside = root.join("a garder");
        make(&victim, 3, 20, 10);
        make(&outside, 1, 5, 10);
        let readonly = victim.join("dossier 0").join("f0.dat");
        let mut permissions = fs::metadata(&readonly).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&readonly, permissions).unwrap();
        #[cfg(windows)]
        {
            // Une jonction vers un dossier à garder.
            let _ = std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .arg(victim.join("lien"))
                .arg(&outside)
                .output();
        }
        assert!(remove_folder(&victim, &|| true).unwrap());
        assert!(!victim.exists());
        assert_eq!(walk(&outside).files.len(), 5, "ce que le lien désigne est intact");
        fs::remove_dir_all(root).unwrap();
    }

    /// Mesure sur 4000 petits fichiers : `cargo test speed -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn speed() {
        let root = crate::archive::temp_dir("vitesse").unwrap();
        let source = root.join("source");
        make(&source, 40, 100, 16 * 1024);
        let tree = walk(&source);
        let targets = |name: &str| -> Vec<(PathBuf, PathBuf)> {
            let dest = root.join(name);
            for folder in &tree.folders {
                fs::create_dir_all(dest.join(folder.strip_prefix(&source).unwrap())).unwrap();
            }
            tree.files.iter().map(|(f, _)| (f.clone(), dest.join(f.strip_prefix(&source).unwrap()))).collect()
        };
        // Comme l'application : nom provisoire puis renommage.
        let copy = |(from, to): &(PathBuf, PathBuf)| {
            let temp = to.with_extension("tmp");
            fs::copy(from, &temp).unwrap();
            fs::rename(&temp, to).unwrap();
        };
        let mut times: Vec<(String, Vec<f64>)> = Vec::new();
        let mut note = |name: &str, start: Instant| {
            let value = start.elapsed().as_secs_f64();
            match times.iter_mut().find(|t| t.0 == name) {
                Some(t) => t.1.push(value),
                None => times.push((name.to_string(), vec![value])),
            }
        };
        for round in 0..7 {
            for (i, count) in [1usize, 4, 8].into_iter().enumerate() {
                // L'ordre change à chaque tour, pour ne favoriser personne.
                let count = [1usize, 4, 8][(i + round) % 3].max(count.min(1));
                let name = format!("essai {round} {count}");
                let list = targets(&name);
                let start = Instant::now();
                parallel(&list, count, copy);
                note(&format!("copie, {count} à la fois"), start);
                let start = Instant::now();
                if count == 1 {
                    fs::remove_dir_all(root.join(&name)).unwrap();
                } else {
                    remove_folder(&root.join(&name), &|| true).unwrap();
                }
                note(&format!("suppression, {}", if count == 1 { "une par une" } else { "ensemble" }), start);
            }
        }
        for (name, mut values) in times {
            values.sort_by(f64::total_cmp);
            println!("{name} : {:.2} s (milieu de {} mesures)", values[values.len() / 2], values.len());
        }
        fs::remove_dir_all(root).unwrap();
    }
}
