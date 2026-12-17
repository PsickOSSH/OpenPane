//! Fenêtre « Parcourir… » intégrée à l'application, pour ne jamais ouvrir celle de Windows :
//! les lieux à gauche (accès rapide, Ce PC avec téléphone et Freebox, réseau…), le contenu à
//! droite. Un clic choisit, un double-clic ouvre.

use crate::i18n::tr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use eframe::egui::{self, pos2, vec2, Align2, Id, Key, Rect, RichText, Sense, Ui};

use crate::places::Places;
use crate::theme::{self, Icon};

const ROOT_NETWORK: &str = "::Réseau";
const ROOT_LINUX: &str = "::Linux";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Folder,
    Save,
    Program,
}

#[derive(Clone, Default)]
struct State {
    /// Dossier affiché ; vide : « Ce PC ».
    dir: PathBuf,
    /// Dossiers visités, pour le bouton « précédent ».
    back: Vec<PathBuf>,
    /// Ligne choisie d'un clic.
    chosen: Option<PathBuf>,
    /// Nom du fichier à enregistrer (mode enregistrement).
    name: String,
    /// Texte tapé pour ne montrer que certains noms.
    filter: String,
    /// Adresse en cours de saisie.
    typed: Option<String>,
    /// Nom du dossier à créer, quand on le saisit.
    new_folder: Option<String>,
    problem: Option<String>,
}

impl State {
    fn go(&mut self, dir: PathBuf) {
        if dir != self.dir {
            self.back.push(std::mem::replace(&mut self.dir, dir));
        }
        self.chosen = None;
        self.filter.clear();
        self.typed = None;
        self.new_folder = None;
        self.problem = None;
    }
}

#[derive(Clone)]
struct Row {
    name: String,
    path: PathBuf,
    is_dir: bool,
}

type Shared<T> = Arc<Mutex<Option<T>>>;

/// Résultat d'une recherche lente, lancée une fois en arrière-plan ; `None` tant qu'elle dure.
fn later<T: Clone + Send + 'static>(ctx: &egui::Context, id: Id, find: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let shared: Shared<T> = ctx.data_mut(|d| {
        d.get_temp::<Shared<T>>(id).unwrap_or_else(|| {
            let shared: Shared<T> = Arc::new(Mutex::new(None));
            d.insert_temp(id, shared.clone());
            let (out, ctx) = (shared.clone(), ctx.clone());
            std::thread::spawn(move || {
                let found = find();
                *out.lock().unwrap() = Some(found);
                ctx.request_repaint();
            });
            shared
        })
    });
    let found = shared.lock().unwrap().clone();
    found
}

/// Lieu spécial (liste d'ordinateurs, de serveurs…) : on ne peut pas y enregistrer.
fn is_list(dir: &Path) -> bool {
    dir.as_os_str().is_empty() || dir.as_os_str() == ROOT_NETWORK || dir.as_os_str() == ROOT_LINUX || dir.as_os_str() == crate::vfs::FTP_ROOT
}

/// « \\ordinateur » sans partage.
fn is_host(dir: &Path) -> bool {
    let text = dir.display().to_string();
    text.strip_prefix("\\\\").is_some_and(|rest| !rest.is_empty() && !rest.trim_end_matches('\\').contains('\\'))
}

fn parent_of(dir: &Path) -> PathBuf {
    if is_list(dir) || is_host(dir) || crate::phone::is_root(dir) {
        return PathBuf::new();
    }
    dir.parent().map(Path::to_path_buf).unwrap_or_default()
}

/// Dossier tel qu'on l'écrit dans un champ : chemin, adresse de serveur ou appareil.
fn text_of(path: &Path) -> String {
    if crate::vfs::is_ftp(path) {
        crate::vfs::display(path)
    } else if crate::phone::is_phone(path) {
        crate::phone::to_text(path)
    } else {
        path.display().to_string()
    }
}

