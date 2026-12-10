//! Échanges avec Windows : presse-papiers de fichiers et glisser-déposer.

#[allow(unused_imports)]
use crate::i18n::tr;
use std::path::PathBuf;

#[cfg(not(windows))]
mod platform {
    #[allow(unused_imports)]
    use crate::i18n::tr;
    use std::path::PathBuf;
    pub fn set_files(_: &[PathBuf], _: bool) -> bool {
        false
    }
    pub fn files() -> Option<(Vec<PathBuf>, bool)> {
        None
    }
    pub fn clear() {}
    pub fn cursor_in_window(_: isize) -> Option<(f32, f32)> {
        None
    }
    pub fn cursor_over_window(_: isize) -> bool {
        true
    }
    pub fn shift_down() -> bool {
        false
    }
    pub fn drag_out(_: isize, _: &[PathBuf]) {}
}

#[cfg(windows)]
mod platform {
    #[allow(unused_imports)]
    use crate::i18n::tr;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::path::PathBuf;

    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND, POINT};
    use windows::Win32::Graphics::Gdi::ScreenToClient;
    use windows::Win32::System::Com::{CoTaskMemFree, IBindCtx, IDataObject};
    use windows::Win32::System::DataExchange::*;
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE, GMEM_ZEROINIT};
    use windows::Win32::System::Ole::{DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE};
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_SHIFT};
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::UI::Shell::*;
    use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, GetCursorPos, WindowFromPoint, GA_ROOT};

    const CF_UNICODETEXT: u32 = 13;
    const CF_HDROP: u32 = 15;

    /// Bloc de mémoire globale rempli avec `bytes`.
    unsafe fn global(bytes: &[u8]) -> Option<HGLOBAL> {
        let memory = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, bytes.len().max(1)).ok()?;
        let target = GlobalLock(memory) as *mut u8;
        if target.is_null() {
            let _ = GlobalFree(Some(memory));
            return None;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), target, bytes.len());
        let _ = GlobalUnlock(memory);
        Some(memory)
    }

    unsafe fn put(format: u32, bytes: &[u8]) -> bool {
        let Some(memory) = global(bytes) else { return false };
        // Le presse-papiers devient propriétaire du bloc s'il l'accepte.
        if SetClipboardData(format, Some(HANDLE(memory.0))).is_err() {
            let _ = GlobalFree(Some(memory));
            return false;
        }
        true
    }

    unsafe fn open() -> bool {
        // Un autre programme peut le tenir un court instant.
        for _ in 0..20 {
            if OpenClipboard(None).is_ok() {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        false
    }

    fn utf16_bytes(text: impl Iterator<Item = u16>) -> Vec<u8> {
        text.flat_map(u16::to_le_bytes).collect()
    }

    /// En-tête DROPFILES (décalage, point, zone, UTF-16) puis les noms.
    fn drop_files(files: &[PathBuf]) -> Vec<u8> {
        let mut drop = Vec::new();
        drop.extend(20u32.to_le_bytes());
        drop.extend([0u8; 12]);
        drop.extend(1u32.to_le_bytes());
        for f in files {
            drop.extend(utf16_bytes(f.as_os_str().encode_wide().chain([0])));
        }
        drop.extend([0, 0]);
        drop
    }

    /// Lit une liste de fichiers au format de Windows.
    unsafe fn read_drop(data: HANDLE) -> Vec<PathBuf> {
        let drop = HDROP(data.0);
        (0..DragQueryFileW(drop, u32::MAX, None))
            .map(|i| {
                let mut buffer = vec![0u16; DragQueryFileW(drop, i, None) as usize + 1];
                let n = DragQueryFileW(drop, i, Some(&mut buffer)) as usize;
                PathBuf::from(std::ffi::OsString::from_wide(&buffer[..n]))
            })
            .collect()
    }

    /// Vérifie que Windows relit ce qu'on écrit, sans toucher au presse-papiers.
    #[cfg(test)]
    pub fn encode_and_read(files: &[PathBuf]) -> Vec<PathBuf> {
        // SAFETY: bloc créé, lu puis libéré ici.
        unsafe {
            let memory = global(&drop_files(files)).expect(tr("mémoire"));
            let out = read_drop(HANDLE(memory.0));
            let _ = GlobalFree(Some(memory));
            out
        }
    }

    /// Place des fichiers comme le fait l'Explorateur (avec leur chemin en texte).
    pub fn set_files(files: &[PathBuf], cut: bool) -> bool {
        let drop = drop_files(files);
        let text = files.iter().map(|f| f.display().to_string()).collect::<Vec<_>>().join("\r\n");
        let effect: u32 = if cut { DROPEFFECT_MOVE.0 } else { DROPEFFECT_COPY.0 | DROPEFFECT_LINK.0 };
        // SAFETY: le presse-papiers est ouvert puis refermé sur ce fil.
        unsafe {
            if !open() {
                return false;
            }
            let mut ok = EmptyClipboard().is_ok() && put(CF_HDROP, &drop);
            let preferred = RegisterClipboardFormatW(w!("Preferred DropEffect"));
            ok &= put(preferred, &effect.to_le_bytes());
            put(CF_UNICODETEXT, &utf16_bytes(text.encode_utf16().chain([0])));
            let _ = CloseClipboard();
            ok
        }
    }

    /// (fichiers du presse-papiers, vrai s'ils ont été « coupés »)
    pub fn files() -> Option<(Vec<PathBuf>, bool)> {
        // SAFETY: lecture pendant que le presse-papiers est ouvert.
        unsafe {
            if IsClipboardFormatAvailable(CF_HDROP).is_err() || !open() {
                return None;
            }
            let mut out = Vec::new();
            let mut cut = false;
            if let Ok(data) = GetClipboardData(CF_HDROP) {
                out = read_drop(data);
            }
            let preferred = RegisterClipboardFormatW(w!("Preferred DropEffect"));
            if let Ok(data) = GetClipboardData(preferred) {
                let memory = HGLOBAL(data.0);
                let value = GlobalLock(memory) as *const u32;
                if !value.is_null() {
                    cut = value.read_unaligned() & DROPEFFECT_MOVE.0 != 0;
                    let _ = GlobalUnlock(memory);
                }
            }
            let _ = CloseClipboard();
            (!out.is_empty()).then_some((out, cut))
        }
    }

    pub fn clear() {
        // SAFETY: ouverture puis fermeture sur ce fil.
        unsafe {
            if open() {
                let _ = EmptyClipboard();
                let _ = CloseClipboard();
            }
        }
    }

    fn window(handle: isize) -> HWND {
        HWND(handle as *mut _)
    }

    /// Position de la souris dans la fenêtre, en pixels.
    pub fn cursor_in_window(handle: isize) -> Option<(f32, f32)> {
        // SAFETY: appels de lecture avec un point valide.
        unsafe {
            let mut p = POINT::default();
            GetCursorPos(&mut p).ok()?;
            ScreenToClient(window(handle), &mut p).as_bool().then_some((p.x as f32, p.y as f32))
        }
    }

    pub fn cursor_over_window(handle: isize) -> bool {
        // SAFETY: appels de lecture.
        unsafe {
            let mut p = POINT::default();
            if GetCursorPos(&mut p).is_err() {
                return true;
            }
            GetAncestor(WindowFromPoint(p), GA_ROOT) == window(handle)
        }
    }

    pub fn shift_down() -> bool {
        // SAFETY: lecture de l'état du clavier.
        unsafe { GetAsyncKeyState(VK_SHIFT.0 as i32) < 0 }
    }

    struct Pidl(*mut ITEMIDLIST);

    impl Drop for Pidl {
        fn drop(&mut self) {
            // SAFETY: liste allouée par le Shell.
            unsafe { CoTaskMemFree(Some(self.0 as *const _)) }
        }
    }

    /// Commence un glisser vers un autre programme ; rend la main au relâchement.
    /// Les fichiers doivent être dans un même dossier.
    pub fn drag_out(handle: isize, files: &[PathBuf]) {
        // SAFETY: objets Shell créés et détruits sur le fil de la fenêtre.
        unsafe {
            let pidls: Vec<Pidl> = files
                .iter()
                .filter_map(|f| {
                    let name: Vec<u16> = f.as_os_str().encode_wide().chain([0]).collect();
                    let mut pidl = std::ptr::null_mut();
                    SHParseDisplayName(PCWSTR(name.as_ptr()), None::<&IBindCtx>, &mut pidl, 0, None).ok()?;
                    Some(Pidl(pidl))
                })
                .collect();
            let Some(first) = pidls.first() else { return };
            let Ok(parent) = SHBindToParent::<IShellFolder>(first.0, None) else { return };
            let children: Vec<*const ITEMIDLIST> = pidls.iter().map(|p| ILFindLastID(p.0) as *const _).collect();
            let Ok(data) = parent.GetUIObjectOf::<IDataObject>(window(handle), &children, None) else { return };
            let _ = SHDoDragDrop(Some(window(handle)), &data, None, DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK);
        }
    }
}

pub use platform::*;

/// Les fichiers d'une sélection regroupés par dossier (le premier groupe).
pub fn same_folder(files: &[PathBuf]) -> Vec<PathBuf> {
    let parent = files.first().and_then(|f| f.parent());
    files.iter().filter(|f| f.parent() == parent).cloned().collect()
}

#[cfg(test)]
mod tests {
    #[test]
    #[cfg(windows)]
    fn windows_reads_our_file_list() {
        let files = vec![std::path::PathBuf::from(r"C:\Un dossier\été.txt"), std::path::PathBuf::from(r"D:\b")];
        assert_eq!(super::platform::encode_and_read(&files), files);
    }

    /// Remplace le contenu du presse-papiers : lancé seulement à la demande.
    #[test]
    #[ignore]
    fn clipboard_round_trip() {
        let files = vec![std::path::PathBuf::from(r"C:\Windows\win.ini")];
        assert!(super::set_files(&files, true));
        assert_eq!(super::files(), Some((files, true)));
        super::clear();
        assert_eq!(super::files(), None);
    }
}
