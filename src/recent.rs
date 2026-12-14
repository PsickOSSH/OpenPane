//! Fichiers récents : ceux ouverts depuis l'application, puis ceux que Windows a retenus
//! (dans son dossier « Recent », un raccourci par fichier ouvert ; vide si Windows ne suit pas
//! les fichiers récents).

use std::path::{Path, PathBuf};

/// Nombre de fichiers montrés.
const LIMIT: usize = 60;

fn own_file() -> PathBuf {
    crate::app::config_file().with_file_name("recents.txt")
}

/// Les fichiers ouverts depuis l'application, le dernier d'abord.
fn read_list(file: &Path) -> Vec<PathBuf> {
    std::fs::read_to_string(file).map(|t| t.lines().map(PathBuf::from).collect()).unwrap_or_default()
}

fn add_to(file: &Path, opened: &Path) {
    let mut list = read_list(file);
    list.retain(|p| p != opened);
    list.insert(0, opened.to_path_buf());
    list.truncate(LIMIT);
    let text: String = list.iter().map(|p| format!("{}\n", p.display())).collect();
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(file, text);
}

/// Retient qu'on vient d'ouvrir ce fichier.
pub fn record(opened: &Path) {
    // Les copies provisoires (archives, serveurs) n'ont rien à faire dans la liste.
    if !cfg!(test) && !opened.starts_with(std::env::temp_dir()) {
        add_to(&own_file(), opened);
    }
}

/// (nom, chemin), le plus récemment ouvert d'abord.
pub fn files() -> Vec<(String, PathBuf)> {
    let mut all = read_list(&own_file());
    all.extend(from_windows());
    let mut out: Vec<(String, PathBuf)> = Vec::new();
    for path in all {
        // Seulement les fichiers encore là.
        if !path.is_file() || out.iter().any(|(_, p)| *p == path) {
            continue;
        }
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue };
        out.push((name, path));
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

#[cfg(not(windows))]
fn from_windows() -> Vec<PathBuf> {
    Vec::new()
}

#[cfg(windows)]
fn from_windows() -> Vec<PathBuf> {
    let Some(appdata) = std::env::var_os("APPDATA") else { return Vec::new() };
    let folder = PathBuf::from(appdata).join("Microsoft\\Windows\\Recent");
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut links: Vec<_> = entries
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    links.sort_by(|a, b| b.0.cmp(&a.0));
    links
        .into_iter()
        .take(LIMIT * 4)
        .filter_map(|(_, link)| target_of(&link))
        // Les chemins du réseau sont écartés : les vérifier pourrait faire attendre.
        .filter(|t| !t.as_os_str().to_string_lossy().starts_with("\\\\"))
        .collect()
}

/// Dossier désigné par un raccourci Windows, pour l'ouvrir dans l'application.
pub fn folder_behind(link: &std::path::Path) -> Option<PathBuf> {
    if !link.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")) {
        return None;
    }
    target_of(link).filter(|t| t.is_dir())
}

#[cfg(not(windows))]
fn target_of(_: &std::path::Path) -> Option<PathBuf> {
    None
}

/// Fichier désigné par un raccourci Windows.
#[cfg(windows)]
fn target_of(link: &std::path::Path) -> Option<PathBuf> {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use windows::core::{Interface, PCWSTR};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, STGM_READ};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    let wide: Vec<u16> = link.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut buffer = [0u16; 1024];
    // SAFETY: lecture d'un raccourci ; tampons de taille connue. `GetPath` ne cherche pas le
    // fichier, il rend le chemin enregistré.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let shortcut: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        shortcut.cast::<IPersistFile>().ok()?.Load(PCWSTR(wide.as_ptr()), STGM_READ).ok()?;
        shortcut.GetPath(&mut buffer, std::ptr::null_mut(), 0).ok()?;
    }
    let end = buffer.iter().position(|&c| c == 0)?;
    (end > 0).then(|| PathBuf::from(std::ffi::OsString::from_wide(&buffer[..end])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn a_shortcut_to_a_folder_leads_to_it() {
        let root = crate::archive::temp_dir("raccourci").unwrap();
        let folder = root.join("cible");
        std::fs::create_dir(&folder).unwrap();
        let link = root.join("vers la cible.lnk");
        let script = "$l = (New-Object -ComObject WScript.Shell).CreateShortcut($env:OPENPANE_LINK); \
                      $l.TargetPath = $env:OPENPANE_TARGET; $l.Save()";
        let made = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-Command", script])
            .env("OPENPANE_LINK", &link)
            .env("OPENPANE_TARGET", &folder)
            .status()
            .unwrap();
        assert!(made.success());
        // Le dossier temporaire peut être écrit sous deux formes : on compare les vrais chemins.
        let found = folder_behind(&link).expect("le dossier visé");
        assert_eq!(std::fs::canonicalize(found).unwrap(), std::fs::canonicalize(&folder).unwrap());
        assert_eq!(folder_behind(&folder), None);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_last_opened_comes_first_without_duplicates() {
        let root = crate::archive::temp_dir("recents").unwrap();
        let list = root.join("liste.txt");
        for name in ["a.txt", "b.txt", "a.txt"] {
            add_to(&list, &root.join(name));
        }
        assert_eq!(read_list(&list), [root.join("a.txt"), root.join("b.txt")]);
        std::fs::remove_dir_all(root).unwrap();
    }
}
