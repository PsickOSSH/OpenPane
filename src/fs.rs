//! Lecture des dossiers et des lecteurs.

use crate::i18n::tr;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub is_link: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub created: Option<SystemTime>,
    pub accessed: Option<SystemTime>,
    /// Attributs Windows (1 lecture seule, 2 caché, 4 système, 32 archive).
    pub attrs: u32,
    pub hidden: bool,
    pub system: bool,
}

impl Entry {
    pub fn from_meta(path: PathBuf, meta: &fs::Metadata) -> Entry {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        #[cfg(windows)]
        let (hidden, system, link, dir_attr, attrs) = {
            use std::os::windows::fs::MetadataExt;
            let a = meta.file_attributes();
            (a & 0x2 != 0, a & 0x4 != 0, a & 0x400 != 0, a & 0x10 != 0, a)
        };
        #[cfg(not(windows))]
        let (hidden, system, link, dir_attr, attrs) =
            (name.starts_with('.'), false, meta.file_type().is_symlink(), meta.is_dir(), 0);
        let is_link = link && (meta.file_type().is_symlink() || dir_attr);
        let is_dir = meta.is_dir() || dir_attr;
        Entry {
            name,
            path,
            is_dir,
            is_link,
            size: if is_dir { 0 } else { meta.len() },
            modified: meta.modified().ok(),
            created: meta.created().ok(),
            accessed: meta.accessed().ok(),
            attrs,
            hidden,
            system,
        }
    }

    /// Attributs en lettres : R lecture seule, C caché, S système, A à archiver.
    pub fn attribute_letters(&self) -> String {
        [(1, 'R'), (2, 'C'), (4, 'S'), (32, 'A')].iter().filter(|(bit, _)| self.attrs & bit != 0).map(|(_, c)| *c).collect()
    }

    pub fn stat(path: &Path) -> Option<Entry> {
        let meta = fs::symlink_metadata(path).ok()?;
        Some(Entry::from_meta(path.to_path_buf(), &meta))
    }

    pub fn extension(&self) -> String {
        if self.is_dir {
            return String::new();
        }
        self.path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
    }

    /// Masqué par défaut : caché ET système. Un élément seulement caché reste
    /// affiché, en grisé (comme observé sur l'original).
    pub fn concealed(&self) -> bool {
        self.hidden && (self.system || cfg!(not(windows)))
    }

    pub fn type_name(&self) -> String {
        if self.is_dir {
            return if self.is_link { tr("Jonction").into() } else { tr("Dossier").into() };
        }
        let ext = self.extension();
        if ext.is_empty() {
            tr("Fichier").into()
        } else {
            tf!("Fichier {}", ext.to_uppercase())
        }
    }

    pub fn is_image(&self) -> bool {
        matches!(self.extension().as_str(), "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "ico")
    }
}

pub fn read_dir(path: &Path) -> Result<Vec<Entry>, String> {
    let iter = fs::read_dir(path).map_err(|e| tf!("Impossible d'ouvrir le dossier : {e}"))?;
    let mut out = Vec::new();
    for item in iter.flatten() {
        if let Ok(meta) = item.metadata() {
            out.push(Entry::from_meta(item.path(), &meta));
        }
    }
    Ok(out)
}

/// Parcours récursif sans suivre les liens ; `visit` renvoie false pour arrêter.
pub fn walk(root: &Path, recurse: bool, visit: &mut dyn FnMut(&Entry) -> bool) -> bool {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = read_dir(&dir) else { continue };
        for e in entries {
            if !visit(&e) {
                return false;
            }
            if recurse && e.is_dir && !e.is_link {
                stack.push(e.path.clone());
            }
        }
    }
    true
}

/// (taille totale, nombre de fichiers, nombre de dossiers)
pub fn tree_size(path: &Path) -> (u64, u64, u64) {
    let mut total = (0, 0, 0);
    walk(path, true, &mut |e| {
        if e.is_dir {
            total.2 += 1;
        } else {
            total.0 += e.size;
            total.1 += 1;
        }
        true
    });
    total
}

#[derive(Clone)]
pub struct Drive {
    pub path: PathBuf,
    pub label: String,
}

#[cfg(windows)]
fn wide(s: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    s.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
pub fn drives() -> Vec<Drive> {
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW};
    // SAFETY: appels sans pointeur ou avec des tampons de la taille annoncée.
    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for i in 0..26u8 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let letter = (b'A' + i) as char;
        let path = PathBuf::from(format!("{letter}:\\"));
        let w = wide(&path);
        let mut name = [0u16; 261];
        let kind = unsafe { GetDriveTypeW(w.as_ptr()) };
        // Seuls les disques fixes sont interrogés : un lecteur réseau peut bloquer.
        let ok = kind == 3
            && unsafe {
                GetVolumeInformationW(
                    w.as_ptr(),
                    name.as_mut_ptr(),
                    name.len() as u32,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    0,
                )
            } != 0;
        let len = name.iter().position(|&c| c == 0).unwrap_or(0);
        let mut label = String::from_utf16_lossy(&name[..len]);
        if !ok || label.is_empty() {
            label = match kind {
                2 => tr("Disque amovible"),
                4 => tr("Lecteur réseau"),
                5 => tr("Lecteur CD"),
                _ => tr("Disque local"),
            }
            .into();
        }
        out.push(Drive { path, label: format!("{label} ({letter}:)") });
    }
    out
}

