//! Couleurs (relevées à l'œil sur l'original) et icônes dessinées à la main.

use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Painter, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui};

static LIGHT: AtomicBool = AtomicBool::new(false);

/// Suit le thème effectif d'egui (choisi, ou celui du système).
pub fn set_light(light: bool) {
    LIGHT.store(light, Ordering::Relaxed);
}

pub fn is_light() -> bool {
    LIGHT.load(Ordering::Relaxed)
}

macro_rules! colors {
    ($($name:ident: $dark:expr, $light:expr;)*) => {$(
        pub fn $name() -> Color32 {
            let [r, g, b] = if is_light() { $light } else { $dark };
            Color32::from_rgb(r, g, b)
        }
    )*};
}

colors! {
    chrome: [32, 32, 32], [243, 243, 243];
    border: [58, 58, 58], [208, 208, 208];
    text_color: [222, 222, 222], [28, 28, 28];
    dim: [130, 130, 130], [125, 125, 125];
    file_text: [170, 170, 170], [55, 55, 55];
    dir_text: [52, 150, 245], [0, 86, 179];
    src_bg: [0, 0, 0], [255, 255, 255];
    dst_bg: [21, 1, 2], [255, 246, 246];
    src_bar: [37, 74, 112], [190, 217, 245];
    dst_bar: [74, 31, 33], [242, 204, 205];
    select: [38, 79, 120], [196, 224, 250];
    hover: [45, 45, 48], [228, 228, 232];
    tree_select: [42, 56, 70], [205, 228, 247];
    alert: [240, 40, 40], [196, 20, 20];
    accent: [46, 139, 208], [0, 110, 190];
    on_color: [25, 84, 30], [186, 232, 190];
}

/// Voile de survol : clair sur fond sombre, sombre sur fond clair.
pub fn overlay(alpha: u8) -> Color32 {
    if is_light() {
        Color32::from_black_alpha(alpha)
    } else {
        Color32::from_white_alpha(alpha)
    }
}

/// Gris donné pour le thème sombre, inversé en thème clair.
pub fn gray(level: u8) -> Color32 {
    Color32::from_gray(if is_light() { 255 - level } else { level })
}

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Folder,
    File,
    Image,
    Archive,
    Drive,
    Computer,
    Desktop,
    Home,
    Star,
    Back,
    Forward,
    Up,
    Down,
    Refresh,
    Close,
    Plus,
    Copy,
    Move,
    Rename,
    NewFolder,
    Delete,
    Trash,
    TrashFull,
    Search,
    Cut,
    Paste,
    Sort,
    More,
    Play,
    Pause,
    Hash,
    Convert,
    Shred,
    Print,
    Shield,
    Tag,
    Collection,
    Meta,
    Props,
    Slides,
    Info,
    Details,
    List,
    Thumbs,
    Flat,
    Preview,
    Single,
    SplitV,
    SplitH,
    Tree,
    /// Téléphone branché en USB.
    Phone,
    /// Serveur multimédia du réseau (Freebox Server…).
    MediaServer,
    Share,
}

pub fn text(p: &Painter, pos: egui::Pos2, align: Align2, s: &str, size: f32, color: Color32) -> Rect {
    p.text(pos, align, s, FontId::proportional(size), color)
}

pub fn chevron(p: &Painter, c: egui::Pos2, open: bool, color: Color32) {
    let s = Stroke::new(1.4_f32, color);
    let pts = if open {
        [pos2(c.x - 3.5, c.y - 1.5), pos2(c.x, c.y + 2.0), pos2(c.x + 3.5, c.y - 1.5)]
    } else {
        [pos2(c.x - 1.5, c.y - 3.5), pos2(c.x + 2.0, c.y), pos2(c.x - 1.5, c.y + 3.5)]
    };
    p.line_segment([pts[0], pts[1]], s);
    p.line_segment([pts[1], pts[2]], s);
}

