//! « Grouper par » date, type ou taille : les éléments se rangent sous des titres, comme dans
//! l'Explorateur (en vue Détails).

use crate::i18n::tr;
use chrono::{DateTime, Datelike, Local};

use crate::fs::Entry;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GroupBy {
    Date,
    Type,
    Size,
}

pub const CHOICES: [(Option<GroupBy>, &str); 4] = [
    (None, "Aucun"),
    (Some(GroupBy::Date), "Date de modification"),
    (Some(GroupBy::Type), "Type"),
    (Some(GroupBy::Size), "Taille"),
];

/// (rang du groupe, titre) : les groupes se suivent par rang, puis par titre.
pub fn group_of(by: GroupBy, e: &Entry, size: Option<u64>, now: DateTime<Local>) -> (u8, String) {
    let (rank, title): (u8, &str) = match by {
        GroupBy::Type => {
            return if e.is_dir { (0, tr("Dossiers").into()) } else { (1, e.type_name()) };
        }
        GroupBy::Date => match e.modified.map(DateTime::<Local>::from) {
            None => (6, tr("Sans date")),
            Some(date) => {
                let days = (now.date_naive() - date.date_naive()).num_days();
                if days <= 0 {
                    (0, tr("Aujourd'hui"))
                } else if days == 1 {
                    (1, tr("Hier"))
                } else if days < 7 {
                    (2, tr("Ces 7 derniers jours"))
                } else if days < 31 {
                    (3, tr("Ces 30 derniers jours"))
                } else if date.year() == now.year() {
                    (4, tr("Plus tôt cette année"))
                } else {
                    (5, tr("Les années d'avant"))
                }
            }
        },
        GroupBy::Size => match size {
            _ if e.is_dir && size.is_none() => (0, tr("Dossiers")),
            Some(s) if s >= 1 << 30 => (1, tr("Très gros (1 Go et plus)")),
            Some(s) if s >= 100 << 20 => (2, tr("Gros (100 Mo à 1 Go)")),
            Some(s) if s >= 1 << 20 => (3, tr("Moyens (1 à 100 Mo)")),
            _ => (4, tr("Petits (moins de 1 Mo)")),
        },
    };
    (rank, title.to_string())
}

/// Une ligne de la liste groupée.
#[derive(PartialEq, Debug)]
pub enum Line {
    /// Titre d'un groupe et nombre d'éléments.
    Title(String, usize),
    /// Numéro de la ligne dans la liste.
    Item(usize),
}

/// Intercale les titres. `titles[i]` : titre du groupe de l'élément `i`, ou `None` pour une
/// ligne qui reste avec la précédente (contenu d'un dossier déplié).
pub fn lines(titles: &[Option<String>]) -> Vec<Line> {
    let mut out = Vec::new();
    let mut current: Option<usize> = None;
    for (i, title) in titles.iter().enumerate() {
        if let Some(title) = title {
            match current {
                Some(at) if matches!(&out[at], Line::Title(t, _) if t == title) => {
                    if let Line::Title(_, n) = &mut out[at] {
                        *n += 1;
                    }
                }
                _ => {
                    current = Some(out.len());
                    out.push(Line::Title(title.clone(), 1));
                }
            }
        }
        out.push(Line::Item(i));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_are_inserted_before_each_group() {
        let t = |s: &str| Some(s.to_string());
        let got = lines(&[t("A"), t("A"), None, t("B")]);
        use Line::*;
        assert_eq!(got, [Title("A".into(), 2), Item(0), Item(1), Item(2), Title("B".into(), 1), Item(3)]);
    }

    #[test]
    fn files_fall_in_the_right_group() {
        let root = crate::archive::temp_dir("groupes").unwrap();
        let file = root.join("a.txt");
        std::fs::write(&file, "x").unwrap();
        let e = Entry::stat(&file).unwrap();
        let now = Local::now();
        assert_eq!(group_of(GroupBy::Date, &e, Some(1), now).1, "Aujourd'hui");
        assert_eq!(group_of(GroupBy::Size, &e, Some(1), now).0, 4);
        assert_eq!(group_of(GroupBy::Size, &e, Some(2 << 30), now).0, 1);
        let folder = Entry::stat(&root).unwrap();
        assert_eq!(group_of(GroupBy::Type, &folder, None, now), (0, "Dossiers".into()));
        std::fs::remove_dir_all(root).unwrap();
    }
}
