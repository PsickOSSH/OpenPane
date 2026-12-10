//! Arborescence à gauche : rubriques désactivables et dossiers personnalisés.

use crate::i18n::tr;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use eframe::egui::{self, pos2, vec2, Align2, Rect, Sense, Stroke, StrokeKind, Ui};

use crate::app::{App, Cmd};
use crate::dialogs::Dialog;
use crate::fs::{self, Drive};
use crate::pane::{Column, ViewMode};
use crate::places::{self, Lookups, Places, Query};
use crate::rules::compare_names;
use crate::shellmenu::Target;
use crate::vfs;
use crate::theme::{self, icon, Icon};

#[derive(Clone, Copy, PartialEq)]
pub enum Section {
    Home,
    Pinned,
    Favorites,
    Desktop,
    Computer,
    Network,
    Trash,
    Linux,
    Cloud,
    Libraries,
    Ftp,
    Mine,
    Collections,
}

/// Dans l'ordre d'origine : (rubrique, clé de réglage, libellé).
const SECTIONS: [(Section, &str, &str); 13] = [
    (Section::Home, "tree_home", "Accueil"),
    (Section::Pinned, "tree_pinned", "Épinglés de Windows"),
    (Section::Favorites, "tree_favorites", "Favoris"),
    (Section::Desktop, "tree_desktop", "Bureau"),
    (Section::Computer, "tree_computer", "Ce PC"),
    (Section::Network, "tree_network", "Réseau"),
    (Section::Trash, "tree_trash", "Corbeille"),
    (Section::Linux, "tree_linux", "Linux"),
    (Section::Cloud, "tree_cloud", "Cloud (OneDrive, Dropbox…)"),
    (Section::Libraries, "tree_libraries", "Bibliothèques"),
    (Section::Ftp, "tree_ftp", "FTP/SFTP"),
    (Section::Mine, "tree_mine", "Mes dossiers"),
    (Section::Collections, "tree_collections", "Collections de fichiers"),
];

pub struct Tree {
    open: HashSet<String>,
    children: HashMap<PathBuf, Vec<(String, PathBuf)>>,
    pub drives: Vec<Drive>,
    /// Dossiers choisis par l'utilisateur (« Mes dossiers »).
    pub shortcuts: Vec<PathBuf>,
    pub ftp_sites: Vec<String>,
    shown: [bool; SECTIONS.len()],
    /// La ligne « Fichiers récents » sous Accueil.
    show_recent: bool,
    /// Ordre d'affichage choisi (positions dans SECTIONS).
    order: Vec<usize>,
    /// Éléments retirés, que l'on peut remettre.
    removed: Vec<Removed>,
    lookups: Lookups,
    cloud: Places,
    libraries: Vec<(String, Vec<PathBuf>)>,
}

#[derive(Clone, PartialEq)]
pub enum Removed {
    Folder(PathBuf),
    Favorite(PathBuf),
    Ftp(String),
}

/// Commandes de l'application proposées au clic droit.
#[derive(Clone)]
pub enum Action {
    OpenTab(PathBuf),
    OpenOther(PathBuf),
    Add(PathBuf),
    Remove(PathBuf),
    AddFavorite(PathBuf),
    RemoveFavorite(PathBuf),
    MoveFolder(usize, isize),
    MoveFavorite(usize, isize),
    MoveSection(Section, isize),
    HideSection(Section),
    AddFtp,
    NewCollection,
    Command(Cmd),
    Label(Vec<PathBuf>, Option<u8>),
    AddToCollection(String, Vec<PathBuf>),
    NewCollectionWith(Vec<PathBuf>),
    RunScript(PathBuf),
    Group(Option<crate::grouping::GroupBy>),
    /// Lance un script sur le dossier ouvert.
    RunScriptHere(PathBuf),
    HideRecent,
    AddScriptExamples,
    /// Copie ces fichiers .ps1 / .py dans le dossier des scripts.
    AddScripts(Vec<PathBuf>),
    ManageScripts,
    RenameCollection(String),
    DeleteCollection(String),
    Refresh,
    View(ViewMode),
    Sort(Column),
    Reverse(bool),
    Paste,
    UndoLast,
}

/// Une ligne de menu ; `None` est un séparateur.
pub type MenuItems = Vec<Option<(String, Action)>>;

fn index_of(section: Section) -> usize {
    SECTIONS.iter().position(|s| s.0 == section).unwrap_or(0)
}

fn default_shortcuts() -> Vec<PathBuf> {
    let home = fs::home_dir();
    [tr("Documents"), "Downloads", "Pictures"].iter().map(|d| home.join(d)).collect()
}

fn label_of(path: &Path) -> String {
    if fs::is_trash(path) {
        return tr("Corbeille").into();
    }
    let home = fs::home_dir();
    for (dir, label) in [(tr("Documents"), tr("Documents")), ("Downloads", tr("Téléchargements")), ("Pictures", tr("Images"))] {
        if path == home.join(dir) {
            return label.into();
        }
    }
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string())
}