pub fn triangle_down(p: &Painter, c: egui::Pos2, color: Color32) {
    p.add(Shape::convex_polygon(
        vec![pos2(c.x - 3.5, c.y - 1.5), pos2(c.x + 3.5, c.y - 1.5), pos2(c.x, c.y + 2.5)],
        color,
        Stroke::NONE,
    ));
}

/// Dessine une icône dans un carré `r` (environ 16 px).
pub fn icon(p: &Painter, r: Rect, kind: Icon, color: Color32) {
    let at = |x: f32, y: f32| pos2(r.left() + x / 16.0 * r.width(), r.top() + y / 16.0 * r.height());
    let bx = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(at(x0, y0), at(x1, y1));
    let s = Stroke::new((r.width() / 10.0).max(1.2), color);
    let line = |a: (f32, f32), b: (f32, f32)| p.line_segment([at(a.0, a.1), at(b.0, b.1)], s);
    let frame = |rect: Rect| p.rect_stroke(rect, 1.0, s, StrokeKind::Inside);
    let fade = |c: Color32| if color == dim() { c.gamma_multiply(0.45) } else { c };
    let folder = || {
        p.rect_filled(bx(1.0, 2.5, 7.0, 6.0), 1.0, fade(Color32::from_rgb(214, 154, 30)));
        p.rect_filled(bx(1.0, 4.5, 15.0, 13.5), 1.0, fade(Color32::from_rgb(255, 199, 56)));
    };
    let page = || {
        p.rect_filled(bx(3.0, 1.0, 13.0, 15.0), 1.0, fade(Color32::from_rgb(190, 190, 190)));
        p.add(Shape::convex_polygon(vec![at(9.0, 1.0), at(13.0, 5.0), at(9.0, 5.0)], fade(Color32::from_rgb(110, 110, 110)), Stroke::NONE));
    };
    match kind {
        Icon::Folder => folder(),
        Icon::NewFolder => {
            folder();
            p.circle_filled(at(11.5, 11.5), r.width() * 0.25, Color32::from_rgb(50, 170, 70));
            p.line_segment([at(9.0, 11.5), at(14.0, 11.5)], Stroke::new(1.5_f32, Color32::WHITE));
            p.line_segment([at(11.5, 9.0), at(11.5, 14.0)], Stroke::new(1.5_f32, Color32::WHITE));
        }
        Icon::File => page(),
        Icon::Image => {
            p.rect_filled(bx(1.0, 2.0, 15.0, 14.0), 1.0, fade(Color32::from_rgb(90, 160, 220)));
            p.add(Shape::convex_polygon(vec![at(2.0, 13.0), at(7.0, 7.0), at(14.0, 13.0)], fade(Color32::from_rgb(70, 150, 80)), Stroke::NONE));
            p.circle_filled(at(11.0, 5.5), r.width() * 0.1, fade(Color32::from_rgb(255, 220, 80)));
        }
        Icon::Archive => {
            p.rect_filled(bx(2.0, 2.0, 14.0, 14.0), 2.0, fade(Color32::from_rgb(170, 120, 60)));
            p.rect_filled(bx(7.0, 2.0, 9.0, 11.0), 0.0, fade(Color32::from_rgb(235, 215, 150)));
        }
        Icon::Drive => {
            p.rect_filled(bx(1.0, 5.0, 15.0, 12.0), 2.0, Color32::from_rgb(165, 170, 176));
            p.circle_filled(at(12.0, 8.5), r.width() * 0.07, accent());
        }
        Icon::Share => {
            // Une boîte ouverte d'où sort une flèche.
            let s = Stroke::new((r.width() * 0.1).max(1.2), color);
            p.add(Shape::line(vec![at(6.0, 5.0), at(2.0, 5.0), at(2.0, 14.0), at(12.0, 14.0), at(12.0, 10.5)], s));
            p.add(Shape::line(vec![at(6.0, 10.0), at(7.5, 6.5), at(14.0, 4.0)], s));
            p.add(Shape::line(vec![at(10.5, 1.5), at(14.0, 4.0), at(11.5, 7.5)], s));
        }
        Icon::Phone => {
            // Même style que l'écran d'ordinateur : boîtier gris, écran bleu.
            p.rect_filled(bx(4.0, 0.5, 12.0, 15.5), 2.0, Color32::from_rgb(165, 170, 176));
            p.rect_filled(bx(5.2, 2.5, 10.8, 12.5), 0.5, accent());
            p.circle_filled(at(8.0, 14.0), r.width() * 0.05, Color32::from_rgb(60, 60, 60));
        }
        Icon::MediaServer => {
            // Un boîtier avec son voyant, surmonté d'ondes.
            p.rect_filled(bx(1.0, 9.0, 15.0, 14.5), 1.5, Color32::from_rgb(165, 170, 176));
            p.circle_filled(at(12.0, 11.7), r.width() * 0.07, accent());
            let wave = Stroke::new((r.width() * 0.09).max(1.0), accent());
            p.circle_filled(at(8.0, 6.8), r.width() * 0.08, accent());
            p.add(Shape::line(vec![at(5.2, 5.2), at(6.5, 4.0), at(8.0, 3.6), at(9.5, 4.0), at(10.8, 5.2)], wave));
            p.add(Shape::line(vec![at(3.2, 3.4), at(5.4, 1.6), at(8.0, 1.0), at(10.6, 1.6), at(12.8, 3.4)], wave));
        }
        Icon::Computer | Icon::Desktop => {
            p.rect_filled(bx(1.0, 2.0, 15.0, 11.5), 1.0, accent());
            if kind == Icon::Computer {
                p.rect_filled(bx(5.0, 12.5, 11.0, 14.0), 0.0, Color32::from_rgb(160, 160, 160));
            }
        }
        Icon::Home => {
            p.add(Shape::convex_polygon(vec![at(1.0, 8.0), at(8.0, 1.5), at(15.0, 8.0)], color, Stroke::NONE));
            p.rect_filled(bx(3.5, 8.0, 12.5, 14.5), 0.0, color);
        }
        Icon::Star => {
            let pts: Vec<_> = (0..10)
                .map(|i| {
                    let a = std::f32::consts::PI * (i as f32 / 5.0 - 0.5);
                    let d = if i % 2 == 0 { 7.5 } else { 3.2 };
                    at(8.0 + d * a.cos(), 8.5 + d * a.sin())
                })
                .collect();
            let gold = Color32::from_rgb(240, 185, 40);
            for i in 0..10 {
                p.add(Shape::convex_polygon(vec![at(8.0, 8.5), pts[i], pts[(i + 1) % 10]], gold, Stroke::NONE));
            }
        }
        Icon::Back => {
            line((2.5, 8.0), (14.0, 8.0));
            line((2.5, 8.0), (7.5, 3.0));
            line((2.5, 8.0), (7.5, 13.0));
        }
        Icon::Forward => {
            line((2.0, 8.0), (13.5, 8.0));
            line((13.5, 8.0), (8.5, 3.0));
            line((13.5, 8.0), (8.5, 13.0));
        }
        Icon::Up => {
            line((8.0, 2.5), (8.0, 14.0));
            line((8.0, 2.5), (3.0, 7.5));
            line((8.0, 2.5), (13.0, 7.5));
        }
        Icon::Down => {
            line((8.0, 2.0), (8.0, 13.5));
            line((8.0, 13.5), (3.0, 8.5));
            line((8.0, 13.5), (13.0, 8.5));
        }
        Icon::Refresh => {
            let pts: Vec<_> = (0..=20)
                .map(|i| {
                    let a = 0.5 + i as f32 / 20.0 * 5.2;
                    at(8.0 + 5.5 * a.cos(), 8.0 + 5.5 * a.sin())
                })
                .collect();
            p.add(Shape::line(pts, s));
            line((13.5, 2.5), (13.2, 7.0));
            line((13.2, 7.0), (9.0, 6.0));
        }
        Icon::Close => {
            line((4.0, 4.0), (12.0, 12.0));
            line((12.0, 4.0), (4.0, 12.0));
        }
        Icon::Plus => {
            line((8.0, 3.0), (8.0, 13.0));
            line((3.0, 8.0), (13.0, 8.0));
        }
        Icon::Copy => {
            frame(bx(2.0, 1.5, 10.0, 11.0));
            p.rect_filled(bx(6.0, 5.0, 14.0, 14.5), 1.0, color);
        }
        Icon::Move => {
            frame(bx(1.5, 2.0, 8.0, 14.0));
            line((6.0, 8.0), (14.5, 8.0));
            line((14.5, 8.0), (11.0, 4.5));
            line((14.5, 8.0), (11.0, 11.5));
        }
        Icon::Rename => {
            frame(bx(1.0, 4.0, 15.0, 12.0));
            line((10.0, 2.0), (10.0, 14.0));
            line((3.5, 8.0), (7.5, 8.0));
        }
        Icon::Delete => {
            page();
            p.circle_filled(at(11.0, 11.0), r.width() * 0.27, Color32::from_rgb(200, 55, 55));
            p.line_segment([at(9.0, 9.0), at(13.0, 13.0)], Stroke::new(1.5_f32, Color32::WHITE));
            p.line_segment([at(13.0, 9.0), at(9.0, 13.0)], Stroke::new(1.5_f32, Color32::WHITE));
        }
        Icon::Search => {
            p.circle_stroke(at(6.5, 6.5), r.width() * 0.28, s);
            line((10.0, 10.0), (14.0, 14.0));
        }
        Icon::Cut => {
            p.circle_stroke(at(4.5, 12.0), r.width() * 0.13, s);
            p.circle_stroke(at(11.5, 12.0), r.width() * 0.13, s);
            line((5.5, 10.0), (11.0, 2.0));
            line((10.5, 10.0), (5.0, 2.0));
        }
        Icon::Paste => {
            frame(bx(3.0, 3.0, 13.0, 15.0));
            p.rect_filled(bx(5.5, 1.0, 10.5, 4.5), 1.0, color);
            line((5.5, 8.0), (10.5, 8.0));
            line((5.5, 11.0), (10.5, 11.0));
        }
        Icon::Sort => {
            line((4.0, 13.5), (4.0, 2.5));
            line((4.0, 2.5), (1.8, 5.0));
            line((4.0, 2.5), (6.2, 5.0));
            line((11.5, 2.5), (11.5, 13.5));
            line((11.5, 13.5), (9.3, 11.0));
            line((11.5, 13.5), (13.7, 11.0));
        }
        Icon::More => {
            for x in [3.0, 8.0, 13.0] {
                p.circle_filled(at(x, 8.0), r.width() * 0.1, color);
            }
        }
        Icon::Play => {
            p.add(Shape::convex_polygon(vec![at(4.0, 2.0), at(13.0, 8.0), at(4.0, 14.0)], color, Stroke::NONE));
        }
        Icon::Pause => {
            p.rect_filled(bx(3.5, 2.0, 6.5, 14.0), 0.5, color);
            p.rect_filled(bx(9.5, 2.0, 12.5, 14.0), 0.5, color);
        }
        Icon::Hash => {
            line((6.0, 2.0), (5.0, 14.0));
            line((11.0, 2.0), (10.0, 14.0));
            line((2.0, 6.0), (14.0, 6.0));
            line((2.0, 10.0), (14.0, 10.0));
        }
        Icon::Convert => {
            line((2.0, 5.0), (13.0, 5.0));
            line((13.0, 5.0), (10.0, 2.0));
            line((13.0, 5.0), (10.0, 8.0));
            line((14.0, 11.0), (3.0, 11.0));
            line((3.0, 11.0), (6.0, 8.0));
            line((3.0, 11.0), (6.0, 14.0));
        }
        Icon::Shred => {
            frame(bx(3.0, 1.0, 13.0, 8.0));
            for (i, x) in [4.0, 6.0, 8.0, 10.0, 12.0].iter().enumerate() {
                line((*x, 9.5), (*x, if i % 2 == 0 { 14.5 } else { 13.0 }));
            }
        }
        Icon::Print => {
            p.rect_filled(bx(2.0, 6.0, 14.0, 12.0), 1.5, color);
            frame(bx(4.0, 2.0, 12.0, 6.0));
            p.rect_filled(bx(4.0, 10.0, 12.0, 15.0), 0.0, Color32::from_rgb(235, 235, 235));
        }
        Icon::Shield => {
            p.add(Shape::convex_polygon(
                vec![at(8.0, 1.0), at(14.0, 3.0), at(13.0, 9.5), at(8.0, 15.0), at(3.0, 9.5), at(2.0, 3.0)],
                Color32::from_rgb(70, 130, 220),
                Stroke::NONE,
            ));
            p.line_segment([at(5.5, 8.0), at(7.5, 10.0)], Stroke::new(1.6_f32, Color32::WHITE));
            p.line_segment([at(7.5, 10.0), at(11.0, 5.5)], Stroke::new(1.6_f32, Color32::WHITE));
        }
        Icon::Tag => {
            p.add(Shape::convex_polygon(
                vec![at(2.0, 2.0), at(9.0, 2.0), at(14.0, 7.0), at(8.0, 13.5), at(2.0, 7.5)],
                Color32::from_rgb(240, 150, 50),
                Stroke::NONE,
            ));
            p.circle_filled(at(5.0, 5.0), r.width() * 0.08, Color32::WHITE);
        }
        Icon::Collection => {
            for (i, x) in [2.0_f32, 4.0, 6.0].iter().enumerate() {
                let y = 2.5 + i as f32 * 3.0;
                p.rect_filled(bx(*x, y, x + 8.0, y + 5.0), 1.0, Color32::from_rgb(90 + 40 * i as u8, 160, 230));
                p.rect_stroke(bx(*x, y, x + 8.0, y + 5.0), 1.0, Stroke::new(0.8_f32, Color32::from_gray(30)), StrokeKind::Inside);
            }
        }
        Icon::Meta => {
            frame(bx(1.0, 2.0, 15.0, 14.0));
            p.circle_filled(at(5.0, 5.5), r.width() * 0.08, color);
            line((5.0, 8.0), (5.0, 11.5));
            line((8.5, 5.5), (12.5, 5.5));
            line((8.5, 8.5), (12.5, 8.5));
            line((8.5, 11.5), (12.5, 11.5));
        }
        Icon::TrashFull => {
            // Des papiers dépassent de la corbeille ouverte.
            let paper = Color32::from_rgb(235, 235, 225);
            p.add(Shape::convex_polygon(vec![at(3.0, 6.0), at(4.5, 0.5), at(9.0, 2.0), at(8.0, 6.0)], paper, Stroke::new(0.5_f32, Color32::from_gray(120))));
            p.add(Shape::convex_polygon(vec![at(7.0, 6.0), at(9.5, 1.5), at(13.5, 3.5), at(12.5, 6.0)], Color32::from_rgb(255, 214, 120), Stroke::new(0.5_f32, Color32::from_gray(120))));
            p.add(Shape::convex_polygon(vec![at(2.5, 5.5), at(13.5, 5.5), at(12.0, 15.5), at(4.0, 15.5)], Color32::from_rgb(105, 160, 195), Stroke::NONE));
            for x in [6.0, 8.0, 10.0] {
                p.line_segment([at(x, 7.5), at(x, 13.5)], Stroke::new(1.0_f32, Color32::from_rgb(40, 75, 100)));
            }
        }
        Icon::Trash => {
            let body = Color32::from_rgb(150, 190, 215);
            p.add(Shape::convex_polygon(vec![at(3.0, 4.5), at(13.0, 4.5), at(11.8, 15.0), at(4.2, 15.0)], body, Stroke::NONE));
            p.rect_filled(bx(2.0, 2.5, 14.0, 4.0), 0.5, Color32::from_rgb(190, 215, 232));
            p.rect_filled(bx(6.0, 1.0, 10.0, 2.5), 0.5, Color32::from_rgb(190, 215, 232));
            for x in [6.0, 8.0, 10.0] {
                p.line_segment([at(x, 6.5), at(x, 13.0)], Stroke::new(1.0_f32, Color32::from_rgb(60, 100, 130)));
            }
        }
        Icon::Props => {
            page();
            p.circle_filled(at(11.0, 11.0), r.width() * 0.27, accent());
        }
        Icon::Slides => {
            frame(bx(1.0, 2.0, 15.0, 12.0));
            p.add(Shape::convex_polygon(vec![at(6.0, 4.0), at(11.0, 7.0), at(6.0, 10.0)], color, Stroke::NONE));
            line((5.0, 14.5), (11.0, 14.5));
        }
        Icon::Info => {
            p.circle_filled(at(8.0, 8.0), r.width() * 0.46, accent());
            text(p, at(8.0, 8.0), Align2::CENTER_CENTER, "i", r.height() * 0.85, Color32::WHITE);
        }
        Icon::Details => {
            for y in [3.5, 8.0, 12.5] {
                p.rect_filled(bx(1.5, y - 1.2, 4.5, y + 1.2), 0.0, color);
                line((6.0, y), (14.5, y));
            }
        }
        Icon::List => {
            for y in [3.5, 8.0, 12.5] {
                for x in [1.5, 9.0] {
                    p.rect_filled(bx(x, y - 1.2, x + 2.4, y + 1.2), 0.0, color);
                    line((x + 3.2, y), (x + 6.0, y));
                }
            }
        }
        Icon::Thumbs => {
            for (x, y) in [(1.5, 1.5), (9.0, 1.5), (1.5, 9.0), (9.0, 9.0)] {
                p.rect_filled(bx(x, y, x + 5.5, y + 5.5), 1.0, color);
            }
        }
        Icon::Flat => {
            frame(bx(1.0, 1.0, 9.0, 8.0));
            frame(bx(4.0, 5.0, 12.0, 12.0));
            frame(bx(7.0, 8.0, 15.0, 15.0));
        }
        Icon::Preview => {
            frame(bx(1.0, 2.0, 15.0, 14.0));
            p.rect_filled(bx(9.0, 3.0, 14.0, 13.0), 0.0, color);
        }
        Icon::Single => {
            frame(bx(1.0, 2.0, 15.0, 14.0));
        }
        Icon::SplitV => {
            frame(bx(1.0, 2.0, 15.0, 14.0));
            line((8.0, 2.0), (8.0, 14.0));
        }
        Icon::SplitH => {
            frame(bx(1.0, 2.0, 15.0, 14.0));
            line((1.0, 8.0), (15.0, 8.0));
        }
        Icon::Tree => {
            line((3.0, 2.0), (3.0, 13.0));
            for y in [3.0, 8.0, 13.0] {
                line((3.0, y), (7.0, y));
                p.rect_filled(bx(8.0, y - 1.5, 14.0, y + 1.5), 0.0, color);
            }
        }
    }
}

