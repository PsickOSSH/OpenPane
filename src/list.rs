//! Dessin d'un panneau : barre de chemin, liste, onglets et barre d'état.

use crate::i18n::tr;
use std::path::{Path, PathBuf};

use eframe::egui::{self, pos2, vec2, Align2, Color32, CursorIcon, Id, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder};

use crate::app::{App, Cmd};
use crate::fs::Entry;
use crate::marquee;
use crate::pane::{Column, ViewMode};
use crate::store;
use crate::rules::{format_date, format_size};
use crate::shellmenu::Target;
use crate::vfs;
use crate::theme::{self, icon, Icon};

const ROW_BASE: f32 = 19.0;

/// Zoom de la vue en cours de dessin (Détails, Liste ou Vignettes) ; réglé avant chaque liste.
static ZOOM: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3f80_0000);

pub fn zoom() -> f32 {
    f32::from_bits(ZOOM.load(std::sync::atomic::Ordering::Relaxed))
}

fn set_zoom(z: f32) {
    ZOOM.store(z.to_bits(), std::sync::atomic::Ordering::Relaxed);
}

fn row() -> f32 {
    ROW_BASE * zoom()
}

pub fn entry_icon(e: &Entry) -> Icon {
    if e.is_dir {
        Icon::Folder
    } else if e.is_image() {
        Icon::Image
    } else if e.extension() == "zip" {
        Icon::Archive
    } else {
        Icon::File
    }
}

fn clipped(ui: &Ui, clip: Rect, pos: egui::Pos2, align: Align2, s: &str, color: Color32) {
    let p = ui.painter().with_clip_rect(clip.intersect(ui.clip_rect()));
    theme::text(&p, pos, align, s, 12.0 * zoom(), color);
}

pub fn draw_pane(app: &mut App, ui: &mut Ui, rect: Rect, side: usize) {
    let source = app.active == side;
    let single = app.layout == crate::app::Layout::Single;
    let header = Rect::from_min_size(rect.min, vec2(rect.width(), 26.0));
    let status = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 22.0), rect.max);
    let tabs = Rect::from_min_max(pos2(rect.left(), status.top() - 25.0), pos2(rect.right(), status.top()));
    let body = Rect::from_min_max(pos2(rect.left(), header.bottom()), pos2(rect.right(), tabs.top()));

    // Un clic n'importe où dans le panneau le rend « source ».
    if ui.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| rect.contains(p)))
        && app.dialog.is_none()
    {
        app.active = side;
    }

    set_zoom(1.0);
    draw_header(app, ui, header, side, source, single);
    // Un dossier peut avoir ses propres colonnes.
    let folder = app.panes[side].tab().path.clone();
    app.folder_columns.begin(&mut app.columns, &folder);
    draw_body(app, ui, body, side, source);
    if app.folder_columns.end(&mut app.columns, &folder) {
        app.save_config();
    }
    set_zoom(1.0);
    // Fichiers lâchés dans le vide de la liste. Vu APRÈS les lignes : un dossier sous la souris
    // les prend en premier (sinon le fond les attraperait et rien ne se passerait).
    if let Some(back) = ui.ctx().read_response(Id::new(("body", side))) {
        if let Some(files) = back.dnd_release_payload::<Vec<PathBuf>>() {
            let folder = app.panes[side].tab().path.clone();
            app.drop_files(&files, &folder, ui.input(|i| i.modifiers.shift));
        }
    }
    draw_tabs(app, ui, tabs, side, source);
    draw_status(app, ui, status, side);
    ui.painter().rect_stroke(rect, 0.0, Stroke::new(1.0_f32, theme::border()), StrokeKind::Inside);
}

