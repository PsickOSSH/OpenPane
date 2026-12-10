//! Listes enregistrées sur le disque : étiquettes et notes, collections, groupes
//! d'onglets, dispositions. De simples fichiers texte dans le dossier de l'application.

use crate::i18n::tr;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| crate::fs::home_dir().join(".config"));
    base.join(crate::app::APP_NAME)
}

/// Écrit d'abord à côté puis remplace, pour ne jamais laisser un fichier tronqué.
pub fn write_atomic(file: &Path, text: &str) {
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let temp = file.with_extension("tmp");
    if std::fs::write(&temp, text).is_ok() {
        let _ = std::fs::rename(&temp, file);
    }
}

/// Couleurs proposées pour les étiquettes : (nom, rouge, vert, bleu).
pub const COLORS: [(&str, u8, u8, u8); 8] = [
    ("Rouge", 232, 72, 72),
    ("Orange", 240, 150, 50),
    ("Jaune", 232, 200, 50),
    ("Vert", 80, 190, 100),
    ("Bleu", 70, 150, 240),
    ("Violet", 160, 100, 220),
    ("Rose", 235, 110, 170),
    ("Gris", 150, 150, 150),
];

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Label {
    /// Position dans `COLORS`.
    pub color: Option<u8>,
    pub note: String,
}

fn key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

fn escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('\t', "\\t").replace('\r', "").replace('\n', "\\n")
}

fn unescape(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

/// Étiquettes et notes, par fichier ou dossier (sans tenir compte de la casse).
#[derive(Default)]
pub struct Labels {
    map: HashMap<String, (PathBuf, Label)>,
}

impl Labels {
    pub fn get(&self, path: &Path) -> Option<&Label> {
        self.map.get(&key(path)).map(|(_, l)| l)
    }

    pub fn set(&mut self, path: &Path, label: Label) {
        if label.color.is_none() && label.note.is_empty() {
            self.map.remove(&key(path));
        } else {
            self.map.insert(key(path), (path.to_path_buf(), label));
        }
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// Suit un élément renommé (et ce qu'il contient).
    pub fn renamed(&mut self, old: &Path, new: &Path) {
        let moved: Vec<(PathBuf, Label)> = self
            .map
            .values()
            .filter(|(p, _)| p.starts_with(old))
            .map(|(p, l)| {
                let rest = p.strip_prefix(old).unwrap_or(p);
                (new.components().chain(rest.components()).collect(), l.clone())
            })
            .collect();
        self.map.retain(|_, (p, _)| !p.starts_with(old));
        for (path, label) in moved {
            self.map.insert(key(&path), (path, label));
        }
    }

    pub fn to_text(&self) -> String {
        let mut rows: Vec<&(PathBuf, Label)> = self.map.values().collect();
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        rows.iter()
            .map(|(path, l)| {
                let color = l.color.map(|c| c.to_string()).unwrap_or_default();
                format!("{color}\t{}\t{}\n", escape(&l.note), path.display())
            })
            .collect()
    }

    pub fn from_text(text: &str) -> Labels {
        let mut labels = Labels::default();
        for line in text.lines() {
            let mut parts = line.splitn(3, '\t');
            let (Some(color), Some(note), Some(path)) = (parts.next(), parts.next(), parts.next()) else { continue };
            let color = color.parse::<u8>().ok().filter(|c| (*c as usize) < COLORS.len());
            labels.set(Path::new(path), Label { color, note: unescape(note) });
        }
        labels
    }

    pub fn load(file: &Path) -> Labels {
        Labels::from_text(&std::fs::read_to_string(file).unwrap_or_default())
    }

    pub fn save(&self, file: &Path) {
        write_atomic(file, &self.to_text());
    }
}

/// Listes nommées : chaque liste est un nom et des lignes de texte.
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Named {
    pub items: Vec<(String, Vec<String>)>,
}

impl Named {
    pub fn valid_name(name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            Err(tr("Indiquez un nom").into())
        } else if name.contains(['[', ']', '\r', '\n', '\\', '/', ':']) {
            Err(tr("Le nom ne peut pas contenir [ ] \\ / : ni de retour à la ligne").into())
        } else {
            Ok(())
        }
    }

    pub fn names(&self) -> Vec<String> {
        self.items.iter().map(|(n, _)| n.clone()).collect()
    }

    pub fn get(&self, name: &str) -> Option<&Vec<String>> {
        self.items.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, l)| l)
    }

    pub fn get_mut(&mut self, name: &str) -> Option<&mut Vec<String>> {
        self.items.iter_mut().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, l)| l)
    }

    /// Remplace la liste du même nom, ou l'ajoute.
    pub fn set(&mut self, name: &str, lines: Vec<String>) {
        let lines: Vec<String> = lines.into_iter().filter(|l| !l.contains(['\r', '\n'])).collect();
        match self.get_mut(name) {
            Some(existing) => *existing = lines,
            None => self.items.push((name.trim().to_string(), lines)),
        }
    }

    pub fn remove(&mut self, name: &str) {
        self.items.retain(|(n, _)| !n.eq_ignore_ascii_case(name));
    }

    pub fn rename(&mut self, old: &str, new: &str) -> Result<(), String> {
        Named::valid_name(new)?;
        if !old.eq_ignore_ascii_case(new) && self.get(new).is_some() {
            return Err(tr("Ce nom existe déjà").into());
        }
        if let Some(item) = self.items.iter_mut().find(|(n, _)| n.eq_ignore_ascii_case(old)) {
            item.0 = new.trim().to_string();
        }
        Ok(())
    }

    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for (name, lines) in &self.items {
            out.push_str(&format!("[{name}]\n"));
            for line in lines {
                // Une ligne qui ressemblerait à un titre est protégée par un espace.
                if line.starts_with('[') {
                    out.push(' ');
                }
                out.push_str(line);
                out.push('\n');
            }
        }
        out
    }

    pub fn from_text(text: &str) -> Named {
        let mut named = Named::default();
        let mut current: Option<(String, Vec<String>)> = None;
        for line in text.lines() {
            if line.starts_with('[') && line.ends_with(']') && line.len() > 2 {
                if let Some((name, lines)) = current.take() {
                    named.set(&name, lines);
                }
                current = Some((line[1..line.len() - 1].to_string(), Vec::new()));
            } else if let Some((_, lines)) = current.as_mut() {
                lines.push(line.strip_prefix(' ').filter(|r| r.starts_with('[')).unwrap_or(line).to_string());
            }
        }
        if let Some((name, lines)) = current {
            named.set(&name, lines);
        }
        named
    }

    pub fn load(file: &Path) -> Named {
        Named::from_text(&std::fs::read_to_string(file).unwrap_or_default())
    }

    pub fn save(&self, file: &Path) {
        write_atomic(file, &self.to_text());
    }
}

