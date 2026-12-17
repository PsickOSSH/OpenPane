//! Volets de droite : aperçu et métadonnées, chargés en arrière-plan.

use crate::i18n::tr;
#[cfg(test)]
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

use eframe::egui::{self, pos2, vec2, Align2, Rect, RichText, Sense, Ui};

use crate::app::App;
use crate::fs::Entry;
use crate::ops::read_head;
use crate::rules::{format_date, format_size, group_digits};
use crate::theme::{self, icon, Icon};
use crate::winmeta::{self, Pixels};

const ARCHIVE_LIMIT: usize = 20_000;

#[derive(PartialEq)]
pub struct ArchiveItem {
    pub name: String,
    pub size: u64,
    pub dir: bool,
}

/// Résultat du chargement, avant création de la texture.
enum Loaded {
    Text(String),
    Picture { pixels: Pixels, play: bool },
    Media,
    Archive { items: Vec<ArchiveItem>, total: usize, size: u64, packed: u64 },
    Pdf { path: PathBuf, pages: u32, first: Pixels },
    /// Texte et images d'un document Word ou LibreOffice.
    Document(Vec<crate::richdoc::Block>),
}

enum Shown {
    Loading,
    Text(String),
    Pdf(Box<crate::docview::Book>),
    Document(Vec<crate::richdoc::Block>),
    /// `source` : image décodée ; `view` : son zoom et sa position.
    Picture { source: Pixels, view: crate::pictureview::PictureView, play: bool },
    Media,
    Archive { items: Vec<ArchiveItem>, total: usize, size: u64, packed: u64 },
}

struct Slot<T> {
    path: Option<PathBuf>,
    pending: Option<Receiver<T>>,
}

impl<T: Send + 'static> Slot<T> {
    fn new() -> Slot<T> {
        Slot { path: None, pending: None }
    }

    /// Relance le chargement quand la sélection change.
    fn follow(&mut self, path: Option<PathBuf>, ctx: &egui::Context, load: fn(&Path) -> T) -> bool {
        if self.path == path {
            return false;
        }
        self.path = path.clone();
        self.pending = path.map(|p| {
            let (send, receive) = channel();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let _ = send.send(load(&p));
                ctx.request_repaint();
            });
            receive
        });
        true
    }

    fn arrived(&mut self) -> Option<T> {
        let value = self.pending.as_ref()?.try_recv().ok()?;
        self.pending = None;
        Some(value)
    }
}

/// Champs de métadonnées en cours de modification dans le volet.
pub struct Edit {
    path: PathBuf,
    /// Tous les fichiers modifiés ensemble (un seul le plus souvent).
    paths: Vec<PathBuf>,
    /// Champs dont la valeur diffère d'un fichier à l'autre.
    mixed: Vec<bool>,
    original: Vec<String>,
    values: Vec<String>,
    errors: Vec<String>,
    std_before: Option<crate::stdprops::Std>,
    std_now: Option<crate::stdprops::Std>,
}

pub struct Panels {
    edit: Option<Edit>,
    /// Lecteur en cours dans le volet : (fichier, lecteur).
    pub video: Option<(PathBuf, crate::video::Video)>,
    /// Le volet d'aperçu a-t-il été dessiné pendant cette image ?
    pub drawn: bool,
    volume: f32,
    preview: Slot<Loaded>,
    shown: Option<Shown>,
    meta: Slot<Vec<(String, String)>>,
    properties: Option<Vec<(String, String)>>,
}

impl Panels {
    pub fn new() -> Panels {
        Panels { edit: None, video: None, drawn: false, volume: 1.0, preview: Slot::new(), shown: None, meta: Slot::new(), properties: None }
    }

    /// Force une relecture (fichiers modifiés).
    pub fn forget(&mut self) {
        self.preview.path = None;
        self.meta.path = None;
    }
}

pub fn is_media_ext(ext: &str) -> bool {
    is_media(ext)
}

fn is_media(ext: &str) -> bool {
    matches!(
        ext,
        "mp4" | "mkv" | "avi" | "mov" | "webm" | "wmv" | "m4v" | "mpg" | "mpeg" | "flv" | "ts" | "3gp" | "mp3" | "flac"
            | "wav" | "ogg" | "m4a" | "aac" | "wma"
    )
}

