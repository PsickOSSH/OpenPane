//! Sous-menu « OpenPane » dans le clic droit de Windows : fichiers, dossiers, lecteurs, et le vide
//! du Bureau ou d'un dossier. Seul le compte courant est modifié (HKCU\Software\Classes) et le
//! réglage se retire en décochant la case.

use crate::app::Cmd;
use crate::i18n::tr;

const NAME: &str = "OpenPaneMenu";

/// (action, texte). L'action vide ouvre simplement l'élément.
type Entry = (&'static str, &'static str);

const OPEN: Entry = ("", "Ouvrir dans OpenPane");
const SHOW: Entry = ("show", "Afficher dans OpenPane");
const ARCHIVE: Entry = ("zip", "Créer une archive");
const RENAME: Entry = ("rename", "Renommage avancé…");
const HASHES: Entry = ("hashes", "Empreintes de fichiers…");
const FIND: Entry = ("find", "Rechercher…");
const DUPLICATES: Entry = ("duplicates", "Trouver les doublons…");

/// (classe Windows, ce que Windows met à la place du chemin, lignes du sous-menu)
const PLACES: [(&str, &str, &[Entry]); 4] = [
    ("*", "%1", &[SHOW, ARCHIVE, RENAME, HASHES]),
    ("Directory", "%1", &[OPEN, ARCHIVE, RENAME, FIND, DUPLICATES]),
    // Le vide d'un dossier, Bureau compris.
    ("Directory\\Background", "%V", &[OPEN, FIND, DUPLICATES]),
    ("Drive", "%1", &[OPEN, FIND, DUPLICATES]),
];

/// La commande à lancer dans la fenêtre pour une action du menu.
pub fn command_of(action: &str) -> Option<Cmd> {
    match action {
        "zip" => Some(Cmd::Zip),
        "rename" => Some(Cmd::AdvancedRename),
        "hashes" => Some(Cmd::Hashes),
        "find" => Some(Cmd::Find),
        "duplicates" => Some(Cmd::Duplicates),
        _ => None,
    }
}

/// L'action porte-t-elle sur l'élément lui-même (à sélectionner dans son dossier parent) plutôt
/// que sur le contenu d'un dossier ?
pub fn selects_item(action: &str) -> bool {
    matches!(action, "show" | "zip" | "rename" | "hashes")
}

#[cfg(windows)]
fn reg(args: &[&str]) -> bool {
    use std::os::windows::process::CommandExt;
    std::process::Command::new("reg.exe")
        .args(args)
        .creation_flags(0x0800_0000) // pas de fenêtre noire
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn key(class: &str) -> String {
    format!("HKCU\\Software\\Classes\\{class}\\shell\\{NAME}")
}

/// La ligne de commande enregistrée pour une ligne du menu.
fn command_line(exe: &str, action: &str, path: &str) -> String {
    match action {
        "" => format!("\"{exe}\" \"{path}\""),
        _ => format!("\"{exe}\" --action {action} \"{path}\""),
    }
}

#[cfg(windows)]
pub fn is_on() -> bool {
    // Le menu Paramètres se redessine souvent : la réponse est gardée une seconde.
    static CACHE: std::sync::Mutex<Option<(std::time::Instant, bool)>> = std::sync::Mutex::new(None);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    match *cache {
        Some((at, value)) if at.elapsed().as_secs_f32() < 1.0 => value,
        _ => {
            let value = reg(&["query", &key("Directory")]);
            *cache = Some((std::time::Instant::now(), value));
            value
        }
    }
}

/// Ajoute (ou refait, par exemple dans une autre langue) les sous-menus, ou les retire.
#[cfg(windows)]
pub fn set(on: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?.display().to_string();
    for (class, path, entries) in PLACES {
        let menu = key(class);
        if !on {
            // Seulement notre propre clé.
            let _ = reg(&["delete", &menu, "/f"]);
            continue;
        }
        let value = |k: &str, name: &str, data: &str| reg(&["add", k, "/v", name, "/d", data, "/f"]);
        let mut ok = value(&menu, "MUIVerb", "OpenPane")
            && value(&menu, "Icon", &exe)
            // Vide : les lignes sont les sous-clés « shell ».
            && value(&menu, "SubCommands", "")
            // Un seul élément à la fois, sinon Windows ouvrirait une fenêtre par élément.
            && value(&menu, "MultiSelectModel", "Single");
        for (i, (action, label)) in entries.iter().enumerate() {
            let line = format!("{menu}\\shell\\{i}");
            ok = ok
                && value(&line, "MUIVerb", tr(label))
                && reg(&["add", &format!("{line}\\command"), "/ve", "/d", &command_line(&exe, action, path), "/f"]);
        }
        if !ok {
            return Err(tr("Windows a refusé la modification du réglage").into());
        }
    }
    Ok(())
}

/// À la désinstallation : retire le sous-menu s'il lance cette copie du programme.
#[cfg(windows)]
pub fn release() {
    let first = format!("{}\\shell\\0\\command", key("Directory"));
    if crate::defaultmgr::read(&first, None).is_some_and(|c| crate::defaultmgr::runs_this_program(&c)) {
        let _ = set(false);
    }
}

#[cfg(not(windows))]
pub fn release() {}

#[cfg(not(windows))]
pub fn is_on() -> bool {
    false
}

#[cfg(not(windows))]
pub fn set(_: bool) -> Result<(), String> {
    Err(tr("Disponible seulement sous Windows").into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_menu_line_does_something() {
        for (_, _, entries) in PLACES {
            for (action, _) in entries {
                assert!(matches!(*action, "" | "show") || command_of(action).is_some(), "{action}");
            }
        }
        assert_eq!(command_line("a.exe", "", "%1"), "\"a.exe\" \"%1\"");
        assert_eq!(command_line("a.exe", "zip", "%V"), "\"a.exe\" --action zip \"%V\"");
    }
}
