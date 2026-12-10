//! Image de l'aperçu : zoom fluide à la molette vers la souris, glisser pour se déplacer,
//! quart de tour. Rien de tout cela ne modifie le fichier.

use crate::i18n::tr;
use eframe::egui::{self, pos2, vec2, Rect, RichText, Sense, Ui, Vec2};

use crate::theme;
use crate::winmeta::Pixels;

const MIN: f32 = 0.25;
const MAX: f32 = 16.0;

/// Zoom et position d'une image dans l'aperçu.
pub struct PictureView {
    /// Zoom affiché (1 = ajustée au volet) ; il rejoint `target` en douceur.
    zoom: f32,
    target: f32,
    /// Décalage du centre de l'image par rapport au centre du volet.
    pan: Vec2,
    /// Point qui doit rester immobile pendant le zoom (par rapport au centre du volet).
    anchor: Vec2,
    /// Version recalculée à la taille exacte du volet : la plus nette au repos.
    fitted: Option<(usize, usize, egui::TextureHandle)>,
    /// Image entière, envoyée une seule fois à la carte graphique : zoomer ne recalcule rien.
    full: Option<egui::TextureHandle>,
}

impl Default for PictureView {
    fn default() -> PictureView {
        PictureView { zoom: 1.0, target: 1.0, pan: Vec2::ZERO, anchor: Vec2::ZERO, fitted: None, full: None }
    }
}

impl PictureView {
    fn aim(&mut self, target: f32, anchor: Vec2) {
        self.target = target.clamp(MIN, MAX);
        self.anchor = anchor;
    }

    /// Avance vers le zoom visé ; rend vrai tant que ça bouge.
    fn step(&mut self, dt: f32) -> bool {
        if self.zoom == self.target {
            return false;
        }
        let before = self.zoom;
        // En proportion : la même vitesse ressentie à 50 % et à 800 %.
        let part = 1.0 - (-dt * 18.0).exp();
        self.zoom = before * (self.target / before).powf(part);
        if (self.zoom / self.target - 1.0).abs() < 0.004 {
            self.zoom = self.target;
        }
        self.pan = zoom_around(self.pan, self.anchor, self.zoom / before);
        true
    }
}

/// Nouveau décalage pour que le point `anchor` reste sous la souris quand l'image grossit de `ratio`.
fn zoom_around(pan: Vec2, anchor: Vec2, ratio: f32) -> Vec2 {
    anchor - (anchor - pan) * ratio
}

/// Image tournée d'un quart de tour.
fn rotate(source: &Pixels, clockwise: bool) -> Pixels {
    let (w, h, data) = (source.0, source.1, &source.2);
    let mut out = vec![0u8; data.len()];
    for y in 0..h {
        for x in 0..w {
            let (nx, ny) = if clockwise { (h - 1 - y, x) } else { (y, w - 1 - x) };
            let from = (y * w + x) * 4;
            let to = (ny * h + nx) * 4;
            out[to..to + 4].copy_from_slice(&data[from..from + 4]);
        }
    }
    (h, w, out)
}

fn upload(ctx: &egui::Context, name: &str, pixels: &Pixels, options: egui::TextureOptions) -> egui::TextureHandle {
    let image = egui::ColorImage::from_rgba_unmultiplied([pixels.0, pixels.1], &pixels.2);
    ctx.load_texture(name, image, options)
}

