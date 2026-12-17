//! État de l'application, commandes, barres et raccourcis.

use crate::i18n::tr;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::time::Instant;

use eframe::egui::{self, pos2, vec2, Align2, Color32, Key, Rect, Sense, Stroke, Ui, UiBuilder};

use crate::dialogs::{self, Dialog};
use crate::fs::{self, Entry};
use crate::ops::{Conflict, Job, Pair, Running, Undo};
use crate::preview::Panels;
use crate::pane::{Column, FolderOrder, Pane, ViewMode, ViewOptions};
use crate::shellmenu::{self, Choice, Line, Target};
use tree::Action;
use crate::theme::{self, Icon};
use crate::columns::ColumnSet;
use crate::commands::{self, Keymap};
use crate::extra::{Extra, Manage, Purpose};
use crate::store::{self, Named};
use crate::tools::Tools;
use crate::tree::{self, Tree};
use crate::{vfs, winclip};

pub const APP_NAME: &str = "OpenPane";

/// Que faire d'un double-clic sur une archive ZIP, 7z ou RAR ?
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ArchiveOpen {
    Ask,
    /// Comme un dossier, dans cette application.
    Browse,
    /// Avec le programme choisi dans Windows.
    Default,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Layout {
    Single,
    Vertical,
    Horizontal,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cmd {
    Back,
    Forward,
    Up,
    Home,
    Refresh,
    NewTab,
    CloseTab,
    CopyToOther,
    MoveToOther,
    CopyAs,
    ClipCopy,
    ClipCut,
    ClipPaste,
    CopyNames,
    Delete,
    DeletePermanent,
    Rename,
    AdvancedRename,
    UndoLast,
    NewFolder,
    NewFile,
    DatedFolder,
    Zip,
    Unzip,
    Properties,
    FolderSizes,
    SelectAll,
    SelectNone,
    SelectInvert,
    SelectPattern,
    SelectSimilar,
    SelectInOther,
    SelectNotInOther,
    SelectEmptyFolders,
    ToggleHidden,
    ToggleFlat,
    TogglePreview,
    SwapPanes,
    SameAsOther,
    Find,
    Duplicates,
    Sync,
    Slideshow,
    AddFavorite,
    Help,
    ToggleMeta,
    /// Supprime le fichier lui-même (dans une collection, Suppr ne retire que de la collection).
    DeleteFile,
    SecureDelete,
    Hashes,
    ConvertImages,
    PrintList,
    EditNote,
    EditMetadata,
    NewCollection,
    Admin,
    QuickFindRepeat,
    RestoreFilter,
    TaskManager,
    NewWindow,
    Share,
    Redo,
}

pub struct App {
    pub panes: [Pane; 2],
    pub active: usize,
    pub layout: Layout,
    pub options: ViewOptions,
    pub show_tree: bool,
    pub show_preview: bool,
    pub tree: Tree,
    pub favorites: Vec<PathBuf>,
    pub dialog: Option<Dialog>,
    pub job: Option<Running>,
    /// Dernière opération terminée (titre, instant) : sa barre pleine reste un instant.
    pub job_ended: Option<(String, Instant)>,
    pub tools: Tools,
    /// Opérations en attente derrière celle en cours.
    pub waiting: VecDeque<Job>,
    pub undo: Vec<Undo>,
    /// Ce qui a été annulé et peut être refait, avec le moment de l'annulation.
    pub redo: Vec<(Undo, i64)>,
    /// Demander confirmation après un glisser-déposer.
    pub ask_drop: bool,
    /// Affichage retenu pour chaque dossier (si la case est cochée dans Paramètres).
    pub remember_views: bool,
    /// Couleurs automatiques des noms.
    pub color_rules: Vec<crate::colorrules::Rule>,
    /// Boutons sur mesure de la barre d'outils.
    pub buttons: Vec<crate::custom::Button>,
    /// Scripts trouvés dans le dossier des scripts (relu toutes les quelques secondes).
    pub scripts: Vec<crate::scripts::Script>,
    scripts_checked: Option<Instant>,
    /// Scripts en cours d'exécution.
    pub script_runs: Vec<Receiver<crate::scripts::Outcome>>,
    /// Script choisi dans un menu, à lancer à la prochaine image.
    pub script_wanted: Option<PathBuf>,
    /// Ce script vient du clic droit dans le vide : il porte sur le dossier ouvert.
    pub script_on_folder: bool,
    pub folder_views: crate::folderviews::FolderViews,
    pub archive_open: ArchiveOpen,
    /// Identifiant Windows de la fenêtre.
    pub hwnd: isize,
    /// Zones de dépôt dessinées : (rectangle, dossier), pour les fichiers venant de Windows.
    pub drop_zones: Vec<(Rect, PathBuf)>,
    /// Rectangle de sélection en cours, et zones qui déplacent un fichier.
    pub marquee: Option<crate::marquee::Marquee>,
    pub handles: Vec<Rect>,
    pub slow_rename: crate::slowrename::SlowRename,
    release_pointer: bool,
    pasted: bool,
    close_warned: bool,
    saved: (String, Instant),
    pub message: Option<(String, Instant)>,
    pub grid_columns: [usize; 2],
    search: String,
    typed: (String, Instant),
    /// Dernier nom saisi pour sauter à un fichier (Maj+F3 le cherche plus loin).
    last_quickfind: String,
    /// Dernier filtre effacé (Ctrl+Maj+8 le remet).
    prev_filter: String,
    thumbs: HashMap<(PathBuf, u32), Option<egui::TextureHandle>>,
    /// Part de la place prise par le premier des deux panneaux (0,5 : à égalité).
    pub split: f32,
    /// Colonnes propres à certains dossiers.
    pub folder_columns: crate::columns::FolderColumns,
    /// Pastilles Git (désactivées au départ).
    pub git_badges: bool,
    /// Chercher les mises à jour au démarrage.
    pub check_updates: bool,
    /// Largeur de l'arborescence, gardée d'un lancement à l'autre.
    tree_width: f32,
    pub updates: crate::update::Updates,
    /// Comparaison des deux panneaux : pour chacun, les noms présents de l'autre côté.
    pub compare: Option<[crate::compare::Names; 2]>,
    /// Taille des dossiers toujours affichée (calculée en arrière-plan).
    pub show_folder_sizes: bool,
    folder_sizes: crate::foldersizes::Sizes,
    /// Zoom de chaque affichage : Détails, Liste, Vignettes.
    pub zoom: [f32; 3],
    /// Vignettes en cours de préparation (en arrière-plan) et canaux du travail.
    thumbs_pending: HashSet<(PathBuf, u32)>,
    thumb_jobs: std::sync::mpsc::Sender<ThumbJob>,
    thumb_done: Receiver<((PathBuf, u32), Option<egui::ColorImage>)>,
    pub panels: Panels,
    pub show_meta: bool,
    pub layouts: Named,
    pub groups: Named,
    pub keymap: Keymap,
    /// Boutons de la barre d'outils (identifiants ; « | » sépare les groupes).
    pub toolbar: Vec<String>,
    pub columns: ColumnSet,
    /// Valeurs demandées à Windows (dimensions, durée…), gardées pour ne pas les relire.
    pub props: HashMap<(PathBuf, &'static str), Option<String>>,
    pub props_budget: u32,
    pub hashes: Option<crate::hashcols::HashColumns>,
    pub elevated: bool,
    quit: bool,
    theme: egui::ThemePreference,
    applied_theme: Option<egui::ThemePreference>,
    light_fonts: Option<bool>,
    trash_full: (bool, Option<Instant>),
    space: [(PathBuf, Option<(u64, u64)>, Instant); 2],
    last_check: Instant,
    had_focus: bool,
    title: String,
    shot: Option<PathBuf>,
    frames: u32,
    menu: Option<(Receiver<Choice>, Vec<tree::Action>)>,
    /// Dossier et noms présents à l'ouverture du menu « vide », pour repérer un « Nouveau ».
    before_menu: Option<(PathBuf, HashSet<std::ffi::OsString>)>,
}

/// Hauteur de la barre Fichier / Édition / Outils / Paramètres.
const MENU_BAR: f32 = 33.0;

/// Un menu de cette barre. Trop haut pour la fenêtre, il défile : sans cela egui le remonterait
/// par-dessus la barre.
fn top_menu(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) {
    ui.menu_button(title, |ui| {
        let room = (ui.ctx().screen_rect().height() - MENU_BAR - 24.0).max(80.0);
        egui::ScrollArea::vertical().max_height(room).min_scrolled_height(room).show(ui, add);
    });
}

/// Largeur de l'arborescence tant qu'on ne l'a pas changée.
const TREE_WIDTH: f32 = 353.0;

/// Largeurs permises à cette image : une seule juste après un double-clic sur sa bordure.
fn tree_width_range(ctx: &egui::Context) -> std::ops::RangeInclusive<f32> {
    if ctx.data_mut(|d| d.remove_temp::<bool>(egui::Id::new("tree-reset"))).is_some() {
        TREE_WIDTH..=TREE_WIDTH
    } else {
        150.0..=600.0
    }
}

/// Un double-clic sur la bordure de droite de l'arborescence lui rend sa largeur d'origine.
fn watch_tree_edge(ctx: &egui::Context, panel: Rect) {
    let hit = ctx.input(|i| {
        i.pointer.button_double_clicked(egui::PointerButton::Primary)
            && i.pointer.interact_pos().is_some_and(|p| (p.x - panel.right()).abs() <= 6.0 && panel.y_range().contains(p.y))
    });
    if hit {
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("tree-reset"), true));
        ctx.request_repaint();
    }
}

fn join_paths(files: &[PathBuf]) -> String {
    files.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\r\n")
}

pub(crate) fn config_file() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| fs::home_dir().join(".config"));
    base.join(APP_NAME).join("config.txt")
}

/// Ligne de menu dont l'identifiant désigne la commande ajoutée à `actions`.
fn own_line(actions: &mut Vec<tree::Action>, label: &str, action: tree::Action, checked: bool) -> Line {
    actions.push(action);
    Line::Item { label: label.to_string(), id: actions.len() - 1, checked }
}

/// Écrit d'abord à côté puis remplace, pour ne jamais laisser un fichier tronqué.
fn write_config(text: &str) {
    let file = config_file();
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let temp = file.with_extension("tmp");
    if std::fs::write(&temp, text).is_ok() {
        let _ = std::fs::rename(&temp, &file);
    }
}

impl App {
    pub fn new(shot: Option<PathBuf>, start: Option<PathBuf>) -> App {
        if shot.is_some() {
            crate::store::stop_saving();
        }
        let mut left = start.clone().unwrap_or_else(fs::root_dir);
        let mut right = left.clone();
        let mut app_layout = Layout::Vertical;
        let mut options = ViewOptions::default();
        let (mut show_tree, mut show_preview) = (true, false);
        let mut show_meta = false;
        let mut theme_choice = egui::ThemePreference::System;
        let mut favorites = Vec::new();
        let mut folder_tree = Tree::new();
        let mut ask_drop = true;
        let mut archive_open = ArchiveOpen::Ask;
        let mut columns = ColumnSet::default();
        let mut keymap = Keymap::default();
        let default_toolbar = || -> Vec<String> { commands::DEFAULT_TOOLBAR.iter().map(|s| s.to_string()).collect() };
        let mut toolbar = default_toolbar();
        let mut loaded_zoom = [1.0f32; 3];
        let mut split = 0.5f32;
        let mut show_folder_sizes = false;
        let mut git_badges = false;
        let mut check_updates = true;
        let mut tree_width = 353.0_f32;
        let mut folder_columns = crate::columns::FolderColumns::default();
        let mut remember_views = true;
        let mut color_rules = Vec::new();
        let mut buttons = Vec::new();
        let mut folder_views = crate::folderviews::FolderViews::default();
        let mut tabs: [Vec<(String, PathBuf)>; 2] = Default::default();
        let mut current = [0usize; 2];
        if let Ok(text) = std::fs::read_to_string(config_file()) {
            for line in text.lines() {
                let Some((k, v)) = line.split_once('=') else { continue };
                let on = v == "1";
                match k {
                    "favorite" => favorites.push(PathBuf::from(v)),
                    "ask_drop" => ask_drop = on,
                    "remember_views" => remember_views = on,
                    "folder_sizes" => show_folder_sizes = on,
                    "git_badges" => git_badges = on,
                    "updates" => check_updates = on,
                    "tree_width" => tree_width = v.parse::<f32>().map_or(353.0, |w| w.clamp(150.0, 600.0)),
                    "foldercolumns" => folder_columns.load(v),
                    "split" => split = v.parse::<f32>().map_or(0.5, |s| s.clamp(0.05, 0.95)),
                    "folderview" => folder_views.load(v),
                    "foldersort" => folder_views.load_sort(v),
                    "colorrule" => color_rules.extend(crate::colorrules::Rule::load(v)),
                    "button" => buttons.extend(crate::custom::Button::load(v)),
                    "zoom" => {
                        let parts: Vec<f32> = v.split(',').filter_map(|p| p.parse().ok()).collect();
                        if parts.len() == 3 {
                            for (i, p) in parts.iter().enumerate() {
                                loaded_zoom[i] = p.clamp(0.5, 3.0);
                            }
                        }
                    }
                    "opener_image" | "opener_video" | "opener_audio" => {
                        let mut all = fs::openers();
                        let i = match k {
                            "opener_image" => 0,
                            "opener_video" => 1,
                            _ => 2,
                        };
                        all[i] = v.to_string();
                        fs::set_openers(all);
                    }
                    "archive_open" => {
                        archive_open = match v {
                            "browse" => ArchiveOpen::Browse,
                            "default" => ArchiveOpen::Default,
                            _ => ArchiveOpen::Ask,
                        }
                    }
                    "tab0" | "tab1" => {
                        if let Some((view, path)) = v.split_once('|') {
                            tabs[usize::from(k == "tab1")].push((view.to_string(), PathBuf::from(path)));
                        }
                    }
                    "current0" => current[0] = v.parse().unwrap_or(0),
                    "current1" => current[1] = v.parse().unwrap_or(0),
                    "left" if start.is_none() && Path::new(v).is_dir() => left = v.into(),
                    "right" if start.is_none() && Path::new(v).is_dir() => right = v.into(),
                    "layout" => {
                        app_layout = match v {
                            "single" => Layout::Single,
                            "horizontal" => Layout::Horizontal,
                            _ => Layout::Vertical,
                        }
                    }
                    "hidden" => options.show_hidden = on,
                    "numeric" => options.numeric = on,
                    "tree" => show_tree = on,
                    "preview" => show_preview = on,
                    "metadata" => show_meta = on,
                    "theme" => {
                        theme_choice = match v {
                            "light" => egui::ThemePreference::Light,
                            "dark" => egui::ThemePreference::Dark,
                            _ => egui::ThemePreference::System,
                        }
                    }
                    "toolbar" => {
                        toolbar = v.split(',').filter(|id| commands::is_tool_id(id)).map(String::from).collect();
                        // La barre d'origine d'avant est remplacée par la nouvelle.
                        if toolbar.iter().map(String::as_str).eq(commands::OLD_DEFAULT_TOOLBAR.iter().copied())
                            || toolbar.iter().map(String::as_str).eq(commands::PREVIOUS_DEFAULT_TOOLBAR.iter().copied())
                            || toolbar.iter().map(String::as_str).eq(commands::PREVIOUS_DEFAULT_TOOLBAR_2.iter().copied())
                            || toolbar.iter().map(String::as_str).eq(commands::PREVIOUS_DEFAULT_TOOLBAR_3.iter().copied())
                            || toolbar.iter().map(String::as_str).eq(commands::PREVIOUS_DEFAULT_TOOLBAR_4.iter().copied())
                        {
                            toolbar = default_toolbar();
                        }
                    }
                    _ if columns.load_line(k, v) => {}
                    _ if k.starts_with("key_") => keymap.load_line(&k[4..], v),
                    _ => folder_tree.load(k, v),
                }
            }
        }
        // Tous les onglets de la dernière fois (sauf si un dossier est demandé).
        let mut panes = [Pane::new(left), Pane::new(right)];
        if start.is_none() {
            for side in 0..2 {
                let usable: Vec<(usize, &(String, PathBuf))> = tabs[side]
                    .iter()
                    .enumerate()
                    .filter(|(_, (_, p))| p.is_dir() || fs::is_trash(p) || vfs::is_computer(p) || vfs::is_view(p) || vfs::in_archive(p).is_some())
                    .collect();
                if usable.is_empty() {
                    continue;
                }
                let mut restored = Vec::new();
                for (_, (view, path)) in &usable {
                    let mut tab = crate::pane::Tab::new(path.clone());
                    tab.view = match view.as_str() {
                        "list" => ViewMode::List,
                        "thumbs" => ViewMode::Thumbs,
                        _ => ViewMode::Details,
                    };
                    restored.push(tab);
                }
                panes[side].active = usable.iter().position(|(i, _)| *i == current[side]).unwrap_or(0);
                panes[side].tabs = restored;
            }
        }
        let (thumb_jobs, thumb_done) = start_thumbnail_workers();
        App {
            panes,
            active: 0,
            layout: app_layout,
            options,
            show_tree,
            show_preview,
            tree: folder_tree,
            favorites,
            dialog: None,
            job: None,
            job_ended: None,
            tools: Tools::default(),
            waiting: VecDeque::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            ask_drop,
            archive_open,
            hwnd: 0,
            drop_zones: Vec::new(),
            marquee: None,
            handles: Vec::new(),
            slow_rename: Default::default(),
            release_pointer: false,
            pasted: false,
            close_warned: false,
            saved: (String::new(), Instant::now()),
            message: None,
            grid_columns: [1, 1],
            search: String::new(),
            typed: (String::new(), Instant::now()),
            last_quickfind: String::new(),
            prev_filter: String::new(),
            thumbs: HashMap::new(),
            zoom: loaded_zoom,
            show_folder_sizes,
            folder_sizes: Default::default(),
            compare: None,
            git_badges,
            check_updates,
            tree_width,
            updates: Default::default(),
            folder_columns,
            split,
            remember_views,
            color_rules,
            buttons,
            scripts: crate::scripts::list(),
            scripts_checked: None,
            script_runs: Vec::new(),
            script_wanted: None,
            script_on_folder: false,
            folder_views,
            thumbs_pending: HashSet::new(),
            thumb_jobs,
            thumb_done,
            panels: Panels::new(),
            show_meta,
            layouts: Named::load(&store::data_dir().join("layouts.txt")),
            groups: Named::load(&store::data_dir().join("groups.txt")),
            keymap,
            toolbar,
            columns,
            props: HashMap::new(),
            props_budget: 0,
            hashes: None,
            elevated: crate::admin::is_elevated(),
            quit: false,
            theme: theme_choice,
            applied_theme: None,
            light_fonts: None,
            trash_full: (false, None),
            space: [(PathBuf::new(), None, Instant::now()), (PathBuf::new(), None, Instant::now())],
            last_check: Instant::now(),
            had_focus: true,
            title: String::new(),
            shot,
            frames: 0,
            menu: None,
            before_menu: None,
        }
    }

