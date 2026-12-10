//! Le vrai menu clic droit de Windows, avec en tête les commandes de l'application.
//! Il vit dans son propre fil : sa boucle modale ne bloque pas la fenêtre.

use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

#[derive(Clone)]
pub enum Target {
    /// Aucun objet Windows : seules les commandes de l'application.
    None,
    /// Chemins (ou « ::{…} ») situés dans un même dossier.
    Paths(Vec<String>),
    /// Éléments de la corbeille, par leur identifiant.
    Recycled(Vec<String>),
    /// Le vide d'un dossier : « Nouveau », « Coller », « Propriétés »…
    Background(String),
}

/// Une ligne ajoutée par l'application au menu de Windows.
pub enum Line {
    Separator,
    /// `id` est rendu dans `Choice::Own` ; il doit rester inférieur à 999.
    Item { label: String, id: usize, checked: bool },
    Sub { label: String, lines: Vec<Line> },
}

pub enum Choice {
    /// Identifiant d'une commande de l'application.
    Own(usize),
    /// Une commande de Windows a été lancée.
    Windows,
    /// « Vider la Corbeille » : l'application s'en charge, avec sa propre barre.
    EmptyTrash,
    Nothing,
}

/// Travail confié au fil des menus.
type Request = Box<dyn FnOnce() + Send>;

/// Un seul fil, gardé en vie : les extensions de Windows (7-Zip, Git…) restent chargées, et le
/// menu s'ouvre bien plus vite qu'en les rechargeant à chaque clic.
fn worker() -> &'static Mutex<Sender<Request>> {
    static WORKER: OnceLock<Mutex<Sender<Request>>> = OnceLock::new();
    WORKER.get_or_init(|| {
        let (send, receive) = channel::<Request>();
        std::thread::spawn(move || loop {
            match receive.recv_timeout(Duration::from_millis(40)) {
                Ok(request) => request(),
                // Au repos, le fil répond aux messages de Windows (un fichier copié depuis
                // le menu doit pouvoir être collé ailleurs).
                Err(RecvTimeoutError::Timeout) => platform::answer_windows(),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        });
        Mutex::new(send)
    })
}

fn ask_worker(request: Request) {
    if let Ok(send) = worker().lock() {
        let _ = send.send(request);
    }
}

/// Charge les extensions du menu à l'avance, pour que le premier clic droit soit rapide.
pub fn prepare() {
    ask_worker(Box::new(platform::warm_up));
}

/// Affiche le menu près de la souris : `top`, puis Windows, puis `bottom`.
pub fn show(target: Target, top: Vec<Line>, bottom: Vec<Line>, dark: bool, wake: impl FnOnce() + Send + 'static) -> Receiver<Choice> {
    let (send, receive) = channel();
    ask_worker(Box::new(move || {
        platform::set_dark(dark);
        let _ = send.send(platform::run(&target, &top, &bottom));
        wake();
    }));
    receive
}

#[cfg(not(windows))]
mod platform {
    pub fn set_dark(_: bool) {}

    pub fn answer_windows() {}

    pub fn warm_up() {}

    pub fn run(_: &super::Target, _: &[super::Line], _: &[super::Line]) -> super::Choice {
        super::Choice::Nothing
    }
}

#[cfg(windows)]
mod platform {
    use std::cell::RefCell;
    use std::time::{Duration, Instant};

    use windows::core::{w, Interface, PCSTR, PCWSTR};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
    use windows::Win32::System::Ole::OleInitialize;
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::UI::Shell::*;
    use windows::Win32::UI::WindowsAndMessaging::*;

    use super::{Choice, Line, Target};

    const FIRST_SHELL_ID: u32 = 1000;

    thread_local! {
        /// Menu à qui transmettre les messages des sous-menus (« Envoyer vers »…).
        static ACTIVE: RefCell<Option<IContextMenu>> = const { RefCell::new(None) };
    }

    struct Pidl(*mut ITEMIDLIST);

