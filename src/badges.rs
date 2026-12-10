//! Petites pastilles sur les icônes : l'état OneDrive (en ligne seulement ou sur le PC) et,
//! si on l'active, l'état Git des projets (modifié, nouveau).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::Instant;

use eframe::egui::{self, pos2, Color32, Painter, Rect, Stroke};

use crate::fs::Entry;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Badge {
    /// OneDrive : le contenu est seulement en ligne.
    Online,
    /// OneDrive : le fichier est sur le PC.
    Local,
    /// Git : modifié depuis le dernier enregistrement.
    Modified,
    /// Git : pas encore suivi.
    New,
}

/// Attributs que Windows donne aux fichiers dont le contenu est resté en ligne.
const ONLINE_ONLY: u32 = 0x0040_0000 | 0x0004_0000 | 0x1000;

fn onedrive_folders() -> &'static [PathBuf] {
    static FOLDERS: std::sync::OnceLock<Vec<PathBuf>> = std::sync::OnceLock::new();
    FOLDERS.get_or_init(|| {
        ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"].iter().filter_map(std::env::var_os).map(PathBuf::from).collect()
    })
}

fn onedrive(e: &Entry, folders: &[PathBuf]) -> Option<Badge> {
    if !folders.iter().any(|f| e.path.starts_with(f) && e.path != *f) {
        return None;
    }
    if e.attrs & ONLINE_ONLY != 0 {
        Some(Badge::Online)
    } else {
        (!e.is_dir).then_some(Badge::Local)
    }
}

/// Le projet Git qui contient ce dossier.
fn repository(folder: &Path) -> Option<&Path> {
    folder.ancestors().find(|a| a.join(".git").exists())
}

/// Lit la réponse de « git status --porcelain -z » : chemin complet → pastille.
fn parse(root: &Path, text: &str) -> HashMap<PathBuf, Badge> {
    let mut out = HashMap::new();
    let mut parts = text.split('\0');
    while let Some(part) = parts.next() {
        let (Some(code), Some(file)) = (part.get(..2), part.get(3..)) else { continue };
        // Un renommage est suivi de l'ancien nom, à sauter.
        if code.starts_with(['R', 'C']) {
            parts.next();
        }
        let badge = if code == "??" { Badge::New } else { Badge::Modified };
        let path: PathBuf = file.split('/').filter(|p| !p.is_empty()).fold(root.to_path_buf(), |p, part| p.join(part));
        out.insert(path, badge);
    }
    out
}

