//! Colonnes affichées dans la liste détaillée et leur largeur.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use crate::pane::Column;

#[derive(Clone, PartialEq, Debug)]
pub struct ColumnSet {
    shown: Vec<Column>,
    widths: HashMap<Column, f32>,
    /// `None` : le nom occupe la place restante.
    pub name_width: Option<f32>,
}

impl Default for ColumnSet {
    fn default() -> ColumnSet {
        ColumnSet { shown: vec![Column::Size, Column::Type, Column::Modified], widths: HashMap::new(), name_width: None }
    }
}

impl ColumnSet {
    /// Colonnes visibles après le nom, dans l'ordre habituel.
    pub fn others(&self) -> Vec<Column> {
        Column::ALL.iter().map(|c| c.0).filter(|c| *c != Column::Name && self.shown.contains(c)).collect()
    }

    pub fn is_shown(&self, col: Column) -> bool {
        col == Column::Name || self.shown.contains(&col)
    }

    pub fn toggle(&mut self, col: Column) {
        if col == Column::Name {
            return;
        }
        match self.shown.iter().position(|c| *c == col) {
            Some(i) => {
                self.shown.remove(i);
            }
            None => self.shown.push(col),
        }
    }

    pub fn width(&self, col: Column) -> f32 {
        self.widths.get(&col).copied().unwrap_or_else(|| col.default_width())
    }

    pub fn set_width(&mut self, col: Column, width: f32) {
        self.widths.insert(col, width.clamp(30.0, 900.0));
    }

    pub fn reset(&mut self) {
        *self = ColumnSet::default();
    }

    pub fn to_lines(&self) -> Vec<String> {
        let ids: Vec<&str> = self.others().iter().map(|c| c.id()).collect();
        let mut lines = vec![format!("columns={}", ids.join(","))];
        for (col, width) in &self.widths {
            lines.push(format!("colwidth_{}={width:.0}", col.id()));
        }
        if let Some(w) = self.name_width {
            lines.push(format!("colwidth_name={w:.0}"));
        }
        lines.sort();
        lines
    }

    /// Lit une ligne ; rend faux si elle ne concerne pas les colonnes.
    pub fn load_line(&mut self, key: &str, value: &str) -> bool {
        if key == "columns" {
            self.shown = value.split(',').filter_map(Column::from_id).filter(|c| *c != Column::Name).collect();
            return true;
        }
        let Some(id) = key.strip_prefix("colwidth_") else { return false };
        let Ok(width) = value.parse::<f32>() else { return true };
        if id == "name" {
            self.name_width = Some(width.clamp(60.0, 900.0));
        } else if let Some(col) = Column::from_id(id) {
            self.set_width(col, width);
        }
        true
    }
}

/// Colonnes propres à certains dossiers. Pendant qu'on dessine un tel dossier, ses colonnes
/// prennent la place des colonnes habituelles, qui sont mises de côté.
#[derive(Default)]
pub struct FolderColumns {
    map: BTreeMap<PathBuf, ColumnSet>,
    /// Pendant le dessin : (dossier, colonnes habituelles mises de côté).
    swapped: Option<(PathBuf, ColumnSet)>,
    /// Case cochée ou décochée dans le menu, appliquée à la fin du dessin.
    pub wanted: Option<bool>,
}

impl FolderColumns {
    /// Le dossier en cours de dessin a-t-il ses propres colonnes ?
    pub fn active(&self) -> bool {
        self.swapped.is_some()
    }

    pub fn begin(&mut self, current: &mut ColumnSet, folder: &Path) {
        if let Some(own) = self.map.remove(folder) {
            self.swapped = Some((folder.to_path_buf(), std::mem::replace(current, own)));
        }
    }

    /// Remet les colonnes habituelles ; rend vrai s'il faut enregistrer.
    pub fn end(&mut self, current: &mut ColumnSet, folder: &Path) -> bool {
        let wanted = self.wanted.take();
        match self.swapped.take() {
            Some((path, usual)) => {
                let own = std::mem::replace(current, usual);
                if wanted != Some(false) {
                    self.map.insert(path, own);
                }
            }
            None => {
                if wanted == Some(true) {
                    self.map.insert(folder.to_path_buf(), current.clone());
                }
            }
        }
        wanted.is_some()
    }

    /// Lignes de réglages : les colonnes habituelles, puis celles de chaque dossier.
    pub fn lines(&self, current: &ColumnSet) -> Vec<String> {
        let mut out = match &self.swapped {
            Some((_, usual)) => usual.to_lines(),
            None => current.to_lines(),
        };
        let drawing = self.swapped.as_ref().map(|(path, _)| (path, current));
        for (path, set) in self.map.iter().chain(drawing) {
            for line in set.to_lines() {
                out.push(format!("foldercolumns={}|{line}", path.display()));
            }
        }
        out
    }

    /// Lit « dossier|ligne ».
    pub fn load(&mut self, value: &str) {
        let Some((path, line)) = value.split_once('|') else { return };
        if let Some((key, value)) = line.split_once('=') {
            self.map.entry(PathBuf::from(path)).or_default().load_line(key, value);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_folder_keeps_its_own_columns() {
        let folder = Path::new("C:\\photos");
        let mut usual = ColumnSet::default();
        let mut per = FolderColumns::default();
        // Case cochée dans ce dossier, puis une colonne ajoutée.
        per.begin(&mut usual, folder);
        per.wanted = Some(true);
        assert!(per.end(&mut usual, folder));
        per.begin(&mut usual, folder);
        usual.toggle(Column::Created);
        // Un enregistrement au milieu du dessin ne mélange pas les deux.
        let during = per.lines(&usual);
        per.end(&mut usual, folder);
        assert!(!usual.is_shown(Column::Created), "les autres dossiers ne changent pas");
        assert_eq!(during, per.lines(&usual));
        let mut again = FolderColumns::default();
        for line in &during {
            if let Some(v) = line.strip_prefix("foldercolumns=") {
                again.load(v);
            }
        }
        let mut set = ColumnSet::default();
        again.begin(&mut set, folder);
        assert!(set.is_shown(Column::Created));
        // Case décochée : retour aux colonnes habituelles.
        again.wanted = Some(false);
        again.end(&mut set, folder);
        again.begin(&mut set, folder);
        assert!(!again.active());
    }

    use super::*;

    #[test]
    fn columns_round_trip() {
        let mut set = ColumnSet::default();
        assert_eq!(set.others(), [Column::Size, Column::Type, Column::Modified]);
        set.toggle(Column::Note);
        set.toggle(Column::Type);
        set.toggle(Column::Name);
        set.set_width(Column::Note, 5000.0);
        set.set_width(Column::Size, 80.0);
        set.name_width = Some(300.0);
        assert_eq!(set.others(), [Column::Size, Column::Modified, Column::Note]);
        assert_eq!(set.width(Column::Note), 900.0);
        let mut again = ColumnSet::default();
        for line in set.to_lines() {
            let (k, v) = line.split_once('=').unwrap();
            assert!(again.load_line(k, v), "{line}");
        }
        assert_eq!(again, set);
        assert_eq!(again.width(Column::Created), Column::Created.default_width());
        assert!(!again.load_line("theme", "light"));
    }
}
