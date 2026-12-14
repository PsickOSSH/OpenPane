#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

#[macro_use]
extern crate i18n_macro;

mod app;
mod i18n;
mod admin;
mod archive;
mod badges;
mod bin_view;
mod commands;
mod defaultmgr;
mod dialogs;
mod docview;
mod emptybin;
mod elevated;
mod colorrules;
mod columns;
mod compare;
mod custom;
mod scripts;
mod sftp;
mod share;
mod layouts;
mod hashwin;
mod fast;
mod features;
mod extra;
mod fileicons;
mod foldersizes;
mod folderviews;
mod recent;
mod recycle;
mod fs;
mod grouping;
mod hashcols;
mod indexsearch;
mod hashing;
mod imaging;
mod listing;
mod ftp;
mod jobs;
mod hotkey;
mod known;
mod list;
mod marquee;
mod multimeta;
mod ops;
mod pane;
mod phone;
mod picker;
mod pictureview;
mod places;
mod preview;
mod richdoc;
mod rules;
mod scan;
mod stdprops;
mod store;
mod shellmenu;
mod slowrename;
mod theme;
mod tools;
mod tree;
mod update;
mod vfs;
mod video;
mod winclip;
mod winmenu;
mod winmeta;
mod zipedit;

use std::path::PathBuf;

use eframe::egui;

/// Identifiant Windows de la fenêtre (0 ailleurs).
fn window_handle(cc: &eframe::CreationContext) -> isize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match cc.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
        _ => 0,
    }
}

/// Chemin reçu de Windows. Pour un lecteur, `"E:\"` arrive sous la forme `E:"` : la barre oblique
/// a protégé le guillemet.
fn given_path(argument: std::ffi::OsString) -> PathBuf {
    match argument.to_str().and_then(|s| s.strip_suffix('"')) {
        Some(drive) => PathBuf::from(format!("{drive}\\")),
        None => PathBuf::from(argument),
    }
}

