//! Comme dans l'Explorateur : un second clic (sans se presser) sur le nom d'un élément déjà
//! sélectionné permet de le renommer sur place. Entrée ou un clic ailleurs valide, Échap annule.

use std::path::PathBuf;

use eframe::egui::{self, text::CCursor, text::CCursorRange, Key, Rect};

use crate::app::App;
use crate::fs::Entry;

/// Au-delà du temps d'un double-clic.
const DELAY: f64 = 0.55;

#[derive(Default)]
pub struct SlowRename {
    /// Dernier clic simple : élément et instant.
    last: Option<(PathBuf, f64)>,
    /// Second clic reçu : on attend de voir que ce n'était pas un double-clic.
    armed: Option<(PathBuf, f64)>,
    editing: Option<Editing>,
}

struct Editing {
    side: usize,
    entry: Entry,
    name: String,
    fresh: bool,
    /// Dernière image où la ligne a été dessinée.
    seen: u64,
}

/// Peut-on renommer un élément de ce panneau ?
fn allowed(app: &App, side: usize) -> bool {
    let tab = app.panes[side].tab();
    let listing = crate::vfs::is_listing(&tab.path);
    let read_only = crate::vfs::in_archive(&tab.path).is_some_and(|a| !crate::zipedit::editable(&a.0));
    !tab.in_trash() && !listing && !read_only
}

/// Un clic sur une ligne. `alone` : elle était déjà la seule sélectionnée, dans le panneau actif ;
/// `on_name` : le clic est sur son nom.
pub fn clicked(app: &mut App, ui: &egui::Ui, e: &Entry, alone: bool, on_name: bool) {
    let now = ui.input(|i| i.time);
    let slow = &mut app.slow_rename;
    let recent = slow.last.as_ref().is_some_and(|(p, at)| *p == e.path && now - at < DELAY);
    slow.armed = (alone && on_name && !recent).then(|| (e.path.clone(), now));
    slow.last = Some((e.path.clone(), now));
}

/// Un double-clic ouvre : on ne renomme pas.
pub fn cancel(app: &mut App) {
    app.slow_rename.armed = None;
}

/// Appelé pour chaque ligne dessinée ; `at` est la place du nom.
pub fn row(app: &mut App, ui: &mut egui::Ui, side: usize, e: &Entry, at: Rect) {
    let now = ui.input(|i| i.time);
    if let Some((path, since)) = app.slow_rename.armed.clone() {
        if path == e.path {
            let tab = app.panes[side].tab();
            let still = app.active == side && tab.selected.len() == 1 && tab.selected.contains(&path);
            if !still || !allowed(app, side) {
                app.slow_rename.armed = None;
            } else if now - since >= DELAY {
                app.slow_rename.armed = None;
                app.slow_rename.editing = Some(Editing { side, entry: e.clone(), name: e.name.clone(), fresh: true, seen: 0 });
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(DELAY - (now - since)));
            }
        }
    }
    let Some(mut edit) = app.slow_rename.editing.take() else { return };
    if edit.side != side || edit.entry.path != e.path {
        app.slow_rename.editing = Some(edit);
        return;
    }
    edit.seen = ui.ctx().cumulative_pass_nr();
    let width = at.width().max(180.0);
    let id = egui::Id::new("slow-rename");
    // Au-dessus de la liste, pour recevoir les clics avant elle.
    let done = egui::Area::new(id.with("area"))
        .order(egui::Order::Foreground)
        .fixed_pos(at.min)
        .show(ui.ctx(), |ui| {
            let mut out = egui::TextEdit::singleline(&mut edit.name).id(id).desired_width(width - 8.0).show(ui);
            if edit.fresh {
                edit.fresh = false;
                out.response.request_focus();
                // Comme Windows : le nom est sélectionné sans son extension.
                let stem = if edit.entry.is_dir { edit.name.as_str() } else { crate::rules::split_ext(&edit.name).0 };
                let end = stem.chars().count();
                out.state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(end))));
                out.state.store(ui.ctx(), id);
                false
            } else {
                out.response.lost_focus()
            }
        })
        .inner;
    if !done {
        app.slow_rename.editing = Some(edit);
        return;
    }
    if ui.input(|i| i.key_pressed(Key::Escape)) {
        return;
    }
    // La touche Entrée qui valide ne doit pas aussi ouvrir l'élément.
    ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter));
    match crate::rules::validate_name(&edit.name) {
        Ok(()) => crate::dialogs::rename_entry(app, &edit.entry, &edit.name),
        Err(error) => app.say(error),
    }
}

/// Ligne sortie de l'écran ou dossier quitté : l'édition est abandonnée.
pub fn end_frame(app: &mut App, ctx: &egui::Context) {
    let pass = ctx.cumulative_pass_nr();
    if app.slow_rename.editing.as_ref().is_some_and(|e| e.seen != 0 && e.seen + 2 < pass) {
        app.slow_rename.editing = None;
    }
}

/// Une saisie est en cours : la touche Entrée lui appartient.
pub fn editing(app: &App) -> bool {
    app.slow_rename.editing.is_some()
}