/// L'inverse de `text_of`.
fn path_of(text: &str) -> PathBuf {
    if let Some((site, remote)) = crate::vfs::parse_server(text) {
        crate::vfs::ftp_path(&site, &remote)
    } else if let Some(device) = crate::phone::from_text(text) {
        device
    } else {
        PathBuf::from(text.trim())
    }
}

fn rows_of(places: Places) -> Vec<Row> {
    places.into_iter().map(|(name, path)| Row { name, path, is_dir: true }).collect()
}

/// Contenu d'un lieu : `None` tant qu'il n'est pas arrivé.
fn content(ctx: &egui::Context, dir: &Path, mode: Mode, devices: bool) -> Option<Result<Vec<Row>, String>> {
    let id = Id::new(("picker-content", dir, mode == Mode::Program));
    if dir.as_os_str().is_empty() {
        let mut rows: Vec<Row> = crate::fs::drives().into_iter().map(|d| Row { name: d.label, path: d.path, is_dir: true }).collect();
        if devices {
            rows.extend(rows_of(later(ctx, Id::new("picker-devices"), crate::phone::devices).unwrap_or_default()));
        }
        return Some(Ok(rows));
    }
    if dir.as_os_str() == ROOT_NETWORK {
        return later(ctx, id, crate::places::network_places).map(|p| Ok(rows_of(p)));
    }
    if dir.as_os_str() == ROOT_LINUX {
        return later(ctx, id, crate::places::linux_places).map(|p| Ok(rows_of(p)));
    }
    if dir.as_os_str() == crate::vfs::FTP_ROOT {
        let sites = crate::ftp::connected_sites();
        return Some(Ok(sites.into_iter().map(|s| Row { path: crate::vfs::ftp_path(&s, ""), name: s, is_dir: true }).collect()));
    }
    if is_host(dir) {
        let host = dir.display().to_string();
        return later(ctx, id, move || crate::places::shares_of(host)).map(|p| Ok(rows_of(p)));
    }
    let folder = dir.to_path_buf();
    if crate::vfs::is_ftp(dir) || crate::phone::is_phone(dir) {
        return later(ctx, id, move || {
            let list = match crate::vfs::ftp_split(&folder) {
                Some((site, remote)) => crate::ftp::Session::open(&site)?.list(&remote, &folder)?,
                None => crate::phone::list(&folder)?,
            };
            Ok(sorted(list.into_iter().filter(|e| e.is_dir).map(|e| Row { name: e.name, path: e.path, is_dir: true }).collect()))
        });
    }
    // Le disque répond tout de suite.
    let read = std::fs::read_dir(dir).map_err(|e| tf!("Dossier inaccessible : {e}"));
    Some(read.map(|entries| {
        let rows = entries
            .filter_map(|e| e.ok())
            .filter_map(|e| {
                let is_dir = e.path().is_dir();
                let name = e.file_name().to_string_lossy().into_owned();
                let program = name.to_lowercase().ends_with(".exe");
                let wanted = is_dir || (mode == Mode::Program && program);
                (wanted && !name.starts_with('$') && !name.starts_with('.')).then(|| Row { name, path: e.path(), is_dir })
            })
            .collect();
        sorted(rows)
    }))
}

fn sorted(mut rows: Vec<Row>) -> Vec<Row> {
    rows.sort_by_key(|r| (!r.is_dir, r.name.to_lowercase()));
    rows
}

fn icon_for(path: &Path, is_dir: bool) -> Icon {
    if crate::phone::is_root(path) {
        let name = crate::phone::display(path);
        if crate::phone::is_network(&name) {
            Icon::MediaServer
        } else {
            Icon::Phone
        }
    } else if path.as_os_str() == ROOT_NETWORK || path.as_os_str() == ROOT_LINUX || path.as_os_str() == crate::vfs::FTP_ROOT || is_host(path) {
        Icon::Computer
    } else if path.as_os_str().is_empty() {
        Icon::Computer
    } else if path.parent().is_none() {
        Icon::Drive
    } else if is_dir {
        Icon::Folder
    } else {
        Icon::File
    }
}

