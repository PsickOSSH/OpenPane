//! Icônes des fichiers : celles que Windows leur donne (ZIP, programmes, documents…).
//!
//! La plupart ne dépendent que de l'extension ; les programmes et les raccourcis ont chacun la
//! leur. Elles sont demandées à Windows en arrière-plan, puis gardées en mémoire.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};

use eframe::egui::{self, pos2, Color32, Painter, Rect};

use crate::fs::Entry;
use crate::theme::Icon;
use crate::winmeta::Pixels;

/// (ce qui détermine l'icône, côté en pixels)
type Key = (String, i32);

/// `None` : demandée, pas encore arrivée.
type Cache = Mutex<HashMap<Key, Option<Option<Pixels>>>>;

fn cache() -> &'static Cache {
    static CACHE: OnceLock<Cache> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

struct Request {
    key: Key,
    /// Fichier dont on veut l'icône ; `None` : n'importe quel fichier de cette extension.
    file: Option<PathBuf>,
    ctx: egui::Context,
}

/// Ces fichiers portent leur propre icône.
fn has_own_icon(ext: &str) -> bool {
    matches!(ext, "exe" | "lnk" | "ico" | "scr" | "url" | "appref-ms")
}

fn extension_of(e: &Entry) -> String {
    let ext = e.name.rsplit_once('.').map(|p| p.1.to_lowercase()).unwrap_or_default();
    if ext.len() <= 16 && ext.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        ext
    } else {
        String::new()
    }
}

/// Un fichier vide portant cette extension : Windows en donne l'icône du type, même pour un
/// élément d'une archive, d'un serveur ou d'un téléphone.
fn sample(ext: &str) -> Option<PathBuf> {
    let dir = std::env::temp_dir().join("openpane-icons");
    std::fs::create_dir_all(&dir).ok()?;
    let name = if ext.is_empty() { "fichier".to_string() } else { format!("fichier.{ext}") };
    let path = dir.join(name);
    if !path.exists() {
        std::fs::write(&path, []).ok()?;
    }
    Some(path)
}

fn worker() -> &'static Mutex<Sender<Request>> {
    static WORKER: OnceLock<Mutex<Sender<Request>>> = OnceLock::new();
    WORKER.get_or_init(|| {
        let (send, receive) = channel::<Request>();
        std::thread::spawn(move || {
            for request in receive {
                let path = request.file.or_else(|| sample(&request.key.0));
                let pixels = path.and_then(|p| crate::winmeta::icon(&p, request.key.1));
                if let Ok(mut c) = cache().lock() {
                    c.insert(request.key, Some(pixels));
                }
                request.ctx.request_repaint();
            }
        });
        Mutex::new(send)
    })
}

/// Dessine l'icône Windows d'un élément ; faux tant qu'on ne l'a pas (l'icône simple reste).
pub fn draw(painter: &Painter, rect: Rect, e: &Entry) -> bool {
    // Un téléphone ou la Freebox dans « Ce PC ».
    if crate::phone::is_root(&e.path) {
        let kind = if crate::phone::is_network(&e.name) { Icon::MediaServer } else { Icon::Phone };
        crate::theme::icon(painter, rect, kind, crate::theme::text_color());
        return true;
    }
    // Dans les listes de lieux : serveur, collection, ordinateur du réseau, bibliothèque.
    let place = if crate::vfs::is_ftp_root(&e.path) || crate::vfs::is_ftp(&e.path) && e.name.contains("://") {
        Some(Icon::Drive)
    } else if crate::fs::is_trash(&e.path) {
        Some(Icon::Trash)
    } else if crate::vfs::is_collection(&e.path) {
        Some(Icon::Collection)
    } else if crate::vfs::is_host(&e.path) {
        Some(Icon::Computer)
    } else if crate::vfs::is_view(&e.path) {
        Some(Icon::Folder)
    } else {
        None
    };
    if let Some(kind) = place {
        crate::theme::icon(painter, rect, kind, crate::theme::text_color());
        return true;
    }
    // Un disque (« C:\ ») a sa propre icône Windows.
    let drive = e.is_dir && e.path.parent().is_none();
    if e.is_dir && !drive {
        return crate::known::draw(painter, rect, &e.path, e.hidden);
    }
    if !cfg!(windows) {
        return false;
    }
    let ctx = painter.ctx();
    let scale = ctx.pixels_per_point();
    // À la taille exacte de l'écran, pour rester nette.
    let side = ((rect.width() * scale).round() as i32).clamp(8, 256);
    let ext = extension_of(e);
    let own = drive || (has_own_icon(&ext) && !crate::vfs::is_virtual_item(&e.path));
    let what = if own { e.path.display().to_string() } else { ext };
    let key = (what, side);
    let id = egui::Id::new(("file-icon", &key));
    let texture = match ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        Some(t) => t,
        None => {
            let Ok(mut known) = cache().lock() else { return false };
            match known.get(&key) {
                Some(Some(Some((w, h, data)))) => {
                    let image = egui::ColorImage::from_rgba_unmultiplied([*w, *h], data);
                    drop(known);
                    let t = ctx.load_texture("file-icon", image, egui::TextureOptions::NEAREST);
                    ctx.data_mut(|d| d.insert_temp(id, t.clone()));
                    t
                }
                Some(_) => return false,
                None => {
                    known.insert(key.clone(), None);
                    drop(known);
                    let file = own.then(|| e.path.clone());
                    if let Ok(send) = worker().lock() {
                        let _ = send.send(Request { key, file, ctx: ctx.clone() });
                    }
                    return false;
                }
            }
        }
    };
    let size = side as f32 / scale;
    let center = rect.center();
    let snap = |v: f32| (v * scale).round() / scale;
    let at = Rect::from_min_size(pos2(snap(center.x - size / 2.0), snap(center.y - size / 2.0)), egui::vec2(size, size));
    let tint = if e.hidden { Color32::from_white_alpha(120) } else { Color32::WHITE };
    painter.image(texture.id(), at, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), tint);
    true
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn windows_gives_an_icon_for_an_extension() {
        let zip = crate::winmeta::icon(&sample("zip").unwrap(), 32).expect("icône ZIP");
        let text = crate::winmeta::icon(&sample("txt").unwrap(), 32).expect("icône texte");
        assert_ne!(zip.2, text.2, "deux types, deux icônes");
    }
}
