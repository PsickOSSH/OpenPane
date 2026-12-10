//! Utiliser l'application à la place de l'Explorateur pour ouvrir les dossiers.
//!
//! On ne touche qu'à l'utilisateur courant (HKCU\Software\Classes) : un double-clic sur un dossier
//! ou un lecteur ouvre alors cette application, et le réglage se retire d'un clic. La Corbeille
//! du Bureau suit : l'ouvrir et la vider passent aussi par l'application.

use crate::i18n::tr;
const VERB: &str = "openpane";
/// Dossiers, lecteurs, l'icône Corbeille du Bureau, et « Folder » : c'est celui-là que suit
/// « Emplacement du fichier ».
const ROOTS: [&str; 4] = ["Directory", "Drive", RECYCLE_BIN, "Folder"];
/// Où l'on garde le réglage qu'on a remplacé (un autre gestionnaire de fichiers, par exemple).
const BEFORE: &str = "Previous";

const RECYCLE_BIN: &str = "CLSID\\{645FF040-5081-101B-9F08-00AA002F954E}";

/// Texte, icône et grisage (corbeille vide) de « Vider la Corbeille », repris de Windows.
const EMPTY_LOOK: [(&str, &str); 3] = [
    ("MUIVerb", "@shell32.dll,-10564"),
    ("Icon", "shell32.dll,-254"),
    ("CommandStateHandler", "{c9298eef-69dd-4cdd-b153-bdbc38486781}"),
];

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

#[cfg(windows)]
fn key(root: &str, tail: &str) -> String {
    format!("HKCU\\Software\\Classes\\{root}\\shell{tail}")
}

/// Texte d'une valeur du registre (`None` : valeur par défaut de la clé).
#[cfg(windows)]
pub fn read(k: &str, name: Option<&str>) -> Option<String> {
    use std::os::windows::process::CommandExt;
    let mut command = std::process::Command::new("reg.exe");
    command.args(["query", k]);
    match name {
        Some(name) => command.args(["/v", name]),
        None => command.arg("/ve"),
    };
    let out = command.creation_flags(0x0800_0000).output().ok().filter(|o| o.status.success())?;
    text_value(&String::from_utf8_lossy(&out.stdout))
}

/// La valeur dans ce qu'écrit `reg query`. Une valeur absente y est notée entre parenthèses.
fn text_value(output: &str) -> Option<String> {
    let value = output.lines().find_map(|l| l.split_once("REG_SZ"))?.1.trim();
    (!value.is_empty() && !value.starts_with('(')).then(|| value.to_string())
}

/// L'application est-elle l'action par défaut des dossiers ?
#[cfg(windows)]
pub fn is_default() -> bool {
    // Le menu se redessine souvent : la réponse est gardée une seconde.
    static CACHE: std::sync::Mutex<Option<(std::time::Instant, bool)>> = std::sync::Mutex::new(None);
    if let Some((at, v)) = *CACHE.lock().unwrap() {
        if at.elapsed().as_secs_f32() < 1.0 {
            return v;
        }
    }
    let value = query_default();
    *CACHE.lock().unwrap() = Some((std::time::Instant::now(), value));
    value
}

#[cfg(windows)]
fn query_default() -> bool {
    use std::os::windows::process::CommandExt;
    let out = std::process::Command::new("reg.exe")
        .args(["query", &key("Directory", ""), "/ve"])
        .creation_flags(0x0800_0000)
        .output();
    out.map(|o| String::from_utf8_lossy(&o.stdout).contains(VERB)).unwrap_or(false)
}

#[cfg(not(windows))]
pub fn is_default() -> bool {
    false
}

/// Remplace « Vider la Corbeille » de Windows (menu de l'icône du Bureau) par la fenêtre de
/// l'application, ou le lui rend.
#[cfg(windows)]
fn set_empty_verb(exe: &std::path::Path, on: bool) -> bool {
    let verb = key(RECYCLE_BIN, "\\empty");
    if !on {
        // Seulement la copie de votre compte : celle de Windows reste et reprend sa place.
        let _ = reg(&["delete", &verb, "/f"]);
        return true;
    }
    let command = format!("\"{}\" --empty-trash", exe.display());
    let run = format!("{verb}\\command");
    EMPTY_LOOK.iter().all(|(name, value)| reg(&["add", &verb, "/v", name, "/d", value, "/f"]))
        && reg(&["add", &run, "/ve", "/d", &command, "/f"])
        // Vide : empêche Windows de lancer sa propre action à la place.
        && reg(&["add", &run, "/v", "DelegateExecute", "/d", "", "/f"])
}

