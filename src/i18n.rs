//! Langues de l'interface. Le français est la langue du code ; les traductions sont dans
//! `lang/translations.tsv` (une ligne par texte, colonnes séparées par des tabulations).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

use eframe::egui::{self, pos2, vec2, Color32, Rect, Sense, Shape, Stroke, Ui};

/// (code, nom dans la langue elle-même), dans l'ordre des colonnes du tableau.
pub const LANGS: [(&str, &str); 5] = [("fr", "Français"), ("en", "English"), ("es", "Español"), ("de", "Deutsch"), ("it", "Italiano")];

/// 0 : la langue du système ; sinon 1 + position dans `LANGS`.
static CHOICE: AtomicU8 = AtomicU8::new(1);

/// Langue du système si elle est proposée, l'anglais sinon.
pub fn system() -> usize {
    static SYSTEM: OnceLock<usize> = OnceLock::new();
    *SYSTEM.get_or_init(|| LANGS.iter().position(|(code, _)| *code == system_code()).unwrap_or(1))
}

#[cfg(windows)]
fn system_code() -> String {
    // SAFETY: lecture d'un réglage, sans paramètre.
    let id = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
    match id & 0x3ff {
        0x0c => "fr",
        0x0a => "es",
        0x07 => "de",
        0x10 => "it",
        _ => "en",
    }
    .into()
}

#[cfg(not(windows))]
fn system_code() -> String {
    std::env::var("LANG").unwrap_or_default().chars().take(2).collect()
}

/// « auto » ou un code de `LANGS`.
pub fn set(choice: &str) {
    let value = LANGS.iter().position(|(code, _)| *code == choice).map_or(0, |i| i as u8 + 1);
    CHOICE.store(value, Ordering::Relaxed);
}

pub fn choice() -> &'static str {
    match CHOICE.load(Ordering::Relaxed) {
        0 => "auto",
        n => LANGS[usize::from(n) - 1].0,
    }
}

/// Position de la langue affichée dans `LANGS`.
pub fn index() -> usize {
    match CHOICE.load(Ordering::Relaxed) {
        0 => system(),
        n => usize::from(n) - 1,
    }
}

/// Choix enregistré dans les réglages (langue du système par défaut).
pub fn load_saved() {
    let config = std::fs::read_to_string(crate::app::config_file()).unwrap_or_default();
    set(config.lines().find_map(|l| l.strip_prefix("lang=")).unwrap_or("auto"));
}

/// Transforme les `\n`, `\t`, `\"` et `\\` écrits dans le tableau.
fn unescape(text: &str) -> &'static str {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some(other) => out.push(other),
            None => {}
        }
    }
    Box::leak(out.into_boxed_str())
}

fn table() -> &'static HashMap<&'static str, Vec<&'static str>> {
    static TABLE: OnceLock<HashMap<&'static str, Vec<&'static str>>> = OnceLock::new();
    TABLE.get_or_init(|| {
        include_str!("../lang/translations.tsv")
            .lines()
            .filter(|l| !l.starts_with('#'))
            .filter_map(|l| {
                let mut parts = l.split('\t').map(unescape);
                Some((parts.next()?, parts.collect()))
            })
            .collect()
    })
}

/// Le texte dans la langue choisie ; inchangé s'il n'est pas dans le tableau.
pub fn tr(french: &str) -> &str {
    match index() {
        0 => french,
        i => table().get(french).and_then(|others| others.get(i - 1)).copied().unwrap_or(french),
    }
}

