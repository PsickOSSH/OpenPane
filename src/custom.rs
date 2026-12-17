//! Boutons sur mesure : un nom, un programme et ce qu'on lui passe. Ils apparaissent dans la
//! barre d'outils et s'appliquent aux fichiers sélectionnés.
//!
//! Dans les paramètres : {fichier} = le premier sélectionné, {fichiers} = tous, {dossier} = le
//! dossier affiché. Sans paramètres, le programme reçoit les fichiers sélectionnés.

use crate::i18n::tr;
use std::path::{Path, PathBuf};

use eframe::egui::{self, RichText, Ui};

use crate::app::App;
use crate::theme;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Button {
    pub name: String,
    pub program: String,
    pub arguments: String,
}

impl Button {
    /// « nom|programme|paramètres » (ni le nom ni le programme ne peuvent contenir « | »).
    pub fn line(&self) -> String {
        format!("button={}|{}|{}", self.name, self.program, self.arguments)
    }

    pub fn load(text: &str) -> Option<Button> {
        let mut parts = text.splitn(3, '|');
        let name = parts.next()?.to_string();
        let program = parts.next()?.to_string();
        let arguments = parts.next().unwrap_or("").to_string();
        (!name.is_empty() && !program.is_empty()).then_some(Button { name, program, arguments })
    }
}

/// Découpe aux espaces ; ce qui est entre guillemets reste d'un seul morceau.
fn words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let (mut quoted, mut started) = (false, false);
    for c in text.chars() {
        if c == '"' {
            quoted = !quoted;
            started = true;
        } else if c.is_whitespace() && !quoted {
            if std::mem::take(&mut started) {
                out.push(std::mem::take(&mut word));
            }
        } else {
            word.push(c);
            started = true;
        }
    }
    if started {
        out.push(word);
    }
    out
}

/// Paramètres réellement passés au programme. Chaque fichier reste un paramètre à part,
/// quels que soient les espaces ou les signes de son nom : aucun interpréteur n'est utilisé.
pub fn arguments(template: &str, files: &[PathBuf], folder: &Path) -> Result<Vec<String>, String> {
    let all: Vec<String> = files.iter().map(|f| f.display().to_string()).collect();
    let parts = words(template);
    if parts.is_empty() {
        return Ok(all);
    }
    let mut out = Vec::new();
    for part in parts {
        if part == "{fichiers}" {
            if all.is_empty() {
                return Err(tr("Sélectionnez d'abord un ou plusieurs fichiers").into());
            }
            out.extend(all.iter().cloned());
            continue;
        }
        let mut value = part.replace("{dossier}", &folder.display().to_string());
        if value.contains("{fichier}") {
            let first = all.first().ok_or(tr("Sélectionnez d'abord un fichier"))?;
            value = value.replace("{fichier}", first);
        }
        out.push(value);
    }
    Ok(out)
}

pub fn run(app: &mut App, index: usize, side: usize) {
    let Some(button) = app.buttons.get(index).cloned() else { return };
    let tab = app.panes[side].tab();
    let folder = tab.path.clone();
    let files: Vec<PathBuf> = tab.selection_roots().into_iter().map(|e| e.path).collect();
    if tab.is_virtual() {
        return app.say(tr("Les boutons sur mesure fonctionnent sur les dossiers du disque"));
    }
    let program = Path::new(&button.program);
    // Les scripts .bat et .cmd passeraient par l'interpréteur de commandes, où un nom de
    // fichier pourrait être pris pour une commande.
    if program.extension().is_some_and(|e| e.eq_ignore_ascii_case("bat") || e.eq_ignore_ascii_case("cmd")) {
        return app.say(tr("Choisissez un programme (.exe), pas un script .bat ou .cmd"));
    }
    let result = arguments(&button.arguments, &files, &folder).and_then(|args| {
        std::process::Command::new(program)
            .args(args)
            .current_dir(&folder)
            .spawn()
            .map(|_| ())
            .map_err(|e| tf!("Impossible de lancer « {} » : {e}", button.name))
    });
    if let Err(e) = result {
        app.say(e);
    }
}

