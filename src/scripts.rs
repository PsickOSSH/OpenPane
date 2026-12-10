//! Scripts et extensions : chaque script PowerShell (.ps1) ou Python (.py) posé dans le dossier
//! des scripts devient une commande de l'application.
//!
//! Il reçoit les chemins sélectionnés en paramètres, démarre dans le dossier affiché, et ce
//! qu'il écrit s'affiche dans une fenêtre. Réglages facultatifs, en commentaires au début :
//!
//!     # nom: Réduire les photos
//!     # description: Crée une copie plus petite de chaque photo
//!     # fichiers: jpg, png          (types concernés ; « dossier » pour les dossiers ; vide : tout)
//!     # barre: oui                  (un bouton dans la barre d'outils)

use crate::i18n::tr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{channel, Receiver};

use eframe::egui::{self, RichText, Ui};

use crate::app::App;
use crate::fs::Entry;
use crate::theme;

#[derive(Clone)]
pub struct Script {
    pub path: PathBuf,
    pub name: String,
    pub description: String,
    /// Extensions concernées ; vide : tout.
    types: Vec<String>,
    pub toolbar: bool,
    /// S'ouvre dans sa propre fenêtre noire (programme interactif ou qui reste en marche).
    pub console: bool,
    /// Reçoit les fichiers sélectionnés en paramètres.
    takes_files: bool,
    /// Programme ordinaire qui a une option « --dossier » : on lui donne le dossier cliqué.
    folder_option: bool,
}

/// Ce qu'a donné un script.
pub struct Outcome {
    pub name: String,
    pub ok: bool,
    pub output: String,
}

pub fn folder() -> PathBuf {
    crate::app::config_file().with_file_name("scripts")
}

fn read(path: &Path) -> Option<Script> {
    let ext = path.extension()?.to_string_lossy().to_lowercase();
    if ext != "ps1" && ext != "py" {
        return None;
    }
    let text = String::from_utf8_lossy(&std::fs::read(path).ok()?).into_owned();
    let mut script = Script {
        path: path.to_path_buf(),
        name: path.file_stem()?.to_string_lossy().into_owned(),
        description: String::new(),
        types: Vec::new(),
        toolbar: false,
        console: false,
        takes_files: false,
        folder_option: false,
    };
    // Un script sans aucun de ces réglages est un programme ordinaire.
    let mut written_for_us = false;
    let mut own_window = false;
    for line in text.trim_start_matches('\u{feff}').lines().take(20) {
        let Some(comment) = line.trim().strip_prefix('#') else { continue };
        let Some((key, value)) = comment.split_once(':') else { continue };
        let value = value.trim();
        let key = key.trim().to_lowercase();
        if matches!(key.as_str(), "nom" | "description" | "fichiers" | "barre") {
            written_for_us = true;
        }
        match key.as_str() {
            "fenetre" | "fenêtre" => own_window = value.eq_ignore_ascii_case("oui"),
            "nom" if !value.is_empty() => script.name = value.to_string(),
            "description" => script.description = value.to_string(),
            "fichiers" => {
                script.types = value
                    .split([',', ';', ' '])
                    .map(|t| t.trim_start_matches(['*', '.']).to_lowercase())
                    .filter(|t| !t.is_empty())
                    .collect();
            }
            "barre" => script.toolbar = value.eq_ignore_ascii_case("oui"),
            _ => {}
        }
    }
    script.console = own_window || !written_for_us;
    script.takes_files = written_for_us;
    script.folder_option =
        !written_for_us && ext == "py" && (text.contains("add_argument(\"--dossier\"") || text.contains("add_argument('--dossier'"));
    Some(script)
}

/// Lance le script Python puis garde la fenêtre ouverte, pour qu'on puisse lire ce qu'il a écrit.
const KEEP_OPEN: &str = "\
import os, runpy, sys, traceback
sys.argv = sys.argv[1:]
sys.path[0] = os.path.dirname(sys.argv[0])
try:
    runpy.run_path(sys.argv[0], run_name='__main__')
except SystemExit as e:
    if e.code not in (None, 0):
        print(e.code)