/// Petit drapeau rectangulaire en couleurs, dessiné par l'application (Windows n'affiche pas les
/// emojis de drapeaux).
fn paint_flag(ui: &Ui, rect: Rect, code: &str) {
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let rgb = Color32::from_rgb;
    let fill = |r: Rect, c: Color32| {
        painter.rect_filled(r, 0.0, c);
    };
    // Bandes égales ou non : (couleur, part), de gauche à droite ou de haut en bas.
    let stripes = |vertical: bool, parts: &[(Color32, f32)]| {
        let total: f32 = parts.iter().map(|p| p.1).sum();
        let mut at = 0.0;
        for (color, part) in parts {
            let (a, b) = (at / total, (at + part) / total);
            let r = if vertical {
                Rect::from_min_max(pos2(rect.left() + rect.width() * a, rect.top()), pos2(rect.left() + rect.width() * b, rect.bottom()))
            } else {
                Rect::from_min_max(pos2(rect.left(), rect.top() + rect.height() * a), pos2(rect.right(), rect.top() + rect.height() * b))
            };
            fill(r, *color);
            at += part;
        }
    };
    let white = Color32::WHITE;
    match code {
        "fr" => stripes(true, &[(rgb(0, 38, 145), 1.0), (white, 1.0), (rgb(237, 41, 57), 1.0)]),
        "it" => stripes(true, &[(rgb(0, 146, 70), 1.0), (white, 1.0), (rgb(206, 43, 55), 1.0)]),
        "de" => stripes(false, &[(rgb(20, 20, 20), 1.0), (rgb(221, 0, 0), 1.0), (rgb(255, 206, 0), 1.0)]),
        "es" => stripes(false, &[(rgb(170, 21, 27), 1.0), (rgb(241, 191, 0), 2.0), (rgb(170, 21, 27), 1.0)]),
        _ => {
            let (blue, red) = (rgb(1, 33, 105), rgb(200, 16, 46));
            fill(rect, blue);
            let diagonals = [[rect.left_top(), rect.right_bottom()], [rect.left_bottom(), rect.right_top()]];
            for line in diagonals {
                painter.add(Shape::line_segment(line, Stroke::new(rect.height() * 0.24, white)));
            }
            for line in diagonals {
                painter.add(Shape::line_segment(line, Stroke::new(rect.height() * 0.09, red)));
            }
            let c = rect.center();
            let h = rect.height();
            fill(Rect::from_center_size(c, vec2(rect.width(), h * 0.38)), white);
            fill(Rect::from_center_size(c, vec2(h * 0.38, h)), white);
            fill(Rect::from_center_size(c, vec2(rect.width(), h * 0.22)), red);
            fill(Rect::from_center_size(c, vec2(h * 0.22, h)), red);
        }
    }
}

const FLAG: egui::Vec2 = vec2(21.0, 14.0);

/// Place laissée à gauche du texte d'un bouton pour y dessiner le drapeau.
const ROOM: &str = "        ";

fn flag_over(ui: &Ui, button: Rect, code: &str) {
    let at = Rect::from_min_size(pos2(button.left() + 5.0, button.center().y - FLAG.y / 2.0), FLAG);
    paint_flag(ui, at, code);
    // Un fin contour : le blanc reste visible sur fond clair.
    ui.painter().add(Shape::closed_line(
        vec![at.left_top(), at.right_top(), at.right_bottom(), at.left_bottom()],
        Stroke::new(1.0_f32, Color32::from_black_alpha(90)),
    ));
}

/// Menu « Langue » qui se déplie : drapeau et code de chaque langue. Rend `true` si le choix
/// vient de changer.
pub fn menu(ui: &mut Ui) -> bool {
    let current = LANGS[index()].0;
    let mut changed = false;
    let button = ui.menu_button(format!("{ROOM}{current}  ·  {}", tr("Langue")), |ui| {
        ui.set_min_width(150.0);
        let system_code = LANGS[system()].0;
        let auto = format!("{ROOM}{}", tr("Système"));
        let rows = std::iter::once(("auto", system_code, auto)).chain(LANGS.iter().map(|(code, _)| (*code, *code, format!("{ROOM}{code}"))));
        for (value, flag, label) in rows {
            let mut row = ui.add(egui::SelectableLabel::new(choice() == value, label));
            flag_over(ui, row.rect, flag);
            if let Some((_, name)) = LANGS.iter().find(|l| l.0 == value) {
                row = row.on_hover_text(*name);
            }
            ui.allocate_exact_size(vec2(0.0, 1.0), Sense::hover());
            if row.clicked() {
                set(value);
                changed = true;
                ui.close_menu();
            }
        }
    });
    flag_over(ui, button.response.rect, current);
    changed
}

#[cfg(test)]
mod tests {
    /// Chaque ligne du tableau a bien une traduction par langue.
    #[test]
    fn every_line_has_every_language() {
        for (french, others) in super::table() {
            assert_eq!(others.len(), super::LANGS.len() - 1, "{french}");
            assert!(others.iter().all(|o| !o.is_empty()), "{french}");
        }
    }
}