    impl Drop for Pidl {
        fn drop(&mut self) {
            // SAFETY: la liste a été allouée par le Shell.
            unsafe { ILFree(Some(self.0)) }
        }
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe fn parse(name: &str) -> Option<Pidl> {
        let name = wide(name);
        let mut pidl = std::ptr::null_mut();
        SHParseDisplayName(PCWSTR(name.as_ptr()), None, &mut pidl, 0, None).ok()?;
        Some(Pidl(pidl))
    }

    /// Retrouve dans la corbeille les éléments demandés.
    unsafe fn recycled(ids: &[String]) -> Option<Vec<Pidl>> {
        let bin: IShellItem = SHGetKnownFolderItem(&FOLDERID_RecycleBinFolder, KF_FLAG_DEFAULT, None).ok()?;
        let items: IEnumShellItems = bin.BindToHandler(None, &BHID_EnumItems).ok()?;
        let mut out = Vec::new();
        loop {
            let mut one = [None];
            let mut got = 0;
            if items.Next(&mut one, Some(&mut got)).is_err() || got == 0 {
                break;
            }
            let Some(item) = &one[0] else { break };
            let Ok(name) = item.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING) else { continue };
            let text = name.to_string().unwrap_or_default();
            windows::Win32::System::Com::CoTaskMemFree(Some(name.0 as *const _));
            if ids.iter().any(|i| *i == text) {
                out.push(Pidl(SHGetIDListFromObject(item).ok()?));
            }
        }
        Some(out)
    }

    pub unsafe fn context_menu(hwnd: HWND, target: &Target) -> Option<IContextMenu> {
        if let Target::Background(folder) = target {
            let pidl = parse(folder)?;
            let folder: IShellFolder = SHBindToObject(None, pidl.0, None).ok()?;
            return folder.CreateViewObject(hwnd).ok();
        }
        let pidls: Vec<Pidl> = match target {
            Target::None | Target::Background(_) => return None,
            Target::Paths(paths) => paths.iter().filter_map(|p| parse(p)).collect(),
            Target::Recycled(ids) => recycled(ids)?,
        };
        let first = pidls.first()?;
        let parent: IShellFolder = SHBindToParent(first.0, None).ok()?;
        let children: Vec<*const ITEMIDLIST> = pidls.iter().map(|p| ILFindLastID(p.0) as *const _).collect();
        parent.GetUIObjectOf(hwnd, &children, None).ok()
    }

