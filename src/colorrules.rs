//! Couleurs automatiques : « en rouge les fichiers de plus de 1 Go », « en vert les .pdf »…
//! La première règle qui correspond donne sa couleur au nom.

use crate::i18n::tr;
use std::time::{Duration, SystemTime};

use eframe::egui::{self, Color32, RichText, Ui};

use crate::app::App;
use crate::fs::Entry;
use crate::store::COLORS;
use crate::theme;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// Fichiers plus gros que N Mo.
    Bigger,
    /// Fichiers plus petits que N Mo.
    Smaller,
    /// Extensions séparées par des virgules.
    Extension,
    /// Le nom contient ce texte.
    Name,
    /// Modifiés depuis moins de N jours.
    Recent,
    /// Pas modifiés depuis plus de N jours.
    Old,
}

const KINDS: [(Kind, &str, &str, &str); 6] = [
    (Kind::Bigger, "bigger", "Fichier plus gros que (Mo)", "1000"),
    (Kind::Smaller, "smaller", "Fichier moins gros que (Mo)", "1"),
    (Kind::Extension, "ext", "Extension", "pdf, docx"),
    (Kind::Name, "name", "Le nom contient", "facture"),
    (Kind::Recent, "recent", "Modifié depuis moins de (jours)", "7"),
    (Kind::Old, "old", "Pas modifié depuis (jours)", "365"),
];

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Rule {
    pub kind: Kind,
    pub value: String,
    /// Numéro dans la liste des couleurs d'étiquette.
    pub color: u8,
}

fn info(kind: Kind) -> &'static (Kind, &'static str, &'static str, &'static str) {
    KINDS.iter().find(|k| k.0 == kind).unwrap_or(&KINDS[0])
}

/// La valeur a-t-elle un sens pour ce genre de règle ?
fn valid(kind: Kind, value: &str) -> bool {
    match kind {
        Kind::Extension | Kind::Name => !value.trim().is_empty(),
        _ => value.trim().parse::<u64>().is_ok_and(|n| n > 0),
    }
}

impl Rule {
    pub fn matches(&self, e: &Entry, now: SystemTime) -> bool {
        let value = self.value.trim();
        let number = || value.parse::<u64>().unwrap_or(u64::MAX);
        let age = || e.modified.map(|m| now.duration_since(m).unwrap_or_default());
        let days = || Duration::from_secs(number().saturating_mul(86_400));
        match self.kind {
            Kind::Bigger => !e.is_dir && e.size > number().saturating_mul(1024 * 1024),
            Kind::Smaller => !e.is_dir && e.size < number().saturating_mul(1024 * 1024),
            Kind::Extension => {
                !e.is_dir && {
                    let ext = e.extension().to_lowercase();
                    value.split([',', ';', ' ']).any(|w| !w.is_empty() && w.trim_start_matches(['*', '.']).to_lowercase() == ext)
                }
            }
            Kind::Name => e.name.to_lowercase().contains(&value.to_lowercase()),
            Kind::Recent => age().is_some_and(|a| a <= days()),
            Kind::Old => age().is_some_and(|a| a > days()),
        }
    }

    /// « genre|couleur|valeur »
    pub fn line(&self) -> String {
        format!("colorrule={}|{}|{}", info(self.kind).1, self.color, self.value)
    }

    pub fn load(text: &str) -> Option<Rule> {
        let mut parts = text.splitn(3, '|');
        let id = parts.next()?;
        let color: u8 = parts.next()?.parse().ok()?;
        let value = parts.next()?.to_string();
        let kind = KINDS.iter().find(|k| k.1 == id)?.0;
        ((color as usize) < COLORS.len() && valid(kind, &value)).then_some(Rule { kind, value, color })
    }

    fn describe(&self) -> String {
        format!("{} : {}", tr(info(self.kind).2), self.value)
    }
}

fn color32(index: u8) -> Color32 {
    let (_, r, g, b) = COLORS[(index as usize).min(COLORS.len() - 1)];
    Color32::from_rgb(r, g, b)
}

/// Couleur du nom d'après la première règle qui correspond.
pub fn color_for(rules: &[Rule], e: &Entry) -> Option<Color32> {
    if rules.is_empty() {
        return None;
    }
    let now = SystemTime::now();
    rules.iter().find(|r| r.matches(e, now)).map(|r| color32(r.color))
}

