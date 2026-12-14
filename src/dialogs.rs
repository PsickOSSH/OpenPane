//! Boîtes de dialogue.

use crate::i18n::tr;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use eframe::egui::{self, Key, RichText, Ui};

use crate::app::{App, APP_NAME};
use crate::fs::Entry;
use crate::ops::{Job, Undo};
use crate::vfs;
use crate::rules::{self, format_date, format_size, CaseMode, Matcher, RenameMode, RenameSpec};
use crate::theme;

pub enum Dialog {
    Rename { entry: Entry, name: String },
    AdvancedRename { files: Vec<Entry>, spec: RenameSpec },
    NewItem { dir: PathBuf, name: String, folder: bool },
    ConfirmDelete { files: Vec<PathBuf>, permanent: bool },
    ConfirmDrop { files: Vec<PathBuf>, dest: PathBuf, moving: bool },
    CopyTo { files: Vec<PathBuf>, dest: String, moving: bool },
    Archive { files: Vec<PathBuf>, dir: PathBuf, name: String },
    SelectPattern { pattern: String, filter: bool },
    Properties { entries: Vec<Entry> },
    Report { title: String, lines: Vec<String> },
    AddFtp { url: String },
    Tasks,
    NetLogin { host: String, user: String, password: String, error: Option<String> },
    FtpLogin { side: usize, site: String, user: String, password: String },
    ConfirmRemoteDelete { site: String, items: Vec<(String, bool)> },
    ConfirmZipDelete { archive: PathBuf, members: Vec<String> },
    ConfirmPhoneDelete { items: Vec<PathBuf> },
    ConfirmEmptyTrash,
    /// Réponse à la recherche d'une mise à jour.
    Update(Result<crate::update::Release, String>),
    /// Avertissement avant d'afficher la taille des dossiers.
    ConfirmFolderSizes,
    ConfirmUndo { what: String },
    OpenArchive { path: PathBuf, side: usize, remember: bool },
    Extra(crate::extra::Extra),
    Help,
}

fn same_name(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// Renomme un élément, où qu'il soit : disque, ZIP, serveur ou téléphone.
pub(crate) fn rename_entry(app: &mut App, entry: &Entry, name: &str) {
    if crate::phone::is_phone(&entry.path) {
        if name != entry.name {
            app.queue(Job::Phone(crate::phone::Op::Rename { item: entry.path.clone(), name: name.to_string() }));
        }
    } else if let Some((archive, inner)) = vfs::inside_archive(&entry.path) {
        if name != entry.name {
            let change = crate::zipedit::Change::Rename { from: inner, name: name.to_string() };
            app.queue(Job::ZipEdit { archive, change });
        }
    } else if let Some((site, remote)) = vfs::ftp_split(&entry.path) {
        if name != entry.name {
            let parent = remote.rsplit_once('/').map(|p| p.0).unwrap_or("");
            let to = crate::ftp::join(parent, name);
            app.queue(Job::RemoteRename { site, from: remote, to });
        }
    } else if name != entry.name {
        let to = entry.path.with_file_name(name);
        match rename_batch(&[(entry.path.clone(), to.clone())]) {
            Ok(()) => {
                app.path_renamed(&entry.path, &to);
                app.labels_renamed(&entry.path, &to);
                app.remember(Undo::Rename(vec![(entry.path.clone(), to)]));
            }
            // Faute de droits : Windows les demande et renomme lui-même.
            Err(e) if crate::elevated::refused(&e) => {
                match crate::elevated::run(&[crate::elevated::Task::Rename(entry.path.clone(), name.to_string())]) {
                    Ok(()) => {
                        app.path_renamed(&entry.path, &to);
                        app.labels_renamed(&entry.path, &to);
                    }
                    Err(e) => app.say(e),
                }
            }
            Err(e) => app.say(e),
        }
        app.refresh_all();
    }
}

/// Renomme un lot en deux temps (les échanges de noms sont permis) ; tout ou rien.
pub fn rename_batch(pairs: &[(PathBuf, PathBuf)]) -> Result<(), String> {
    let sources: Vec<&PathBuf> = pairs.iter().map(|p| &p.0).collect();
    let mut targets = HashSet::new();
    for (from, to) in pairs {
        if !targets.insert(to.to_string_lossy().to_lowercase()) {
            return Err(tf!("Deux fichiers recevraient le même nom : {}", to.display()));
        }
        if std::fs::symlink_metadata(from).is_err() {
            return Err(tf!("Introuvable : {}", from.display()));
        }
        if std::fs::symlink_metadata(to).is_ok() && !sources.iter().any(|s| same_name(s, to)) {
            return Err(tf!("Ce nom existe déjà : {}", to.display()));
        }
    }
    let temps: Vec<PathBuf> = pairs
        .iter()
        .enumerate()
        .map(|(i, (from, _))| from.with_file_name(format!(".openpane-{}-{i}.tmp", std::process::id())))
        .collect();
    for i in 0..pairs.len() {
        if let Err(e) = std::fs::rename(&pairs[i].0, &temps[i]) {
            for j in 0..i {
                let _ = std::fs::rename(&temps[j], &pairs[j].0);
            }
            return Err(format!("{} : {e}", pairs[i].0.display()));
        }
    }
    for i in 0..pairs.len() {
        let result = if std::fs::symlink_metadata(&pairs[i].1).is_ok() {
            Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, tr("ce nom existe déjà")))
        } else {
            std::fs::rename(&temps[i], &pairs[i].1)
        };
        if let Err(e) = result {
            for j in 0..i {
                let _ = std::fs::rename(&pairs[j].1, &temps[j]);
            }
            for j in 0..pairs.len() {
                let _ = std::fs::rename(&temps[j], &pairs[j].0);
            }
            return Err(format!("{} : {e}", pairs[i].1.display()));
        }
    }
    Ok(())
}