fn main() -> eframe::Result<()> {
    let mut action = String::new();
    let mut shot = None;
    let mut start = None;
    let mut look = None;
    let mut picked = None;
    let mut panels = false;
    let mut checking = false;
    let mut empty_trash = false;
    let mut comparing = false;
    let mut group: Option<String> = None;
    let mut sizes = false;
    let mut browsing: Option<String> = None;
    let mut zoom: Option<String> = None;
    let mut columns: Option<String> = None;
    let mut sides: [Option<PathBuf>; 2] = [None, None];
    i18n::load_saved();
    let mut args = std::env::args_os().skip(1);
    while let Some(a) = args.next() {
        if a == "--columns" {
            // Liste de colonnes à afficher (essais) : --columns size,created,duration
            columns = args.next().and_then(|v| v.into_string().ok());
        } else if a == "--left" || a == "--right" {
            // Dossiers à ouvrir dans les deux panneaux (utilisé par le mode administrateur).
            let side = usize::from(a == "--right");
            if let Some(p) = args.next().map(PathBuf::from).filter(|p| p.is_dir()) {
                sides[side] = Some(p);
            }
        } else if a == "--zoom" {
            // Zoom des trois affichages (essais) : --zoom 1.5,1.2,2
            zoom = args.next().and_then(|v| v.into_string().ok());
        } else if a == "--browse" {
            // Ouvre la conversion d'images avec sa fenêtre « Parcourir… » (essais).
            browsing = args.next().and_then(|v| v.into_string().ok());
        } else if a == "--folder-sizes" {
            // Taille des dossiers affichée (essais).
            sizes = true;
        } else if a == "--group" {
            // « date », « type » ou « size » (essais).
            group = args.next().and_then(|v| v.into_string().ok());
        } else if a == "--compare" {
            // Compare les deux panneaux (essais).
            comparing = true;
        } else if a == "--empty-trash" {
            // « Vider la Corbeille » du Bureau, quand l'application remplace l'Explorateur.
            empty_trash = true;
        } else if a == "--action" {
            // Ligne choisie dans le clic droit de Windows ; le chemin suit.
            action = args.next().and_then(|v| v.into_string().ok()).unwrap_or_default();
        } else if a == "--windows-menu-on" {
            // Ajoute OpenPane au clic droit de Windows, sans ouvrir de fenêtre.
            if let Err(e) = winmenu::set(true) {
                eprintln!("{e}");
                std::process::exit(1);
            }
            return Ok(());
        } else if a == "--unregister" {
            // Lancé par le désinstalleur.
            winmenu::release();
            defaultmgr::release();
            return Ok(());
        } else if a == "--lang" {
            // « fr », « en », « es », « de », « it » ou « auto » (essais).
            if let Some(code) = args.next().and_then(|v| v.into_string().ok()) {
                i18n::set(&code);
            }
        } else if a == "--update-check" {
            // Cherche une mise à jour et montre la réponse (essais).
            checking = true;
        } else if a == "--panels" {
            // Ouvre l'aperçu et les métadonnées.
            panels = true;
        } else if a == "--theme" {
            // « light » ou « dark » pour cette fois seulement ou à l'essai.
            look = match args.next().and_then(|v| v.into_string().ok()).as_deref() {
                Some("light") => Some(egui::ThemePreference::Light),
                Some("dark") => Some(egui::ThemePreference::Dark),
                _ => None,
            };
        } else if a == "--screenshot" {
            shot = args.next().map(PathBuf::from);
            if shot.is_none() {
                eprintln!("usage : openpane [--screenshot fichier.png] [dossier]");
                std::process::exit(2);
            }
        } else if let Some(special) = a.to_str().filter(|s| s.starts_with("::{")) {
            // Dossier spécial de Windows, reçu parce que l'application ouvre les dossiers.
            let id = special.to_uppercase();
            if id.starts_with("::{20D04FE0-3AEA-1069-A2D8-08002B30309D}") && !id.contains('\\') {
                start = Some(PathBuf::from(vfs::COMPUTER));
            } else if id == fs::TRASH_SHELL_NAME {
                start = Some(fs::trash_path());
            } else {
                // Panneau de configuration et autres : seul l'Explorateur sait les afficher.
                let _ = std::process::Command::new("explorer.exe").arg(special).spawn();
                return Ok(());
            }
        } else {
            let path = given_path(a);
            if path.is_file() || (winmenu::selects_item(&action) && path.is_dir() && path.parent().is_some()) {
                // Un fichier (ou un dossier sur lequel agir) : ouvrir son dossier et le sélectionner.
                start = path.parent().map(PathBuf::from);
                picked = Some(path);
            } else {
                start = Some(path).filter(|p| p.is_dir() || fs::is_trash(p) || vfs::is_computer(p) || vfs::is_view(p) || phone::is_phone(p) || vfs::in_archive(p).is_some());
            }
        }
    }

    if empty_trash {
        return emptybin::run(shot);
    }

    let mut viewport = egui::ViewportBuilder::default()
        .with_title(app::APP_NAME)
        .with_inner_size([1430.0, 775.0])
        .with_min_inner_size([800.0, 480.0]);
    // Icône de la fenêtre et de la barre des tâches : la version dessinée en 32 × 32, plus nette
    // qu'une grande image réduite. Le fichier .exe garde toutes les tailles (build.rs).
    if let Ok(img) = image::load_from_memory(include_bytes!("../assets/app-32.png")) {
        let rgba = img.to_rgba8();
        let (width, height) = rgba.dimensions();
        viewport = viewport.with_icon(egui::IconData { rgba: rgba.into_raw(), width, height });
    }
    if shot.is_some() {
        // La capture ne vole pas le focus et reste derrière les autres fenêtres.
        viewport = viewport.with_active(false);
        if cfg!(windows) {
            viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }
    if shot.is_none() {
        hotkey::register_new_window();
        shellmenu::prepare();
        // Réglage activé avec une version précédente : on ajoute ce qui lui manque.
        std::thread::spawn(defaultmgr::complete);
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native(
        app::APP_NAME,
        options,
        Box::new(move |cc| {
            theme::apply(&cc.egui_ctx);
            let mut window = app::App::new(shot, start);
            window.hwnd = window_handle(cc);
            if let Some(choice) = look {
                window.set_theme(choice);
            }
            if let Some(start) = &browsing {
                window.dialog = Some(dialogs::Dialog::Extra(extra::Extra::convert(vec![PathBuf::from("image.png")])));
                picker::open(&cc.egui_ctx, "convert", start);
            }
            if sizes {
                window.show_folder_sizes = true;
            }
            if let Some(name) = &group {
                use grouping::GroupBy;
                let by = match name.as_str() {
                    "type" => GroupBy::Type,
                    "size" => GroupBy::Size,
                    _ => GroupBy::Date,
                };
                window.set_group(window.active, Some(by));
            }
            if comparing {
                window.toggle_compare();
            }
            if let Some(z) = &zoom {
                window.set_zoom_text(z);
            }
            if let Some(list) = &columns {
                window.columns.load_line("columns", list);
            }
            if panels {
                window.show_preview = true;
                window.show_meta = true;
            }
            if let Some(file) = &picked {
                window.select(file);
            }
            for (side, path) in sides.iter().enumerate() {
                if let Some(path) = path {
                    window.panes[side].tab_mut().navigate(path.clone());
                }
            }
            if let Some(command) = winmenu::command_of(&action) {
                // Les deux panneaux sur le même dossier : l'archive se crée à côté de l'élément.
                let side = window.active;
                let here = window.panes[side].tab().path.clone();
                window.panes[1 - side].tab_mut().navigate(here);
                window.run(command, side);
            }
            // Au démarrage, sauf réglage contraire ; jamais pendant une capture d'essai.
            if checking || (window.check_updates && !window.is_capture()) {
                window.updates.check(&cc.egui_ctx, checking);
            }
            Ok(Box::new(window))
        }),
    )
}