pub fn icon_button(ui: &mut Ui, kind: Icon, enabled: bool, on: bool, tip: &str) -> Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(vec2(26.0, 24.0), sense);
    if on {
        ui.painter().rect_filled(rect, 2.0, on_color());
    } else if enabled && resp.hovered() {
        ui.painter().rect_filled(rect, 2.0, overlay(28));
    }
    let color = if enabled { text_color() } else { gray(95) };
    icon(ui.painter(), Rect::from_center_size(rect.center(), vec2(15.0, 15.0)), kind, color);
    resp.on_hover_text(tip)
}

/// Couleur de l'icône d'un bouton de la barre d'outils (colorée comme dans l'original, grisée si inactive).
pub fn tool_color(kind: Icon, enabled: bool) -> Color32 {
    if !enabled {
        return gray(110);
    }
    let (r, g, b) = match kind {
        Icon::Delete | Icon::Trash | Icon::Close => (232u32, 84u32, 84u32),
        Icon::Cut => (120, 170, 235),
        Icon::Copy | Icon::Paste | Icon::Move => (88, 160, 240),
        Icon::Rename | Icon::Details | Icon::Sort | Icon::List => (96, 178, 240),
        Icon::Plus | Icon::NewFolder => (110, 200, 120),
        Icon::Shield | Icon::Info | Icon::Preview => (70, 150, 245),
        Icon::Star | Icon::Folder | Icon::Archive => (240, 200, 80),
        Icon::More => return text_color(),
        _ => (110, 180, 240),
    };
    if is_light() {
        Color32::from_rgb((r * 3 / 4) as u8, (g * 3 / 4) as u8, (b * 3 / 4) as u8)
    } else {
        Color32::from_rgb(r as u8, g as u8, b as u8)
    }
}