/// Fenêtre « Mes boutons ».
#[derive(Default)]
pub struct Editor {
    name: String,
    program: String,
    arguments: String,
}

impl Editor {
    /// Rend vrai quand on ferme la fenêtre.
    pub fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        ui.set_min_width(540.0);
        ui.heading(tr("Mes boutons"));
        ui.label(RichText::new(tr("Un bouton lance le programme choisi sur les fichiers sélectionnés.")).color(theme::dim()));
        ui.add_space(6.0);
        let mut remove = None;
        for (i, b) in app.buttons.iter().enumerate() {
            ui.horizontal(|ui| {
                if ui.button(tr("Retirer")).clicked() {
                    remove = Some(i);
                }
                ui.strong(&b.name);
                ui.add(egui::Label::new(RichText::new(format!("{} {}", b.program, b.arguments)).color(theme::dim())).truncate());
            });
        }
        if app.buttons.is_empty() {
            ui.weak(tr("Aucun bouton pour l'instant."));
        }
        ui.separator();
        egui::Grid::new("new-button").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
            ui.label(tr("Nom du bouton"));
            ui.add(egui::TextEdit::singleline(&mut self.name).hint_text(crate::theme::example(tr("Ouvrir dans le bloc-notes"))).desired_width(340.0));
            ui.end_row();
            ui.label(tr("Programme"));
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.program).hint_text(crate::theme::example("C:\\Windows\\notepad.exe")).desired_width(340.0));
                crate::picker::browse_program(ui, "custom-button", &mut self.program);
            });
            ui.end_row();
            ui.label(tr("Paramètres (facultatif)"));
            ui.add(egui::TextEdit::singleline(&mut self.arguments).hint_text(crate::theme::example("{fichier}")).desired_width(340.0));
            ui.end_row();
        });
        ui.label(RichText::new(tr("{fichier} : le fichier sélectionné · {fichiers} : tous · {dossier} : le dossier affiché. Vide : les fichiers sélectionnés.")).color(theme::dim()));
        let name = self.name.trim().replace('|', " ");
        let program = self.program.trim().to_string();
        let ready = !name.is_empty() && !program.contains('|') && Path::new(&program).is_file();
        if ui.add_enabled(ready, egui::Button::new(tr("Ajouter le bouton"))).clicked() {
            app.buttons.push(Button { name, program, arguments: self.arguments.trim().to_string() });
            *self = Editor::default();
            app.save_config();
        }
        if let Some(i) = remove {
            app.buttons.remove(i);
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
    fn placeholders_keep_each_file_whole() {
        let files = vec![PathBuf::from("C:\\a b\\x & y.txt"), PathBuf::from("C:\\z.txt")];
        let folder = Path::new("C:\\a b");
        let get = |t: &str| arguments(t, &files, folder).unwrap();
        assert_eq!(get(""), ["C:\\a b\\x & y.txt", "C:\\z.txt"]);
        assert_eq!(get("-n {fichier}"), ["-n", "C:\\a b\\x & y.txt"]);
        assert_eq!(get("{fichiers} --dir={dossier}"), ["C:\\a b\\x & y.txt", "C:\\z.txt", "--dir=C:\\a b"]);
        assert_eq!(get("\"deux mots\" fin"), ["deux mots", "fin"]);
        assert!(arguments("{fichier}", &[], folder).is_err());
    }

    #[test]
    fn saved_and_read_back() {
        let b = Button { name: "Bloc-notes".into(), program: "C:\\Windows\\notepad.exe".into(), arguments: "{fichier}".into() };
        assert_eq!(Button::load(b.line().strip_prefix("button=").unwrap()), Some(b));
        assert_eq!(Button::load("sans programme"), None);
    }
}