except KeyboardInterrupt:
    pass
except BaseException:
    traceback.print_exc()
input('\\n--- Termine. Appuyez sur Entree pour fermer ---')
";

/// La commande qui ouvre le script dans sa propre fenêtre.
fn window_command(script: &Script, files: &[PathBuf], folder: &Path, other: &Path) -> Command {
    let python = script.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("py"));
    let mut command = if python {
        let mut c = Command::new("python");
        c.args(["-c", KEEP_OPEN]).arg(&script.path);
        c
    } else {
        let mut c = Command::new("powershell.exe");
        c.args(["-NoProfile", "-NoExit", "-ExecutionPolicy", "RemoteSigned", "-File"]);
        c.arg(&script.path);
        c
    };
    if script.takes_files {
        command.args(files);
    } else if script.folder_option {
        if let Some(chosen) = files.iter().find(|f| f.is_dir()) {
            command.arg("--dossier").arg(chosen);
        }
    }
    command.env("OPENPANE_DOSSIER", folder).env("OPENPANE_AUTRE_DOSSIER", other);
    if folder.is_dir() {
        command.current_dir(folder);
    }
    command
}

/// Un fichier que l'on peut ajouter aux scripts (PowerShell ou Python).
pub fn is_script(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("ps1") || e.eq_ignore_ascii_case("py"))
}

/// Copie des scripts dans le dossier `dir`, sans jamais remplacer un script déjà là.
pub fn add(files: &[PathBuf], dir: &Path) -> Result<usize, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut added = 0;
    for file in files.iter().filter(|f| is_script(f) && f.parent() != Some(dir)) {
        let Some(name) = file.file_name() else { continue };
        let wanted = dir.join(name);
        let target = if wanted.exists() { crate::ops::free_name(&wanted) } else { wanted };
        std::fs::copy(file, &target).map_err(|e| format!("{} : {e}", file.display()))?;
        added += 1;
    }
    Ok(added)
}

/// Scripts d'un dossier, par nom.
pub fn list_in(dir: &Path) -> Vec<Script> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<Script> = entries.flatten().filter_map(|e| read(&e.path())).collect();
    out.sort_by_key(|s| s.name.to_lowercase());
    out
}

pub fn list() -> Vec<Script> {
    list_in(&folder())
}

impl Script {
    /// Le script a-t-il un sens pour cette sélection ?
    pub fn fits(&self, selection: &[Entry]) -> bool {
        if self.types.is_empty() {
            return true;
        }
        !selection.is_empty()
            && selection.iter().all(|e| {
                if e.is_dir {
                    self.types.iter().any(|t| t == "dossier")
                } else {
                    let ext = e.extension().to_lowercase();
                    self.types.contains(&ext)
                }
            })
    }
}

/// Texte écrit par un programme : UTF-8, sinon l'alphabet de la console de Windows.
fn decode(bytes: &[u8]) -> String {
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_string();
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Globalization::{MultiByteToWideChar, CP_OEMCP};
        let mut wide = vec![0u16; bytes.len() + 1];
        // SAFETY: les tailles passées sont celles des deux tampons.
        let n = unsafe {
            MultiByteToWideChar(CP_OEMCP, 0, bytes.as_ptr(), bytes.len() as i32, wide.as_mut_ptr(), wide.len() as i32)
        };
        if n > 0 {
            return String::from_utf16_lossy(&wide[..n as usize]);
        }
    }
    String::from_utf8_lossy(bytes).into_owned()
}

