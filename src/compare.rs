//! Comparer les deux panneaux : les noms se colorent selon ce qui diffère entre les deux
//! dossiers affichés.

use crate::i18n::tr;
use std::collections::HashMap;
use std::time::SystemTime;

use eframe::egui::{self, Color32, RichText};

use crate::app::App;
use crate::fs::Entry;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Difference {
    /// Absent de l'autre dossier.
    OnlyHere,
    Newer,
    Older,
    /// Même date mais pas la même taille.
    Different,
    Same,
}

impl Difference {
    pub fn color(self) -> Option<Color32> {
        match self {
            Difference::OnlyHere => Some(Color32::from_rgb(90, 200, 80)),
            Difference::Newer => Some(Color32::from_rgb(240, 150, 40)),
            Difference::Older => Some(Color32::from_rgb(180, 130, 240)),
            Difference::Different => Some(Color32::from_rgb(240, 90, 90)),
            Difference::Same => None,
        }
    }
}

/// Ce qu'on retient d'un élément de l'autre côté.
#[derive(Clone, Copy)]
pub struct Seen {
    is_dir: bool,
    size: u64,
    modified: Option<SystemTime>,
}

/// Les éléments d'une liste par nom (majuscules et minuscules confondues, comme Windows).
pub type Names = HashMap<String, Seen>;

pub fn names<'a>(entries: impl Iterator<Item = &'a Entry>) -> Names {
    entries
        .map(|e| (e.name.to_lowercase(), Seen { is_dir: e.is_dir, size: e.size, modified: e.modified }))
        .collect()
}

/// Les dates sont comparées à la minute près : les secondes ne comptent pas.
fn minutes(t: Option<SystemTime>) -> u64 {
    t.and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() / 60)
}

pub fn difference(e: &Entry, other: &Names) -> Difference {
    let Some(o) = other.get(&e.name.to_lowercase()).filter(|o| o.is_dir == e.is_dir) else {
        return Difference::OnlyHere;
    };
    // Le contenu des dossiers n'est pas comparé.
    if e.is_dir {
        return Difference::Same;
    }
    match minutes(e.modified).cmp(&minutes(o.modified)) {
        std::cmp::Ordering::Greater => Difference::Newer,
        std::cmp::Ordering::Less => Difference::Older,
        std::cmp::Ordering::Equal if e.size != o.size => Difference::Different,
        std::cmp::Ordering::Equal => Difference::Same,
    }
}

/// Bandeau qui explique les couleurs, tant que la comparaison est active.
pub fn legend(app: &mut App, ctx: &egui::Context) {
    if app.compare.is_none() {
        return;
    }
    egui::TopBottomPanel::bottom("compare-legend").show(ctx, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.strong(tr("Comparaison :"));
            for (difference, text) in [
                (Difference::OnlyHere, tr("■ seulement de ce côté")),
                (Difference::Newer, tr("■ plus récent")),
                (Difference::Older, tr("■ plus ancien")),
                (Difference::Different, tr("■ taille différente")),
            ] {
                ui.label(RichText::new(text).color(difference.color().unwrap_or(Color32::GRAY)));
            }
            ui.weak(tr("(sans couleur : identique)"));
            if ui.button(tr("Arrêter la comparaison")).clicked() {
                app.compare = None;
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn entry(name: &str, size: u64, minute: u64) -> Entry {
        let modified = Some(SystemTime::UNIX_EPOCH + Duration::from_secs(minute * 60 + 5));
        let path = name.into();
        Entry { name: name.into(), path, is_dir: false, is_link: false, size, modified, created: None, accessed: None, attrs: 0, hidden: false, system: false }
    }

    #[test]
    fn each_file_is_classified() {
        let other = [entry("a.txt", 1, 10), entry("b.txt", 1, 10), entry("c.txt", 1, 10), entry("D.TXT", 1, 10)];
        let other = names(other.iter());
        assert_eq!(difference(&entry("nouveau", 1, 1), &other), Difference::OnlyHere);
        assert_eq!(difference(&entry("a.txt", 1, 11), &other), Difference::Newer);
        assert_eq!(difference(&entry("b.txt", 1, 9), &other), Difference::Older);
        assert_eq!(difference(&entry("c.txt", 2, 10), &other), Difference::Different);
        assert_eq!(difference(&entry("d.txt", 1, 10), &other), Difference::Same);
    }
}