fn draw_header(app: &mut App, ui: &mut Ui, r: Rect, side: usize, source: bool, single: bool) {
    let bar = if source { theme::src_bar() } else { theme::dst_bar() };
    ui.painter().rect_filled(r, 0.0, bar);
    let (can_back, can_forward, path) = {
        let t = app.panes[side].tab();
        (t.can_back(), t.can_forward(), t.path.clone())
    };
    let mut x = r.left() + 2.0;
    let buttons = [
        (Icon::Back, can_back, tr("Précédent (Alt+←)"), Cmd::Back),
        (Icon::Forward, can_forward, tr("Suivant (Alt+→)"), Cmd::Forward),
        (Icon::Up, path.parent().is_some() && !crate::fs::is_trash(&path) && !vfs::is_listing(&path) && !vfs::is_ftp_root(&path), tr("Dossier parent (Retour arrière)"), Cmd::Up),
        (Icon::Refresh, true, tr("Actualiser (F5)"), Cmd::Refresh),
        (Icon::Home, true, tr("Dossier personnel"), Cmd::Home),
    ];
    for (kind, enabled, tip, cmd) in buttons {
        let br = Rect::from_min_size(pos2(x, r.top() + 1.0), vec2(23.0, 24.0));
        let resp = ui.interact(br, Id::new(("nav", side, tip)), Sense::click()).on_hover_text(tip);
        if enabled && resp.hovered() {
            ui.painter().rect_filled(br, 2.0, theme::overlay(28));
        }
        let ink = if enabled { theme::text_color() } else { theme::overlay(70) };
        icon(ui.painter(), Rect::from_center_size(br.center(), vec2(13.0, 13.0)), kind, ink);
        if enabled && resp.clicked() {
            app.run(cmd, side);
        }
        x += 24.0;
    }

    // Bouton de droite : fermer le second panneau, ou le rouvrir.
    let close = Rect::from_min_size(pos2(r.right() - 24.0, r.top() + 1.0), vec2(22.0, 24.0));
    let resp = ui
        .interact(close, Id::new(("close", side)), Sense::click())
        .on_hover_text(if single { tr("Afficher deux panneaux") } else { tr("Fermer ce panneau") });
    icon(ui.painter(), close.shrink2(vec2(5.0, 6.0)), if single { Icon::SplitV } else { Icon::Close }, theme::text_color());
    if resp.clicked() {
        app.toggle_dual(side);
    }

    let field = Rect::from_min_max(pos2(x + 4.0, r.top() + 2.0), pos2(close.left() - 4.0, r.bottom() - 2.0));
    if app.panes[side].path_edit.is_some() {
        let mut text = app.panes[side].path_edit.clone().unwrap_or_default();
        let out = ui.put(field, egui::TextEdit::singleline(&mut text).id(Id::new(("path", side))));
        if out.lost_focus() {
            app.panes[side].path_edit = None;
            if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                app.goto_text(side, &text);
            }
        } else {
            out.request_focus();
            app.panes[side].path_edit = Some(text);
        }
        return;
    }
    let back = ui.interact(field, Id::new(("crumbbg", side)), Sense::click()).on_hover_cursor(CursorIcon::Text);
    if back.clicked() {
        app.panes[side].path_edit = Some(vfs::display(&path));
    }
    icon(ui.painter(), Rect::from_min_size(pos2(field.left() + 2.0, field.top() + 3.0), vec2(15.0, 15.0)), Icon::Drive, theme::text_color());

    // Fil d'Ariane ; les premiers niveaux sont masqués si la place manque.
    let mut parts: Vec<&Path> = path.ancestors().collect();
    parts.reverse();
    parts.retain(|p| !p.as_os_str().is_empty() && p.as_os_str() != vfs::FTP_ROOT && p.as_os_str() != crate::phone::ROOT && p.as_os_str() != vfs::VIEW_ROOT);
    let label = |p: &Path| match p.file_name() {
        _ if crate::fs::is_trash(p) => tr("Corbeille").into(),
        _ if vfs::is_computer(p) => tr("Ce PC").into(),
        _ if vfs::is_view(p) => vfs::view_title(p),
        _ if vfs::is_ftp_root(p) => vfs::display(p).trim_end_matches('/').to_string(),
        Some(n) => n.to_string_lossy().into_owned(),
        None => p.display().to_string().trim_end_matches('\\').to_string(),
    };
    let widths: Vec<f32> = parts
        .iter()
        .map(|p| {
            ui.painter().layout_no_wrap(label(p), egui::FontId::proportional(12.0), theme::text_color()).size().x + 22.0
        })
        .collect();
    let mut first = 0;
    while first + 1 < parts.len() && widths[first..].iter().sum::<f32>() > field.width() - 60.0 {
        first += 1;
    }
    let mut x = field.left() + 22.0;
    theme::chevron(ui.painter(), pos2(x + 4.0, field.center().y), false, theme::text_color());
    x += 14.0;
    for i in first..parts.len() {
        let cr = Rect::from_min_size(pos2(x, field.top()), vec2((widths[i] - 14.0).min(field.right() - x), field.height()));
        if cr.width() <= 0.0 {
            break;
        }
        let resp = ui.interact(cr, Id::new(("crumb", side, i)), Sense::click());
        if resp.hovered() {
            ui.painter().rect_filled(cr, 2.0, theme::overlay(28));
        }
        clipped(ui, cr, pos2(cr.left() + 4.0, cr.center().y), Align2::LEFT_CENTER, &label(parts[i]), theme::text_color());
        if resp.clicked() {
            app.panes[side].tab_mut().navigate(parts[i].to_path_buf());
        }
        x = cr.right() + 7.0;
        theme::chevron(ui.painter(), pos2(x, field.center().y), false, theme::text_color());
        x += 9.0;
    }
}

/// Colonnes affichées avec leur largeur du moment.
struct Cols {
    list: Vec<(Column, f32)>,
    total: f32,
    /// Largeur des colonnes ; au-delà, la zone est vide.
    sum: f32,
}

fn layout_columns(app: &App, width: f32) -> Cols {
    let others = app.columns.others();
    let z = zoom();
    let others_width: f32 = others.iter().map(|c| app.columns.width(*c) * z).sum();
    // Sans largeur choisie, le nom a une largeur de départ ; le reste de la ligne reste vide,
    // et le bord de la dernière colonne se tire comme les autres.
    let name = app.columns.name_width.map(|w| w * z).unwrap_or((width - others_width - 60.0).clamp(120.0 * z, 320.0 * z));
    let mut list = vec![(Column::Name, name)];
    list.extend(others.iter().map(|c| (*c, app.columns.width(*c) * z)));
    let sum: f32 = list.iter().map(|c| c.1).sum();
    let total = sum.max(width);
    Cols { list, total, sum }
}

fn draw_body(app: &mut App, ui: &mut Ui, body: Rect, side: usize, source: bool) {
    let bg = if source { theme::src_bg() } else { theme::dst_bg() };
    ui.painter().rect_filled(body, 0.0, bg);
    let opts = app.options;
    app.panes[side].tab_mut().rebuild(opts);

    let filter_h = if app.panes[side].tab().filter.is_empty() { 0.0 } else { 24.0 };
    let body = Rect::from_min_max(body.min, pos2(body.right(), body.bottom() - filter_h));
    if filter_h > 0.0 {
        let fr = Rect::from_min_size(pos2(body.left(), body.bottom()), vec2(body.width(), filter_h));
        ui.painter().rect_filled(fr, 0.0, theme::chrome());
        let t = app.panes[side].tab();
        let msg = tf!("Filtre : {}   ({} élément(s)) — Échap pour effacer", t.filter, t.rows.len());
        clipped(ui, fr, pos2(fr.left() + 8.0, fr.center().y), Align2::LEFT_CENTER, &msg, theme::text_color());
    }

    // Fond : désélection, menu et dépôt de fichiers.
    let back = ui.interact(body, Id::new(("body", side)), Sense::click());
    if back.clicked() {
        app.panes[side].tab_mut().selected.clear();
    }
    let in_trash = app.panes[side].tab().in_trash();
    if in_trash {
        if back.secondary_clicked() {
            app.active = side;
            let target = Target::Paths(vec![crate::fs::TRASH_SHELL_NAME.into()]);
            let refresh = vec![Some((tr("Actualiser").to_string(), crate::tree::Action::Refresh))];
            app.shell_menu(ui.ctx(), target, refresh);
        }
    } else if cfg!(windows) && !app.panes[side].tab().is_virtual() {
        // Un dossier du disque : le menu de l'Explorateur.
        if back.secondary_clicked() {
            app.folder_menu(ui.ctx(), side);
        }
    } else {
        back.context_menu(|ui| app.background_menu(ui, side));
    }
    let folder = app.panes[side].tab().path.clone();
    app.drop_zones.push((body, folder.clone()));

    let mut ui_body = ui.new_child(UiBuilder::new().max_rect(body.shrink(1.0)).id_salt(("list", side)));
    ui_body.set_clip_rect(body);
    let ui = &mut ui_body;

    if app.panes[side].tab().loading() {
        theme::text(ui.painter(), body.center(), Align2::CENTER_CENTER, tr("Connexion au serveur…"), 13.0, theme::dim());
        return;
    }
    if let Some(err) = app.panes[side].tab().error.clone() {
        let r = theme::text(ui.painter(), body.center(), Align2::CENTER_CENTER, &err, 13.0, theme::alert());
        if let (Some((site, _)), Some(fingerprint)) = (vfs::ftp_split(&folder), crate::sftp::unknown_fingerprint(&err)) {
            // Première connexion SFTP : la personne confirme qu'il s'agit bien de son serveur.
            let button = Rect::from_center_size(pos2(body.center().x, r.bottom() + 22.0), vec2(220.0, 24.0));
            if ui.put(button, egui::Button::new(tr("Faire confiance à ce serveur"))).clicked() {
                match crate::sftp::trust(&site, fingerprint) {
                    Ok(()) => app.panes[side].tab_mut().reload(),
                    Err(e) => app.say(e),
                }
            }
        } else if let Some((site, _)) = vfs::ftp_split(&folder) {
            let button = Rect::from_center_size(pos2(body.center().x, r.bottom() + 22.0), vec2(160.0, 24.0));
            if ui.put(button, egui::Button::new(tr("Saisir les identifiants"))).clicked() {
                crate::ftp::forget(&site);
                app.ask_login(side, site);
            }
        }
        return;
    }
    match app.panes[side].tab().view {
        ViewMode::Details => {
            set_zoom(app.zoom[0]);
            draw_details(app, ui, body, side)
        }
        ViewMode::List => {
            set_zoom(app.zoom[1]);
            draw_grid(app, ui, body, side, vec2(230.0, 20.0) * app.zoom[1], false)
        }
        ViewMode::Thumbs => {
            set_zoom(app.zoom[2]);
            draw_grid(app, ui, body, side, vec2(120.0, 118.0) * app.zoom[2], true)
        }
    }
}