/// Une ligne cliquable avec son icône.
fn line(ui: &mut Ui, label: &str, path: &Path, is_dir: bool, selected: bool, height: f32) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    if selected {
        ui.painter().rect_filled(r, 4.0, theme::select());
    } else if resp.hovered() {
        ui.painter().rect_filled(r, 4.0, theme::hover());
    }
    let ir = Rect::from_min_size(pos2(r.left() + 8.0, r.center().y - 9.0), vec2(18.0, 18.0));
    if !(is_dir && crate::known::draw(ui.painter(), ir, path, false)) {
        theme::icon(ui.painter(), ir, icon_for(path, is_dir), theme::text_color());
    }
    let painter = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
    theme::text(&painter, pos2(r.left() + 34.0, r.center().y), Align2::LEFT_CENTER, label, 13.5, theme::text_color());
    resp
}

fn section(ui: &mut Ui, title: &str) {
    ui.add_space(8.0);
    ui.label(RichText::new(title).size(11.5).strong().color(theme::dim()));
}

/// Colonne de gauche ; rend le lieu cliqué.
fn sidebar(ui: &mut Ui, current: &Path, devices: bool) -> Option<PathBuf> {
    let mut go = None;
    let mut entry = |ui: &mut Ui, label: &str, path: PathBuf| {
        if line(ui, label, &path, true, current == path, 26.0).clicked() {
            go = Some(path);
        }
    };
    let home = crate::fs::home_dir();
    section(ui, tr("ACCÈS RAPIDE"));
    for (label, folder) in [
        (tr("Bureau"), "Desktop"),
        (tr("Téléchargements"), "Downloads"),
        (tr("Documents"), tr("Documents")),
        (tr("Images"), "Pictures"),
        (tr("Musique"), "Music"),
        (tr("Vidéos"), "Videos"),
    ] {
        let path = home.join(folder);
        if path.is_dir() {
            entry(ui, label, path);
        }
    }
    section(ui, tr("CE PC"));
    entry(ui, tr("Ce PC"), PathBuf::new());
    for d in crate::fs::drives() {
        entry(ui, &d.label, d.path);
    }
    if devices {
        let ctx = ui.ctx().clone();
        for (name, path) in later(&ctx, Id::new("picker-devices"), crate::phone::devices).unwrap_or_default() {
            entry(ui, &name, path);
        }
    }
    section(ui, "AILLEURS");
    entry(ui, tr("Réseau"), PathBuf::from(ROOT_NETWORK));
    entry(ui, "Linux", PathBuf::from(ROOT_LINUX));
    if devices {
        entry(ui, "FTP / SFTP", PathBuf::from(crate::vfs::FTP_ROOT));
    }
    go
}

/// Nom d'un dossier dans le fil du chemin.
fn crumb_name(path: &Path) -> String {
    if path.as_os_str() == ROOT_NETWORK {
        tr("Réseau").into()
    } else if path.as_os_str() == ROOT_LINUX {
        "Linux".into()
    } else if path.as_os_str() == crate::vfs::FTP_ROOT {
        "FTP / SFTP".into()
    } else if crate::vfs::is_ftp_root(path) {
        crate::vfs::display(path).trim_end_matches('/').to_string()
    } else {
        path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string().trim_end_matches('\\').to_string())
    }
}