fn list_archive(path: &Path) -> Result<Loaded, String> {
    let all = crate::archive::list(path)?;
    let total = all.len();
    let size = all.iter().map(|i| i.size).fold(0u64, u64::saturating_add);
    let packed = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let mut items: Vec<ArchiveItem> =
        all.into_iter().take(ARCHIVE_LIMIT).map(|i| ArchiveItem { name: i.name, size: i.size, dir: i.dir }).collect();
    items.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(Loaded::Archive { items, total, size, packed })
}

fn hex_dump(bytes: &[u8]) -> String {
    let mut out = String::new();
    for (i, chunk) in bytes.chunks(8).take(256).enumerate() {
        let hex: Vec<String> = chunk.iter().map(|b| format!("{b:02X}")).collect();
        let text: String = chunk.iter().map(|&b| if (32..127).contains(&b) { b as char } else { '.' }).collect();
        out.push_str(&format!("{:06X}  {:<23}  {text}\n", i * 8, hex.join(" ")));
    }
    out
}

/// Réduit une image avec un filtre de qualité (Lanczos).
pub(crate) fn fit_pixels(source: &Pixels, w: usize, h: usize) -> Pixels {
    let Some(image) = image::RgbaImage::from_raw(source.0 as u32, source.1 as u32, source.2.clone()) else {
        return (source.0, source.1, source.2.clone());
    };
    let small = image::imageops::resize(&image, w as u32, h as u32, image::imageops::FilterType::Lanczos3);
    (small.width() as usize, small.height() as usize, small.into_raw())
}

fn decode_image(path: &Path) -> Option<Pixels> {
    if std::fs::metadata(path).ok()?.len() > 40 * 1024 * 1024 {
        return None;
    }
    let mut reader = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(512 * 1024 * 1024);
    reader.limits(limits);
    let mut img = reader.decode().ok()?;
    // Assez grande pour rester nette quand on zoome ; l'affichage la réduit à la taille voulue.
    if img.width() > 4096 || img.height() > 4096 {
        img = img.resize(4096, 4096, image::imageops::FilterType::Lanczos3);
    }
    let rgba = img.to_rgba8();
    Some((rgba.width() as usize, rgba.height() as usize, rgba.into_raw()))
}

fn load_preview(path: &Path) -> Loaded {
    if crate::vfs::is_ftp(path) || crate::phone::is_phone(path) || crate::vfs::in_archive(path).is_some_and(|a| !a.1.is_empty()) {
        return Loaded::Text(tr("Copiez ou ouvrez ce fichier pour le voir.").into());
    }
    let Some(e) = Entry::stat(path) else { return Loaded::Text(tr("Fichier introuvable").into()) };
    if e.is_dir {
        let n = std::fs::read_dir(path).map(|d| d.count()).unwrap_or(0);
        return Loaded::Text(tf!("Dossier — {n} élément(s)"));
    }
    let ext = e.extension();
    if e.is_image() {
        return match decode_image(path) {
            Some(pixels) => Loaded::Picture { pixels, play: false },
            None => Loaded::Text(tr("Image illisible ou trop grande").into()),
        };
    }
    if crate::vfs::is_archive_name(path) {
        return list_archive(path).unwrap_or_else(Loaded::Text);
    }
    if ext.eq_ignore_ascii_case("pdf") {
        return match crate::docview::pdf_page(path, 0) {
            Ok((pages, first)) => Loaded::Pdf { path: path.to_path_buf(), pages, first },
            Err(message) => Loaded::Text(message),
        };
    }
    if crate::richdoc::is_document(&ext) {
        if let Some(blocks) = crate::richdoc::load(path) {
            return Loaded::Document(blocks);
        }
    }
    if is_media(&ext) {
        return match winmeta::thumbnail(path, 1024) {
            Some(pixels) => Loaded::Picture { pixels, play: true },
            None => Loaded::Media,
        };
    }
    match read_head(path, 32 * 1024) {
        Ok(bytes) if !bytes.contains(&0) => Loaded::Text(String::from_utf8_lossy(&bytes).into_owned()),
        // Fichier binaire : la vignette de Windows s'il en a une.
        Ok(bytes) => match winmeta::thumbnail(path, 1024) {
            Some(pixels) => Loaded::Picture { pixels, play: false },
            None => Loaded::Text(hex_dump(&bytes)),
        },
        Err(err) => Loaded::Text(err.to_string()),
    }
}