fn column_menu(app: &mut App, ui: &mut Ui) {
    ui.set_min_width(200.0);
    let mut own = app.folder_columns.active();
    if ui
        .checkbox(&mut own, tr("Colonnes propres à ce dossier"))
        .on_hover_text(tr("Les colonnes choisies ensuite ne changeront que dans ce dossier"))
        .changed()
    {
        app.folder_columns.wanted = Some(own);
        ui.close_menu();
    }
    ui.separator();
    for (col, _, title) in Column::ALL.iter().filter(|c| c.0 != Column::Name) {
            let title = &crate::i18n::tr(title);
        let mut on = app.columns.is_shown(*col);
        if ui.checkbox(&mut on, *title).changed() {
            app.columns.toggle(*col);
            app.save_config();
        }
    }
    ui.separator();
    let mut sizes = app.show_folder_sizes;
    if ui.checkbox(&mut sizes, tr("Taille des dossiers")).changed() {
        app.toggle_folder_sizes();
    }
    ui.separator();
    if ui.button(tr("Rétablir les colonnes")).clicked() {
        app.columns.reset();
        app.save_config();
        ui.close_menu();
    }
}

fn draw_details(app: &mut App, ui: &mut Ui, body: Rect, side: usize) {
    let c = layout_columns(app, body.width() - 4.0);
    let total = c.total;
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
    egui::ScrollArea::horizontal().id_salt(("h", side)).auto_shrink([false, false]).drag_to_scroll(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let (hr, _) = ui.allocate_exact_size(vec2(total, 23.0), Sense::hover());
        ui.painter().rect_filled(hr, 0.0, theme::chrome());
        let mut x = hr.left();
        for (col, w) in c.list.iter().copied() {
            let cr = Rect::from_min_size(pos2(x, hr.top()), vec2(w, hr.height()));
            let resp = ui.interact(cr, Id::new(("col", side, col.id())), Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(cr, 0.0, theme::hover());
            }
            resp.context_menu(|ui| column_menu(app, ui));
            ui.painter().vline(cr.right() - 1.0, cr.y_range(), Stroke::new(1.0_f32, theme::border()));
            // Les titres sont toujours alignés à gauche de leur case.
            let pos = pos2(cr.left() + 6.0, cr.center().y);
            let painter = ui.painter().with_clip_rect(cr.intersect(ui.clip_rect()));
            let drawn = theme::text(&painter, pos, Align2::LEFT_CENTER, col.title(), 12.0, theme::text_color());
            let t = app.panes[side].tab_mut();
            if t.sort == col {
                let ax = drawn.right() + 14.0;
                let y = cr.center().y;
                let d = if t.reverse { 2.0 } else { -2.0 };
                ui.painter().add(egui::Shape::convex_polygon(
                    vec![pos2(ax - 4.0, y - d), pos2(ax + 4.0, y - d), pos2(ax, y + d)],
                    theme::text_color(),
                    Stroke::NONE,
                ));
            }
            if resp.clicked() && col.sortable() {
                if t.sort == col {
                    t.reverse = !t.reverse;
                } else {
                    t.sort = col;
                    t.reverse = false;
                }
                t.dirty = true;
            }
            // La bordure de droite se tire pour changer la largeur ; double-clic : automatique (nom).
            let grip = Rect::from_min_size(pos2(cr.right() - 4.0, cr.top()), vec2(8.0, cr.height()));
            let drag = ui.interact(grip, Id::new(("grip", side, col.id())), Sense::click_and_drag());
            if drag.hovered() || drag.dragged() {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            }
            if drag.double_clicked() && col == Column::Name {
                app.columns.name_width = None;
            } else if drag.dragged() {
                let dx = drag.drag_delta().x;
                if col == Column::Name {
                    app.columns.name_width = Some(((w + dx) / zoom()).clamp(60.0, 900.0));
                } else {
                    let now = app.columns.width(col);
                    app.columns.set_width(col, now + dx / zoom());
                }
            }
            if drag.drag_stopped() {
                app.save_config();
            }
            x += w;
        }

        let count = app.panes[side].tab().rows.len();
        // Groupée, la liste a des titres en plus : `place[i]` est la ligne de l'élément `i`.
        let grouped = app.panes[side].tab().grouped_lines();
        let mut place: Vec<usize> = Vec::new();
        if let Some(lines) = &grouped {
            place = vec![0; count];
            for (at, line) in lines.iter().enumerate() {
                if let crate::grouping::Line::Item(i) = line {
                    place[*i] = at;
                }
            }
        }
        let line_of = |i: usize| place.get(i).copied().unwrap_or(i);
        let total_lines = grouped.as_ref().map_or(count, Vec::len);
        let mut area = egui::ScrollArea::vertical().id_salt(("v", side)).auto_shrink([false, false]).drag_to_scroll(false);
        let tab = app.panes[side].tab_mut();
        if std::mem::take(&mut tab.scroll_to_focus) {
            if let Some(i) = tab.focus_index() {
                let view = ui.available_height();
                let id = Id::new(("offset", side));
                let offset: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(0.0);
                let y = line_of(i) as f32 * row();
                if y < offset {
                    area = area.vertical_scroll_offset(y);
                } else if y + row() > offset + view {
                    area = area.vertical_scroll_offset(y + row() - view);
                }
            }
        }
        if let Some(y) = marquee::wanted_scroll(app, side) {
            area = area.vertical_scroll_offset(y);
        }
        app.handles.clear();
        let out = area.show_rows(ui, row(), total_lines, |ui, range| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            for at in range {
                let i = match grouped.as_ref().map(|l| l.get(at)) {
                    None => at,
                    Some(Some(crate::grouping::Line::Item(i))) => *i,
                    Some(Some(crate::grouping::Line::Title(title, n))) => {
                        group_title(ui, c.total, title, *n);
                        continue;
                    }
                    Some(None) => break,
                };
                if i >= app.panes[side].tab().rows.len() {
                    break;
                }
                draw_row(app, ui, side, i, &c);
            }
        });
        ui.data_mut(|d| d.insert_temp(Id::new(("offset", side)), out.state.offset.y));
        let view = out.inner_rect.intersect(ui.clip_rect());
        let sum = c.sum;
        let row = |i: usize| Rect::from_min_size(pos2(0.0, line_of(i) as f32 * row()), vec2(sum, row() - 0.5));
        marquee::update(app, ui, side, view, out.state.offset.y, &row);
    });
}

