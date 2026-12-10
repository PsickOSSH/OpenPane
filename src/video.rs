//! Lecture de vidéos et de sons dans la fenêtre, par le lecteur intégré à Windows
//! (Media Foundation). Les formats lus sont ceux que Windows sait lire.

#[allow(unused_imports)]
use crate::i18n::tr;
#[cfg(not(windows))]
mod platform {
    #[allow(unused_imports)]
    use crate::i18n::tr;
    pub struct Video;
    impl Video {
        pub fn new(_: isize, _: &std::path::Path) -> Result<Video, String> {
            Err(tr("Lecture non disponible sur ce système").into())
        }
        pub fn place(&self, _: [i32; 4], _: bool) {}
        pub fn playing(&self) -> bool {
            false
        }
        pub fn ready(&self) -> bool {
            false
        }
        pub fn toggle(&self) {}
        pub fn seconds(&self) -> (f64, f64) {
            (0.0, 0.0)
        }
        pub fn seek(&self, _: f64) {}
        pub fn volume(&self, _: f32) {}
    }
}

#[cfg(windows)]
mod platform {
    #[allow(unused_imports)]
    use crate::i18n::tr;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{HWND, SIZE};
    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    use windows::Win32::UI::WindowsAndMessaging::*;

    /// Position en unités de 100 nanosecondes.
    const UNITS: f64 = 10_000_000.0;

    pub struct Video {
        player: IMFPMediaPlayer,
        window: HWND,
    }

    impl Video {
        /// Crée la zone de lecture dans la fenêtre `parent` et lance la lecture.
        pub fn new(parent: isize, path: &Path) -> Result<Video, String> {
            let file: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
            // SAFETY: la zone enfant et le lecteur sont créés ici et détruits dans `drop`.
            unsafe {
                let window = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("STATIC"),
                    w!(""),
                    // Une zone noire : couleur du fond avant l'arrivée de l'image.
                    WS_CHILD | WS_CLIPSIBLINGS | WINDOW_STYLE(0x4),
                    0,
                    0,
                    8,
                    8,
                    Some(HWND(parent as *mut _)),
                    None,
                    None,
                    None,
                )
                .map_err(|e| e.to_string())?;
                let mut player: Option<IMFPMediaPlayer> = None;
                let created = MFPCreateMediaPlayer(
                    PCWSTR(file.as_ptr()),
                    true,
                    MFP_OPTION_NONE,
                    None::<&IMFPMediaPlayerCallback>,
                    Some(window),
                    Some(&mut player),
                );
                match (created, player) {
                    (Ok(()), Some(player)) => Ok(Video { player, window }),
                    (result, _) => {
                        let _ = DestroyWindow(window);
                        Err(result.err().map(|e| e.message()).unwrap_or_else(|| tr("Lecture impossible").into()))
                    }
                }
            }
        }

        /// Place la zone (x, y, largeur, hauteur en pixels dans la fenêtre).
        pub fn place(&self, [x, y, w, h]: [i32; 4], visible: bool) {
            // SAFETY: la zone est vivante tant que `self` existe.
            unsafe {
                let _ = SetWindowPos(
                    self.window,
                    Some(HWND_TOP),
                    x,
                    y,
                    w.max(1),
                    h.max(1),
                    if visible { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW },
                );
                let _ = self.player.UpdateVideo();
            }
        }

        fn state(&self) -> Option<MFP_MEDIAPLAYER_STATE> {
            // SAFETY: simple lecture de l'état.
            unsafe { self.player.GetState().ok() }
        }

        pub fn playing(&self) -> bool {
            self.state() == Some(MFP_MEDIAPLAYER_STATE_PLAYING)
        }

        /// Le fichier est chargé : durée, pause et déplacement fonctionnent.
        pub fn ready(&self) -> bool {
            matches!(
                self.state(),
                Some(s) if s == MFP_MEDIAPLAYER_STATE_PLAYING || s == MFP_MEDIAPLAYER_STATE_PAUSED || s == MFP_MEDIAPLAYER_STATE_STOPPED
            )
        }

        pub fn toggle(&self) {
            // SAFETY: commandes simples du lecteur.
            unsafe {
                let _ = if self.playing() { self.player.Pause() } else { self.player.Play() };
            }
        }