/// Barre du haut : précédent, parent, chemin cliquable.
fn path_bar(ui: &mut Ui, state: &mut State) {
    let mut go = None;
    ui.horizontal(|ui| {
        if ui.add_enabled(!state.back.is_empty(), egui::Button::new(" ← ")).on_hover_text(tr("Précédent")).clicked() {
            if let Some(previous) = state.back.pop() {
                state.dir = previous;
                state.chosen = None;
                state.typed = None;
            }
        }
        if ui.add_enabled(!state.dir.as_os_str().is_empty(), egui::Button::new(" ↑ ")).on_hover_text(tr("Dossier parent")).clicked() {
            go = Some(parent_of(&state.dir));
        }
        if let Some(mut typed) = state.typed.clone() {
            let out = ui.add(egui::TextEdit::singleline(&mut typed).desired_width(ui.available_width()));
            out.request_focus();
            if ui.input(|i| i.key_pressed(Key::Enter)) {
                go = Some(path_of(&typed));
            } else if ui.input(|i| i.key_pressed(Key::Escape)) {
                state.typed = None;
            } else {
                state.typed = Some(typed);
            }
            return;
        }
        let mut parts: Vec<PathBuf> = state
            .dir
            .ancestors()
            .filter(|p| !p.as_os_str().is_empty() && p.as_os_str() != crate::phone::ROOT)
            .filter(|p| p.as_os_str() != crate::vfs::FTP_ROOT || state.dir.as_os_str() == crate::vfs::FTP_ROOT)
            .map(Path::to_path_buf)
            .collect();
        parts.reverse();
        if ui.button(tr("Ce PC")).clicked() {
            go = Some(PathBuf::new());
        }
        // Les derniers niveaux suffisent quand le chemin est long.
        let skip = parts.len().saturating_sub(4);
        if skip > 0 {
            ui.weak("› …");
        }
        for p in parts.into_iter().skip(skip) {
            ui.weak("›");
            if ui.button(crumb_name(&p)).clicked() {
                go = Some(p);
            }
        }
        ui.add_space(10.0);
        if ui.small_button(tr("Saisir…")).on_hover_text(tr("Taper ou coller une adresse")).clicked() {
            state.typed = Some(if is_list(&state.dir) { String::new() } else { text_of(&state.dir) });
        }
    });
    if let Some(p) = go {
        state.go(p);
    }
}

/// Bouton « Parcourir… » pour un dossier ; écrit le choix dans `value`.
/// `save_ext` : `Some("txt")` pour choisir un fichier à enregistrer, `None` pour un dossier.
/// Rend vrai quand un choix vient d'être fait.
pub fn browse_button(ui: &mut Ui, salt: &str, value: &mut String, save_ext: Option<&str>) -> bool {
    browse(ui, salt, value, if save_ext.is_some() { Mode::Save } else { Mode::Folder }, save_ext, false)
}

/// Comme `browse_button`, avec aussi les appareils (téléphone, Freebox) et les serveurs FTP / SFTP.
pub fn browse_server_or_disk(ui: &mut Ui, salt: &str, value: &mut String, save_ext: Option<&str>) -> bool {
    browse(ui, salt, value, if save_ext.is_some() { Mode::Save } else { Mode::Folder }, save_ext, true)
}

/// Bouton « Parcourir… » pour choisir un programme (.exe).
pub fn browse_program(ui: &mut Ui, salt: &str, value: &mut String) -> bool {
    browse(ui, salt, value, Mode::Program, None, false)
}

/// Ouvre la fenêtre du bouton `salt` sur le chemin `value`.
pub fn open(ctx: &egui::Context, salt: &str, value: &str) {
    let path = path_of(value);
    let remote = crate::vfs::is_ftp(&path) || crate::phone::is_phone(&path);
    let (dir, name) = if remote || path.is_dir() {
        (path, String::new())
    } else {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        (path.parent().filter(|d| d.is_dir()).map(Path::to_path_buf).unwrap_or_default(), name)
    };
    ctx.data_mut(|d| d.insert_temp(Id::new(("picker", salt)), State { dir, name, ..State::default() }));
}

