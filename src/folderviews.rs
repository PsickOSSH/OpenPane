//! Affichage retenu par dossier : « Vignettes » dans Images, « Détails » ailleurs…
//! Le choix est enregistré dès qu'on change l'affichage d'un dossier, puis repris à chaque visite.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::grouping::GroupBy;
use crate::pane::{Column, Tab, ViewMode};

/// Au-delà, les nouveaux dossiers ne sont plus retenus (le fichier de réglages reste petit).
const LIMIT: usize = 500;

fn group_id(group: Option<GroupBy>) -> &'static str {
    match group {
        None => "none",
        Some(GroupBy::Date) => "date",
        Some(GroupBy::Type) => "type",
        Some(GroupBy::Size) => "size",
    }
}

pub fn name(view: ViewMode) -> &'static str {
    match view {
        ViewMode::Details => "details",
        ViewMode::List => "list",
        ViewMode::Thumbs => "thumbs",
    }
}

/// Tri d'une liste : colonne, ordre inversé, regroupement.
pub type Sorting = (Column, bool, Option<GroupBy>);

#[derive(Default)]
pub struct FolderViews {
    pub map: HashMap<PathBuf, ViewMode>,
    pub sorts: HashMap<PathBuf, Sorting>,
}

impl FolderViews {
    /// Lit une ligne de réglage « affichage|dossier ».
    pub fn load(&mut self, value: &str) {
        let Some((view, path)) = value.split_once('|') else { return };
        let view = match view {
            "details" => ViewMode::Details,
            "list" => ViewMode::List,
            "thumbs" => ViewMode::Thumbs,
            _ => return,
        };
        self.map.insert(PathBuf::from(path), view);
    }

    /// Lit une ligne « colonne|inversé|groupe|dossier ».
    pub fn load_sort(&mut self, value: &str) {
        let mut parts = value.splitn(4, '|');
        let (Some(column), Some(reverse), Some(group), Some(path)) = (parts.next(), parts.next(), parts.next(), parts.next()) else {
            return;
        };
        let Some(column) = Column::from_id(column) else { return };
        let group = crate::grouping::CHOICES.iter().find(|c| group_id(c.0) == group).and_then(|c| c.0);
        self.sorts.insert(PathBuf::from(path), (column, reverse == "1", group));
    }

    fn sort_lines(&self) -> Vec<String> {
        self.sorts
            .iter()
            .map(|(p, (c, r, g))| format!("foldersort={}|{}|{}|{}", c.id(), u8::from(*r), group_id(*g), p.display()))
            .collect()
    }

    /// Comme `follow`, pour le tri et le regroupement.
    pub fn follow_sort(&mut self, tab: &mut Tab) -> bool {
        let now: Sorting = (tab.sort, tab.reverse, tab.group);
        let changed = match &tab.seen_sort {
            Some((path, before)) if *path == tab.path => {
                if *before == now {
                    return false;
                }
                tab.usual_sort.get_or_insert(*before);
                if self.sorts.len() < LIMIT || self.sorts.contains_key(&tab.path) {
                    self.sorts.insert(tab.path.clone(), now);
                }
                true
            }
            _ => {
                let wanted = match self.sorts.get(&tab.path) {
                    Some(saved) => {
                        let usual = if tab.seen_sort.is_some() { now } else { (Column::Name, false, None) };
                        tab.usual_sort.get_or_insert(usual);
                        Some(*saved)
                    }
                    None => tab.usual_sort.take(),
                };
                if let Some((column, reverse, group)) = wanted {
                    (tab.sort, tab.reverse, tab.group) = (column, reverse, group);
                    tab.dirty = true;
                }
                false
            }
        };
        tab.seen_sort = Some((tab.path.clone(), (tab.sort, tab.reverse, tab.group)));
        changed
    }

    pub fn lines(&self) -> Vec<String> {
        let mut lines: Vec<String> = self.map.iter().map(|(p, v)| format!("folderview={}|{}", name(*v), p.display())).collect();
        lines.extend(self.sort_lines());
        lines.sort();
        lines
    }

