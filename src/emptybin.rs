//! « Vider la Corbeille » depuis le Bureau : une petite fenêtre de l'application (question, puis
//! barre de progression) à la place de celles de Windows. Lancée par `openpane --empty-trash`.

use crate::i18n::tr;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use eframe::egui;

use crate::theme;

enum State {
    /// Nombre d'éléments dans la corbeille.
    Ask(usize),
    Working(Receiver<Result<usize, String>>),
    Done(Instant, usize),
    Failed(String),
}

struct Window {
    state: State,
    shot: Option<PathBuf>,
    frames: u32,
}

/// Thème choisi dans l'application (celui de Windows par défaut).
fn saved_theme() -> egui::ThemePreference {
    let config = std::fs::read_to_string(crate::app::config_file()).unwrap_or_default();
    match config.lines().find_map(|l| l.strip_prefix("theme=")) {
        Some("light") => egui::ThemePreference::Light,
        Some("dark") => egui::ThemePreference::Dark,
        _ => egui::ThemePreference::System,
    }
}

pub fn run(shot: Option<PathBuf>) -> eframe::Result<()> {
    let count = trash::os_limited::list().map(|l| l.len()).unwrap_or(0);
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(tr("Vider la corbeille"))
        .with_inner_size([420.0, 150.0])
        .with_resizable(false)
        .with_maximize_button(false)
        .with_minimize_button(false);
    if let Ok(img) = image::load_from_memory(include_bytes!("../assets/app-32.png")) {
        let rgba = img.to_rgba8();
        let (width, height) = rgba.dimensions();
        viewport = viewport.with_icon(egui::IconData { rgba: rgba.into_raw(), width, height });
    }
    if shot.is_some() {
        viewport = viewport.with_active(false);
        if cfg!(windows) {
            viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }
    let options = eframe::NativeOptions { viewport, centered: true, ..Default::default() };
    eframe::run_native(
        tr("Vider la corbeille"),
        options,
        Box::new(move |cc| {
            theme::apply(&cc.egui_ctx);
            cc.egui_ctx.set_theme(saved_theme());
            Ok(Box::new(Window { state: State::Ask(count), shot, frames: 0 }))
        }),
    )
}

impl Window {
    fn start(&mut self, ctx: &egui::Context) {
        let (send, receive) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = send.send(crate::recycle::empty());
            ctx.request_repaint();
        });
        self.state = State::Working(receive);
    }

    /// Mode capture : enregistre l'image de la fenêtre puis quitte, sans rien supprimer.
    fn screenshot(&mut self, ctx: &egui::Context) {
        let Some(path) = &self.shot else { return };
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
            let saved = image::save_buffer(path, &bytes, w as u32, h as u32, image::ExtendedColorType::Rgba8);
            std::process::exit(i32::from(saved.is_err()));
        }
        if self.frames % 120 == 0 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
        if self.frames > 2000 {
            std::process::exit(2);
        }
        ctx.request_repaint();
    }
}

impl eframe::App for Window {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if let State::Working(receive) = &self.state {
            // On ne ferme pas au milieu d'une suppression.
            if ctx.input(|i| i.viewport().close_requested()) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
            if let Ok(result) = receive.try_recv() {
                self.state = match result {
                    Ok(n) => State::Done(Instant::now(), n),
                    Err(e) => State::Failed(e),
                };
            }
        }

        let mut close = false;
        let mut start = false;
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(6.0);
            match &self.state {
                State::Ask(0) => {
                    ui.heading(tr("La corbeille est déjà vide"));
                    ui.add_space(10.0);
                    close |= crate::dialogs::choices(ui, "bin-empty", &[(tr("Fermer"), true)], 0).is_some();
                }
                State::Ask(count) => {
                    ui.heading(tr("Vider la corbeille ?"));
                    let what = if *count == 1 { tr("1 élément sera supprimé").to_string() } else { tf!("{count} éléments seront supprimés") };
                    ui.colored_label(theme::alert(), tf!("{what} définitivement."));
                    let (ok, cancel) = crate::dialogs::careful_buttons(ui, tr("Vider la corbeille"), self.shot.is_none());
                    start = ok;
                    close |= cancel;
                }
                State::Working(_) => {
                    ui.heading(tr("Vidage de la corbeille…"));
                    ui.add_space(14.0);
                    // Windows ne dit pas où il en est : barre animée, sans pourcentage.
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 10.0), egui::Sense::hover());
                    let t = (ui.input(|i| i.time) * 0.8).fract() as f32;
                    let width = rect.width() * 0.3;
                    let left = rect.left() - width + (rect.width() + width) * t;
                    ui.painter().rect_filled(rect, 5.0, ui.visuals().extreme_bg_color);
                    let moving = egui::Rect::from_min_size(egui::pos2(left, rect.top()), egui::vec2(width, rect.height()));
                    ui.painter().rect_filled(moving.intersect(rect), 5.0, theme::accent());
                    ctx.request_repaint();
                }
                State::Done(at, n) => {
                    ui.heading(tr("Corbeille vidée"));
                    ui.label(tf!("{n} élément(s) supprimé(s)."));
                    // La fenêtre se ferme toute seule.
                    close |= at.elapsed() > Duration::from_millis(1500);
                    ctx.request_repaint_after(Duration::from_millis(200));
                }
                State::Failed(e) => {
                    ui.heading(tr("La corbeille n'a pas pu être vidée"));
                    ui.colored_label(theme::alert(), e);
                    ui.add_space(10.0);
                    close |= crate::dialogs::choices(ui, "bin-failed", &[(tr("Fermer"), true)], 0).is_some();
                }
            }
        });

        let working = matches!(self.state, State::Working(_));
        if start {
            self.start(ctx);
        } else if close || (!working && ctx.input(|i| i.key_pressed(egui::Key::Escape))) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        self.screenshot(ctx);
    }
}