fn browse(ui: &mut Ui, salt: &str, value: &mut String, mode: Mode, save_ext: Option<&str>, devices: bool) -> bool {
    let id = Id::new(("picker", salt));
    let ctx = ui.ctx().clone();
    if ui.button(tr("Parcourir…")).clicked() {
        if mode == Mode::Save && (crate::vfs::parse_server(value).is_some() || crate::phone::from_text(value).is_some()) {
            // Sur un serveur ou un appareil : le dernier morceau est le nom du fichier.
            let full = path_of(value);
            let name = full.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let dir = full.parent().map(Path::to_path_buf).unwrap_or_default();
            ctx.data_mut(|d| d.insert_temp(id, State { dir, name, ..State::default() }));
        } else {
            open(&ctx, salt, value);
        }
    }
    let Some(mut state) = ctx.data(|d| d.get_temp::<State>(id)) else { return false };
    let mut done: Option<PathBuf> = None;
    let mut close = false;
    let title = match mode {
        Mode::Folder => tr("Choisir un dossier"),
        Mode::Save => tr("Enregistrer sous"),
        Mode::Program => tr("Choisir un programme"),
    };
    let screen = ctx.screen_rect().size();
    let size = vec2((screen.x - 80.0).min(760.0), (screen.y - 180.0).clamp(220.0, 420.0));
    egui::Window::new(title)
        .id(id.with("window"))
        .order(egui::Order::Foreground)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .show(&ctx, |ui| {
            ui.set_width(size.x);
            ui.spacing_mut().button_padding = vec2(8.0, 4.0);
            path_bar(ui, &mut state);
            ui.separator();
            let answer = content(&ctx, &state.dir, mode, devices);
            ui.horizontal(|ui| {
                ui.set_height(size.y);
                ui.vertical(|ui| {
                    ui.set_width(200.0);
                    egui::ScrollArea::vertical().id_salt("picker-side").max_height(size.y).auto_shrink([false, false]).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        if let Some(p) = sidebar(ui, &state.dir, devices) {
                            state.go(p);
                        }
                    });
                });
                ui.separator();
                ui.vertical(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut state.filter).hint_text(crate::theme::example(tr("Filtrer les noms…"))).desired_width(f32::INFINITY));
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical().id_salt("picker-list").max_height(size.y - 30.0).auto_shrink([false, false]).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        match &answer {
                            None => {
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.label(tr("Recherche…"));
                                });
                            }
                            Some(Err(e)) => {
                                ui.colored_label(theme::alert(), e);
                            }
                            Some(Ok(rows)) => {
                                let wanted = state.filter.to_lowercase();
                                let mut enter = None;
                                let mut shown = 0;
                                for row in rows.iter().filter(|r| r.name.to_lowercase().contains(&wanted)) {
                                    shown += 1;
                                    let selected = state.chosen.as_ref() == Some(&row.path);
                                    let r = line(ui, &row.name, &row.path, row.is_dir, selected, 28.0);
                                    if r.clicked() {
                                        state.chosen = Some(row.path.clone());
                                    }
                                    if r.double_clicked() {
                                        if row.is_dir {
                                            enter = Some(row.path.clone());
                                        } else {
                                            done = Some(row.path.clone());
                                        }
                                    }
                                }
                                if shown == 0 {
                                    let message = if state.dir.as_os_str() == crate::vfs::FTP_ROOT {
                                        tr("Ouvrez d'abord un serveur dans la rubrique FTP/SFTP")
                                    } else if mode == Mode::Program {
                                        tr("Aucun programme ni dossier ici")
                                    } else {
                                        tr("Aucun sous-dossier ici")
                                    };
                                    ui.add_space(8.0);
                                    ui.weak(message);
                                }
                                if let Some(p) = enter {
                                    state.go(p);
                                }
                            }
                        }
                    });
                });
            });
            ui.separator();
            // Ce qui sera choisi : le dossier mis en surbrillance, sinon celui qu'on regarde.
            let highlighted = state.chosen.clone().filter(|_| mode != Mode::Program);
            let target = highlighted.unwrap_or_else(|| state.dir.clone());
            if mode == Mode::Save {
                ui.horizontal(|ui| {
                    ui.label(tr("Nom du fichier"));
                    ui.add(egui::TextEdit::singleline(&mut state.name).desired_width(f32::INFINITY));
                });
            }
            let shown = match mode {
                Mode::Program => state.chosen.as_ref().filter(|p| p.is_file()).map(|p| p.display().to_string()),
                _ => (!is_list(&target)).then(|| text_of(&target)),
            };
            ui.add(egui::Label::new(RichText::new(shown.clone().unwrap_or_else(|| tr("Choisissez un emplacement").into())).color(theme::dim())).truncate());
            if let Some(e) = &state.problem {
                ui.colored_label(theme::alert(), e);
            }
            ui.horizontal(|ui| {
                // Nouveau dossier : seulement sur le disque.
                let on_disk = !is_list(&state.dir) && state.dir.is_dir();
                if let Some(mut name) = state.new_folder.clone() {
                    ui.add(egui::TextEdit::singleline(&mut name).hint_text(crate::theme::example(tr("Nom du dossier"))).desired_width(180.0));
                    if ui.add_enabled(crate::rules::validate_name(&name).is_ok(), egui::Button::new(tr("Créer"))).clicked() {
                        let path = state.dir.join(&name);
                        match std::fs::create_dir(&path) {
                            Ok(()) => {
                                state.new_folder = None;
                                state.chosen = Some(path);
                                state.problem = None;
                            }
                            Err(e) => {
                                state.problem = Some(tf!("Création impossible : {e}"));
                                state.new_folder = Some(name);
                            }
                        }
                    } else {
                        state.new_folder = Some(name);
                    }
                } else if mode != Mode::Program && ui.add_enabled(on_disk, egui::Button::new(tr("Nouveau dossier"))).clicked() {
                    state.new_folder = Some(String::new());
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(tr("Annuler")).clicked() {
                        close = true;
                    }
                    let (label, can) = match mode {
                        Mode::Folder => (tr("Choisir ce dossier"), shown.is_some()),
                        Mode::Save => (tr("Enregistrer ici"), shown.is_some() && !state.name.trim().is_empty()),
                        Mode::Program => (tr("Choisir ce programme"), shown.is_some()),
                    };
                    let button = egui::Button::new(RichText::new(label).color(egui::Color32::WHITE)).fill(theme::accent());
                    if ui.add_enabled(can, button).clicked() {
                        done = Some(match mode {
                            Mode::Folder => target.clone(),
                            Mode::Save => target.join(state.name.trim()),
                            Mode::Program => state.chosen.clone().unwrap_or_default(),
                        });
                    }
                });
            });
        });
    let forget = |ctx: &egui::Context| ctx.data_mut(|d| d.remove_temp::<State>(id));
    if let Some(mut p) = done {
        if let Some(ext) = save_ext {
            if p.extension().is_none() {
                p.set_extension(ext);
            }
        }
        *value = text_of(&p);
        forget(&ctx);
        return true;
    }
    if close {
        forget(&ctx);
    } else {
        ctx.data_mut(|d| d.insert_temp(id, state));
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_are_written_and_read_back() {
        for path in [
            PathBuf::from("C:\\Users"),
            crate::phone::device_path("Mon téléphone").join("Stockage interne"),
            crate::vfs::ftp_path("sftp://moi@h", "/a/b"),
        ] {
            assert_eq!(path_of(&text_of(&path)), path);
        }
        assert!(is_host(Path::new("\\\\Freebox_Server")) && !is_host(Path::new("\\\\Freebox_Server\\Disque")));
        assert_eq!(parent_of(&crate::phone::device_path("x")), PathBuf::new());
    }

    /// La fenêtre se dessine sur « Ce PC » et dans un dossier.
    #[test]
    fn draws() {
        let ctx = egui::Context::default();
        for start in ["", "C:\\"] {
            open(&ctx, "essai", start);
            let mut value = String::new();
            for _ in 0..3 {
                let _ = ctx.run(egui::RawInput::default(), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        // Sans chercher les appareils : cela gênerait les autres essais de Windows.
                        browse_button(ui, "essai", &mut value, None);
                    });
                });
            }
        }
    }
}
