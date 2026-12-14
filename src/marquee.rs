//! Le rectangle bleu de sélection : on appuie hors d'un nom, on glisse.
//! Glisser depuis l'icône ou le nom d'un élément continue de déplacer le fichier.

use std::collections::HashSet;
use std::path::PathBuf;

use eframe::egui::{pos2, Color32, Pos2, Rect, Stroke, StrokeKind, Ui};

use crate::app::App;
use crate::theme;

/// Distance à partir de laquelle un appui devient un rectangle (et non un clic).
const START: f32 = 7.0;
/// Bande en haut et en bas qui fait défiler la liste.
const EDGE: f32 = 14.0;

pub struct Marquee {
    side: usize,
    folder: PathBuf,
    /// Point de départ, repéré dans le contenu (il suit le défilement).
    origin: Pos2,
    /// Sélection conservée (touche Ctrl ou Maj).
    base: HashSet<PathBuf>,
    toggle: bool,
    active: bool,
    scroll_to: Option<f32>,
}

/// Défilement demandé par le rectangle, à appliquer à la liste.
pub fn wanted_scroll(app: &mut App, side: usize) -> Option<f32> {
    app.marquee.as_mut().filter(|m| m.side == side).and_then(|m| m.scroll_to.take())
}

/// `view` : partie visible de la liste ; `offset` : défilement ; `item` : rectangle
/// de l'élément n°i dans le contenu ; `app.handles` : zones qui déplacent un fichier.
pub fn update(app: &mut App, ui: &mut Ui, side: usize, view: Rect, offset: f32, item: &dyn Fn(usize) -> Rect) {
    let (pressed, down, origin, pointer, ctrl, shift) = ui.input(|i| {
        (
            i.pointer.primary_pressed(),
            i.pointer.primary_down(),
            i.pointer.press_origin(),
            i.pointer.latest_pos(),
            i.modifiers.command,
            i.modifiers.shift,
        )
    });
    let content = pos2(view.left(), view.top() - offset);
    let folder = app.panes[side].tab().path.clone();

    if pressed && app.dialog.is_none() {
        if let Some(at) = origin.filter(|p| view.contains(*p)) {
            // Rien si une fenêtre ou un menu recouvre la liste, ou sur un nom.
            let covered = ui.ctx().layer_id_at(at).is_some_and(|layer| layer != ui.layer_id());
            if !covered && !app.handles.iter().any(|h| h.contains(at)) {
                let keep = ctrl || shift;
                app.marquee = Some(Marquee {
                    side,
                    folder: folder.clone(),
                    origin: (at - content).to_pos2(),
                    base: if keep { app.panes[side].tab().selected.clone() } else { HashSet::new() },
                    toggle: ctrl,
                    active: false,
                    scroll_to: None,
                });
            }
        }
    }

    let Some(m) = app.marquee.as_mut().filter(|m| m.side == side) else { return };
    if !down || m.folder != folder {
        app.marquee = None;
        return;
    }
    let Some(pointer) = pointer else { return };
    let here = (pointer - content).to_pos2();
    if !m.active && m.origin.distance(here) < START {
        return;
    }
    m.active = true;

    let area = Rect::from_two_pos(m.origin, here);
    let tab = app.panes[side].tab_mut();
    let mut selected = m.base.clone();
    let mut last = None;
    for (i, row) in tab.rows.iter().enumerate() {
        if !item(i).intersects(area) {
            continue;
        }
        let path = row.entry.path.clone();
        // Avec Ctrl, le rectangle inverse ce qui était déjà choisi.
        if m.toggle && m.base.contains(&path) {
            selected.remove(&path);
        } else {
            selected.insert(path.clone());
        }
        last = Some(path);
    }
    tab.selected = selected;
    if last.is_some() {
        tab.focus = last;
    }

    // Près d'un bord (ou au-delà), la liste défile d'autant plus vite qu'on s'éloigne.
    let past = if pointer.y > view.bottom() - EDGE {
        pointer.y - (view.bottom() - EDGE)
    } else if pointer.y < view.top() + EDGE {
        pointer.y - (view.top() + EDGE)
    } else {
        0.0
    };
    if past != 0.0 {
        m.scroll_to = Some((offset + past.clamp(-40.0, 40.0)).max(0.0));
    }

    let drawn = area.translate(content.to_vec2()).intersect(view);
    let painter = ui.painter().with_clip_rect(view);
    let blue = theme::accent();
    painter.rect_filled(drawn, 0.0, Color32::from_rgba_unmultiplied(blue.r(), blue.g(), blue.b(), 55));
    painter.rect_stroke(drawn, 0.0, Stroke::new(1.0_f32, blue), StrokeKind::Inside);
    ui.ctx().request_repaint();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pane::ViewMode;
    use eframe::egui;

    const PANE: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(600.0, 500.0) };

    struct Window {
        ctx: egui::Context,
        app: App,
        time: f64,
    }

    impl Window {
        fn frame(&mut self, events: Vec<egui::Event>) {
            self.time += 0.1;
            let input = egui::RawInput {
                screen_rect: Some(PANE),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let app = &mut self.app;
            let _ = self.ctx.run(input, |ctx| {
                egui::CentralPanel::default().frame(egui::Frame::new()).show(ctx, |ui| {
                    crate::list::draw_pane(app, ui, PANE, 0);
                });
            });
        }

        fn button(&mut self, pos: Pos2, pressed: bool) {
            self.frame(vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                },
            ]);
        }

        fn drag(&mut self, from: Pos2, to: Pos2) {
            self.button(from, true);
            for step in 1..=4 {
                let at = from + (to - from) * (step as f32 / 4.0);
                self.frame(vec![egui::Event::PointerMoved(at)]);
            }
        }

        fn names(&self) -> Vec<String> {
            self.app.panes[0].tab().selection().into_iter().map(|e| e.name).collect()
        }
    }

    /// Un fichier glissé sur un dossier de la même liste est proposé pour ce dossier.
    #[test]
    fn dropping_on_a_folder_of_the_same_list() {
        let root = crate::archive::temp_dir("dansledossier").unwrap();
        let sub = root.join("z");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(root.join("a.txt"), "x").unwrap();
        let mut app = App::new(Some(root.join("inutile.png")), Some(root.clone()));
        app.options.show_hidden = false;
        app.ask_drop = true;
        app.panes[0].tabs.truncate(1);
        app.panes[0].active = 0;
        let mut w = Window { ctx: egui::Context::default(), app, time: 0.0 };
        w.app.panes[0].tab_mut().view = ViewMode::Details;
        w.frame(Vec::new());
        w.frame(Vec::new());
        let row = |i: usize| 26.0 + 1.0 + 23.0 + 19.0 * i as f32 + 9.5;
        // Du nom « a.txt » (2e ligne) jusqu'au dossier « z » (1re ligne).
        w.drag(pos2(55.0, row(1)), pos2(60.0, row(0)));
        w.frame(vec![egui::Event::PointerMoved(pos2(60.0, row(0)))]);
        w.button(pos2(60.0, row(0)), false);
        assert!(
            matches!(&w.app.dialog, Some(crate::dialogs::Dialog::ConfirmDrop { dest, .. }) if *dest == sub),
            "le dépôt sur le dossier est proposé"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Un fichier glissé sur un autre onglet l'ouvre, et le lâcher propose de l'y déposer.
    #[test]
    fn dragging_over_a_tab_opens_it() {
        let root = crate::archive::temp_dir("ongletglisse").unwrap();
        let sub = root.join("z");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(root.join("a.txt"), "x").unwrap();
        let mut app = App::new(Some(root.join("inutile.png")), Some(root.clone()));
        app.options.show_hidden = false;
        app.ask_drop = true;
        app.panes[0].tabs.truncate(1);
        app.panes[0].new_tab(sub.clone());
        app.panes[0].active = 0;
        let mut w = Window { ctx: egui::Context::default(), app, time: 0.0 };
        w.app.panes[0].tab_mut().view = ViewMode::Details;
        w.frame(Vec::new());
        w.frame(Vec::new());
        // Départ sur le nom « a.txt » (2e ligne, après le dossier).
        w.button(pos2(55.0, 26.0 + 1.0 + 23.0 + 19.0 + 9.5), true);
        // La barre d'onglets est au-dessus de la barre d'état : on la parcourt jusqu'au 2e onglet.
        let mut at = None;
        for step in 0..40 {
            let p = pos2(10.0 + step as f32 * 10.0, 465.0);
            for _ in 0..8 {
                w.frame(vec![egui::Event::PointerMoved(p)]);
            }
            if w.app.panes[0].active == 1 {
                at = Some(p);
                break;
            }
        }
        let at = at.expect("l'onglet survolé s'ouvre");
        w.button(at, false);
        assert!(
            matches!(&w.app.dialog, Some(crate::dialogs::Dialog::ConfirmDrop { dest, .. }) if *dest == sub),
            "lâcher sur l'onglet propose le dépôt dans son dossier"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Deux clics lents sur un nom ouvrent la saisie ; taper puis Entrée renomme.
    #[test]
    fn a_second_slow_click_renames_in_place() {
        let root = crate::archive::temp_dir("renommeclic").unwrap();
        std::fs::write(root.join("a.txt"), "x").unwrap();
        let mut app = App::new(Some(root.join("inutile.png")), Some(root.clone()));
        app.options.show_hidden = false;
        app.panes[0].tabs.truncate(1);
        app.panes[0].active = 0;
        app.active = 0;
        let mut w = Window { ctx: egui::Context::default(), app, time: 0.0 };
        w.app.panes[0].tab_mut().view = ViewMode::Details;
        w.frame(Vec::new());
        w.frame(Vec::new());
        let at = pos2(55.0, 26.0 + 1.0 + 23.0 + 9.5);
        let click = |w: &mut Window| {
            w.button(at, true);
            w.button(at, false);
            for _ in 0..10 {
                w.frame(Vec::new());
            }
        };
        click(&mut w);
        assert!(!crate::slowrename::editing(&w.app), "un seul clic ne fait que sélectionner");
        click(&mut w);
        assert!(crate::slowrename::editing(&w.app), "le second clic ouvre la saisie");
        w.frame(vec![egui::Event::Text("b".into())]);
        w.frame(vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        }]);
        w.frame(Vec::new());
        assert!(root.join("b.txt").is_file() && !root.join("a.txt").exists(), "renommé, extension gardée");
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Joue de vrais événements de souris sur un panneau.
    #[test]
    fn drag_rectangle_selects_and_names_still_move_files() {
        let root = crate::archive::temp_dir("marquee").unwrap();
        for name in ["a.txt", "b.txt", "c.txt", "d.txt"] {
            std::fs::write(root.join(name), "x").unwrap();
        }
        let mut app = App::new(Some(root.join("inutile.png")), Some(root.clone()));
        app.options.show_hidden = false;
        let ctx = egui::Context::default();
        let mut w = Window { ctx, app, time: 0.0 };
        w.app.panes[0].tab_mut().view = ViewMode::Details;
        w.frame(Vec::new());
        w.frame(Vec::new());
        // En-tête du panneau (26 px), titres des colonnes (23 px), lignes de 19 px.
        let row = |i: usize| 26.0 + 1.0 + 23.0 + 19.0 * i as f32 + 9.5;

        // Depuis le vide sous la liste, vers le haut jusqu'à la 2e ligne.
        w.drag(pos2(300.0, 300.0), pos2(120.0, row(1)));
        assert_eq!(w.names(), ["b.txt", "c.txt", "d.txt"]);
        assert!(egui::DragAndDrop::payload::<Vec<PathBuf>>(&w.ctx).is_none());
        w.button(pos2(120.0, row(1)), false);
        w.frame(Vec::new());
        assert_eq!(w.names(), ["b.txt", "c.txt", "d.txt"], "la sélection reste après le relâchement");

        // Depuis la colonne « Taille » d'une ligne : rectangle aussi.
        w.drag(pos2(370.0, row(0)), pos2(380.0, row(1)));
        assert_eq!(w.names(), ["a.txt", "b.txt"]);
        w.button(pos2(380.0, row(1)), false);
        w.frame(Vec::new());

        // Depuis le nom : on emporte le fichier, sans rectangle.
        w.drag(pos2(50.0, row(2)), pos2(60.0, 300.0));
        assert_eq!(w.names(), ["c.txt"]);
        let carried = egui::DragAndDrop::payload::<Vec<PathBuf>>(&w.ctx).expect("fichier emporté");
        assert_eq!(*carried, vec![root.join("c.txt")]);
        assert!(w.app.marquee.is_none());
        std::fs::remove_dir_all(root).unwrap();
    }
}