pub(crate) fn buttons(ui: &mut Ui, ok: &str, enabled: bool) -> (bool, bool) {
    ui.add_space(10.0);
    let chosen = choices(ui, ok, &[(ok, enabled), (tr("Annuler"), true)], 0);
    (chosen == Some(0), chosen == Some(1))
}

/// Comme `buttons`, pour ce qui ne se rattrape pas : « Annuler » est choisi au départ.
pub(crate) fn careful_buttons(ui: &mut Ui, ok: &str, enabled: bool) -> (bool, bool) {
    ui.add_space(10.0);
    let chosen = choices(ui, ok, &[(ok, enabled), (tr("Annuler"), true)], 1);
    (chosen == Some(0), chosen == Some(1))
}

/// Rangée de boutons utilisable au clavier : les flèches changent le choix (entouré), Entrée le
/// valide. `items` : (texte, actif) ; rend le numéro du bouton cliqué ou validé.
pub(crate) fn choices(ui: &mut Ui, salt: &str, items: &[(&str, bool)], default: usize) -> Option<usize> {
    let ctx = ui.ctx().clone();
    let id = egui::Id::new(("choices", salt));
    let pass = ctx.cumulative_pass_nr();
    // Un champ de saisie garde les flèches et Entrée pour lui.
    let typing = ctx.memory(|m| m.focused().is_some());
    let saved: Option<(usize, u64, bool)> = ctx.data(|d| d.get_temp(id));
    // Fenêtre qui vient de s'ouvrir : la touche qui l'a ouverte ne doit rien valider.
    let fresh = saved.is_none_or(|(_, last, _)| last + 2 < pass);
    let (mut selected, was_typing) = match saved {
        Some((i, _, t)) if !fresh => (i.min(items.len().saturating_sub(1)), t),
        _ => (default, false),
    };
    let mut activated = None;
    if !fresh && !typing && !was_typing && !items.is_empty() {
        let count = items.len();
        let (back, forward, enter) = ctx.input_mut(|i| {
            let none = egui::Modifiers::NONE;
            let back = i.consume_key(none, Key::ArrowLeft) | i.consume_key(none, Key::ArrowUp);
            let forward = i.consume_key(none, Key::ArrowRight) | i.consume_key(none, Key::ArrowDown);
            (back, forward, i.consume_key(none, Key::Enter))
        });
        if back {
            selected = (selected + count - 1) % count;
        }
        if forward {
            selected = (selected + 1) % count;
        }
        if enter && items[selected].1 {
            activated = Some(selected);
        }
    }
    ui.horizontal_wrapped(|ui| {
        for (i, (label, enabled)) in items.iter().enumerate() {
            let mut button = egui::Button::new(*label);
            if i == selected && !typing {
                button = button.fill(theme::select()).stroke(egui::Stroke::new(1.5_f32, theme::accent()));
            }
            if ui.add_enabled(*enabled, button).clicked() {
                activated = Some(i);
            }
        }
    });
    if activated.is_some() {
        ctx.data_mut(|d| d.remove::<(usize, u64, bool)>(id));
    } else {
        ctx.data_mut(|d| d.insert_temp(id, (selected, pass, typing)));
    }
    activated
}

/// Champ de saisie qui prend le focus et valide avec Entrée.
pub(crate) fn field(ui: &mut Ui, value: &mut String) -> bool {
    let out = ui.add(egui::TextEdit::singleline(value).desired_width(420.0));
    let enter = out.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    if ui.memory(|m| m.focused().is_none()) {
        out.request_focus();
    }
    enter
}

fn names(ui: &mut Ui, files: &[PathBuf]) {
    egui::ScrollArea::vertical().max_height(160.0).show(ui, |ui| {
        for f in files.iter().take(200) {
            ui.label(f.display().to_string());
        }
        if files.len() > 200 {
            ui.label(tf!("… et {} autre(s)", files.len() - 200));
        }
    });
}

