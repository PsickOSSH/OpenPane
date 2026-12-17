//! Fenêtres Recherche, Doublons, Synchronisation, Diaporama et calculs en arrière-plan.

use crate::i18n::tr;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::Instant;

use eframe::egui::{self, Color32, Key, RichText, Ui};

use crate::app::App;
use crate::dialogs::Dialog;
use crate::fs::{tree_size, Entry};
use crate::ops::{Job, Pair};
use crate::rules::{format_date, format_size};
use crate::scan::{self, Action, Compare, DupeMode, DupeSpec, FindSpec, SyncItem, SyncSpec};
use crate::theme;

pub const SLIDE_SECONDS: u64 = 5;

/// Calcul en arrière-plan, arrêté quand on l'abandonne.
struct Task<T> {
    result: Receiver<T>,
    stop: Arc<AtomicBool>,
}

impl<T: Send + 'static> Task<T> {
    fn run(ctx: Option<egui::Context>, work: impl FnOnce(&dyn Fn() -> bool) -> T + Send + 'static) -> Task<T> {
        let (tx, result) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        std::thread::spawn(move || {
            let value = work(&|| flag.load(Ordering::Relaxed));
            let _ = tx.send(value);
            if let Some(c) = ctx {
                c.request_repaint();
            }
        });
        Task { result, stop }
    }
}

impl<T> Drop for Task<T> {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn poll<T>(task: &mut Option<Task<T>>) -> Option<T> {
    let value = task.as_ref()?.result.try_recv().ok()?;
    *task = None;
    Some(value)
}

struct Find {
    spec: FindSpec,
    results: Option<Vec<Entry>>,
    task: Option<Task<Vec<Entry>>>,
    /// Interroger d'abord l'index de Windows.
    instant: bool,
    /// Les résultats affichés viennent de l'index.
    from_index: Arc<AtomicBool>,
}

struct Dupes {
    spec: DupeSpec,
    groups: Option<Vec<Vec<Entry>>>,
    marked: HashSet<PathBuf>,
    task: Option<Task<Vec<Vec<Entry>>>>,
}

struct Sync {
    from: String,
    to: String,
    spec: SyncSpec,
    /// Réglages avec lesquels le plan a été calculé.
    plan: Option<(SyncSpec, Vec<SyncItem>)>,
    error: Option<String>,
    task: Option<Task<(SyncSpec, Result<Vec<SyncItem>, String>)>>,
}

struct Slides {
    images: Vec<PathBuf>,
    index: usize,
    playing: bool,
    since: Instant,
    texture: Option<(usize, Option<egui::TextureHandle>)>,
    /// Image en cours de chargement en arrière-plan (la précédente reste affichée).
    loading: Option<(usize, Receiver<Option<egui::ColorImage>>)>,
}

#[derive(Default)]
pub struct Tools {
    find: Option<Find>,
    dupes: Option<Dupes>,
    sync: Option<Sync>,
    slides: Option<Slides>,
    pub hashes: Option<crate::hashwin::HashWindow>,
    sizes: Option<Receiver<(PathBuf, u64)>>,
    props_pending: Option<Vec<Entry>>,
    props_task: Option<Task<(u64, u64, u64)>>,
    props: Option<(u64, u64, u64)>,
    pub queued: Option<Job>,
    pub clipboard_text: Option<String>,
}

impl Tools {
    /// Une fenêtre qui capte le clavier est-elle ouverte ?
    pub fn open(&self) -> bool {
        self.find.is_some() || self.dupes.is_some() || self.sync.is_some() || self.slides.is_some() || self.hashes.is_some()
    }

    pub fn open_find(&mut self, root: PathBuf, name: String) {
        self.find = Some(Find {
            spec: FindSpec { root, name, containing: String::new(), recurse: true, hidden: false },
            results: None,
            task: None,
            instant: true,
            from_index: Arc::default(),
        });
    }

