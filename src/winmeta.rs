//! Métadonnées et vignettes fournies par Windows (les mêmes que l'Explorateur).

#[allow(unused_imports)]
use crate::i18n::tr;
#[cfg(not(windows))]
use std::path::Path;

/// Image RGBA : (largeur, hauteur, pixels).
pub type Pixels = (usize, usize, Vec<u8>);

/// Types de champs modifiables.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    /// Plusieurs valeurs séparées par « ; ».
    List,
    /// De 0 à 5 étoiles.
    Rating,
    Number,
}

/// Champs que l'on peut modifier : (libellé, nom Windows, type).
pub const FIELDS: &[(&str, &str, Kind)] = &[
    ("Titre", "System.Title", Kind::Text),
    ("Sujet", "System.Subject", Kind::Text),
    ("Auteurs", "System.Author", Kind::List),
    ("Commentaires", "System.Comment", Kind::Text),
    ("Mots clés", "System.Keywords", Kind::List),
    ("Note (étoiles)", "System.Rating", Kind::Rating),
    ("Copyright", "System.Copyright", Kind::Text),
    ("Catégories", "System.Category", Kind::List),
    ("Statut", "System.ContentStatus", Kind::Text),
    ("Société", "System.Company", Kind::Text),
    ("Responsable", "System.Document.Manager", Kind::Text),
    ("Langue", "System.Language", Kind::Text),
    ("Marque de l'appareil", "System.Photo.CameraManufacturer", Kind::Text),
    ("Modèle de l'appareil", "System.Photo.CameraModel", Kind::Text),
    ("Objectif", "System.Photo.LensModel", Kind::Text),
    ("Artiste", "System.Music.Artist", Kind::List),
    ("Artiste de l'album", "System.Music.AlbumArtist", Kind::Text),
    ("Album", "System.Music.AlbumTitle", Kind::Text),
    ("Genre", "System.Music.Genre", Kind::List),
    ("Année", "System.Media.Year", Kind::Number),
    ("Piste", "System.Music.TrackNumber", Kind::Number),
    ("Compositeurs", "System.Music.Composer", Kind::List),
    ("Chef d'orchestre", "System.Music.Conductor", Kind::List),
    ("Disque (partie d'un ensemble)", "System.Music.PartOfSet", Kind::Text),
    ("Battements par minute", "System.Music.BeatsPerMinute", Kind::Number),
    ("Ambiance", "System.Music.Mood", Kind::Text),
    ("Paroles", "System.Music.Lyrics", Kind::Text),
    ("Sous-titre", "System.Media.SubTitle", Kind::Text),
    ("Réalisateurs", "System.Media.Director", Kind::List),
    ("Producteurs", "System.Media.Producer", Kind::List),
    ("Scénaristes", "System.Media.Writer", Kind::List),
    ("Éditeur", "System.Media.Publisher", Kind::Text),
    ("Encodé par", "System.Media.EncodedBy", Kind::Text),
];

/// Famille d'un champ : montre seulement ce qui a un sens pour le type de fichier.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Group {
    General,
    Photo,
    Media,
}

pub fn group_of(name: &str) -> Group {
    if name.starts_with("System.Photo.") {
        Group::Photo
    } else if name.starts_with("System.Music.") || name.starts_with("System.Media.") {
        Group::Media
    } else {
        Group::General
    }
}


#[cfg(not(windows))]
pub fn properties(_: &Path) -> Vec<(String, String)> {
    Vec::new()
}

#[cfg(not(windows))]
pub fn read_fields(_: &Path) -> Vec<String> {
    vec![String::new(); FIELDS.len()]
}

#[cfg(not(windows))]
pub fn write_fields(_: &Path, _: &[String]) -> Vec<String> {
    vec![tr("Modification des métadonnées : Windows seulement").into()]
}

#[cfg(not(windows))]
pub fn property(_: &Path, _: &str) -> Option<String> {
    None
}

#[cfg(not(windows))]
pub fn icon(_: &Path, _: i32) -> Option<Pixels> {
    None
}

#[cfg(not(windows))]
pub fn thumbnail(_: &Path, _: i32) -> Option<Pixels> {
    None
}

#[cfg(windows)]
pub use platform::{icon, property, properties, read_fields, thumbnail, write_fields};