    pub fn save_config(&self) {
        // Une capture de test ne modifie pas les réglages.
        if self.shot.is_some() {
            return;
        }
        write_config(&self.config_text());
    }

    fn config_text(&self) -> String {
        let b = |v: bool| if v { "1" } else { "0" };
        let layout = match self.layout {
            Layout::Single => "single",
            Layout::Vertical => "vertical",
            Layout::Horizontal => "horizontal",
        };
        let theme_name = match self.theme {
            egui::ThemePreference::Light => "light",
            egui::ThemePreference::Dark => "dark",
            egui::ThemePreference::System => "system",
        };
        let mut text = format!(
            "layout={layout}\nhidden={}\nnumeric={}\ntree={}\npreview={}\nmetadata={}\ntheme={theme_name}\nask_drop={}\narchive_open={}\n",
            b(self.options.show_hidden),
            b(self.options.numeric),
            b(self.show_tree),
            b(self.show_preview),
            b(self.show_meta),
            b(self.ask_drop),
            match self.archive_open {
                ArchiveOpen::Ask => "ask",
                ArchiveOpen::Browse => "browse",
                ArchiveOpen::Default => "default",
            },
        );
        text.push_str(&format!("lang={}\n", crate::i18n::choice()));
        text.push_str(&format!("tree_width={:.0}\n", self.tree_width));
        for (side, pane) in self.panes.iter().enumerate() {
            // Les serveurs FTP ne sont pas rouverts : leur mot de passe n'est pas gardé.
            let kept: Vec<(usize, &crate::pane::Tab)> =
                pane.tabs.iter().enumerate().filter(|(_, t)| !vfs::is_ftp(&t.path) && !crate::phone::is_phone(&t.path)).collect();
            for (_, tab) in &kept {
                let view = match tab.view {
                    ViewMode::Details => "details",
                    ViewMode::List => "list",
                    ViewMode::Thumbs => "thumbs",
                };
                text.push_str(&format!("tab{side}={view}|{}\n", tab.path.display()));
            }
            let current = kept.iter().find(|(i, _)| *i == pane.active).map(|(i, _)| *i);
            // Numéro d'origine : il sert à retrouver l'onglet après filtrage.
            let index = current.and_then(|c| kept.iter().position(|(i, _)| *i == c)).unwrap_or(0);
            text.push_str(&format!("current{side}={index}\n"));
        }
        for f in &self.favorites {
            text.push_str(&format!("favorite={}\n", f.display()));
        }
        self.tree.save(&mut text);
        for line in self.folder_columns.lines(&self.columns) {
            text.push_str(&line);
            text.push('\n');
        }
        text.push_str(&format!("toolbar={}\n", self.toolbar.join(",")));
        text.push_str(&format!("zoom={},{},{}\n", self.zoom[0], self.zoom[1], self.zoom[2]));
        text.push_str(&format!("remember_views={}\n", u8::from(self.remember_views)));
        text.push_str(&format!("split={:.3}\n", self.split));
        text.push_str(&format!("folder_sizes={}\n", u8::from(self.show_folder_sizes)));
        text.push_str(&format!("git_badges={}\n", u8::from(self.git_badges)));
        text.push_str(&format!("updates={}\n", u8::from(self.check_updates)));
        for button in &self.buttons {
            text.push_str(&button.line());
            text.push('\n');
        }
        for rule in &self.color_rules {
            text.push_str(&rule.line());
            text.push('\n');
        }
        for line in self.folder_views.lines() {
            text.push_str(&line);
            text.push('\n');
        }
        for (i, (id, _)) in fs::OPENER_KINDS.iter().enumerate() {
            let program = fs::openers()[i].clone();
            if !program.is_empty() {
                text.push_str(&format!("opener_{id}={program}\n"));
            }
        }
        for line in self.keymap.to_lines() {
            text.push_str(&format!("key_{line}\n"));
        }
        text
    }

    /// Enregistre de temps en temps, pour ne rien perdre si l'ordinateur s'arrête.
    fn autosave(&mut self) {
        if self.shot.is_some() || self.saved.1.elapsed().as_secs() < 5 {
            return;
        }
        let text = self.config_text();
        if text != self.saved.0 {
            write_config(&text);
            self.saved.0 = text;
        }
        self.saved.1 = Instant::now();
    }

    /// Valeur d'une propriété Windows (durée, dimensions…), demandée quelques-unes par image.
    pub fn property(&mut self, path: &Path, name: &'static str) -> Option<String> {
        let key = (path.to_path_buf(), name);
        if let Some(value) = self.props.get(&key) {
            return value.clone();
        }
        if self.props_budget == 0 {
            return None;
        }
        self.props_budget -= 1;
        if self.props.len() > 4000 {
            self.props.clear();
        }
        let value = crate::winmeta::property(path, name);
        self.props.insert(key, value.clone());
        value
    }

    pub fn say(&mut self, msg: impl Into<String>) {
        self.message = Some((msg.into(), Instant::now()));
    }

    /// Ouvre le dossier d'un fichier et le sélectionne (favori qui est un fichier).
    pub fn reveal(&mut self, file: &Path) {
        let Some(parent) = file.parent() else { return };
        self.panes[self.active].tab_mut().navigate(parent.to_path_buf());
        self.select(file);
    }

    pub fn add_favorite(&mut self, path: &Path) {
        if !self.favorites.iter().any(|f| f == path) {
            self.favorites.push(path.to_path_buf());
            self.save_config();
        }
    }

    pub fn remove_favorite(&mut self, path: &Path) {
        self.favorites.retain(|f| f != path);
        self.tree.forget(crate::tree::Removed::Favorite(path.to_path_buf()));
        self.save_config();
    }

    /// Ouvre le menu clic droit de Windows, précédé de nos commandes.
    pub fn shell_menu(&mut self, ctx: &egui::Context, target: Target, items: tree::MenuItems) {
        let mut actions = Vec::new();
        let lines = items
            .into_iter()
            .map(|item| match item {
                Some((label, action)) => own_line(&mut actions, &label, action, false),
                None => Line::Separator,
            })
            .collect();
        self.open_menu(ctx, target, lines, Vec::new(), actions);
    }

    fn open_menu(&mut self, ctx: &egui::Context, target: Target, top: Vec<Line>, bottom: Vec<Line>, actions: Vec<tree::Action>) {
        if self.menu.is_some() {
            return;
        }
        self.before_menu = None;
        let wake = ctx.clone();
        let answer = shellmenu::show(target, top, bottom, !theme::is_light(), move || wake.request_repaint());
        self.menu = Some((answer, actions));
    }

    /// Clic droit dans le vide d'un dossier : comme dans l'Explorateur.
    pub fn folder_menu(&mut self, ctx: &egui::Context, side: usize) {
        use tree::Action;
        if self.menu.is_some() {
            return;
        }
        self.active = side;
        let tab = self.panes[side].tab();
        let (folder, view, sort, reverse) = (tab.path.clone(), tab.view, tab.sort, tab.reverse);
        let mut actions = Vec::new();
        let a = &mut actions;
        let views = [(ViewMode::Details, tr("Détails")), (ViewMode::List, tr("Liste")), (ViewMode::Thumbs, tr("Vignettes"))];
        let views = views.map(|(v, label)| own_line(a, label, Action::View(v), v == view)).into();
        let columns = [(Column::Name, tr("Nom")), (Column::Modified, tr("Modifié le")), (Column::Type, tr("Type")), (Column::Size, tr("Taille"))];
        let mut sorting: Vec<Line> = columns.map(|(c, label)| own_line(a, label, Action::Sort(c), c == sort)).into();
        sorting.push(Line::Separator);
        sorting.push(own_line(a, tr("Croissant"), Action::Reverse(false), !reverse));
        sorting.push(own_line(a, tr("Décroissant"), Action::Reverse(true), reverse));
        let current = self.panes[side].tab().group;
        let groups = crate::grouping::CHOICES.iter().map(|(g, label)| own_line(a, tr(label), Action::Group(*g), *g == current)).collect();
        let top = vec![
            Line::Sub { label: tr("Affichage").into(), lines: views },
            Line::Sub { label: tr("Trier par").into(), lines: sorting },
            Line::Sub { label: tr("Grouper par").into(), lines: groups },
            own_line(a, tr("Actualiser"), Action::Refresh, false),
            Line::Separator,
            own_line(a, tr("Coller\tCtrl+V"), Action::Paste, false),
            own_line(a, tr("Annuler la dernière opération\tCtrl+Z"), Action::UndoLast, false),
        ];
        // Les scripts qui s'appliquent à un dossier : ils travaillent sur celui qui est ouvert.
        let here: Vec<Entry> = Entry::stat(&folder).into_iter().collect();
        let mut scripts: Vec<Line> = self
            .scripts
            .iter()
            .filter(|s| s.fits(&here))
            .map(|s| own_line(a, &s.name, Action::RunScriptHere(s.path.clone()), false))
            .collect();
        if !scripts.is_empty() {
            scripts.push(Line::Separator);
        }
        if self.scripts.is_empty() {
            scripts.push(own_line(a, tr("Ajouter les 3 scripts d'exemple"), Action::AddScriptExamples, false));
        }
        scripts.push(own_line(a, tr("Gérer les scripts…"), Action::ManageScripts, false));
        let bottom = vec![
            Line::Sub { label: tr("Scripts").into(), lines: scripts },
            own_line(a, tr("Ajouter à l'arborescence"), Action::Add(folder.clone()), false),
            own_line(a, tr("Ajouter aux favoris"), Action::AddFavorite(folder.clone()), false),
        ];
        let names = std::fs::read_dir(&folder).map(|d| d.flatten().map(|e| e.file_name()).collect()).unwrap_or_default();
        let target = Target::Background(folder.display().to_string());
        self.open_menu(ctx, target, top, bottom, actions);
        self.before_menu = Some((folder, names));
    }

    /// Après « Nouveau », propose tout de suite de nommer l'élément, comme Windows.
    fn name_new_item(&mut self) {
        let Some((folder, before)) = self.before_menu.take() else { return };
        let side = self.active;
        if self.panes[side].tab().path != folder {
            return;
        }
        let Ok(list) = std::fs::read_dir(&folder) else { return };
        let new: Vec<PathBuf> = list.flatten().filter(|e| !before.contains(&e.file_name())).map(|e| e.path()).collect();
        let [path] = new.as_slice() else { return };
        let Some(entry) = Entry::stat(path) else { return };
        // Les noms proposés par Windows commencent ainsi ; un collage n'est pas renommé.
        if entry.name.starts_with("Nouveau") || entry.name.starts_with("Nouvel") || entry.name.starts_with("New ") {
            self.remember(Undo::Created(vec![path.clone()]));
            self.select(path);
            self.dialog = Some(Dialog::Rename { name: entry.name.clone(), entry });
        }
    }

    fn menu_answer(&mut self) {
        let Some((answer, _)) = &self.menu else { return };
        let choice = match answer.try_recv() {
            Ok(c) => c,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(_) => Choice::Nothing,
        };
        let Some((_, actions)) = self.menu.take() else { return };
        match choice {
            Choice::Own(i) => {
                if let Some(action) = actions.into_iter().nth(i) {
                    tree::apply(self, action);
                }
            }
            // Windows a pu créer, coller, supprimer, restaurer ou détacher quelque chose.
            Choice::Windows => {
                self.run(Cmd::Refresh, self.active);
                self.name_new_item();
            }
            Choice::EmptyTrash => self.dialog = Some(Dialog::ConfirmEmptyTrash),
            Choice::Nothing => {}
        }
    }

    /// Clic droit sur des fichiers ou dossiers : le menu de l'Explorateur de Windows,
    /// précédé de nos commandes.
    pub fn item_context_menu(&mut self, ctx: &egui::Context, side: usize) {
        if self.menu.is_some() {
            return;
        }
        self.active = side;
        let tab = self.panes[side].tab();
        let selection = tab.selection();
        let Some(first) = selection.first().cloned() else { return };
        let files: Vec<PathBuf> = tab.selection_roots().into_iter().map(|e| e.path).collect();
        let in_collection = vfs::collection_name(&tab.path).filter(|_| vfs::is_collection(&tab.path));
        let single = selection.len() == 1;
        let all_images = selection.iter().all(|e| e.is_image());
        let any_dir = selection.iter().any(|e| e.is_dir);
        let any_archive = selection.iter().any(|e| !e.is_dir && vfs::is_archive_name(&e.path));
        let parent = first.path.parent().map(Path::to_path_buf);
        let same_folder: Vec<String> = selection
            .iter()
            .filter(|e| e.path.parent().map(Path::to_path_buf) == parent)
            .map(|e| e.path.display().to_string())
            .collect();

        let mut actions = Vec::new();
        let a = &mut actions;
        let mut top: Vec<Line> = Vec::new();
        if single && first.is_dir {
            top.push(own_line(a, tr("Ouvrir dans un nouvel onglet"), Action::OpenTab(first.path.clone()), false));
            top.push(own_line(a, tr("Ajouter à l'arborescence"), Action::Add(first.path.clone()), false));
        }
        // Pour un dossier comme pour un fichier : celui de Windows est retiré du menu.
        if single {
            top.push(own_line(a, tr("Ajouter aux favoris"), Action::AddFavorite(first.path.clone()), false));
            top.push(Line::Separator);
        }
        top.push(own_line(a, tr("Copier vers l'autre panneau"), Action::Command(Cmd::CopyToOther), false));
        top.push(own_line(a, tr("Déplacer vers l'autre panneau"), Action::Command(Cmd::MoveToOther), false));
        if single {
            top.push(own_line(a, tr("Renommer…"), Action::Command(Cmd::Rename), false));
        } else {
            top.push(own_line(a, tr("Renommage avancé…"), Action::Command(Cmd::AdvancedRename), false));
        }
        top.push(Line::Separator);
        let mut colors = vec![own_line(a, tr("Aucune"), Action::Label(files.clone(), None), false)];
        for (i, (name, ..)) in store::COLORS.iter().enumerate() {
            colors.push(own_line(a, tr(name), Action::Label(files.clone(), Some(i as u8)), false));
        }
        top.push(Line::Sub { label: tr("Étiquette").into(), lines: colors });
        top.push(own_line(a, tr("Note…"), Action::Command(Cmd::EditNote), false));
        let names = store::collections().names();
        let mut lines: Vec<Line> =
            names.iter().map(|n| own_line(a, n, Action::AddToCollection(n.clone(), files.clone()), false)).collect();
        if !lines.is_empty() {
            lines.push(Line::Separator);
        }
        lines.push(own_line(a, tr("Nouvelle collection…"), Action::NewCollectionWith(files.clone()), false));
        top.push(Line::Sub { label: tr("Ajouter à une collection").into(), lines });
        let fitting: Vec<Line> = self
            .scripts
            .iter()
            .filter(|s| s.fits(&selection))
            .map(|s| own_line(a, &s.name, Action::RunScript(s.path.clone()), false))
            .collect();
        // Le menu « Scripts » est toujours là, même vide, pour qu'on le trouve.
        let mut scripts = fitting;
        if !scripts.is_empty() {
            scripts.push(Line::Separator);
        }
        // Un fichier PowerShell ou Python sélectionné peut devenir un script.
        let addable: Vec<PathBuf> = selection
            .iter()
            .filter(|e| !e.is_dir && crate::scripts::is_script(&e.path) && e.path.parent() != Some(crate::scripts::folder().as_path()))
            .map(|e| e.path.clone())
            .collect();
        if !addable.is_empty() {
            top.push(own_line(a, tr("Ajouter aux scripts"), Action::AddScripts(addable), false));
        }
        if self.scripts.is_empty() {
            scripts.push(own_line(a, tr("Ajouter les 3 scripts d'exemple"), Action::AddScriptExamples, false));
        }
        scripts.push(own_line(a, tr("Gérer les scripts…"), Action::ManageScripts, false));
        top.push(Line::Sub { label: tr("Scripts").into(), lines: scripts });
        if in_collection.is_some() {
            top.push(own_line(a, tr("Retirer de la collection"), Action::Command(Cmd::Delete), false));
        }
        top.push(Line::Separator);
        top.push(own_line(a, tr("Empreintes de fichiers…"), Action::Command(Cmd::Hashes), false));
        if all_images {
            top.push(own_line(a, tr("Convertir les images…"), Action::Command(Cmd::ConvertImages), false));
        }
        if !any_dir {
            top.push(own_line(a, tr("Modifier les métadonnées"), Action::Command(Cmd::EditMetadata), false));
        }
        top.push(own_line(a, tr("Archiver en ZIP…"), Action::Command(Cmd::Zip), false));
        if any_archive {
            top.push(own_line(a, tr("Extraire l'archive"), Action::Command(Cmd::Unzip), false));
        }
        if any_dir {
            top.push(own_line(a, tr("Calculer la taille des dossiers"), Action::Command(Cmd::FolderSizes), false));
        }
        top.push(own_line(a, tr("Suppression sécurisée…"), Action::Command(Cmd::SecureDelete), false));
        self.open_menu(ctx, Target::Paths(same_folder), top, Vec::new(), actions);
    }

    /// Menu Windows de la sélection d'un panneau.
    pub fn windows_menu(&mut self, ctx: &egui::Context, side: usize) {
        let tab = self.panes[side].tab();
        let selection = tab.selection();
        let Some(first) = selection.first() else { return };
        let target = if tab.in_trash() {
            Target::Recycled(selection.iter().map(|e| e.path.display().to_string()).collect())
        } else {
            // Le menu de Windows porte sur les éléments d'un même dossier.
            let parent = first.path.parent();
            Target::Paths(
                selection.iter().filter(|e| e.path.parent() == parent).map(|e| e.path.display().to_string()).collect(),
            )
        };
        self.shell_menu(ctx, target, Vec::new());
    }

    pub fn space(&mut self, side: usize) -> Option<(u64, u64)> {
        let path = self.panes[side].tab().path.clone();
        let slot = &mut self.space[side];
        if slot.0 != path || slot.2.elapsed().as_secs() >= 5 {
            *slot = (path.clone(), fs::disk_space(&path), Instant::now());
        }
        slot.1
    }

    pub fn set_clip(&mut self, files: Vec<PathBuf>, cut: bool) {
        if files.iter().any(|f| vfs::is_virtual_item(f)) {
            self.say(tr("Depuis une archive ou un serveur, utilisez « Copier vers l'autre panneau »"));
            return;
        }
        if winclip::set_files(&files, cut) {
            let verb = if cut { tr("coupé(s)") } else { tr("copié(s)") };
            self.say(tf!("{} élément(s) {verb} — collez ici ou dans l'Explorateur (Ctrl+V)", files.len()));
        } else {
            self.say(tr("Le presse-papiers de Windows est occupé"));
        }
    }

