//! Emplacements qui ne sont pas des dossiers du disque : archives, FTP, corbeille.

use crate::i18n::tr;
use std::path::{Path, PathBuf};

pub const FTP_ROOT: &str = "::FTP";

/// La vue « Ce PC » : les disques et les appareils.
pub const COMPUTER: &str = "::Computer";

pub fn is_computer(path: &Path) -> bool {
    path.as_os_str() == COMPUTER
}

/// Le contenu d'une rubrique de l'arborescence affiché dans un panneau (« ::View\network »).
pub const VIEW_ROOT: &str = "::View";

const VIEWS: [(&str, &str); 10] = [
    ("recent", "Fichiers récents"),
    ("pinned", "Épinglés de Windows"),
    ("favorites", "Favoris"),
    ("network", "Réseau"),
    ("linux", "Linux"),
    ("cloud", "Cloud"),
    ("libraries", "Bibliothèques"),
    ("ftp", "FTP/SFTP"),
    ("collections", "Collections de fichiers"),
    ("mine", "Mes dossiers"),
];

pub fn view_path(key: &str) -> PathBuf {
    Path::new(VIEW_ROOT).join(key)
}

pub fn library_path(name: &str) -> PathBuf {
    view_path("libraries").join(name)
}

pub fn is_view(path: &Path) -> bool {
    path.starts_with(VIEW_ROOT)
}

/// (rubrique, bibliothèque précise s'il y en a une)
pub fn view_key(path: &Path) -> Option<(String, Option<String>)> {
    let mut parts = path.strip_prefix(VIEW_ROOT).ok()?.components().map(|c| c.as_os_str().to_string_lossy().into_owned());
    let key = parts.next()?;
    Some((key, parts.next()))
}

pub fn view_title(path: &Path) -> String {
    match view_key(path) {
        Some((_, Some(library))) => library,
        Some((key, None)) => VIEWS.iter().find(|v| v.0 == key).map_or(key.clone(), |v| crate::i18n::tr(v.1).to_string()),
        None => String::new(),
    }
}

/// Un ordinateur du réseau sans partage précisé (« \\nom »).
pub fn is_host(path: &Path) -> bool {
    let text = path.as_os_str().to_string_lossy();
    text.strip_prefix("\\\\").is_some_and(|rest| !rest.is_empty() && !rest.trim_end_matches('\\').contains('\\'))
}

/// Une liste de lieux (Ce PC, une rubrique, un ordinateur) : on y navigue, sans toucher à rien.
pub fn is_listing(path: &Path) -> bool {
    is_computer(path) || is_view(path) || is_host(path)
}

pub fn is_archive_name(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| ["zip", "7z", "rar"].iter().any(|a| e.eq_ignore_ascii_case(a)))
}

/// (fichier archive, chemin à l'intérieur avec des « / ») si `path` est dans une archive.
pub fn in_archive(path: &Path) -> Option<(PathBuf, String)> {
    if is_ftp(path) {
        return None;
    }
    let archive = path.ancestors().find(|a| is_archive_name(a) && a.is_file())?;
    let inner: Vec<String> =
        path.strip_prefix(archive).ok()?.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    Some((archive.to_path_buf(), inner.join("/")))
}

pub fn is_ftp(path: &Path) -> bool {
    path.starts_with(FTP_ROOT)
}

pub const COLLECTION_ROOT: &str = "::Collection";

/// Chemin fictif d'une collection de fichiers.
pub fn collection_path(name: &str) -> PathBuf {
    PathBuf::from(COLLECTION_ROOT).join(name)
}

pub fn is_collection(path: &Path) -> bool {
    path.starts_with(COLLECTION_ROOT)
}

pub fn collection_name(path: &Path) -> Option<String> {
    path.strip_prefix(COLLECTION_ROOT).ok()?.components().next().map(|c| c.as_os_str().to_string_lossy().into_owned())
}

/// Pour l'emplacement affiché par un panneau (l'archive elle-même y compte).
pub fn is_virtual(path: &Path) -> bool {
    crate::fs::is_trash(path)
        || is_listing(path)
        || is_ftp(path)
        || crate::phone::is_phone(path)
        || is_collection(path)
        || in_archive(path).is_some()
}

/// Comme `in_archive`, mais pour un élément : un fichier .zip posé dans un
/// dossier est un fichier ordinaire, seul son contenu est « dans l'archive ».
pub fn inside_archive(path: &Path) -> Option<(PathBuf, String)> {
    in_archive(path).filter(|(_, inner)| !inner.is_empty())
}