/// Adresse FTP normalisée ; les mots de passe ne sont jamais enregistrés.
pub fn ftp_url(text: &str) -> Result<String, String> {
    let text = text.trim();
    let lower = text.to_ascii_lowercase();
    let (scheme, rest) = if lower.starts_with("ftp://") {
        ("ftp://", &text[6..])
    } else if lower.starts_with("ftps://") {
        ("ftps://", &text[7..])
    } else if lower.starts_with("sftp://") {
        ("sftp://", &text[7..])
    } else {
        ("ftp://", text)
    };
    let host = rest.split('/').next().unwrap_or("");
    if host.is_empty() || rest.contains(|c: char| c.is_whitespace() || c == '"' || c == '\\') || rest.contains("://") {
        return Err(tr("Indiquez une adresse comme ftp://serveur.exemple/dossier (ou sftp://…)").into());
    }
    if host.rsplit_once('@').is_some_and(|(user, _)| user.contains(':')) {
        return Err(tr("N'écrivez pas le mot de passe : Windows le demandera").into());
    }
    Ok(format!("{scheme}{rest}"))
}

impl Tree {
    pub fn new() -> Tree {
        Tree {
            show_recent: true,
            open: ["pinned", "computer", "cloud", "mine"].map(String::from).into(),
            children: HashMap::new(),
            drives: fs::drives(),
            shortcuts: default_shortcuts(),
            ftp_sites: Vec::new(),
            shown: [true; SECTIONS.len()],
            order: (0..SECTIONS.len()).collect(),
            removed: Vec::new(),
            lookups: Lookups::new(),
            cloud: places::cloud_folders(),
            libraries: places::libraries(),
        }
    }

    /// Lit une ligne du fichier de réglages.
    pub fn load(&mut self, key: &str, value: &str) {
        match key {
            // Une liste personnalisée remplace la liste par défaut, même vide.
            "tree_custom" => self.shortcuts.clear(),
            "tree_recent" => self.show_recent = value == "1",
            "tree_shortcut" => self.add(Path::new(value)),
            "ftp_site" => self.add_ftp(value),
            "tree_removed" => self.forget(Removed::Folder(value.into())),
            "fav_removed" => self.forget(Removed::Favorite(value.into())),
            "ftp_removed" => self.forget(Removed::Ftp(value.into())),
            "tree_order" => {
                let mut order: Vec<usize> = Vec::new();
                for i in value.split(',').filter_map(|v| v.parse().ok()) {
                    if i < SECTIONS.len() && !order.contains(&i) {
                        order.push(i);
                    }
                }
                let missing: Vec<usize> = (0..SECTIONS.len()).filter(|i| !order.contains(i)).collect();
                order.extend(missing);
                self.order = order;
            }
            _ => {
                if let Some(i) = SECTIONS.iter().position(|s| s.1 == key) {
                    self.shown[i] = value == "1";
                }
            }
        }
    }

    pub fn save(&self, out: &mut String) {
        out.push_str("tree_custom=1\n");
        out.push_str(&format!("tree_recent={}\n", u8::from(self.show_recent)));
        for s in &self.shortcuts {
            out.push_str(&format!("tree_shortcut={}\n", s.display()));
        }
        for site in &self.ftp_sites {
            out.push_str(&format!("ftp_site={site}\n"));
        }
        for item in &self.removed {
            match item {
                Removed::Folder(p) => out.push_str(&format!("tree_removed={}\n", p.display())),
                Removed::Favorite(p) => out.push_str(&format!("fav_removed={}\n", p.display())),
                Removed::Ftp(s) => out.push_str(&format!("ftp_removed={s}\n")),
            }
        }
        let order: Vec<String> = self.order.iter().map(usize::to_string).collect();
        out.push_str(&format!("tree_order={}\n", order.join(",")));
        for (i, (_, key, _)) in SECTIONS.iter().enumerate() {
            out.push_str(&format!("{key}={}\n", self.shown[i] as u8));
        }
    }

    pub fn add(&mut self, path: &Path) {
        if !self.shortcuts.iter().any(|p| p == path) {
            self.shortcuts.push(path.to_path_buf());
        }
    }

    /// Ajout demandé par l'utilisateur : la rubrique est montrée.
    pub fn pin(&mut self, path: &Path) {
        self.add(path);
        self.removed.retain(|r| *r != Removed::Folder(path.to_path_buf()));
        self.show(Section::Mine);
        self.open.insert("mine".into());
    }

    pub fn forget(&mut self, item: Removed) {
        self.removed.retain(|r| *r != item);
        self.removed.insert(0, item);
        self.removed.truncate(30);
    }

    fn unpin(&mut self, path: &Path) {
        self.shortcuts.retain(|p| p != path);
        self.forget(Removed::Folder(path.to_path_buf()));
    }

    /// Échange la rubrique avec la rubrique visible voisine.
    fn move_section(&mut self, section: Section, delta: isize) {
        let index = index_of(section);
        let Some(from) = self.order.iter().position(|&i| i == index) else { return };
        let mut to = from;
        while let Some(next) = to.checked_add_signed(delta).filter(|&n| n < self.order.len()) {
            to = next;
            if self.shown[self.order[to]] {
                self.order.swap(from, to);
                break;
            }
        }
    }

