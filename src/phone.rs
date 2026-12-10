//! Téléphone (ou appareil photo) branché en USB. Il n'a pas de lettre de lecteur : on y accède
//! comme l'Explorateur, par les objets de Windows.
//!
//! Chemin fictif : « ::Phone\Nom de l'appareil\Stockage interne\DCIM ».

#[allow(unused_imports)]
use crate::i18n::tr;
use std::path::{Path, PathBuf};

pub const ROOT: &str = "::Phone";

#[derive(Clone)]
pub enum Op {
    /// Du téléphone vers un dossier du disque (`open` : ouvrir ensuite le premier fichier).
    CopyOut { items: Vec<PathBuf>, dest: PathBuf, open: bool },
    /// Du disque vers un dossier du téléphone.
    CopyIn { files: Vec<PathBuf>, folder: PathBuf },
    Delete(Vec<PathBuf>),
    Rename { item: PathBuf, name: String },
    MakeDir { folder: PathBuf, name: String },
}

pub fn is_phone(path: &Path) -> bool {
    path.starts_with(ROOT)
}

/// Noms des appareils trouvés sur le réseau (les autres sont branchés en USB).
static NETWORK: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Serveur multimédia du réseau (pour choisir son icône) ?
pub fn is_network(name: &str) -> bool {
    NETWORK.lock().is_ok_and(|list| list.iter().any(|n| n == name))
}

pub fn device_path(name: &str) -> PathBuf {
    Path::new(ROOT).join(name)
}

/// L'appareil lui-même : on ne remonte pas plus haut.
pub fn is_root(path: &Path) -> bool {
    is_phone(path) && parts(path).len() <= 1
}

/// Noms successifs : appareil, puis dossiers.
fn parts(path: &Path) -> Vec<String> {
    path.strip_prefix(ROOT)
        .map(|rest| rest.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect())
        .unwrap_or_default()
}

/// « Nom de l'appareil\Stockage interne\… », pour la barre du chemin.
pub fn display(path: &Path) -> String {
    parts(path).join("\\")
}

/// Début du texte d'un champ qui désigne un dossier d'un appareil.
const PREFIX: &str = "Appareil : ";

pub fn to_text(path: &Path) -> String {
    format!("{PREFIX}{}", display(path))
}

pub fn from_text(text: &str) -> Option<PathBuf> {
    let rest = text.trim().strip_prefix(PREFIX)?;
    let parts: Vec<&str> = rest.split(['\\', '/']).filter(|p| !p.is_empty()).collect();
    (!parts.is_empty()).then(|| parts.iter().fold(PathBuf::from(ROOT), |path, part| path.join(part)))
}

#[cfg(windows)]
pub use platform::{devices, list, run};

#[cfg(not(windows))]
pub fn devices() -> Vec<(String, PathBuf)> {
    Vec::new()
}

#[cfg(not(windows))]
pub fn list(_: &Path) -> Result<Vec<crate::fs::Entry>, String> {
    Err(tr("Téléphone : Windows seulement").into())
}

#[cfg(not(windows))]
pub fn run(_: &Op) -> Result<usize, String> {
    Err(tr("Téléphone : Windows seulement").into())
}