    fn remember(&mut self, path: &Path, view: ViewMode) {
        if self.map.len() < LIMIT || self.map.contains_key(path) {
            self.map.insert(path.to_path_buf(), view);
        }
    }

    /// À appeler à chaque image pour l'onglet affiché ; rend vrai s'il faut enregistrer.
    pub fn follow(&mut self, tab: &mut Tab) -> bool {
        match &tab.seen {
            // Même dossier, affichage changé : c'est un choix de la personne, on le retient.
            Some((path, view)) if *path == tab.path => {
                let before = *view;
                if before == tab.view {
                    return false;
                }
                // Les autres dossiers garderont l'affichage d'avant ce choix.
                tab.usual_view.get_or_insert(before);
                self.remember(&tab.path, tab.view);
                tab.seen = Some((tab.path.clone(), tab.view));
                true
            }
            // Nouveau dossier : son affichage retenu, sinon celui d'avant les dossiers retenus.
            _ => {
                match self.map.get(&tab.path) {
                    Some(saved) => {
                        // À l'ouverture de l'application, l'affichage habituel est « Détails ».
                        let usual = if tab.seen.is_some() { tab.view } else { ViewMode::Details };
                        tab.usual_view.get_or_insert(usual);
                        tab.view = *saved;
                    }
                    None => {
                        if let Some(usual) = tab.usual_view.take() {
                            tab.view = usual;
                        }
                    }
                }
                tab.seen = Some((tab.path.clone(), tab.view));
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_folder_keeps_its_sorting() {
        let root = crate::archive::temp_dir("tris").unwrap();
        let (a, b) = (root.join("a"), root.join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let mut views = FolderViews::default();
        let mut tab = Tab::new(a.clone());
        views.follow_sort(&mut tab);
        (tab.sort, tab.reverse, tab.group) = (Column::Modified, true, Some(GroupBy::Date));
        assert!(views.follow_sort(&mut tab));
        tab.navigate(b);
        views.follow_sort(&mut tab);
        assert!(tab.sort == Column::Name && !tab.reverse && tab.group.is_none(), "l'autre dossier garde le tri habituel");
        tab.navigate(a.clone());
        views.follow_sort(&mut tab);
        assert!(tab.sort == Column::Modified && tab.reverse && tab.group == Some(GroupBy::Date));
        let mut again = FolderViews::default();
        for line in views.lines() {
            if let Some(v) = line.strip_prefix("foldersort=") {
                again.load_sort(v);
            }
        }
        assert!(again.sorts.get(&a) == Some(&(Column::Modified, true, Some(GroupBy::Date))));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn each_folder_keeps_its_view() {
        let root = crate::archive::temp_dir("vues").unwrap();
        let (images, docs) = (root.join("images"), root.join("docs"));
        std::fs::create_dir_all(&images).unwrap();
        std::fs::create_dir_all(&docs).unwrap();
        let mut views = FolderViews::default();
        let mut tab = Tab::new(docs.clone());
        assert!(!views.follow(&mut tab));
        tab.navigate(images.clone());
        views.follow(&mut tab);
        tab.view = ViewMode::Thumbs;
        assert!(views.follow(&mut tab), "le choix est retenu");
        tab.navigate(docs.clone());
        views.follow(&mut tab);
        assert!(tab.view == ViewMode::Details, "les autres dossiers gardent l'affichage habituel");
        tab.navigate(images.clone());
        views.follow(&mut tab);
        assert!(tab.view == ViewMode::Thumbs);
        // Les réglages survivent à une relecture.
        let mut again = FolderViews::default();
        for line in views.lines() {
            if let Some(v) = line.strip_prefix("folderview=") {
                again.load(v);
            }
        }
        assert!(again.map.get(&images) == Some(&ViewMode::Thumbs));
        std::fs::remove_dir_all(root).unwrap();
    }
}