    pub fn add_ftp(&mut self, url: &str) {
        if let Ok(url) = ftp_url(url) {
            if !self.ftp_sites.contains(&url) {
                self.ftp_sites.push(url);
            }
        }
    }

    fn show(&mut self, section: Section) {
        self.shown[index_of(section)] = true;
    }

    fn move_shortcut(&mut self, from: usize, delta: isize) {
        let to = from.saturating_add_signed(delta);
        if from < self.shortcuts.len() && to < self.shortcuts.len() {
            self.shortcuts.swap(from, to);
        }
    }

    /// Suit un dossier renommé depuis les panneaux.
    pub fn renamed(&mut self, old: &Path, new: &Path) {
        for s in &mut self.shortcuts {
            if let Ok(rest) = s.strip_prefix(old) {
                *s = new.components().chain(rest.components()).collect();
            }
        }
    }

    /// Montre la rubrique des collections (après la création de la première).
    pub fn show_collections(&mut self) {
        self.show(Section::Collections);
        self.open.insert("collections".into());
    }

    pub fn refresh(&mut self) {
        self.children.clear();
        self.drives = fs::drives();
    }

    pub fn forget_recent(&mut self) {
        self.lookups.forget_recent();
    }

    pub fn forget_shares(&mut self) {
        self.lookups.forget_shares();
    }

    /// Relit aussi ce que Windows fournit (épinglés, réseau, Linux…).
    pub fn reload_system(&mut self) {
        self.refresh();
        self.lookups.clear();
        self.cloud = places::cloud_folders();
        self.libraries = places::libraries();
    }

    fn folders(&mut self, path: &Path, hidden: bool) -> Vec<(String, PathBuf)> {
        self.children
            .entry(path.to_path_buf())
            .or_insert_with(|| {
                let mut list: Vec<(String, PathBuf)> = fs::read_dir(path)
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|e| e.is_dir && !e.is_link && (hidden || !e.concealed()))
                    .map(|e| (e.name, e.path))
                    .collect();
                list.sort_by(|a, b| compare_names(&a.0, &b.0, true));
                list
            })
            .clone()
    }
}

