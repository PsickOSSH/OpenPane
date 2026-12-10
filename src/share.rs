//! « Partager » : ouvre la fenêtre de partage de Windows pour les fichiers sélectionnés
//! (partage à proximité, courrier, applications installées…).

#[allow(unused_imports)]
use crate::i18n::tr;
#[cfg(not(windows))]
pub fn share(_: isize, _: &[std::path::PathBuf]) -> Result<(), String> {
    Err(tr("Partage disponible seulement sous Windows").into())
}

#[cfg(windows)]
pub use platform::share;

#[cfg(windows)]
mod platform {
    #[allow(unused_imports)]
    use crate::i18n::tr;
    use std::cell::RefCell;
    use std::path::PathBuf;

    use windows::core::{AgileReference, Interface, HSTRING};
    use windows::ApplicationModel::DataTransfer::{DataRequestedEventArgs, DataTransferManager};
    use windows::Foundation::TypedEventHandler;
    use windows::Storage::{IStorageItem, StorageFile};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Shell::IDataTransferManagerInterop;
    use windows_collections::IIterable;

    thread_local! {
        /// La demande précédente, à retirer avant d'en poser une autre.
        static LAST: RefCell<Option<(DataTransferManager, i64)>> = const { RefCell::new(None) };
    }

    /// Les fichiers sous la forme que Windows attend ; préparés sur un autre fil, car la fenêtre
    /// ne doit pas attendre sur le sien.
    fn storage_items(files: &[PathBuf]) -> Result<Vec<AgileReference<IStorageItem>>, String> {
        let files = files.to_vec();
        std::thread::spawn(move || {
            files
                .iter()
                .map(|f| {
                    let full = std::path::absolute(f).map_err(|e| e.to_string())?;
                    let text = HSTRING::from(full.to_string_lossy().replace('/', "\\"));
                    StorageFile::GetFileFromPathAsync(&text)
                        .and_then(|op| op.join())
                        .and_then(|file| file.cast::<IStorageItem>())
                        .and_then(|item| AgileReference::new(&item))
                        .map_err(|e| format!("{} : {}", f.display(), e.message()))
                })
                .collect()
        })
        .join()
        .map_err(|_| tr("Préparation du partage interrompue").to_string())?
    }

    fn as_list(items: &[AgileReference<IStorageItem>]) -> windows::core::Result<IIterable<IStorageItem>> {
        let resolved = items.iter().map(|i| i.resolve().map(Some)).collect::<windows::core::Result<Vec<_>>>()?;
        Ok(resolved.into())
    }

    pub fn share(window: isize, files: &[PathBuf]) -> Result<(), String> {
        let items = storage_items(files)?;
        let title = match files {
            [one] => one.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            _ => tf!("{} fichiers", files.len()),
        };
        let show = || -> windows::core::Result<()> {
            let interop = windows::core::factory::<DataTransferManager, IDataTransferManagerInterop>()?;
            let hwnd = HWND(window as *mut _);
            // SAFETY: fenêtre de l'application, appel sur son propre fil.
            let manager: DataTransferManager = unsafe { interop.GetForWindow(hwnd)? };
            LAST.with(|last| {
                if let Some((old, token)) = last.borrow_mut().take() {
                    let _ = old.RemoveDataRequested(token);
                }
            });
            let handler = TypedEventHandler::<DataTransferManager, DataRequestedEventArgs>::new(move |_, args| {
                if let Some(args) = args.as_ref() {
                    let data = args.Request()?.Data()?;
                    data.Properties()?.SetTitle(&HSTRING::from(title.as_str()))?;
                    data.SetStorageItemsReadOnly(&as_list(&items)?)?;
                }
                Ok(())
            });
            let token = manager.DataRequested(&handler)?;
            LAST.with(|last| *last.borrow_mut() = Some((manager, token)));
            // SAFETY: même fenêtre.
            unsafe { interop.ShowShareUIForWindow(hwnd) }
        };
        show().map_err(|e| tf!("Windows n'a pas pu ouvrir le partage : {}", e.message()))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Les fichiers sont acceptés par Windows (la fenêtre de partage n'est pas ouverte).
        #[test]
        fn files_become_shareable_items() {
            let root = crate::archive::temp_dir("partage").unwrap();
            let file = root.join("un fichier.txt");
            std::fs::write(&file, "x").unwrap();
            let items = storage_items(&[file]).unwrap();
            let list = as_list(&items).unwrap();
            assert!(list.First().unwrap().HasCurrent().unwrap());
            assert!(storage_items(&[root.join("absent.txt")]).is_err());
            std::fs::remove_dir_all(root).unwrap();
        }
    }
}