/// `handle` : l'icône et le nom, d'où un glisser emporte le fichier.
/// `name_at` : la place du nom, pour le renommer sur place.
#[allow(clippy::too_many_arguments)]
fn item_events(app: &mut App, ui: &mut Ui, resp: &egui::Response, side: usize, i: usize, e: &Entry, handle: Rect, name_at: Rect) {
    app.handles.push(handle.intersect(ui.clip_rect()));
    let (ctrl, shift) = ui.input(|i| (i.modifiers.command, i.modifiers.shift));
    if resp.clicked() {
        let tab = app.panes[side].tab();
        let alone = !ctrl && !shift && app.active == side && tab.selected.len() == 1 && tab.selected.contains(&e.path);
        let on_name = resp.interact_pointer_pos().is_some_and(|p| handle.contains(p));
        crate::slowrename::clicked(app, ui, e, alone, on_name);
        app.panes[side].tab_mut().click(i, ctrl, shift);
    }
    if resp.double_clicked() {
        crate::slowrename::cancel(app);
        app.open(side, e);
    }
    crate::slowrename::row(app, ui, side, e, name_at);
    if e.is_dir && !vfs::is_virtual_item(&e.path) {
        app.drop_zones.push((resp.rect.intersect(ui.clip_rect()), e.path.clone()));
    }
    if resp.middle_clicked() && e.is_dir {
        app.panes[side].new_tab(e.path.clone());
    }
    if resp.secondary_clicked() {
        app.active = side;
        let tab = app.panes[side].tab_mut();
        if !tab.selected.contains(&e.path) {
            tab.click(i, false, false);
        }
    }
    let in_trash = app.panes[side].tab().in_trash();
    if in_trash {
        if resp.secondary_clicked() {
            app.windows_menu(ui.ctx(), side);
        }
    } else if vfs::is_virtual_item(&e.path) || !cfg!(windows) {
        resp.context_menu(|ui| app.item_menu(ui, side, e));
    } else if resp.secondary_clicked() {
        // Le menu de l'Explorateur de Windows, avec nos commandes en tête.
        app.item_context_menu(ui.ctx(), side);
    }
    let from_handle = ui.input(|i| i.pointer.press_origin()).is_some_and(|p| handle.contains(p));
    // Un disque ou un appareil de « Ce PC » ne se glisse pas.
    let drives = vfs::is_listing(&app.panes[side].tab().path);
    if resp.drag_started_by(egui::PointerButton::Primary) && from_handle && !in_trash && !drives {
        let tab = app.panes[side].tab_mut();
        if !tab.selected.contains(&e.path) {
            tab.click(i, false, false);
        }
        let files: Vec<PathBuf> = tab.selection_roots().into_iter().map(|e| e.path).collect();
        egui::DragAndDrop::set_payload(ui.ctx(), files);
    }
    if e.is_dir && resp.dnd_hover_payload::<Vec<PathBuf>>().is_some() {
        ui.painter().rect_stroke(resp.rect, 1.0, Stroke::new(1.0_f32, theme::accent()), StrokeKind::Inside);
    }
    if let Some(files) = resp.dnd_release_payload::<Vec<PathBuf>>() {
        let target = if e.is_dir { e.path.clone() } else { app.panes[side].tab().path.clone() };
        app.drop_files(&files, &target, shift);
    }
}

/// Texte d'une cellule pour les colonnes qui ne sont pas le nom.
fn cell_text(app: &mut App, ui: &Ui, col: Column, entry: &Entry, size: Option<u64>) -> String {
    match col {
        Column::Name => String::new(),
        Column::Size => match size {
            Some(s) => format_size(s),
            None if app.show_folder_sizes && entry.is_dir && !entry.is_link => tr("calcul…").into(),
            None => String::new(),
        },
        Column::Type => entry.type_name(),
        Column::Modified => format_date(entry.modified),
        Column::Created => format_date(entry.created),
        Column::Accessed => format_date(entry.accessed),
        Column::Extension => entry.extension().to_uppercase(),
        Column::Attributes => entry.attribute_letters(),
        Column::Label => {
            let color = store::labels().get(&entry.path).and_then(|l| l.color);
            color.map(|c| crate::i18n::tr(store::COLORS[c as usize].0).to_string()).unwrap_or_default()
        }
        Column::Note => store::labels().get(&entry.path).map(|l| l.note.replace('\n', " ")).unwrap_or_default(),
        Column::Md5 | Column::Sha1 | Column::Sha256 | Column::Crc32 => {
            use crate::hashing::Algorithm;
            let algorithm = match col {
                Column::Md5 => Algorithm::Md5,
                Column::Sha1 => Algorithm::Sha1,
                Column::Sha256 => Algorithm::Sha256,
                _ => Algorithm::Crc32,
            };
            if vfs::is_virtual_item(&entry.path) {
                return String::new();
            }
            let columns = app.hashes.get_or_insert_with(|| crate::hashcols::HashColumns::new(ui.ctx()));
            columns.value(entry, algorithm)
        }
        Column::Dimensions | Column::Duration => {
            let (name, wanted) = if col == Column::Dimensions {
                ("System.Image.Dimensions", entry.is_image() || crate::preview::is_media_ext(&entry.extension()))
            } else {
                ("System.Media.Duration", crate::preview::is_media_ext(&entry.extension()))
            };
            if entry.is_dir || !wanted || vfs::is_virtual_item(&entry.path) {
                return String::new();
            }
            let known = app.props.contains_key(&(entry.path.clone(), name));
            let value = app.property(&entry.path, name);
            if !known && value.is_none() {
                // Windows est interrogé quelques éléments par image.
                ui.ctx().request_repaint();
            }
            value.unwrap_or_default()
        }
    }
}