/// Lance le script et attend sa fin. Les chemins sont passés tels quels, jamais interprétés
/// comme des commandes.
pub fn execute(script: &Script, files: &[PathBuf], folder: &Path, other: &Path) -> Outcome {
    let python = script.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("py"));
    let mut command = if python {
        let mut c = Command::new("python");
        c.arg(&script.path);
        c.env("PYTHONIOENCODING", "utf-8");
        c
    } else {
        let mut c = Command::new("powershell.exe");
        // « RemoteSigned » : vos scripts s'exécutent ; un script téléchargé d'Internet et non
        // signé reste bloqué par Windows.
        c.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "RemoteSigned", "-File"]);
        c.arg(&script.path);
        c
    };
    command.args(files).env("OPENPANE_DOSSIER", folder).env("OPENPANE_AUTRE_DOSSIER", other);
    if folder.is_dir() {
        command.current_dir(folder);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // sans fenêtre noire
    }
    command.stdin(std::process::Stdio::null());
    match command.output() {
        Ok(out) => {
            let mut text = decode(&out.stdout);
            text.push_str(&decode(&out.stderr));
            Outcome { name: script.name.clone(), ok: out.status.success() && out.stderr.is_empty(), output: text.trim().to_string() }
        }
        Err(e) => Outcome {
            name: script.name.clone(),
            ok: false,
            output: tf!("Impossible de lancer {} : {e}", if python { tr("Python (est-il installé ?)") } else { "PowerShell" }),
        },
    }
}

/// Écrit un paramètre comme Windows l'attend : entre guillemets s'il contient des espaces.
fn quoted(argument: &str) -> String {
    if !argument.is_empty() && !argument.contains([' ', '\t', '\n', '"']) {
        return argument.to_string();
    }
    let mut out = String::from("\"");
    let mut slashes = 0;
    for c in argument.chars() {
        if c == '\\' {
            slashes += 1;
            continue;
        }
        // Les barres obliques ne comptent double que devant un guillemet.
        let times = if c == '"' { slashes * 2 + 1 } else { slashes };
        out.extend(std::iter::repeat_n('\\', times));
        slashes = 0;
        out.push(c);
    }
    out.extend(std::iter::repeat_n('\\', slashes * 2));
    out.push('"');
    out
}

/// Ouvre la commande dans une nouvelle fenêtre, avec son propre clavier et son propre affichage.
/// (Lancée directement, elle hériterait de ceux de l'application, qui n'en a pas, et se
/// fermerait aussitôt.)
#[cfg(windows)]
fn open_window(command: &Command) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    let wide = |s: &std::ffi::OsStr| -> Vec<u16> { s.encode_wide().chain(Some(0)).collect() };
    let parameters: Vec<String> = command.get_args().map(|a| quoted(&a.to_string_lossy())).collect();
    // La nouvelle fenêtre reçoit les variables de l'application.
    for (key, value) in command.get_envs() {
        if let Some(value) = value {
            std::env::set_var(key, value);
        }
    }
    let program = wide(command.get_program());
    let parameters = wide(parameters.join(" ").as_ref());
    let folder = command.get_current_dir().map(|d| wide(d.as_os_str()));
    let verb = wide("open".as_ref());
    // SAFETY: toutes les chaînes sont terminées par zéro et vivent pendant l'appel.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            program.as_ptr(),
            parameters.as_ptr(),
            folder.as_ref().map_or(std::ptr::null(), |f| f.as_ptr()),
            1,
        )
    };
    if result as usize > 32 {
        Ok(())
    } else {
        Err(tr("Windows n'a pas trouvé le programme (Python est-il installé ?)").into())
    }
}