    unsafe extern "system" fn forward(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _: usize, _: usize) -> LRESULT {
        if matches!(msg, WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR) {
            let handled = ACTIVE.with(|a| {
                let menu = a.borrow().clone()?;
                if let Ok(m3) = menu.cast::<IContextMenu3>() {
                    let mut result = LRESULT(0);
                    m3.HandleMenuMsg2(msg, wp, lp, Some(&mut result)).ok()?;
                    Some(result)
                } else {
                    menu.cast::<IContextMenu2>().ok()?.HandleMenuMsg(msg, wp, lp).ok()?;
                    Some(LRESULT(0))
                }
            });
            if let Some(result) = handled {
                return result;
            }
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }

    unsafe fn append(menu: HMENU, lines: &[Line]) {
        for line in lines {
            match line {
                Line::Separator => {
                    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                }
                Line::Item { label, id, checked } => {
                    let label = wide(&label.replace('&', "&&"));
                    let flags = if *checked { MF_STRING | MF_CHECKED } else { MF_STRING };
                    let _ = AppendMenuW(menu, flags, id + 1, PCWSTR(label.as_ptr()));
                }
                Line::Sub { label, lines } => {
                    let Ok(sub) = CreatePopupMenu() else { continue };
                    append(sub, lines);
                    let label = wide(&label.replace('&', "&&"));
                    // Le sous-menu est détruit avec le menu qui le contient.
                    let _ = AppendMenuW(menu, MF_POPUP | MF_STRING, sub.0 as usize, PCWSTR(label.as_ptr()));
                }
            }
        }
    }

    /// Construit le menu : commandes de l'application et commandes de Windows.
    pub unsafe fn build(hwnd: HWND, target: &Target, top: &[Line], bottom: &[Line]) -> Option<(HMENU, Option<IContextMenu>)> {
        let menu = CreatePopupMenu().ok()?;
        append(menu, top);
        let shell = context_menu(hwnd, target);
        if let Some(shell) = &shell {
            if !top.is_empty() {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            }
            let at = GetMenuItemCount(Some(menu)).max(0) as u32;
            let _ = shell.QueryContextMenu(menu, at, FIRST_SHELL_ID, 0x7FFF, CMF_NORMAL);
            hide_windows_favorites(menu);
        }
        if !bottom.is_empty() {
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            append(menu, bottom);
        }
        Some((menu, shell))
    }

    /// « Ajouter aux Favoris » de Windows range dans les favoris de l'Explorateur : on le retire
    /// du menu pour qu'il ne reste que celui de l'application.
    unsafe fn hide_windows_favorites(menu: HMENU) {
        for i in (0..GetMenuItemCount(Some(menu)).max(0) as u32).rev() {
            if GetMenuItemID(menu, i as i32) < FIRST_SHELL_ID {
                continue; // nos propres lignes
            }
            let mut buf = [0u16; 128];
            let len = GetMenuStringW(menu, i, Some(&mut buf), MF_BYPOSITION).max(0) as usize;
            if is_windows_favorite(&String::from_utf16_lossy(&buf[..len])) {
                let _ = RemoveMenu(menu, i, MF_BYPOSITION);
            }
        }
    }

    /// Texte d'une ligne de menu (« & » marque la lettre soulignée).
    fn is_windows_favorite(label: &str) -> bool {
        let text = label.split('\t').next().unwrap_or("").replace('&', "").to_lowercase();
        matches!(text.trim(), "ajouter aux favoris" | "add to favorites")
    }

    /// Texte de la ligne de menu qui porte ce numéro.
    unsafe fn command_label(menu: HMENU, id: u32) -> String {
        let mut buf = [0u16; 128];
        let len = GetMenuStringW(menu, id, Some(&mut buf), MF_BYCOMMAND).max(0) as usize;
        String::from_utf16_lossy(&buf[..len])
    }

    pub(super) fn is_empty_trash(label: &str) -> bool {
        let text = label.split('\t').next().unwrap_or("").replace('&', "").to_lowercase();
        matches!(text.trim(), "vider la corbeille" | "empty recycle bin")
    }

    /// Traite les messages en attente de Windows.
    pub fn answer_windows() {
        // SAFETY: messages du fil courant.
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    /// Construit une fois les menus d'un fichier, d'un dossier et du vide d'un dossier, sans
    /// rien afficher : Windows charge ses extensions.
    pub fn warm_up() {
        let folder = std::env::temp_dir().display().to_string();
        let program = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
        // SAFETY: menus construits puis détruits sur ce fil.
        unsafe {
            let _ = OleInitialize(None);
            for target in [Target::Paths(vec![program]), Target::Paths(vec![folder.clone()]), Target::Background(folder)] {
                if let Some((menu, _shell)) = build(HWND::default(), &target, &[], &[]) {
                    let _ = DestroyMenu(menu);
                }
            }
        }
    }

    /// Laisse vivre les boîtes de dialogue ouvertes par la commande.
    unsafe fn pump() {
        let started = Instant::now();
        loop {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if started.elapsed() > Duration::from_millis(1200) {
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
    }

    /// Les menus Windows ne suivent le mode sombre que si le programme le demande,
    /// par deux fonctions d'uxtheme.dll exportées sans nom (numéros 135 et 136).
    pub fn set_dark(dark: bool) {
        // SAFETY: signatures connues de ces fonctions depuis Windows 10 1903.
        unsafe {
            let Ok(library) = LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else { return };
            if let Some(f) = GetProcAddress(library, PCSTR(135 as *const u8)) {
                let set_mode: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(f);
                set_mode(if dark { 2 } else { 3 }); // forcer sombre / forcer clair
            }
            if let Some(f) = GetProcAddress(library, PCSTR(136 as *const u8)) {
                let flush: unsafe extern "system" fn() = std::mem::transmute(f);
                flush();
            }
        }
    }

    pub fn run(target: &Target, top: &[Line], bottom: &[Line]) -> Choice {
        // SAFETY: fenêtre, menu et objets Shell sont créés et détruits sur ce seul fil.
        unsafe {
            let _ = OleInitialize(None);
            let Ok(hwnd) = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!(""),
                WS_POPUP | WS_VISIBLE,
                0,
                0,
                0,
                0,
                None,
                None,
                None,
                None,
            ) else {
                return Choice::Nothing;
            };
            let choice = track(hwnd, target, top, bottom);
            let _ = DestroyWindow(hwnd);
            choice
        }
    }

    /// Dossier dans lequel une commande du menu doit s'exécuter : celui où l'on a cliqué, ou
    /// celui qui contient l'élément cliqué.
    fn working_folder(target: &Target) -> Option<String> {
        let folder = match target {
            Target::Background(folder) => std::path::PathBuf::from(folder),
            Target::Paths(paths) => std::path::Path::new(paths.first()?).parent()?.to_path_buf(),
            _ => return None,
        };
        let text = folder.display().to_string();
        (!text.is_empty() && !text.starts_with("::")).then_some(text)
    }

    /// Exécute la commande Windows choisie dans le menu.
    unsafe fn invoke(hwnd: HWND, shell: &IContextMenu, id: u32, folder: Option<String>) -> windows::core::Result<()> {
        let verb = (id - FIRST_SHELL_ID) as usize;
        // Sans dossier de travail, des commandes comme « Git Bash Here » ne savent pas où aller.
        let wide_folder = folder.as_deref().map(wide);
        let short_folder = folder.and_then(|f| std::ffi::CString::new(f).ok());
        let info = CMINVOKECOMMANDINFOEX {
            cbSize: std::mem::size_of::<CMINVOKECOMMANDINFOEX>() as u32,
            fMask: 0x100 | 0x4000, // CMIC_MASK_NOASYNC | CMIC_MASK_UNICODE
            hwnd,
            lpVerb: PCSTR(verb as *const u8),
            lpVerbW: PCWSTR(verb as *const u16),
            lpDirectory: short_folder.as_ref().map_or(PCSTR::null(), |f| PCSTR(f.as_ptr() as *const u8)),
            lpDirectoryW: wide_folder.as_ref().map_or(PCWSTR::null(), |f| PCWSTR(f.as_ptr())),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        shell.InvokeCommand(&info as *const CMINVOKECOMMANDINFOEX as *const CMINVOKECOMMANDINFO)
    }

    unsafe fn track(hwnd: HWND, target: &Target, top: &[Line], bottom: &[Line]) -> Choice {
        let Some((menu, shell)) = build(hwnd, target, top, bottom) else { return Choice::Nothing };
        ACTIVE.with(|a| *a.borrow_mut() = shell.clone());
        let _ = SetWindowSubclass(hwnd, Some(forward), 1, 0);
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        let _ = SetForegroundWindow(hwnd);
        let id = TrackPopupMenuEx(menu, (TPM_RETURNCMD | TPM_RIGHTBUTTON).0, at.x, at.y, hwnd, None).0 as u32;
        let choice = match (id, &shell) {
            (0, _) => Choice::Nothing,
            (id, _) if id < FIRST_SHELL_ID => Choice::Own(id as usize - 1),
            (id, Some(_)) if is_empty_trash(&command_label(menu, id)) => Choice::EmptyTrash,
            (id, Some(shell)) => {
                let _ = invoke(hwnd, shell, id, working_folder(target));
                pump();
                Choice::Windows
            }
            _ => Choice::Nothing,
        };
        let _ = RemoveWindowSubclass(hwnd, Some(forward), 1);
        ACTIVE.with(|a| *a.borrow_mut() = None);
        let _ = DestroyMenu(menu);
        choice
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Temps de préparation du menu (rien n'est affiché ni exécuté) :
        /// `cargo test menu_speed -- --ignored --nocapture`
        #[test]
        #[ignore]
        fn menu_speed() {
            let file = concat!(env!("CARGO_MANIFEST_DIR"), "\\Cargo.toml").to_string();
            let once = |file: &str| {
                let start = Instant::now();
                // SAFETY: menu construit puis détruit sur ce fil.
                unsafe {
                    let _ = OleInitialize(None);
                    let (menu, _shell) = build(HWND::default(), &Target::Paths(vec![file.to_string()]), &[], &[]).unwrap();
                    let _ = DestroyMenu(menu);
                }
                start.elapsed()
            };
            for i in 1..=4 {
                let f = file.clone();
                let took = std::thread::spawn(move || once(&f)).join().unwrap();
                println!("fil neuf à chaque fois, essai {i} : {took:.0?}");
            }
            let f = file.clone();
            std::thread::spawn(move || {
                for i in 1..=4 {
                    println!("même fil gardé ouvert, essai {i} : {:.0?}", once(&f));
                }
            })
            .join()
            .unwrap();
        }

        #[test]
        fn the_empty_trash_line_is_recognised() {
            assert!(is_empty_trash("Vider la Cor&beille"));
            assert!(is_empty_trash("Empty Recycle &Bin"));
            assert!(!is_empty_trash("P&ropriétés"));
        }

        /// Les commandes comme « Git Bash Here » sont lancées dans le bon dossier.
        #[test]
        fn commands_run_in_the_right_folder() {
            let here = Target::Background("C:\\Projets\\site".into());
            assert_eq!(working_folder(&here).as_deref(), Some("C:\\Projets\\site"));
            let item = Target::Paths(vec!["C:\\Projets\\site\\index.html".into()]);
            assert_eq!(working_folder(&item).as_deref(), Some("C:\\Projets\\site"));
            assert_eq!(working_folder(&Target::Paths(vec!["::{645FF040-5081-101B-9F08-00AA002F954E}".into()])), None);
        }

        /// Construit les menus sans les afficher ni rien exécuter.
        #[test]
        #[ignore]
        fn menus_exist() {
            // SAFETY: lecture seule, sur ce fil.
            unsafe {
                let _ = OleInitialize(None);
                let ids: Vec<String> = trash::os_limited::list()
                    .unwrap_or_default()
                    .into_iter()
                    .take(1)
                    .map(|i| i.id.to_string_lossy().into_owned())
                    .collect();
                for (label, target) in [
                    ("dossier", Target::Paths(vec!["C:\\Windows".into()])),
                    ("fichier", Target::Paths(vec![concat!(env!("CARGO_MANIFEST_DIR"), "\\Cargo.toml").into()])),
                    ("corbeille", Target::Paths(vec!["::{645FF040-5081-101B-9F08-00AA002F954E}".into()])),
                    ("élément supprimé", Target::Recycled(ids)),
                    ("vide d'un dossier", Target::Background(std::env::temp_dir().display().to_string())),
                ] {
                    let (menu, shell) = build(HWND::default(), &target, &[], &[]).unwrap();
                    // Les sous-menus comme « Nouveau » se remplissent à l'ouverture.
                    for i in 0..GetMenuItemCount(Some(menu)).max(0) {
                        let sub = GetSubMenu(menu, i);
                        if sub.is_invalid() || !matches!(target, Target::Background(_)) {
                            continue;
                        }
                        if let Some(m2) = shell.as_ref().and_then(|s| s.cast::<IContextMenu2>().ok()) {
                            let _ = m2.HandleMenuMsg(WM_INITMENUPOPUP, WPARAM(sub.0 as usize), LPARAM(i as isize));
                        }
                        let mut inside = Vec::new();
                        for j in 0..GetMenuItemCount(Some(sub)).max(0) {
                            let mut buf = [0u16; 128];
                            let len = GetMenuStringW(sub, j as u32, Some(&mut buf), MF_BYPOSITION);
                            if len > 0 {
                                inside.push(String::from_utf16_lossy(&buf[..len as usize]));
                            }
                        }
                        println!("sous-menu {i} : {inside:?}");
                    }
                    let n = GetMenuItemCount(Some(menu));
                    let mut names = Vec::new();
                    for i in 0..n.max(0) {
                        let mut buf = [0u16; 128];
                        let len = GetMenuStringW(menu, i as u32, Some(&mut buf), MF_BYPOSITION);
                        if len > 0 {
                            names.push(String::from_utf16_lossy(&buf[..len as usize]));
                        }
                    }
                    println!("{label} : {n} entrées : {names:?}");
                    let _ = DestroyMenu(menu);
                }
            }
        }
    }
}