#[cfg(windows)]
mod platform {
    #[allow(unused_imports)]
    use crate::i18n::tr;
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, SystemTime};

    use windows::core::{Interface, PCWSTR, PWSTR};
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, IBindCtx, CLSCTX_ALL, COINIT_APARTMENTTHREADED};
    use windows::Win32::System::SystemServices::SFGAO_FOLDER;
    use windows::Win32::UI::Shell::PropertiesSystem::PSGetPropertyKeyFromName;
    use windows::Win32::UI::Shell::{
        BHID_EnumItems, FOLDERID_ComputerFolder, FileOperation, IEnumShellItems, IFileOperation, IShellItem, IShellItem2,
        SHCreateItemFromParsingName, SHGetKnownFolderItem, FOF_NOCONFIRMMKDIR, KF_FLAG_DEFAULT, SIGDN_DESKTOPABSOLUTEPARSING,
        SIGDN_NORMALDISPLAY,
    };

    use super::{parts, Op};
    use crate::fs::Entry;

    fn init() {
        // SAFETY: initialise COM sur le fil courant ; sans effet s'il l'est déjà.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
    }

    fn wide(text: &std::ffi::OsStr) -> Vec<u16> {
        text.encode_wide().chain(Some(0)).collect()
    }

    /// Copie une chaîne rendue par Windows puis la libère.
    unsafe fn take(text: PWSTR) -> String {
        let out = text.to_string().unwrap_or_default();
        CoTaskMemFree(Some(text.0 as *const _));
        out
    }

    unsafe fn key(name: &str) -> Option<PROPERTYKEY> {
        let name = wide(name.as_ref());
        let mut key = PROPERTYKEY::default();
        PSGetPropertyKeyFromName(PCWSTR(name.as_ptr()), &mut key).ok()?;
        Some(key)
    }

    unsafe fn display_name(item: &IShellItem) -> String {
        item.GetDisplayName(SIGDN_NORMALDISPLAY).map(|n| take(n)).unwrap_or_default()
    }

    /// Nom complet, avec l'extension même si l'Explorateur la masque.
    unsafe fn file_name(item: &IShellItem) -> String {
        let full = item
            .cast::<IShellItem2>()
            .ok()
            .zip(key("System.FileName"))
            .and_then(|(i, k)| i.GetString(&k).ok())
            .map(|n| take(n))
            .filter(|n| !n.is_empty());
        full.unwrap_or_else(|| display_name(item))
    }

    unsafe fn is_folder(item: &IShellItem) -> bool {
        item.GetAttributes(SFGAO_FOLDER).is_ok_and(|a| a.0 & SFGAO_FOLDER.0 != 0)
    }

    unsafe fn children(folder: &IShellItem) -> windows::core::Result<Vec<IShellItem>> {
        let list: IEnumShellItems = folder.BindToHandler(None::<&IBindCtx>, &BHID_EnumItems)?;
        let mut out = Vec::new();
        loop {
            let mut next = [None];
            let mut got = 0;
            let result = list.Next(&mut next, Some(&mut got));
            match next[0].take() {
                Some(item) if got == 1 => out.push(item),
                _ => {
                    result?;
                    break;
                }
            }
        }
        Ok(out)
    }

    unsafe fn computer() -> windows::core::Result<IShellItem> {
        SHGetKnownFolderItem(&FOLDERID_ComputerFolder, KF_FLAG_DEFAULT, None)
    }

    /// Appareils de « Ce PC » sans lettre de lecteur : branchés en USB (téléphone, appareil
    /// photo) ou serveurs multimédia du réseau (Freebox Server).
    pub fn devices() -> Vec<(String, PathBuf)> {
        init();
        // SAFETY: lecture seule des objets de « Ce PC ».
        unsafe {
            let Ok(items) = computer().and_then(|c| children(&c)) else { return Vec::new() };
            items
                .iter()
                .filter_map(|i| {
                    let id = i.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING).map(|n| take(n)).ok().filter(|id| is_device(id))?;
                    let name = display_name(i);
                    if id.to_lowercase().contains("\\uuid:") {
                        if let Ok(mut network) = super::NETWORK.lock() {
                            if !network.contains(&name) {
                                network.push(name.clone());
                            }
                        }
                    }
                    let path = super::device_path(&name);
                    Some((name, path))
                })
                .collect()
        }
    }

    /// D'après son identifiant Windows : appareil USB ou appareil du réseau.
    fn is_device(parsing_name: &str) -> bool {
        let n = parsing_name.to_lowercase();
        n.contains("usb#vid") || n.contains("\\uuid:")
    }

    /// Objet Windows d'un chemin du téléphone, retrouvé nom par nom.
    unsafe fn resolve(path: &Path) -> Result<IShellItem, String> {
        let mut item = computer().map_err(|e| e.message())?;
        for part in parts(path) {
            let found = children(&item)
                .map_err(|e| e.message())?
                .into_iter()
                .find(|c| file_name(c) == part || display_name(c) == part);
            item = found.ok_or_else(|| tf!("« {part} » est introuvable : le téléphone est-il toujours branché et déverrouillé ?"))?;
        }
        Ok(item)
    }

    /// Date de Windows (centaines de nanosecondes depuis 1601).
    fn to_time(low: u32, high: u32) -> Option<SystemTime> {
        let ticks = (u64::from(high) << 32) | u64::from(low);
        let since_1970 = ticks.checked_sub(116_444_736_000_000_000)?;
        SystemTime::UNIX_EPOCH.checked_add(Duration::from_micros(since_1970 / 10))
    }

    pub fn list(path: &Path) -> Result<Vec<Entry>, String> {
        init();
        // SAFETY: lecture seule.
        unsafe {
            let folder = resolve(path)?;
            let items = children(&folder).map_err(|e| e.message())?;
            if items.is_empty() && parts(path).len() == 1 {
                return Err(tr("Rien à voir (sur un téléphone : déverrouillez-le et choisissez « Transfert de fichiers »)").into());
            }
            let (size_key, date_key) = (key("System.Size"), key("System.DateModified"));
            Ok(items
                .iter()
                .map(|item| {
                    let name = file_name(item);
                    let detail = item.cast::<IShellItem2>().ok();
                    let size = detail.as_ref().zip(size_key.as_ref()).and_then(|(d, k)| d.GetUInt64(k).ok()).unwrap_or(0);
                    let modified = detail
                        .as_ref()
                        .zip(date_key.as_ref())
                        .and_then(|(d, k)| d.GetFileTime(k).ok())
                        .and_then(|t| to_time(t.dwLowDateTime, t.dwHighDateTime));
                    Entry {
                        path: path.join(&name),
                        name,
                        is_dir: is_folder(item),
                        is_link: false,
                        size,
                        modified,
                        created: None,
                        accessed: None,
                        attrs: 0,
                        hidden: false,
                        system: false,
                    }
                })
                .collect())
        }
    }

    unsafe fn disk_item(path: &Path) -> Result<IShellItem, String> {
        let text = wide(path.as_os_str());
        SHCreateItemFromParsingName(PCWSTR(text.as_ptr()), None::<&IBindCtx>).map_err(|e| format!("{} : {}", path.display(), e.message()))
    }

    /// Exécute une opération avec les fenêtres de Windows (progression, « remplacer ? »).
    pub fn run(op: &Op) -> Result<usize, String> {
        init();
        // SAFETY: objets COM créés et utilisés sur ce seul fil.
        unsafe {
            let work: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL).map_err(|e| e.message())?;
            work.SetOperationFlags(FOF_NOCONFIRMMKDIR).map_err(|e| e.message())?;
            let fail = |e: windows::core::Error| e.message();
            let count = match op {
                Op::CopyOut { items, dest, .. } => {
                    let folder = disk_item(dest)?;
                    for item in items {
                        work.CopyItem(&resolve(item)?, &folder, PCWSTR::null(), None).map_err(fail)?;
                    }
                    items.len()
                }
                Op::CopyIn { files, folder } => {
                    let folder = resolve(folder)?;
                    for file in files {
                        work.CopyItem(&disk_item(file)?, &folder, PCWSTR::null(), None).map_err(fail)?;
                    }
                    files.len()
                }
                Op::Delete(items) => {
                    for item in items {
                        work.DeleteItem(&resolve(item)?, None).map_err(fail)?;
                    }
                    items.len()
                }
                Op::Rename { item, name } => {
                    let name = wide(name.as_ref());
                    work.RenameItem(&resolve(item)?, PCWSTR(name.as_ptr()), None).map_err(fail)?;
                    1
                }
                Op::MakeDir { folder, name } => {
                    let name = wide(name.as_ref());
                    // 0x10 : un dossier.
                    work.NewItem(&resolve(folder)?, 0x10, PCWSTR(name.as_ptr()), PCWSTR::null(), None).map_err(fail)?;
                    1
                }
            };
            work.PerformOperations().map_err(fail)?;
            if work.GetAnyOperationsAborted().map_err(fail)?.as_bool() {
                return Err(tr("Opération interrompue").into());
            }
            Ok(count)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Avec la Freebox visible dans « Ce PC » : lit ses dossiers, sans rien modifier.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn real_freebox() {
        let (name, device) = devices().into_iter().find(|d| d.0.contains("Freebox")).expect("pas de Freebox dans « Ce PC »");
        let top = list(&device).unwrap();
        println!("{name} : {:?}", top.iter().map(|e| &e.name).collect::<Vec<_>>());
        let files = top.iter().find(|e| e.name == "Fichiers").expect("dossier Fichiers");
        println!("Fichiers : {} élément(s)", list(&files.path).unwrap().len());
    }

    #[test]
    fn paths() {
        let device = device_path("Mon téléphone");
        assert!(is_phone(&device) && is_root(&device));
        let inside = device.join("Stockage interne").join("DCIM");
        assert!(!is_root(&inside));
        assert_eq!(display(&inside), "Mon téléphone\\Stockage interne\\DCIM");
        assert!(!is_phone(Path::new("C:\\Users")));
    }

    /// Avec un téléphone branché : lit ses dossiers et copie un petit fichier vers le disque.
    /// Rien n'est modifié sur le téléphone. `cargo test real_phone -- --ignored --nocapture`
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn real_phone() {
        let found = devices();
        println!("appareils : {}", found.len());
        let (_, device) = found.first().expect("aucun téléphone branché").clone();
        let storage = list(&device).unwrap();
        println!("espaces de stockage : {}", storage.len());
        let mut queue: Vec<PathBuf> = storage.iter().filter(|e| e.is_dir).map(|e| e.path.clone()).collect();
        let mut looked = 0;
        while let Some(folder) = queue.pop() {
            let entries = list(&folder).unwrap();
            looked += 1;
            if let Some(file) = entries.iter().find(|e| !e.is_dir && e.size > 0 && e.size < 2_000_000) {
                assert!(file.modified.is_some(), "date lue");
                let dest = crate::archive::temp_dir("telephone").unwrap();
                run(&Op::CopyOut { items: vec![file.path.clone()], dest: dest.clone(), open: false }).unwrap();
                let copy = std::fs::metadata(dest.join(&file.name)).expect("copié avec son nom complet");
                assert_eq!(copy.len(), file.size);
                println!("copie vérifiée ({} octets) après {looked} dossier(s)", file.size);
                std::fs::remove_dir_all(dest).unwrap();
                return;
            }
            if looked < 60 {
                queue.extend(entries.into_iter().filter(|e| e.is_dir).map(|e| e.path));
            }
        }
        panic!("aucun petit fichier trouvé");
    }
}
