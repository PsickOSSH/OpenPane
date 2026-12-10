//! Raccourci global Win+Maj+E : ouvre une nouvelle fenêtre de l'application, où que l'on soit dans Windows.
//! Si une autre fenêtre de l'application l'a déjà réservé, celle-ci n'y touche pas.

#[cfg(windows)]
pub fn register_new_window() {
    std::thread::spawn(|| {
        use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, HOT_KEY_MODIFIERS, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN};
        use windows::Win32::UI::WindowsAndMessaging::{GetMessageW, MSG, WM_HOTKEY};
        // SAFETY: boucle de messages propre à ce fil ; le raccourci disparaît avec le processus.
        unsafe {
            let modifiers = HOT_KEY_MODIFIERS(MOD_WIN.0 | MOD_SHIFT.0 | MOD_NOREPEAT.0);
            if RegisterHotKey(None, 1, modifiers, 'E' as u32).is_err() {
                return;
            }
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                if msg.message == WM_HOTKEY {
                    if let Ok(exe) = std::env::current_exe() {
                        let _ = std::process::Command::new(exe).spawn();
                    }
                }
            }
        }
    });
}

#[cfg(not(windows))]
pub fn register_new_window() {}