fn selected(app: &App) -> Option<PathBuf> {
    let tab = app.panes[app.active].tab();
    tab.focus.clone().filter(|p| tab.selected.contains(p))
}

/// Nom affiché (celui d'origine pour la corbeille).
fn name_of(app: &App, path: &Path) -> String {
    let tab = app.panes[app.active].tab();
    tab.rows
        .iter()
        .find(|r| r.entry.path == path)
        .map(|r| r.entry.name.clone())
        .or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_default()
}

fn title(app: &App, ui: &mut Ui, path: Option<&Path>, empty: &str) {
    ui.add_space(4.0);
    // Tronqué : un nom long ne doit pas élargir le volet.
    match path {
        Some(p) => ui.add(egui::Label::new(RichText::new(name_of(app, p)).strong()).truncate()),
        None => ui.label(empty),
    };
    ui.separator();
}

fn play(app: &mut App, path: &Path) {
    // Un élément de la corbeille doit d'abord être restauré.
    if app.panes[app.active].tab().in_trash() {
        app.say(tr("Restaurez d'abord cet élément (clic droit)"));
    } else if let Err(e) = crate::fs::open_with_system(path) {
        app.say(e);
    }
}

fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// Zone de lecture et commandes : lecture, déplacement, volume.
fn player(app: &mut App, ui: &mut Ui, path: &Path) {
    let ppp = ui.ctx().pixels_per_point();
    let volume = &mut app.panels.volume;
    let Some((_, video)) = app.panels.video.as_ref() else { return };
    let room = ui.available_size();
    // Format 16/9 au plus grand, en laissant la place des commandes.
    let height = (room.x * 9.0 / 16.0).min((room.y - 80.0).max(60.0));
    let (rect, _) = ui.allocate_exact_size(vec2(room.x, height), Sense::hover());
    video.place(
        [(rect.left() * ppp).round() as i32, (rect.top() * ppp).round() as i32, (rect.width() * ppp).round() as i32, (rect.height() * ppp).round() as i32],
        true,
    );
    let (position, duration) = video.seconds();
    ui.horizontal(|ui| {
        let kind = if video.playing() { Icon::Pause } else { Icon::Play };
        if theme::icon_button(ui, kind, video.ready(), false, if video.playing() { tr("Pause") } else { tr("Lecture") }).clicked() {
            video.toggle();
        }
        let mut at = position;
        let slider = ui.add_enabled(
            duration > 0.0,
            egui::Slider::new(&mut at, 0.0..=duration.max(0.1)).show_value(false).trailing_fill(true),
        );
        if slider.drag_stopped() || (slider.changed() && !slider.dragged()) {
            video.seek(at);
        }
        ui.label(format!("{} / {}", clock(position), clock(duration)));
    });
    ui.horizontal(|ui| {
        ui.label(tr("Volume"));
        if ui.add(egui::Slider::new(volume, 0.0..=1.0).show_value(false)).changed() {
            video.volume(*volume);
        }
        if ui.button(tr("Lire avec l'app par défaut")).clicked() {
            let _ = crate::fs::open_with_system(path);
        }
    });
    if video.playing() {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
    }
}