pub fn show(app: &mut App, ctx: &egui::Context) {
    let Some(mut dialog) = app.dialog.take() else { return };
    let mut close = false;
    let mut next = None;
    egui::Modal::new(egui::Id::new("dialog")).show(ctx, |ui| {
        ui.set_min_width(440.0);
        match &mut dialog {
            Dialog::Rename { entry, name } => {
                ui.heading(tr("Renommer"));
                let enter = field(ui, name);
                let check = rules::validate_name(name);
                if let Err(e) = &check {
                    ui.colored_label(theme::alert(), e);
                }
                let (ok, cancel) = buttons(ui, tr("Renommer"), check.is_ok());
                close |= cancel;
                if (ok || enter) && check.is_ok() {
                    rename_entry(app, entry, name);
                    close = true;
                }
            }
            Dialog::AdvancedRename { files, spec } => {
                ui.set_min_width(760.0);
                ui.heading(tf!("Renommage avancé — {} élément(s)", files.len()));
                ui.horizontal(|ui| {
                    ui.radio_value(&mut spec.mode, RenameMode::Wildcard, tr("Jokers (* ?)"));
                    ui.radio_value(&mut spec.mode, RenameMode::FindReplace, tr("Rechercher / remplacer"));
                    ui.radio_value(&mut spec.mode, RenameMode::Regex, tr("Expression régulière"));
                });
                egui::Grid::new("rename").num_columns(2).show(ui, |ui| {
                    ui.label(tr("Ancien nom"));
                    ui.add(egui::TextEdit::singleline(&mut spec.old).desired_width(420.0));
                    ui.end_row();
                    ui.label(tr("Nouveau nom"));
                    ui.add(egui::TextEdit::singleline(&mut spec.new).desired_width(420.0));
                    ui.end_row();
                    ui.label(tr("Casse"));
                    egui::ComboBox::from_id_salt("case")
                        .width(260.0)
                        .selected_text(CaseMode::ALL.iter().find(|c| c.0 == spec.case).map(|c| tr(c.1)).unwrap_or(""))
                        .show_ui(ui, |ui| {
                            for (mode, label) in CaseMode::ALL {
                                let label = tr(label);
                                ui.selectable_value(&mut spec.case, mode, label);
                            }
                        });
                    ui.end_row();
                });
                ui.horizontal(|ui| {
                    ui.checkbox(&mut spec.ignore_ext, tr("Ignorer l'extension"));
                    ui.checkbox(&mut spec.match_case, tr("Respecter la casse"));
                });
                ui.horizontal(|ui| {
                    ui.checkbox(&mut spec.numbering, tr("Numéroter à partir de"));
                    ui.add_enabled(spec.numbering, egui::TextEdit::singleline(&mut spec.start).desired_width(60.0));
                    ui.label(tr("pas"));
                    ui.add_enabled(spec.numbering, egui::DragValue::new(&mut spec.step));
                    ui.label(RichText::new(tr("« # » place le numéro, sinon il est ajouté à la fin")).color(theme::dim()));
                });
                ui.separator();
                let preview: Vec<Result<String, String>> =
                    files.iter().enumerate().map(|(i, e)| rules::rename_one(spec, &e.name, i, e.is_dir)).collect();
                let mut seen = HashSet::new();
                let mut valid = true;
                let changed = preview.iter().zip(files.iter()).filter(|(n, e)| n.as_ref().is_ok_and(|n| *n != e.name)).count();
                egui::ScrollArea::vertical().max_height(260.0).auto_shrink([false, true]).show(ui, |ui| {
                    egui::Grid::new("preview").num_columns(2).striped(true).min_col_width(340.0).show(ui, |ui| {
                        for (e, new) in files.iter().zip(&preview) {
                            ui.label(&e.name);
                            match new {
                                Ok(n) => {
                                    let target = e.path.with_file_name(n);
                                    let clash = !seen.insert(target.to_string_lossy().to_lowercase())
                                        || (*n != e.name && target.exists() && !files.iter().any(|f| same_name(&f.path, &target)));
                                    if clash {
                                        valid = false;
                                        ui.colored_label(theme::alert(), tf!("{n}  (nom déjà pris)"));
                                    } else if *n == e.name {
                                        ui.colored_label(theme::dim(), n);
                                    } else {
                                        ui.colored_label(theme::dir_text(), n);
                                    }
                                }
                                Err(err) => {
                                    valid = false;
                                    ui.colored_label(theme::alert(), err);
                                }
                            }
                            ui.end_row();
                        }
                    });
                });
                let (ok, cancel) = buttons(ui, &tf!("Renommer {changed} élément(s)"), valid && changed > 0);
                close |= cancel;
                if ok {
                    let mut pairs: Vec<(PathBuf, PathBuf)> = files
                        .iter()
                        .zip(&preview)
                        .filter_map(|(e, n)| n.as_ref().ok().filter(|n| **n != e.name).map(|n| (e.path.clone(), e.path.with_file_name(n))))
                        .collect();
                    // Les plus profonds d'abord, pour que les chemins restent valides.
                    pairs.sort_by_key(|p| std::cmp::Reverse(p.0.components().count()));
                    match rename_batch(&pairs) {
                        Ok(()) => {
                            app.say(tf!("{} élément(s) renommé(s)", pairs.len()));
                            app.remember(Undo::Rename(pairs));
                        }
                        Err(e) => app.say(e),
                    }
                    app.refresh_all();
                    close = true;
                }
            }
            Dialog::NewItem { dir, name, folder } => {
                ui.heading(if *folder { tr("Nouveau dossier") } else { tr("Nouveau fichier") });
                ui.label(dir.display().to_string());
                let enter = field(ui, name);
                let check = rules::validate_name(name);
                let (ok, cancel) = buttons(ui, tr("Créer"), check.is_ok());
                close |= cancel;
                if (ok || enter) && check.is_ok() {
                    let path = dir.join(name.as_str());
                    if crate::phone::is_phone(dir) {
                        if *folder {
                            app.queue(Job::Phone(crate::phone::Op::MakeDir { folder: dir.clone(), name: name.clone() }));
                        } else {
                            app.say(tr("Créez le fichier sur le disque puis copiez-le sur le téléphone"));
                        }
                    } else if let Some((archive, inner)) = vfs::in_archive(dir) {
                        let path = if inner.is_empty() { name.clone() } else { format!("{inner}/{name}") };
                        app.queue(Job::ZipEdit { archive, change: crate::zipedit::Change::MakeDir(path) });
                    } else if let Some((site, remote)) = vfs::ftp_split(dir) {
                        if *folder {
                            app.queue(Job::RemoteMakeDir { site, path: crate::ftp::join(&remote, name) });
                        } else {
                            app.say(tr("Créez le fichier sur le disque puis copiez-le sur le serveur"));
                        }
                    } else {
                        let result = if *folder {
                            std::fs::create_dir(&path)
                        } else {
                            std::fs::File::options().write(true).create_new(true).open(&path).map(|_| ())
                        };
                        match result {
                            Ok(()) => app.remember(Undo::Created(vec![path])),
                            Err(e) => app.say(tf!("Création impossible : {e}")),
                        }
                        app.refresh_all();
                    }
                    close = true;
                }
            }
            Dialog::ConfirmZipDelete { archive, members } => {
                ui.heading(tr("Supprimer dans l'archive ?"));
                ui.colored_label(theme::alert(), tr("Il n'y a pas de corbeille dans une archive : action irréversible."));
                egui::ScrollArea::vertical().max_height(160.0).show(ui, |ui| {
                    for member in members.iter() {
                        ui.label(member);
                    }
                });
                let (ok, cancel) = careful_buttons(ui, tr("Supprimer"), !members.is_empty());
                close |= cancel;
                if ok {
                    let change = crate::zipedit::Change::Delete(members.clone());
                    app.queue(Job::ZipEdit { archive: archive.clone(), change });
                    close = true;
                }
            }
            Dialog::ConfirmFolderSizes => {
                ui.heading(tr("Afficher la taille des dossiers ?"));
                ui.label(tr("Cette option consomme des ressources : pour connaître la taille d'un dossier, il faut parcourir tout son contenu."));
                ui.label(tr("Le disque et le processeur travaillent davantage, surtout dans les gros dossiers (disque C:, jeux) ou sur un disque dur."));
                ui.add_space(4.0);
                ui.label(RichText::new(tr("Vous pouvez la décocher à tout moment.")).color(theme::dim()));
                let (ok, cancel) = buttons(ui, tr("Activer"), true);
                close |= cancel;
                if ok {
                    app.show_folder_sizes = true;
                    app.save_config();
                    close = true;
                }
            }
            Dialog::ConfirmEmptyTrash => {
                ui.heading(tr("Vider la corbeille ?"));
                ui.colored_label(theme::alert(), tr("Tout son contenu sera supprimé définitivement."));
                let (ok, cancel) = careful_buttons(ui, tr("Vider la corbeille"), true);
                close |= cancel;
                if ok {
                    app.queue(Job::EmptyTrash);
                    close = true;
                }
            }
            Dialog::ConfirmPhoneDelete { items } => {
                ui.heading(tr("Supprimer sur le téléphone ?"));
                ui.colored_label(theme::alert(), tr("Il n'y a pas de corbeille sur un téléphone : action irréversible."));
                egui::ScrollArea::vertical().max_height(160.0).show(ui, |ui| {
                    for item in items.iter() {
                        ui.label(crate::phone::display(item));
                    }
                });
                let (ok, cancel) = careful_buttons(ui, tr("Supprimer"), !items.is_empty());
                close |= cancel;
                if ok {
                    app.queue(Job::Phone(crate::phone::Op::Delete(items.clone())));
                    close = true;
                }
            }
            Dialog::ConfirmDelete { files, permanent } => {
                ui.heading(if *permanent { tr("Supprimer définitivement ?") } else { tr("Envoyer à la corbeille ?") });
                if *permanent {
                    ui.colored_label(theme::alert(), tr("Cette action est irréversible."));
                }
                names(ui, files);
                let (ok, cancel) = if *permanent { careful_buttons(ui, tr("Supprimer"), true) } else { buttons(ui, tr("Supprimer"), true) };
                close |= cancel;
                if ok {
                    app.queue(Job::Delete { items: files.clone(), permanent: *permanent });
                    close = true;
                }
            }
            Dialog::ConfirmDrop { files, dest, moving } => {
                ui.heading(tr("Déposer les fichiers"));
                ui.label(tf!("{} élément(s) vers {}", files.len(), dest.display()));
                names(ui, files);
                ui.horizontal(|ui| {
                    ui.radio_value(moving, false, tr("Copier"));
                    ui.radio_value(moving, true, tr("Déplacer"));
                });
                ui.add_space(4.0);
                let id = egui::Id::new("drop-no-ask");
                let mut never: bool = ui.data(|d| d.get_temp(id)).unwrap_or(false);
                ui.checkbox(&mut never, tr("Ne plus afficher (réactivable dans Paramètres)"));
                ui.data_mut(|d| d.insert_temp(id, never));
                let (ok, cancel) = buttons(ui, tr("Continuer"), true);
                close |= cancel;
                if cancel {
                    ui.data_mut(|d| d.remove::<bool>(id));
                }
                if ok {
                    if never {
                        app.ask_drop = false;
                        app.save_config();
                    }
                    app.transfer(files, dest, *moving);
                    close = true;
                }
            }
            Dialog::CopyTo { files, dest, moving } => {
                ui.heading(if *moving { tr("Déplacer vers") } else { tr("Copier vers") });
                let mut enter = false;
                ui.horizontal(|ui| {
                    enter = field(ui, dest);
                    // Disques, dossiers, téléphones et serveurs.
                    crate::picker::browse_server_or_disk(ui, "copy-to", dest, None);
                });
                let target = PathBuf::from(dest.trim());
                let exists = vfs::is_ftp(&target) || crate::phone::is_phone(&target) || (target.is_absolute() && target.is_dir());
                if !exists {
                    ui.colored_label(theme::alert(), tr("Indiquez un dossier existant"));
                }
                let (ok, cancel) = buttons(ui, tr("Continuer"), exists);
                close |= cancel;
                if (ok || enter) && exists {
                    app.transfer(files, &target, *moving);
                    close = true;
                }
            }
            Dialog::Archive { files, dir, name } => {
                ui.heading(tr("Créer une archive"));
                ui.label(tf!("{} élément(s), archive créée dans {}", files.len(), dir.display()));
                // Le format suit l'extension du nom.
                let seven = name.to_lowercase().ends_with(".7z");
                ui.horizontal(|ui| {
                    for (is_seven, ext, label) in [(false, "zip", tr("ZIP (lisible partout)")), (true, "7z", tr("7z (plus petit, plus lent)"))] {
                        if ui.radio(seven == is_seven, label).clicked() && seven != is_seven {
                            let lower = name.to_lowercase();
                            let stem = if lower.ends_with(".zip") {
                                &name[..name.len() - 4]
                            } else if lower.ends_with(".7z") {
                                &name[..name.len() - 3]
                            } else {
                                name.as_str()
                            };
                            *name = format!("{stem}.{ext}");
                        }
                    }
                });
                let enter = field(ui, name);
                let path = dir.join(name.as_str());
                let check = rules::validate_name(name)
                    .and_then(|_| if path.exists() { Err(tr("Ce fichier existe déjà").into()) } else { Ok(()) });
                if let Err(e) = &check {
                    ui.colored_label(theme::alert(), e);
                }
                let (ok, cancel) = buttons(ui, tr("Archiver"), check.is_ok());
                close |= cancel;
                if (ok || enter) && check.is_ok() {
                    app.queue(Job::Zip { items: files.clone(), archive: path });
                    close = true;
                }
            }
            Dialog::SelectPattern { pattern, filter } => {
                ui.heading(tr("Sélectionner ou filtrer"));
                let enter = field(ui, pattern);
                ui.label(RichText::new(tr("Exemples : *.txt   rapport*   jpg png gif")).color(theme::dim()));
                ui.horizontal(|ui| {
                    ui.radio_value(filter, false, tr("Sélectionner"));
                    ui.radio_value(filter, true, tr("N'afficher que ceux-là"));
                });
                let (ok, cancel) = buttons(ui, tr("Appliquer"), true);
                close |= cancel;
                if ok || enter {
                    let side = app.active;
                    let tab = app.panes[side].tab_mut();
                    if *filter {
                        tab.filter = pattern.clone();
                        tab.dirty = true;
                    } else {
                        let m = Matcher::new(pattern);
                        tab.select_where(|e| m.matches(&e.name));
                    }
                    close = true;
                }
            }
            Dialog::Properties { entries } => {
                ui.heading(tr("Propriétés"));
                if let [e] = entries.as_slice() {
                    egui::Grid::new("props").num_columns(2).show(ui, |ui| {
                        let mut attrs = Vec::new();
                        if e.hidden {
                            attrs.push(tr("caché"));
                        }
                        if e.system {
                            attrs.push(tr("système"));
                        }
                        if std::fs::metadata(&e.path).is_ok_and(|m| m.permissions().readonly()) && !e.is_dir {
                            attrs.push(tr("lecture seule"));
                        }
                        for (label, value) in [
                            (tr("Nom"), e.name.clone()),
                            (tr("Emplacement"), e.path.parent().map(|p| p.display().to_string()).unwrap_or_default()),
                            (tr("Type"), e.type_name()),
                            (tr("Modifié"), format_date(e.modified)),
                            (tr("Attributs"), attrs.join(", ")),
                        ] {
                            ui.label(label);
                            ui.label(value);
                            ui.end_row();
                        }
                    });
                } else {
                    ui.label(tf!("{} éléments sélectionnés", entries.len()));
                }
                match app.tools.property_total() {
                    Some((bytes, files, dirs)) => ui.label(tf!(
                        "Taille : {} ({} octets) — {files} fichier(s), {dirs} dossier(s)",
                        format_size(bytes),
                        rules::group_digits(bytes)
                    )),
                    None => ui.label(tr("Calcul de la taille…")),
                };
                ui.add_space(10.0);
                close |= choices(ui, "fermer", &[(tr("Fermer"), true)], 0).is_some();
            }
            Dialog::Report { title, lines } => {
                ui.heading(title.as_str());
                egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                    for l in lines.iter() {
                        ui.label(l);
                    }
                });
                ui.add_space(10.0);
                close |= choices(ui, "fermer", &[(tr("Fermer"), true)], 0).is_some();
            }
            Dialog::AddFtp { url } => {
                ui.heading(tr("Ajouter un site FTP"));
                let enter = field(ui, url);
                let check = crate::tree::ftp_url(url);
                match &check {
                    Ok(_) => ui.label(RichText::new(tr("Le mot de passe sera demandé à la connexion, sans être enregistré.")).color(theme::dim())),
                    Err(e) => ui.colored_label(theme::alert(), e),
                };
                let (ok, cancel) = buttons(ui, tr("Ajouter"), check.is_ok());
                close |= cancel;
                if (ok || enter) && check.is_ok() {
                    app.tree.add_ftp(url);
                    app.save_config();
                    close = true;
                }
            }
            Dialog::NetLogin { host, user, password, error } => {
                ui.heading(tr("Connexion au serveur réseau"));
                ui.label(format!("\\\\{host}"));
                ui.label(RichText::new(tr("Windows utilise déjà les identifiants enregistrés. Saisissez-les ici s'ils manquent : ils sont gardés dans le gestionnaire d'identifiants de Windows.")).color(theme::dim()));
                let mut enter = false;
                egui::Grid::new("netlogin").num_columns(2).show(ui, |ui| {
                    ui.label(tr("Utilisateur"));
                    ui.add(egui::TextEdit::singleline(user).desired_width(300.0));
                    ui.end_row();
                    ui.label(tr("Mot de passe"));
                    let out = ui.add(egui::TextEdit::singleline(password).password(true).desired_width(300.0));
                    enter = out.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    ui.end_row();
                });
                if let Some(e) = error.as_ref() {
                    ui.colored_label(theme::alert(), e);
                }
                let (ok, cancel) = buttons(ui, tr("Se connecter"), !user.is_empty());
                close |= cancel;
                if (ok || enter) && !user.is_empty() {
                    match crate::places::save_login(host, user, password) {
                        Ok(()) => {
                            app.tree.forget_shares();
                            close = true;
                        }
                        Err(e) => *error = Some(e),
                    }
                }
            }
            Dialog::FtpLogin { side, site, user, password } => {
                ui.heading(tr("Connexion au serveur"));
                ui.label(site.as_str());
                if site.starts_with("ftp://") {
                    ui.colored_label(theme::alert(), tr("Connexion non chiffrée (utilisez ftps:// si le serveur le permet)."));
                }
                let mut enter = false;
                egui::Grid::new("login").num_columns(2).show(ui, |ui| {
                    ui.label(tr("Utilisateur"));
                    ui.add(egui::TextEdit::singleline(user).desired_width(300.0));
                    ui.end_row();
                    ui.label(tr("Mot de passe"));
                    let out = ui.add(egui::TextEdit::singleline(password).password(true).desired_width(300.0));
                    enter = out.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    if ui.memory(|m| m.focused().is_none()) {
                        out.request_focus();
                    }
                    ui.end_row();
                });
                let (ok, cancel) = buttons(ui, tr("Se connecter"), !user.is_empty());
                close |= cancel;
                if ok || enter {
                    crate::ftp::remember(site, user, password);
                    app.panes[*side].tab_mut().reload();
                    close = true;
                }
            }
            Dialog::ConfirmRemoteDelete { site, items } => {
                ui.heading(tr("Supprimer sur le serveur ?"));
                ui.colored_label(theme::alert(), tr("Il n'y a pas de corbeille sur un serveur : action irréversible."));
                egui::ScrollArea::vertical().max_height(160.0).show(ui, |ui| {
                    for (path, _) in items.iter() {
                        ui.label(path);
                    }
                });
                let (ok, cancel) = careful_buttons(ui, tr("Supprimer"), true);
                close |= cancel;
                if ok {
                    app.queue(Job::RemoteDelete { site: site.clone(), items: items.clone() });
                    close = true;
                }
            }
            Dialog::ConfirmUndo { what } => {
                ui.heading(tr("Annuler ?"));
                ui.label(tf!("Annuler {what}."));
                let (ok, cancel) = buttons(ui, tr("Annuler l'opération"), true);
                close |= cancel;
                if ok {
                    if let Some(undo) = app.undo.pop() {
                        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
                        app.redo.push((undo.clone(), now - 2));
                        app.queue(Job::Undo(undo));
                    }
                    close = true;
                }
            }
            Dialog::OpenArchive { path, side, remember } => {
                ui.heading(tr("Ouvrir cette archive"));
                ui.label(path.display().to_string());
                ui.add_space(6.0);
                ui.label(tr("Avec quoi voulez-vous l'ouvrir ?"));
                ui.checkbox(remember, tr("Toujours faire ce choix (modifiable dans Paramètres)"));
                ui.add_space(8.0);
                let chosen = choices(ui, "archive", &[(tr("Dans cette application"), true), (tr("Avec l'app par défaut"), true), (tr("Annuler"), true)], 0);
                match chosen {
                    Some(0) => {
                        if *remember {
                            app.archive_open = crate::app::ArchiveOpen::Browse;
                            app.save_config();
                        }
                        app.panes[*side].tab_mut().navigate(path.clone());
                        close = true;
                    }
                    Some(1) => {
                        if *remember {
                            app.archive_open = crate::app::ArchiveOpen::Default;
                            app.save_config();
                        }
                        if let Err(e) = crate::fs::open_with_system(path) {
                            app.say(e);
                        }
                        close = true;
                    }
                    Some(_) => close = true,
                    None => {}
                }
            }
            Dialog::Extra(extra) => {
                close |= crate::extra::show(app, ui, extra);
            }
            Dialog::Tasks => {
                ui.heading(tr("Gestionnaire de tâches"));
                match &app.job {
                    Some(j) => {
                        ui.label(RichText::new(tr("En cours")).strong());
                        ui.label(j.title.clone());
                        if ui.button(tr("Interrompre")).clicked() {
                            j.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                        }
                    }
                    None => {
                        ui.label(tr("Aucune tâche en cours."));
                    }
                }
                if !app.waiting.is_empty() {
                    ui.add_space(6.0);
                    ui.label(RichText::new(tr("En attente")).strong());
                    for job in app.waiting.iter() {
                        ui.label(job.title());
                    }
                }
                ui.add_space(6.0);
                ui.label(RichText::new(tf!("{} opération(s) peuvent être annulées (Ctrl+Z).", app.undo.len())).color(theme::dim()));
                if ui.button(tr("Fermer")).clicked() {
                    close = true;
                }
            }
            Dialog::Update(answer) => {
                use crate::update::{newer, VERSION};
                match answer {
                    Ok(release) if newer(&release.version, VERSION) => {
                        ui.heading(tf!("Mise à jour disponible : version {}", release.version));
                        ui.label(RichText::new(tf!("Vous avez la version {VERSION}.")).color(theme::dim()));
                        ui.add_space(6.0);
                        ui.label(RichText::new(tr("Nouveautés")).strong());
                        egui::ScrollArea::vertical().id_salt("release-notes").max_height(280.0).show(ui, |ui| {
                            let notes = if release.notes.is_empty() { tr("Aucune note pour cette version.") } else { release.notes.as_str() };
                            ui.label(notes);
                        });
                        ui.add_space(10.0);
                        match choices(ui, "update", &[(tr("Télécharger"), true), (tr("Plus tard"), true)], 0) {
                            Some(0) => {
                                if let Err(e) = crate::fs::open_default(Path::new(&release.download)) {
                                    app.say(e);
                                }
                                close = true;
                            }
                            Some(_) => close = true,
                            None => {}
                        }
                    }
                    Ok(_) => {
                        ui.heading(tr("Vous avez la dernière version"));
                        ui.label(tf!("Version {}", VERSION));
                        ui.add_space(10.0);
                        close |= choices(ui, "update-none", &[(tr("Fermer"), true)], 0).is_some();
                    }
                    Err(e) => {
                        ui.heading(tr("Recherche de mise à jour"));
                        ui.colored_label(theme::alert(), e.as_str());
                        ui.add_space(10.0);
                        close |= choices(ui, "update-failed", &[(tr("Fermer"), true)], 0).is_some();
                    }
                }
            }
            Dialog::Help => {
                ui.heading(tf!("{APP_NAME} — gestionnaire de fichiers libre"));
                ui.label(tf!("Version {}", crate::update::VERSION));
                ui.label(tr("Le panneau bleu est la source, le rouge la destination."));
                ui.add_space(6.0);
                egui::Grid::new("help").num_columns(2).striped(true).show(ui, |ui| {
                    for (key, what) in [
                        ("Tab", tr("Changer de panneau")),
                        (tr("Entrée / Retour arrière"), tr("Ouvrir / dossier parent")),
                        (tr("Ctrl+Maj+C / Ctrl+Maj+M"), tr("Copier / déplacer vers l'autre panneau")),
                        (tr("Ctrl+C, Ctrl+X, Ctrl+V"), tr("Copier, couper, coller (aussi avec l'Explorateur)")),
                        (tr("Ctrl+Z"), tr("Annuler la dernière opération")),
                        (tr("F2 / Ctrl+F2"), tr("Renommer / renommage avancé")),
                        (tr("Suppr / Maj+Suppr"), tr("Corbeille / suppression définitive")),
                        ("F5, F7, F8", tr("Actualiser, nouveau dossier, aperçu")),
                        (tr("Ctrl+T / Ctrl+W"), tr("Nouvel onglet / fermer")),
                        (tr("Ctrl+F"), tr("Rechercher")),
                        (tr("Ctrl+A, Ctrl+I, Ctrl+S"), tr("Tout, inverser, par motif")),
                        (tr("Ctrl+G"), tr("Taille des dossiers")),
                        (tr("* puis texte"), tr("Filtre rapide (Échap pour effacer)")),
                    ] {
                        ui.label(RichText::new(key).strong());
                        ui.label(what);
                        ui.end_row();
                    }
                });
                ui.add_space(10.0);
                close |= choices(ui, "fermer", &[(tr("Fermer"), true)], 0).is_some();
            }
        }
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            close = true;
        }
    });
    if !close {
        next = Some(dialog);
    }
    if app.dialog.is_none() {
        app.dialog = next;
    }
}

