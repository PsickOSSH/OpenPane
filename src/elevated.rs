//! Quand Windows refuse faute de droits, on lui redemande l'opération : il affiche alors sa
//! demande d'autorisation d'administrateur et, si elle est acceptée, fait le travail. La
//! progression reste celle de l'application.

use std::path::{Path, PathBuf};

pub enum Task {
    /// (source, cible exacte)
    Copy(PathBuf, PathBuf),
    Move(PathBuf, PathBuf),
    /// `permanent` : sans passer par la corbeille.
    Delete { item: PathBuf, permanent: bool },
    Rename(PathBuf, String),
}

/// Refus pour manque de droits, tel que l'écrit une erreur de Windows.
pub fn refused(message: &str) -> bool {
    message.contains("(os error 5)")
}

#[cfg(not(windows))]
pub fn run(_: &[Task]) -> Result<(), String> {
    Err(crate::i18n::tr("Disponible seulement sous Windows").into())
}

#[cfg(windows)]
pub fn run(tasks: &[Task]) -> Result<(), String> {
    perform(tasks, true)
}

/// `elevate` : demander les droits (toujours, hors des essais).
#[cfg(windows)]
fn perform(tasks: &[Task], elevate: bool) -> Result<(), String> {
    use crate::i18n::tr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, IBindCtx, CLSCTX_ALL, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{
        FileOperation, IFileOperation, IShellItem, SHCreateItemFromParsingName, FOFX_REQUIREELEVATION, FOFX_SHOWELEVATIONPROMPT,
        FOF_ALLOWUNDO, FOF_SILENT,
    };
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

    let wide = |text: &std::ffi::OsStr| -> Vec<u16> { text.encode_wide().chain(Some(0)).collect() };
    let denied = || tr("Autorisation d'administrateur refusée ou opération interrompue").to_string();
    // SAFETY: objets COM créés et utilisés sur ce seul fil ; chaînes terminées par zéro.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let item = |path: &Path| -> Result<IShellItem, String> {
            let full = std::path::absolute(path).map_err(|e| e.to_string())?;
            let text = wide(full.as_os_str());
            SHCreateItemFromParsingName(PCWSTR(text.as_ptr()), None::<&IBindCtx>).map_err(|e| format!("{} : {}", full.display(), e.message()))
        };
        let work: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL).map_err(|e| e.message())?;
        // Pas de « oui à tout » : s'il faut remplacer un fichier, Windows le demande.
        let mut flags = FOF_SILENT;
        if elevate {
            flags |= FOFX_SHOWELEVATIONPROMPT | FOFX_REQUIREELEVATION;
        }
        if tasks.iter().any(|t| matches!(t, Task::Delete { permanent: false, .. })) {
            flags |= FOF_ALLOWUNDO;
        }
        work.SetOperationFlags(flags).map_err(|e| e.message())?;
        let owner = GetForegroundWindow();
        if !owner.is_invalid() {
            let _ = work.SetOwnerWindow(owner);
        }
        for task in tasks {
            match task {
                Task::Copy(from, to) | Task::Move(from, to) => {
                    let (Some(folder), Some(name)) = (to.parent(), to.file_name()) else { continue };
                    let (source, folder, name) = (item(from)?, item(folder)?, wide(name));
                    let name = PCWSTR(name.as_ptr());
                    if matches!(task, Task::Move(..)) {
                        work.MoveItem(&source, &folder, name, None).map_err(|e| e.message())?;
                    } else {
                        work.CopyItem(&source, &folder, name, None).map_err(|e| e.message())?;
                    }
                }
                Task::Delete { item: path, .. } => work.DeleteItem(&item(path)?, None).map_err(|e| e.message())?,
                Task::Rename(path, name) => {
                    let name = wide(name.as_ref());
                    work.RenameItem(&item(path)?, PCWSTR(name.as_ptr()), None).map_err(|e| e.message())?;
                }
            }
        }
        work.PerformOperations().map_err(|_| denied())?;
        if work.GetAnyOperationsAborted().map_err(|e| e.message())?.as_bool() {
            return Err(denied());
        }
    }
    Ok(())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// Les quatre opérations, sans demande de droits, dans un dossier provisoire.
    #[test]
    fn copies_moves_and_renames() {
        let root = crate::archive::temp_dir("droits").unwrap();
        let (source, dest) = (root.join("a.txt"), root.join("vers"));
        std::fs::write(&source, "x").unwrap();
        std::fs::create_dir(&dest).unwrap();
        perform(&[Task::Copy(source.clone(), dest.join("b.txt"))], false).unwrap();
        assert!(source.exists() && dest.join("b.txt").is_file());
        perform(&[Task::Move(source.clone(), dest.join("c.txt"))], false).unwrap();
        assert!(!source.exists() && dest.join("c.txt").is_file());
        perform(&[Task::Rename(dest.join("c.txt"), "d.txt".into())], false).unwrap();
        assert!(dest.join("d.txt").is_file());
        assert!(refused("Accès refusé. (os error 5)") && !refused("introuvable (os error 2)"));
        std::fs::remove_dir_all(root).unwrap();
    }
}