pub fn preview(app: &mut App, ui: &mut Ui) {
    let current = selected(app);
    app.panels.drawn = true;
    // Le lecteur s'arrête quand on change de fichier.
    if app.panels.video.as_ref().is_some_and(|(p, _)| Some(p) != current.as_ref()) {
        app.panels.video = None;
    }
    if app.panels.preview.follow(current.clone(), ui.ctx(), load_preview) {
        app.panels.shown = current.as_ref().map(|_| Shown::Loading);
    }
    if let Some(loaded) = app.panels.preview.arrived() {
        app.panels.shown = Some(match loaded {
            Loaded::Text(t) => Shown::Text(t),
            Loaded::Media => Shown::Media,
            Loaded::Pdf { path, pages, first } => Shown::Pdf(Box::new(crate::docview::Book::new(path, pages, first))),
            Loaded::Document(blocks) => Shown::Document(blocks),
            Loaded::Archive { items, total, size, packed } => Shown::Archive { items, total, size, packed },
            Loaded::Picture { pixels, play } => Shown::Picture { source: pixels, view: Default::default(), play },
        });
    }
    title(app, ui, current.as_deref(), tr("Sélectionnez un fichier pour l'afficher ici."));
    if let Some(path) = current.clone().filter(|_| app.panels.video.is_some()) {
        player(app, ui, &path);
        return;
    }
    let mut start = false;
    let mut inside = false;
    match &mut app.panels.shown {
        None => {}
        Some(Shown::Loading) => {
            ui.spinner();
        }
        Some(Shown::Text(t)) => {
            egui::ScrollArea::both().id_salt("preview-text").auto_shrink([false, false]).show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(t.as_str()).monospace().size(12.0)).extend());
            });
        }
        Some(Shown::Pdf(book)) => book.show(ui),
        Some(Shown::Document(blocks)) => crate::richdoc::show(ui, blocks),
        Some(Shown::Picture { source, view, play }) => {
            if *play {
                inside = ui.button(tr("Lire ici")).clicked();
                start = ui.button(tr("Lire avec l'app par défaut")).clicked();
            }
            let resp = crate::pictureview::show(ui, source, view);
            start |= *play && resp.clicked();
        }
        Some(Shown::Media) => {
            ui.label(tr("Aucune image disponible pour ce fichier."));
            inside = ui.button(tr("Lire ici")).clicked();
            start = ui.button(tr("Lire avec l'app par défaut")).clicked();
        }
        Some(Shown::Archive { items, total, size, packed }) => {
            let gain = if *size > 0 { 100u64.saturating_sub(packed.saturating_mul(100) / *size) } else { 0 };
            ui.label(tf!(
                "Archive — {total} élément(s)\n{} décompressés, {} sur le disque ({gain} % gagnés)",
                format_size(*size),
                format_size(*packed)
            ));
            if *total > items.len() {
                ui.label(tf!("Seuls les {} premiers sont listés.", items.len()));
            }
            ui.separator();
            egui::ScrollArea::vertical().id_salt("preview-zip").auto_shrink([false, false]).show_rows(ui, 18.0, items.len(), |ui, range| {
                for item in &items[range] {
                    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
                    let kind = if item.dir { Icon::Folder } else { Icon::File };
                    icon(ui.painter(), Rect::from_min_size(pos2(r.left(), r.top() + 2.0), vec2(14.0, 14.0)), kind, theme::text_color());
                    let size = if item.dir { String::new() } else { format_size(item.size) };
                    let right = theme::text(ui.painter(), pos2(r.right() - 4.0, r.center().y), Align2::RIGHT_CENTER, &size, 12.0, theme::dim());
                    let clip = Rect::from_min_max(pos2(r.left() + 19.0, r.top()), pos2(right.left() - 8.0, r.bottom()));
                    let painter = ui.painter().with_clip_rect(clip.intersect(ui.clip_rect()));
                    theme::text(&painter, pos2(clip.left(), r.center().y), Align2::LEFT_CENTER, &item.name, 12.0, theme::text_color());
                    resp.on_hover_text(&item.name);
                }
            });
        }
    }
    if inside {
        if let Some(p) = current.clone() {
            match crate::video::Video::new(app.hwnd, &p) {
                Ok(video) => {
                    video.volume(app.panels.volume);
                    app.panels.video = Some((p, video));
                }
                Err(e) => app.say(tf!("Lecture impossible : {e}")),
            }
        }
    }
    if start {
        if let Some(p) = current {
            play(app, &p);
        }
    }
}

/// Les champs modifiables sont-ils affichés pour la sélection ?
#[cfg(test)]
pub fn editing(app: &App) -> Option<usize> {
    app.panels.edit.as_ref().map(|e| e.values.len())
}