    pub fn paste_into(&mut self, dir: &Path) {
        let Some((files, cut)) = winclip::files() else {
            self.say(tr("Aucun fichier à coller"));
            return;
        };
        self.transfer(&files, dir, cut);
        // Comme dans l'Explorateur : un « couper » ne se colle qu'une fois.
        if cut && !vfs::is_virtual(dir) {
            winclip::clear();
        }
    }

    /// Les onglets, favoris et raccourcis suivent un élément renommé.
    pub fn path_renamed(&mut self, old: &Path, new: &Path) {
        let moved = |p: &Path| -> Option<PathBuf> {
            let rest = p.strip_prefix(old).ok()?;
            Some(new.components().chain(rest.components()).collect())
        };
        for pane in &mut self.panes {
            for tab in &mut pane.tabs {
                if let Some(p) = moved(&tab.path) {
                    tab.path = p;
                    tab.reload();
                }
            }
        }
        for f in &mut self.favorites {
            if let Some(p) = moved(f) {
                *f = p;
            }
        }
        self.tree.renamed(old, new);
        self.save_config();
    }

    pub fn refresh_all(&mut self) {
        // Les tailles déjà calculées restent : Windows signale ce qui change.
        self.folder_sizes.forget_unwatched();
        for pane in &mut self.panes {
            let tab = pane.tab_mut();
            if tab.is_virtual() {
                tab.reload();
                continue;
            }
            // Le dossier affiché a disparu : on remonte au premier parent existant.
            match tab.path.ancestors().find(|p| p.is_dir()).map(Path::to_path_buf) {
                Some(p) if p != tab.path => tab.navigate(p),
                _ => tab.reload(),
            }
        }
        self.tree.refresh();
        self.thumbs.clear();
        self.panels.forget();
        self.trash_full.1 = None;
    }

    pub fn goto_text(&mut self, side: usize, text: &str) {
        let text = text.trim().trim_matches('"');
        if text.is_empty() {
            return;
        }
        let lower = text.to_ascii_lowercase();
        if lower.starts_with("ftp://") || lower.starts_with("ftps://") || lower.starts_with("sftp://") {
            self.open_ftp(side, text);
            return;
        }
        let mut p = PathBuf::from(text);
        if p.is_relative() {
            p = self.panes[side].tab().path.join(p);
        } else if text.len() == 2 && text.ends_with(':') {
            p = PathBuf::from(format!("{text}\\"));
        }
        if p.is_dir() || vfs::in_archive(&p).is_some() {
            self.panes[side].tab_mut().navigate(p);
        } else {
            self.say(tf!("Dossier introuvable : {text}"));
        }
    }

    pub fn open(&mut self, side: usize, e: &Entry) {
        if self.panes[side].tab().in_trash() {
            self.say(tr("Restaurez d'abord cet élément (clic droit)"));
            return;
        }
        let archive = vfs::in_archive(&self.panes[side].tab().path);
        if e.is_dir {
            self.panes[side].tab_mut().navigate(e.path.clone());
            // Un serveur choisi dans la liste FTP/SFTP : ses identifiants sont demandés.
            if let Some((site, _)) = vfs::ftp_split(&e.path).filter(|_| vfs::is_ftp_root(&e.path)) {
                if crate::ftp::credentials(&site).is_none() {
                    self.ask_login(side, site);
                }
            }
            return;
        }
        let on_phone = crate::phone::is_phone(&e.path);
        // Un raccourci vers un dossier s'ouvre ici : Windows l'enverrait à l'Explorateur.
        if archive.is_none() && !on_phone && !vfs::is_ftp(&e.path) {
            if let Some(folder) = crate::recent::folder_behind(&e.path) {
                self.panes[side].tab_mut().navigate(folder);
                return;
            }
        }
        if archive.is_none() && !on_phone && !vfs::is_ftp(&e.path) && vfs::is_archive_name(&e.path) {
            match self.archive_open {
                ArchiveOpen::Browse => self.panes[side].tab_mut().navigate(e.path.clone()),
                ArchiveOpen::Default => {
                    if let Err(err) = fs::open_with_system(&e.path) {
                        self.say(err);
                    }
                }
                ArchiveOpen::Ask => {
                    self.dialog = Some(Dialog::OpenArchive { path: e.path.clone(), side, remember: false });
                }
            }
            return;
        }
        if archive.is_none() && !on_phone && !vfs::is_ftp(&e.path) {
            match fs::open_with_system(&e.path) {
                Ok(()) => {
                    crate::recent::record(&e.path);
                    // La liste des fichiers récents sera relue.
                    self.tree.forget_recent();
                }
                Err(err) => self.say(err),
            }
            return;
        }
        // Fichier d'une archive ou d'un serveur : copie temporaire puis ouverture.
        let dest = match crate::archive::temp_dir("ouvrir") {
            Ok(d) => d,
            Err(err) => return self.say(err.to_string()),
        };
        if on_phone {
            self.queue(Job::Phone(crate::phone::Op::CopyOut { items: vec![e.path.clone()], dest, open: true }));
        } else if let Some((archive, inner)) = vfs::inside_archive(&e.path) {
            self.queue(Job::Extract { archive, members: vec![inner], dest, open: true });
        } else if let Some((site, remote)) = vfs::ftp_split(&e.path) {
            self.queue(Job::Download { site, items: vec![(remote, false)], dest, open: true });
        }
    }

    /// Ouvre un serveur FTP dans un panneau, en demandant les identifiants au besoin.
    pub fn open_ftp(&mut self, side: usize, url: &str) {
        let url = match tree::ftp_url(url) {
            Ok(u) => u,
            Err(e) => return self.say(e),
        };
        let (scheme, rest) = url.split_once("://").unwrap_or(("ftp", url.as_str()));
        let (authority, remote) = rest.split_once('/').unwrap_or((rest, ""));
        let site = format!("{scheme}://{authority}");
        self.panes[side].tab_mut().navigate(vfs::ftp_path(&site, remote));
        if crate::ftp::credentials(&site).is_none() {
            self.ask_login(side, site);
        }
    }

    pub fn ask_login(&mut self, side: usize, site: String) {
        let user = crate::ftp::parse(&site).and_then(|p| p.3).unwrap_or_else(|| "anonymous".into());
        let password = String::new();
        self.dialog = Some(Dialog::FtpLogin { side, site, user, password });
    }

    pub fn toggle_dual(&mut self, side: usize) {
        if self.layout == Layout::Single {
            self.layout = Layout::Vertical;
        } else {
            // Le panneau restant devient le panneau de gauche.
            if side == 0 {
                self.panes.swap(0, 1);
            }
            self.active = 0;
            self.layout = Layout::Single;
        }
    }

    pub fn transfer(&mut self, files: &[PathBuf], dest: &Path, moving: bool) {
        if files.is_empty() {
            return;
        }
        if fs::is_trash(dest) {
            if moving && !files.iter().any(|f| vfs::is_virtual_item(f)) {
                self.dialog = Some(Dialog::ConfirmDelete { files: files.to_vec(), permanent: false });
            } else {
                self.say(tr("On ne peut pas copier dans la corbeille"));
            }
            return;
        }
        if let Some(name) = vfs::collection_name(dest).filter(|_| vfs::is_collection(dest)) {
            if moving || files.iter().any(|f| vfs::is_virtual_item(f)) {
                return self.say(tr("On ne peut qu'ajouter des fichiers du disque à une collection"));
            }
            let added = self.collection_add(&name, files);
            return self.say(tf!("{added} élément(s) ajouté(s) à la collection « {name} »"));
        }
        if vfs::is_listing(dest) {
            return self.say(tr("Ouvrez d'abord un disque ou un dossier, puis déposez-y les fichiers"));
        }
        let from_phone = crate::phone::is_phone(&files[0]);
        let to_phone = crate::phone::is_phone(dest);
        if from_phone || to_phone {
            if moving {
                return self.say(tr("Avec un téléphone, seule la copie est possible (supprimez ensuite l'original si besoin)"));
            }
            let op = if from_phone && !vfs::is_virtual(dest) {
                crate::phone::Op::CopyOut { items: files.to_vec(), dest: dest.to_path_buf(), open: false }
            } else if to_phone && !files.iter().any(|f| vfs::is_virtual_item(f) || fs::is_trash(f)) {
                crate::phone::Op::CopyIn { files: files.to_vec(), folder: dest.to_path_buf() }
            } else {
                return self.say(tr("Copiez d'abord sur le disque, puis de là vers la destination"));
            };
            return self.queue(Job::Phone(op));
        }
        if let Some((archive, folder)) = vfs::in_archive(dest) {
            if !crate::zipedit::editable(&archive) {
                return self.say(tr("Les archives 7z et RAR sont en lecture seule"));
            }
            if moving || files.iter().any(|f| vfs::is_virtual_item(f) || fs::is_trash(f)) {
                return self.say(tr("Dans une archive, on ne peut que copier des fichiers du disque"));
            }
            let change = crate::zipedit::Change::Add { files: files.to_vec(), folder };
            return self.queue(Job::ZipEdit { archive, change });
        }
        let from_archive = vfs::inside_archive(&files[0]);
        let from_ftp = vfs::ftp_split(&files[0]);
        let to_ftp = vfs::ftp_split(dest);
        if moving && from_archive.is_some() {
            return self.say(tr("Depuis une archive, seule la copie est possible"));
        }
        if let Some((archive, _)) = from_archive {
            if to_ftp.is_some() {
                return self.say(tr("Extrayez d'abord sur le disque"));
            }
            let members = files.iter().filter_map(|f| vfs::inside_archive(f).map(|a| a.1)).collect();
            self.queue(Job::Extract { archive, members, dest: dest.to_path_buf(), open: false });
        } else if let Some((site, _)) = from_ftp {
            if to_ftp.is_some() {
                return self.say(tr("Téléchargez d'abord sur le disque"));
            }
            let items = files
                .iter()
                .filter_map(|f| vfs::ftp_split(f).map(|(_, remote)| (remote, self.is_listed_dir(f))))
                .collect();
            let dest = dest.to_path_buf();
            self.queue(if moving { Job::FtpMove { site, items, dest } } else { Job::Download { site, items, dest, open: false } });
        } else if let Some((site, remote)) = to_ftp {
            let items = files.to_vec();
            self.queue(if moving { Job::FtpMoveUp { site, items, remote } } else { Job::Upload { site, items, remote } });
        } else {
            let items: Vec<Pair> = files
                .iter()
                .filter_map(|f| f.file_name().map(|n| Pair { from: f.clone(), to: dest.join(n) }))
                .filter(|p| !(moving && p.from == p.to))
                .collect();
            if !items.is_empty() {
                self.queue(Job::Transfer { items, moving, conflict: Conflict::Ask });
            }
        }
    }

    /// Ce chemin affiché dans un panneau est-il un dossier ?
    fn is_listed_dir(&self, path: &Path) -> bool {
        self.panes.iter().flat_map(|p| &p.tab().rows).any(|r| r.entry.path == path && r.entry.is_dir)
    }

    /// Glisser-déposer : déplace sur le même lecteur, copie sinon ; Maj force le déplacement.
    pub fn drop_files(&mut self, files: &[PathBuf], dest: &Path, shift: bool) {
        if files.iter().any(|f| f == dest || f.parent() == Some(dest)) {
            return;
        }
        if fs::is_trash(dest) {
            self.dialog = Some(Dialog::ConfirmDelete { files: files.to_vec(), permanent: false });
            return;
        }
        if vfs::is_collection(dest) {
            return self.transfer(files, dest, false);
        }
        let drive = |p: &Path| p.components().next().map(|c| c.as_os_str().to_ascii_lowercase());
        let simple = !vfs::is_virtual(dest) && !files.iter().any(|f| vfs::is_virtual_item(f));
        let moving = simple && (shift || files.iter().all(|f| drive(f) == drive(dest)));
        if !self.ask_drop {
            return self.transfer(files, dest, moving);
        }
        self.dialog = Some(Dialog::ConfirmDrop { files: files.to_vec(), dest: dest.to_path_buf(), moving });
    }

    fn selected_paths(&self, side: usize) -> Vec<PathBuf> {
        self.panes[side].tab().selection_roots().into_iter().map(|e| e.path).collect()
    }

