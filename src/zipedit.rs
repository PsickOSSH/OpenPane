//! Modifier l'intérieur d'un ZIP : supprimer, renommer, ajouter, créer un dossier.
//!
//! Le ZIP est réécrit dans un fichier voisin, puis seulement mis à la place de l'original : en cas
//! d'erreur (disque plein, fichier illisible), l'original reste intact. Les éléments non touchés
//! sont recopiés tels quels, sans être recompressés.

use crate::i18n::tr;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

#[derive(Clone)]
pub enum Change {
    /// Chemins dans l'archive ; un dossier emporte son contenu.
    Delete(Vec<String>),
    /// `from` : chemin dans l'archive ; `name` : nouveau nom, sans dossier.
    Rename { from: String, name: String },
    /// Fichiers et dossiers du disque à copier dans le dossier `folder` de l'archive.
    Add { files: Vec<PathBuf>, folder: String },
    MakeDir(String),
}

/// Seuls les ZIP se modifient (les 7z et RAR restent en lecture seule).
pub fn editable(archive: &Path) -> bool {
    archive.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip"))
}

/// `name` est `member` ou se trouve dedans.
fn within(name: &str, member: &str) -> bool {
    name == member || name.strip_prefix(member).is_some_and(|rest| rest.starts_with('/'))
}

fn join(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.to_string()
    } else {
        format!("{folder}/{name}")
    }
}

/// Un nom libre dans l'archive : « photo (1).jpg » plutôt que d'écraser « photo.jpg ».
fn free_name(taken: &HashSet<String>, folder: &str, name: &str) -> String {
    let used = |n: &str| {
        let full = join(folder, n).to_lowercase();
        taken.iter().any(|t| within(t, &full))
    };
    if !used(name) {
        return name.to_string();
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    };
    (1..).map(|n| format!("{stem} ({n}){ext}")).find(|n| !used(n)).unwrap_or_else(|| name.to_string())
}

fn options() -> SimpleFileOptions {
    SimpleFileOptions::default().compression_method(CompressionMethod::Deflated).large_file(true)
}

fn add_path(writer: &mut ZipWriter<File>, source: &Path, name: &str, keep_going: &dyn Fn() -> bool) -> Result<usize, String> {
    if !keep_going() {
        return Err(tr("interrompu : l'archive n'a pas été modifiée").into());
    }
    let meta = fs::symlink_metadata(source).map_err(|e| format!("{} : {e}", source.display()))?;
    if meta.file_type().is_symlink() {
        return Ok(0); // les raccourcis système ne sont pas suivis
    }
    if meta.is_dir() {
        writer.add_directory(name, options()).map_err(|e| e.to_string())?;
        let mut count = 1;
        for child in fs::read_dir(source).map_err(|e| format!("{} : {e}", source.display()))? {
            let child = child.map_err(|e| e.to_string())?;
            let inside = join(name, &child.file_name().to_string_lossy());
            count += add_path(writer, &child.path(), &inside, keep_going)?;
        }
        return Ok(count);
    }
    let mut file = File::open(source).map_err(|e| format!("{} : {e}", source.display()))?;
    writer.start_file(name, options()).map_err(|e| e.to_string())?;
    io::copy(&mut file, writer).map_err(|e| format!("{} : {e}", source.display()))?;
    Ok(1)
}