pub fn metadata(app: &mut App, ui: &mut Ui) {
    let current = selected(app);
    if app.panels.meta.follow(current.clone(), ui.ctx(), winmeta::properties) {
        app.panels.properties = None;
    }
    if let Some(p) = app.panels.meta.arrived() {
        app.panels.properties = Some(p);
    }
    // Les champs modifiables ne concernent que les fichiers du disque.
    let usable = |p: &Path, is_dir: bool, is_link: bool| !is_dir && !is_link && !crate::vfs::is_virtual_item(p);
    let several: Vec<PathBuf> = {
        let tab = app.panes[app.active].tab();
        if tab.selected.len() > 1 {
            tab.selection().into_iter().filter(|e| usable(&e.path, e.is_dir, e.is_link)).map(|e| e.path).collect()
        } else {
            Vec::new()
        }
    };
    let many = several.len() > 1;
    let targets: Vec<PathBuf> = if several.len() > crate::multimeta::LIMIT {
        Vec::new()
    } else if many {
        several.clone()
    } else {
        current.iter().filter(|p| Entry::stat(p).is_some_and(|e| usable(p, e.is_dir, e.is_link))).cloned().collect()
    };
    if app.panels.edit.as_ref().map(|e| e.paths.as_slice()).unwrap_or(&[]) != targets.as_slice() {
        app.panels.edit = targets.first().cloned().map(|path| {
            let all: Vec<Vec<String>> = targets.iter().map(|p| winmeta::read_fields(p)).collect();
            let (values, mixed) = crate::multimeta::common(&all);
            let std = crate::multimeta::common_std(&targets);
            Edit { path, paths: targets.clone(), mixed, original: values.clone(), values, errors: Vec::new(), std_before: std.clone(), std_now: std }
        });
    }
    if many {
        ui.add_space(4.0);
        ui.add(egui::Label::new(RichText::new(tf!("{} fichiers sélectionnés", several.len())).strong()).truncate());
        ui.separator();
    } else {
        title(app, ui, current.as_deref(), tr("Métadonnées : sélectionnez un élément."));
    }
    let Some(path) = current.or_else(|| several.first().cloned()) else { return };
    let (mut save, mut revert) = (false, false);
    egui::ScrollArea::vertical().id_salt("metadata").auto_shrink([false, false]).show(ui, |ui| {
        let mut rows: Vec<(String, String)> = Vec::new();
        if many {
            if several.len() > crate::multimeta::LIMIT {
                ui.label(tf!("Sélectionnez au plus {} fichiers pour les modifier ensemble.", crate::multimeta::LIMIT));
            } else {
                ui.label(RichText::new(tr("Seuls les champs que vous changez sont écrits, dans chacun des fichiers.")).color(theme::dim()));
            }
        } else if let Some(e) = Entry::stat(&path) {
            let meta = std::fs::metadata(&path).ok();
            rows.push((tr("Emplacement").into(), path.parent().map(|p| p.display().to_string()).unwrap_or_default()));
            rows.push((tr("Type").into(), e.type_name()));
            if !e.is_dir {
                rows.push((tr("Taille").into(), tf!("{} ({} octets)", format_size(e.size), group_digits(e.size))));
            }
            rows.push((tr("Créé").into(), format_date(meta.as_ref().and_then(|m| m.created().ok()))));
            rows.push((tr("Modifié").into(), format_date(e.modified)));
            rows.push((tr("Dernier accès").into(), format_date(meta.as_ref().and_then(|m| m.accessed().ok()))));
        }
        grid(ui, "meta-basic", &rows);
        ui.separator();
        if let Some(edit) = app.panels.edit.as_mut() {
            egui::CollapsingHeader::new(RichText::new(tr("Propriétés étendues")).strong()).default_open(true).show(ui, |ui| {
            let ext = edit.path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            let is_photo = matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "tif" | "tiff" | "heic" | "heif" | "webp" | "gif" | "bmp" | "cr2" | "nef" | "arw" | "dng");
            let is_media = matches!(ext.as_str(), "mp3" | "m4a" | "flac" | "wma" | "wav" | "ogg" | "opus" | "aac" | "mp4" | "m4v" | "mkv" | "mov" | "avi" | "wmv" | "webm" | "mpg" | "mpeg");
            for (i, (label, name, kind)) in winmeta::FIELDS.iter().enumerate() {
                let label = &tr(label);
                let shown = match winmeta::group_of(name) {
                    winmeta::Group::General => true,
                    winmeta::Group::Photo => is_photo,
                    winmeta::Group::Media => is_media,
                } || !edit.values[i].is_empty()
                    || edit.mixed[i];
                if !shown {
                    continue;
                }
                ui.horizontal(|ui| {
                    label_cell(ui, label);
                    let width = (ui.available_width() - 6.0).max(20.0);
                    let several_values = edit.mixed[i] && edit.values[i].is_empty();
                    let hint = if several_values { tr("valeurs multiples") } else { "" };
                    match kind {
                        winmeta::Kind::Rating => {
                            let mut stars: u32 = edit.values[i].parse().unwrap_or(0);
                            ui.spacing_mut().slider_width = (ui.available_width() - 60.0).clamp(30.0, 100.0);
                            ui.add(egui::Slider::new(&mut stars, 0..=5));
                            edit.values[i] = if stars == 0 { String::new() } else { stars.to_string() };
                        }
                        winmeta::Kind::Number => {
                            ui.add(egui::TextEdit::singleline(&mut edit.values[i]).hint_text(crate::theme::example(hint)).desired_width(width));
                            edit.values[i].retain(|c| c.is_ascii_digit());
                        }
                        winmeta::Kind::List => {
                            ui.add(egui::TextEdit::singleline(&mut edit.values[i]).hint_text(crate::theme::example(if several_values { tr("valeurs multiples") } else { tr("séparés par ;") })).desired_width(width));
                        }
                        winmeta::Kind::Text => {
                            ui.add(egui::TextEdit::singleline(&mut edit.values[i]).hint_text(crate::theme::example(hint)).desired_width(width));
                        }
                    }
                });
            }
            });
            if edit.std_now.is_some() {
                egui::CollapsingHeader::new(RichText::new(tr("Propriétés standards")).strong()).default_open(true).show(ui, |ui| {
                    let now = edit.std_now.as_mut().unwrap();
                    ui.horizontal_wrapped(|ui| {
                        label_cell(ui, tr("Attributs"));
                        for (letter, bit, tip, locked) in [
                            ("A", crate::stdprops::ARCHIVE, tr("Archive"), false),
                            ("C", crate::stdprops::COMPRESSED, tr("Compressé (géré par Windows)"), true),
                            ("E", crate::stdprops::ENCRYPTED, tr("Chiffré (géré par Windows)"), true),
                            ("H", crate::stdprops::HIDDEN, tr("Caché"), false),
                            ("R", crate::stdprops::READONLY, tr("Lecture seule"), false),
                            ("S", crate::stdprops::SYSTEM, tr("Système"), false),
                            ("I", crate::stdprops::NOT_INDEXED, tr("Non indexé"), false),
                        ] {
                            let mut on = now.attrs & bit != 0;
                            if ui.add_enabled(!locked, egui::Checkbox::new(&mut on, letter)).on_hover_text(tip).changed() {
                                now.attrs = if on { now.attrs | bit } else { now.attrs & !bit };
                            }
                        }
                    });
                    for (label, value) in [(tr("Date de création"), &mut now.created), (tr("Date de modification"), &mut now.modified)] {
                        ui.horizontal(|ui| {
                            label_cell(ui, label);
                            let width = (ui.available_width() - 6.0).max(20.0);
                            ui.add(egui::TextEdit::singleline(value).hint_text(crate::theme::example(tr("JJ/MM/AAAA HH:MM:SS"))).desired_width(width));
                        });
                    }
                });
            }
            for message in &edit.errors {
                ui.colored_label(theme::alert(), message);
            }
            let changed = edit.values != edit.original || edit.std_now != edit.std_before;
            ui.horizontal(|ui| {
                save = ui.add_enabled(changed, egui::Button::new(tr("Appliquer"))).clicked();
                revert = ui.add_enabled(changed, egui::Button::new(tr("Annuler"))).clicked();
            });
            ui.separator();
        }
        // La liste complète de Windows ne concerne qu'un fichier à la fois.
        match app.panels.properties.as_ref().filter(|_| !many) {
            None if many => {}
            None => {
                ui.spinner();
            }
            Some(p) if p.is_empty() => {
                ui.label(tr("Windows ne fournit pas d'autres informations."));
            }
            Some(p) => grid(ui, "meta-windows", p),
        }
    });
    if revert {
        if let Some(edit) = app.panels.edit.as_mut() {
            edit.values = edit.original.clone();
            edit.std_now = edit.std_before.clone();
            edit.errors.clear();
        }
    }
    if save {
        let saved = app.panels.edit.as_mut().map(|edit| {
            edit.errors = crate::multimeta::apply(&edit.paths, &edit.original, &edit.values, edit.std_before.as_ref(), edit.std_now.as_ref());
            let all: Vec<Vec<String>> = edit.paths.iter().map(|p| winmeta::read_fields(p)).collect();
            let (values, mixed) = crate::multimeta::common(&all);
            edit.original = values.clone();
            edit.values = values;
            edit.mixed = mixed;
            edit.std_before = crate::multimeta::common_std(&edit.paths);
            edit.std_now = edit.std_before.clone();
            edit.errors.is_empty()
        });
        // La liste de Windows se relit pour montrer les nouvelles valeurs.
        app.panels.meta.path = None;
        if saved == Some(true) {
            app.say(tr("Métadonnées enregistrées"));
        }
    }
}