/// Bouton « icône + libellé » de la barre d'outils.
pub fn tool_button(ui: &mut Ui, kind: Icon, label: &str, enabled: bool) -> Response {
    tool_button_state(ui, kind, label, enabled, false)
}

/// Comme `tool_button` ; `on` : bouton enfoncé (volet affiché…).
pub fn tool_button_state(ui: &mut Ui, kind: Icon, label: &str, enabled: bool, on: bool) -> Response {
    let galley = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(12.5), text_color());
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 36.0, 26.0), sense);
    let p = ui.painter();
    if on {
        p.rect_filled(rect, 2.0, on_color());
    } else if enabled && resp.hovered() {
        p.rect_filled(rect, 2.0, hover());
    }
    let ink = if enabled { text_color() } else { dim() };
    let ir = Rect::from_min_size(pos2(rect.left() + 6.0, rect.center().y - 9.0), vec2(18.0, 18.0));
    icon(p, ir, kind, tool_color(kind, enabled));
    text(p, pos2(rect.left() + 30.0, rect.center().y), Align2::LEFT_CENTER, label, 12.5, ink);
    resp
}

/// Texte d'exemple d'un champ vide. La couleur est donnée ici : celle du thème, imposée à tous
/// les textes, le ferait passer pour une vraie saisie.
pub fn example(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text).color(dim())
}

