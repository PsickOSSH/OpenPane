//! Mode administrateur : relance l'application avec les droits de l'administrateur.

use crate::i18n::tr;
use std::path::PathBuf;

#[cfg(windows)]
pub fn is_elevated() -> bool {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    // SAFETY: lecture de l'état du processus ; le jeton est refermé.
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut info = TOKEN_ELEVATION::default();
        let mut size = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut info as *mut _ as *mut _),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut size,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && info.TokenIsElevated != 0
    }
}

#[cfg(not(windows))]
pub fn is_elevated() -> bool {
    false
}

/// Texte de la ligne de commande : chaque dossier entre guillemets, sans guillemet interne.
pub fn arguments(left: &PathBuf, right: &PathBuf) -> String {
    let quote = |p: &PathBuf| format!("\"{}\"", p.display().to_string().trim_end_matches('\\').replace('"', ""));
    format!("--left {} --right {}", quote(left), quote(right))
}

/// Lance une nouvelle copie avec les droits de l'administrateur (Windows demande confirmation).
#[cfg(windows)]
pub fn relaunch(left: &PathBuf, right: &PathBuf) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::{w, PCWSTR};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let file: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
    let params: Vec<u16> = arguments(left, right).encode_utf16().chain([0]).collect();
    // SAFETY: chaînes terminées par zéro.
    let result = unsafe {
        ShellExecuteW(None, w!("runas"), PCWSTR(file.as_ptr()), PCWSTR(params.as_ptr()), PCWSTR::null(), SW_SHOWNORMAL)
    };
    if result.0 as usize > 32 {
        Ok(())
    } else {
        Err(tr("Le lancement en administrateur a été refusé ou annulé").into())
    }
}

#[cfg(not(windows))]
pub fn relaunch(_: &PathBuf, _: &PathBuf) -> Result<(), String> {
    Err(tr("Mode administrateur disponible seulement sous Windows").into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_line() {
        let args = arguments(&PathBuf::from(r"C:\Program Files\"), &PathBuf::from("D:\\a \"b"));
        assert_eq!(args, r#"--left "C:\Program Files" --right "D:\a b""#);
        // L'essai n'est pas lancé en administrateur ; la fonction répond sans erreur.
        let _ = is_elevated();
    }
}