#[cfg(windows)]
mod platform {
    #[allow(unused_imports)]
    use crate::i18n::tr;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    use windows::core::{Interface, PCWSTR, PWSTR};
    use windows::Win32::Foundation::{PROPERTYKEY, SIZE};
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, IBindCtx, COINIT_APARTMENTTHREADED};
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    use windows::Win32::UI::Shell::PropertiesSystem::*;
    use windows::Win32::UI::Shell::{SHCreateItemFromParsingName, IShellItemImageFactory, SIIGBF_ICONONLY, SIIGBF_RESIZETOFIT, SIIGBF_THUMBNAILONLY};

    use super::Pixels;

    /// Le Shell n'accepte que des barres obliques inverses.
    fn wide(p: &Path) -> Vec<u16> {
        p.as_os_str().encode_wide().map(|c| if c == u16::from(b'/') { u16::from(b'\\') } else { c }).chain(std::iter::once(0)).collect()
    }

    unsafe fn take(text: PWSTR) -> String {
        let out = text.to_string().unwrap_or_default();
        CoTaskMemFree(Some(text.0 as *const _));
        out
    }

    unsafe fn describe(key: &PROPERTYKEY) -> Option<IPropertyDescription> {
        let mut raw = std::ptr::null_mut();
        let _ = PSGetPropertyDescription(key, &IPropertyDescription::IID, &mut raw);
        // Le pointeur reste nul pour une propriété sans description.
        (!raw.is_null()).then(|| IPropertyDescription::from_raw(raw))
    }

    fn key_of(name: &str) -> Option<PROPERTYKEY> {
        let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
        let mut key = PROPERTYKEY::default();
        // SAFETY: nom terminé par zéro, clé écrite par Windows.
        unsafe { PSGetPropertyKeyFromName(PCWSTR(name.as_ptr()), &mut key).ok()? };
        Some(key)
    }

    fn open_store(path: &Path, write: bool) -> Option<IPropertyStore> {
        let path = wide(path);
        let flags = if write { GPS_READWRITE } else { GPS_BESTEFFORT };
        // SAFETY: chemin terminé par zéro.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            SHGetPropertyStoreFromParsingName::<_, _, IPropertyStore>(PCWSTR(path.as_ptr()), None::<&IBindCtx>, flags).ok()
        }
    }

    /// Valeur affichée d'une propriété donnée par son nom (« System.Media.Duration »…).
    pub fn property(path: &Path, name: &str) -> Option<String> {
        let store = open_store(path, false)?;
        let key = key_of(name)?;
        // SAFETY: lecture ; les chaînes rendues sont libérées.
        unsafe {
            let value = store.GetValue(&key).ok()?;
            let description = describe(&key)?;
            let text = take(description.FormatForDisplay(&value, PDFF_DEFAULT).ok()?);
            let text: String = text.chars().filter(|c| !matches!(c, '\u{200e}' | '\u{200f}')).collect();
            (!text.is_empty()).then_some(text)
        }
    }

    /// Valeurs actuelles des champs de `FIELDS` (texte vide si absent).
    pub fn read_fields(path: &Path) -> Vec<String> {
        read_fields_checked(path).unwrap_or_else(|| vec![String::new(); super::FIELDS.len()])
    }

    /// Comme `read_fields`, mais rend `None` si le fichier n'a pas pu être ouvert.
    #[allow(dead_code)]
    fn read_fields_checked(path: &Path) -> Option<Vec<String>> {
        let store = open_store(path, false)?;
        Some(read_with(&store))
    }

    fn read_with(store: &IPropertyStore) -> Vec<String> {
        let store = Some(store);
        super::FIELDS
            .iter()
            .map(|(_, name, kind)| {
                let (Some(store), Some(key)) = (store, key_of(name)) else { return String::new() };
                // SAFETY: lecture ; les chaînes rendues sont libérées.
                unsafe {
                    let Ok(value) = store.GetValue(&key) else { return String::new() };
                    match kind {
                        super::Kind::Rating => {
                            let stars = match u32::try_from(&value).unwrap_or(0) {
                                0 => 0,
                                1..=12 => 1,
                                13..=37 => 2,
                                38..=62 => 3,
                                63..=87 => 4,
                                _ => 5,
                            };
                            if stars == 0 { String::new() } else { stars.to_string() }
                        }
                        super::Kind::Number => u32::try_from(&value).map(|n| if n == 0 { String::new() } else { n.to_string() }).unwrap_or_default(),
                        _ => describe(&key)
                            .and_then(|d| d.FormatForDisplay(&value, PDFF_DEFAULT).ok())
                            .map(|t| take(t).chars().filter(|c| !matches!(c, '\u{200e}' | '\u{200f}')).collect())
                            .unwrap_or_default(),
                    }
                }
            })
            .collect()
    }

    /// Enregistre les champs (même ordre que `FIELDS`) ; rend les erreurs, une par champ refusé.
    pub fn write_fields(path: &Path, values: &[String]) -> Vec<String> {
        let Some(store) = open_store(path, true) else {
            return vec![tr("Ce fichier n'accepte pas de métadonnées (ou il est protégé)").into()];
        };
        let mut errors = Vec::new();
        let before = read_fields(path);
        for (i, (label, name, kind)) in super::FIELDS.iter().enumerate() {
            let label = &tr(label);
            let text = values.get(i).map(|v| v.trim()).unwrap_or("");
            if text == before[i].trim() {
                continue; // seuls les champs modifiés sont écrits
            }
            let Some(key) = key_of(name) else { continue };
            // SAFETY: valeur construite ici, copiée par Windows.
            let result = unsafe {
                let mut value = match kind {
                    _ if text.is_empty() => PROPVARIANT::default(),
                    super::Kind::Rating => {
                        let stars: usize = text.parse().unwrap_or(0).min(5);
                        PROPVARIANT::from([0u32, 1, 25, 50, 75, 99][stars])
                    }
                    super::Kind::Number => match text.parse::<u32>() {
                        Ok(n) => PROPVARIANT::from(n),
                        Err(_) => PROPVARIANT::default(),
                    },
                    _ => PROPVARIANT::from(text),
                };
                // Windows range la valeur dans le type attendu (liste, nombre…).
                if value.is_empty() {
                    // Rien à convertir : une valeur vide efface le champ.
                } else {
                    let _ = PSCoerceToCanonicalValue(&key, &mut value);
                }
                store.SetValue(&key, &value)
            };
            if let Err(e) = result {
                errors.push(tf!("{label} : non pris en charge par ce type de fichier ({})", e.message()));
            }
        }
        // SAFETY: enregistrement final.
        if let Err(e) = unsafe { store.Commit() } {
            errors.push(tf!("Enregistrement impossible : {}", e.message()));
        }
        errors
    }

    /// (nom, valeur) de chaque propriété affichable.
    pub fn properties(path: &Path) -> Vec<(String, String)> {
        let path = wide(path);
        let mut out = Vec::new();
        // SAFETY: appels COM sur le fil courant ; les chaînes rendues sont libérées.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let Ok(store) = SHGetPropertyStoreFromParsingName::<_, _, IPropertyStore>(
                PCWSTR(path.as_ptr()),
                None::<&IBindCtx>,
                GPS_BESTEFFORT,
            ) else {
                return out;
            };
            for i in 0..store.GetCount().unwrap_or(0) {
                let mut key = PROPERTYKEY::default();
                if store.GetAt(i, &mut key).is_err() {
                    continue;
                }
                let Some(description) = describe(&key) else { continue };
                if description.GetTypeFlags(PDTF_ISVIEWABLE).map_or(true, |f| f.0 == 0) {
                    continue;
                }
                let (Ok(name), Ok(value)) = (description.GetDisplayName(), store.GetValue(&key)) else { continue };
                let name = take(name);
                if let Ok(text) = description.FormatForDisplay(&value, PDFF_DEFAULT) {
                    // Les marques de sens d'écriture ne s'affichent pas bien.
                    let text: String = take(text).chars().filter(|c| !matches!(c, '\u{200e}' | '\u{200f}')).collect();
                    if !name.is_empty() && !text.is_empty() {
                        out.push((name, text));
                    }
                }
            }
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// Vignette du fichier (image d'une vidéo, première page d'un document…).
    pub fn thumbnail(path: &Path, side: i32) -> Option<Pixels> {
        let path = wide(path);
        // SAFETY: l'image GDI est copiée puis détruite avant de revenir.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let factory: IShellItemImageFactory = SHCreateItemFromParsingName(PCWSTR(path.as_ptr()), None::<&IBindCtx>).ok()?;
            let bitmap = factory.GetImage(SIZE { cx: side, cy: side }, SIIGBF_RESIZETOFIT | SIIGBF_THUMBNAILONLY).ok()?;
            let pixels = read_bitmap(bitmap, false);
            let _ = DeleteObject(bitmap.into());
            pixels
        }
    }

    /// Icône Windows d'un fichier ou dossier, avec sa transparence
    /// (couleurs non multipliées par l'opacité).
    pub fn icon(path: &Path, side: i32) -> Option<Pixels> {
        // Une demande à la fois : deux en même temps échouent parfois.
        static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let path = wide(path);
        // SAFETY: l'image GDI est copiée puis détruite avant de revenir.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let factory: IShellItemImageFactory = SHCreateItemFromParsingName(PCWSTR(path.as_ptr()), None::<&IBindCtx>).ok()?;
            let bitmap = factory.GetImage(SIZE { cx: side, cy: side }, SIIGBF_ICONONLY).ok()?;
            let pixels = read_bitmap(bitmap, true);
            let _ = DeleteObject(bitmap.into());
            pixels
        }
    }

    unsafe fn read_bitmap(bitmap: HBITMAP, alpha: bool) -> Option<Pixels> {
        let mut info = BITMAP::default();
        let size = std::mem::size_of::<BITMAP>() as i32;
        if GetObjectW(bitmap.into(), size, Some(&mut info as *mut _ as *mut _)) == 0 {
            return None;
        }
        let (w, h) = (info.bmWidth, info.bmHeight.abs());
        if w <= 0 || h <= 0 || w > 4096 || h > 4096 {
            return None;
        }
        let mut header = BITMAPINFO::default();
        header.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h, // de haut en bas
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        };
        let mut data = vec![0u8; w as usize * h as usize * 4];
        let dc = CreateCompatibleDC(None);
        let lines = GetDIBits(dc, bitmap, 0, h as u32, Some(data.as_mut_ptr() as *mut _), &mut header, DIB_RGB_COLORS);
        let _ = DeleteDC(dc);
        if lines == 0 {
            return None;
        }
        for pixel in data.chunks_exact_mut(4) {
            pixel.swap(0, 2); // BGRA → RGBA
            if !alpha {
                pixel[3] = 255;
            }
        }
        Some((w as usize, h as usize, data))
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// Écrit des métadonnées dans une vraie photo temporaire, puis les relit.
    #[test]
    fn writes_and_reads_photo_fields() {
        let root = crate::archive::temp_dir("meta").unwrap();
        let file = root.join("photo.jpg");
        image::RgbImage::from_pixel(32, 32, image::Rgb([20, 120, 220])).save(&file).unwrap();
        let mut values = read_fields(&file);
        assert!(values.iter().all(|v| v.is_empty()));
        let index = |name: &str| FIELDS.iter().position(|f| f.1 == name).unwrap();
        values[index("System.Title")] = "Mon titre é".into();
        values[index("System.Keywords")] = "plage; été".into();
        values[index("System.Rating")] = "4".into();
        values[index("System.Comment")] = "vue du matin".into();
        let errors = write_fields(&file, &values);
        println!("erreurs : {errors:?}");
        let back = read_fields(&file);
        assert_eq!(back[index("System.Title")], "Mon titre é");
        assert_eq!(back[index("System.Keywords")], "plage; été");
        assert_eq!(back[index("System.Rating")], "4");
        assert_eq!(back[index("System.Comment")], "vue du matin");
        assert!(property(&file, "System.Image.Dimensions").is_some_and(|d| d.contains("32")));
        // Vider un champ l'efface.
        let mut again = back;
        again[index("System.Comment")] = "autre".into();
        assert!(write_fields(&file, &again).is_empty());
        assert_eq!(read_fields(&file)[index("System.Comment")], "autre", "une valeur se remplace");
        std::fs::remove_dir_all(root).unwrap();
    }
}