fn visuals(light: bool) -> egui::Visuals {
    // Les couleurs sont lues selon le drapeau : on le positionne le temps de les relever.
    let before = is_light();
    set_light(light);
    let mut v = if light { egui::Visuals::light() } else { egui::Visuals::dark() };
    v.panel_fill = chrome();
    v.window_fill = if light { Color32::from_rgb(250, 250, 250) } else { Color32::from_rgb(40, 40, 40) };
    v.extreme_bg_color = if light { Color32::WHITE } else { Color32::from_rgb(18, 18, 18) };
    v.selection.bg_fill = select();
    v.override_text_color = Some(text_color());
    set_light(before);
    v
}

/// Polices du programme. `light` change un détail invisible pour obliger egui à
/// reconstruire l'image des lettres avec le bon contraste.
pub fn set_fonts(ctx: &egui::Context, light: bool) {
    egui_glow::set_font_gamma(if light { 1.0 } else { 0.55 });
    let mut fonts = egui::FontDefinitions::default();
    // La police de Windows si elle est là, sinon celle d'egui.
    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf") {
        fonts.font_data.insert("system".into(), egui::FontData::from_owned(bytes).into());
        if let Some(f) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
            f.insert(0, "system".into());
        }
    }
    // Symboles (flèches, triangles…) que la police principale n'a pas.
    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\seguisym.ttf") {
        fonts.font_data.insert("symbols".into(), egui::FontData::from_owned(bytes).into());
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            if let Some(f) = fonts.families.get_mut(&family) {
                f.push("symbols".into());
            }
        }
    }
    if light {
        for data in fonts.font_data.values_mut() {
            std::sync::Arc::make_mut(data).tweak.y_offset += 0.0001;
        }
    }
    ctx.set_fonts(fonts);
}

pub fn apply(ctx: &egui::Context) {
    ctx.set_visuals_of(egui::Theme::Dark, visuals(false));
    ctx.set_visuals_of(egui::Theme::Light, visuals(true));
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = vec2(6.0, 4.0);
        s.interaction.selectable_labels = false;
        for font in s.text_styles.values_mut() {
            font.size = font.size.min(18.0).max(12.5);
        }
    });
    set_fonts(ctx, false);
}
