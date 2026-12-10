//! Dossiers de l'utilisateur (Bureau, Téléchargements, Documents…) affichés avec
//! l'icône que Windows leur donne, demandée à Windows au moment de l'affichage.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use eframe::egui::{self, pos2, Color32, Painter, Rect};

#[cfg(windows)]
fn list() -> Vec<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::*;
    let ids = [
        FOLDERID_Desktop,
        FOLDERID_Downloads,
        FOLDERID_Documents,
        FOLDERID_Pictures,
        FOLDERID_Music,
        FOLDERID_Videos,
        FOLDERID_Objects3D,
        FOLDERID_Contacts,
        FOLDERID_Favorites,
        FOLDERID_Links,
        FOLDERID_SavedGames,
        FOLDERID_SavedSearches,
        FOLDERID_SkyDrive,
        FOLDERID_Profile,
    ];
    ids.iter()
        .filter_map(|id| {
            // SAFETY: la chaîne rendue est copiée puis libérée.
            unsafe {
                let raw = SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY, None).ok()?;
                let path = raw.to_string().ok().map(PathBuf::from);
                CoTaskMemFree(Some(raw.0 as *const _));
                path
            }
        })
        .collect()
}

#[cfg(not(windows))]
fn list() -> Vec<PathBuf> {
    Vec::new()
}

pub fn is_special(path: &Path) -> bool {
    static FOLDERS: OnceLock<Vec<String>> = OnceLock::new();
    let key = |p: &Path| p.as_os_str().to_string_lossy().trim_end_matches('\\').to_lowercase();
    let wanted = key(path);
    FOLDERS.get_or_init(|| list().iter().map(|p| key(p)).collect()).iter().any(|f| *f == wanted)
}

/// Dessine l'icône Windows d'un dossier particulier ; faux pour les autres.
pub fn draw(painter: &Painter, rect: Rect, path: &Path, faded: bool) -> bool {
    if !is_special(path) {
        return false;
    }
    let ctx = painter.ctx();
    let scale = ctx.pixels_per_point();
    // Windows fournit l'icône à la taille exacte demandée : un pixel d'image
    // pour un pixel d'écran, sans agrandissement ni réduction.
    let side = ((rect.width() * scale).round() as i32).clamp(8, 256);
    let size = side as f32 / scale;
    let center = rect.center();
    let snap = |v: f32| (v * scale).round() / scale;
    let rect = Rect::from_min_size(pos2(snap(center.x - size / 2.0), snap(center.y - size / 2.0)), egui::vec2(size, size));
    let id = egui::Id::new(("known-folder", path, side));
    let cached: Option<Option<egui::TextureHandle>> = ctx.data(|d| d.get_temp(id));
    let texture = cached.unwrap_or_else(|| {
        let texture = crate::winmeta::icon(path, side).map(|(w, h, data)| {
            let image = egui::ColorImage::from_rgba_unmultiplied([w, h], &data);
            ctx.load_texture("known-folder", image, egui::TextureOptions::NEAREST)
        });
        ctx.data_mut(|d| d.insert_temp(id, texture.clone()));
        texture
    });
    let Some(texture) = texture else { return false };
    let tint = if faded { Color32::from_white_alpha(120) } else { Color32::WHITE };
    painter.image(texture.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), tint);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(windows)]
    fn user_folders_are_recognised_with_their_icon() {
        let home = crate::fs::home_dir();
        assert!(is_special(&home));
        assert!(!is_special(&std::env::temp_dir().join("quelconque")));
    }

    /// Avec le zoom de Windows (150 %), l'icône est demandée à 24 pixels pour 16 points :
    /// un pixel d'image par pixel d'écran, donc nette.
    #[test]
    #[cfg(windows)]
    fn icon_matches_screen_pixels() {
        let home = crate::fs::home_dir();
        for (zoom, wanted) in [(1.0_f32, 16usize), (1.25, 20), (1.5, 24), (2.0, 32)] {
            let ctx = egui::Context::default();
            ctx.set_pixels_per_point(zoom);
            let mut drawn = false;
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                let rect = Rect::from_min_size(pos2(10.3, 20.7), egui::vec2(16.0, 16.0));
                drawn = draw(&painter, rect, &home.join("Downloads"), false);
            });
            assert!(drawn, "zoom {zoom}");
            let id = egui::Id::new(("known-folder", home.join("Downloads").as_path(), wanted as i32));
            let texture: Option<Option<egui::TextureHandle>> = ctx.data(|d| d.get_temp(id));
            let size = texture.flatten().expect("icône en mémoire").size();
            assert_eq!(size, [wanted, wanted], "zoom {zoom}");
        }
    }

    /// Lecture seule des icônes de la machine : `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn icons_differ() {
        let home = crate::fs::home_dir();
        let mut seen = Vec::new();
        for name in ["Desktop", "Downloads", "Documents", "Pictures", "Music", "Videos"] {
            let (w, h, data) = crate::winmeta::icon(&home.join(name), 32).expect(name);
            let transparent = data.chunks_exact(4).filter(|p| p[3] == 0).count();
            println!("{name} : {w}x{h}, {transparent} pixels transparents");
            assert!(!seen.contains(&data), "{name} a la même icône qu'un autre");
            seen.push(data);
        }
    }
}