        /// (position, durée) en secondes.
        pub fn seconds(&self) -> (f64, f64) {
            let zero = windows::core::GUID::zeroed(); // MFP_POSITIONTYPE_100NS
            // SAFETY: lecture de propriétés.
            unsafe {
                let read = |value: windows::core::Result<PROPVARIANT>| {
                    value.ok().and_then(|v| i64::try_from(&v).ok()).map(|n| n as f64 / UNITS).unwrap_or(0.0)
                };
                (read(self.player.GetPosition(&zero)), read(self.player.GetDuration(&zero)))
            }
        }

        pub fn seek(&self, seconds: f64) {
            let zero = windows::core::GUID::zeroed();
            let target = PROPVARIANT::from((seconds.max(0.0) * UNITS) as i64);
            // SAFETY: commande du lecteur.
            unsafe {
                let result = self.player.SetPosition(&zero, &target);
                #[cfg(test)]
                println!("SetPosition : {result:?}, état : {:?}", self.state());
                let _ = result;
            }
        }

        /// 0,0 à 1,0.
        pub fn volume(&self, level: f32) {
            // SAFETY: commande du lecteur.
            unsafe {
                let _ = self.player.SetVolume(level.clamp(0.0, 1.0));
            }
        }

        #[allow(dead_code)]
        pub fn native_size(&self) -> Option<(i32, i32)> {
            let mut size = SIZE::default();
            // SAFETY: lecture de la taille d'origine.
            unsafe { self.player.GetNativeVideoSize(Some(&mut size), None).ok().map(|_| (size.cx, size.cy)) }
        }
    }

    impl Drop for Video {
        fn drop(&mut self) {
            // SAFETY: le lecteur est arrêté avant de détruire sa zone.
            unsafe {
                let _ = self.player.Stop();
                let _ = self.player.Shutdown();
                let _ = DestroyWindow(self.window);
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Lecture réelle d'une vidéo du profil : `cargo test -- --ignored`.
        #[test]
        #[ignore]
        fn plays_a_real_video() {
            let home = crate::fs::home_dir();
            let mut video = None;
            for dir in ["Videos", "Downloads", "Documents"] {
                crate::fs::walk(&home.join(dir), true, &mut |e| {
                    if e.extension() == "mp4" && video.is_none() {
                        video = Some(e.path.clone());
                    }
                    video.is_none()
                });
            }
            let Some(path) = video else { return println!("aucune vidéo trouvée") };
            // SAFETY: fenêtre d'essai, détruite à la fin.
            unsafe {
                let parent = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("STATIC"),
                    w!(""),
                    WS_POPUP,
                    0,
                    0,
                    400,
                    300,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap();
                let player = Video::new(parent.0 as isize, &path).expect("lecteur");
                player.place([0, 0, 400, 300], true);
                let started = std::time::Instant::now();
                let mut state = false;
                while started.elapsed().as_secs() < 8 {
                    let mut msg = MSG::default();
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        let _ = DispatchMessageW(&msg);
                    }
                    if player.ready() && player.seconds().1 > 0.0 {
                        state = true;
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                assert!(state, "le lecteur n'est jamais prêt");
                // Comme dans l'application, la boucle de messages de Windows tourne pendant l'attente.
                let wait = |ms: u64| {
                    let begin = std::time::Instant::now();
                    while begin.elapsed().as_millis() < ms as u128 {
                        let mut msg = MSG::default();
                        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                            let _ = DispatchMessageW(&msg);
                        }
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                };
                let (_, duration) = player.seconds();
                wait(600);
                println!("durée : {duration:.1} s, en lecture : {}", player.playing());
                if !player.playing() {
                    player.toggle();
                    wait(800);
                }
                assert!(player.playing(), "lecture");
                let (running, _) = player.seconds();
                assert!(running > 0.2, "la position avance ({running})");
                player.toggle();
                wait(400);
                assert!(!player.playing(), "pause");
                player.seek(duration / 2.0);
                wait(800);
                let (position, _) = player.seconds();
                println!("position après déplacement : {position:.1} s");
                assert!((position - duration / 2.0).abs() < 1.5, "déplacement ({position})");
                drop(player);
                let _ = DestroyWindow(parent);
            }
        }
    }
}

pub use platform::Video;
