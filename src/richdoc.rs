//! Documents Word (.docx) et LibreOffice (.odt) dans l'aperçu : le texte et les images, dans
//! l'ordre du document. La mise en page (polices, tableaux, colonnes) n'est pas reproduite.
//!
//! Les deux formats sont des ZIP contenant du XML.

use crate::i18n::tr;
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use eframe::egui::{self, vec2, RichText, Ui};
use regex::Regex;
use zip::ZipArchive;

use crate::winmeta::Pixels;

/// Limites pour que l'aperçu reste léger.
const XML_LIMIT: u64 = 8 * 1024 * 1024;
const TEXT_LIMIT: usize = 100_000;
const IMAGE_LIMIT: usize = 40;
const IMAGE_BYTES: u64 = 30 * 1024 * 1024;
const IMAGE_SIDE: u32 = 1200;

/// Morceau du document, avant chargement des images.
#[derive(Debug, PartialEq)]
enum Part {
    Text(String),
    /// Nom de l'image dans le ZIP.
    Image(String),
}

pub enum Block {
    Text(String),
    Image { pixels: Pixels, texture: Option<egui::TextureHandle> },
    /// Image dans un format que l'application ne sait pas dessiner (dessins EMF/WMF…).
    Unreadable,
}

pub fn is_document(ext: &str) -> bool {
    ext.eq_ignore_ascii_case("docx") || ext.eq_ignore_ascii_case("odt")
}

fn read_entry(zip: &mut ZipArchive<File>, name: &str, limit: u64) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    zip.by_name(name).ok()?.take(limit).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

pub fn load(path: &Path) -> Option<Vec<Block>> {
    let mut zip = ZipArchive::new(File::open(path).ok()?).ok()?;
    let odt = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("odt"));
    let parts = if odt {
        let xml = read_entry(&mut zip, "content.xml", XML_LIMIT)?;
        odt_parts(&String::from_utf8_lossy(&xml))
    } else {
        let xml = read_entry(&mut zip, "word/document.xml", XML_LIMIT)?;
        let links = read_entry(&mut zip, "word/_rels/document.xml.rels", XML_LIMIT).unwrap_or_default();
        docx_parts(&String::from_utf8_lossy(&xml), &relations(&String::from_utf8_lossy(&links)))
    };
    let mut images = 0;
    let blocks = parts
        .into_iter()
        .filter_map(|part| match part {
            Part::Text(t) => Some(Block::Text(t)),
            Part::Image(name) => {
                images += 1;
                if images > IMAGE_LIMIT {
                    return None;
                }
                let picture = read_entry(&mut zip, &name, IMAGE_BYTES).and_then(|b| decode(&b));
                Some(picture.map_or(Block::Unreadable, |pixels| Block::Image { pixels, texture: None }))
            }
        })
        .collect();
    Some(blocks)
}