/// Élément qui n'existe pas tel quel sur le disque.
pub fn is_virtual_item(path: &Path) -> bool {
    is_ftp(path) || crate::phone::is_phone(path) || inside_archive(path).is_some()
}

/// Chemin fictif d'un serveur : « ::FTP\ftp~utilisateur@serveur~21\dossier ».
/// Les « / » et « : » de l'adresse sont remplacés pour rester un seul élément.
pub fn ftp_path(site: &str, remote: &str) -> PathBuf {
    let mut p = PathBuf::from(FTP_ROOT);
    p.push(site.replace("://", "~").replace(':', "~"));
    for part in remote.split('/').filter(|p| !p.is_empty()) {
        p.push(part);
    }
    p
}

/// (adresse « ftp://… » du serveur, dossier distant commençant par « / »)
pub fn ftp_split(path: &Path) -> Option<(String, String)> {
    let mut parts = path.strip_prefix(FTP_ROOT).ok()?.components().map(|c| c.as_os_str().to_string_lossy().into_owned());
    let mut key = parts.next()?.splitn(2, '~').map(str::to_string).collect::<Vec<_>>();
    if key.len() != 2 {
        return None;
    }
    let rest = key.pop()?.replace('~', ":");
    let site = format!("{}://{rest}", key[0]);
    let remote: Vec<String> = parts.collect();
    Some((site, format!("/{}", remote.join("/"))))
}

/// « sftp://moi@serveur/dossier » tapé ou choisi → (serveur, dossier distant).
pub fn parse_server(text: &str) -> Option<(String, String)> {
    let text = text.trim();
    let (scheme, rest) = text.split_once("://")?;
    if !["ftp", "ftps", "sftp"].iter().any(|s| scheme.eq_ignore_ascii_case(s)) {
        return None;
    }
    let (authority, remote) = rest.split_once('/').unwrap_or((rest, ""));
    (!authority.is_empty()).then(|| (format!("{scheme}://{authority}"), format!("/{}", remote.trim_end_matches('/'))))
}

/// La racine d'un serveur ou d'un téléphone ne se remonte pas.
pub fn is_ftp_root(path: &Path) -> bool {
    crate::phone::is_root(path) || ftp_split(path).is_some_and(|(_, remote)| remote == "/")
}

/// Texte lisible d'un chemin, réel ou non.
pub fn display(path: &Path) -> String {
    if crate::fs::is_trash(path) {
        return tr("Corbeille").into();
    }
    if let Some(name) = collection_name(path).filter(|_| is_collection(path)) {
        return tf!("Collection : {name}");
    }
    if is_computer(path) {
        return tr("Ce PC").into();
    }
    if is_view(path) {
        return view_title(path);
    }
    if crate::phone::is_phone(path) {
        return crate::phone::display(path);
    }
    match ftp_split(path) {
        Some((site, remote)) => format!("{site}{remote}"),
        None => path.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zip_file_is_an_ordinary_item() {
        let path = std::env::temp_dir().join(format!("openpane-item-{}.zip", std::process::id()));
        std::fs::write(&path, b"x").unwrap();
        assert!(!is_virtual_item(&path) && is_virtual(&path));
        assert!(is_virtual_item(&path.join("dedans.txt")));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn section_views() {
        let p = view_path("network");
        assert!(is_view(&p) && is_listing(&p) && is_virtual(&p));
        assert_eq!(display(&p), "Réseau");
        assert_eq!(display(&library_path("Images")), "Images");
        assert!(is_host(Path::new("\\\\Freebox_Server")));
        assert!(!is_host(Path::new("\\\\Freebox_Server\\Disque")) && !is_listing(Path::new("C:\\")));
    }

    #[test]
    fn ftp_paths() {
        let p = ftp_path("ftp://moi@exemple.org:2121", "/pub/docs");
        assert_eq!(ftp_split(&p).unwrap(), ("ftp://moi@exemple.org:2121".into(), "/pub/docs".into()));
        assert!(is_ftp(&p) && !is_ftp_root(&p));
        assert!(is_ftp_root(&ftp_path("ftps://h", "")));
        assert_eq!(display(&p), "ftp://moi@exemple.org:2121/pub/docs");
        assert_eq!(parse_server(&display(&p)), Some(("ftp://moi@exemple.org:2121".into(), "/pub/docs".into())));
        assert_eq!(parse_server("sftp://h"), Some(("sftp://h".into(), "/".into())));
        assert_eq!(parse_server("C:\\Users"), None);
    }
}