#[cfg(not(windows))]
pub fn drives() -> Vec<Drive> {
    vec![Drive { path: PathBuf::from("/"), label: tr("Système").into() }]
}

/// (libre, total) en octets.
#[cfg(windows)]
pub fn disk_space(path: &Path) -> Option<(u64, u64)> {
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let w = wide(path);
    let (mut free, mut total) = (0u64, 0u64);
    // SAFETY: chaîne terminée par zéro et pointeurs valides.
    let ok = unsafe { GetDiskFreeSpaceExW(w.as_ptr(), &mut free, &mut total, std::ptr::null_mut()) };
    (ok != 0).then_some((free, total))
}

#[cfg(not(windows))]
pub fn disk_space(_path: &Path) -> Option<(u64, u64)> {
    None
}

/// Programmes choisis par type de fichier : images, vidéos, sons (vide : celui de Windows).
static OPENERS: std::sync::Mutex<[String; 3]> = std::sync::Mutex::new([String::new(), String::new(), String::new()]);

pub const OPENER_KINDS: [(&str, &str); 3] = [("image", "Images"), ("video", "Vidéos"), ("audio", "Sons")];

pub fn openers() -> [String; 3] {
    OPENERS.lock().unwrap().clone()
}

pub fn set_openers(values: [String; 3]) {
    *OPENERS.lock().unwrap() = values;
}

/// Famille d'un fichier d'après son extension : 0 image, 1 vidéo, 2 son.
fn opener_kind(path: &Path) -> Option<usize> {
    let ext = path.extension()?.to_string_lossy().to_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "tif" | "tiff" | "ico" | "heic" | "avif" => Some(0),
        "mp4" | "mkv" | "avi" | "mov" | "wmv" | "webm" | "m4v" | "mpg" | "mpeg" | "flv" | "ts" => Some(1),
        "mp3" | "flac" | "wav" | "ogg" | "m4a" | "aac" | "wma" | "opus" => Some(2),
        _ => None,
    }
}

/// Ouvre un fichier avec le programme choisi pour son type, sinon avec celui de Windows.
pub fn open_with_system(path: &Path) -> Result<(), String> {
    if let Some(kind) = opener_kind(path) {
        let program = openers()[kind].clone();
        if !program.trim().is_empty() && Path::new(program.trim()).is_file() {
            return std::process::Command::new(program.trim())
                .arg(path)
                .spawn()
                .map(|_| ())
                .map_err(|e| tf!("Impossible de lancer {} : {e}", program.trim()));
        }
    }
    open_default(path)
}

/// Ouvre un fichier avec le programme associé, exactement comme « Ouvrir » du clic droit : les
/// avertissements de Windows (programme inconnu, demande d'administrateur) s'affichent.
#[cfg(windows)]
pub fn open_default(path: &Path) -> Result<(), String> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::ERROR_CANCELLED;
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_INVOKEIDLIST, SHELLEXECUTEINFOW};
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SW_SHOWNORMAL};

    let file = wide(path);
    let dir = wide(path.parent().unwrap_or(path));
    // Une adresse Internet n'est pas un fichier : Windows l'ouvre directement.
    let address = path.as_os_str().to_string_lossy().starts_with("https://");
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: if address { 0 } else { SEE_MASK_INVOKEIDLIST },
        // SAFETY: la fenêtre au premier plan porte les avertissements de Windows.
        hwnd: unsafe { GetForegroundWindow() },
        lpFile: PCWSTR(file.as_ptr()),
        lpDirectory: if address { PCWSTR::null() } else { PCWSTR(dir.as_ptr()) },
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: structure complète, chaînes terminées par zéro et vivantes pendant l'appel.
    match unsafe { ShellExecuteExW(&mut info) } {
        Ok(()) => Ok(()),
        // La personne a répondu « Non » : ce n'est pas une erreur.
        Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => Ok(()),
        Err(_) => Err(tr("Windows n'a pas pu ouvrir ce fichier").into()),
    }
}

#[cfg(not(windows))]
pub fn open_default(path: &Path) -> Result<(), String> {
    std::process::Command::new("xdg-open").arg(path).spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// Identifiant Windows de la corbeille.
pub const TRASH_SHELL_NAME: &str = "::{645FF040-5081-101B-9F08-00AA002F954E}";

/// Chemin fictif de la corbeille. « : » est interdit dans un nom de fichier :
/// rien ne peut donc être écrit « dans » ce chemin par erreur.
pub fn trash_path() -> PathBuf {
    PathBuf::from("::Corbeille")
}

pub fn is_trash(path: &Path) -> bool {
    path.as_os_str() == "::Corbeille"
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_else(|| "/".into())
}

pub fn root_dir() -> PathBuf {
    if cfg!(windows) {
        PathBuf::from("C:\\")
    } else {
        PathBuf::from("/")
    }
}

#[cfg(all(test, windows))]
mod launch_tests {
    /// Lance vraiment un petit programme d'essai : `cargo test really_launches -- --ignored`.
    #[test]
    #[ignore]
    fn really_launches() {
        let root = crate::archive::temp_dir("lancement").unwrap();
        let script = root.join("essai à lancer.cmd");
        std::fs::write(&script, "@echo off\r\necho ok> fait.txt\r\n").unwrap();
        super::open_default(&script).unwrap();
        let mark = root.join("fait.txt");
        for _ in 0..50 {
            if mark.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert!(mark.exists(), "le programme a tourné, dans son dossier");
    }
}
