//! Envoi à la corbeille sans la fenêtre de progression de Windows : l'application montre la
//! sienne, avec ce que Windows lui raconte pendant qu'il travaille.

use crate::i18n::tr;
use std::path::PathBuf;

/// Ce que Windows signale pendant une suppression.
#[derive(Debug)]
pub enum Step {
    /// Il commence cet élément ; `permanent` : la corbeille ne peut pas le prendre.
    Item { name: String, permanent: bool },
    /// Avancement, en unités de travail de Windows.
    Work { done: u64, total: u64 },
}

/// Appelé à chaque nouvelle ; rend `false` pour tout arrêter.
pub type Report = Box<dyn Fn(Step) -> bool>;

/// Envoie les éléments à la corbeille. Si Windows ne peut pas les y mettre (trop gros, clé USB),
/// il demande avant de les supprimer pour de bon.
pub fn delete(items: &[PathBuf]) -> Result<(), String> {
    delete_reporting(items, Box::new(|_| true))
}

#[cfg(not(windows))]
pub fn delete_reporting(items: &[PathBuf], _: Report) -> Result<(), String> {
    trash::delete_all(items).map_err(|e| e.to_string())
}

/// Comme `delete`, en racontant l'avancement.
#[cfg(windows)]
pub fn delete_reporting(items: &[PathBuf], report: Report) -> Result<(), String> {
    run(items, report, true)
}

/// `bin` : passer par la corbeille (toujours, hors des essais).
#[cfg(windows)]
fn run(items: &[PathBuf], report: Report, bin: bool) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, IBindCtx, CLSCTX_ALL, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{
        FileOperation, IFileOperation, IFileOperationProgressSink, IShellItem, SHCreateItemFromParsingName, FOFX_EARLYFAILURE,
        FOFX_RECYCLEONDELETE, FOFX_SHOWELEVATIONPROMPT, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING,
    };

    let fail = |e: windows::core::Error| e.message();
    // SAFETY: objets COM créés et utilisés sur ce seul fil ; chemins terminés par zéro.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let work: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL).map_err(fail)?;
        let mut flags = FOF_SILENT | FOF_NOCONFIRMATION | FOF_NOERRORUI;
        if bin {
            // Jamais de suppression définitive sans demander.
            flags |= FOF_ALLOWUNDO | FOFX_RECYCLEONDELETE | FOF_WANTNUKEWARNING | FOFX_EARLYFAILURE
                // Faute de droits : Windows demande l'autorisation d'administrateur.
                | FOFX_SHOWELEVATIONPROMPT;
        }
        work.SetOperationFlags(flags).map_err(fail)?;
        let listener: IFileOperationProgressSink = sink::Sink(report).into();
        let cookie = work.Advise(&listener).map_err(fail)?;
        for item in items {
            let full = std::path::absolute(item).map_err(|e| e.to_string())?;
            let wide: Vec<u16> = full.as_os_str().encode_wide().chain(Some(0)).collect();
            let object: IShellItem = SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None::<&IBindCtx>).map_err(fail)?;
            work.DeleteItem(&object, None).map_err(fail)?;
        }
        let done = work.PerformOperations();
        let _ = work.Unadvise(cookie);
        done.map_err(fail)?;
        if work.GetAnyOperationsAborted().map_err(fail)?.as_bool() {
            return Err(tr("Suppression interrompue (fichier utilisé par un programme ?)").into());
        }
    }
    Ok(())
}

/// L'oreille tendue à Windows pendant la suppression.
#[cfg(windows)]
mod sink {
    #![allow(non_snake_case)]
    use super::{Report, Step};
    use windows::core::{implement, Ref, Result, HRESULT, PCWSTR};
    use windows::Win32::Foundation::E_ABORT;
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{
        IFileOperationProgressSink, IFileOperationProgressSink_Impl, IShellItem, SIGDN_NORMALDISPLAY, TSF_DELETE_RECYCLE_IF_POSSIBLE,
    };

    #[implement(IFileOperationProgressSink)]
    pub struct Sink(pub Report);

    impl Sink {
        fn tell(&self, step: Step) -> Result<()> {
            if (self.0)(step) {
                Ok(())
            } else {
                Err(E_ABORT.into())
            }
        }
    }

    impl IFileOperationProgressSink_Impl for Sink_Impl {
        fn PreDeleteItem(&self, flags: u32, item: Ref<IShellItem>) -> Result<()> {
            let name = item.as_ref().and_then(|i| {
                // SAFETY: chaîne fournie par Windows, lue puis rendue.
                unsafe {
                    let raw = i.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?;
                    let name = raw.to_string().ok();
                    CoTaskMemFree(Some(raw.0 as *const _));
                    name
                }
            });
            let permanent = flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0;
            self.tell(Step::Item { name: name.unwrap_or_default(), permanent })
        }
        fn UpdateProgress(&self, total: u32, done: u32) -> Result<()> {
            self.tell(Step::Work { done: done.into(), total: total.into() })
        }
        fn StartOperations(&self) -> Result<()> {
            Ok(())
        }
        fn FinishOperations(&self, _: HRESULT) -> Result<()> {
            Ok(())
        }
        fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
            Ok(())
        }
        fn PostRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> Result<()> {
            Ok(())
        }
        fn PreMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
            Ok(())
        }
        fn PostMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> Result<()> {
            Ok(())
        }
        fn PreCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
            Ok(())
        }
        fn PostCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> Result<()> {
            Ok(())
        }
        fn PostDeleteItem(&self, _: u32, _: Ref<IShellItem>, _: HRESULT, _: Ref<IShellItem>) -> Result<()> {
            Ok(())
        }
        fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
            Ok(())
        }
        fn PostNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: &PCWSTR, _: u32, _: HRESULT, _: Ref<IShellItem>) -> Result<()> {
            Ok(())
        }
        fn ResetTimer(&self) -> Result<()> {
            Ok(())
        }
        fn PauseTimer(&self) -> Result<()> {
            Ok(())
        }
        fn ResumeTimer(&self) -> Result<()> {
            Ok(())
        }
    }
}