#[cfg(not(windows))]
fn open_window(command: &Command) -> Result<(), String> {
    let mut again = Command::new(command.get_program());
    again.args(command.get_args());
    again.spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// Lance un script sur la sélection du panneau, sans bloquer la fenêtre.
pub fn start(app: &mut App, path: &Path, ctx: &egui::Context) {
    let on_folder = std::mem::take(&mut app.script_on_folder);
    let Some(script) = read(path) else { return app.say(tr("Ce script n'existe plus")) };
    let side = app.active;
    let tab = app.panes[side].tab();
    if tab.is_virtual() {
        return app.say(tr("Les scripts fonctionnent sur les dossiers du disque"));
    }
    let folder = tab.path.clone();
    let selection = if on_folder { Entry::stat(&folder).into_iter().collect() } else { tab.selection_roots() };
    if !script.fits(&selection) {
        return app.say(tf!("« {} » ne s'applique pas à cette sélection", script.name));
    }
    let files: Vec<PathBuf> = selection.into_iter().map(|e| e.path).collect();
    let other = app.panes[1 - side].tab().path.clone();
    if script.console {
        match open_window(&window_command(&script, &files, &folder, &other)) {
            Ok(()) => app.say(tf!("« {} » ouvert dans sa fenêtre (fermez-la pour l'arrêter)", script.name)),
            Err(e) => app.say(tf!("Impossible de lancer « {} » : {e}", script.name)),
        }
        return;
    }
    let (send, receive) = channel();
    let repaint = ctx.clone();
    app.say(tf!("Script « {} » lancé…", script.name));
    std::thread::spawn(move || {
        let _ = send.send(execute(&script, &files, &folder, &other));
        repaint.request_repaint();
    });
    app.script_runs.push(receive);
}

/// Prend les résultats des scripts terminés.
pub fn collect(app: &mut App) {
    let mut done = Vec::new();
    app.script_runs.retain(|run: &Receiver<Outcome>| match run.try_recv() {
        Ok(outcome) => {
            done.push(outcome);
            false
        }
        Err(std::sync::mpsc::TryRecvError::Empty) => true,
        Err(_) => false,
    });
    for outcome in done {
        app.refresh_all();
        if outcome.output.is_empty() && outcome.ok {
            app.say(tf!("Script « {} » terminé", outcome.name));
        } else {
            let title = if outcome.ok { tf!("{} : terminé", outcome.name) } else { tf!("{} : erreur", outcome.name) };
            let lines = outcome.output.lines().take(500).map(String::from).collect();
            app.dialog = Some(crate::dialogs::Dialog::Report { title, lines });
        }
    }
}

const EXAMPLES: [(&str, &str); 3] = [
    (
        "Compter les fichiers.ps1",
        "# nom: Compter les fichiers\n# description: Nombre et taille de ce qui est sélectionné\n\
         $fichiers = @($args | ForEach-Object { Get-ChildItem -LiteralPath $_ -Recurse -File -Force })\n\
         $taille = ($fichiers | Measure-Object -Property Length -Sum).Sum\n\
         \"$($fichiers.Count) fichier(s), {0:N1} Mo\" -f ($taille / 1MB)\n",
    ),
    (
        "Ajouter la date au nom.ps1",
        "# nom: Ajouter la date au nom\n# description: photo.jpg devient 2026-01-31 photo.jpg\n\
         foreach ($chemin in $args) {\n    $element = Get-Item -LiteralPath $chemin\n\
         \x20   $nouveau = \"{0:yyyy-MM-dd} {1}\" -f $element.LastWriteTime, $element.Name\n\
         \x20   Rename-Item -LiteralPath $chemin -NewName $nouveau\n    \"$($element.Name) -> $nouveau\"\n}\n",
    ),
    (
        "Copier les noms.ps1",
        "# nom: Copier la liste des noms\n# description: Met les noms sélectionnés dans le presse-papiers\n\
         $noms = $args | ForEach-Object { Split-Path -Leaf $_ }\n$noms | Set-Clipboard\n\"$(@($noms).Count) nom(s) copié(s)\"\n",
    ),
];

/// Écrit les exemples qui manquent (sans jamais remplacer un fichier).
pub fn add_examples(dir: &Path) -> Result<usize, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut added = 0;
    for (name, text) in EXAMPLES {
        let path = dir.join(name);
        if !path.exists() {
            // La marque UTF-8 permet à PowerShell de lire les accents.
            std::fs::write(&path, format!("\u{feff}{text}")).map_err(|e| e.to_string())?;
            added += 1;
        }
    }
    Ok(added)
}