#[cfg(test)]
mod keyboard_tests {
    use super::*;

    fn frame(ctx: &egui::Context, app: &mut App, key: Option<Key>) {
        let events = key
            .map(|key| vec![egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }])
            .unwrap_or_default();
        let _ = ctx.run(egui::RawInput { events, ..Default::default() }, |ctx| show(app, ctx));
    }

    /// Flèches pour choisir, Entrée pour valider ; la touche qui ouvre la fenêtre ne valide rien.
    #[test]
    fn arrows_choose_and_enter_confirms() {
        let root = crate::archive::temp_dir("clavier").unwrap();
        let mut app = App::new(Some(root.join("x.png")), Some(root.clone()));
        let ask = || Some(Dialog::ConfirmDelete { files: vec![root.join("absent.txt")], permanent: false });
        let ctx = egui::Context::default();

        // Flèche droite : « Annuler » ; Entrée ferme sans rien supprimer.
        app.dialog = ask();
        frame(&ctx, &mut app, Some(Key::Enter));
        assert!(app.dialog.is_some(), "la première image ne valide pas");
        frame(&ctx, &mut app, Some(Key::ArrowRight));
        frame(&ctx, &mut app, Some(Key::Enter));
        assert!(app.dialog.is_none());
        assert!(app.waiting.is_empty(), "annulé : rien n'est supprimé");

        // Entrée seule : « Supprimer », le choix de départ.
        for _ in 0..4 {
            frame(&ctx, &mut app, None);
        }
        app.dialog = ask();
        frame(&ctx, &mut app, None);
        frame(&ctx, &mut app, Some(Key::Enter));
        assert!(app.dialog.is_none());
        assert_eq!(app.waiting.len(), 1);
        std::fs::remove_dir_all(root).unwrap();
    }
}
