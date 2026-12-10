//! Envoi à la corbeille sans la fenêtre de progression de Windows : l'application montre la
//! sienne.

use crate::i18n::tr;
use std::path::PathBuf;

#[cfg(not(windows))]
pub fn delete(items: &[PathBuf]) -> Result<(), String> {
    trash::delete_all(items).map_err(|e| e.to_string())
}

/// Envoie les éléments à la corbeille. Si Windows ne peut pas les y mettre (trop gros, clé USB),
/// il demande avant de les supprimer pour de bon.
#[cfg(windows)]
pub fn delete(items: &[PathBuf]) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, IBindCtx, CLSCTX_ALL, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{
        FileOperation, IFileOperation, IShellItem, SHCreateItemFromParsingName, FOFX_EARLYFAILURE, FOFX_RECYCLEONDELETE,
        FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING,
    };

    let fail = |e: windows::core::Error| e.message();
    // SAFETY: objets COM créés et utilisés sur ce seul fil ; chemins terminés par zéro.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let work: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL).map_err(fail)?;
        work.SetOperationFlags(
            FOF_ALLOWUNDO
                | FOF_SILENT
                | FOF_NOCONFIRMATION
                | FOF_NOERRORUI
                // Jamais de suppression définitive sans demander.
                | FOF_WANTNUKEWARNING
                | FOFX_RECYCLEONDELETE
                | FOFX_EARLYFAILURE,
        )
        .map_err(fail)?;
        for item in items {
            let full = std::path::absolute(item).map_err(|e| e.to_string())?;
            let wide: Vec<u16> = full.as_os_str().encode_wide().chain(Some(0)).collect();
            let object: IShellItem = SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None::<&IBindCtx>).map_err(fail)?;
            work.DeleteItem(&object, None).map_err(fail)?;
        }
        work.PerformOperations().map_err(fail)?;
        if work.GetAnyOperationsAborted().map_err(fail)?.as_bool() {
            return Err(tr("Suppression interrompue (fichier utilisé par un programme ?)").into());
        }
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn empty() -> Result<usize, String> {
    Err(tr("Disponible seulement sous Windows").into())
}

/// Vide la corbeille sans les fenêtres de Windows (la confirmation est faite par
/// l'application). Rend le nombre d'éléments supprimés.
#[cfg(windows)]
pub fn empty() -> Result<usize, String> {
    use windows_sys::Win32::UI::Shell::{SHEmptyRecycleBinW, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI};
    let count = trash::os_limited::list().map(|l| l.len()).unwrap_or(0);
    if trash::os_limited::is_empty().unwrap_or(false) {
        return Ok(0);
    }
    // SAFETY: chemin nul = les corbeilles de tous les disques.
    let result = unsafe { SHEmptyRecycleBinW(std::ptr::null_mut(), std::ptr::null(), SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI) };
    if result < 0 {
        Err(tf!("Windows n'a pas pu vider la corbeille (code {result:#x})"))
    } else {
        Ok(count)
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// Avec la vraie corbeille, sur un dossier provisoire, puis restauré :
    /// `cargo test real_recycle -- --ignored`.
    #[test]
    #[ignore]
    fn real_recycle() {
        let root = crate::archive::temp_dir("corbeille-silencieuse").unwrap();
        let folder = root.join("à jeter");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("a.txt"), "a").unwrap();
        delete(std::slice::from_ref(&folder)).unwrap();
        assert!(!folder.exists());
        let found: Vec<_> = trash::os_limited::list().unwrap().into_iter().filter(|i| i.original_path() == folder).collect();
        assert_eq!(found.len(), 1, "il est dans la corbeille");
        trash::os_limited::restore_all(found).unwrap();
        assert!(folder.join("a.txt").exists());
        std::fs::remove_dir_all(root).unwrap();
    }
}
