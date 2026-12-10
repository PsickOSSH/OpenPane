//! Conversion d'images : format, taille, rotation, retournement.

use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, ImageEncoder, ImageFormat};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Png,
    Jpeg,
    Bmp,
    Gif,
    Webp,
}

impl Format {
    pub const ALL: [(Format, &'static str); 5] = [
        (Format::Png, "PNG"),
        (Format::Jpeg, "JPEG"),
        (Format::Bmp, "BMP"),
        (Format::Gif, "GIF"),
        (Format::Webp, "WebP"),
    ];

    pub fn extension(self) -> &'static str {
        match self {
            Format::Png => "png",
            Format::Jpeg => "jpg",
            Format::Bmp => "bmp",
            Format::Gif => "gif",
            Format::Webp => "webp",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Resize {
    Keep,
    /// Pourcentage de la taille d'origine.
    Percent(u32),
    /// Tient dans ce cadre (en pixels), sans déformation ni agrandissement.
    Fit(u32, u32),
}

#[derive(Clone, Debug)]
pub struct Spec {
    pub format: Format,
    /// 1 à 100, pour le JPEG.
    pub quality: u8,
    pub resize: Resize,
    /// 0, 90, 180 ou 270 degrés, dans le sens des aiguilles d'une montre.
    pub rotate: u16,
    pub flip_horizontal: bool,
    pub flip_vertical: bool,
    /// Ajouté au nom, avant l'extension (jamais vide si on reste dans le même dossier).
    pub suffix: String,
    pub dest: Option<PathBuf>,
}

impl Default for Spec {
    fn default() -> Spec {
        Spec {
            format: Format::Jpeg,
            quality: 85,
            resize: Resize::Keep,
            rotate: 0,
            flip_horizontal: false,
            flip_vertical: false,
            suffix: "-converti".into(),
            dest: None,
        }
    }
}

/// Nom du fichier créé : le premier nom libre, jamais celui de l'original.
pub fn target(source: &Path, spec: &Spec) -> PathBuf {
    let stem = source.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let folder = spec.dest.clone().or_else(|| source.parent().map(Path::to_path_buf)).unwrap_or_default();
    let name = format!("{stem}{}.{}", spec.suffix, spec.format.extension());
    let wanted = folder.join(name);
    if wanted.exists() || wanted == source {
        crate::ops::free_name(&wanted)
    } else {
        wanted
    }
}

fn transform(mut img: DynamicImage, spec: &Spec) -> DynamicImage {
    img = match spec.rotate % 360 {
        90 => img.rotate90(),
        180 => img.rotate180(),
        270 => img.rotate270(),
        _ => img,
    };
    if spec.flip_horizontal {
        img = img.fliph();
    }
    if spec.flip_vertical {
        img = img.flipv();
    }
    let (w, h) = (img.width(), img.height());
    match spec.resize {
        Resize::Keep => img,
        Resize::Percent(p) => {
            let (nw, nh) = ((w * p / 100).max(1), (h * p / 100).max(1));
            if (nw, nh) == (w, h) {
                img
            } else {
                img.resize_exact(nw, nh, FilterType::Lanczos3)
            }
        }
        Resize::Fit(mw, mh) => {
            if w <= mw.max(1) && h <= mh.max(1) {
                img
            } else {
                img.resize(mw.max(1), mh.max(1), FilterType::Lanczos3)
            }
        }
    }
}

/// Convertit une image ; rend le fichier créé.
pub fn convert(source: &Path, spec: &Spec) -> Result<PathBuf, String> {
    let img = image::ImageReader::open(source)
        .and_then(|r| r.with_guessed_format())
        .map_err(|e| e.to_string())?
        .decode()
        .map_err(|e| tf!("image illisible : {e}"))?;
    let img = transform(img, spec);
    let out = target(source, spec);
    if let Some(folder) = out.parent() {
        std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    }
    let file = File::options().write(true).create_new(true).open(&out).map_err(|e| e.to_string())?;
    let mut writer = BufWriter::new(file);
    let result = match spec.format {
        Format::Jpeg => {
            // Le JPEG n'a pas de transparence : fond blanc.
            let rgba = img.to_rgba8();
            let mut flat = image::RgbImage::new(rgba.width(), rgba.height());
            for (x, y, p) in rgba.enumerate_pixels() {
                let a = p[3] as u32;
                let mix = |c: u8| ((c as u32 * a + 255 * (255 - a)) / 255) as u8;
                flat.put_pixel(x, y, image::Rgb([mix(p[0]), mix(p[1]), mix(p[2])]));
            }
            JpegEncoder::new_with_quality(&mut writer, spec.quality.clamp(1, 100))
                .write_image(flat.as_raw(), flat.width(), flat.height(), image::ExtendedColorType::Rgb8)
        }
        Format::Png => img.write_to(&mut writer, ImageFormat::Png),
        Format::Bmp => img.write_to(&mut writer, ImageFormat::Bmp),
        Format::Gif => img.write_to(&mut writer, ImageFormat::Gif),
        Format::Webp => img.write_to(&mut writer, ImageFormat::WebP),
    };
    match result.map_err(|e| e.to_string()).and_then(|_| std::io::Write::flush(&mut writer).map_err(|e| e.to_string())) {
        Ok(()) => Ok(out),
        Err(e) => {
            drop(writer);
            let _ = std::fs::remove_file(&out);
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn convert_resize_rotate() {
        let root = crate::archive::temp_dir("images").unwrap();
        let source = root.join("photo.png");
        let mut img = image::RgbaImage::new(40, 20);
        for (x, _, p) in img.enumerate_pixels_mut() {
            *p = if x < 20 { image::Rgba([255, 0, 0, 255]) } else { image::Rgba([0, 0, 255, 128]) };
        }
        img.save(&source).unwrap();

        let spec = Spec { rotate: 90, resize: Resize::Percent(50), ..Default::default() };
        let out = convert(&source, &spec).unwrap();
        assert_eq!(out, root.join("photo-converti.jpg"));
        let back = image::open(&out).unwrap();
        // 40×20 tourné de 90° donne 20×40, réduit de moitié : 10×20.
        assert_eq!((back.width(), back.height()), (10, 20));
        // Un second passage ne remplace jamais le premier.
        assert_eq!(convert(&source, &spec).unwrap(), root.join("photo-converti (1).jpg"));
        // Même format, même nom : l'original reste intact.
        let same = Spec { format: Format::Png, suffix: String::new(), ..Default::default() };
        let copy = convert(&source, &same).unwrap();
        assert_ne!(copy, source);
        assert_eq!(image::open(&source).unwrap().width(), 40);
        // « Tenir dans » n'agrandit pas.
        let fit = Spec { format: Format::Webp, resize: Resize::Fit(1000, 1000), ..Default::default() };
        assert_eq!(image::open(convert(&source, &fit).unwrap()).unwrap().width(), 40);
        std::fs::remove_dir_all(root).unwrap();
    }
}