    pub fn run(&mut self, cmd: Cmd, side: usize) {
        let other = 1 - side;
        let dir = self.panes[side].tab().path.clone();
        let selection = self.panes[side].tab().selection_roots();
        let files = self.selected_paths(side);
        let need = |app: &mut App| {
            if files.is_empty() {
                app.say(tr("Sélectionnez d'abord un ou plusieurs éléments"));
                false
            } else {
                true
            }
        };
        use Cmd::*;
        let harmless = matches!(
            cmd,
            Back | Forward | Up | Home | Refresh | NewTab | CloseTab | SelectAll | SelectNone | SelectInvert
                | SelectPattern | ToggleHidden | TogglePreview | SwapPanes | SameAsOther | AddFavorite | Help
                | ToggleMeta | PrintList | NewCollection | Admin | QuickFindRepeat | RestoreFilter | TaskManager | NewWindow
        );
        if cmd == Redo {
            return self.redo();
        }
        if self.panes[side].tab().in_trash() && !harmless && cmd != UndoLast {
            self.say(tr("Dans la corbeille, utilisez le clic droit (Restaurer, Supprimer, Propriétés…)"));
            return;
        }
        // Dans « Ce PC », on navigue seulement : rien ne doit pouvoir toucher un disque entier.
        if vfs::is_listing(&dir) && !harmless && cmd != UndoLast {
            self.say(tr("Ouvrez d'abord un disque ou un dossier"));
            return;
        }
        let archive = vfs::in_archive(&dir).is_some();
        let ftp = vfs::is_ftp(&dir);
        let copying = matches!(cmd, CopyToOther | CopyAs | ClipCopy | CopyNames | UndoLast);
        // Un ZIP se modifie : supprimer, renommer, nouveau dossier, coller.
        let zip_edit = vfs::in_archive(&dir).is_some_and(|a| crate::zipedit::editable(&a.0))
            && matches!(cmd, Delete | DeletePermanent | Rename | NewFolder | ClipPaste);
        if archive && !harmless && !copying && !zip_edit && !matches!(cmd, Unzip) {
            self.say(tr("Pas possible dans une archive (dans un ZIP : supprimer, renommer, créer un dossier ou coller)"));
            return;
        }
        if ftp && !harmless && !copying && !matches!(cmd, Delete | DeletePermanent | Rename | NewFolder | MoveToOther) {
            self.say(tr("Cette commande ne fonctionne pas sur un serveur FTP"));
            return;
        }
        let on_phone = crate::phone::is_phone(&dir);
        if on_phone && !harmless && !copying && !matches!(cmd, Delete | DeletePermanent | Rename | NewFolder | ClipPaste) {
            self.say(tr("Sur un téléphone : copier, coller, renommer, supprimer et créer un dossier"));
            return;
        }
        if vfs::is_collection(&dir) && matches!(cmd, NewFolder | NewFile | DatedFolder | ClipPaste | Find | Duplicates | Sync | ToggleFlat) {
            self.say(tr("Une collection regroupe des éléments de plusieurs dossiers : cette commande n'y est pas possible"));
            return;
        }
        match cmd {
            Cmd::Back => self.panes[side].tab_mut().go_back(),
            Cmd::Forward => self.panes[side].tab_mut().go_forward(),
            Cmd::Up => self.panes[side].tab_mut().go_up(),
            Cmd::Home => self.panes[side].tab_mut().navigate(fs::home_dir()),
            Cmd::Refresh => {
                self.folder_sizes.forget();
                self.tree.reload_system();
                self.refresh_all();
            }
            Cmd::NewTab => self.panes[side].new_tab(dir),
            Cmd::CloseTab => {
                let i = self.panes[side].active;
                self.panes[side].close_tab(i);
            }
            Cmd::CopyToOther | Cmd::MoveToOther => {
                if need(self) {
                    let moving = cmd == Cmd::MoveToOther;
                    let dest = self.panes[other].tab().path.clone();
                    if self.layout == Layout::Single {
                        self.dialog = Some(Dialog::CopyTo { files, dest: dest.display().to_string(), moving });
                    } else if dest == dir && moving {
                        self.say(tr("La destination est le même dossier"));
                    } else {
                        self.transfer(&files, &dest, moving);
                    }
                }
            }
            Cmd::CopyAs => {
                if need(self) {
                    let dest = self.panes[other].tab().path.display().to_string();
                    self.dialog = Some(Dialog::CopyTo { files, dest, moving: false });
                }
            }
            Cmd::ClipCopy | Cmd::ClipCut => {
                if need(self) {
                    self.set_clip(files, cmd == Cmd::ClipCut);
                }
            }
            Cmd::ClipPaste => self.paste_into(&dir),
            Cmd::CopyNames => {
                if need(self) {
                    self.tools.clipboard_text = Some(join_paths(&files));
                    self.say(tr("Chemins copiés dans le presse-papiers"));
                }
            }
            Cmd::Delete | Cmd::DeletePermanent => {
                if need(self) {
                    // Dans une collection, Suppr retire de la liste sans toucher aux fichiers.
                    if cmd == Cmd::Delete && vfs::is_collection(&dir) {
                        if let Some(name) = vfs::collection_name(&dir) {
                            self.collection_remove(&name, &files);
                        }
                        return;
                    }
                    if crate::phone::is_phone(&dir) {
                        self.dialog = Some(Dialog::ConfirmPhoneDelete { items: files });
                        return;
                    }
                    if let Some((archive, _)) = vfs::in_archive(&dir) {
                        let members = selection.iter().filter_map(|e| vfs::inside_archive(&e.path).map(|a| a.1)).collect();
                        self.dialog = Some(Dialog::ConfirmZipDelete { archive, members });
                        return;
                    }
                    if let Some((site, _)) = vfs::ftp_split(&dir) {
                        let items = selection
                            .iter()
                            .filter_map(|e| vfs::ftp_split(&e.path).map(|(_, r)| (r, e.is_dir && !e.is_link)))
                            .collect();
                        self.dialog = Some(Dialog::ConfirmRemoteDelete { site, items });
                        return;
                    }
                    self.dialog = Some(Dialog::ConfirmDelete { files, permanent: cmd == Cmd::DeletePermanent });
                }
            }
            Cmd::Rename => {
                let focus = self.panes[side].tab().focus.clone();
                if selection.len() > 1 {
                    self.run(Cmd::AdvancedRename, side);
                } else if let Some(e) = selection.first().cloned().or_else(|| {
                    let rows = &self.panes[side].tab().rows;
                    focus.and_then(|p| rows.iter().find(|r| r.entry.path == p).map(|r| r.entry.clone()))
                }) {
                    self.dialog = Some(Dialog::Rename { name: e.name.clone(), entry: e });
                } else {
                    self.say(tr("Sélectionnez d'abord un élément"));
                }
            }
            Cmd::AdvancedRename => {
                if need(self) {
                    self.dialog = Some(Dialog::AdvancedRename { files: selection, spec: Default::default() });
                }
            }
            Cmd::UndoLast => match self.undo.last() {
                Some(last) => self.dialog = Some(Dialog::ConfirmUndo { what: last.describe() }),
                None => self.say(tr("Rien à annuler")),
            },
            Cmd::NewFolder => self.dialog = Some(Dialog::NewItem { dir, name: String::new(), folder: true }),
            Cmd::NewFile => self.dialog = Some(Dialog::NewItem { dir, name: tr("Nouveau fichier.txt").into(), folder: false }),
            Cmd::DatedFolder => {
                let path = dir.join(crate::rules::dated_folder_name());
                match std::fs::create_dir(&path) {
                    Ok(()) => self.remember(Undo::Created(vec![path])),
                    Err(e) => self.say(e.to_string()),
                }
                self.refresh_all();
            }
            Cmd::Zip => {
                if need(self) {
                    let base = if files.len() == 1 {
                        crate::rules::split_ext(&selection[0].name).0.to_string()
                    } else {
                        self.panes[side].tab().title().replace(':', "")
                    };
                    let target = if self.layout == Layout::Single { dir } else { self.panes[other].tab().path.clone() };
                    self.dialog = Some(Dialog::Archive { files, dir: target, name: format!("{base}.zip") });
                }
            }
            Cmd::Unzip => {
                let other_dir = self.panes[other].tab().path.clone();
                let target = if self.layout == Layout::Single || vfs::is_virtual(&other_dir) { None } else { Some(other_dir) };
                if let Some((archive, _)) = vfs::in_archive(&dir) {
                    // Dans l'archive : la sélection, sinon tout.
                    let parent = archive.parent().map(Path::to_path_buf).unwrap_or_default();
                    let dest = target.unwrap_or(parent);
                    let members: Vec<String> = selection.iter().filter_map(|e| vfs::in_archive(&e.path).map(|a| a.1)).collect();
                    let stem = archive.file_stem().map(|s| s.to_os_string()).unwrap_or_default();
                    let dest = if members.is_empty() { dest.join(stem) } else { dest };
                    self.queue(Job::Extract { archive, members, dest, open: false });
                } else {
                    let found: Vec<&Entry> = selection.iter().filter(|e| !e.is_dir && vfs::is_archive_name(&e.path)).collect();
                    if found.is_empty() {
                        self.say(tr("Sélectionnez une archive ZIP, 7z ou RAR"));
                    }
                    for z in found {
                        let dest = target.clone().unwrap_or_else(|| dir.clone()).join(crate::rules::split_ext(&z.name).0);
                        self.queue(Job::Extract { archive: z.path.clone(), members: Vec::new(), dest, open: false });
                    }
                }
            }
            Cmd::Properties => {
                let list = if selection.is_empty() { Entry::stat(&dir).into_iter().collect() } else { selection };
                self.tools.properties(list.clone());
                self.dialog = Some(Dialog::Properties { entries: list });
            }
            Cmd::FolderSizes => {
                let tab = self.panes[side].tab_mut();
                let picked: Vec<PathBuf> = tab.selection().into_iter().filter(|e| e.is_dir).map(|e| e.path).collect();
                let dirs = if picked.is_empty() {
                    tab.rows.iter().filter(|r| r.entry.is_dir && !r.entry.is_link).map(|r| r.entry.path.clone()).collect()
                } else {
                    picked
                };
                self.tools.folder_sizes(dirs);
                self.say(tr("Calcul des tailles de dossiers…"));
            }
            Cmd::SelectAll => self.panes[side].tab_mut().select_where(|_| true),
            Cmd::SelectNone => self.panes[side].tab_mut().selected.clear(),
            Cmd::SelectInvert => self.panes[side].tab_mut().invert(),
            Cmd::SelectPattern => self.dialog = Some(Dialog::SelectPattern { pattern: "*".into(), filter: false }),
            Cmd::SelectSimilar => {
                let exts: HashSet<String> = selection.iter().filter(|e| !e.is_dir).map(Entry::extension).collect();
                if exts.is_empty() {
                    self.say(tr("Sélectionnez d'abord un fichier"));
                } else {
                    self.panes[side].tab_mut().select_where(|e| !e.is_dir && exts.contains(&e.extension()));
                }
            }
            Cmd::SelectInOther | Cmd::SelectNotInOther => {
                let names: HashSet<String> =
                    self.panes[other].tab().rows.iter().map(|r| r.entry.name.to_lowercase()).collect();
                let wanted = cmd == Cmd::SelectInOther;
                self.panes[side].tab_mut().select_where(|e| names.contains(&e.name.to_lowercase()) == wanted);
            }
            Cmd::SelectEmptyFolders => {
                self.panes[side]
                    .tab_mut()
                    .select_where(|e| e.is_dir && !e.is_link && std::fs::read_dir(&e.path).is_ok_and(|mut d| d.next().is_none()));
            }
            Cmd::ToggleHidden => {
                self.options.show_hidden = !self.options.show_hidden;
                self.resort();
                self.tree.refresh();
            }
            Cmd::ToggleFlat => {
                let tab = self.panes[side].tab_mut();
                tab.flat = !tab.flat;
                tab.selected.clear();
                tab.reload();
            }
            Cmd::TogglePreview => self.show_preview = !self.show_preview,
            Cmd::SwapPanes => {
                self.panes.swap(0, 1);
                self.resort();
            }
            Cmd::SameAsOther => self.panes[other].tab_mut().navigate(dir),
            Cmd::Find => self.tools.open_find(dir, self.search.clone()),
            Cmd::Duplicates => {
                let second = (self.layout != Layout::Single).then(|| self.panes[other].tab().path.clone());
                self.tools.open_dupes(dir, second);
            }
            Cmd::Sync => {
                let to = self.panes[other].tab().path.clone();
                self.tools.open_sync(dir, to);
            }
            Cmd::Slideshow => {
                let tab = self.panes[side].tab();
                let mut images: Vec<PathBuf> =
                    tab.selection().iter().filter(|e| e.is_image()).map(|e| e.path.clone()).collect();
                if images.len() < 2 {
                    let start = images.first().cloned();
                    images = tab.rows.iter().filter(|r| r.entry.is_image()).map(|r| r.entry.path.clone()).collect();
                    if let Some(i) = start.and_then(|s| images.iter().position(|p| *p == s)) {
                        images.rotate_left(i);
                    }
                }
                if images.is_empty() {
                    self.say(tr("Aucune image dans ce dossier"));
                } else {
                    self.tools.open_slideshow(images);
                }
            }
            Cmd::AddFavorite => self.add_favorite(&dir),
            Cmd::Help => self.dialog = Some(Dialog::Help),
            Cmd::QuickFindRepeat => {
                let wanted = self.last_quickfind.clone();
                if wanted.is_empty() {
                    self.say(tr("Tapez d'abord le début d'un nom pour le chercher"));
                } else if !self.panes[side].tab_mut().jump_next(&wanted) {
                    self.say(tf!("Aucun autre nom ne commence par « {wanted} »"));
                }
            }
            Cmd::RestoreFilter => {
                if self.prev_filter.is_empty() {
                    self.say(tr("Aucun filtre à remettre"));
                } else {
                    let f = self.prev_filter.clone();
                    let tab = self.panes[side].tab_mut();
                    tab.filter = f;
                    tab.dirty = true;
                }
            }
            Cmd::TaskManager => self.dialog = Some(Dialog::Tasks),
            Cmd::Redo => self.redo(),
            Cmd::Share => {
                if need(self) {
                    if files.iter().any(|f| !f.is_file()) {
                        self.say(tr("Windows ne partage que des fichiers du disque (pas les dossiers)"));
                    } else if let Err(e) = crate::share::share(self.hwnd, &files) {
                        self.say(e);
                    }
                }
            }
            Cmd::NewWindow => {
                let dir = self.panes[side].tab().path.clone();
                let dir = if dir.is_dir() { dir } else { fs::root_dir() };
                match std::env::current_exe().and_then(|exe| std::process::Command::new(exe).arg(dir).spawn()) {
                    Ok(_) => {}
                    Err(e) => self.say(tf!("Impossible d'ouvrir une nouvelle fenêtre : {e}")),
                }
            }
            Cmd::ToggleMeta => self.show_meta = !self.show_meta,
            Cmd::DeleteFile => {
                if need(self) {
                    self.dialog = Some(Dialog::ConfirmDelete { files, permanent: false });
                }
            }
            Cmd::SecureDelete => {
                if need(self) {
                    self.dialog = Some(Dialog::Extra(Extra::shred(files)));
                }
            }
            Cmd::Hashes => {
                let list: Vec<PathBuf> = selection.iter().filter(|e| !e.is_dir).map(|e| e.path.clone()).collect();
                if list.is_empty() {
                    self.say(tr("Sélectionnez un ou plusieurs fichiers"));
                } else {
                    self.tools.hashes = Some(crate::hashwin::HashWindow::new(list));
                }
            }
            Cmd::ConvertImages => {
                let images: Vec<PathBuf> = selection.iter().filter(|e| e.is_image()).map(|e| e.path.clone()).collect();
                if images.is_empty() {
                    self.say(tr("Sélectionnez une ou plusieurs images"));
                } else {
                    self.dialog = Some(Dialog::Extra(Extra::convert(images)));
                }
            }
            Cmd::PrintList => {
                let tab = self.panes[side].tab();
                let all: Vec<Entry> = tab.rows.iter().map(|r| r.entry.clone()).collect();
                self.dialog = Some(Dialog::Extra(Extra::export(vfs::display(&tab.path), all, tab.selection())));
            }
            Cmd::EditNote => {
                if need(self) {
                    self.dialog = Some(Dialog::Extra(Extra::note(files)));
                }
            }
            Cmd::EditMetadata => {
                // Les champs se modifient directement dans le volet des métadonnées.
                self.show_meta = true;
                self.say(tr("Modifiez les champs dans le volet des métadonnées, puis cliquez sur Enregistrer"));
            }
            Cmd::NewCollection => self.ask_new_collection(files),
            Cmd::Admin => {
                if self.elevated {
                    self.say(tr("Cette fenêtre est déjà lancée en administrateur"));
                } else {
                    let (left, right) = (self.panes[0].tab().path.clone(), self.panes[1].tab().path.clone());
                    let real = |p: PathBuf| if p.is_dir() { p } else { fs::root_dir() };
                    match crate::admin::relaunch(&real(left), &real(right)) {
                        Ok(()) => self.quit = true,
                        Err(e) => self.say(e),
                    }
                }
            }
        }
    }

    fn resort(&mut self) {
        for pane in &mut self.panes {
            for tab in &mut pane.tabs {
                tab.dirty = true;
            }
        }
    }

    fn menu_item(&mut self, ui: &mut Ui, label: &str, shortcut: &str, cmd: Cmd, side: usize) {
        // Le raccourci affiché est celui que l'utilisateur a choisi.
        let shown = match self.keymap.binding_for(cmd) {
            Some((_, Some(b))) => b.shown(),
            Some((_, None)) => String::new(),
            None => shortcut.to_string(),
        };
        if ui.add(egui::Button::new(label).shortcut_text(shown)).clicked() {
            self.run(cmd, side);
            ui.close_menu();
        }
    }

    pub fn item_menu(&mut self, ui: &mut Ui, side: usize, e: &Entry) {
        ui.set_min_width(250.0);
        if ui.button(tr("Ouvrir")).clicked() {
            self.open(side, e);
            ui.close_menu();
        }
        if e.is_dir {
            if ui.button(tr("Ouvrir dans un nouvel onglet")).clicked() {
                self.panes[side].new_tab(e.path.clone());
                ui.close_menu();
            }
            if ui.button(tr("Ajouter aux favoris")).clicked() {
                self.add_favorite(&e.path);
                ui.close_menu();
            }
            if ui.button(tr("Ajouter à l'arborescence")).clicked() {
                self.tree.pin(&e.path);
                self.save_config();
                ui.close_menu();
            }
        }
        if !e.is_dir && vfs::is_archive_name(&e.path) && !vfs::is_virtual_item(&e.path) {
            if ui.button(tr("Ouvrir avec le programme par défaut")).clicked() {
                if let Err(err) = fs::open_with_system(&e.path) {
                    self.say(err);
                }
                ui.close_menu();
            }
        }
        ui.separator();
        self.menu_item(ui, tr("Copier vers l'autre panneau"), tr("Ctrl+Maj+C"), Cmd::CopyToOther, side);
        self.menu_item(ui, tr("Déplacer vers l'autre panneau"), tr("Ctrl+Maj+M"), Cmd::MoveToOther, side);
        self.menu_item(ui, tr("Copier vers…"), "", Cmd::CopyAs, side);
        self.menu_item(ui, tr("Copier"), tr("Ctrl+C"), Cmd::ClipCopy, side);
        self.menu_item(ui, tr("Couper"), tr("Ctrl+X"), Cmd::ClipCut, side);
        self.menu_item(ui, tr("Copier le chemin"), "", Cmd::CopyNames, side);
        ui.separator();
        self.menu_item(ui, tr("Renommer…"), "F2", Cmd::Rename, side);
        self.menu_item(ui, tr("Renommage avancé…"), tr("Ctrl+F2"), Cmd::AdvancedRename, side);
        self.menu_item(ui, tr("Supprimer (corbeille)"), tr("Suppr"), Cmd::Delete, side);
        self.menu_item(ui, tr("Supprimer définitivement"), tr("Maj+Suppr"), Cmd::DeletePermanent, side);
        ui.separator();
        self.menu_item(ui, tr("Archiver en ZIP…"), "", Cmd::Zip, side);
        if (!e.is_dir && vfs::is_archive_name(&e.path)) || vfs::inside_archive(&e.path).is_some() {
            self.menu_item(ui, tr("Extraire l'archive"), "", Cmd::Unzip, side);
        }
        self.menu_item(ui, tr("Calculer la taille des dossiers"), tr("Ctrl+G"), Cmd::FolderSizes, side);
        self.menu_item(ui, tr("Empreintes de fichiers…"), "", Cmd::Hashes, side);
        if e.is_image() {
            self.menu_item(ui, tr("Convertir les images…"), "", Cmd::ConvertImages, side);
        }
        self.menu_item(ui, tr("Modifier les métadonnées…"), "", Cmd::EditMetadata, side);
        self.menu_item(ui, tr("Suppression sécurisée…"), "", Cmd::SecureDelete, side);
        ui.separator();
        self.label_and_collection_menu(ui, side);
        self.menu_item(ui, tr("Propriétés"), tr("Alt+Entrée"), Cmd::Properties, side);
        if cfg!(windows) && !vfs::is_virtual_item(&e.path) {
            ui.separator();
            if ui.button(tr("Menu Windows…")).clicked() {
                self.windows_menu(ui.ctx(), side);
                ui.close_menu();
            }
        }
    }

    /// Étiquette, note et collections, pour la sélection du panneau.
    fn label_and_collection_menu(&mut self, ui: &mut Ui, side: usize) {
        let files = self.selected_paths(side);
        if files.is_empty() || files.iter().any(|f| vfs::is_virtual_item(f)) {
            return;
        }
        ui.menu_button(tr("Étiquette"), |ui| {
            if ui.button(tr("Aucune")).clicked() {
                self.set_label_color(&files, None);
                ui.close_menu();
            }
            for (i, (name, r, g, b)) in store::COLORS.iter().enumerate() {
                let text = egui::RichText::new(tr(name)).color(Color32::from_rgb(*r, *g, *b));
                if ui.button(text).clicked() {
                    self.set_label_color(&files, Some(i as u8));
                    ui.close_menu();
                }
            }
        });
        self.menu_item(ui, tr("Note…"), "", Cmd::EditNote, side);
        ui.menu_button(tr("Ajouter à une collection"), |ui| {
            // La liste est copiée d'abord : le verrou doit être relâché avant d'ajouter.
            let names = store::collections().names();
            for name in names {
                if ui.button(&name).clicked() {
                    let added = self.collection_add(&name, &files);
                    self.say(tf!("{added} élément(s) ajouté(s) à « {name} »"));
                    ui.close_menu();
                }
            }
            if ui.button(tr("Nouvelle collection…")).clicked() {
                self.ask_new_collection(files.clone());
                ui.close_menu();
            }
        });
        if let Some(name) = vfs::collection_name(&self.panes[side].tab().path).filter(|_| vfs::is_collection(&self.panes[side].tab().path)) {
            if ui.button(tr("Retirer de la collection")).clicked() {
                self.collection_remove(&name, &files);
                ui.close_menu();
            }
            if ui.button(tr("Supprimer le fichier (corbeille)")).clicked() {
                self.run(Cmd::DeleteFile, side);
                ui.close_menu();
            }
        }
        ui.separator();
    }

    pub fn background_menu(&mut self, ui: &mut Ui, side: usize) {
        ui.set_min_width(230.0);
        self.menu_item(ui, tr("Coller"), tr("Ctrl+V"), Cmd::ClipPaste, side);
        self.menu_item(ui, tr("Nouveau dossier…"), "F7", Cmd::NewFolder, side);
        self.menu_item(ui, tr("Nouveau fichier…"), "", Cmd::NewFile, side);
        self.menu_item(ui, tr("Actualiser"), "F5", Cmd::Refresh, side);
        self.menu_item(ui, tr("Propriétés du dossier"), "", Cmd::Properties, side);
        ui.separator();
        if ui.button(tr("Ajouter ce dossier à l'arborescence")).clicked() {
            let path = self.panes[side].tab().path.clone();
            self.tree.pin(&path);
            self.save_config();
            ui.close_menu();
        }
    }