/// Nom du champ, aligné à gauche dans une case de largeur fixe.
fn label_cell(ui: &mut Ui, text: &str) {
    let (r, _) = ui.allocate_exact_size(vec2((ui.available_width() * 0.4).clamp(36.0, 112.0), 20.0), Sense::hover());
    let painter = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
    theme::text(&painter, r.left_center(), Align2::LEFT_CENTER, text, 12.5, theme::dim());
}

/// Nom à gauche, valeur à droite sur autant de lignes qu'il faut.
fn grid(ui: &mut Ui, id: &str, rows: &[(String, String)]) {
    ui.push_id(id, |ui| {
        for (name, value) in rows {
            ui.horizontal_top(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2((ui.available_width() * 0.4).clamp(36.0, 120.0), 16.0), Sense::hover());
                let painter = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
                theme::text(&painter, r.left_center(), Align2::LEFT_CENTER, name, 12.5, theme::dim());
                ui.vertical(|ui| ui.add(egui::Label::new(value).wrap().selectable(true)));
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_listing() {
        let path = std::env::temp_dir().join(format!("openpane-zip-{}.zip", std::process::id()));
        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        zip.add_directory("d", options).unwrap();
        zip.start_file("d/a.txt", options).unwrap();
        std::io::Write::write_all(&mut zip, b"bonjour").unwrap();
        zip.finish().unwrap();
        let Loaded::Archive { items, total, size, .. } = load_preview(&path) else { panic!("pas une archive") };
        assert_eq!((total, size, items.len()), (2, 7, 2));
        std::fs::remove_file(path).unwrap();
    }

    /// Lecture seule des archives et vidéos du profil : `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn real_files() {
        let home = crate::fs::home_dir();
        let (mut zips, mut videos) = (Vec::new(), Vec::new());
        for dir in ["Downloads", "Videos", "Documents"] {
            crate::fs::walk(&home.join(dir), true, &mut |e| {
                match e.extension().as_str() {
                    "zip" if zips.len() < 15 => zips.push(e.path.clone()),
                    "mp4" if videos.len() < 5 => videos.push(e.path.clone()),
                    _ => {}
                }
                zips.len() < 15 || videos.len() < 5
            });
        }
        let failed: Vec<String> = zips
            .iter()
            .filter_map(|z| match load_preview(z) {
                Loaded::Text(t) => Some(t),
                _ => None,
            })
            .collect();
        println!("zip : {} essayés, {} en échec {:?}", zips.len(), failed.len(), failed);
        let pictured = videos.iter().filter(|v| matches!(load_preview(v), Loaded::Picture { .. })).count();
        println!("vidéos : {} essayées, {pictured} avec image", videos.len());
        if let Some(v) = videos.first() {
            let names: Vec<String> = winmeta::properties(v).into_iter().map(|p| p.0).collect();
            println!("métadonnées d'une vidéo : {names:?}");
        }
    }
}