    pub fn start_find(&mut self, ctx: &egui::Context) {
        if let Some(f) = &mut self.find {
            let spec = f.spec.clone();
            f.results = None;
            // L'index ne cherche que des noms, dans les sous-dossiers.
            let instant = f.instant && spec.recurse && spec.containing.is_empty();
            let from_index = f.from_index.clone();
            from_index.store(false, Ordering::Relaxed);
            f.task = Some(Task::run(Some(ctx.clone()), move |stop| {
                if instant {
                    if let Some(found) = crate::indexsearch::search(&spec.root, &spec.name, spec.hidden) {
                        from_index.store(true, Ordering::Relaxed);
                        return found;
                    }
                }
                scan::find(&spec, stop)
            }));
        }
    }

    pub fn open_dupes(&mut self, first: PathBuf, second: Option<PathBuf>) {
        let mut roots = vec![first];
        if let Some(s) = second.filter(|s| *s != roots[0]) {
            roots.push(s);
        }
        self.dupes = Some(Dupes {
            spec: DupeSpec { roots, mode: DupeMode::Content, recurse: true, min_size: 1, percent: 100 },
            groups: None,
            marked: HashSet::new(),
            task: None,
        });
    }

    pub fn open_sync(&mut self, from: PathBuf, to: PathBuf) {
        self.sync = Some(Sync {
            from: from.display().to_string(),
            to: to.display().to_string(),
            spec: SyncSpec {
                from,
                to,
                compare: Compare::DateAndSize,
                both_ways: false,
                delete: false,
                recurse: true,
                ignore_seconds: true,
                dst_compensation: false,
                only_existing: false,
                exclude_hidden: false,
            },
            plan: None,
            error: None,
            task: None,
        });
    }

    pub fn open_slideshow(&mut self, images: Vec<PathBuf>) {
        self.slides = Some(Slides { images, index: 0, playing: true, since: Instant::now(), texture: None, loading: None });
    }

    pub fn folder_sizes(&mut self, dirs: Vec<PathBuf>) {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            for d in dirs {
                let size = tree_size(&d).0;
                if tx.send((d, size)).is_err() {
                    break;
                }
            }
        });
        self.sizes = Some(rx);
    }

    pub fn properties(&mut self, entries: Vec<Entry>) {
        self.props = None;
        self.props_task = None;
        self.props_pending = Some(entries);
    }

    pub fn property_total(&self) -> Option<(u64, u64, u64)> {
        self.props
    }

    pub fn job_finished(&mut self) {
        // Les résultats affichés ne sont plus à jour.
        if let Some(d) = &mut self.dupes {
            if let Some(groups) = &mut d.groups {
                for g in groups.iter_mut() {
                    g.retain(|e| e.path.exists());
                }
                groups.retain(|g| g.len() > 1);
                d.marked.retain(|p| p.exists());
            }
        }
        if let Some(s) = &mut self.sync {
            s.plan = None;
        }
    }
}

pub fn show(app: &mut App, ctx: &egui::Context) {
    // Calculs en cours.
    if let Some(rx) = &app.tools.sizes {
        loop {
            match rx.try_recv() {
                Ok((dir, size)) => {
                    for pane in &mut app.panes {
                        let tab = pane.tab_mut();
                        if tab.rows.iter().any(|r| r.entry.path == dir) {
                            tab.folder_sizes.insert(dir.clone(), size);
                            tab.dirty = true;
                        }
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(200));
                    break;
                }
                Err(_) => {
                    app.tools.sizes = None;
                    break;
                }
            }
        }
    }
    if let Some(entries) = app.tools.props_pending.take() {
        app.tools.props_task = Some(Task::run(Some(ctx.clone()), move |_| {
            entries.iter().fold((0, 0, 0), |acc, e| {
                if e.is_dir {
                    let s = tree_size(&e.path);
                    (acc.0 + s.0, acc.1 + s.1, acc.2 + s.2)
                } else {
                    (acc.0 + e.size, acc.1 + 1, acc.2)
                }
            })
        }));
    }
    if let Some(v) = poll(&mut app.tools.props_task) {
        app.tools.props = Some(v);
    }
    if let Some(window) = app.tools.hashes.as_mut() {
        let mut copy = None;
        let open = crate::hashwin::show(window, ctx, &mut copy);
        if let Some(text) = copy {
            app.tools.clipboard_text = Some(text);
        }
        if !open {
            app.tools.hashes = None;
        }
    }
    find_window(app, ctx);
    dupes_window(app, ctx);
    sync_window(app, ctx);
    slideshow(app, ctx);
}