#[cfg(not(windows))]
pub fn empty_reporting(_: Report) -> Result<usize, String> {
    Err(tr("Disponible seulement sous Windows").into())
}

/// Vide la corbeille sans les fenêtres de Windows (la confirmation est faite par
/// l'application), en racontant l'avancement. Rend le nombre d'éléments supprimés.
#[cfg(windows)]
pub fn empty_reporting(report: Report) -> Result<usize, String> {
    use std::cell::Cell;
    use std::rc::Rc;
    use windows_sys::Win32::UI::Shell::{
        SHEmptyRecycleBinW, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI,
    };

    let listed = trash::os_limited::list().unwrap_or_default();
    let count = listed.len();
    if trash::os_limited::is_empty().unwrap_or(false) {
        return Ok(0);
    }
    // D'abord élément par élément, pour suivre l'avancement. Windows nomme ceux du premier
    // niveau « $R… » : on leur rend leur vrai nom.
    let mut names = std::collections::HashMap::new();
    let mut paths = Vec::new();
    for item in listed {
        let path = PathBuf::from(&item.id);
        // Rien d'autre que le contenu d'une corbeille ne doit être effacé ici.
        if in_a_bin(&path) && std::fs::symlink_metadata(&path).is_ok() {
            if let Some(stem) = path.file_stem() {
                names.insert(stem.to_string_lossy().into_owned(), item.name.to_string_lossy().into_owned());
            }
            paths.push(path);
        }
    }
    let stopped = Rc::new(Cell::new(false));
    let flag = stopped.clone();
    let told = Box::new(move |mut step| {
        if let Step::Item { name, .. } = &mut step {
            let stem = name.rsplit_once('.').map_or(name.as_str(), |(stem, _)| stem);
            if let Some(real) = names.get(stem) {
                *name = real.clone();
            }
        }
        let go_on = report(step);
        flag.set(flag.get() || !go_on);
        go_on
    });
    if !paths.is_empty() {
        // Un élément récalcitrant est repris par le balayage ci-dessous.
        let _ = run(&paths, told, false);
    }
    if stopped.get() {
        return Err(tr("Vidage interrompu : une partie reste dans la corbeille").into());
    }
    // SAFETY: chemin nul = les corbeilles de tous les disques.
    let result = unsafe { SHEmptyRecycleBinW(std::ptr::null_mut(), std::ptr::null(), SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI) };
    // Windows répond par une erreur quand il n'y a plus rien à balayer.
    if result < 0 && !trash::os_limited::is_empty().unwrap_or(false) {
        Err(tf!("Windows n'a pas pu vider la corbeille (code {result:#x})"))
    } else {
        Ok(count)
    }
}

/// Ce chemin est-il dans le dossier caché d'une corbeille ?
fn in_a_bin(path: &std::path::Path) -> bool {
    let mut parts = path.components().filter_map(|c| match c {
        std::path::Component::Normal(name) => Some(name),
        _ => None,
    });
    // « X:\$Recycle.Bin\<compte>\$R… » : jamais le dossier de la corbeille lui-même.
    parts.next().is_some_and(|first| first.eq_ignore_ascii_case("$Recycle.Bin")) && parts.count() >= 2
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn only_the_content_of_a_bin_is_purged() {
        let inside = |p: &str| in_a_bin(std::path::Path::new(p));
        assert!(inside(r"C:\$Recycle.Bin\S-1-5-21\$RAB12.txt"));
        assert!(inside(r"F:\$RECYCLE.BIN\S-1-5-21\$RCD34"));
        for other in [r"C:\$Recycle.Bin", r"C:\$Recycle.Bin\S-1-5-21", r"C:\Users\x\a.txt", r"C:\a\$Recycle.Bin\b\c"] {
            assert!(!inside(other), "{other}");
        }
    }

    /// Windows raconte bien ce qu'il fait. Sur un dossier provisoire, sans la corbeille.
    #[test]
    fn reports_progress() {
        let root = crate::archive::temp_dir("suppression-suivie").unwrap();
        let folder = root.join("essai");
        std::fs::create_dir(&folder).unwrap();
        for i in 0..200 {
            std::fs::write(folder.join(format!("{i}.bin")), [0u8; 512]).unwrap();
        }
        let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let log = seen.clone();
        let report = Box::new(move |step| {
            log.borrow_mut().push(step);
            true
        });
        run(std::slice::from_ref(&folder), report, false).unwrap();
        assert!(!folder.exists());
        let seen = seen.borrow();
        let items = seen.iter().filter(|s| matches!(s, Step::Item { .. })).count();
        let work: Vec<_> = seen.iter().filter(|s| matches!(s, Step::Work { .. })).collect();
        println!("éléments : {items} ; avancement : {} fois, {:?} … {:?}", work.len(), work.first(), work.last());
        assert!(items > 0 && !work.is_empty());
    }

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