/// Fenêtre « Scripts et extensions » ; rend vrai quand on la ferme.
pub fn window(app: &mut App, ui: &mut Ui) -> bool {
    ui.set_min_width(560.0);
    ui.heading(tr("Scripts et extensions"));
    ui.label(RichText::new(tr("Chaque script PowerShell (.ps1) ou Python (.py) de ce dossier devient une commande : clic droit sur des fichiers → Scripts.")).color(theme::dim()));
    ui.add_space(6.0);
    let mut run = None;
    egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
        for s in &app.scripts {
            ui.horizontal(|ui| {
                if ui.button(tr("Lancer")).clicked() {
                    run = Some(s.path.clone());
                }
                ui.strong(&s.name);
                ui.add(egui::Label::new(RichText::new(&s.description).color(theme::dim())).truncate());
            });
        }
    });
    if app.scripts.is_empty() {
        ui.weak(tr("Aucun script pour l'instant."));
    }
    ui.separator();
    ui.horizontal(|ui| {
        if ui.button(tr("Ajouter des exemples")).clicked() {
            match add_examples(&folder()) {
                Ok(n) => app.say(tf!("{n} exemple(s) ajouté(s)")),
                Err(e) => app.say(e),
            }
            app.scripts = list();
        }
        if ui.button(tr("Ouvrir le dossier des scripts")).clicked() {
            let dir = folder();
            let _ = std::fs::create_dir_all(&dir);
            app.panes[app.active].tab_mut().navigate(dir);
            run = Some(PathBuf::new());
        }
    });
    ui.label(RichText::new(tr("Un script ordinaire s'ouvre dans sa propre fenêtre. Pour qu'il reçoive les fichiers sélectionnés, mettez en tête « # nom: … » ou « # fichiers: jpg, png » ; « # barre: oui » ajoute un bouton ; « # fenetre: oui » garde la fenêtre.")).color(theme::dim()));
    ui.add_space(8.0);
    let close = ui.button(tr("Fermer")).clicked();
    match run {
        Some(path) if !path.as_os_str().is_empty() => {
            start(app, &path, ui.ctx());
            true
        }
        Some(_) => true,
        None => close,
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn a_script_receives_paths_as_plain_text() {
        let root = crate::archive::temp_dir("scripts").unwrap();
        std::fs::write(
            root.join("voir.ps1"),
            "\u{feff}# nom: Voir les éléments\n# fichiers: txt, dossier\n# barre: oui\nforeach ($a in $args) { Split-Path -Leaf $a }\n",
        )
        .unwrap();
        std::fs::write(root.join("notes.md"), "pas un script").unwrap();
        let found = list_in(&root);
        assert_eq!(found.len(), 1);
        let s = &found[0];
        assert_eq!((s.name.as_str(), s.toolbar), ("Voir les éléments", true));
        // Un nom qui ressemble à une commande reste un simple nom.
        let tricky = root.join("a b $(Get-Date); x.txt");
        std::fs::write(&tricky, "x").unwrap();
        let entry = Entry::stat(&tricky).unwrap();
        assert!(s.fits(std::slice::from_ref(&entry)));
        assert!(!s.fits(&[Entry::stat(&root.join("notes.md")).unwrap()]));
        let out = execute(s, &[tricky], &root, &root);
        assert!(out.ok, "{}", out.output);
        assert_eq!(out.output, "a b $(Get-Date); x.txt");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn adding_a_file_copies_it_without_replacing() {
        let root = crate::archive::temp_dir("ajout").unwrap();
        let dir = root.join("scripts");
        let file = root.join("mon outil.py");
        std::fs::write(&file, "print(1)").unwrap();
        std::fs::write(root.join("photo.jpg"), "x").unwrap();
        let files = [file.clone(), root.join("photo.jpg")];
        assert_eq!(add(&files, &dir).unwrap(), 1, "seuls les scripts sont ajoutés");
        assert_eq!(add(&files, &dir).unwrap(), 1);
        assert_eq!(list_in(&dir).len(), 2, "le premier n'est pas remplacé");
        assert!(file.exists(), "l'original reste");
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Un programme ordinaire (sans réglages en tête) s'ouvre dans sa fenêtre, sans qu'on lui
    /// impose les fichiers sélectionnés.
    #[test]
    fn a_plain_program_runs_like_by_hand() {
        let root = crate::archive::temp_dir("ordinaire").unwrap();
        let file = root.join("serveur.py");
        std::fs::write(&file, "#!/usr/bin/env python3\nimport sys, os\nif __name__ == '__main__':\n    print('arguments', len(sys.argv) - 1, os.path.basename(__file__))\n").unwrap();
        let s = &list_in(&root)[0];
        assert!(s.console && !s.takes_files);
        let mut command = window_command(s, std::slice::from_ref(&file), &root, &root);
        // Sans fenêtre pour l'essai : « Entrée » ne vient jamais, la sortie suffit.
        let out = command.stdin(std::process::Stdio::null()).output().expect("Python installé");
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.contains("arguments 0 serveur.py"), "{text}");
        std::fs::write(root.join("pour nous.py"), "# nom: Pour nous\nprint(1)\n").unwrap();
        assert!(!list_in(&root).iter().find(|s| s.name == "Pour nous").unwrap().console);
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Ouvre une vraie fenêtre (elle se referme tout de suite) et vérifie que le script y a
    /// bien un clavier et un affichage : `cargo test real_window -- --ignored`.
    #[test]
    #[ignore]
    fn real_window() {
        let root = crate::archive::temp_dir("fenêtre noire").unwrap();
        let file = root.join("mon script.py");
        std::fs::write(
            &file,
            "import os, sys\nopen('resultat.txt', 'w').write(f'{sys.stdin.isatty()} {sys.stdout.isatty()}')\nos._exit(0)\n",
        )
        .unwrap();
        let s = &list_in(&root)[0];
        open_window(&window_command(s, &[], &root, &root)).unwrap();
        let result = root.join("resultat.txt");
        for _ in 0..100 {
            if std::fs::read_to_string(&result).is_ok_and(|t| !t.is_empty()) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert_eq!(std::fs::read_to_string(&result).unwrap(), "True True");
        std::thread::sleep(std::time::Duration::from_millis(500));
        let _ = std::fs::remove_dir_all(root);
    }

    /// Un programme avec une option « --dossier » reçoit le dossier sur lequel on a cliqué.
    #[test]
    fn the_clicked_folder_is_shared() {
        let root = crate::archive::temp_dir("nas").unwrap();
        let chosen = root.join("mes photos");
        std::fs::create_dir(&chosen).unwrap();
        let file = root.join("nas.py");
        std::fs::write(
            &file,
            "import argparse\nap = argparse.ArgumentParser()\nap.add_argument(\"--dossier\", default=\"partage\")\nprint('partage:', ap.parse_args().dossier)\n",
        )
        .unwrap();
        let s = &list_in(&root)[0];
        let run = |selected: &[PathBuf]| {
            let out = window_command(s, selected, &root, &root).stdin(std::process::Stdio::null()).output().unwrap();
            String::from_utf8_lossy(&out.stdout).into_owned()
        };
        assert!(run(std::slice::from_ref(&chosen)).contains("mes photos"));
        // Clic sur un fichier : le programme garde son dossier habituel.
        assert!(run(std::slice::from_ref(&file)).contains("partage: partage"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn examples_run() {
        let root = crate::archive::temp_dir("exemples").unwrap();
        let dir = root.join("scripts");
        assert_eq!(add_examples(&dir).unwrap(), 3);
        assert_eq!(add_examples(&dir).unwrap(), 0, "rien n'est remplacé");
        let file = root.join("photo.txt");
        std::fs::write(&file, "x").unwrap();
        let all = list_in(&dir);
        let by_name = |n: &str| all.iter().find(|s| s.name == n).unwrap();
        let count = execute(by_name("Compter les fichiers"), std::slice::from_ref(&file), &root, &root);
        assert!(count.ok && count.output.starts_with("1 fichier(s)"), "{}", count.output);
        let renamed = execute(by_name("Ajouter la date au nom"), std::slice::from_ref(&file), &root, &root);
        assert!(renamed.ok, "{}", renamed.output);
        assert!(!file.exists());
        assert!(std::fs::read_dir(&root).unwrap().flatten().any(|e| e.file_name().to_string_lossy().ends_with(" photo.txt")));
        std::fs::remove_dir_all(root).unwrap();
    }
}
