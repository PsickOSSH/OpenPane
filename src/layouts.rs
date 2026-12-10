//! Dispositions enregistrées et groupes d'onglets.

use std::path::PathBuf;

use crate::app::{App, Layout};
use crate::pane::{Pane, Tab, ViewMode};
use crate::{fs, vfs};

fn view_name(view: ViewMode) -> &'static str {
    match view {
        ViewMode::Details => "details",
        ViewMode::List => "list",
        ViewMode::Thumbs => "thumbs",
    }
}

fn view_from(name: &str) -> ViewMode {
    match name {
        "list" => ViewMode::List,
        "thumbs" => ViewMode::Thumbs,
        _ => ViewMode::Details,
    }
}

/// Un dossier qu'on peut rouvrir sans mot de passe ni connexion.
fn reopenable(path: &std::path::Path) -> bool {
    !vfs::is_ftp(path)
        && (path.is_dir() || fs::is_trash(path) || vfs::is_computer(path) || vfs::is_view(path) || vfs::is_collection(path) || vfs::in_archive(path).is_some())
}

/// Onglets d'un panneau, une ligne par onglet : « présentation|chemin ».
pub fn tab_lines(pane: &Pane) -> Vec<String> {
    pane.tabs.iter().filter(|t| !vfs::is_ftp(&t.path) && !crate::phone::is_phone(&t.path)).map(|t| format!("{}|{}", view_name(t.view), t.path.display())).collect()
}

fn tabs_from(lines: &[String]) -> Vec<(ViewMode, PathBuf)> {
    lines
        .iter()
        .filter_map(|l| l.split_once('|'))
        .map(|(view, path)| (view_from(view), PathBuf::from(path)))
        .filter(|(_, p)| reopenable(p))
        .collect()
}

/// Remplace (ou complète) les onglets d'un panneau ; rend leur nombre.
pub fn apply_tabs(app: &mut App, side: usize, lines: &[String], replace: bool) -> usize {
    let tabs = tabs_from(lines);
    if tabs.is_empty() {
        return 0;
    }
    let pane = &mut app.panes[side];
    let first_new = if replace { 0 } else { pane.tabs.len() };
    if replace {
        pane.tabs.clear();
    }
    for (view, path) in &tabs {
        let mut tab = Tab::new(path.clone());
        tab.view = *view;
        pane.tabs.push(tab);
    }
    pane.active = first_new;
    tabs.len()
}

/// Photographie de la fenêtre : présentation, volets et onglets des deux panneaux.
pub fn capture(app: &App) -> Vec<String> {
    let mode = match app.layout {
        Layout::Single => "single",
        Layout::Vertical => "vertical",
        Layout::Horizontal => "horizontal",
    };
    let mut lines = vec![
        format!("mode={mode}"),
        format!("tree={}", app.show_tree as u8),
        format!("preview={}", app.show_preview as u8),
        format!("metadata={}", app.show_meta as u8),
    ];
    for side in 0..2 {
        for l in tab_lines(&app.panes[side]) {
            lines.push(format!("tab{side}={l}"));
        }
        lines.push(format!("current{side}={}", app.panes[side].active));
    }
    lines
}

pub fn apply(app: &mut App, lines: &[String]) {
    let mut tabs: [Vec<String>; 2] = Default::default();
    let mut current = [0usize; 2];
    for line in lines {
        let Some((key, value)) = line.split_once('=') else { continue };
        let on = value == "1";
        match key {
            "mode" => {
                app.layout = match value {
                    "single" => Layout::Single,
                    "horizontal" => Layout::Horizontal,
                    _ => Layout::Vertical,
                }
            }
            "tree" => app.show_tree = on,
            "preview" => app.show_preview = on,
            "metadata" => app.show_meta = on,
            "tab0" => tabs[0].push(value.to_string()),
            "tab1" => tabs[1].push(value.to_string()),
            "current0" => current[0] = value.parse().unwrap_or(0),
            "current1" => current[1] = value.parse().unwrap_or(0),
            _ => {}
        }
    }
    for side in 0..2 {
        if apply_tabs(app, side, &tabs[side], true) > 0 {
            app.panes[side].active = current[side].min(app.panes[side].tabs.len() - 1);
        }
    }
    app.active = 0;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_round_trip() {
        let root = crate::archive::temp_dir("layout").unwrap();
        let (a, b) = (root.join("a"), root.join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let mut app = App::new(Some(root.join("x.png")), Some(root.clone()));
        app.layout = Layout::Horizontal;
        app.show_preview = true;
        app.panes[0].new_tab(a.clone());
        app.panes[0].tab_mut().view = ViewMode::Thumbs;
        app.panes[1].tab_mut().navigate(b.clone());
        let saved = capture(&app);

        app.layout = Layout::Single;
        app.show_preview = false;
        app.panes[0].tabs.truncate(1);
        app.panes[1].tab_mut().navigate(root.clone());
        apply(&mut app, &saved);
        assert!(app.layout == Layout::Horizontal && app.show_preview);
        assert_eq!(app.panes[0].tabs.len(), 2);
        assert_eq!(app.panes[0].tab().path, a);
        assert!(app.panes[0].tab().view == ViewMode::Thumbs);
        assert_eq!(app.panes[1].tab().path, b);

        // Un groupe : ajouté aux onglets existants, sans écraser.
        let group = tab_lines(&app.panes[0]);
        assert_eq!(apply_tabs(&mut app, 1, &group, false), 2);
        assert_eq!(app.panes[1].tabs.len(), 3);
        // Un dossier disparu n'est pas rouvert.
        std::fs::remove_dir_all(&a).unwrap();
        assert_eq!(apply_tabs(&mut app, 1, &group, false), 1);
        std::fs::remove_dir_all(root).unwrap();
    }
}