    fn menu_bar(&mut self, ui: &mut Ui) {
        let side = self.active;
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            // Menus sans cadre, comme une barre de menus ordinaire.
            ui.visuals_mut().widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
            top_menu(ui, tr("Fichier"), |ui| {
                ui.set_min_width(240.0);
                self.menu_item(ui, tr("Nouvel onglet"), tr("Ctrl+T"), Cmd::NewTab, side);
                self.menu_item(ui, tr("Fermer l'onglet"), tr("Ctrl+W"), Cmd::CloseTab, side);
                ui.separator();
                self.menu_item(ui, tr("Nouveau dossier…"), "F7", Cmd::NewFolder, side);
                self.menu_item(ui, tr("Dossier daté"), "", Cmd::DatedFolder, side);
                self.menu_item(ui, tr("Nouveau fichier…"), "", Cmd::NewFile, side);
                ui.separator();
                self.menu_item(ui, tr("Propriétés"), tr("Alt+Entrée"), Cmd::Properties, side);
                if ui.button(tr("Quitter")).clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            top_menu(ui, tr("Édition"), |ui| {
                ui.set_min_width(300.0);
                self.menu_item(ui, tr("Copier"), tr("Ctrl+C"), Cmd::ClipCopy, side);
                self.menu_item(ui, tr("Couper"), tr("Ctrl+X"), Cmd::ClipCut, side);
                self.menu_item(ui, tr("Coller"), tr("Ctrl+V"), Cmd::ClipPaste, side);
                self.menu_item(ui, tr("Annuler la dernière opération"), tr("Ctrl+Z"), Cmd::UndoLast, side);
                self.menu_item(ui, tr("Rétablir"), tr("Ctrl+Y"), Cmd::Redo, side);
                ui.separator();
                self.menu_item(ui, tr("Étiquette et note…"), "", Cmd::EditNote, side);
                self.menu_item(ui, tr("Modifier les métadonnées…"), "", Cmd::EditMetadata, side);
                self.menu_item(ui, tr("Suppression sécurisée…"), "", Cmd::SecureDelete, side);
                ui.separator();
                self.menu_item(ui, tr("Tout sélectionner"), tr("Ctrl+A"), Cmd::SelectAll, side);
                self.menu_item(ui, tr("Tout désélectionner"), "", Cmd::SelectNone, side);
                self.menu_item(ui, tr("Inverser la sélection"), tr("Ctrl+I"), Cmd::SelectInvert, side);
                self.menu_item(ui, tr("Sélectionner ou filtrer par motif…"), tr("Ctrl+S"), Cmd::SelectPattern, side);
                self.menu_item(ui, tr("Sélectionner le même type"), "", Cmd::SelectSimilar, side);
                self.menu_item(ui, tr("Sélectionner : présents en face"), "", Cmd::SelectInOther, side);
                self.menu_item(ui, tr("Sélectionner : absents en face"), "", Cmd::SelectNotInOther, side);
                self.menu_item(ui, tr("Sélectionner les dossiers vides"), "", Cmd::SelectEmptyFolders, side);
            });
            top_menu(ui, tr("Outils"), |ui| {
                ui.set_min_width(260.0);
                if ui.button(tr("Scripts et extensions…")).clicked() {
                    self.scripts = crate::scripts::list();
                    self.dialog = Some(Dialog::Extra(Extra::Scripts));
                    ui.close_menu();
                }
                ui.separator();
                self.menu_item(ui, tr("Rechercher…"), tr("Ctrl+F"), Cmd::Find, side);
                self.menu_item(ui, tr("Trouver les doublons…"), "", Cmd::Duplicates, side);
                self.menu_item(ui, tr("Synchroniser les dossiers…"), "", Cmd::Sync, side);
                let mut comparing = self.compare.is_some();
                if ui.checkbox(&mut comparing, tr("Comparer les deux panneaux (couleurs)")).changed() {
                    self.toggle_compare();
                    ui.close_menu();
                }
                ui.separator();
                self.menu_item(ui, tr("Renommage avancé…"), tr("Ctrl+F2"), Cmd::AdvancedRename, side);
                self.menu_item(ui, tr("Archiver en ZIP…"), "", Cmd::Zip, side);
                self.menu_item(ui, tr("Extraire l'archive"), "", Cmd::Unzip, side);
                self.menu_item(ui, tr("Calculer la taille des dossiers"), tr("Ctrl+G"), Cmd::FolderSizes, side);
                self.menu_item(ui, tr("Diaporama"), "", Cmd::Slideshow, side);
                ui.separator();
                self.menu_item(ui, tr("Empreintes de fichiers…"), "", Cmd::Hashes, side);
                self.menu_item(ui, tr("Convertir les images…"), "", Cmd::ConvertImages, side);
                self.menu_item(ui, tr("Imprimer ou enregistrer la liste…"), "", Cmd::PrintList, side);
                ui.separator();
                self.menu_item(ui, tr("Nouvelle collection…"), "", Cmd::NewCollection, side);
                if !self.elevated {
                    self.menu_item(ui, tr("Relancer en administrateur"), "", Cmd::Admin, side);
                }
            });
            top_menu(ui, tr("Paramètres"), |ui| {
                ui.set_min_width(280.0);
                let mut hidden = self.options.show_hidden;
                if ui.checkbox(&mut hidden, tr("Afficher les éléments cachés")).changed() {
                    self.run(Cmd::ToggleHidden, side);
                }
                if ui.checkbox(&mut self.options.numeric, tr("Tri numérique (2 avant 10)")).changed() {
                    self.resort();
                }
                if ui.button(tr("Applications d'ouverture (images, vidéos, sons)…")).clicked() {
                    self.dialog = Some(Dialog::Extra(Extra::openers()));
                    ui.close_menu();
                }
                if ui.button(tr("Mes boutons…")).clicked() {
                    self.dialog = Some(Dialog::Extra(Extra::Buttons(Default::default())));
                    ui.close_menu();
                }
                if ui.button(tr("Couleurs automatiques…")).clicked() {
                    self.dialog = Some(Dialog::Extra(Extra::Colors(Default::default())));
                    ui.close_menu();
                }
                if ui
                    .checkbox(&mut self.git_badges, tr("Pastilles Git dans les projets"))
                    .on_hover_text(tr("Orange : modifié, vert : nouveau. Git lit les réglages du projet : activez-le seulement si vous faites confiance aux projets que vous ouvrez."))
                    .changed()
                {
                    self.save_config();
                }
                let mut sizes = self.show_folder_sizes;
                if ui.checkbox(&mut sizes, tr("Toujours afficher la taille des dossiers")).changed() {
                    self.toggle_folder_sizes();
                }
                if ui.checkbox(&mut self.remember_views, tr("Retenir l'affichage et le tri de chaque dossier")).changed() {
                    self.save_config();
                }
                if ui.add_enabled(!self.folder_views.map.is_empty() || !self.folder_views.sorts.is_empty(), egui::Button::new(tr("Oublier les affichages retenus"))).clicked() {
                    self.folder_views.map.clear();
                    self.folder_views.sorts.clear();
                    self.save_config();
                    self.say(tr("Affichages retenus effacés"));
                    ui.close_menu();
                }
                let mut manager = crate::defaultmgr::is_default();
                if ui
                    .checkbox(&mut manager, tr("Utiliser comme explorateur de fichiers par défaut"))
                    .on_hover_text(tr("Un double-clic sur un dossier, un lecteur ou la Corbeille l'ouvre ici, et « Vider la Corbeille » passe par l'application (réglage de votre compte, retirable en décochant)"))
                    .changed()
                {
                    match crate::defaultmgr::set_default(manager) {
                        Ok(()) => self.say(if manager { tr("Les dossiers s'ouvrent maintenant dans cette application") } else { tr("Les dossiers s'ouvrent de nouveau dans l'Explorateur") }),
                        Err(e) => self.say(e),
                    }
                }
                let mut menu = crate::winmenu::is_on();
                if ui
                    .checkbox(&mut menu, tr("Ajouter OpenPane au clic droit de Windows"))
                    .on_hover_text(tr("Sur les fichiers, les dossiers, les disques et le Bureau. Sous Windows 11 : dans « Afficher plus d'options »."))
                    .changed()
                {
                    match crate::winmenu::set(menu) {
                        Ok(()) => self.say(if menu { tr("OpenPane est dans le clic droit de Windows") } else { tr("OpenPane n'est plus dans le clic droit de Windows") }),
                        Err(e) => self.say(e),
                    }
                }
                for (order, label) in [
                    (FolderOrder::First, tr("Dossiers en premier")),
                    (FolderOrder::Mixed, tr("Dossiers et fichiers mélangés")),
                    (FolderOrder::Last, tr("Fichiers en premier")),
                ] {
                    if ui.radio_value(&mut self.options.order, order, label).changed() {
                        self.resort();
                    }
                }
                ui.separator();
                ui.checkbox(&mut self.show_tree, tr("Arborescence"));
                ui.menu_button(tr("Personnaliser l'arborescence"), |ui| tree::options_menu(self, ui));
                ui.checkbox(&mut self.show_preview, tr("Volet d'aperçu"));
                ui.checkbox(&mut self.show_meta, tr("Volet des métadonnées"));
                if ui.checkbox(&mut self.ask_drop, tr("Confirmer les glisser-déposer")).changed() {
                    self.save_config();
                }
                ui.menu_button(tr("Ouverture des archives"), |ui| {
                    for (choice, label) in [
                        (ArchiveOpen::Ask, tr("Me demander à chaque fois")),
                        (ArchiveOpen::Browse, tr("Toujours dans cette application")),
                        (ArchiveOpen::Default, tr("Toujours avec l'app par défaut")),
                    ] {
                        if ui.radio_value(&mut self.archive_open, choice, label).changed() {
                            self.save_config();
                        }
                    }
                });
                ui.separator();
                if crate::i18n::menu(ui) {
                    self.save_config();
                    // Les listes déjà prêtes sont refaites dans la nouvelle langue.
                    self.refresh_all();
                    self.tree.reload_system();
                    // Le clic droit de Windows passe dans la même langue.
                    if crate::winmenu::is_on() {
                        if let Err(e) = crate::winmenu::set(true) {
                            self.say(e);
                        }
                    }
                }
                ui.separator();
                ui.label(tf!("Version {}", crate::update::VERSION));
                if ui.button(tr("Rechercher une mise à jour")).clicked() {
                    self.updates.check(ui.ctx(), true);
                    ui.close_menu();
                }
                if ui.checkbox(&mut self.check_updates, tr("Chercher les mises à jour au démarrage")).changed() {
                    self.save_config();
                }
                ui.separator();
                ui.label(tr("Thème"));
                for (choice, label) in [
                    (egui::ThemePreference::System, tr("Celui de Windows")),
                    (egui::ThemePreference::Light, tr("Clair")),
                    (egui::ThemePreference::Dark, tr("Sombre")),
                ] {
                    if ui.radio_value(&mut self.theme, choice, label).changed() {
                        self.save_config();
                    }
                }
                ui.separator();
                ui.menu_button(tr("Colonnes"), |ui| {
                    ui.set_min_width(220.0);
                    for (col, _, title) in crate::pane::Column::ALL.iter().filter(|c| c.0 != crate::pane::Column::Name) {
                        let mut on = self.columns.is_shown(*col);
                        if ui.checkbox(&mut on, tr(title)).changed() {
                            self.columns.toggle(*col);
                            self.save_config();
                        }
                    }
                    ui.separator();
                    if ui.button(tr("Rétablir les colonnes")).clicked() {
                        self.columns.reset();
                        self.save_config();
                        ui.close_menu();
                    }
                });
                ui.menu_button(tr("Dispositions"), |ui| {
                    ui.set_min_width(260.0);
                    if ui.button(tr("Enregistrer la disposition actuelle…")).clicked() {
                        self.dialog = Some(Dialog::Extra(Extra::name(Purpose::SaveLayout)));
                        ui.close_menu();
                    }
                    let names = self.layouts.names();
                    if !names.is_empty() {
                        ui.separator();
                    }
                    for name in &names {
                        if ui.button(name).clicked() {
                            self.load_layout(name);
                            ui.close_menu();
                        }
                    }
                    if !names.is_empty() {
                        ui.separator();
                        if ui.button(tr("Gérer…")).clicked() {
                            self.dialog = Some(Dialog::Extra(Extra::manage(Manage::Layouts)));
                            ui.close_menu();
                        }
                    }
                });
                ui.menu_button(tr("Groupes d'onglets"), |ui| {
                    ui.set_min_width(260.0);
                    if ui.button(tr("Enregistrer les onglets du panneau actif…")).clicked() {
                        self.dialog = Some(Dialog::Extra(Extra::name(Purpose::SaveGroup)));
                        ui.close_menu();
                    }
                    let names = self.groups.names();
                    if !names.is_empty() {
                        ui.separator();
                    }
                    for name in &names {
                        ui.menu_button(name, |ui| {
                            if ui.button(tr("Remplacer les onglets")).clicked() {
                                self.load_group(name, true);
                                ui.close_menu();
                            }
                            if ui.button(tr("Ajouter aux onglets")).clicked() {
                                self.load_group(name, false);
                                ui.close_menu();
                            }
                        });
                    }
                    if !names.is_empty() {
                        ui.separator();
                        if ui.button(tr("Gérer…")).clicked() {
                            self.dialog = Some(Dialog::Extra(Extra::manage(Manage::Groups)));
                            ui.close_menu();
                        }
                    }
                });
                if ui.button(tr("Collections de fichiers…")).clicked() {
                    self.dialog = Some(Dialog::Extra(Extra::manage(Manage::Collections)));
                    ui.close_menu();
                }
                ui.separator();
                if ui.button(tr("Personnaliser la barre d'outils…")).clicked() {
                    self.dialog = Some(Dialog::Extra(Extra::toolbar(&self.toolbar)));
                    ui.close_menu();
                }
                if ui.button(tr("Raccourcis clavier…")).clicked() {
                    self.dialog = Some(Dialog::Extra(Extra::shortcuts(&self.keymap)));
                    ui.close_menu();
                }
                ui.separator();
                self.menu_item(ui, tr("Échanger les panneaux"), tr("Ctrl+U"), Cmd::SwapPanes, side);
                self.menu_item(ui, tr("Même dossier dans l'autre panneau"), "", Cmd::SameAsOther, side);
            });

            // Côté droit : recherche, présentation des panneaux, affichage.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let hint = tf!("Rechercher dans {}", vfs::display(&self.panes[side].tab().path));
                let field = ui.add_sized(
                    vec2(272.0, 22.0),
                    egui::TextEdit::singleline(&mut self.search).hint_text(egui::RichText::new(hint).italics().color(crate::theme::dim())),
                );
                if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !self.search.is_empty() {
                    self.run(Cmd::Find, side);
                    self.tools.start_find(ui.ctx());
                }
                ui.add_space(6.0);
                if theme::icon_button(ui, Icon::Meta, true, self.show_meta, tr("Volet des métadonnées (F9)")).clicked() {
                    self.show_meta = !self.show_meta;
                }
                if theme::icon_button(ui, Icon::Preview, true, self.show_preview, tr("Volet d'aperçu (F8)")).clicked() {
                    self.show_preview = !self.show_preview;
                }
                if theme::icon_button(ui, Icon::Tree, true, self.show_tree, tr("Arborescence")).clicked() {
                    self.show_tree = !self.show_tree;
                }
                for (layout, kind, tip) in [
                    (Layout::Vertical, Icon::SplitV, tr("Deux panneaux côte à côte")),
                    (Layout::Horizontal, Icon::SplitH, tr("Deux panneaux l'un sur l'autre")),
                    (Layout::Single, Icon::Single, tr("Un seul panneau")),
                ] {
                    if theme::icon_button(ui, kind, true, self.layout == layout, tip).clicked() {
                        if layout == Layout::Single && self.layout != Layout::Single {
                            self.toggle_dual(1 - self.active);
                        } else {
                            self.layout = layout;
                        }
                    }
                }
                ui.label(tr("Liste"));
                ui.separator();
                let flat = self.panes[self.active].tab().flat;
                if theme::icon_button(ui, Icon::Flat, true, flat, tr("Vue à plat (fichiers de tous les sous-dossiers)")).clicked() {
                    self.run(Cmd::ToggleFlat, self.active);
                }
                ui.label(tr("Dossiers"));
                ui.separator();
                let view = self.panes[self.active].tab().view;
                for (mode, kind, tip) in [
                    (ViewMode::Thumbs, Icon::Thumbs, tr("Vignettes")),
                    (ViewMode::List, Icon::List, tr("Liste")),
                    (ViewMode::Details, Icon::Details, tr("Détails")),
                ] {
                    if theme::icon_button(ui, kind, true, view == mode, tip).clicked() {
                        self.panes[self.active].tab_mut().view = mode;
                    }
                }
                ui.label(tr("Affichage"));
            });
        });
    }

    /// Bouton de menu : icône, titre et petit triangle.
    fn drop_button(ui: &mut Ui, kind: Icon, label: &str, add: impl FnOnce(&mut Ui)) {
        let text = if label.is_empty() { "     ".to_string() } else { format!("      {label}      ") };
        let out = egui::menu::menu_custom_button(ui, egui::Button::new(text).frame(false), add);
        let r = out.response.rect;
        if label.is_empty() {
            theme::icon(ui.painter(), Rect::from_center_size(r.center(), vec2(16.0, 16.0)), kind, theme::text_color());
        } else {
            theme::icon(ui.painter(), Rect::from_min_size(pos2(r.left() + 6.0, r.center().y - 8.0), vec2(16.0, 16.0)), kind, theme::tool_color(kind, true));
            theme::triangle_down(ui.painter(), pos2(r.right() - 12.0, r.center().y), theme::dim());
        }
    }

    /// « − 100 % + » : zoom de l'affichage du panneau actif ; un clic sur le nombre remet 100 %.
    fn zoom_buttons(&mut self, ui: &mut Ui, side: usize) {
        let i = match self.panes[side].tab().view {
            ViewMode::Details => 0,
            ViewMode::List => 1,
            ViewMode::Thumbs => 2,
        };
        let percent = format!("{:.0} %", self.zoom[i] * 100.0);
        // La partie droite de la barre se remplit de droite à gauche.
        let reversed = ui.layout().main_dir() == egui::Direction::RightToLeft;
        let mut parts = [0, 1, 2];
        if reversed {
            parts.reverse();
        }
        for part in parts {
            match part {
                0 => {
                    if ui.add(egui::Button::new(" − ").frame(false)).on_hover_text(tr("Zoom arrière (Ctrl+-)")).clicked() {
                        self.zoom_view(side, -0.1, false);
                    }
                }
                1 => {
                    let button = egui::Button::new(&percent).frame(false).min_size(vec2(44.0, 0.0));
                    if ui.add(button).on_hover_text(tr("Zoom de l'affichage : cliquer pour revenir à 100 % (Ctrl+0)")).clicked() {
                        self.zoom_view(side, 0.0, true);
                    }
                }
                _ => {
                    if ui.add(egui::Button::new(" + ").frame(false)).on_hover_text(tr("Zoom avant (Ctrl+=)")).clicked() {
                        self.zoom_view(side, 0.1, false);
                    }
                }
            }
        }
    }

    fn sort_menu(&mut self, ui: &mut Ui, side: usize) {
        ui.set_min_width(200.0);
        let (sort, reverse) = {
            let t = self.panes[side].tab();
            (t.sort, t.reverse)
        };
        for col in [Column::Name, Column::Modified, Column::Type, Column::Size, Column::Created, Column::Extension, Column::Label] {
            if ui.radio(sort == col, col.title()).clicked() {
                let t = self.panes[side].tab_mut();
                t.sort = col;
                t.dirty = true;
                ui.close_menu();
            }
        }
        ui.separator();
        for (descending, label) in [(false, tr("Croissant")), (true, tr("Décroissant"))] {
            if ui.radio(reverse == descending, label).clicked() {
                let t = self.panes[side].tab_mut();
                t.reverse = descending;
                t.dirty = true;
                ui.close_menu();
            }
        }
    }

    fn view_menu(&mut self, ui: &mut Ui, side: usize) {
        ui.set_min_width(230.0);
        let view = self.panes[side].tab().view;
        for (mode, label) in [(ViewMode::Details, tr("Détails")), (ViewMode::List, tr("Liste")), (ViewMode::Thumbs, tr("Vignettes"))] {
            if ui.radio(view == mode, label).clicked() {
                self.panes[side].tab_mut().view = mode;
                ui.close_menu();
            }
        }
        ui.menu_button(tr("Grouper par"), |ui| {
            let current = self.panes[side].tab().group;
            for (choice, label) in crate::grouping::CHOICES {
                let label = tr(label);
                if ui.radio(current == choice, label).clicked() {
                    self.set_group(side, choice);
                    ui.close_menu();
                }
            }
        });
        ui.separator();
        let zi = match view {
            ViewMode::Details => 0,
            ViewMode::List => 1,
            ViewMode::Thumbs => 2,
        };
        let (lo, hi) = if zi == 2 { (0.5, 3.0) } else { (0.7, 2.5) };
        let mut zoom = self.zoom[zi];
        if ui.add(egui::Slider::new(&mut zoom, lo..=hi).text("Zoom").custom_formatter(|v, _| format!("{:.0} %", v * 100.0))).changed() {
            self.zoom[zi] = (zoom * 10.0).round() / 10.0;
            self.save_config();
        }
        ui.separator();
        ui.checkbox(&mut self.show_tree, tr("Arborescence"));
        ui.checkbox(&mut self.show_preview, tr("Volet d'aperçu"));
        ui.checkbox(&mut self.show_meta, tr("Volet des métadonnées"));
        let mut hidden = self.options.show_hidden;
        if ui.checkbox(&mut hidden, tr("Éléments cachés")).changed() {
            self.run(Cmd::ToggleHidden, side);
        }
        let mut sizes = self.show_folder_sizes;
        if ui.checkbox(&mut sizes, tr("Taille des dossiers")).changed() {
            self.toggle_folder_sizes();
        }
        let mut flat = self.panes[side].tab().flat;
        if ui.checkbox(&mut flat, tr("Vue à plat")).changed() {
            self.run(Cmd::ToggleFlat, side);
        }
        ui.menu_button(tr("Colonnes"), |ui| {
            for (col, _, title) in Column::ALL.iter().filter(|c| c.0 != Column::Name) {
                let mut on = self.columns.is_shown(*col);
                if ui.checkbox(&mut on, tr(title)).changed() {
                    self.columns.toggle(*col);
                    self.save_config();
                }
            }
        });
    }

    /// Menu « ••• » : toutes les autres commandes.
    fn more_menu(&mut self, ui: &mut Ui, side: usize) {
        ui.set_min_width(300.0);
        for (cmd, label) in [
            (Cmd::CopyToOther, tr("Copier vers l'autre panneau")),
            (Cmd::MoveToOther, tr("Déplacer vers l'autre panneau")),
            (Cmd::CopyAs, tr("Copier vers…")),
            (Cmd::AdvancedRename, tr("Renommage avancé…")),
            (Cmd::UndoLast, tr("Annuler la dernière opération")),
        ] {
            self.menu_item(ui, label, "", cmd, side);
        }
        ui.separator();
        for (cmd, label) in [
            (Cmd::Zip, tr("Archiver en ZIP…")),
            (Cmd::Unzip, tr("Extraire l'archive")),
            (Cmd::ConvertImages, tr("Convertir les images…")),
            (Cmd::Hashes, tr("Empreintes de fichiers…")),
            (Cmd::EditNote, tr("Étiquette et note…")),
            (Cmd::EditMetadata, tr("Modifier les métadonnées")),
            (Cmd::SecureDelete, tr("Suppression sécurisée…")),
            (Cmd::DeletePermanent, tr("Supprimer définitivement")),
        ] {
            self.menu_item(ui, label, "", cmd, side);
        }
        ui.separator();
        for (cmd, label) in [
            (Cmd::Find, tr("Rechercher…")),
            (Cmd::Duplicates, tr("Trouver les doublons…")),
            (Cmd::Sync, tr("Synchroniser les dossiers…")),
            (Cmd::Slideshow, tr("Diaporama")),
            (Cmd::PrintList, tr("Imprimer ou enregistrer la liste…")),
            (Cmd::FolderSizes, tr("Taille des dossiers")),
            (Cmd::Properties, tr("Propriétés")),
        ] {
            self.menu_item(ui, label, "", cmd, side);
        }
        ui.separator();
        self.menu_item(ui, tr("Nouvel onglet"), "", Cmd::NewTab, side);
        self.menu_item(ui, tr("Nouvelle collection…"), "", Cmd::NewCollection, side);
        if !self.elevated {
            self.menu_item(ui, tr("Relancer en administrateur"), "", Cmd::Admin, side);
        }
        ui.separator();
        if ui.button(tr("Personnaliser la barre d'outils…")).clicked() {
            self.dialog = Some(Dialog::Extra(Extra::toolbar(&self.toolbar)));
            ui.close_menu();
        }
        if ui.button(tr("Raccourcis clavier…")).clicked() {
            self.dialog = Some(Dialog::Extra(Extra::shortcuts(&self.keymap)));
            ui.close_menu();
        }
        self.menu_item(ui, tr("Aide"), "", Cmd::Help, side);
    }

    fn toolbar_items(&mut self, ui: &mut Ui, ids: &[String], side: usize, any: bool) {
        let mut separator = false;
        let mut shown = false;
        for id in ids {
            if id == "|" {
                separator = shown;
                continue;
            }
            if !commands::is_tool_id(id) || id == "spacer" {
                continue;
            }
            if std::mem::take(&mut separator) {
                ui.separator();
            }
            shown = true;
            match id.as_str() {
                "menu_new" => Self::drop_button(ui, Icon::Plus, tr("Nouveau"), |ui| {
                    ui.set_min_width(220.0);
                    for (cmd, label) in [
                        (Cmd::NewFolder, tr("Dossier")),
                        (Cmd::NewFile, tr("Fichier")),
                        (Cmd::DatedFolder, tr("Dossier daté")),
                        (Cmd::NewCollection, tr("Collection de fichiers")),
                    ] {
                        self.menu_item(ui, label, "", cmd, side);
                    }
                }),
                "menu_sort" => Self::drop_button(ui, Icon::Sort, tr("Trier"), |ui| self.sort_menu(ui, side)),
                "menu_view" => Self::drop_button(ui, Icon::Details, tr("Afficher"), |ui| self.view_menu(ui, side)),
                "menu_more" => Self::drop_button(ui, Icon::More, "", |ui| self.more_menu(ui, side)),
                "zoom" => self.zoom_buttons(ui, side),
                "details" => {
                    if theme::tool_button_state(ui, Icon::Preview, tr("Détails"), true, self.show_meta).clicked() {
                        self.show_meta = !self.show_meta;
                    }
                }
                _ => {
                    let Some(info) = commands::info_by_id(id) else { continue };
                    let enabled = !info.needs_selection || any;
                    if commands::ICON_ONLY.contains(&info.id) {
                        if theme::icon_button(ui, info.icon, enabled, false, tr(info.label)).clicked() {
                            self.run(info.cmd, side);
                        }
                        continue;
                    }
                    if theme::tool_button(ui, info.icon, tr(info.short), enabled).clicked() {
                        self.run(info.cmd, side);
                    }
                    let extra = commands::extras(id);
                    if !extra.is_empty() {
                        let button = egui::Button::new("   ").frame(false);
                        let out = egui::menu::menu_custom_button(ui, button, |ui| {
                            ui.set_min_width(250.0);
                            for e in extra {
                                if let Some(e) = commands::info_by_id(e) {
                                    self.menu_item(ui, tr(e.label), "", e.cmd, side);
                                }
                            }
                        });
                        theme::triangle_down(ui.painter(), out.response.rect.center(), theme::dim());
                    }
                }
            }
        }
    }

    fn tool_bar(&mut self, ui: &mut Ui) {
        let side = self.active;
        let any = !self.panes[side].tab().selected.is_empty();
        let bar = ui.interact(ui.max_rect(), egui::Id::new("toolbar-background"), Sense::click());
        bar.context_menu(|ui| {
            if ui.button(tr("Personnaliser la barre d'outils…")).clicked() {
                self.dialog = Some(Dialog::Extra(Extra::toolbar(&self.toolbar)));
                ui.close_menu();
            }
        });
        let ids = self.toolbar.clone();
        // Ce qui suit « espace » est rangé à droite.
        let (left, right) = match ids.iter().position(|i| i == "spacer") {
            Some(i) => (ids[..i].to_vec(), ids[i + 1..].iter().rev().cloned().collect::<Vec<_>>()),
            None => (ids.clone(), Vec::new()),
        };
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.visuals_mut().widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
            self.toolbar_items(ui, &left, side, any);
            // Les boutons sur mesure, à la suite.
            if !self.buttons.is_empty() {
                ui.separator();
                for (i, name) in self.buttons.iter().map(|b| b.name.clone()).collect::<Vec<_>>().into_iter().enumerate() {
                    if theme::tool_button(ui, Icon::Play, &name, true).clicked() {
                        crate::custom::run(self, i, side);
                    }
                }
            }
            // Les scripts qui ont demandé un bouton (« # barre: oui »).
            let pinned: Vec<(String, PathBuf)> =
                self.scripts.iter().filter(|s| s.toolbar).map(|s| (s.name.clone(), s.path.clone())).collect();
            if !pinned.is_empty() {
                ui.separator();
                for (name, path) in pinned {
                    if theme::tool_button(ui, Icon::Play, &name, true).clicked() {
                        self.script_wanted = Some(path);
                    }
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                self.toolbar_items(ui, &right, side, any);
            });
        });
    }

    fn favorites_bar(&mut self, ui: &mut Ui) {
        let bar = ui.max_rect();
        let back = ui.interact(bar, egui::Id::new("favbar"), Sense::hover());
        if let Some(files) = back.dnd_release_payload::<Vec<PathBuf>>() {
            for f in files.iter().filter(|f| f.is_dir()) {
                self.add_favorite(f);
            }
        }
        let mut remove = None;
        ui.horizontal_centered(|ui| {
            if self.favorites.is_empty() {
                ui.label(tr("Barre de Favoris."));
                ui.label(egui::RichText::new(tr("Déposer des dossiers ici pour les ajouter aux Favoris.")).italics());
            }
            for (i, f) in self.favorites.clone().iter().enumerate() {
                let label = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| f.display().to_string());
                let kind = if f.is_file() { Icon::File } else { Icon::Folder };
                let resp = theme::tool_button(ui, kind, &label, true).on_hover_text(f.display().to_string());
                if crate::known::is_special(f) {
                    // Recouvre l'icône ordinaire par celle de Windows.
                    let r = resp.rect;
                    let ir = Rect::from_min_size(pos2(r.left() + 6.0, r.center().y - 9.0), vec2(18.0, 18.0));
                    let back = if resp.hovered() { theme::hover() } else { theme::chrome() };
                    ui.painter().rect_filled(ir, 0.0, back);
                    crate::known::draw(ui.painter(), ir, f, false);
                }
                if resp.clicked() {
                    if f.is_file() {
                        self.reveal(f);
                    } else {
                        self.panes[self.active].tab_mut().navigate(f.clone());
                    }
                }
                resp.context_menu(|ui| {
                    if ui.button(tr("Retirer des favoris")).clicked() {
                        remove = Some(i);
                        ui.close_menu();
                    }
                });
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.menu_button(tr("Accès rapide"), |ui| {
                    ui.set_min_width(220.0);
                    let home = fs::home_dir();
                    let mut places: Vec<(String, PathBuf)> = vec![
                        (tr("Accueil").into(), home.clone()),
                        (tr("Bureau").into(), home.join("Desktop")),
                        (tr("Documents").into(), home.join("Documents")),
                        (tr("Téléchargements").into(), home.join("Downloads")),
                    ];
                    places.extend(self.tree.drives.iter().map(|d| (d.label.clone(), d.path.clone())));
                    let recent: Vec<PathBuf> = self.panes[self.active].tab().history().take(10).cloned().collect();
                    for (label, path) in places {
                        if ui.button(label).clicked() {
                            self.panes[self.active].tab_mut().navigate(path);
                            ui.close_menu();
                        }
                    }
                    if !recent.is_empty() {
                        ui.separator();
                        for path in recent {
                            if ui.button(path.display().to_string()).clicked() {
                                self.panes[self.active].tab_mut().navigate(path);
                                ui.close_menu();
                            }
                        }
                    }
                });
                if theme::tool_button(ui, Icon::Star, tr("Ajouter aux Favoris"), true).clicked() {
                    self.run(Cmd::AddFavorite, self.active);
                }
            });
        });
        if let Some(path) = remove.and_then(|i| self.favorites.get(i).cloned()) {
            self.remove_favorite(&path);
        }
    }

    /// Vignette d'une image : préparée en arrière-plan, jamais sur le fil de la fenêtre.
    /// Rend `None` tant qu'elle n'est pas prête (l'icône reste affichée).
    pub fn thumbnail(&mut self, ctx: &egui::Context, e: &Entry) -> Option<egui::TextureHandle> {
        // Les vignettes terminées deviennent des textures.
        while let Ok((key, image)) = self.thumb_done.try_recv() {
            self.thumbs_pending.remove(&key);
            let texture = image.map(|c| ctx.load_texture(format!("{}@{}", key.0.display(), key.1), c, egui::TextureOptions::LINEAR));
            if self.thumbs.len() > 600 {
                self.thumbs.clear();
            }
            self.thumbs.insert(key, texture);
        }
        // La taille des vignettes suit le zoom : une autre taille, une autre vignette.
        let z = self.zoom[2];
        let key = (e.path.clone(), (z * 100.0).round() as u32);
        if let Some(t) = self.thumbs.get(&key) {
            return t.clone();
        }
        if self.thumbs_pending.insert(key.clone()) {
            let scale = ctx.pixels_per_point();
            let job = ThumbJob { key, w: (88.0 * z * scale) as u32, h: (82.0 * z * scale) as u32, ctx: ctx.clone() };
            let _ = self.thumb_jobs.send(job);
        }
        None
    }

    /// Case « Taille des dossiers » : avant de l'activer, on prévient de ce que ça coûte.
    pub fn toggle_folder_sizes(&mut self) {
        if !self.show_folder_sizes {
            self.dialog = Some(Dialog::ConfirmFolderSizes);
            return;
        }
        self.show_folder_sizes = false;
        self.folder_sizes.want(Vec::new(), &egui::Context::default());
        for pane in &mut self.panes {
            for tab in &mut pane.tabs {
                tab.folder_sizes.clear();
                tab.dirty = true;
            }
        }
        self.save_config();
    }

    /// Demande la taille des dossiers à l'écran et reporte celles qui sont prêtes.
    fn follow_folder_sizes(&mut self, ctx: &egui::Context) {
        if !self.show_folder_sizes {
            return;
        }
        let mut missing = Vec::new();
        let visible = if self.layout == Layout::Single { 1 } else { 2 };
        for pane in self.panes.iter_mut().take(visible) {
            let tab = pane.tab_mut();
            if tab.is_virtual() {
                continue;
            }
            let mut found = Vec::new();
            for row in tab.rows.iter().filter(|r| r.entry.is_dir && !r.entry.is_link) {
                let path = &row.entry.path;
                match self.folder_sizes.get(path) {
                    Some(size) => {
                        if tab.folder_sizes.get(path) != Some(&size) {
                            found.push((path.clone(), size));
                        }
                        missing.push(path.clone());
                    }
                    None => missing.push(path.clone()),
                }
            }
            if !found.is_empty() {
                tab.folder_sizes.extend(found);
                // Le tri par taille se met à jour.
                tab.dirty |= tab.sort == Column::Size;
            }
        }
        self.folder_sizes.want(missing, ctx);
    }

    /// Groupe la liste du panneau (la vue passe en Détails, la seule qui montre les groupes).
    pub fn set_group(&mut self, side: usize, group: Option<crate::grouping::GroupBy>) {
        let tab = self.panes[side].tab_mut();
        tab.group = group;
        if group.is_some() {
            tab.view = ViewMode::Details;
        }
        tab.dirty = true;
    }

    /// Refait ce qui vient d'être annulé (Ctrl+Y).
    pub fn redo(&mut self) {
        let Some((done, since)) = self.redo.pop() else { return self.say(tr("Rien à rétablir")) };
        // Ajouté directement à la file : `queue` effacerait ce qu'il reste à rétablir.
        match done {
            Undo::Rename(pairs) => match crate::dialogs::rename_batch(&pairs) {
                Ok(()) => {
                    for (old, new) in &pairs {
                        self.path_renamed(old, new);
                        self.labels_renamed(old, new);
                    }
                    self.remember(Undo::Rename(pairs));
                    self.refresh_all();
                    self.say(tr("Renommage rétabli"));
                }
                Err(e) => self.say(e),
            },
            Undo::Move { moved, .. } => {
                let items = moved.into_iter().map(|(from, to)| Pair { from, to }).collect();
                self.waiting.push_back(Job::Transfer { items, moving: true, conflict: Conflict::Ask });
            }
            // La copie annulée est dans la corbeille : on l'en ressort.
            Undo::Created(items) => {
                self.waiting.push_back(Job::Undo(Undo::Trashed { items: items.clone(), since }));
                self.remember(Undo::Created(items));
            }
            Undo::Trashed { items, .. } => {
                self.waiting.push_back(Job::Delete { items, permanent: false });
            }
        }
    }

    /// Active ou arrête la comparaison (il faut les deux panneaux).
    pub fn toggle_compare(&mut self) {
        if self.compare.take().is_some() {
            return;
        }
        if self.layout == Layout::Single {
            self.toggle_dual(0);
        }
        self.compare = Some(Default::default());
        self.refresh_comparison();
    }

    fn refresh_comparison(&mut self) {
        let side = |i: usize| crate::compare::names(self.panes[i].tab().rows.iter().filter(|r| r.depth == 0).map(|r| &r.entry));
        // Chaque panneau est comparé aux noms de l'autre.
        self.compare = Some([side(1), side(0)]);
    }

    /// Reprend l'affichage retenu du dossier ouvert, et retient les changements.
    fn follow_folder_views(&mut self) {
        if !self.remember_views {
            return;
        }
        let mut changed = false;
        for pane in &mut self.panes {
            let tab = pane.tab_mut();
            if !vfs::is_ftp(&tab.path) {
                changed |= self.folder_views.follow(tab);
                changed |= self.folder_views.follow_sort(tab);
            }
        }
        if changed {
            self.save_config();
        }
    }

    pub fn set_zoom_text(&mut self, text: &str) {
        let parts: Vec<f32> = text.split(',').filter_map(|p| p.parse().ok()).collect();
        if parts.len() == 3 {
            self.zoom = [parts[0].clamp(0.5, 3.0), parts[1].clamp(0.5, 3.0), parts[2].clamp(0.5, 3.0)];
        }
    }

    /// Ctrl + molette sur une liste : zoom de l'affichage.
    fn wheel_zoom(&mut self, ctx: &egui::Context) {
        let (ctrl, scroll, pos) = ctx.input(|i| (i.modifiers.command, i.raw_scroll_delta.y + i.smooth_scroll_delta.y, i.pointer.latest_pos()));
        if !ctrl || scroll == 0.0 || self.dialog.is_some() {
            return;
        }
        let Some(pos) = pos else { return };
        // Le dessin du dossier d'un panneau couvre toute sa liste : on y retrouve quel panneau.
        let side = (0..2).find(|s| {
            let folder = &self.panes[*s].tab().path;
            self.drop_zones.iter().any(|(r, d)| d == folder && r.contains(pos) && r.width() > 150.0)
        });
        if let Some(side) = side {
            self.zoom_view(side, if scroll > 0.0 { 0.1 } else { -0.1 }, false);
        }
    }

    /// Change le zoom de l'affichage du panneau : `delta` en pas de 10 %, ou remise à 100 % si `reset`.
    pub fn zoom_view(&mut self, side: usize, delta: f32, reset: bool) {
        let i = match self.panes[side].tab().view {
            ViewMode::Details => 0,
            ViewMode::List => 1,
            ViewMode::Thumbs => 2,
        };
        let (lo, hi) = if i == 2 { (0.5, 3.0) } else { (0.7, 2.5) };
        self.zoom[i] = if reset { 1.0 } else { ((self.zoom[i] + delta) * 10.0).round() / 10.0 }.clamp(lo, hi);
        self.save_config();
    }

    /// La corbeille contient-elle quelque chose ? Vérifié toutes les 2 secondes.
    pub fn trash_full(&mut self) -> bool {
        if self.trash_full.1.is_none_or(|t| t.elapsed().as_secs() >= 2) {
            let full = trash::os_limited::is_empty().is_ok_and(|empty| !empty);
            self.trash_full = (full, Some(Instant::now()));
        }
        self.trash_full.0
    }

    /// Sélectionne un fichier du panneau actif.
    pub fn select(&mut self, file: &Path) {
        let options = self.options;
        let tab = self.panes[self.active].tab_mut();
        tab.rebuild(options);
        tab.selected.insert(file.to_path_buf());
        tab.focus = Some(file.to_path_buf());
        tab.scroll_to_focus = true;
    }

    pub fn set_theme(&mut self, choice: egui::ThemePreference) {
        self.theme = choice;
    }

    /// Applique le thème choisi et suit celui de Windows.
    fn follow_theme(&mut self, ctx: &egui::Context) {
        if self.applied_theme != Some(self.theme) {
            self.applied_theme = Some(self.theme);
            ctx.set_theme(self.theme);
            // La barre de titre suit aussi.
            ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(match self.theme {
                egui::ThemePreference::Light => egui::SystemTheme::Light,
                egui::ThemePreference::Dark => egui::SystemTheme::Dark,
                egui::ThemePreference::System => egui::SystemTheme::SystemDefault,
            }));
        }
        let light = ctx.theme() == egui::Theme::Light;
        theme::set_light(light);
        if self.light_fonts != Some(light) {
            self.light_fonts = Some(light);
            theme::set_fonts(ctx, light);
        }
    }

    /// Aperçu et métadonnées à droite ; les métadonnées passent dessous s'il y a les deux.
    fn side_panels(&mut self, ctx: &egui::Context) {
        if !self.show_preview && !self.show_meta {
            return;
        }
        egui::SidePanel::right("preview").default_width(320.0).width_range(120.0..=700.0).show(ctx, |ui| {
            if self.show_preview && self.show_meta {
                let half = ui.available_height() / 2.0;
                egui::TopBottomPanel::bottom("meta-below")
                    .resizable(true)
                    .default_height(half)
                    .height_range(50.0..=(ui.available_height() - 60.0).max(51.0))
                    .show_inside(ui, |ui| crate::preview::metadata(self, ui));
                egui::CentralPanel::default().show_inside(ui, |ui| crate::preview::preview(self, ui));
            } else if self.show_preview {
                crate::preview::preview(self, ui);
            } else {
                crate::preview::metadata(self, ui);
            }
        });
    }

    fn keyboard(&mut self, ctx: &egui::Context) {
        if self.dialog.is_some() || self.tools.open() || self.asking() || crate::slowrename::editing(self) || ctx.wants_keyboard_input() {
            return;
        }
        let side = self.active;
        let events = ctx.input(|i| i.events.clone());
        let page = 20;
        // Boutons « précédent » / « suivant » de la souris.
        let (back, forward) = ctx.input(|i| (i.pointer.button_pressed(egui::PointerButton::Extra1), i.pointer.button_pressed(egui::PointerButton::Extra2)));
        if back {
            self.run(Cmd::Back, side);
        }
        if forward {
            self.run(Cmd::Forward, side);
        }
        let columns = match self.panes[side].tab().view {
            ViewMode::Details => 1,
            _ => self.grid_columns[side] as isize,
        };
        for event in events {
            match event {
                // egui transforme Ctrl+C, avec ou sans Maj, en « Copy ».
                egui::Event::Copy => {
                    let shift = ctx.input(|i| i.modifiers.shift);
                    self.run(if shift { Cmd::CopyToOther } else { Cmd::ClipCopy }, side)
                }
                egui::Event::Cut => self.run(Cmd::ClipCut, side),
                egui::Event::Paste(_) => {
                    self.pasted = true;
                    self.run(Cmd::ClipPaste, side)
                }
                // Sans texte dans le presse-papiers (fichiers copiés ailleurs), egui
                // n'envoie pas « Paste » : on colle alors au relâchement de V.
                egui::Event::Key { key: Key::V, pressed: false, modifiers, .. } => {
                    if modifiers.command && !std::mem::take(&mut self.pasted) {
                        self.run(Cmd::ClipPaste, side);
                    }
                    self.pasted = false;
                }
                egui::Event::Text(t) => {
                    if t.trim().is_empty() {
                        continue;
                    }
                    let tab = self.panes[side].tab_mut();
                    // « * » ouvre le filtre rapide ; sinon on saute au nom tapé.
                    if !tab.filter.is_empty() || t.starts_with('*') {
                        tab.filter.push_str(&t);
                        tab.dirty = true;
                    } else {
                        if self.typed.1.elapsed().as_millis() > 1000 {
                            self.typed.0.clear();
                        }
                        self.typed.0.push_str(&t);
                        self.typed.1 = Instant::now();
                        tab.jump_to(&self.typed.0);
                        self.last_quickfind = self.typed.0.clone();
                    }
                }
                egui::Event::Key { key, pressed: true, modifiers: m, .. } => {
                    if let Some(cmd) = self.keymap.lookup(key, m) {
                        self.run(cmd, side);
                        continue;
                    }
                    // Raccourcis de la liste de l'original (fichier .ohk fourni).
                    if self.extra_key(ctx, key, m, side) {
                        continue;
                    }
                    match key {
                        Key::ArrowDown => self.panes[side].tab_mut().move_focus(columns, m.shift),
                        Key::ArrowUp => self.panes[side].tab_mut().move_focus(-columns, m.shift),
                        Key::ArrowLeft if columns > 1 => self.panes[side].tab_mut().move_focus(-1, m.shift),
                        Key::ArrowRight if columns > 1 => self.panes[side].tab_mut().move_focus(1, m.shift),
                        Key::ArrowLeft | Key::ArrowRight => {
                            let tab = self.panes[side].tab_mut();
                            if let Some(p) = tab.focus.clone().filter(|p| p.is_dir()) {
                                if tab.is_expanded(&p) != (key == Key::ArrowRight) {
                                    tab.toggle_expand(&p);
                                }
                            }
                        }
                        Key::PageDown => self.panes[side].tab_mut().move_focus(page, m.shift),
                        Key::PageUp => self.panes[side].tab_mut().move_focus(-page, m.shift),
                        Key::Home => self.panes[side].tab_mut().move_focus(isize::MIN / 2, m.shift),
                        Key::End => self.panes[side].tab_mut().move_focus(isize::MAX / 2, m.shift),
                        Key::Enter => {
                            let tab = self.panes[side].tab();
                            let found = tab.focus_index().map(|i| tab.rows[i].entry.clone());
                            if let Some(e) = found {
                                self.open(side, &e);
                            }
                        }
                        Key::Backspace => {
                            let tab = self.panes[side].tab_mut();
                            if tab.filter.pop().is_some() {
                                tab.dirty = true;
                            } else {
                                self.run(Cmd::Up, side);
                            }
                        }
                        Key::Escape => {
                            let tab = self.panes[side].tab_mut();
                            if tab.filter.is_empty() {
                                tab.selected.clear();
                            } else {
                                let old = std::mem::take(&mut tab.filter);
                                tab.dirty = true;
                                self.prev_filter = old;
                            }
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }

    /// Raccourcis repris de la liste complète de l'original : onglets, chemin, zoom, colonnes,
    /// dossiers ouverts, actualisation des vignettes. Rend vrai si la touche a servi.
    fn extra_key(&mut self, _ctx: &egui::Context, key: Key, m: egui::Modifiers, side: usize) -> bool {
        let ctrl = m.command && !m.alt;
        match key {
            // Onglet précédent / suivant (Maj : dans l'autre panneau).
            Key::PageUp | Key::PageDown if ctrl => {
                let target = if m.shift { 1 - side.min(1) } else { side };
                let pane = &mut self.panes[target];
                let n = pane.tabs.len();
                pane.active = if key == Key::PageUp { (pane.active + n - 1) % n } else { (pane.active + 1) % n };
                true
            }
            Key::Enter if m.shift && !ctrl => {
                self.panes[side].path_edit = Some(vfs::display(&self.panes[side].tab().path));
                true
            }
            Key::F5 if m.shift || ctrl => {
                self.panels.forget();
                self.refresh_all();
                self.say(tr("Vignettes actualisées"));
                true
            }
            // Zoom de l'affichage en cours (Détails, Liste ou Vignettes).
            Key::Num0 if ctrl => {
                self.zoom_view(side, 0.0, true);
                true
            }
            Key::Equals if ctrl => {
                self.zoom_view(side, 0.1, false);
                true
            }
            Key::Minus if ctrl => {
                self.zoom_view(side, -0.1, false);
                true
            }
            // Taille automatique des colonnes.
            Key::Plus if ctrl => {
                self.columns.name_width = None;
                let shown = self.columns.others();
                for c in shown {
                    self.columns.set_width(c, c.default_width());
                }
                self.save_config();
                true
            }
            Key::ArrowUp | Key::ArrowDown if m.alt && !ctrl => {
                let open = key == Key::ArrowDown;
                let tab = self.panes[side].tab_mut();
                if let Some(p) = tab.focus.clone().filter(|p| p.is_dir()) {
                    if tab.is_expanded(&p) != open {
                        tab.toggle_expand(&p);
                    }
                }
                true
            }
            _ => false,
        }
    }

    /// Lancée seulement pour enregistrer une image de la fenêtre.
    pub fn is_capture(&self) -> bool {
        self.shot.is_some()
    }

    fn screenshot(&mut self, ctx: &egui::Context) {
        let Some(path) = self.shot.clone() else { return };
        self.frames += 1;
        let image = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(img) = image {
            let [w, h] = img.size;
            let bytes: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
            if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
                let _ = std::fs::create_dir_all(dir);
            }
            let saved = image::save_buffer(&path, &bytes, w as u32, h as u32, image::ExtendedColorType::Rgba8);
            if let Err(e) = saved {
                eprintln!("capture impossible : {e}");
                std::process::exit(1);
            }
            std::process::exit(0);
        }
        if self.frames == 120 || (self.frames > 120 && self.frames % 60 == 0) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
        if self.frames > 2000 {
            std::process::exit(2);
        }
        ctx.request_repaint();
    }

    fn central(&mut self, ui: &mut Ui) {
        let full = ui.max_rect();
        match self.layout {
            Layout::Single => {
                self.active = 0;
                crate::list::draw_pane(self, ui, full, 0);
            }
            Layout::Vertical => {
                let w = ((full.width() - 3.0) * self.split_within(full.width())).floor();
                let left = Rect::from_min_size(full.min, vec2(w, full.height()));
                let right = Rect::from_min_max(pos2(left.right() + 3.0, full.top()), full.max);
                crate::list::draw_pane(self, ui, left, 0);
                if self.layout == Layout::Vertical {
                    crate::list::draw_pane(self, ui, right, 1);
                    // Les deux barres d'état n'en forment qu'une : on efface l'écart et les bords entre elles.
                    let (x0, x1) = (left.right() - 1.0, right.left() + 1.0);
                    let top = full.bottom() - 22.0;
                    let p = ui.painter();
                    p.rect_filled(Rect::from_min_max(pos2(x0, top + 1.0), pos2(x1, full.bottom() - 1.0)), 0.0, theme::chrome());
                    p.hline(x0..=x1, top, Stroke::new(1.0_f32, theme::border()));
                    self.splitter(ui, full, left.right() + 1.5, true);
                }
            }
            Layout::Horizontal => {
                let h = ((full.height() - 3.0) * self.split_within(full.height())).floor();
                let top = Rect::from_min_size(full.min, vec2(full.width(), h));
                let bottom = Rect::from_min_max(pos2(full.left(), top.bottom() + 3.0), full.max);
                crate::list::draw_pane(self, ui, top, 0);
                if self.layout == Layout::Horizontal {
                    crate::list::draw_pane(self, ui, bottom, 1);
                    self.splitter(ui, full, top.bottom() + 1.5, false);
                }
            }
        }
    }

    /// Part du premier panneau, sans qu'aucun des deux ne devienne trop petit.
    fn split_within(&self, length: f32) -> f32 {
        let least = (200.0 / length.max(1.0)).min(0.5);
        self.split.clamp(least, 1.0 - least)
    }

    /// Le trait entre les deux panneaux se tire ; un double-clic les remet à égalité.
    fn splitter(&mut self, ui: &mut Ui, full: Rect, at: f32, vertical: bool) {
        let grip = if vertical {
            Rect::from_min_max(pos2(at - 4.0, full.top()), pos2(at + 4.0, full.bottom()))
        } else {
            Rect::from_min_max(pos2(full.left(), at - 4.0), pos2(full.right(), at + 4.0))
        };
        let resp = ui.interact(grip, egui::Id::new("pane-splitter"), Sense::click_and_drag());
        if resp.hovered() || resp.dragged() {
            ui.ctx().set_cursor_icon(if vertical { egui::CursorIcon::ResizeHorizontal } else { egui::CursorIcon::ResizeVertical });
            let line = Stroke::new(2.0_f32, theme::accent());
            if vertical {
                ui.painter().vline(at, full.y_range(), line);
            } else {
                ui.painter().hline(full.x_range(), at, line);
            }
        }
        if let Some(mouse) = resp.interact_pointer_pos().filter(|_| resp.dragged()) {
            self.split = if vertical {
                (mouse.x - full.left()) / full.width()
            } else {
                (mouse.y - full.top()) / full.height()
            }
            .clamp(0.05, 0.95);
        }
        if resp.double_clicked() {
            self.split = 0.5;
        }
        if resp.drag_stopped() || resp.double_clicked() {
            self.save_config();
        }
    }

    /// Fichiers lâchés sur la fenêtre depuis l'Explorateur ou un autre programme.
    fn incoming_files(&mut self, ctx: &egui::Context) {
        let files: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if files.is_empty() || self.dialog.is_some() {
            return;
        }
        let scale = ctx.pixels_per_point();
        let at = winclip::cursor_in_window(self.hwnd).map(|(x, y)| pos2(x / scale, y / scale));
        // La dernière zone dessinée est la plus précise (un dossier dans une liste).
        let target = at.and_then(|p| self.drop_zones.iter().rev().find(|(r, _)| r.contains(p)).map(|(_, d)| d.clone()));
        let target = target.unwrap_or_else(|| self.panes[self.active].tab().path.clone());
        // Fichiers sortis d'une archive d'un autre programme (7-Zip) : c'est une extraction, il
        // n'y a rien à déplacer ni à demander.
        let extracted = std::env::temp_dir().join("openpane-drop");
        if files.iter().all(|f| f.starts_with(&extracted)) && !fs::is_trash(&target) {
            return self.transfer(&files, &target, false);
        }
        self.drop_files(&files, &target, winclip::shift_down());
    }

    /// Un glisser qui sort de la fenêtre est confié à Windows.
    fn outgoing_files(&mut self, ctx: &egui::Context) {
        let Some(files) = egui::DragAndDrop::payload::<Vec<PathBuf>>(ctx) else { return };
        ctx.request_repaint();
        if self.hwnd == 0 || !ctx.input(|i| i.pointer.primary_down()) || winclip::cursor_over_window(self.hwnd) {
            return;
        }
        if files.iter().any(|f| vfs::is_virtual_item(f)) {
            return;
        }
        egui::DragAndDrop::clear_payload(ctx);
        winclip::drag_out(self.hwnd, &winclip::same_folder(&files));
        self.release_pointer = true;
        // L'autre programme a pu déplacer les fichiers.
        self.refresh_all();
    }

    fn drag_label(&self, ctx: &egui::Context) {
        let Some(files) = egui::DragAndDrop::payload::<Vec<PathBuf>>(ctx) else { return };
        let Some(pos) = ctx.pointer_interact_pos() else { return };
        let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("drag")));
        let text = tf!("{} élément(s)  (Maj : déplacer)", files.len());
        let r = Rect::from_min_size(pos + vec2(14.0, 8.0), vec2(200.0, 22.0));
        p.rect_filled(r, 3.0, theme::gray(55));
        theme::text(&p, r.center(), Align2::CENTER_CENTER, &text, 12.0, theme::text_color());
    }
}

/// Travail demandé aux fils de préparation des vignettes.
pub struct ThumbJob {
    key: (PathBuf, u32),
    w: u32,
    h: u32,
    ctx: egui::Context,
}

/// Lance deux fils qui préparent les vignettes ; rend (envoi des travaux, réception des résultats).
fn start_thumbnail_workers() -> (std::sync::mpsc::Sender<ThumbJob>, Receiver<((PathBuf, u32), Option<egui::ColorImage>)>) {
    use std::sync::{mpsc::channel, Arc, Mutex};
    let (job_tx, job_rx) = channel::<ThumbJob>();
    let (done_tx, done_rx) = channel();
    let jobs = Arc::new(Mutex::new(job_rx));
    for _ in 0..2 {
        let (jobs, done) = (jobs.clone(), done_tx.clone());
        std::thread::spawn(move || loop {
            let job = match jobs.lock().map(|r| r.recv()) {
                Ok(Ok(job)) => job,
                _ => return,
            };
            let image = thumbnail_of(&job.key.0, job.w, job.h);
            let _ = done.send((job.key, image));
            job.ctx.request_repaint();
        });
    }
    (job_tx, done_rx)
}

/// Fichiers qui peuvent avoir une vignette : images, vidéos, PDF, documents, musique avec pochette.
pub fn has_thumbnail(e: &Entry) -> bool {
    if e.is_dir || vfs::is_virtual_item(&e.path) {
        return false;
    }
    e.is_image()
        || matches!(
            e.extension().to_lowercase().as_str(),
            "mp4" | "mkv" | "avi" | "mov" | "wmv" | "webm" | "m4v" | "mpg" | "mpeg" | "flv" | "ts" | "3gp" | "pdf" | "mp3" | "flac" | "m4a"
                | "heic" | "avif" | "tif" | "tiff" | "psd" | "docx" | "xlsx" | "pptx" | "odt"
        )
}

/// Vignette d'un fichier : l'image elle-même, sinon celle que Windows sait fabriquer
/// (une image d'une vidéo, la première page d'un PDF…).
fn thumbnail_of(path: &Path, w: u32, h: u32) -> Option<egui::ColorImage> {
    decode_image(path, w, h).or_else(|| {
        let (width, height, data) = crate::winmeta::thumbnail(path, w.max(h) as i32)?;
        Some(egui::ColorImage::from_rgba_unmultiplied([width, height], &data))
    })
}

/// Image décodée puis réduite pour tenir dans `max_w` × `max_h` pixels (filtre de qualité).
/// Les images énormes (plus de 200 Mo ou de 150 millions de pixels) sont ignorées.
pub fn decode_image(path: &Path, max_w: u32, max_h: u32) -> Option<egui::ColorImage> {
    if std::fs::metadata(path).ok()?.len() > 200 * 1024 * 1024 {
        return None;
    }
    let (w, h) = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?.into_dimensions().ok()?;
    if (w as u64) * (h as u64) > 150_000_000 {
        return None;
    }
    let mut reader = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(1024 * 1024 * 1024);
    reader.limits(limits);
    let mut img = reader.decode().ok()?;
    if img.width() > max_w || img.height() > max_h {
        img = img.resize(max_w.max(1), max_h.max(1), image::imageops::FilterType::Lanczos3);
    }
    let rgba = img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Some(egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
}

impl eframe::App for App {
    /// Tab change de panneau au lieu de parcourir les boutons.
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        // Après un glisser vers Windows, le relâchement n'est pas parvenu à egui.
        if std::mem::take(&mut self.release_pointer) {
            raw.events.push(egui::Event::PointerGone);
            raw.events.push(egui::Event::PointerButton {
                pos: egui::pos2(-1.0, -1.0),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            });
        }
        if self.dialog.is_some() || self.tools.open() || self.asking() || ctx.wants_keyboard_input() {
            return;
        }
        let mut switch = false;
        raw.events.retain(|e| match e {
            egui::Event::Key { key: Key::Tab, pressed, .. } => {
                switch |= *pressed;
                false
            }
            _ => true,
        });
        if switch && self.layout != Layout::Single {
            self.active = 1 - self.active;
        }
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.follow_theme(ctx);
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        self.wheel_zoom(ctx);
        self.follow_folder_views();
        self.follow_folder_sizes(ctx);
        if self.compare.is_some() {
            self.refresh_comparison();
        }
        crate::compare::legend(self, ctx);
        // Surveillance des dossiers affichés.
        let focused = ctx.input(|i| i.focused);
        if (focused && !self.had_focus) || self.last_check.elapsed().as_millis() > 1500 {
            self.last_check = Instant::now();
            for pane in &mut self.panes {
                pane.tab_mut().check_changed();
            }
        }
        self.had_focus = focused;
        ctx.request_repaint_after(std::time::Duration::from_millis(1600));

        if ctx.input(|i| i.viewport().close_requested()) && self.job.is_some() && !self.close_warned {
            self.close_warned = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.say(tr("Une opération est en cours : fermez à nouveau pour l'interrompre et quitter"));
        }
        if self.job.is_none() {
            self.close_warned = false;
        }
        self.menu_answer();
        // Un script ajouté dans le dossier apparaît sans redémarrer.
        if self.scripts_checked.is_none_or(|t| t.elapsed().as_secs() >= 3) {
            self.scripts = crate::scripts::list();
            self.scripts_checked = Some(Instant::now());
        }
        if let Some(path) = self.script_wanted.take() {
            crate::scripts::start(self, &path, ctx);
        }
        crate::scripts::collect(self);
        // Les rubriques ouvertes dans un panneau suivent l'arborescence.
        for side in 0..2 {
            let path = self.panes[side].tab().path.clone();
            if vfs::is_view(&path) {
                let places = tree::view_items(self, &path, ctx);
                self.panes[side].tab_mut().set_listing(places);
            }
        }
        self.autosave();
        for side in 0..2 {
            let tab = self.panes[side].tab_mut();
            tab.poll();
            if tab.loading() {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
        // Les zones sont celles de l'affichage précédent : c'est ce que l'on voyait.
        self.incoming_files(ctx);
        // La réponse sur les mises à jour attend que les autres fenêtres soient fermées.
        self.updates.poll();
        if self.dialog.is_none() {
            if let Some(answer) = self.updates.ready.take() {
                self.dialog = Some(Dialog::Update(answer));
            }
        }
        self.drop_zones.clear();
        self.keyboard(ctx);
        if let Some(text) = self.tools.clipboard_text.take() {
            ctx.copy_text(text);
        }

        let admin = if self.elevated { " (Administrateur)" } else { "" };
        let title = format!("{} — {APP_NAME}{admin}", vfs::display(&self.panes[self.active].tab().path));
        if std::mem::take(&mut self.quit) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        self.props_budget = 4;
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }

        let bar = |fill| egui::Frame::new().fill(fill).inner_margin(egui::Margin::symmetric(8, 0));
        egui::TopBottomPanel::top("menu").exact_height(33.0).frame(bar(theme::chrome())).show(ctx, |ui| self.menu_bar(ui));
        egui::TopBottomPanel::top("tools").exact_height(32.0).frame(bar(theme::chrome())).show(ctx, |ui| self.tool_bar(ui));
        egui::TopBottomPanel::top("favs").exact_height(32.0).frame(bar(theme::chrome())).show(ctx, |ui| self.favorites_bar(ui));

        if let Some((msg, at)) = &self.message {
            if at.elapsed().as_secs() < 6 {
                egui::TopBottomPanel::bottom("msg").show(ctx, |ui| ui.label(msg));
            } else {
                self.message = None;
            }
        }
        crate::jobs::panel(self, ctx);
        if self.show_tree {
            let panel = egui::SidePanel::left("tree")
                .default_width(self.tree_width)
                .width_range(tree_width_range(ctx))
                .frame(egui::Frame::new().fill(theme::chrome()))
                .show(ctx, |ui| {
                    let (head, title) = ui.allocate_exact_size(vec2(ui.available_width(), 23.0), Sense::click());
                    title
                        .on_hover_text(tr("Clic droit : personnaliser l'arborescence"))
                        .context_menu(|ui| tree::options_menu(self, ui));
                    theme::text(ui.painter(), pos2(head.left() + 5.0, head.center().y), Align2::LEFT_CENTER, tr("Arborescence"), 12.0, theme::text_color());
                    ui.painter().hline(head.x_range(), head.bottom(), Stroke::new(1.0_f32, theme::border()));
                    // Petit menu déroulant à côté de la croix, comme dans l'original.
                    let manage = Rect::from_min_max(pos2(head.right() - 50.0, head.top() + 1.0), pos2(head.right() - 24.0, head.bottom() - 1.0));
                    ui.allocate_new_ui(UiBuilder::new().max_rect(manage), |ui| {
                        let out = egui::menu::menu_custom_button(ui, egui::Button::new("     ").frame(false), |ui| tree::options_menu(self, ui));
                        theme::triangle_down(ui.painter(), out.response.rect.center(), theme::text_color());
                        out.response.on_hover_text(tr("Personnaliser l'arborescence"));
                    });
                    let close = Rect::from_min_size(pos2(head.right() - 20.0, head.top() + 4.0), vec2(15.0, 15.0));
                    theme::icon(ui.painter(), close, Icon::Close, theme::text_color());
                    if ui.interact(close, egui::Id::new("treeclose"), Sense::click()).clicked() {
                        self.show_tree = false;
                    }
                    tree::draw(self, ui);
                });
            self.tree_width = panel.response.rect.width().round();
            if self.dialog.is_none() {
                watch_tree_edge(ctx, panel.response.rect);
            }
        }
        self.panels.drawn = false;
        self.side_panels(ctx);
        // Volet d'aperçu fermé : le lecteur s'arrête et sa zone disparaît.
        if !self.panels.drawn {
            self.panels.video = None;
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::chrome())).show(ctx, |ui| {
            let rect = ui.max_rect();
            let mut child = ui.new_child(UiBuilder::new().max_rect(rect));
            self.central(&mut child);
        });

        self.drag_label(ctx);
        self.outgoing_files(ctx);
        crate::slowrename::end_frame(self, ctx);
        dialogs::show(self, ctx);
        crate::tools::show(self, ctx);
        if let Some(job) = self.tools.queued.take() {
            self.queue(job);
        }
        self.screenshot(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save_config();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tall_menu_opens_below_the_bar() {
        let ctx = egui::Context::default();
        let mut time = 0.0;
        let mut frame = |events: Vec<egui::Event>| {
            time += 0.5;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(900.0, 480.0))),
                time: Some(time),
                events,
                ..Default::default()
            };
            let mut content = None;
            let _ = ctx.run(input, |ctx| {
                egui::TopBottomPanel::top("menu").exact_height(MENU_BAR).frame(egui::Frame::new()).show(ctx, |ui| {
                    ui.horizontal_centered(|ui| {
                        top_menu(ui, "Menu", |ui| {
                            content = Some(ui.clip_rect());
                            for i in 0..60 {
                                let _ = ui.button(format!("Ligne {i}"));
                            }
                        });
                    });
                });
            });
            content
        };
        frame(Vec::new());
        let at = pos2(20.0, MENU_BAR / 2.0);
        let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(vec![egui::Event::PointerMoved(at)]);
        frame(vec![button(true)]);
        frame(vec![button(false)]);
        for _ in 0..4 {
            frame(Vec::new());
        }
        let shown = frame(Vec::new()).expect("le menu est ouvert");
        assert!(shown.top() >= 20.0, "le menu commence sous les titres : {shown:?}");
        assert!(shown.bottom() <= 480.0, "et tient dans la fenêtre : {shown:?}");
    }

    #[test]
    fn double_click_on_the_tree_edge_restores_its_width() {
        let ctx = egui::Context::default();
        let mut time = 0.0;
        let mut frame = |events: Vec<egui::Event>| {
            time += 0.05;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1400.0, 800.0))),
                time: Some(time),
                events,
                ..Default::default()
            };
            let mut width = 0.0;
            let _ = ctx.run(input, |ctx| {
                let panel = egui::SidePanel::left("tree")
                    .default_width(500.0)
                    .width_range(tree_width_range(ctx))
                    .frame(egui::Frame::new())
                    .show(ctx, |ui| {
                        ui.allocate_space(ui.available_size());
                    });
                width = panel.response.rect.width().round();
                watch_tree_edge(ctx, panel.response.rect);
            });
            width
        };
        frame(Vec::new());
        assert_eq!(frame(Vec::new()), 500.0);
        let at = pos2(500.0, 400.0);
        let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(vec![egui::Event::PointerMoved(at)]);
        for _ in 0..2 {
            frame(vec![button(true)]);
            frame(vec![button(false)]);
        }
        frame(Vec::new());
        assert_eq!(frame(Vec::new()), TREE_WIDTH);
    }

    fn frame(ctx: &egui::Context, app: &mut App, draw: impl FnOnce(&mut App, &egui::Context)) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 800.0))),
            ..Default::default()
        };
        let mut draw = Some(draw);
        let _ = ctx.run(input, |ctx| {
            if let Some(draw) = draw.take() {
                draw(app, ctx);
            }
        });
    }

    fn app_in(root: &Path) -> App {
        App::new(Some(root.join("x.png")), Some(root.to_path_buf()))
    }

    /// Les barres d'outils (celle d'origine et une personnalisée) se dessinent sans erreur.
    #[test]
    fn toolbars_draw() {
        let root = crate::archive::temp_dir("toolbar").unwrap();
        let mut app = app_in(&root);
        let ctx = egui::Context::default();
        for list in [
            commands::DEFAULT_TOOLBAR.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            ["hashes", "|", "|", "convert", "spacer", "menu_more", "inconnu", "details"].map(String::from).to_vec(),
            Vec::new(),
        ] {
            app.toolbar = list;
            frame(&ctx, &mut app, |app, ctx| {
                egui::TopBottomPanel::top("t").exact_height(32.0).show(ctx, |ui| app.tool_bar(ui));
            });
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Le volet des métadonnées montre les champs modifiables d'une photo, pas ceux d'un dossier.
    #[test]
    fn metadata_pane_edits_in_place() {
        let root = crate::archive::temp_dir("metapane").unwrap();
        let photo = root.join("photo.jpg");
        image::RgbImage::new(8, 8).save(&photo).unwrap();
        std::fs::create_dir(root.join("dossier")).unwrap();
        let mut app = app_in(&root);
        app.select(&photo);
        let ctx = egui::Context::default();
        for _ in 0..2 {
            frame(&ctx, &mut app, |app, ctx| {
                egui::CentralPanel::default().show(ctx, |ui| crate::preview::metadata(app, ui));
            });
        }
        assert_eq!(crate::preview::editing(&app), Some(crate::winmeta::FIELDS.len()));
        app.panes[0].tab_mut().selected.clear();
        app.select(&root.join("dossier"));
        frame(&ctx, &mut app, |app, ctx| {
            egui::CentralPanel::default().show(ctx, |ui| crate::preview::metadata(app, ui));
        });
        assert_eq!(crate::preview::editing(&app), None, "pas de champs pour un dossier");
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Ctrl+Y refait un renommage annulé, et on peut de nouveau l'annuler.
    #[test]
    fn redo_renames_again() {
        let root = crate::archive::temp_dir("retablir").unwrap();
        let (old, new) = (root.join("avant.txt"), root.join("apres.txt"));
        std::fs::write(&old, "x").unwrap();
        let mut app = app_in(&root);
        app.redo.push((Undo::Rename(vec![(old.clone(), new.clone())]), 0));
        app.run(Cmd::Redo, 0);
        assert!(new.exists() && !old.exists());
        assert_eq!(app.undo.len(), 1);
        assert!(app.redo.is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Un double-clic sur une archive pose la question, ou suit le choix mémorisé.
    #[test]
    fn archives_ask_how_to_open() {
        let root = crate::archive::temp_dir("askzip").unwrap();
        let zip = root.join("a.zip");
        let mut writer = zip::ZipWriter::new(std::fs::File::create(&zip).unwrap());
        writer.start_file("x.txt", zip::write::SimpleFileOptions::default()).unwrap();
        writer.finish().unwrap();
        let mut app = app_in(&root);
        let entry = Entry::stat(&zip).unwrap();
        app.archive_open = ArchiveOpen::Ask;
        assert!(app.archive_open == ArchiveOpen::Ask);
        app.open(0, &entry);
        assert!(matches!(app.dialog, Some(Dialog::OpenArchive { .. })), "la question est posée");
        assert_eq!(app.panes[0].tab().path, root);
        app.dialog = None;
        app.archive_open = ArchiveOpen::Browse;
        app.open(0, &entry);
        assert_eq!(app.panes[0].tab().path, zip);
        assert!(app.dialog.is_none());
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Deux ajouts de suite à une collection : le second ne doit pas bloquer l'application.
    #[test]
    fn adding_twice_to_a_collection_does_not_freeze() {
        let root = crate::archive::temp_dir("twice").unwrap();
        let (a, b) = (root.join("a.txt"), root.join("b.txt"));
        std::fs::write(&a, "1").unwrap();
        std::fs::write(&b, "2").unwrap();
        let (done, wait) = std::sync::mpsc::channel();
        let (a2, b2, r2) = (a.clone(), b.clone(), root.clone());
        std::thread::spawn(move || {
            let mut app = app_in(&r2);
            app.finish_name(&Purpose::NewCollection { add: vec![a2] }, "Double ajout").unwrap();
            // Comme le menu : la liste des noms est lue, puis l'ajout se fait.
            let names = store::collections().names();
            for name in names.iter().filter(|n| *n == "Double ajout") {
                assert_eq!(app.collection_add(name, &[b2.clone()]), 1);
            }
            app.delete_from(Manage::Collections, "Double ajout");
            let _ = done.send(());
        });
        assert!(wait.recv_timeout(std::time::Duration::from_secs(10)).is_ok(), "l'application s'est figée");
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Aucun verrou des listes n'est gardé pendant une boucle (cause du blocage d'origine).
    #[test]
    fn no_lock_held_across_loops() {
        for file in std::fs::read_dir("src").unwrap().flatten() {
            let text = std::fs::read_to_string(file.path()).unwrap_or_default();
            for (n, line) in text.lines().enumerate() {
                let t = line.trim_start();
                let risky = t.starts_with("for ") && (t.contains("store::collections()") || t.contains("store::labels()"));
                assert!(!risky, "{}:{} garde un verrou pendant la boucle", file.path().display(), n + 1);
            }
        }
    }

    /// Les colonnes d'empreintes se règlent comme les autres et le titre reste à gauche.
    #[test]
    fn hash_columns_are_selectable() {
        let root = crate::archive::temp_dir("hashcol").unwrap();
        std::fs::write(root.join("a.txt"), "abc").unwrap();
        let mut app = app_in(&root);
        app.columns.toggle(Column::Md5);
        app.columns.toggle(Column::Sha256);
        assert!(app.columns.others().contains(&Column::Md5));
        let ctx = egui::Context::default();
        for _ in 0..3 {
            frame(&ctx, &mut app, |app, ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let rect = ui.max_rect();
                    crate::list::draw_pane(app, ui, rect, 0);
                });
            });
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(app.hashes.is_some(), "le calcul des empreintes a été demandé");
        std::fs::remove_dir_all(root).unwrap();
    }
}