fn window<'a>(title: &'a str, open: &'a mut bool) -> egui::Window<'a> {
    egui::Window::new(title).open(open).collapsible(false).default_size([780.0, 470.0]).default_pos([320.0, 140.0])
}

/// Montre l'élément dans le panneau actif.
fn reveal(app: &mut App, e: &Entry) {
    if let Some(parent) = e.path.parent() {
        let side = app.active;
        let tab = app.panes[side].tab_mut();
        tab.navigate(parent.to_path_buf());
        tab.rebuild(app.options);
        tab.selected.clear();
        tab.selected.insert(e.path.clone());
        tab.focus = Some(e.path.clone());
        tab.scroll_to_focus = true;
    }
}

fn find_window(app: &mut App, ctx: &egui::Context) {
    let Some(mut f) = app.tools.find.take() else { return };
    if let Some(r) = poll(&mut f.task) {
        f.results = Some(r);
    }
    let mut open = true;
    let mut start = false;
    let mut go = None;
    window(tr("Rechercher"), &mut open).show(ctx, |ui| {
        ui.label(tf!("Dans : {}", f.spec.root.display()));
        egui::Grid::new("find").num_columns(2).show(ui, |ui| {
            ui.label(tr("Nom"));
            let a = ui.add(egui::TextEdit::singleline(&mut f.spec.name).hint_text(crate::theme::example(tr("*.txt, rapport, jpg png…"))).desired_width(360.0));
            ui.end_row();
            ui.label(tr("Contenant le texte"));
            let b = ui.add(egui::TextEdit::singleline(&mut f.spec.containing).desired_width(360.0));
            ui.end_row();
            start |= (a.lost_focus() || b.lost_focus()) && ui.input(|i| i.key_pressed(Key::Enter));
        });
        ui.horizontal(|ui| {
            ui.checkbox(&mut f.spec.recurse, tr("Sous-dossiers"));
            ui.checkbox(&mut f.spec.hidden, tr("Éléments cachés"));
            ui.checkbox(&mut f.instant, tr("Instantanée"))
                .on_hover_text(tr("Utilise l'index de Windows : réponse immédiate, mais seulement dans les dossiers qu'il suit. Décochez pour tout parcourir."));
            if f.task.is_some() {
                ui.spinner();
                if ui.button(tr("Arrêter")).clicked() {
                    f.task = None;
                }
            } else {
                start |= ui.button(tr("Rechercher")).clicked();
            }
        });
        ui.separator();
        if let Some(results) = &f.results {
            ui.label(tf!("{} résultat(s) — double-clic pour montrer dans le panneau", results.len()));
            if f.from_index.load(Ordering::Relaxed) {
                ui.label(RichText::new(tr("Trouvés par l'index de Windows (500 au plus). Il manque quelque chose ? Décochez « Instantanée ».")).color(theme::dim()));
            }
            egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, 18.0, results.len(), |ui, range| {
                for e in &results[range] {
                    let size = if e.is_dir { String::new() } else { format_size(e.size) };
                    let label = format!("{}    {size}    {}", e.path.display(), format_date(e.modified));
                    if ui.add(egui::SelectableLabel::new(false, label)).double_clicked() {
                        go = Some(e.clone());
                    }
                }
            });
        }
    });
    if open {
        app.tools.find = Some(f);
        if start {
            app.tools.start_find(ctx);
        }
        if let Some(e) = go {
            reveal(app, &e);
        }
    }
}