fn draw_row(app: &mut App, ui: &mut Ui, side: usize, i: usize, c: &Cols) {
    let (entry, depth, selected, focused, expanded, size, flat_parent) = {
        let t = app.panes[side].tab();
        let row = &t.rows[i];
        let e = row.entry.clone();
        let size = if e.is_dir { t.folder_sizes.get(&e.path).copied() } else { Some(e.size) };
        // Dossier d'origine (corbeille, collection) ou sous-dossier (vue à plat).
        let flat = t.origins.get(&e.path).map(|p| p.display().to_string()).or_else(|| {
            t.flat.then(|| {
                e.path.parent().and_then(|p| p.strip_prefix(&t.path).ok()).map(|p| p.display().to_string()).unwrap_or_default()
            })
        });
        (e.clone(), row.depth, t.selected.contains(&e.path), t.focus.as_ref() == Some(&e.path), t.is_expanded(&e.path), size, flat)
    };
    let tag = store::labels().get(&entry.path).and_then(|l| l.color);
    let (full, _) = ui.allocate_exact_size(vec2(c.total, row()), Sense::hover());
    // Seules les colonnes sont cliquables : la zone vide à droite ne sélectionne rien.
    let r = Rect::from_min_size(full.min, vec2(c.sum, row()));
    let resp = ui.interact(r, ui.id().with(("row", side, i)), Sense::click_and_drag());
    if selected {
        ui.painter().rect_filled(r, 0.0, theme::select());
    } else if resp.hovered() {
        ui.painter().rect_filled(r, 0.0, theme::overlay(14));
    }
    if let Some(color) = tag {
        // Une bande de la couleur de l'étiquette sur le bord gauche.
        let (_, red, green, blue) = store::COLORS[color as usize];
        let band = Rect::from_min_size(r.min, vec2(3.0, row()));
        ui.painter().rect_filled(band, 0.0, Color32::from_rgb(red, green, blue));
    }
    let name_cell = Rect::from_min_size(r.min, vec2(c.list[0].1, row()));
    if focused && app.active == side {
        ui.painter().rect_stroke(name_cell.shrink2(vec2(1.0, 0.0)), 0.0, Stroke::new(1.0_f32, theme::gray(150)), StrokeKind::Inside);
    }
    let z = zoom();
    let indent = depth as f32 * 16.0 * z;
    let chev = Rect::from_min_size(pos2(r.left() + indent, r.top()), vec2(18.0 * z, row()));
    let can_expand = entry.is_dir && !entry.is_link && !app.panes[side].tab().is_virtual();
    if can_expand {
        theme::chevron(ui.painter(), pos2(chev.left() + 8.0 * z, chev.center().y), expanded, theme::dir_text());
    }
    let ink = if entry.hidden { theme::dim() } else { theme::text_color() };
    let ir = Rect::from_min_size(pos2(r.left() + indent + 20.0 * z, r.center().y - 7.5 * z), vec2(15.0 * z, 15.0 * z));
    if !crate::fileicons::draw(ui.painter(), ir.expand(0.5), &entry) {
        icon(ui.painter(), ir, entry_icon(&entry), ink);
    }
    crate::badges::draw(ui.painter(), ir, &entry, app.git_badges);
    // La comparaison des panneaux passe avant les couleurs automatiques.
    let compared = app
        .compare
        .as_ref()
        .filter(|_| depth == 0)
        .and_then(|other| crate::compare::difference(&entry, &other[side]).color());
    let automatic = compared.or_else(|| crate::colorrules::color_for(&app.color_rules, &entry));
    let color = if selected && compared.is_none() {
        theme::text_color()
    } else if let Some(c) = automatic {
        c
    } else if entry.is_dir {
        theme::dir_text()
    } else {
        theme::file_text()
    };
    let y = r.center().y;
    let name = match &flat_parent {
        Some(p) if !p.is_empty() => format!("{}   —   {p}", entry.name),
        _ => entry.name.clone(),
    };
    clipped(ui, name_cell, pos2(r.left() + indent + 39.0 * z, y), Align2::LEFT_CENTER, &name, color);
    let mut x = name_cell.right();
    // Dans « Ce PC », taille, type et date n'ont pas de sens : la jauge du disque prend la place.
    let computer = vfs::is_computer(&app.panes[side].tab().path);
    for (col, w) in c.list.iter().skip(1).copied() {
        if computer {
            break;
        }
        let cell = Rect::from_min_size(pos2(x, r.top()), vec2(w, row()));
        let text = cell_text(app, ui, col, &entry, size);
        let ink = match (col, tag) {
            (Column::Label, Some(t)) => {
                let (_, red, green, blue) = store::COLORS[t as usize];
                Color32::from_rgb(red, green, blue)
            }
            _ => color,
        };
        clipped(ui, cell, pos2(cell.left() + 6.0, y), Align2::LEFT_CENTER, &text, ink);
        x += w;
    }

    // Dans « Ce PC », chaque disque montre sa place libre.
    if computer && entry.path.parent().is_none() {
        disk_gauge(ui, pos2(name_cell.right() + 12.0, r.center().y), &entry.path);
    }

    if can_expand && resp.clicked() && resp.interact_pointer_pos().is_some_and(|p| chev.contains(p)) {
        app.panes[side].tab_mut().toggle_expand(&entry.path);
        return;
    }
    let end = (r.left() + indent + 43.0 * z + text_width(ui, &name)).min(name_cell.right());
    let handle = Rect::from_min_max(pos2(r.left() + indent, r.top()), pos2(end, r.bottom()));
    let name_at = Rect::from_min_max(pos2(r.left() + indent + 35.0 * z, r.top()), pos2(name_cell.right(), r.bottom()));
    item_events(app, ui, &resp, side, i, &entry, handle, name_at);
}

