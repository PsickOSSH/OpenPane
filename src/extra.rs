//! Fenêtres des fonctions ajoutées : étiquettes et notes, métadonnées, conversion d'images,
//! suppression sécurisée, export de liste, barre d'outils, raccourcis, collections, dispositions.

use crate::i18n::tr;
use std::path::PathBuf;

use eframe::egui::{self, Color32, Key, RichText, Ui};

use crate::app::App;
use crate::commands::{self, Binding, Keymap};
use crate::dialogs::{buttons, field};
use crate::fs::Entry;
use crate::imaging::{self, Format, Resize};
use crate::listing::{self, Kind};
use crate::ops::Job;
use crate::store::{self, Label, Named, COLORS};
use crate::theme;

#[derive(Clone, PartialEq)]
pub enum Purpose {
    /// Nouvelle collection ; `add` : éléments à y mettre tout de suite.
    NewCollection { add: Vec<PathBuf> },
    RenameCollection(String),
    SaveLayout,
    SaveGroup,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Manage {
    Layouts,
    Groups,
    Collections,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Fit {
    Keep,
    Percent,
    Box,
}

pub enum Extra {
    Note { paths: Vec<PathBuf>, color: Option<u8>, note: String },
    Convert { files: Vec<PathBuf>, spec: imaging::Spec, fit: Fit, percent: u32, width: u32, height: u32, destination: String },
    Shred { files: Vec<PathBuf>, passes: u32, understood: bool },
    Export { title: String, all: Vec<Entry>, picked: Vec<Entry>, only_picked: bool, kind: Kind, path: String, message: Option<String> },
    Toolbar { ids: Vec<String> },
    Shortcuts { map: Keymap, capturing: Option<&'static str>, message: Option<String> },
    Name { purpose: Purpose, name: String },
    Openers { values: [String; 3] },
    Colors(crate::colorrules::Editor),
    Buttons(crate::custom::Editor),
    Scripts,
    Manage { kind: Manage, rename: Option<(String, String)>, error: Option<String> },
}

impl Extra {
    pub fn note(paths: Vec<PathBuf>) -> Extra {
        let first = paths.first().and_then(|p| store::labels().get(p).cloned()).unwrap_or_default();
        Extra::Note { paths, color: first.color, note: first.note }
    }

    /// Le dossier de sortie proposé est celui où se trouve l'image.
    pub fn convert(files: Vec<PathBuf>) -> Extra {
        let here = files.first().and_then(|f| f.parent()).map(|p| p.display().to_string()).unwrap_or_default();
        Extra::Convert {
            files,
            spec: imaging::Spec::default(),
            fit: Fit::Keep,
            percent: 50,
            width: 1920,
            height: 1080,
            destination: here,
        }
    }

    pub fn shred(files: Vec<PathBuf>) -> Extra {
        Extra::Shred { files, passes: 3, understood: false }
    }

    pub fn export(title: String, all: Vec<Entry>, picked: Vec<Entry>) -> Extra {
        let folder = crate::fs::home_dir().join("Documents");
        let safe: String = title.chars().map(|c| if r#"\/:*?"<>|"#.contains(c) { '-' } else { c }).collect();
        let path = folder.join(tf!("Liste de {safe}.txt")).display().to_string();
        Extra::Export { title, only_picked: !picked.is_empty(), all, picked, kind: Kind::Text, path, message: None }
    }

    pub fn toolbar(ids: &[String]) -> Extra {
        Extra::Toolbar { ids: ids.to_vec() }
    }

    pub fn shortcuts(map: &Keymap) -> Extra {
        Extra::Shortcuts { map: map.clone(), capturing: None, message: None }
    }

    pub fn name(purpose: Purpose) -> Extra {
        let name = match &purpose {
            Purpose::RenameCollection(n) => n.clone(),
            _ => String::new(),
        };
        Extra::Name { purpose, name }
    }

    pub fn openers() -> Extra {
        Extra::Openers { values: crate::fs::openers() }
    }

    pub fn manage(kind: Manage) -> Extra {
        Extra::Manage { kind, rename: None, error: None }
    }
}

fn swatch(ui: &mut Ui, index: Option<u8>, selected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::click());
    let painter = ui.painter();
    match index {
        Some(i) => {
            let (_, r, g, b) = COLORS[i as usize];
            painter.circle_filled(rect.center(), 8.0, Color32::from_rgb(r, g, b));
            resp.clone().on_hover_text(tr(COLORS[i as usize].0));
        }
        None => {
            painter.circle_stroke(rect.center(), 8.0, egui::Stroke::new(1.5_f32, theme::dim()));
            painter.line_segment(
                [rect.center() + egui::vec2(-5.0, 5.0), rect.center() + egui::vec2(5.0, -5.0)],
                egui::Stroke::new(1.5_f32, theme::dim()),
            );
            resp.clone().on_hover_text(tr("Aucune"));
        }
    }
    if selected {
        painter.circle_stroke(rect.center(), 11.0, egui::Stroke::new(2.0_f32, theme::text_color()));
    }
    resp
}

/// Affiche la fenêtre ; rend vrai quand elle doit se fermer.
pub fn show(app: &mut App, ui: &mut Ui, extra: &mut Extra) -> bool {
    let mut close = false;
    match extra {
        Extra::Note { paths, color, note } => {
            ui.heading(tr("Étiquette et note"));
            ui.label(if paths.len() == 1 { paths[0].display().to_string() } else { tf!("{} éléments", paths.len()) });
            ui.horizontal(|ui| {
                ui.label(tr("Couleur :"));
                if swatch(ui, None, color.is_none()).clicked() {
                    *color = None;
                }
                for i in 0..COLORS.len() as u8 {
                    if swatch(ui, Some(i), *color == Some(i)).clicked() {
                        *color = Some(i);
                    }
                }
            });
            ui.label(tr("Note :"));
            ui.add(egui::TextEdit::multiline(note).desired_rows(3).desired_width(420.0));
            let (ok, cancel) = buttons(ui, tr("Enregistrer"), true);
            close |= cancel;
            if ok {
                for p in paths.iter() {
                    store::labels().set(p, Label { color: *color, note: note.trim().to_string() });
                }
                store::save_labels();
                app.redraw_lists();
                close = true;
            }
        }
        Extra::Convert { files, spec, fit, percent, width, height, destination } => {
            ui.set_min_width(460.0);
            ui.heading(tf!("Convertir {} image(s)", files.len()));
            egui::Grid::new("convert").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                ui.label(tr("Format"));
                ui.horizontal(|ui| {
                    for (f, name) in Format::ALL {
                        ui.radio_value(&mut spec.format, f, name);
                    }
                });
                ui.end_row();
                ui.label(tr("Qualité JPEG"));
                ui.add_enabled(spec.format == Format::Jpeg, egui::Slider::new(&mut spec.quality, 1..=100));
                ui.end_row();
                ui.label(tr("Taille"));
                ui.vertical(|ui| {
                    ui.radio_value(fit, Fit::Keep, tr("Inchangée"));
                    ui.horizontal(|ui| {
                        ui.radio_value(fit, Fit::Percent, tr("Réduire à"));
                        ui.add_enabled(*fit == Fit::Percent, egui::DragValue::new(percent).range(1..=400).suffix(" %"));
                    });
                    ui.horizontal(|ui| {
                        ui.radio_value(fit, Fit::Box, tr("Tenir dans"));
                        ui.add_enabled(*fit == Fit::Box, egui::DragValue::new(width).range(1..=20000).suffix(" px"));
                        ui.label("×");
                        ui.add_enabled(*fit == Fit::Box, egui::DragValue::new(height).range(1..=20000).suffix(" px"));
                    });
                });
                ui.end_row();
                ui.label(tr("Rotation"));
                ui.horizontal(|ui| {
                    for (angle, name) in [(0, tr("Aucune")), (90, "90°"), (180, "180°"), (270, "270°")] {
                        ui.radio_value(&mut spec.rotate, angle, name);
                    }
                });
                ui.end_row();
                ui.label(tr("Retourner"));
                ui.horizontal(|ui| {
                    ui.checkbox(&mut spec.flip_horizontal, tr("Horizontalement"));
                    ui.checkbox(&mut spec.flip_vertical, tr("Verticalement"));
                });
                ui.end_row();
                ui.label(tr("Ajouter au nom"));
                ui.add(egui::TextEdit::singleline(&mut spec.suffix).desired_width(160.0));
                ui.end_row();
                ui.label(tr("Dossier de sortie"));
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(destination).hint_text(crate::theme::example(tr("dossier de l'image"))).desired_width(300.0));
                        crate::picker::browse_server_or_disk(ui, "convert", destination, None);
                });
                ui.end_row();
            });
            ui.label(RichText::new(tr("Les originaux ne sont jamais modifiés ni remplacés.")).color(theme::dim()));
            let folder = PathBuf::from(destination.trim());
            let on_server = crate::vfs::parse_server(destination).is_some_and(|s| crate::ftp::credentials(&s.0).is_some());
            let on_device = crate::phone::from_text(destination).is_some();
            let folder_ok = destination.trim().is_empty() || on_server || on_device || (folder.is_absolute() && folder.is_dir());
            if !folder_ok {
                ui.colored_label(theme::alert(), tr("Le dossier de sortie n'existe pas"));
            }
            let (ok, cancel) = buttons(ui, tr("Convertir"), folder_ok);
            close |= cancel;
            if ok {
                spec.resize = match fit {
                    Fit::Keep => Resize::Keep,
                    Fit::Percent => Resize::Percent(*percent),
                    Fit::Box => Resize::Fit(*width, *height),
                };
                if let Some((site, remote)) = crate::vfs::parse_server(destination) {
                    app.queue(Job::ConvertUpload { items: files.clone(), spec: spec.clone(), site, remote });
                } else if let Some(device) = crate::phone::from_text(destination) {
                    app.queue(Job::ConvertToPhone { items: files.clone(), spec: spec.clone(), folder: device });
                } else {
                    spec.dest = (!destination.trim().is_empty()).then(|| folder.clone());
                    app.queue(Job::Convert { items: files.clone(), spec: spec.clone() });
                }
                close = true;
            }
        }
        Extra::Shred { files, passes, understood } => {
            ui.heading(tr("Suppression sécurisée"));
            ui.colored_label(theme::alert(), tr("Les fichiers sont écrasés puis supprimés : ils ne passent pas par la corbeille et ne pourront jamais être récupérés."));
            ui.label(RichText::new(tr("Sur un disque SSD ou un dossier synchronisé, l'écrasement ne garantit pas l'effacement de toutes les copies.")).color(theme::dim()));
            egui::ScrollArea::vertical().max_height(140.0).show(ui, |ui| {
                for f in files.iter().take(100) {
                    ui.label(f.display().to_string());
                }
            });
            ui.horizontal(|ui| {
                ui.label(tr("Passes d'écrasement :"));
                for n in [1, 3, 7] {
                    ui.radio_value(passes, n, n.to_string());
                }
            });
            ui.checkbox(understood, tr("Je comprends que c'est définitif"));
            let (ok, cancel) = crate::dialogs::careful_buttons(ui, tr("Effacer pour toujours"), *understood);
            close |= cancel;
            if ok {
                app.queue(Job::Shred { items: files.clone(), passes: *passes });
                close = true;
            }
        }
        Extra::Export { title, all, picked, only_picked, kind, path, message } => {
            ui.set_min_width(520.0);
            ui.heading(tr("Imprimer ou enregistrer la liste"));
            ui.label(title.as_str());
            ui.horizontal(|ui| {
                for (k, name, ext) in [(Kind::Text, tr("Texte"), "txt"), (Kind::Csv, tr("Tableur (CSV)"), "csv"), (Kind::Html, tr("Page web"), "html")] {
                    if ui.radio_value(kind, k, name).changed() {
                        // L'extension du nom suit le format choisi.
                        *path = PathBuf::from(path.as_str()).with_extension(ext).display().to_string();
                    }
                }
            });
            ui.add_enabled(!picked.is_empty(), egui::Checkbox::new(only_picked, tr("Seulement les éléments sélectionnés")));
            let list: &Vec<Entry> = if *only_picked && !picked.is_empty() { picked } else { all };
            ui.label(tf!("{} élément(s)", list.len()));
            ui.horizontal(|ui| {
                ui.label(tr("Fichier :"));
                ui.add(egui::TextEdit::singleline(path).desired_width(320.0));
                let ext = match kind {
                    Kind::Text => "txt",
                    Kind::Csv => "csv",
                    Kind::Html => "html",
                };
                crate::picker::browse_server_or_disk(ui, "export", path, Some(ext));
            });
            if let Some(m) = message {
                ui.label(m.as_str());
            }
            ui.horizontal(|ui| {
                if ui.button(tr("Enregistrer")).clicked() {
                    let text = listing::render(title, list, *kind, false);
                    let server = path.trim().rsplit_once('/').filter(|_| crate::vfs::parse_server(path).is_some());
                    if let Some(device) = crate::phone::from_text(path) {
                        let made = crate::archive::temp_dir("liste").and_then(|d| {
                            let file = d.join(device.file_name().unwrap_or_default());
                            std::fs::write(&file, text).map(|_| file)
                        });
                        *message = Some(match (made, device.parent()) {
                            (Ok(file), Some(folder)) => {
                                let op = crate::phone::Op::CopyIn { files: vec![file], folder: folder.to_path_buf() };
                                app.queue(Job::Phone(op));
                                tr("Envoi vers l'appareil lancé").into()
                            }
                            (Err(e), _) => tf!("Impossible d'enregistrer : {e}"),
                            _ => tr("Choisissez un dossier de l'appareil").into(),
                        });
                    } else if let Some((folder, name)) = server {
                        // Sur un serveur : écrit dans un dossier provisoire, puis envoyé.
                        let made = crate::archive::temp_dir("liste").and_then(|d| {
                            let file = d.join(name);
                            std::fs::write(&file, text).map(|_| file)
                        });
                        *message = Some(match (made, crate::vfs::parse_server(folder)) {
                            (Ok(file), Some((site, remote))) => {
                                app.queue(Job::Upload { site, items: vec![file], remote });
                                tr("Envoi vers le serveur lancé").into()
                            }
                            (Err(e), _) => tf!("Impossible d'enregistrer : {e}"),
                            _ => tr("Adresse du serveur incomplète").into(),
                        });
                    } else {
                        let wanted = PathBuf::from(path.trim());
                        let target = if wanted.exists() { crate::ops::free_name(&wanted) } else { wanted };
                        *message = Some(match std::fs::write(&target, text) {
                            Ok(()) => tf!("Enregistré : {}", target.display()),
                            Err(e) => tf!("Impossible d'enregistrer : {e}"),
                        });
                    }
                }
                if ui.button(tr("Imprimer")).on_hover_text(tr("Ouvre la page dans le navigateur, avec la fenêtre d'impression")).clicked() {
                    let page = listing::render(title, list, Kind::Html, true);
                    let result = crate::archive::temp_dir("liste").and_then(|d| {
                        let file = d.join("liste.html");
                        std::fs::write(&file, page).map(|_| file)
                    });
                    *message = Some(match result.map_err(|e| e.to_string()).and_then(|f| crate::fs::open_with_system(&f)) {
                        Ok(()) => tr("Page envoyée au navigateur").into(),
                        Err(e) => e,
                    });
                }
                if ui.button(tr("Copier")).clicked() {
                    app.tools.clipboard_text = Some(listing::render(title, list, Kind::Text, false));
                    *message = Some(tr("Liste copiée dans le presse-papiers").into());
                }
                close |= ui.button(tr("Fermer")).clicked();
            });
        }
        Extra::Toolbar { ids } => {
            ui.set_min_width(600.0);
            ui.heading(tr("Barre d'outils"));
            ui.label(tr("Choisissez les boutons et leur ordre. Les séparateurs découpent la barre en groupes."));
            let name_of = |id: &str| -> String {
                if id == "|" {
                    tr("— séparateur —").into()
                } else if let Some(s) = commands::SPECIALS.iter().find(|s| s.0 == id) {
                    tr(s.1).to_string()
                } else {
                    commands::info_by_id(id).map(|c| tr(c.label).to_string()).unwrap_or_else(|| id.to_string())
                }
            };
            ui.columns(2, |cols| {
                cols[0].strong(tr("Boutons affichés"));
                let mut action: Option<(usize, i32)> = None;
                egui::ScrollArea::vertical().id_salt("toolbar-used").max_height(340.0).show(&mut cols[0], |ui| {
                    for (i, id) in ids.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(name_of(id));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if theme::icon_button(ui, theme::Icon::Close, true, false, tr("Retirer")).clicked() {
                                    action = Some((i, 0));
                                }
                                if theme::icon_button(ui, theme::Icon::Down, i + 1 < ids.len(), false, tr("Descendre")).clicked() {
                                    action = Some((i, 1));
                                }
                                if theme::icon_button(ui, theme::Icon::Up, i > 0, false, tr("Monter")).clicked() {
                                    action = Some((i, -1));
                                }
                            });
                        });
                    }
                });
                match action {
                    Some((i, 0)) => {
                        ids.remove(i);
                    }
                    Some((i, d)) => ids.swap(i, (i as i32 + d) as usize),
                    None => {}
                }
                cols[1].strong(tr("Boutons disponibles"));
                egui::ScrollArea::vertical().id_salt("toolbar-free").max_height(340.0).show(&mut cols[1], |ui| {
                    if ui.button(tr("Ajouter un séparateur")).clicked() {
                        ids.push("|".into());
                    }
                    let specials: Vec<(&str, &str)> =
                        commands::SPECIALS.iter().filter(|s| !ids.iter().any(|i| i == s.0)).copied().collect();
                    for (id, label) in specials {
                        let label = tr(label);
                        if ui.button(tf!("Ajouter : {label}")).clicked() {
                            ids.push(id.to_string());
                        }
                    }
                    let free: Vec<&commands::Info> = commands::COMMANDS.iter().filter(|c| !ids.iter().any(|i| i == c.id)).collect();
                    for c in free {
                        if ui.button(tf!("Ajouter : {}", tr(c.label))).clicked() {
                            ids.push(c.id.to_string());
                        }
                    }
                });
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button(tr("Enregistrer")).clicked() {
                    app.toolbar = ids.clone();
                    app.save_config();
                    close = true;
                }
                if ui.button(tr("Rétablir (comme l'Explorateur)")).clicked() {
                    *ids = commands::DEFAULT_TOOLBAR.iter().map(|s| s.to_string()).collect();
                }
                close |= ui.button(tr("Annuler")).clicked();
            });
        }
        Extra::Shortcuts { map, capturing, message } => {
            ui.set_min_width(560.0);
            ui.heading(tr("Raccourcis clavier"));
            match capturing {
                Some(id) => {
                    let label = commands::info_by_id(id).map(|c| tr(c.label)).unwrap_or("");
                    ui.colored_label(theme::accent(), tf!("Appuyez sur la combinaison voulue pour « {label} » (Échap pour annuler)…"));
                    let pressed = ui.input(|i| {
                        i.events.iter().find_map(|e| match e {
                            egui::Event::Key { key, pressed: true, modifiers, .. } => Some(Binding::from_event(*key, *modifiers)),
                            _ => None,
                        })
                    });
                    if let Some(b) = pressed {
                        if b.key == Key::Escape && !b.ctrl && !b.shift && !b.alt {
                            *capturing = None;
                        } else if !b.ctrl && !b.alt && !b.shift && b.key.name().chars().count() == 1 {
                            // Une lettre seule servirait à la saisie rapide des noms.
                            *message = Some(tr("Ajoutez Ctrl, Alt ou Maj à cette touche.").into());
                        } else {
                            let id = *id;
                            *message = map.set(id, Some(b)).map(|other| tf!("Ce raccourci appartenait à « {other} »."));
                            *capturing = None;
                        }
                    }
                }
                None => {
                    ui.label(tr("Cliquez sur « Modifier », puis sur la touche voulue."));
                }
            }
            if let Some(m) = message {
                ui.colored_label(theme::alert(), m.as_str());
            }
            egui::ScrollArea::vertical().max_height(360.0).auto_shrink([false, true]).show(ui, |ui| {
                egui::Grid::new("keys").num_columns(3).striped(true).spacing([14.0, 4.0]).show(ui, |ui| {
                    for c in commands::COMMANDS {
                        ui.label(tr(c.label));
                        let text = map.binding(c).map(|b| b.shown()).unwrap_or_else(|| "—".into());
                        ui.label(RichText::new(text).monospace());
                        ui.horizontal(|ui| {
                            if c.fixed {
                                ui.label(RichText::new(tr("réservé")).color(theme::dim()));
                            } else {
                                if ui.small_button(tr("Modifier")).clicked() {
                                    *capturing = Some(c.id);
                                    *message = None;
                                }
                                if ui.small_button(tr("Aucun")).clicked() {
                                    map.set(c.id, None);
                                }
                            }
                        });
                        ui.end_row();
                    }
                });
            });
            ui.horizontal(|ui| {
                if ui.button(tr("Enregistrer")).clicked() {
                    app.keymap = map.clone();
                    app.save_config();
                    close = true;
                }
                if ui.button(tr("Tout rétablir")).clicked() {
                    map.reset();
                }
                close |= ui.button(tr("Annuler")).clicked();
            });
        }
        Extra::Name { purpose, name } => {
            ui.heading(match purpose {
                Purpose::NewCollection { .. } => tr("Nouvelle collection"),
                Purpose::RenameCollection(_) => tr("Renommer"),
                Purpose::SaveLayout => tr("Enregistrer la disposition"),
                Purpose::SaveGroup => tr("Enregistrer les onglets en groupe"),
            });
            let enter = field(ui, name);
            let check = Named::valid_name(name);
            if let Err(e) = &check {
                if !name.is_empty() {
                    ui.colored_label(theme::alert(), e);
                }
            }
            let (ok, cancel) = buttons(ui, tr("Valider"), check.is_ok());
            close |= cancel;
            if (ok || enter) && check.is_ok() {
                let name = name.trim().to_string();
                if let Err(e) = app.finish_name(purpose, &name) {
                    app.say(e);
                } else {
                    close = true;
                }
            }
        }
        Extra::Scripts => {
            close |= crate::scripts::window(app, ui);
        }
        Extra::Buttons(editor) => {
            close |= editor.show(app, ui);
        }
        Extra::Colors(editor) => {
            close |= editor.show(app, ui);
        }
        Extra::Openers { values } => {
            ui.set_min_width(520.0);
            ui.heading(tr("Applications d'ouverture"));
            ui.label(RichText::new(tr("Un double-clic ouvre le fichier avec le programme choisi ici. Laissez vide pour utiliser celui de Windows (VLC, XnView MP… selon vos réglages Windows).")).color(theme::dim()));
            ui.add_space(6.0);
            egui::Grid::new("openers").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
                for (i, (id, label)) in crate::fs::OPENER_KINDS.iter().enumerate() {
                    ui.label(tr(label));
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut values[i]).hint_text(crate::theme::example(tr("programme de Windows"))).desired_width(300.0));
                        crate::picker::browse_program(ui, &format!("opener-{id}"), &mut values[i]);
                        if ui.button(tr("Par défaut")).clicked() {
                            values[i].clear();
                        }
                    });
                    ui.end_row();
                }
            });
            let (ok, cancel) = buttons(ui, tr("Enregistrer"), true);
            close |= cancel;
            if ok {
                crate::fs::set_openers(values.clone());
                app.save_config();
                close = true;
            }
        }
        Extra::Manage { kind, rename, error } => {
            ui.set_min_width(420.0);
            ui.heading(match kind {
                Manage::Layouts => tr("Dispositions enregistrées"),
                Manage::Groups => tr("Groupes d'onglets"),
                Manage::Collections => tr("Collections de fichiers"),
            });
            let names = app.names_of(*kind);
            if names.is_empty() {
                ui.label(tr("Rien d'enregistré pour l'instant."));
            }
            for name in names {
                ui.horizontal(|ui| match rename {
                    Some((old, new)) if *old == name => {
                        ui.add(egui::TextEdit::singleline(new).desired_width(200.0));
                        if ui.button("OK").clicked() {
                            let (old, new) = (old.clone(), new.clone());
                            *error = app.rename_in(*kind, &old, &new).err();
                            if error.is_none() {
                                *rename = None;
                            }
                        }
                        if ui.button(tr("Annuler")).clicked() {
                            *rename = None;
                        }
                    }
                    _ => {
                        ui.label(&name);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button(tr("Supprimer")).clicked() {
                                app.delete_from(*kind, &name);
                            }
                            if ui.button(tr("Renommer")).clicked() {
                                *rename = Some((name.clone(), name.clone()));
                            }
                        });
                    }
                });
            }
            if let Some(e) = error {
                ui.colored_label(theme::alert(), e.as_str());
            }
            ui.add_space(8.0);
            close |= ui.button(tr("Fermer")).clicked();
        }
    }
    close
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dialogs::Dialog;

    fn frame(ctx: &egui::Context, app: &mut App, events: Vec<egui::Event>) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0))),
            events,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| crate::dialogs::show(app, ctx));
    }

    fn key(key: Key, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
    }

    /// Chaque fenêtre se dessine sans erreur, et le choix d'un raccourci fonctionne.
    #[test]
    fn dialogs_draw_and_shortcut_capture_works() {
        let root = crate::archive::temp_dir("extra").unwrap();
        let file = root.join("photo.png");
        image::RgbImage::new(8, 8).save(&file).unwrap();
        let mut app = App::new(Some(root.join("x.png")), Some(root.clone()));
        let ctx = egui::Context::default();
        let entry = |p: &PathBuf| Entry::stat(p).unwrap();
        let dialogs = vec![
            Extra::note(vec![file.clone()]),
            Extra::convert(vec![file.clone()]),
            Extra::shred(vec![file.clone()]),
            Extra::export("Essai".into(), vec![entry(&file)], vec![entry(&file)]),
            Extra::toolbar(&app.toolbar.clone()),
            Extra::shortcuts(&app.keymap.clone()),
            Extra::name(Purpose::SaveLayout),
            Extra::manage(Manage::Layouts),
            Extra::manage(Manage::Collections),
        ];
        for d in dialogs {
            app.dialog = Some(Dialog::Extra(d));
            frame(&ctx, &mut app, Vec::new());
            frame(&ctx, &mut app, Vec::new());
            assert!(app.dialog.is_some(), "la fenêtre reste ouverte");
        }

        // Choix d'un raccourci : « Renommer » passe sur F3.
        app.dialog = Some(Dialog::Extra(Extra::Shortcuts { map: app.keymap.clone(), capturing: Some("rename"), message: None }));
        frame(&ctx, &mut app, vec![key(Key::A, egui::Modifiers::NONE)]);
        let Some(Dialog::Extra(Extra::Shortcuts { capturing, message, .. })) = &app.dialog else { panic!("fermée") };
        assert!(capturing.is_some() && message.is_some(), "une lettre seule est refusée");
        frame(&ctx, &mut app, vec![key(Key::F3, egui::Modifiers::NONE)]);
        let Some(Dialog::Extra(Extra::Shortcuts { map, capturing, .. })) = &app.dialog else { panic!("fermée") };
        assert!(capturing.is_none());
        assert_eq!(map.lookup(Key::F3, egui::Modifiers::NONE), Some(crate::app::Cmd::Rename));
        // Le raccourci d'origine de « Renommer » est libre, F3 appartient à la copie de travail.
        assert_eq!(app.keymap.lookup(Key::F3, egui::Modifiers::NONE), None);

        // Une collection créée par la fenêtre de nom.
        app.dialog = Some(Dialog::Extra(Extra::name(Purpose::NewCollection { add: vec![file.clone()] })));
        frame(&ctx, &mut app, Vec::new());
        assert!(app.finish_name(&Purpose::NewCollection { add: vec![file.clone()] }, "Essai fenêtres").is_ok());
        assert_eq!(store::collections().get("Essai fenêtres").map(|l| l.len()), Some(1));
        app.delete_from(Manage::Collections, "Essai fenêtres");
        std::fs::remove_dir_all(root).unwrap();
    }
}