fn dupes_window(app: &mut App, ctx: &egui::Context) {
    let Some(mut d) = app.tools.dupes.take() else { return };
    if let Some(g) = poll(&mut d.task) {
        d.groups = Some(g);
        d.marked.clear();
    }
    let mut open = true;
    let mut delete = false;
    window(tr("Trouver les doublons"), &mut open).show(ctx, |ui| {
        for root in &d.spec.roots {
            ui.label(tf!("Dossier : {}", root.display()));
        }
        ui.horizontal(|ui| {
            ui.radio_value(&mut d.spec.mode, DupeMode::Content, tr("Contenu (MD5)"));
            ui.radio_value(&mut d.spec.mode, DupeMode::Name, tr("Nom"));
            ui.radio_value(&mut d.spec.mode, DupeMode::NameNoExt, tr("Nom sans extension"));
            ui.radio_value(&mut d.spec.mode, DupeMode::Size, tr("Taille"));
        });
        ui.horizontal(|ui| {
            ui.checkbox(&mut d.spec.recurse, tr("Sous-dossiers"));
            ui.label(tr("Taille minimale (octets)"));
            ui.add(egui::DragValue::new(&mut d.spec.min_size).speed(100));
            ui.add_enabled(
                d.spec.mode == DupeMode::Content,
                egui::Slider::new(&mut d.spec.percent, 1..=100).text(tr("% du fichier lu")),
            );
        });
        ui.horizontal(|ui| {
            if d.task.is_some() {
                ui.spinner();
                if ui.button(tr("Arrêter")).clicked() {
                    d.task = None;
                }
            } else if ui.button(tr("Chercher")).clicked() {
                let spec = d.spec.clone();
                d.groups = None;
                d.task = Some(Task::run(Some(ui.ctx().clone()), move |stop| scan::duplicates(&spec, stop)));
            }
            if let Some(groups) = &d.groups {
                if ui.button(tr("Cocher tout sauf le premier")).clicked() {
                    d.marked = groups.iter().flat_map(|g| g.iter().skip(1).map(|e| e.path.clone())).collect();
                }
                let n = d.marked.len();
                delete = ui.add_enabled(n > 0, egui::Button::new(tf!("Supprimer {n} coché(s)…"))).clicked();
            }
        });
        ui.separator();
        if let Some(groups) = &d.groups {
            ui.label(tf!("{} groupe(s) de doublons", groups.len()));
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                for (i, g) in groups.iter().enumerate().take(500) {
                    ui.label(RichText::new(tf!("Groupe {} — {}", i + 1, format_size(g[0].size))).strong());
                    for e in g {
                        let mut on = d.marked.contains(&e.path);
                        if ui.checkbox(&mut on, e.path.display().to_string()).changed() {
                            if on {
                                d.marked.insert(e.path.clone());
                            } else {
                                d.marked.remove(&e.path);
                            }
                        }
                    }
                }
            });
        }
    });
    if delete {
        // Toujours vers la corbeille, après confirmation.
        app.dialog = Some(Dialog::ConfirmDelete { files: d.marked.iter().cloned().collect(), permanent: false });
    }
    if open {
        app.tools.dupes = Some(d);
    }
}

fn sync_jobs(spec: &SyncSpec, plan: &[SyncItem]) -> (Vec<Pair>, Vec<PathBuf>) {
    let mut copies = Vec::new();
    let mut deletes = Vec::new();
    for item in plan.iter().filter(|i| i.enabled) {
        let (a, b) = (spec.from.join(&item.rel), spec.to.join(&item.rel));
        match item.action {
            Action::CopyRight => copies.push(Pair { from: a, to: b }),
            Action::CopyLeft => copies.push(Pair { from: b, to: a }),
            Action::DeleteRight => deletes.push(b),
        }
    }
    (copies, deletes)
}

fn same_settings(a: &SyncSpec, b: &SyncSpec) -> bool {
    a.from == b.from
        && a.to == b.to
        && a.compare == b.compare
        && a.both_ways == b.both_ways
        && a.delete == b.delete
        && a.recurse == b.recurse
        && a.ignore_seconds == b.ignore_seconds
        && a.dst_compensation == b.dst_compensation
        && a.only_existing == b.only_existing
        && a.exclude_hidden == b.exclude_hidden
}