fn status(root: &Path) -> HashMap<PathBuf, Badge> {
    let mut command = Command::new("git");
    // Sans programme de surveillance désigné par le projet, et sans toucher à ses verrous.
    command.args(["-c", "core.fsmonitor=false", "--no-optional-locks", "-C"]).arg(root);
    command.args(["status", "--porcelain", "-z"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // sans fenêtre
    }
    match command.output() {
        Ok(out) if out.status.success() => parse(root, &String::from_utf8_lossy(&out.stdout)),
        _ => HashMap::new(),
    }
}

struct Project {
    asked: Instant,
    files: HashMap<PathBuf, Badge>,
}

static PROJECTS: Mutex<Option<HashMap<PathBuf, Project>>> = Mutex::new(None);

/// État Git d'un élément ; la lecture se fait en arrière-plan, au plus toutes les 5 secondes.
fn git(e: &Entry, ctx: &egui::Context) -> Option<Badge> {
    let root = repository(e.path.parent()?)?.to_path_buf();
    let mut all = PROJECTS.lock().ok()?;
    let all = all.get_or_insert_with(HashMap::new);
    let stale = all.get(&root).is_none_or(|p| p.asked.elapsed().as_secs() >= 5);
    if stale {
        let project = all.entry(root.clone()).or_insert_with(|| Project { asked: Instant::now(), files: HashMap::new() });
        project.asked = Instant::now();
        let (root, ctx) = (root.clone(), ctx.clone());
        std::thread::spawn(move || {
            let files = status(&root);
            if let Some(p) = PROJECTS.lock().ok().as_mut().and_then(|m| m.as_mut()).and_then(|m| m.get_mut(&root)) {
                if p.files != files {
                    p.files = files;
                    ctx.request_repaint();
                }
            }
        });
    }
    find(&all.get(&root)?.files, e)
}

/// Un dossier est « modifié » dès que quelque chose a changé dedans.
fn find(files: &HashMap<PathBuf, Badge>, e: &Entry) -> Option<Badge> {
    if let Some(badge) = files.get(&e.path) {
        return Some(*badge);
    }
    // Un dossier entièrement nouveau couvre ce qu'il contient.
    if e.path.ancestors().skip(1).any(|a| files.get(a) == Some(&Badge::New)) {
        return Some(Badge::New);
    }
    (e.is_dir && files.keys().any(|f| f.starts_with(&e.path))).then_some(Badge::Modified)
}

/// Dessine la pastille de l'élément en bas à droite de son icône.
pub fn draw(painter: &Painter, icon: Rect, e: &Entry, show_git: bool) {
    if crate::vfs::is_virtual_item(&e.path) {
        return;
    }
    let badge = onedrive(e, onedrive_folders()).or_else(|| if show_git { git(e, painter.ctx()) } else { None });
    let Some(badge) = badge else { return };
    let size = icon.width() * 0.28;
    let c = pos2(icon.right() - size * 0.4, icon.bottom() - size * 0.4);
    let outline = Stroke::new(1.0_f32, Color32::from_black_alpha(180));
    match badge {
        Badge::Online => {
            painter.circle(c, size, Color32::WHITE, outline);
            painter.circle_filled(c, size * 0.6, Color32::from_rgb(60, 140, 230));
        }
        Badge::Local => {
            painter.circle(c, size, Color32::from_rgb(50, 160, 70), outline);
            let line = Stroke::new((size * 0.35).max(1.0), Color32::WHITE);
            let at = |x: f32, y: f32| pos2(c.x + x * size, c.y + y * size);
            painter.line_segment([at(-0.55, 0.0), at(-0.15, 0.4)], line);
            painter.line_segment([at(-0.15, 0.4), at(0.55, -0.35)], line);
        }
        Badge::Modified => {
            painter.circle(c, size, Color32::from_rgb(235, 130, 30), outline);
        }
        Badge::New => {
            painter.circle(c, size, Color32::from_rgb(60, 190, 80), outline);
            let line = Stroke::new((size * 0.35).max(1.0), Color32::WHITE);
            painter.line_segment([pos2(c.x - size * 0.55, c.y), pos2(c.x + size * 0.55, c.y)], line);
            painter.line_segment([pos2(c.x, c.y - size * 0.55), pos2(c.x, c.y + size * 0.55)], line);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, is_dir: bool, attrs: u32) -> Entry {
        let path = PathBuf::from(path);
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        Entry { name, path, is_dir, is_link: false, size: 0, modified: None, created: None, accessed: None, attrs, hidden: false, system: false }
    }

    #[test]
    fn git_status_gives_badges() {
        let root = Path::new("C:\\projet");
        let files = parse(root, " M src/a.rs\0?? neuf/\0R  b.txt\0ancien.txt\0");
        assert_eq!(files.len(), 3);
        assert_eq!(find(&files, &entry("C:\\projet\\src\\a.rs", false, 0)), Some(Badge::Modified));
        assert_eq!(find(&files, &entry("C:\\projet\\src", true, 0)), Some(Badge::Modified));
        assert_eq!(find(&files, &entry("C:\\projet\\neuf\\x.txt", false, 0)), Some(Badge::New));
        assert_eq!(find(&files, &entry("C:\\projet\\b.txt", false, 0)), Some(Badge::Modified));
        assert_eq!(find(&files, &entry("C:\\projet\\intact.txt", false, 0)), None);
    }

    #[test]
    fn onedrive_files_say_where_they_are() {
        let folders = [PathBuf::from("C:\\Users\\x\\OneDrive")];
        assert_eq!(onedrive(&entry("C:\\Users\\x\\OneDrive\\a.txt", false, 0x0040_0000), &folders), Some(Badge::Online));
        assert_eq!(onedrive(&entry("C:\\Users\\x\\OneDrive\\a.txt", false, 0x20), &folders), Some(Badge::Local));
        assert_eq!(onedrive(&entry("C:\\Users\\x\\a.txt", false, 0x20), &folders), None);
    }
}