/// Fenêtre de réglage ; les changements s'appliquent tout de suite.
pub struct Editor {
    kind: Kind,
    value: String,
    color: u8,
}

impl Default for Editor {
    fn default() -> Editor {
        Editor { kind: Kind::Bigger, value: String::new(), color: 0 }
    }
}

impl Editor {
    /// Rend vrai quand on ferme la fenêtre.
    pub fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        ui.set_min_width(500.0);
        ui.heading(tr("Couleurs automatiques"));
        ui.label(RichText::new(tr("Le nom prend la couleur de la première règle qui correspond.")).color(theme::dim()));
        ui.add_space(6.0);
        let mut remove = None;
        let mut swap = None;
        let count = app.color_rules.len();
        for (i, rule) in app.color_rules.iter().enumerate() {
            ui.horizontal(|ui| {
                if theme::icon_button(ui, theme::Icon::Up, i > 0, false, tr("Monter")).clicked() {
                    swap = Some((i, i - 1));
                }
                if theme::icon_button(ui, theme::Icon::Down, i + 1 < count, false, tr("Descendre")).clicked() {
                    swap = Some((i, i + 1));
                }
                if ui.button(tr("Retirer")).clicked() {
                    remove = Some(i);
                }
                ui.colored_label(color32(rule.color), rule.describe());
            });
        }
        if app.color_rules.is_empty() {
            ui.weak(tr("Aucune règle pour l'instant."));
        }
        ui.separator();
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("color-kind").width(220.0).selected_text(tr(info(self.kind).2)).show_ui(ui, |ui| {
                for (kind, _, label, _) in KINDS {
                    if ui.selectable_value(&mut self.kind, kind, tr(label)).changed() {
                        self.value.clear();
                    }
                }
            });
            ui.add(egui::TextEdit::singleline(&mut self.value).hint_text(crate::theme::example(info(self.kind).3)).desired_width(160.0));
        });
        ui.horizontal(|ui| {
            for (i, (name, ..)) in COLORS.iter().enumerate() {
                let text = RichText::new(tr(name)).color(color32(i as u8));
                ui.selectable_value(&mut self.color, i as u8, text);
            }
        });
        if ui.add_enabled(valid(self.kind, &self.value), egui::Button::new(tr("Ajouter la règle"))).clicked() {
            app.color_rules.push(Rule { kind: self.kind, value: self.value.trim().to_string(), color: self.color });
            self.value.clear();
            app.save_config();
        }
        if let Some((a, b)) = swap {
            app.color_rules.swap(a, b);
            app.save_config();
        }
        if let Some(i) = remove {
            app.color_rules.remove(i);
            app.save_config();
        }
        ui.add_space(8.0);
        ui.button(tr("Fermer")).clicked()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_pick_files_and_survive_saving() {
        let root = crate::archive::temp_dir("couleurs").unwrap();
        let file = root.join("Facture mars.PDF");
        std::fs::write(&file, vec![0u8; 2 * 1024 * 1024]).unwrap();
        let e = Entry::stat(&file).unwrap();
        let rule = |kind, value: &str| Rule { kind, value: value.into(), color: 0 };
        let now = SystemTime::now();
        assert!(rule(Kind::Bigger, "1").matches(&e, now));
        assert!(!rule(Kind::Bigger, "3").matches(&e, now));
        assert!(rule(Kind::Smaller, "3").matches(&e, now));
        assert!(!rule(Kind::Smaller, "1").matches(&e, now));
        assert!(rule(Kind::Extension, "docx, .pdf").matches(&e, now));
        assert!(rule(Kind::Name, "facture").matches(&e, now));
        assert!(rule(Kind::Recent, "1").matches(&e, now));
        assert!(!rule(Kind::Old, "1").matches(&e, now));
        let r = rule(Kind::Name, "a|b");
        assert_eq!(Rule::load(r.line().strip_prefix("colorrule=").unwrap()), Some(r));
        assert_eq!(Rule::load("bigger|0|beaucoup"), None);
        std::fs::remove_dir_all(root).unwrap();
    }
}
