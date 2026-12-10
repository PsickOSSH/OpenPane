//! Propriétés standards d'un fichier : attributs (A, H, R, S, I) et dates de création / modification.

use crate::i18n::tr;
use std::path::Path;
use std::time::SystemTime;

use chrono::{DateTime, Local, NaiveDateTime, TimeZone};

pub const ARCHIVE: u32 = 0x20;
pub const HIDDEN: u32 = 0x2;
pub const READONLY: u32 = 0x1;
pub const SYSTEM: u32 = 0x4;
pub const NOT_INDEXED: u32 = 0x2000;
pub const COMPRESSED: u32 = 0x800;
pub const ENCRYPTED: u32 = 0x4000;
/// Les attributs que l'on peut changer.
pub const WRITABLE: u32 = ARCHIVE | HIDDEN | READONLY | SYSTEM | NOT_INDEXED;

const FORMAT: &str = "%d/%m/%Y %H:%M:%S";

#[derive(Clone, PartialEq, Debug)]
pub struct Std {
    pub attrs: u32,
    pub created: String,
    pub modified: String,
}

fn show(t: Option<SystemTime>) -> String {
    t.map(|t| DateTime::<Local>::from(t).format(FORMAT).to_string()).unwrap_or_default()
}

/// Date saisie « JJ/MM/AAAA HH:MM:SS » (secondes et heure facultatives).
pub fn parse(text: &str) -> Option<SystemTime> {
    let text = text.trim();
    for f in [FORMAT, "%d/%m/%Y %H:%M", "%d/%m/%Y"] {
        let naive = NaiveDateTime::parse_from_str(text, f)
            .ok()
            .or_else(|| chrono::NaiveDate::parse_from_str(text, f).ok().and_then(|d| d.and_hms_opt(0, 0, 0)));
        if let Some(local) = naive.and_then(|n| Local.from_local_datetime(&n).single()) {
            return Some(local.into());
        }
    }
    None
}

pub fn read(path: &Path) -> Option<Std> {
    let meta = std::fs::metadata(path).ok()?;
    #[cfg(windows)]
    let attrs = {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes()
    };
    #[cfg(not(windows))]
    let attrs = 0;
    Some(Std { attrs, created: show(meta.created().ok()), modified: show(meta.modified().ok()) })
}

/// Enregistre ce qui a changé par rapport à `before` ; rend les erreurs.
pub fn write(path: &Path, before: &Std, now: &Std) -> Vec<String> {
    let mut errors = Vec::new();
    if now.created != before.created || now.modified != before.modified {
        let mut times = std::fs::FileTimes::new();
        let mut any = false;
        if now.modified != before.modified {
            match parse(&now.modified) {
                Some(t) => {
                    times = times.set_modified(t);
                    any = true;
                }
                None => errors.push(tr("Date de modification : écrivez JJ/MM/AAAA HH:MM:SS").into()),
            }
        }
        #[cfg(windows)]
        if now.created != before.created {
            use std::os::windows::fs::FileTimesExt;
            match parse(&now.created) {
                Some(t) => {
                    times = times.set_created(t);
                    any = true;
                }
                None => errors.push(tr("Date de création : écrivez JJ/MM/AAAA HH:MM:SS").into()),
            }
        }
        if any {
            let result = std::fs::OpenOptions::new().write(true).open(path).and_then(|f| f.set_times(times));
            if let Err(e) = result {
                errors.push(tf!("Dates : {e}"));
            }
        }
    }
    if (now.attrs ^ before.attrs) & WRITABLE != 0 {
        if let Err(e) = set_attributes(path, (before.attrs & !WRITABLE) | (now.attrs & WRITABLE)) {
            errors.push(tf!("Attributs : {e}"));
        }
    }
    errors
}

#[cfg(windows)]
fn set_attributes(path: &Path, attrs: u32) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::SetFileAttributesW;
    // Seuls les bits modifiables sont envoyés (le reste est géré par Windows).
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let value = attrs & WRITABLE;
    let value = if value == 0 { 0x80 } else { value }; // 0x80 : aucun attribut
    // SAFETY: chemin terminé par un zéro, valide pendant l'appel.
    if unsafe { SetFileAttributesW(wide.as_ptr(), value) } == 0 {
        Err(std::io::Error::last_os_error().to_string())
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn set_attributes(_: &Path, _: u32) -> Result<(), String> {
    Err(tr("Windows seulement").into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_attributes_round_trip() {
        let root = crate::archive::temp_dir("stdprops").unwrap();
        let file = root.join("a.txt");
        std::fs::write(&file, "x").unwrap();
        let before = read(&file).unwrap();
        let mut now = before.clone();
        now.modified = "05/03/2024 10:20:30".into();
        now.created = "01/02/2023 08:09:10".into();
        now.attrs |= READONLY | HIDDEN;
        assert!(write(&file, &before, &now).is_empty());
        let back = read(&file).unwrap();
        assert_eq!(back.modified, "05/03/2024 10:20:30");
        #[cfg(windows)]
        {
            assert_eq!(back.created, "01/02/2023 08:09:10");
            assert!(back.attrs & READONLY != 0 && back.attrs & HIDDEN != 0);
            let mut undo = back.clone();
            undo.attrs &= !(READONLY | HIDDEN);
            assert!(write(&file, &back, &undo).is_empty());
            assert_eq!(read(&file).unwrap().attrs & (READONLY | HIDDEN), 0);
        }
        assert!(parse("pas une date").is_none());
        std::fs::remove_dir_all(root).unwrap();
    }
}