/// Place libre d'un disque, relue au plus toutes les 5 secondes.
fn space_of(drive: &std::path::Path) -> Option<(u64, u64)> {
    type Known = std::collections::HashMap<PathBuf, (std::time::Instant, Option<(u64, u64)>)>;
    static KNOWN: std::sync::Mutex<Option<Known>> = std::sync::Mutex::new(None);
    let mut known = KNOWN.lock().ok()?;
    let known = known.get_or_insert_with(Default::default);
    match known.get(drive) {
        Some((at, space)) if at.elapsed().as_secs() < 5 => *space,
        _ => {
            let space = crate::fs::disk_space(drive);
            known.insert(drive.to_path_buf(), (std::time::Instant::now(), space));
            space
        }
    }
}

/// Jauge « 120 Go libres sur 930 Go » ; rouge quand le disque est presque plein.
fn disk_gauge(ui: &Ui, at: egui::Pos2, drive: &std::path::Path) {
    let Some((free, total)) = space_of(drive).filter(|s| s.1 > 0) else { return };
    let z = zoom();
    let used = 1.0 - free as f32 / total as f32;
    let bar = Rect::from_min_size(pos2(at.x, at.y - 5.0 * z), vec2(140.0 * z, 10.0 * z));
    ui.painter().rect_filled(bar, 2.0, theme::gray(70));
    let fill = if used > 0.9 { theme::alert() } else { theme::accent() };
    ui.painter().rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * used, bar.height())), 2.0, fill);
    let label = tf!("{} libres sur {}", crate::rules::format_size(free), crate::rules::format_size(total));
    theme::text(ui.painter(), pos2(bar.right() + 10.0, at.y), Align2::LEFT_CENTER, &label, 11.5 * z, theme::dim());
}

/// Titre d'un groupe : « Aujourd'hui (3) » suivi d'un trait.
fn group_title(ui: &mut Ui, width: f32, title: &str, count: usize) {
    let (r, _) = ui.allocate_exact_size(vec2(width, row()), Sense::hover());
    let text = format!("{title} ({count})");
    let drawn = theme::text(ui.painter(), pos2(r.left() + 8.0, r.center().y), Align2::LEFT_CENTER, &text, 12.5 * zoom(), theme::accent());
    ui.painter().hline(drawn.right() + 8.0..=r.right() - 4.0, r.center().y, Stroke::new(1.0_f32, theme::border()));
}

fn text_width(ui: &Ui, text: &str) -> f32 {
    ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(12.0 * zoom()), Color32::WHITE).size().x
}