fn sync_options(ui: &mut Ui, s: &mut Sync) {
    egui::Grid::new("syncpaths").num_columns(2).show(ui, |ui| {
        ui.label(tr("De"));
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut s.from).desired_width(440.0));
            crate::picker::browse_button(ui, "sync-from", &mut s.from, None);
        });
        ui.end_row();
        ui.label(tr("Vers"));
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut s.to).desired_width(440.0));
            crate::picker::browse_button(ui, "sync-to", &mut s.to, None);
        });
        ui.end_row();
    });
    s.spec.from = PathBuf::from(s.from.trim());
    s.spec.to = PathBuf::from(s.to.trim());
    ui.horizontal(|ui| {
        ui.label(tr("Comparer :"));
        for (c, label) in [
            (Compare::DateAndSize, tr("date et taille")),
            (Compare::Newer, tr("plus récent")),
            (Compare::Size, tr("taille")),
            (Compare::Content, tr("contenu")),
            (Compare::NameOnly, tr("nom seul")),
        ] {
            ui.radio_value(&mut s.spec.compare, c, label);
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut s.spec.recurse, tr("Sous-dossiers"));
        ui.checkbox(&mut s.spec.both_ways, tr("Dans les deux sens"));
        ui.add_enabled(!s.spec.both_ways, egui::Checkbox::new(&mut s.spec.delete, tr("Supprimer en trop dans « Vers »")));
        ui.checkbox(&mut s.spec.only_existing, tr("Fichiers existants seulement"));
        ui.checkbox(&mut s.spec.ignore_seconds, tr("Ignorer les secondes"));
        ui.checkbox(&mut s.spec.dst_compensation, tr("Compenser l'heure d'été"));
        ui.checkbox(&mut s.spec.exclude_hidden, tr("Exclure les cachés"));
    });
}

fn sync_window(app: &mut App, ctx: &egui::Context) {
    let Some(mut s) = app.tools.sync.take() else { return };
    if let Some((spec, result)) = poll(&mut s.task) {
        match result {
            Ok(plan) => s.plan = Some((spec, plan)),
            Err(e) => s.error = Some(e),
        }
    }
    let mut open = true;
    let mut run = None;
    window(tr("Synchroniser"), &mut open).show(ctx, |ui| {
        sync_options(ui, &mut s);
        // Un plan calculé avec d'autres réglages n'est jamais exécuté.
        if s.plan.as_ref().is_some_and(|(spec, _)| !same_settings(spec, &s.spec)) {
            s.plan = None;
        }
        ui.horizontal(|ui| {
            if s.task.is_some() {
                ui.spinner();
                if ui.button(tr("Arrêter")).clicked() {
                    s.task = None;
                }
            } else if ui.button(tr("Comparer")).clicked() {
                let spec = s.spec.clone();
                s.plan = None;
                s.error = None;
                s.task = Some(Task::run(Some(ui.ctx().clone()), move |stop| {
                    let result = scan::compare_trees(&spec, stop);
                    (spec, result)
                }));
            }
            if let Some((spec, plan)) = &s.plan {
                let n = plan.iter().filter(|i| i.enabled).count();
                if ui.add_enabled(n > 0, egui::Button::new(tf!("Synchroniser {n} élément(s)"))).clicked() {
                    run = Some(sync_jobs(spec, plan));
                }
            }
        });
        if let Some(e) = &s.error {
            ui.colored_label(theme::alert(), e);
        }
        ui.separator();
        if let Some((_, plan)) = &mut s.plan {
            if plan.is_empty() {
                ui.label(tr("Les dossiers sont déjà identiques."));
            }
            egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, 20.0, plan.len(), |ui, range| {
                for item in &mut plan[range] {
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut item.enabled, "");
                        let (label, color) = match item.action {
                            Action::CopyRight => (tr("copier  De → Vers"), theme::dir_text()),
                            Action::CopyLeft => (tr("copier  Vers → De"), if theme::is_light() { Color32::from_rgb(25, 120, 50) } else { Color32::from_rgb(90, 190, 110) }),
                            Action::DeleteRight => (tr("supprimer de Vers"), theme::alert()),
                        };
                        ui.colored_label(color, label);
                        ui.label(format!("{}   {}", item.rel.display(), format_size(item.size)));
                    });
                }
            });
        }
    });
    if let Some((copies, deletes)) = run {
        // Les suppressions de la synchronisation passent par la corbeille.
        app.queue(Job::Sync { copies, deletes });
        s.plan = None;
    }
    if open {
        app.tools.sync = Some(s);
    }
}