/// Applique le changement ; rend le nombre d'éléments touchés.
pub fn apply(archive: &Path, change: &Change, keep_going: &dyn Fn() -> bool) -> Result<usize, String> {
    if !editable(archive) {
        return Err(tr("Seuls les fichiers ZIP peuvent être modifiés").into());
    }
    if fs::metadata(archive).map_err(|e| e.to_string())?.permissions().readonly() {
        return Err(tr("Cette archive est en lecture seule").into());
    }
    let temp = {
        let mut name = archive.as_os_str().to_os_string();
        name.push(format!(".openpane-{}.tmp", std::process::id()));
        PathBuf::from(name)
    };
    let result = rewrite(archive, &temp, change, keep_going).and_then(|count| {
        fs::rename(&temp, archive).map_err(|e| tf!("Impossible de remplacer l'archive (est-elle ouverte ailleurs ?) : {e}"))?;
        Ok(count)
    });
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn rewrite(archive: &Path, temp: &Path, change: &Change, keep_going: &dyn Fn() -> bool) -> Result<usize, String> {
    let mut source = ZipArchive::new(File::open(archive).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let clean = |n: &str| n.replace('\\', "/").trim_matches('/').to_string();
    let names: HashSet<String> = source.file_names().map(|n| clean(n).to_lowercase()).collect();
    let target = match change {
        Change::Rename { from, name } => {
            let folder = from.rsplit_once('/').map(|p| p.0).unwrap_or("");
            let to = join(folder, name);
            let same = to.eq_ignore_ascii_case(from);
            if !same && names.iter().any(|n| within(n, &to.to_lowercase())) {
                return Err(tf!("« {name} » existe déjà dans l'archive"));
            }
            to
        }
        Change::MakeDir(path) => {
            if names.iter().any(|n| within(n, &path.to_lowercase())) {
                return Err(tr("Ce nom existe déjà dans l'archive").into());
            }
            path.clone()
        }
        _ => String::new(),
    };
    let mut writer = ZipWriter::new(File::options().write(true).create_new(true).open(temp).map_err(|e| e.to_string())?);
    let mut count = 0;
    for i in 0..source.len() {
        if !keep_going() {
            return Err(tr("interrompu : l'archive n'a pas été modifiée").into());
        }
        let entry = source.by_index_raw(i).map_err(|e| e.to_string())?;
        let name = clean(entry.name());
        match change {
            Change::Delete(members) if members.iter().any(|m| within(&name, m)) => count += 1,
            Change::Rename { from, .. } if within(&name, from) => {
                let mut renamed = format!("{target}{}", &name[from.len()..]);
                if entry.is_dir() {
                    renamed.push('/');
                }
                writer.raw_copy_file_rename(entry, renamed).map_err(|e| e.to_string())?;
                count += 1;
            }
            _ => writer.raw_copy_file(entry).map_err(|e| e.to_string())?,
        }
    }
    match change {
        Change::Add { files, folder } => {
            let mut taken = names;
            for file in files {
                let Some(name) = file.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue };
                // Ajouter l'archive dans elle-même n'aurait pas de fin.
                if file == archive || archive.starts_with(file) {
                    return Err(tr("Une archive ne peut pas être ajoutée à elle-même").into());
                }
                let inside = join(folder, &free_name(&taken, folder, &name));
                taken.insert(inside.to_lowercase());
                count += add_path(&mut writer, file, &inside, keep_going)?;
            }
        }
        Change::MakeDir(_) => {
            writer.add_directory(&target, options()).map_err(|e| e.to_string())?;
            count = 1;
        }
        _ => {}
    }
    writer.finish().map_err(|e| e.to_string())?;
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn names(archive: &Path) -> Vec<String> {
        let zip = ZipArchive::new(File::open(archive).unwrap()).unwrap();
        let mut n: Vec<String> = zip.file_names().map(String::from).collect();
        n.sort();
        n
    }

    fn read(archive: &Path, name: &str) -> String {
        let mut zip = ZipArchive::new(File::open(archive).unwrap()).unwrap();
        let mut text = String::new();
        zip.by_name(name).unwrap().read_to_string(&mut text).unwrap();
        text
    }

    /// Depuis un panneau ouvert dans le ZIP : coller est accepté, Suppr demande confirmation,
    /// et la liste relue montre le changement.
    #[test]
    fn the_panel_edits_the_zip() {
        use crate::dialogs::Dialog;
        let root = crate::archive::temp_dir("zippanneau").unwrap();
        let zip = root.join("a.zip");
        ZipWriter::new(File::create(&zip).unwrap()).finish().unwrap();
        fs::write(root.join("note.txt"), "x").unwrap();
        let mut app = crate::app::App::new(Some(root.join("x.png")), Some(root.clone()));
        app.panes[0].tab_mut().navigate(zip.clone());
        app.transfer(&[root.join("note.txt")], &zip, false);
        let Some(crate::ops::Job::ZipEdit { archive, change }) = app.waiting.pop_front() else { panic!("pas d'ajout") };
        let listed = |archive: &Path| -> Vec<String> { crate::archive::list(archive).unwrap().into_iter().map(|i| i.name).collect() };
        assert!(listed(&zip).is_empty());
        apply(&archive, &change, &|| true).unwrap();
        assert_eq!(listed(&zip), ["note.txt"]);

        app.refresh_all();
        let tab = app.panes[0].tab_mut();
        tab.rebuild(Default::default());
        tab.click(0, false, false);
        app.run(crate::app::Cmd::Delete, 0);
        let Some(Dialog::ConfirmZipDelete { members, .. }) = &app.dialog else { panic!("pas de confirmation") };
        assert_eq!(members, &["note.txt"]);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn add_rename_delete() {
        let root = crate::archive::temp_dir("zipedit").unwrap();
        let zip = root.join("a.zip");
        ZipWriter::new(File::create(&zip).unwrap()).finish().unwrap();
        let folder = root.join("dossier");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("un.txt"), "un").unwrap();
        fs::write(root.join("deux.txt"), "deux").unwrap();
        let yes = || true;

        let add = Change::Add { files: vec![folder.clone(), root.join("deux.txt")], folder: String::new() };
        apply(&zip, &add, &yes).unwrap();
        assert_eq!(names(&zip), ["deux.txt", "dossier/", "dossier/un.txt"]);
        // Ajouter une seconde fois ne remplace rien.
        apply(&zip, &Change::Add { files: vec![root.join("deux.txt")], folder: String::new() }, &yes).unwrap();
        assert!(names(&zip).contains(&"deux (1).txt".to_string()));

        apply(&zip, &Change::Rename { from: "dossier".into(), name: "photos".into() }, &yes).unwrap();
        assert_eq!(read(&zip, "photos/un.txt"), "un");
        assert!(apply(&zip, &Change::Rename { from: "deux.txt".into(), name: "photos".into() }, &yes).is_err());

        apply(&zip, &Change::MakeDir("photos/vide".into()), &yes).unwrap();
        apply(&zip, &Change::Delete(vec!["photos".into(), "deux (1).txt".into()]), &yes).unwrap();
        assert_eq!(names(&zip), ["deux.txt"]);
        assert_eq!(read(&zip, "deux.txt"), "deux");

        // Interrompu : l'original ne bouge pas et aucun fichier provisoire ne reste.
        let before = fs::read(&zip).unwrap();
        assert!(apply(&zip, &Change::Delete(vec!["deux.txt".into()]), &|| false).is_err());
        assert_eq!(fs::read(&zip).unwrap(), before);
        assert!(fs::read_dir(&root).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().ends_with(".tmp")));
        fs::remove_dir_all(root).unwrap();
    }
}