/// Dessine les boutons puis l'image ; rend la réponse de la zone de l'image.
pub fn show(ui: &mut Ui, source: &mut Pixels, view: &mut PictureView) -> egui::Response {
    ui.horizontal_wrapped(|ui| {
        let left = ui.button("↺").on_hover_text(tr("Pivoter à gauche")).clicked();
        let right = ui.button("↻").on_hover_text(tr("Pivoter à droite")).clicked();
        if left || right {
            *source = rotate(source, right);
            *view = PictureView::default();
        }
        if ui.button(" − ").on_hover_text(tr("Réduire (ou molette)")).clicked() {
            view.aim(view.target / 1.4, Vec2::ZERO);
        }
        if ui.button(" + ").on_hover_text(tr("Agrandir (ou molette)")).clicked() {
            view.aim(view.target * 1.4, Vec2::ZERO);
        }
        if ui.button(tr("Ajuster")).on_hover_text(tr("Revenir à la taille du volet (ou double-clic)")).clicked() {
            view.aim(1.0, Vec2::ZERO);
            view.pan = Vec2::ZERO;
        }
        ui.label(RichText::new(format!("{:.0} %", view.zoom * 100.0)).color(theme::dim()));
    });
    let ppp = ui.ctx().pixels_per_point();
    let (area, resp) = ui.allocate_exact_size(ui.available_size().max(vec2(1.0, 1.0)), Sense::click_and_drag());
    if let Some(mouse) = resp.hover_pos() {
        // Molette (ou pincement) : zoom continu vers le point sous la souris.
        let (wheel, pinch) = ui.input_mut(|i| {
            let wheel = i.smooth_scroll_delta.y;
            i.smooth_scroll_delta.y = 0.0;
            (wheel, i.zoom_delta())
        });
        let factor = (wheel * 0.004).exp() * pinch;
        if factor != 1.0 {
            let before = view.zoom;
            view.zoom = (before * factor).clamp(MIN, MAX);
            view.target = view.zoom;
            view.pan = zoom_around(view.pan, mouse - area.center(), view.zoom / before);
        }
    }
    if resp.double_clicked() {
        let target = if view.target == 1.0 { 3.0 } else { 1.0 };
        let anchor = resp.interact_pointer_pos().map_or(Vec2::ZERO, |p| p - area.center());
        view.aim(target, anchor);
    }
    if view.step(ui.input(|i| i.stable_dt).min(0.05)) {
        ui.ctx().request_repaint();
    }
    let (sw, sh) = (source.0 as f32, source.1 as f32);
    // Ajustée au volet : jamais plus grande que l'image elle-même.
    let fit = ((area.width() * ppp) / sw).min((area.height() * ppp) / sh).clamp(0.01, 1.0);
    let size = vec2(sw, sh) * (fit * view.zoom) / ppp;
    // L'image se fait glisser quand elle dépasse, sans jamais quitter le volet.
    view.pan += resp.drag_delta();
    let room = ((size - area.size()) / 2.0).max(Vec2::ZERO);
    view.pan = view.pan.clamp(-room, room);
    if room != Vec2::ZERO && resp.hovered() {
        ui.ctx().set_cursor_icon(if resp.dragged() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
    }
    let (id, size) = if view.zoom == 1.0 && view.target == 1.0 {
        let (tw, th) = (((sw * fit).round() as usize).max(1), ((sh * fit).round() as usize).max(1));
        if view.fitted.as_ref().is_none_or(|t| t.0.abs_diff(tw) > 1 || t.1.abs_diff(th) > 1) {
            let small = if fit >= 0.999 { source.clone() } else { crate::preview::fit_pixels(source, tw, th) };
            let handle = upload(ui.ctx(), "preview", &small, egui::TextureOptions::NEAREST);
            view.fitted = Some((small.0, small.1, handle));
        }
        let Some((w, h, handle)) = view.fitted.as_ref() else { return resp };
        (handle.id(), vec2(*w as f32, *h as f32) / ppp)
    } else {
        let full = view.full.get_or_insert_with(|| {
            // Les cartes graphiques limitent la taille d'une image.
            let shrink = (4096.0 / sw.max(sh)).min(1.0);
            let image = if shrink < 1.0 {
                crate::preview::fit_pixels(source, (sw * shrink) as usize, (sh * shrink) as usize)
            } else {
                source.clone()
            };
            let options = egui::TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..egui::TextureOptions::LINEAR };
            upload(ui.ctx(), "preview-full", &image, options)
        });
        (full.id(), size)
    };
    let corner = area.center() + view.pan - size / 2.0;
    // Posée sur la grille de pixels : net au repos.
    let snap = |v: f32| (v * ppp).round() / ppp;
    let at = Rect::from_min_size(pos2(snap(corner.x), snap(corner.y)), size);
    let painter = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
    painter.image(id, at, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), egui::Color32::WHITE);
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Le zoom animé arrive à destination, et le point visé ne bouge pas.
    #[test]
    fn smooth_zoom_keeps_the_point_under_the_mouse() {
        let mut view = PictureView::default();
        let anchor = vec2(40.0, -20.0);
        view.aim(4.0, anchor);
        let mut frames = 0;
        while view.step(1.0 / 60.0) {
            frames += 1;
            // Le point de l'image sous la souris : (anchor - pan) / zoom, constant.
            let point = (anchor - view.pan) / view.zoom;
            assert!((point - anchor).length() < 0.01, "{point:?}");
        }
        assert_eq!(view.zoom, 4.0);
        assert!((5..60).contains(&frames), "{frames} images");
    }

    #[test]
    fn quarter_turns() {
        // Deux pixels côte à côte : A B. À droite : A au-dessus de B ; à gauche : B au-dessus de A.
        let source: Pixels = (2, 1, vec![1, 1, 1, 1, 2, 2, 2, 2]);
        let right = rotate(&source, true);
        assert_eq!((right.0, right.1, right.2[0], right.2[4]), (1, 2, 1, 2));
        let left = rotate(&source, false);
        assert_eq!((left.2[0], left.2[4]), (2, 1));
        assert_eq!(rotate(&right, false).2, source.2);
    }
}
