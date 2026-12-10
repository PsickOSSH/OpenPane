//! Métadonnées de plusieurs fichiers à la fois : on montre les valeurs communes, et seuls les
//! champs que l'on change sont écrits dans chaque fichier.

use std::path::PathBuf;

use crate::stdprops::{self, Std};
use crate::winmeta;

/// Au-delà, lire tous les fichiers ferait attendre la fenêtre.
pub const LIMIT: usize = 100;

/// Valeurs communes à tous les fichiers (vide si elles diffèrent) et champs qui diffèrent.
pub fn common(all: &[Vec<String>]) -> (Vec<String>, Vec<bool>) {
    let Some(first) = all.first() else { return (Vec::new(), Vec::new()) };
    let mixed: Vec<bool> = (0..first.len()).map(|i| all.iter().any(|v| v.get(i) != first.get(i))).collect();
    let values = first.iter().zip(&mixed).map(|(v, m)| if *m { String::new() } else { v.clone() }).collect();
    (values, mixed)
}

/// Attributs cochés partout, et dates identiques partout (sinon vides).
pub fn common_std(paths: &[PathBuf]) -> Option<Std> {
    let mut all = paths.iter().filter_map(|p| stdprops::read(p));
    let mut out = all.next()?;
    for s in all {
        out.attrs &= s.attrs;
        if s.created != out.created {
            out.created.clear();
        }
        if s.modified != out.modified {
            out.modified.clear();
        }
    }
    Some(out)
}

/// Écrit dans chaque fichier ce qui a changé entre `before` et `now` ; rend les erreurs.
pub fn apply(paths: &[PathBuf], before: &[String], now: &[String], std_before: Option<&Std>, std_now: Option<&Std>) -> Vec<String> {
    let mut errors = Vec::new();
    for path in paths {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut found = Vec::new();
        if before != now {
            let mut values = winmeta::read_fields(path);
            for (i, value) in values.iter_mut().enumerate() {
                if before.get(i) != now.get(i) {
                    *value = now[i].clone();
                }
            }
            found.extend(winmeta::write_fields(path, &values));
        }
        if let (Some(a), Some(b), Some(own)) = (std_before, std_now, stdprops::read(path)) {
            if a != b {
                let mut wanted = own.clone();
                let changed = a.attrs ^ b.attrs;
                wanted.attrs = (own.attrs & !changed) | (b.attrs & changed);
                if a.created != b.created {
                    wanted.created = b.created.clone();
                }
                if a.modified != b.modified {
                    wanted.modified = b.modified.clone();
                }
                found.extend(stdprops::write(path, &own, &wanted));
            }
        }
        errors.extend(found.into_iter().map(|e| format!("{name} — {e}")));
    }
    errors
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn one_change_reaches_every_file_and_keeps_the_rest() {
        let root = crate::archive::temp_dir("plusieurs").unwrap();
        let files: Vec<PathBuf> = ["a.jpg", "b.jpg"].iter().map(|n| root.join(n)).collect();
        let title = winmeta::FIELDS.iter().position(|f| f.1 == "System.Title").unwrap();
        let comment = winmeta::FIELDS.iter().position(|f| f.1 == "System.Comment").unwrap();
        for (i, f) in files.iter().enumerate() {
            image::RgbImage::from_pixel(16, 16, image::Rgb([9, 9, 9])).save(f).unwrap();
            let mut v = winmeta::read_fields(f);
            v[title] = format!("titre {i}");
            assert!(winmeta::write_fields(f, &v).is_empty());
        }
        let all: Vec<Vec<String>> = files.iter().map(|f| winmeta::read_fields(f)).collect();
        let (before, mixed) = common(&all);
        assert!(mixed[title] && before[title].is_empty());
        let mut now = before.clone();
        now[comment] = "vacances".into();
        let std = common_std(&files);
        assert!(apply(&files, &before, &now, std.as_ref(), std.as_ref()).is_empty());
        for (i, f) in files.iter().enumerate() {
            let v = winmeta::read_fields(f);
            assert_eq!(v[comment], "vacances");
            assert_eq!(v[title], format!("titre {i}"), "ce qu'on n'a pas touché reste");
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