/// Les étiquettes et les collections sont partagées par toute l'application.
static LABELS: OnceLock<Mutex<Labels>> = OnceLock::new();
static COLLECTIONS: OnceLock<Mutex<Named>> = OnceLock::new();
static SAVING: AtomicBool = AtomicBool::new(true);

pub fn labels() -> MutexGuard<'static, Labels> {
    LABELS.get_or_init(|| Mutex::new(Labels::load(&data_dir().join("labels.txt")))).lock().unwrap_or_else(|e| e.into_inner())
}

pub fn collections() -> MutexGuard<'static, Named> {
    COLLECTIONS
        .get_or_init(|| Mutex::new(Named::load(&data_dir().join("collections.txt"))))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// Désactive l'enregistrement (captures d'écran et essais).
pub fn stop_saving() {
    SAVING.store(false, Ordering::Relaxed);
}

pub fn saving() -> bool {
    SAVING.load(Ordering::Relaxed)
}

pub fn save_labels() {
    if SAVING.load(Ordering::Relaxed) {
        labels().save(&data_dir().join("labels.txt"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_round_trip_and_follow_renames() {
        let mut labels = Labels::default();
        labels.set(Path::new(r"C:\Docs\Rapport.txt"), Label { color: Some(2), note: "à relire\nvite\tmerci \\ ok".into() });
        labels.set(Path::new(r"C:\Docs\Sous\a.txt"), Label { color: None, note: "dedans".into() });
        labels.set(Path::new(r"C:\Vide"), Label::default());
        let again = Labels::from_text(&labels.to_text());
        assert_eq!(again.len(), 2);
        assert_eq!(again.get(Path::new(r"c:\docs\RAPPORT.txt")).unwrap().note, "à relire\nvite\tmerci \\ ok");
        let mut again = again;
        again.renamed(Path::new(r"C:\Docs"), Path::new(r"C:\Archives"));
        assert!(again.get(Path::new(r"C:\Docs\Sous\a.txt")).is_none());
        assert_eq!(again.get(Path::new(r"C:\Archives\Sous\a.txt")).unwrap().note, "dedans");
        again.set(Path::new(r"C:\Archives\Sous\a.txt"), Label::default());
        assert_eq!(again.len(), 1);
    }

    #[test]
    fn named_lists_round_trip() {
        let mut lists = Named::default();
        lists.set("Travail", vec![r"C:\a".into(), "[piège]".into(), "".into()]);
        lists.set("Photos", vec![r"D:\b".into()]);
        lists.set("travail", vec![r"C:\z".into()]);
        assert_eq!(lists.names(), ["Travail", "Photos"]);
        let again = Named::from_text(&lists.to_text());
        assert_eq!(again, lists);
        let mut lists = lists;
        assert!(lists.rename("Photos", "Travail").is_err());
        assert!(lists.rename("Photos", "[x]").is_err());
        lists.rename("Photos", "Images").unwrap();
        assert!(lists.get("images").is_some());
        lists.remove("TRAVAIL");
        assert_eq!(lists.names(), ["Images"]);
        assert!(Named::valid_name("a/b").is_err() && Named::valid_name("  ").is_err());
    }
}