fn draw_grid(app: &mut App, ui: &mut Ui, body: Rect, side: usize, cell: egui::Vec2, thumbs: bool) {
    let cols = ((body.width() - 12.0) / cell.x).floor().max(1.0) as usize;
    app.grid_columns[side] = cols;
    let count = app.panes[side].tab().rows.len();
    let mut area = egui::ScrollArea::vertical().id_salt(("g", side)).auto_shrink([false, false]).drag_to_scroll(false);
    let tab = app.panes[side].tab_mut();
    if std::mem::take(&mut tab.scroll_to_focus) {
        if let Some(i) = tab.focus_index() {
            area = area.vertical_scroll_offset(((i / cols) as f32 * cell.y - body.height() / 2.0).max(0.0));
        }
    }
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
    if let Some(y) = marquee::wanted_scroll(app, side) {
        area = area.vertical_scroll_offset(y);
    }
    app.handles.clear();
    let out = area.show_rows(ui, cell.y, count.div_ceil(cols), |ui, lines| {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        for line in lines {
            ui.horizontal(|ui| {
                for i in line * cols..((line + 1) * cols).min(count) {
                    let Some(row) = app.panes[side].tab().rows.get(i) else { break };
                    let e = row.entry.clone();
                    let t = app.panes[side].tab();
                    let selected = t.selected.contains(&e.path);
                    let (r, resp) = ui.allocate_exact_size(cell, Sense::click_and_drag());
                    if selected {
                        ui.painter().rect_filled(r.shrink(1.0), 2.0, theme::select());
                    } else if resp.hovered() {
                        ui.painter().rect_filled(r.shrink(1.0), 2.0, theme::overlay(14));
                    }
                    let ink = if e.hidden { theme::dim() } else { theme::text_color() };
                    let usual = if e.is_dir { theme::dir_text() } else { theme::file_text() };
                    let compared = app.compare.as_ref().and_then(|other| crate::compare::difference(&e, &other[side]).color());
                    let color = compared.or_else(|| crate::colorrules::color_for(&app.color_rules, &e)).unwrap_or(usual);
                    let z = zoom();
                    if thumbs {
                        let box_ = Rect::from_center_size(pos2(r.center().x, r.top() + 48.0 * z), vec2(88.0, 82.0) * z);
                        let texture = if crate::app::has_thumbnail(&e) { app.thumbnail(ui.ctx(), &e) } else { None };
                        match texture {
                            Some(tex) => {
                                // Une case = un pixel d'image : net, quel que soit le zoom de Windows.
                                let ppp = ui.ctx().pixels_per_point();
                                let s = tex.size_vec2() / ppp;
                                let scale = (box_.width() / s.x).min(box_.height() / s.y).min(1.0);
                                let c = box_.center();
                                let snap = |v: f32| (v * ppp).round() / ppp;
                                let size = s * scale;
                                let ir = Rect::from_min_size(pos2(snap(c.x - size.x / 2.0), snap(c.y - size.y / 2.0)), size);
                                ui.painter().image(tex.id(), ir, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                            }
                            None => {
                                let big = Rect::from_center_size(box_.center(), vec2(64.0, 64.0) * z);
                                if !crate::fileicons::draw(ui.painter(), big, &e) {
                                    icon(ui.painter(), box_.shrink2(vec2(18.0, 15.0) * z), entry_icon(&e), ink);
                                }
                            }
                        }
                        clipped(ui, r.shrink(3.0), pos2(r.center().x.max(r.left()), r.bottom() - 13.0 * z.min(1.4)), Align2::CENTER_CENTER, &e.name, color);
                    } else {
                        let ir = Rect::from_min_size(pos2(r.left() + 6.0, r.center().y - 7.5 * z), vec2(15.0 * z, 15.0 * z));
                        if !crate::fileicons::draw(ui.painter(), ir.expand(0.5), &e) {
                            icon(ui.painter(), ir, entry_icon(&e), ink);
                        }
                        clipped(ui, r.shrink2(vec2(2.0, 0.0)), pos2(r.left() + 26.0 * z, r.center().y), Align2::LEFT_CENTER, &e.name, color);
                    }
                    let corner = if thumbs {
                        Rect::from_center_size(pos2(r.center().x, r.top() + 48.0 * z), vec2(56.0, 56.0) * z)
                    } else {
                        Rect::from_min_size(pos2(r.left() + 6.0, r.center().y - 7.5 * z), vec2(15.0 * z, 15.0 * z))
                    };
                    crate::badges::draw(ui.painter(), corner, &e, app.git_badges);
                    let resp = resp.on_hover_text(&e.name);
                    let handle = if thumbs {
                        r.shrink2(vec2(14.0, 6.0))
                    } else {
                        let end = (r.left() + 30.0 * z + text_width(ui, &e.name)).min(r.right());
                        Rect::from_min_max(r.min, pos2(end, r.bottom()))
                    };
                    let name_at = if thumbs {
                        Rect::from_min_max(pos2(r.left() + 2.0, r.bottom() - 24.0 * z), pos2(r.right() - 2.0, r.bottom()))
                    } else {
                        Rect::from_min_max(pos2(r.left() + 22.0 * z, r.top()), r.max)
                    };
                    item_events(app, ui, &resp, side, i, &e, handle, name_at);
                }
            });
        }
    });
    let item = |i: usize| {
        let at = pos2((i % cols) as f32 * cell.x, (i / cols) as f32 * cell.y);
        Rect::from_min_size(at, cell).shrink(3.0)
    };
    marquee::update(app, ui, side, out.inner_rect.intersect(ui.clip_rect()), out.state.offset.y, &item);
}

fn draw_tabs(app: &mut App, ui: &mut Ui, r: Rect, side: usize, source: bool) {
    ui.painter().rect_filled(r, 0.0, theme::chrome());
    let mut x = r.left() + 2.0;
    let count = app.panes[side].tabs.len();
    let width = ((r.width() - 40.0) / count as f32).min(170.0);
    let mut close = None;
    let mut select = None;
    let mut duplicate = None;
    // Un glisser en cours (depuis la liste ou depuis un autre programme) et la position de la souris.
    let inside = egui::DragAndDrop::has_payload_of_type::<Vec<PathBuf>>(ui.ctx());
    let outside = ui.input(|i| !i.raw.hovered_files.is_empty());
    let pointer = if outside {
        let scale = ui.ctx().pixels_per_point();
        crate::winclip::cursor_in_window(app.hwnd).map(|(x, y)| pos2(x / scale, y / scale))
    } else {
        ui.input(|i| i.pointer.latest_pos())
    };
    if outside {
        ui.ctx().request_repaint();
    }
    let mut dropped: Option<(Vec<PathBuf>, PathBuf)> = None;
    for i in 0..count {
        let title = app.panes[side].tabs[i].title();
        let galley = ui.painter().layout_no_wrap(title.clone(), egui::FontId::proportional(12.0), theme::text_color());
        let w = (galley.size().x + 28.0).min(width);
        let tr = Rect::from_min_size(pos2(x, r.top() + 1.0), vec2(w, r.height() - 2.0));
        let active = app.panes[side].active == i;
        let resp = ui.interact(tr, Id::new(("tab", side, i)), Sense::click()).on_hover_text(vfs::display(&app.panes[side].tabs[i].path));
        let fill = if active {
            if source { theme::src_bar() } else { theme::dst_bar() }
        } else if resp.hovered() {
            theme::hover()
        } else {
            theme::gray(40)
        };
        ui.painter().rect_filled(tr, 3.0, fill);
        // Un fichier glissé sur l'onglet l'ouvre après un court instant ; on peut aussi l'y lâcher.
        let over = (inside || outside) && pointer.is_some_and(|p| tr.contains(p));
        let timer = Id::new(("tab-drag", side, i));
        if over {
            let path = app.panes[side].tabs[i].path.clone();
            app.drop_zones.push((tr, path.clone()));
            ui.painter().rect_stroke(tr, 3.0, Stroke::new(1.5_f32, theme::accent()), StrokeKind::Inside);
            let now = ui.input(|i| i.time);
            let since = ui.data_mut(|d| *d.get_temp_mut_or(timer, now));
            if now - since >= SPRING_DELAY && !active {
                select = Some(i);
            }
            ui.ctx().request_repaint();
            if let Some(files) = resp.dnd_release_payload::<Vec<PathBuf>>() {
                dropped = Some((files.to_vec(), path));
            }
        } else {
            ui.data_mut(|d| d.remove_temp::<f64>(timer));
        }
        let ir = Rect::from_min_size(pos2(tr.left() + 5.0, tr.top() + 4.0), vec2(14.0, 14.0));
        if !crate::known::draw(ui.painter(), ir.expand(1.0), &app.panes[side].tabs[i].path, false) {
            icon(ui.painter(), ir, Icon::Folder, theme::text_color());
        }
        clipped(ui, tr.shrink2(vec2(2.0, 0.0)), pos2(tr.left() + 23.0, tr.center().y), Align2::LEFT_CENTER, &title, theme::text_color());
        if resp.clicked() {
            select = Some(i);
        }
        if resp.middle_clicked() {
            close = Some(i);
        }
        resp.context_menu(|ui| {
            if ui.button(crate::i18n::tr("Dupliquer l'onglet")).clicked() {
                duplicate = Some(i);
                ui.close_menu();
            }
            if ui.add_enabled(count > 1, egui::Button::new(crate::i18n::tr("Fermer l'onglet"))).clicked() {
                close = Some(i);
                ui.close_menu();
            }
        });
        x = tr.right() + 3.0;
    }
    let plus = Rect::from_min_size(pos2(x, r.top() + 1.0), vec2(22.0, r.height() - 2.0));
    let resp = ui.interact(plus, Id::new(("plus", side)), Sense::click()).on_hover_text(tr("Nouvel onglet (Ctrl+T)"));
    if resp.hovered() {
        ui.painter().rect_filled(plus, 3.0, theme::hover());
    }
    icon(ui.painter(), Rect::from_center_size(plus.center(), vec2(13.0, 13.0)), Icon::Plus, theme::text_color());
    let pane = &mut app.panes[side];
    if resp.clicked() {
        pane.new_tab(pane.tab().path.clone());
    }
    if let Some(i) = select {
        pane.active = i;
        pane.tab_mut().check_changed();
    }
    if let Some(i) = duplicate {
        pane.new_tab(pane.tabs[i].path.clone());
    }
    if let Some(i) = close {
        pane.close_tab(i);
    }
    if let Some((files, dest)) = dropped {
        let shift = ui.input(|i| i.modifiers.shift);
        app.drop_files(&files, &dest, shift);
    }
}

/// Temps de survol, en secondes, avant qu'un onglet s'ouvre sous un fichier glissé.
const SPRING_DELAY: f64 = 0.5;

fn draw_status(app: &mut App, ui: &mut Ui, r: Rect, side: usize) {
    ui.painter().rect_filled(r, 0.0, theme::chrome());
    ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0_f32, theme::border()));
    let s = app.panes[side].tab().status(app.options);
    let y = r.center().y;
    let p = ui.painter().with_clip_rect(r);
    let sep = |x: f32| p.vline(x, r.shrink(3.0).y_range(), Stroke::new(1.0_f32, theme::border()));
    let mut x = r.left() + 3.0;
    for (kind, label) in [
        (Icon::Folder, format!("{} / {}", s.sel_dirs, s.dirs)),
        (Icon::File, format!("{} / {}", s.sel_files, s.files)),
    ] {
        icon(&p, Rect::from_min_size(pos2(x, y - 8.0), vec2(15.0, 15.0)), kind, theme::text_color());
        x = theme::text(&p, pos2(x + 20.0, y), Align2::LEFT_CENTER, &label, 12.0, theme::text_color()).right() + 12.0;
        sep(x - 6.0);
    }
    // Types des fichiers sélectionnés : « 1 ohk, 1 py ».
    for (i, (ext, count)) in s.exts.iter().take(4).enumerate() {
        if i > 0 {
            x = theme::text(&p, pos2(x - 2.0, y), Align2::LEFT_CENTER, ",", 12.0, theme::text_color()).right() + 4.0;
        }
        let galley = p.layout_no_wrap(format!("{count} {ext}"), egui::FontId::proportional(12.0), theme::text_color());
        let chip = Rect::from_min_size(pos2(x, y - 8.0), vec2(galley.size().x + 8.0, 16.0));
        p.rect_filled(chip, 1.0, Color32::from_rgb(46, 104, 22));
        theme::text(&p, chip.center(), Align2::CENTER_CENTER, &format!("{count} {ext}"), 12.0, Color32::WHITE);
        x = chip.right() + 6.0;
    }
    if s.exts.len() > 4 {
        x = theme::text(&p, pos2(x, y), Align2::LEFT_CENTER, "…", 12.0, theme::text_color()).right() + 6.0;
    }
    if !s.exts.is_empty() {
        sep(x);
        x += 6.0;
    }
    if s.hidden > 0 {
        // Rouge : des éléments sont cachés ; clic : tout s'affiche et la pastille devient verte « Tout ».
        let (label, color, tip) = if s.show_hidden {
            (tr("Tout").to_string(), Color32::from_rgb(90, 200, 70), tr("Tout est affiché : cliquer pour recacher les éléments cachés"))
        } else {
            (tf!("{} caché(s)", s.hidden), theme::alert(), tr("Afficher les éléments cachés"))
        };
        let hr = theme::text(&p, pos2(x, y), Align2::LEFT_CENTER, &label, 12.0, color);
        if ui.interact(hr.expand(3.0), Id::new(("hidden", side)), Sense::click()).on_hover_text(tip).clicked() {
            app.run(Cmd::ToggleHidden, side);
        }
        x = hr.right() + 12.0;
        sep(x - 6.0);
    }
    let sizes = format!("{} / {}", format_size(s.sel_bytes), format_size(s.bytes));
    let font = egui::FontId::proportional(12.0);
    let sizes_w = p.layout_no_wrap(sizes.clone(), font.clone(), theme::text_color()).size().x;
    let space = app.space(side);
    let Some((free, total)) = space else {
        theme::text(&p, pos2(x, y), Align2::LEFT_CENTER, &sizes, 12.0, theme::text_color());
        return;
    };
    // Bloc de droite : séparateur, « i », espace libre, jauge. Quand la place manque, le texte
    // des tailles disparaît d'abord, puis le bloc se colle à ce qui précède et sa jauge rétrécit.
    let free_text = format_size(free);
    let free_w = p.layout_no_wrap(free_text.clone(), font, theme::text_color()).size().x;
    let full_bar = 48.0;
    let head = 7.0 + 15.0 + 7.0; // séparateur + icône + écarts
    let block_w = head + free_w + 6.0 + full_bar + 4.0;
    let right_aligned = r.right() - block_w - 8.0 >= x + sizes_w;
    // Sans place pour les tailles, le bloc se colle au séparateur déjà tracé : une seule barre.
    let (start, bar_w) = if right_aligned {
        (r.right() - block_w, full_bar)
    } else {
        let start = x - 6.0;
        (start, (r.right() - (start + head + free_w + 6.0) - 4.0).clamp(6.0, full_bar))
    };
    if right_aligned {
        theme::text(&p, pos2(x, y), Align2::LEFT_CENTER, &sizes, 12.0, theme::text_color());
        sep(start);
    }
    let info = Rect::from_min_size(pos2(start + 7.0, y - 8.0), vec2(15.0, 15.0));
    icon(&p, info, Icon::Info, theme::text_color());
    let tx = info.right() + 7.0;
    theme::text(&p, pos2(tx, y), Align2::LEFT_CENTER, &free_text, 12.0, theme::text_color());
    let bar = Rect::from_min_size(pos2(tx + free_w + 6.0, y - 6.0), vec2(bar_w, 12.0));
    p.rect_filled(bar, 0.0, theme::gray(70));
    let used = 1.0 - free as f32 / total.max(1) as f32;
    p.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * used, bar.height())), 0.0, theme::accent());
}