fn decode(bytes: &[u8]) -> Option<Pixels> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let mut img = reader.decode().ok()?;
    if img.width() > IMAGE_SIDE || img.height() > IMAGE_SIDE {
        img = img.resize(IMAGE_SIDE, IMAGE_SIDE, image::imageops::FilterType::Triangle);
    }
    let rgba = img.to_rgba8();
    Some((rgba.width() as usize, rgba.height() as usize, rgba.into_raw()))
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// Identifiant → fichier, d'après la table des liens d'un .docx.
fn relations(xml: &str) -> HashMap<String, String> {
    let (Ok(entry), Ok(id), Ok(target)) = (Regex::new(r"<Relationship\s[^>]*>"), Regex::new(r#"\bId="([^"]*)""#), Regex::new(r#"\bTarget="([^"]*)""#)) else {
        return HashMap::new();
    };
    entry
        .find_iter(xml)
        .filter_map(|e| {
            let key = id.captures(e.as_str())?[1].to_string();
            let file = unescape(&target.captures(e.as_str())?[1]);
            // Les chemins sont relatifs au dossier « word », sauf s'ils commencent par « / ».
            let full = match file.strip_prefix('/') {
                Some(absolute) => absolute.to_string(),
                None => format!("word/{file}"),
            };
            Some((key, full))
        })
        .collect()
}

/// Assemble les morceaux en regroupant le texte qui se suit.
#[derive(Default)]
struct Builder {
    parts: Vec<Part>,
    text: String,
    length: usize,
}

impl Builder {
    fn push(&mut self, text: &str) {
        if self.length <= TEXT_LIMIT {
            self.text.push_str(text);
            self.length += text.len();
        }
    }

    fn flush(&mut self) {
        let text = std::mem::take(&mut self.text);
        if !text.trim().is_empty() {
            self.parts.push(Part::Text(text.trim_matches('\n').to_string()));
        }
    }

    fn image(&mut self, name: String) {
        self.flush();
        self.parts.push(Part::Image(name));
    }

    fn finish(mut self) -> Vec<Part> {
        if self.length > TEXT_LIMIT {
            self.text.push_str(tr("\n… (suite dans le document)"));
        }
        self.flush();
        self.parts
    }
}

fn docx_parts(xml: &str, links: &HashMap<String, String>) -> Vec<Part> {
    // Texte, fin de paragraphe ou saut de ligne, tabulation, image (récente ou ancienne façon).
    let Ok(token) = Regex::new(
        r#"<w:t(?:\s[^>]*)?>([^<]*)</w:t>|(</w:p>|<w:br\s*/>)|(<w:tab\s*/>)|<(?:a:blip|v:imagedata)\s[^>]*?r:(?:embed|id)="([^"]+)""#,
    ) else {
        return Vec::new();
    };
    let mut out = Builder::default();
    for found in token.captures_iter(xml) {
        if let Some(text) = found.get(1) {
            out.push(&unescape(text.as_str()));
        } else if found.get(2).is_some() {
            out.push("\n");
        } else if found.get(3).is_some() {
            out.push("\t");
        } else if let Some(file) = found.get(4).and_then(|id| links.get(id.as_str())) {
            out.image(file.clone());
        }
    }
    out.finish()
}

fn odt_parts(xml: &str) -> Vec<Part> {
    let (Ok(token), Ok(href), Ok(count)) = (Regex::new(r"<[^>]*>|[^<]+"), Regex::new(r#"xlink:href="([^"]*)""#), Regex::new(r#"text:c="(\d+)""#)) else {
        return Vec::new();
    };
    let mut out = Builder::default();
    // Seul le texte placé dans un paragraphe ou un titre fait partie du document.
    let mut depth = 0usize;
    for found in token.find_iter(xml) {
        let s = found.as_str();
        if !s.starts_with('<') {
            if depth > 0 {
                out.push(&unescape(s));
            }
            continue;
        }
        let name = s.trim_start_matches('<').trim_start_matches('/').split([' ', '/', '>']).next().unwrap_or("");
        let closing = s.starts_with("</");
        let alone = s.ends_with("/>");
        match name {
            "text:p" | "text:h" => {
                if closing {
                    depth = depth.saturating_sub(1);
                    out.push("\n");
                } else if alone {
                    out.push("\n");
                } else {
                    depth += 1;
                }
            }
            "text:tab" => out.push("\t"),
            "text:line-break" => out.push("\n"),
            "text:s" => {
                let n = count.captures(s).and_then(|c| c[1].parse::<usize>().ok()).unwrap_or(1);
                out.push(&" ".repeat(n.min(100)));
            }
            "draw:image" if !closing => {
                if let Some(c) = href.captures(s) {
                    out.image(unescape(c[1].trim_start_matches("./")));
                }
            }
            _ => {}
        }
    }
    out.finish()
}

pub fn show(ui: &mut Ui, blocks: &mut [Block]) {
    egui::ScrollArea::vertical().id_salt("preview-document").auto_shrink([false, false]).show(ui, |ui| {
        if blocks.is_empty() {
            ui.label(tr("Ce document est vide."));
        }
        for (i, block) in blocks.iter_mut().enumerate() {
            match block {
                Block::Text(text) => {
                    // Le texte revient à la ligne à la largeur du volet.
                    ui.add(egui::Label::new(RichText::new(text.as_str()).size(13.0)).wrap().selectable(true));
                }
                Block::Image { pixels, texture } => {
                    let handle = texture.get_or_insert_with(|| {
                        let image = egui::ColorImage::from_rgba_unmultiplied([pixels.0, pixels.1], &pixels.2);
                        ui.ctx().load_texture(format!("document-{i}"), image, egui::TextureOptions::LINEAR)
                    });
                    let size = vec2(pixels.0 as f32, pixels.1 as f32);
                    let scale = (ui.available_width() / size.x).min(1.0);
                    ui.add(egui::Image::new((handle.id(), size * scale)));
                }
                Block::Unreadable => {
                    ui.weak(tr("[image dans un format non affichable]"));
                }
            }
            ui.add_space(6.0);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn word_text_and_pictures_stay_in_order() {
        let links = relations(r#"<Relationships><Relationship Id="rId4" Type="x" Target="media/image1.png"/></Relationships>"#);
        let xml = r#"<w:body><w:p><w:r><w:t>Avant</w:t></w:r></w:p><w:p><w:drawing><a:blip r:embed="rId4"/></w:drawing></w:p><w:p><w:r><w:t xml:space="preserve">Après &amp; fin</w:t></w:r></w:p></w:body>"#;
        assert_eq!(
            docx_parts(xml, &links),
            [Part::Text("Avant".into()), Part::Image("word/media/image1.png".into()), Part::Text("Après & fin".into())]
        );
    }

    /// Un vrai petit .odt avec une image.
    #[test]
    fn odt_file() {
        let root = crate::archive::temp_dir("odt").unwrap();
        let file = root.join("essai.odt");
        let mut png = Vec::new();
        image::RgbImage::from_pixel(8, 4, image::Rgb([200, 30, 30]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let content = r#"<office:document-content><office:automatic-styles> </office:automatic-styles><office:body><office:text><text:h>Titre</text:h><text:p>Un<text:s text:c="2"/><text:span>deux</text:span></text:p><text:p><draw:frame><draw:image xlink:href="Pictures/a.png"/></draw:frame></text:p></office:text></office:body></office:document-content>"#;
        let mut zip = zip::ZipWriter::new(File::create(&file).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("content.xml", options).unwrap();
        zip.write_all(content.as_bytes()).unwrap();
        zip.start_file("Pictures/a.png", options).unwrap();
        zip.write_all(&png).unwrap();
        zip.finish().unwrap();
        let blocks = load(&file).unwrap();
        assert!(matches!(&blocks[0], Block::Text(t) if t == "Titre\nUn  deux"));
        assert!(matches!(&blocks[1], Block::Image { pixels, .. } if (pixels.0, pixels.1) == (8, 4)));
        assert_eq!(blocks.len(), 2);
        std::fs::remove_dir_all(root).unwrap();
    }
}