fn slideshow(app: &mut App, ctx: &egui::Context) {
    let Some(mut s) = app.tools.slides.take() else { return };
    let n = s.images.len();
    let mut close = false;
    if s.playing && s.since.elapsed().as_secs() >= SLIDE_SECONDS {
        s.index = (s.index + 1) % n;
        s.since = Instant::now();
    }
    ctx.input(|i| {
        close = i.key_pressed(Key::Escape);
        if i.key_pressed(Key::ArrowRight) {
            s.index = (s.index + 1) % n;
            s.since = Instant::now();
        }
        if i.key_pressed(Key::ArrowLeft) {
            s.index = (s.index + n - 1) % n;
            s.since = Instant::now();
        }
        if i.key_pressed(Key::Space) {
            s.playing = !s.playing;
            s.since = Instant::now();
        }
    });
    // Les grandes images se chargent à côté : la fenêtre ne se fige pas.
    if let Some((index, receive)) = &s.loading {
        if let Ok(image) = receive.try_recv() {
            let texture = image.map(|i| ctx.load_texture("slide", i, egui::TextureOptions::LINEAR));
            s.texture = Some((*index, texture));
            s.loading = None;
            // Le temps d'affichage commence quand l'image apparaît.
            s.since = Instant::now();
        }
    }
    let wanted = s.index;
    if s.texture.as_ref().is_none_or(|t| t.0 != wanted) {
        if s.loading.as_ref().is_none_or(|l| l.0 != wanted) {
            let scale = ctx.pixels_per_point();
            let screen = ctx.screen_rect().size();
            let (w, h) = ((screen.x * scale) as u32, ((screen.y - 40.0) * scale) as u32);
            let (send, receive) = std::sync::mpsc::channel();
            let (path, repaint) = (s.images[wanted].clone(), ctx.clone());
            std::thread::spawn(move || {
                let _ = send.send(crate::app::decode_image(&path, w, h));
                repaint.request_repaint();
            });
            s.loading = Some((wanted, receive));
        }
        // Pas de passage à la suivante tant que celle-ci n'est pas affichée.
        s.since = Instant::now();
    }
    let screen = ctx.screen_rect();
    egui::Area::new(egui::Id::new("slides")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
        let (r, resp) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
        ui.painter().rect_filled(r, 0.0, Color32::BLACK);
        if let Some((_, Some(tex))) = &s.texture {
            let ppp = ui.ctx().pixels_per_point();
            let size = tex.size_vec2() / ppp;
            let scale = (r.width() / size.x).min((r.height() - 40.0) / size.y);
            let snap = |v: f32| (v * ppp).round() / ppp;
            let shown = size * scale;
            let c = r.center();
            let ir = egui::Rect::from_min_size(egui::pos2(snap(c.x - shown.x / 2.0), snap(c.y - shown.y / 2.0)), shown);
            ui.painter().image(tex.id(), ir, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
        }
        let caption = tf!(
            "{} / {n}   {}   —   ← →  Espace : pause  Échap ou clic : fermer",
            s.index + 1,
            s.images[s.index].display()
        );
        theme::text(ui.painter(), egui::pos2(r.center().x, r.bottom() - 14.0), egui::Align2::CENTER_CENTER, &caption, 12.5, Color32::from_gray(222));
        close |= resp.clicked();
    });
    ctx.request_repaint_after(std::time::Duration::from_millis(300));
    if !close {
        app.tools.slides = Some(s);
    }
}