/// Si l'application remplace déjà l'Explorateur mais qu'il manque la Corbeille ou « Folder »
/// (réglage activé avec une version précédente), les ajoute.
#[cfg(windows)]
pub fn complete() {
    if !query_default() {
        return;
    }
    let open = key(RECYCLE_BIN, &format!("\\{VERB}\\command"));
    let empty = key(RECYCLE_BIN, "\\empty\\command");
    let folder = key("Folder", &format!("\\{VERB}\\command"));
    if !(reg(&["query", &open]) && reg(&["query", &empty]) && reg(&["query", &folder])) {
        let _ = set_default(true);
    }
}

#[cfg(not(windows))]
pub fn complete() {}

/// Cette commande enregistrée lance-t-elle ce programme-ci ? On compare la fin du chemin
/// (« \dossier\openpane.exe »), que `reg` écrit sans déformer les accents du nom d'utilisateur.
pub fn runs_this_program(command: &str) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let parts: Vec<String> = exe.iter().map(|p| p.to_string_lossy().to_lowercase()).collect();
    let tail = &parts[parts.len().saturating_sub(2)..];
    command.to_lowercase().contains(&format!("\\{}\"", tail.join("\\")))
}

/// À la désinstallation : rend à Windows ce que cette copie du programme avait pris. Ce qui
/// pointe vers une autre copie n'est pas touché.
#[cfg(windows)]
pub fn release() {
    if read(&key("Directory", &format!("\\{VERB}\\command")), None).is_some_and(|c| runs_this_program(&c)) {
        let _ = set_default(false);
    }
}

#[cfg(not(windows))]
pub fn release() {}

/// Active ou retire le réglage ; rend un message d'erreur en cas d'échec.
#[cfg(windows)]
pub fn set_default(on: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    for root in ROOTS {
        // La Corbeille n'a pas de chemin : l'application la reconnaît à ce nom.
        let argument = if root == RECYCLE_BIN { "::Corbeille" } else { "%1" };
        let command = format!("\"{}\" \"{argument}\"", exe.display());
        let ours = key(root, &format!("\\{VERB}"));
        if on {
            let before = read(&key(root, ""), None).filter(|v| v != VERB);
            let ok = reg(&["add", &ours, "/ve", "/d", tr("Ouvrir dans OpenPane"), "/f"])
                && before.is_none_or(|v| reg(&["add", &ours, "/v", BEFORE, "/d", &v, "/f"]))
                && reg(&["add", &format!("{ours}\\command"), "/ve", "/d", &command, "/f"])
                && reg(&["add", &key(root, ""), "/ve", "/d", VERB, "/f"]);
            if !ok {
                return Err(tr("Windows a refusé la modification du réglage").into());
            }
        } else {
            // Rend la main à ce qui l'avait avant ; sinon à Windows. Un autre programme qui
            // l'a reprise depuis la garde.
            if read(&key(root, ""), None).is_some_and(|v| v == VERB) {
                let _ = match read(&ours, Some(BEFORE)) {
                    Some(v) => reg(&["add", &key(root, ""), "/ve", "/d", &v, "/f"]),
                    None => reg(&["delete", &key(root, ""), "/ve", "/f"]),
                };
            }
            let _ = reg(&["delete", &ours, "/f"]);
        }
    }
    if !set_empty_verb(&exe, on) {
        return Err(tr("Windows a refusé la modification du réglage").into());
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn set_default(_: bool) -> Result<(), String> {
    Err(tr("Disponible seulement sous Windows").into())
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_what_reg_prints() {
        let found = "\r\nHKEY_CURRENT_USER\\x\r\n    (par défaut)    REG_SZ    openindopus\r\n";
        assert_eq!(super::text_value(found).as_deref(), Some("openindopus"));
        assert_eq!(super::text_value("    (par défaut)    REG_SZ    (valeur non définie)\r\n"), None);
    }
}