/// Réglages de l'arborescence (bouton « Gérer », clic droit, menu Paramètres).
pub fn options_menu(app: &mut App, ui: &mut Ui) {
    ui.set_min_width(320.0);
    let mut changed = false;
    ui.label(tr("Rubriques affichées (flèches : monter, descendre)"));
    for (position, index) in app.tree.order.clone().into_iter().enumerate() {
        let (section, _, label) = SECTIONS[index];
        let label = crate::i18n::tr(label);
        ui.horizontal(|ui| {
            for (kind, delta, enabled) in
                [(Icon::Up, -1, position > 0), (Icon::Down, 1, position + 1 < SECTIONS.len())]
            {
                if theme::icon_button(ui, kind, enabled, false, if delta < 0 { tr("Monter") } else { tr("Descendre") }).clicked() {
                    if let Some(next) = position.checked_add_signed(delta).filter(|&n| n < app.tree.order.len()) {
                        app.tree.order.swap(position, next);
                        changed = true;
                    }
                }
            }
            changed |= ui.checkbox(&mut app.tree.shown[index_of(section)], label).changed();
        });
    }
    changed |= ui.checkbox(&mut app.tree.show_recent, tr("Fichiers récents (sous Accueil)")).changed();
    ui.separator();
    ui.add_enabled_ui(!app.tree.removed.is_empty(), |ui| {
        ui.menu_button(tr("Remettre un élément retiré"), |ui| {
            ui.set_min_width(320.0);
            for item in app.tree.removed.clone() {
                let label = match &item {
                    Removed::Folder(p) => tf!("Dossier : {}", p.display()),
                    Removed::Favorite(p) => tf!("Favori : {}", p.display()),
                    Removed::Ftp(s) => tf!("Site : {s}"),
                };
                if ui.button(label).clicked() {
                    app.tree.removed.retain(|r| *r != item);
                    match &item {
                        Removed::Folder(p) => app.tree.pin(p),
                        Removed::Favorite(p) => {
                            app.add_favorite(p);
                            app.tree.show(Section::Favorites);
                        }
                        Removed::Ftp(s) => {
                            app.tree.add_ftp(s);
                            app.tree.show(Section::Ftp);
                        }
                    }
                    changed = true;
                    ui.close_menu();
                }
            }
        });
    });
    if ui.button(tr("Ajouter le dossier courant à « Mes dossiers »")).clicked() {
        let path = app.panes[app.active].tab().path.clone();
        app.tree.pin(&path);
        changed = true;
        ui.close_menu();
    }
    if ui.button(tr("Ajouter un site FTP…")).clicked() {
        app.dialog = Some(Dialog::AddFtp { url: "ftp://".into() });
        app.tree.show(Section::Ftp);
        app.tree.open.insert("ftp".into());
        changed = true;
        ui.close_menu();
    }
    if ui.button(tr("Rétablir l'arborescence par défaut")).clicked() {
        app.tree.shortcuts = default_shortcuts();
        app.tree.shown = [true; SECTIONS.len()];
        app.tree.order = (0..SECTIONS.len()).collect();
        changed = true;
        ui.close_menu();
    }
    if changed {
        app.save_config();
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Origin {
    /// La ligne « Fichiers récents ».
    Recent,
    Plain,
    Favorite,
    /// Position dans « Mes dossiers ».
    Shortcut(usize),
    Collection,
    Section(Section),
}

struct Node<'a> {
    key: &'a str,
    label: &'a str,
    kind: Icon,
    path: Option<&'a Path>,
    depth: usize,
    expandable: bool,
    origin: Origin,
}

impl<'a> Node<'a> {
    fn new(key: &'a str, label: &'a str, kind: Icon, path: Option<&'a Path>, depth: usize) -> Node<'a> {
        Node { key, label, kind, path, depth, expandable: true, origin: Origin::Plain }
    }
}

/// Objet Windows correspondant à une ligne, pour son menu clic droit.
fn shell_target(path: Option<&Path>, origin: Origin) -> Target {
    let name = match (path, origin) {
        (Some(p), _) if fs::is_trash(p) => fs::TRASH_SHELL_NAME.to_string(),
        (Some(p), _) if vfs::is_computer(p) => "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}".into(),
        (Some(p), _) if vfs::is_collection(p) || vfs::is_ftp(p) || crate::phone::is_phone(p) => return Target::None,
        (Some(p), _) => p.display().to_string(),
        (None, Origin::Section(Section::Computer)) => "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}".into(),
        (None, Origin::Section(Section::Network)) => "::{F02C1A0D-BE21-4350-88B0-7367F96EF3C0}".into(),
        (None, Origin::Section(Section::Libraries)) => "::{031E4825-7B94-4dc3-B131-E946B44C8DD5}".into(),
        (None, Origin::Section(Section::Linux)) => "::{B2B4A4D1-2754-4140-A2EB-9A76D9D7CDC6}".into(),
        _ => return Target::None,
    };
    Target::Paths(vec![name])
}

fn menu_items(app: &App, path: Option<&Path>, origin: Origin) -> MenuItems {
    let mut items: MenuItems = Vec::new();
    let mut push = |label: &str, action: Action| items.push(Some((label.to_string(), action)));
    if let Some(p) = path {
        let p = p.to_path_buf();
        push(tr("Ouvrir dans un nouvel onglet"), Action::OpenTab(p.clone()));
        push(tr("Ouvrir dans l'autre panneau"), Action::OpenOther(p.clone()));
        match origin {
            Origin::Shortcut(i) => {
                if i > 0 {
                    push(tr("Monter"), Action::MoveFolder(i, -1));
                }
                if i + 1 < app.tree.shortcuts.len() {
                    push(tr("Descendre"), Action::MoveFolder(i, 1));
                }
                push(tr("Retirer de l'arborescence"), Action::Remove(p.clone()));
            }
            _ => push(tr("Ajouter à l'arborescence"), Action::Add(p.clone())),
        }
        if origin == Origin::Favorite {
            if let Some(i) = app.favorites.iter().position(|f| *f == p) {
                if i > 0 {
                    push(tr("Monter"), Action::MoveFavorite(i, -1));
                }
                if i + 1 < app.favorites.len() {
                    push(tr("Descendre"), Action::MoveFavorite(i, 1));
                }
            }
            push(tr("Retirer des favoris"), Action::RemoveFavorite(p));
        } else {
            push(tr("Ajouter aux favoris"), Action::AddFavorite(p));
        }
    }
    if origin == Origin::Recent {
        push(tr("Masquer « Fichiers récents »"), Action::HideRecent);
    }
    if origin == Origin::Collection {
        if let Some(name) = path.and_then(vfs::collection_name) {
            push(tr("Renommer la collection…"), Action::RenameCollection(name.clone()));
            push(tr("Supprimer la collection"), Action::DeleteCollection(name));
        }
        push(tr("Nouvelle collection…"), Action::NewCollection);
    }
    if let Origin::Section(section) = origin {
        if section == Section::Ftp {
            push(tr("Ajouter un site FTP…"), Action::AddFtp);
        }
        if section == Section::Collections {
            push(tr("Nouvelle collection…"), Action::NewCollection);
        }
        push(tr("Monter la rubrique"), Action::MoveSection(section, -1));
        push(tr("Descendre la rubrique"), Action::MoveSection(section, 1));
        push(tr("Masquer la rubrique"), Action::HideSection(section));
    }
    items
}

pub fn apply(app: &mut App, action: Action) {
    let side = app.active;
    match action {
        Action::OpenTab(p) => app.panes[side].new_tab(p),
        Action::OpenOther(p) => app.panes[1 - side].tab_mut().navigate(p),
        Action::Add(p) => app.tree.pin(&p),
        Action::Remove(p) => app.tree.unpin(&p),
        Action::AddFavorite(p) => app.add_favorite(&p),
        Action::RemoveFavorite(p) => app.remove_favorite(&p),
        Action::MoveFolder(i, delta) => app.tree.move_shortcut(i, delta),
        Action::MoveFavorite(i, delta) => {
            if let Some(to) = i.checked_add_signed(delta).filter(|&t| t < app.favorites.len() && i < app.favorites.len()) {
                app.favorites.swap(i, to);
            }
        }
        Action::MoveSection(section, delta) => app.tree.move_section(section, delta),
        Action::HideSection(section) => app.tree.shown[index_of(section)] = false,
        Action::AddFtp => app.dialog = Some(Dialog::AddFtp { url: "ftp://".into() }),
        Action::NewCollection => app.ask_new_collection(Vec::new()),
        Action::Command(cmd) => app.run(cmd, side),
        Action::Label(paths, color) => app.set_label_color(&paths, color),
        Action::AddToCollection(name, paths) => {
            let added = app.collection_add(&name, &paths);
            app.say(tf!("{added} élément(s) ajouté(s) à « {name} »"));
        }
        Action::NewCollectionWith(paths) => app.ask_new_collection(paths),
        Action::RunScript(path) => app.script_wanted = Some(path),
        Action::Group(group) => app.set_group(side, group),
        Action::RunScriptHere(path) => {
            app.script_on_folder = true;
            app.script_wanted = Some(path);
        }
        Action::HideRecent => {
            app.tree.show_recent = false;
            app.save_config();
            app.say(tr("Pour le remettre : menu en haut de l'arborescence → Fichiers récents"));
        }
        Action::AddScripts(files) => {
            match crate::scripts::add(&files, &crate::scripts::folder()) {
                Ok(n) => app.say(tf!("{n} script(s) ajouté(s) : clic droit → Scripts pour les lancer")),
                Err(e) => app.say(e),
            }
            app.scripts = crate::scripts::list();
        }
        Action::AddScriptExamples => {
            match crate::scripts::add_examples(&crate::scripts::folder()) {
                Ok(n) => app.say(tf!("{n} scripts ajoutés : refaites un clic droit → Scripts")),
                Err(e) => app.say(e),
            }
            app.scripts = crate::scripts::list();
        }
        Action::ManageScripts => {
            app.scripts = crate::scripts::list();
            app.dialog = Some(Dialog::Extra(crate::extra::Extra::Scripts));
        }
        Action::RenameCollection(name) => {
            app.dialog = Some(Dialog::Extra(crate::extra::Extra::name(crate::extra::Purpose::RenameCollection(name))))
        }
        Action::DeleteCollection(name) => app.delete_from(crate::extra::Manage::Collections, &name),
        Action::Refresh => app.run(crate::app::Cmd::Refresh, side),
        Action::View(view) => app.panes[side].tab_mut().view = view,
        Action::Sort(column) => {
            let tab = app.panes[side].tab_mut();
            tab.sort = column;
            tab.dirty = true;
        }
        Action::Reverse(reverse) => {
            let tab = app.panes[side].tab_mut();
            tab.reverse = reverse;
            tab.dirty = true;
        }
        Action::Paste => app.run(crate::app::Cmd::ClipPaste, side),
        Action::UndoLast => app.run(crate::app::Cmd::UndoLast, side),
    }
    app.save_config();
}

/// Clic droit : le menu de Windows quand l'objet existe pour lui, sinon le nôtre.
fn right_click(app: &mut App, resp: &egui::Response, path: Option<&Path>, origin: Origin) {
    let target = shell_target(path, origin);
    if cfg!(windows) && !matches!(target, Target::None) {
        if resp.secondary_clicked() {
            let items = menu_items(app, path, origin);
            app.shell_menu(&resp.ctx, target, items);
        }
        return;
    }
    resp.context_menu(|ui| {
        ui.set_min_width(250.0);
        for item in menu_items(app, path, origin) {
            match item {
                Some((label, action)) => {
                    if ui.button(label).clicked() {
                        apply(app, action);
                        ui.close_menu();
                    }
                }
                None => {
                    ui.separator();
                }
            }
        }
    });
}

fn toggle(app: &mut App, key: &str) {
    if !app.tree.open.remove(key) {
        app.tree.open.insert(key.to_string());
    }
}

/// Dessine une ligne et renvoie la réponse et la position de son chevron.
/// `folder` : dossier représenté, pour lui donner l'icône que Windows lui réserve.
fn line(
    ui: &mut Ui,
    label: &str,
    kind: Icon,
    depth: usize,
    chevron: Option<bool>,
    selected: bool,
    folder: Option<&Path>,
) -> (egui::Response, Rect) {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::click());
    if selected {
        ui.painter().rect_filled(r, 0.0, theme::tree_select());
    } else if resp.hovered() {
        ui.painter().rect_filled(r, 0.0, theme::hover());
    }
    let x = r.left() + 6.0 + depth as f32 * 10.0;
    let chev = Rect::from_min_size(pos2(x - 3.0, r.top()), vec2(15.0, r.height()));
    // Les chevrons n'apparaissent qu'au survol de l'arborescence.
    if let Some(open) = chevron.filter(|_| ui.rect_contains_pointer(ui.clip_rect())) {
        theme::chevron(ui.painter(), chev.center(), open, theme::dim());
    }
    let ir = Rect::from_min_size(pos2(x + 13.0, r.top() + 2.0), vec2(15.0, 15.0));
    let special = matches!(kind, Icon::Folder | Icon::Desktop)
        && folder.is_some_and(|p| crate::known::draw(ui.painter(), ir.expand(0.5), p, false));
    if !special {
        icon(ui.painter(), ir, kind, theme::text_color());
    }
    theme::text(ui.painter(), pos2(x + 32.0, r.center().y), Align2::LEFT_CENTER, label, 12.0, theme::text_color());
    (resp, chev)
}

/// Une ligne de dossier ou de rubrique ; renvoie vrai si la branche est ouverte.
fn node(app: &mut App, ui: &mut Ui, n: Node) -> bool {
    let selected = n.path == Some(app.panes[app.active].tab().path.as_path());
    let chevron = n.expandable.then(|| app.tree.open.contains(n.key));
    // La corbeille change d'icône selon qu'elle est vide ou pleine.
    let kind = if n.kind == Icon::Trash && app.trash_full() { Icon::TrashFull } else { n.kind };
    let (resp, chev) = line(ui, n.label, kind, n.depth, chevron, selected, n.path);
    let on_chevron = resp.interact_pointer_pos().is_some_and(|p| chev.contains(p));
    if resp.clicked() || resp.double_clicked() {
        if n.expandable && (on_chevron || n.path.is_none() || resp.double_clicked()) {
            toggle(app, n.key);
        } else if let Some(p) = n.path {
            if fs::is_trash(p) || vfs::is_listing(p) || vfs::is_collection(p) || crate::phone::is_phone(p) || p.is_dir() {
                app.panes[app.active].tab_mut().navigate(p.to_path_buf());
            } else if p.is_file() {
                app.reveal(p);
            } else {
                app.say(tf!("Dossier inaccessible : {}", p.display()));
            }
        }
    }
    // Le menu d'une rubrique reste celui de la rubrique, pas celui d'un dossier.
    let menu_path = n.path.filter(|p| !vfs::is_view(p));
    if menu_path.is_some() || matches!(n.origin, Origin::Section(_) | Origin::Recent) {
        right_click(app, &resp, menu_path, n.origin);
    }
    if let Some(p) = n.path {
        if resp.middle_clicked() {
            app.panes[app.active].new_tab(p.to_path_buf());
        }
        if !fs::is_trash(p) && !vfs::is_view(p) {
            app.drop_zones.push((resp.rect.intersect(ui.clip_rect()), p.to_path_buf()));
        }
        // Dépôt de fichiers venant des panneaux.
        if resp.dnd_hover_payload::<Vec<PathBuf>>().is_some() {
            ui.painter().rect_stroke(resp.rect, 0.0, Stroke::new(1.0_f32, theme::accent()), StrokeKind::Inside);
        }
        if let Some(files) = resp.dnd_release_payload::<Vec<PathBuf>>() {
            app.drop_files(&files, p, ui.input(|i| i.modifiers.shift));
        }
    }
    app.tree.open.contains(n.key)
}

fn folder_branch(app: &mut App, ui: &mut Ui, label: &str, path: &Path, kind: Icon, depth: usize, origin: Origin) {
    // Un même dossier peut apparaître dans plusieurs rubriques.
    let key = format!("{depth}:{}", path.display());
    let trash = fs::is_trash(path);
    let kind = if trash { Icon::Trash } else { kind };
    let n = Node { origin, expandable: !trash, ..Node::new(&key, label, kind, Some(path), depth) };
    if node(app, ui, n) && depth < 24 {
        subfolders(app, ui, path, depth + 1);
    }
}

fn subfolders(app: &mut App, ui: &mut Ui, path: &Path, depth: usize) {
    let hidden = app.options.show_hidden;
    for (name, child) in app.tree.folders(path, hidden) {
        folder_branch(app, ui, &name, &child, Icon::Folder, depth, Origin::Plain);
    }
}

fn note(ui: &mut Ui, text: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
    theme::text(ui.painter(), pos2(r.left() + 48.0, r.center().y), Align2::LEFT_CENTER, text, 11.5, theme::dim());
}

fn header(app: &mut App, ui: &mut Ui, section: Section, key: &str, label: &str, kind: Icon, path: Option<&Path>) -> bool {
    let n = Node { origin: Origin::Section(section), ..Node::new(key, label, kind, path, 0) };
    node(app, ui, n)
}

fn places_list(app: &mut App, ui: &mut Ui, places: Option<Places>, kind: Icon, empty: &str) {
    match places {
        None => note(ui, tr("Recherche…")),
        Some(list) if list.is_empty() => note(ui, empty),
        Some(list) => {
            for (label, path) in list {
                folder_branch(app, ui, &label, &path, kind, 1, Origin::Plain);
            }
        }
    }
}

/// Ce qu'une rubrique affiche quand on l'ouvre dans un panneau ; `None` tant qu'on le cherche.
pub fn view_items(app: &mut App, path: &Path, ctx: &egui::Context) -> Option<Places> {
    let (key, library) = vfs::view_key(path)?;
    let named = |p: &PathBuf| (label_of(p), p.clone());
    match key.as_str() {
        "pinned" => app.tree.lookups.get(Query::Pinned, ctx),
        "recent" => app.tree.lookups.get(Query::Recent, ctx),
        "network" => app.tree.lookups.get(Query::Network, ctx),
        "linux" => app.tree.lookups.get(Query::Linux, ctx),
        "cloud" => Some(app.tree.cloud.clone()),
        "favorites" => Some(app.favorites.iter().map(named).collect()),
        "mine" => Some(app.tree.shortcuts.iter().map(named).collect()),
        "collections" => {
            let names = crate::store::collections().names();
            Some(names.into_iter().map(|n| (n.clone(), vfs::collection_path(&n))).collect())
        }
        "ftp" => Some(
            app.tree
                .ftp_sites
                .iter()
                .filter_map(|url| vfs::parse_server(url).map(|(site, remote)| (url.clone(), vfs::ftp_path(&site, &remote))))
                .collect(),
        ),
        "libraries" => Some(match library {
            None => app.tree.libraries.iter().map(|(n, _)| (n.clone(), vfs::library_path(n))).collect(),
            Some(wanted) => app.tree.libraries.iter().filter(|l| l.0 == wanted).flat_map(|l| l.1.iter().map(named)).collect(),
        }),
        _ => Some(Vec::new()),
    }
}

/// En-tête d'une rubrique : un clic l'ouvre dans le panneau, la flèche la déplie.
fn view_header(app: &mut App, ui: &mut Ui, section: Section, key: &str, label: &str, kind: Icon) -> bool {
    header(app, ui, section, key, label, kind, Some(&vfs::view_path(key)))
}

fn section(app: &mut App, ui: &mut Ui, section: Section) {
    let home = fs::home_dir();
    match section {
        Section::Home => {
            let origin = Origin::Section(section);
            let n = Node { expandable: false, origin, ..Node::new("home", tr("Accueil"), Icon::Home, Some(&home), 0) };
            node(app, ui, n);
            if app.tree.show_recent {
                let recent = vfs::view_path("recent");
                let origin = Origin::Recent;
                let n = Node { expandable: false, origin, ..Node::new("recent", tr("Fichiers récents"), Icon::List, Some(&recent), 0) };
                node(app, ui, n);
            }
        }
        Section::Pinned => {
            if view_header(app, ui, section, "pinned", tr("Épinglés de Windows"), Icon::Star) {
                let list = app.tree.lookups.get(Query::Pinned, ui.ctx());
                places_list(app, ui, list, Icon::Folder, tr("Aucun dossier épinglé"));
            }
        }
        Section::Favorites => {
            if view_header(app, ui, section, "favorites", tr("Favoris"), Icon::Folder) {
                for f in app.favorites.clone() {
                    let label = label_of(&f);
                    let n = Node { expandable: false, origin: Origin::Favorite, ..Node::new("fav", &label, Icon::Star, Some(&f), 1) };
                    node(app, ui, n);
                }
                if app.favorites.is_empty() {
                    note(ui, tr("Aucun favori"));
                }
            }
        }
        Section::Desktop => {
            let desktop = home.join("Desktop");
            if header(app, ui, section, "desktop", tr("Bureau"), Icon::Desktop, Some(&desktop)) {
                subfolders(app, ui, &desktop, 1);
            }
        }
        Section::Computer => {
            // Un clic ouvre « Ce PC » dans le panneau ; la flèche déplie la branche.
            if header(app, ui, section, "computer", tr("Ce PC"), Icon::Computer, Some(Path::new(vfs::COMPUTER))) {
                for d in app.tree.drives.clone() {
                    folder_branch(app, ui, &d.label, &d.path, Icon::Drive, 1, Origin::Plain);
                }
                // Téléphones branchés (F5 relit la liste après un branchement).
                for (name, path) in app.tree.lookups.get(Query::Phones, ui.ctx()).unwrap_or_default() {
                    let key = format!("phone:{name}");
                    let icon = if crate::phone::is_network(&name) { Icon::MediaServer } else { Icon::Phone };
                    node(app, ui, Node { expandable: false, ..Node::new(&key, &name, icon, Some(&path), 1) });
                }
            }
        }
        Section::Network => {
            if view_header(app, ui, section, "network", tr("Réseau"), Icon::Computer) {
                match app.tree.lookups.get(Query::Network, ui.ctx()) {
                    None => note(ui, tr("Recherche…")),
                    Some(list) if list.is_empty() => note(ui, tr("Aucun ordinateur visible")),
                    Some(list) => {
                        for (label, host) in list {
                            let host = host.display().to_string();
                            let host_name = host.trim_start_matches('\\').to_string();
                            let key = format!("host:{host}");
                            let address = PathBuf::from(&host);
                            if node(app, ui, Node::new(&key, &label, Icon::Computer, Some(&address), 1)) {
                                let shares = app.tree.lookups.get(Query::Shares(host), ui.ctx());
                                match shares {
                                    None => note(ui, tr("Recherche…")),
                                    Some(s) if s.is_empty() => {
                                        note(ui, tr("Aucun partage visible (identifiants requis ?)"));
                                        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::click());
                                        let ink = if resp.hovered() { theme::text_color() } else { theme::dim() };
                                        theme::text(ui.painter(), pos2(r.left() + 48.0, r.center().y), Align2::LEFT_CENTER, tr("Se connecter…"), 12.0, ink);
                                        if resp.clicked() {
                                            app.dialog = Some(crate::dialogs::Dialog::NetLogin { host: host_name.clone(), user: String::new(), password: String::new(), error: None });
                                        }
                                    }
                                    Some(s) => {
                                        for (name, path) in s {
                                            folder_branch(app, ui, &name, &path, Icon::Folder, 2, Origin::Plain);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        Section::Trash => {
            let path = fs::trash_path();
            let origin = Origin::Section(section);
            let n = Node { expandable: false, origin, ..Node::new("trash", tr("Corbeille"), Icon::Trash, Some(&path), 0) };
            node(app, ui, n);
        }
        Section::Linux => {
            // La rubrique n'apparaît que si une distribution est installée.
            let Some(list) = app.tree.lookups.get(Query::Linux, ui.ctx()).filter(|l| !l.is_empty()) else { return };
            if view_header(app, ui, section, "linux", "Linux", Icon::Computer) {
                places_list(app, ui, Some(list), Icon::Drive, "");
            }
        }
        Section::Cloud => {
            if app.tree.cloud.is_empty() {
                return;
            }
            if view_header(app, ui, section, "cloud", tr("Cloud"), Icon::Folder) {
                let list = app.tree.cloud.clone();
                places_list(app, ui, Some(list), Icon::Folder, "");
            }
        }
        Section::Libraries => {
            if view_header(app, ui, section, "libraries", tr("Bibliothèques"), Icon::Folder) {
                for (name, folders) in app.tree.libraries.clone() {
                    let key = format!("library:{name}");
                    let view = vfs::library_path(&name);
                    if node(app, ui, Node::new(&key, &name, Icon::Folder, Some(&view), 1)) {
                        for f in folders {
                            let public = std::env::var_os("PUBLIC").is_some_and(|p| f.starts_with(p));
                            let label = if public { format!("{} (public)", label_of(&f)) } else { label_of(&f) };
                            folder_branch(app, ui, &label, &f, Icon::Folder, 2, Origin::Plain);
                        }
                    }
                }
                if app.tree.libraries.is_empty() {
                    note(ui, tr("Aucune bibliothèque"));
                }
            }
        }
        Section::Ftp => {
            if view_header(app, ui, section, "ftp", "FTP/SFTP", Icon::Computer) {
                for site in app.tree.ftp_sites.clone() {
                    let (resp, _) = line(ui, &site, Icon::Drive, 1, None, false, None);
                    let resp = resp.on_hover_text(tr("Ouvrir dans le panneau actif"));
                    if resp.clicked() {
                        app.open_ftp(app.active, &site);
                    }
                    resp.context_menu(|ui| {
                        if ui.button(tr("Retirer ce site")).clicked() {
                            app.tree.ftp_sites.retain(|s| *s != site);
                            app.tree.forget(Removed::Ftp(site.clone()));
                            app.save_config();
                            ui.close_menu();
                        }
                    });
                }
                let (resp, _) = line(ui, tr("Ajouter un site…"), Icon::Plus, 1, None, false, None);
                if resp.clicked() {
                    app.dialog = Some(Dialog::AddFtp { url: "ftp://".into() });
                }
            }
        }
        Section::Collections => {
            let names = crate::store::collections().names();
            if view_header(app, ui, section, "collections", tr("Collections de fichiers"), Icon::Collection) {
                for name in &names {
                    let path = vfs::collection_path(name);
                    let key = format!("collection:{name}");
                    let n = Node { expandable: false, origin: Origin::Collection, ..Node::new(&key, name, Icon::Collection, Some(&path), 1) };
                    node(app, ui, n);
                }
                if names.is_empty() {
                    note(ui, tr("Clic droit pour créer une collection"));
                }
            }
        }
        Section::Mine => {
            if view_header(app, ui, section, "mine", tr("Mes dossiers"), Icon::Folder) {
                for (i, path) in app.tree.shortcuts.clone().into_iter().enumerate() {
                    folder_branch(app, ui, &label_of(&path), &path, Icon::Folder, 1, Origin::Shortcut(i));
                }
                if app.tree.shortcuts.is_empty() {
                    note(ui, tr("Clic droit sur un dossier pour l'ajouter"));
                }
            }
        }
    }
}

pub fn draw(app: &mut App, ui: &mut Ui) {
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        for i in app.tree.order.clone() {
            if app.tree.shown[i] {
                let top = ui.cursor().top();
                section(app, ui, SECTIONS[i].0);
                if ui.cursor().top() > top {
                    ui.add_space(6.0);
                }
            }
        }
        // Clic droit dans le vide : réglages de l'arborescence.
        let rest = ui.available_size().max(vec2(ui.available_width(), 60.0));
        ui.allocate_response(rest, Sense::click()).context_menu(|ui| options_menu(app, ui));
    });
}

#[cfg(test)]
mod tests {
    use super::ftp_url;

    #[test]
    fn ftp_addresses() {
        assert_eq!(ftp_url("exemple.org/pub").unwrap(), "ftp://exemple.org/pub");
        assert_eq!(ftp_url("FTPS://moi@exemple.org").unwrap(), "ftps://moi@exemple.org");
        assert!(ftp_url("ftp://moi:secret@exemple.org").is_err());
        assert!(ftp_url("ftp://").is_err());
        assert!(ftp_url("http://exemple.org").is_err());
    }
}
