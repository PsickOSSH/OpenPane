//! Opérations longues sur les fichiers, dans un fil séparé.

use crate::i18n::tr;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime};

use crate::fs::Entry;

/// Choix proposés quand la destination existe déjà (WHENEXISTS de l'original).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Conflict {
    Ask,
    Skip,
    Replace,
    Rename,
    RenameOld,
    KeepNewer,
}

#[derive(Clone)]
pub struct Pair {
    pub from: PathBuf,
    pub to: PathBuf,
}

pub enum Job {
    /// Copie ou déplace chaque élément vers sa cible exacte.
    Transfer { items: Vec<Pair>, moving: bool, conflict: Conflict },
    Delete { items: Vec<PathBuf>, permanent: bool },
    Zip { items: Vec<PathBuf>, archive: PathBuf },
    /// `members` vide = toute l'archive.
    Extract { archive: PathBuf, members: Vec<String>, dest: PathBuf, open: bool },
    Sync { copies: Vec<Pair>, deletes: Vec<PathBuf> },
    /// (chemin distant, dossier ?)
    Download { site: String, items: Vec<(String, bool)>, dest: PathBuf, open: bool },
    /// Déplacement depuis un serveur : seul ce qui est bien arrivé est retiré du serveur.
    FtpMove { site: String, items: Vec<(String, bool)>, dest: PathBuf },
    /// Déplacement vers un serveur : les originaux vont à la corbeille si tout est envoyé.
    FtpMoveUp { site: String, items: Vec<PathBuf>, remote: String },
    EmptyTrash,
    Upload { site: String, items: Vec<PathBuf>, remote: String },
    RemoteDelete { site: String, items: Vec<(String, bool)> },
    RemoteRename { site: String, from: String, to: String },
    RemoteMakeDir { site: String, path: String },
    ZipEdit { archive: PathBuf, change: crate::zipedit::Change },
    /// Opération avec un téléphone ; Windows montre sa propre progression.
    Phone(crate::phone::Op),
    /// Efface en écrasant le contenu (`passes` fois) avant de supprimer.
    Shred { items: Vec<PathBuf>, passes: u32 },
    Convert { items: Vec<PathBuf>, spec: crate::imaging::Spec },
    /// Convertit sur le disque (dossier provisoire) puis envoie le résultat sur un serveur.
    ConvertUpload { items: Vec<PathBuf>, spec: crate::imaging::Spec, site: String, remote: String },
    /// Pareil, vers un dossier d'un téléphone ou d'un autre appareil.
    ConvertToPhone { items: Vec<PathBuf>, spec: crate::imaging::Spec, folder: PathBuf },
    Undo(Undo),
}

/// Ce qu'il faut faire pour revenir en arrière.
#[derive(Clone, Debug)]
pub enum Undo {
    /// (ancien nom, nouveau nom)
    Rename(Vec<(PathBuf, PathBuf)>),
    /// `moved` : (origine, destination). `emptied` : dossiers d'origine retirés.
    Move { moved: Vec<(PathBuf, PathBuf)>, emptied: Vec<PathBuf>, created: Vec<PathBuf> },
    /// Éléments créés (copie, archive, nouveau dossier) : ils iront à la corbeille.
    Created(Vec<PathBuf>),
    /// Éléments envoyés à la corbeille depuis l'instant donné (secondes Unix).
    Trashed { items: Vec<PathBuf>, since: i64 },
}

impl Undo {
    pub fn describe(&self) -> String {
        match self {
            Undo::Rename(p) => tf!("le renommage de {} élément(s)", p.len()),
            Undo::Move { moved, .. } => tf!("le déplacement de {} élément(s)", moved.len()),
            Undo::Created(c) => tf!("la création de {} élément(s) (envoyés à la corbeille)", c.len()),
            Undo::Trashed { items, .. } => tf!("la suppression de {} élément(s)", items.len()),
        }
    }
}

impl Job {
    pub fn title(&self) -> &'static str {
        match self {
            Job::Transfer { moving: true, .. } => tr("Déplacement"),
            Job::Transfer { .. } => tr("Copie"),
            Job::Delete { .. } | Job::RemoteDelete { .. } => tr("Suppression"),
            Job::Zip { .. } => tr("Archivage"),
            Job::Extract { .. } => tr("Extraction"),
            Job::Sync { .. } => tr("Synchronisation"),
            Job::Download { .. } => tr("Téléchargement"),
            Job::FtpMove { .. } | Job::FtpMoveUp { .. } => tr("Déplacement"),
            Job::EmptyTrash => tr("Vidage de la corbeille"),
            Job::Upload { .. } => tr("Envoi"),
            Job::RemoteRename { .. } => tr("Renommage"),
            Job::ZipEdit { .. } => tr("Modification de l'archive"),
            Job::Phone(crate::phone::Op::Delete(_)) => tr("Suppression"),
            Job::Phone(crate::phone::Op::Rename { .. }) => tr("Renommage"),
            Job::Phone(crate::phone::Op::MakeDir { .. }) => tr("Création"),
            Job::Phone(_) => tr("Copie"),
            Job::RemoteMakeDir { .. } => tr("Création"),
            Job::Shred { .. } => tr("Suppression sécurisée"),
            Job::Convert { .. } | Job::ConvertUpload { .. } | Job::ConvertToPhone { .. } => tr("Conversion"),
            Job::Undo(_) => tr("Annulation"),
        }
    }
}

/// État partagé avec la fenêtre.
#[derive(Default, Clone)]
pub struct Progress {
    pub current: String,
    pub done: u64,
    /// 0 = inconnu.
    pub total: u64,
    /// `done` et `total` sont les unités de travail de Windows (suppression), pas des octets.
    pub work: bool,
    /// Fichiers et dossiers que Windows a commencé à traiter.
    pub handled: u64,
    /// Le total compte des éléments (déplacement instantané), pas des octets.
    pub items: bool,
}

pub enum Event {
    Conflict { source: Entry, target: Entry },
    Done { title: String, count: usize, errors: Vec<String>, undo: Option<Undo>, open: Option<PathBuf> },
}

pub struct Running {
    pub title: String,
    pub progress: Arc<Mutex<Progress>>,
    pub paused: Arc<AtomicBool>,
    pub started: Instant,
    pub events: Receiver<Event>,
    pub answers: Sender<(Conflict, bool)>,
    pub cancel: Arc<AtomicBool>,
    pub question: Option<(Entry, Entry)>,
}

/// Ce qu'on peut consulter pendant la copie d'un fichier.
#[derive(Clone)]
struct Meter {
    progress: Arc<Mutex<Progress>>,
    paused: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
    repaint: Arc<dyn Fn() + Send + Sync>,
    last: Arc<Mutex<Instant>>,
}

impl Meter {
    /// Attend pendant une pause ; faux s'il faut tout arrêter.
    fn go_on(&self) -> bool {
        while self.paused.load(Ordering::Relaxed) && !self.cancel.load(Ordering::Relaxed) {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        !self.cancel.load(Ordering::Relaxed)
    }

    fn add(&self, bytes: u64) {
        if let Ok(mut p) = self.progress.lock() {
            p.done += bytes;
        }
        self.wake(false);
    }

    fn wake(&self, now: bool) {
        if let Ok(mut last) = self.last.lock() {
            if now || last.elapsed().as_millis() >= 100 {
                *last = Instant::now();
                (self.repaint)();
            }
        }
    }
}

struct Ctx {
    tx: Sender<Event>,
    answers: Receiver<(Conflict, bool)>,
    meter: Meter,
    conflict: Conflict,
    errors: Vec<String>,
    count: usize,
    /// Journal pour l'annulation.
    moved: Vec<(PathBuf, PathBuf)>,
    emptied: Vec<PathBuf>,
    created: Vec<PathBuf>,
    open: Option<PathBuf>,
}

impl Ctx {
    fn cancelled(&self) -> bool {
        !self.meter.go_on()
    }
    fn progress(&self, p: impl std::fmt::Display) {
        if let Ok(mut state) = self.meter.progress.lock() {
            state.current = p.to_string();
        }
        self.meter.wake(false);
    }
    fn total(&self, total: u64) {
        if let Ok(mut state) = self.meter.progress.lock() {
            state.total = total;
        }
    }
    fn total_items(&self, total: u64) {
        if let Ok(mut state) = self.meter.progress.lock() {
            state.total = total;
            state.items = true;
        }
    }
    fn fail(&mut self, p: &Path, e: impl std::fmt::Display) {
        self.errors.push(format!("{} : {e}", p.display()));
    }
    /// Retient un élément nouveau, sauf s'il est déjà dans un dossier retenu.
    fn made(&mut self, p: &Path) {
        if !self.created.iter().any(|c| p.starts_with(c)) {
            self.created.push(p.to_path_buf());
        }
    }
}

/// Traduit les nouvelles de Windows en barre de progression ; `bar` : suivre aussi son
/// avancement (sinon la barre compte les éléments demandés).
fn deletion_report(meter: Meter, bar: bool, emptying: bool) -> crate::recycle::Report {
    use crate::recycle::Step;
    Box::new(move |step| {
        if let Ok(mut state) = meter.progress.lock() {
            match step {
                Step::Item { name, permanent } => {
                    state.handled += 1;
                    state.current = if emptying {
                        tf!("Suppression : {name}")
                    } else if permanent {
                        tf!("Suppression définitive (trop gros pour la corbeille) : {name}")
                    } else {
                        tf!("Envoi à la corbeille : {name}")
                    };
                }
                Step::Work { done, total } if bar && total > 0 => {
                    state.work = true;
                    state.done = done;
                    state.total = total;
                }
                Step::Work { .. } => {}
            }
        }
        meter.wake(false);
        // Pause et « Interrompre » agissent aussi ici.
        meter.go_on()
    })
}

/// Windows refuse-t-il que l'on crée un fichier (ou un dossier) ici ? On essaie, puis on retire.
fn locked(folder: Option<&Path>, for_folder: bool) -> bool {
    let Some(folder) = folder.filter(|f| cfg!(windows) && f.is_dir()) else { return false };
    let probe = folder.join(format!(".openpane-droits-{}", std::process::id()));
    let made = if for_folder { fs::create_dir(&probe) } else { File::options().write(true).create_new(true).open(&probe).map(drop) };
    match made {
        Ok(()) => {
            let _ = if for_folder { fs::remove_dir(&probe) } else { fs::remove_file(&probe) };
            false
        }
        Err(e) => e.kind() == io::ErrorKind::PermissionDenied,
    }
}

fn unix_now() -> i64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

pub fn start(job: Job, repaint: Box<dyn Fn() + Send + Sync>) -> Running {
    let (tx, events) = channel();
    let (answers, answer_rx) = channel();
    let title = job.title().to_string();
    let meter = Meter {
        progress: Arc::default(),
        paused: Arc::new(AtomicBool::new(false)),
        cancel: Arc::new(AtomicBool::new(false)),
        repaint: Arc::from(repaint),
        last: Arc::new(Mutex::new(Instant::now())),
    };
    let running = Running {
        title: title.clone(),
        progress: meter.progress.clone(),
        paused: meter.paused.clone(),
        started: Instant::now(),
        events,
        answers,
        cancel: meter.cancel.clone(),
        question: None,
    };
    let mut ctx = Ctx {
        tx,
        answers: answer_rx,
        meter,
        conflict: Conflict::Ask,
        errors: Vec::new(),
        count: 0,
        moved: Vec::new(),
        emptied: Vec::new(),
        created: Vec::new(),
        open: None,
    };
    std::thread::spawn(move || {
        let undo = run(job, &mut ctx);
        let done = Event::Done {
            title,
            count: ctx.count,
            errors: std::mem::take(&mut ctx.errors),
            undo,
            open: ctx.open.take(),
        };
        let _ = ctx.tx.send(done);
        ctx.meter.wake(true);
    });
    running
}

fn created_undo(ctx: &mut Ctx) -> Option<Undo> {
    let created = std::mem::take(&mut ctx.created);
    (!created.is_empty()).then_some(Undo::Created(created))
}

fn size_of(paths: &[PathBuf]) -> u64 {
    paths
        .iter()
        .map(|p| match Entry::stat(p) {
            Some(e) if e.is_dir && !e.is_link => crate::fs::tree_size(p).0,
            Some(e) => e.size,
            None => 0,
        })
        .sum()
}

fn run(job: Job, ctx: &mut Ctx) -> Option<Undo> {
    match job {
        Job::Transfer { items, moving, conflict } => {
            ctx.conflict = conflict;
            // Ce qui touche un dossier où vous n'avez pas le droit d'écrire est confié à Windows,
            // qui demande l'autorisation d'administrateur.
            let (protected, items): (Vec<Pair>, Vec<Pair>) = items.into_iter().partition(|p| {
                let folder = p.from.is_dir();
                locked(p.to.parent(), folder) || (moving && locked(p.from.parent(), folder))
            });
            // Un déplacement sur le même lecteur est instantané : pas de total.
            let drive = |p: &Path| p.components().next().map(|c| c.as_os_str().to_ascii_lowercase());
            let by_bytes = !moving || items.iter().any(|p| drive(&p.from) != drive(&p.to));
            if by_bytes {
                ctx.progress(tr("Calcul de la taille…"));
                let sources: Vec<PathBuf> = items.iter().map(|p| p.from.clone()).collect();
                ctx.total(size_of(&sources));
            } else {
                // Même lecteur : la barre avance élément par élément.
                ctx.total_items(items.len() as u64);
            }
            for pair in items {
                if ctx.cancelled() {
                    break;
                }
                transfer(&pair.from, &pair.to, moving, ctx);
                if !by_bytes {
                    ctx.meter.add(1);
                }
            }
            if !protected.is_empty() && !ctx.cancelled() {
                ctx.progress(tr("En attente de l'autorisation d'administrateur…"));
                let tasks: Vec<_> = protected
                    .into_iter()
                    .map(|p| {
                        // Copier sur place : un nom libre, comme d'habitude.
                        let to = if same_path(&p.from, &p.to) { free_name(&p.to) } else { p.to };
                        if moving {
                            crate::elevated::Task::Move(p.from, to)
                        } else {
                            crate::elevated::Task::Copy(p.from, to)
                        }
                    })
                    .collect();
                match crate::elevated::run(&tasks) {
                    Ok(()) => ctx.count += tasks.len(),
                    Err(e) => ctx.errors.push(e),
                }
            }
            if !moving {
                return created_undo(ctx);
            }
            let moved = std::mem::take(&mut ctx.moved);
            (!moved.is_empty()).then(|| Undo::Move {
                moved,
                emptied: std::mem::take(&mut ctx.emptied),
                created: std::mem::take(&mut ctx.created),
            })
        }
        Job::Delete { items, permanent } => {
            let since = unix_now() - 2;
            let mut gone = Vec::new();
            if permanent {
                let (protected, items): (Vec<PathBuf>, Vec<PathBuf>) = items.into_iter().partition(|p| locked(p.parent(), p.is_dir()));
                if !protected.is_empty() {
                    ctx.progress(tr("En attente de l'autorisation d'administrateur…"));
                    let tasks: Vec<_> =
                        protected.into_iter().map(|item| crate::elevated::Task::Delete { item, permanent: true }).collect();
                    match crate::elevated::run(&tasks) {
                        Ok(()) => ctx.count += tasks.len(),
                        Err(e) => ctx.errors.push(e),
                    }
                }
                ctx.total_items(items.len() as u64);
                for p in items {
                    if ctx.cancelled() {
                        break;
                    }
                    ctx.progress(p.display());
                    delete(&p, true, ctx);
                    ctx.meter.add(1);
                }
            } else {
                // La corbeille par paquets : une seule demande à Windows pour 100 éléments.
                // Un seul paquet : barre animée (Windows ne dit pas où il en est).
                if items.len() > 100 {
                    ctx.total_items(items.len() as u64);
                }
                for group in items.chunks(100) {
                    if ctx.cancelled() {
                        break;
                    }
                    ctx.progress(tf!("Envoi à la corbeille : {}", group[0].display()));
                    // Avec un seul paquet, la barre suit ce que Windows dit de son avancement.
                    let report = deletion_report(ctx.meter.clone(), items.len() <= 100, false);
                    if crate::recycle::delete_reporting(group, report).is_ok() {
                        ctx.count += group.len();
                        gone.extend_from_slice(group);
                    } else if !ctx.cancelled() {
                        // Un élément pose problème : un par un, pour dire lequel.
                        for p in group {
                            if fs::symlink_metadata(p).is_err() {
                                gone.push(p.clone());
                                ctx.count += 1;
                                continue;
                            }
                            let before = ctx.count;
                            delete(p, false, ctx);
                            if ctx.count > before {
                                gone.push(p.clone());
                            }
                        }
                    }
                    ctx.meter.add(group.len() as u64);
                }
            }
            (!permanent && !gone.is_empty()).then_some(Undo::Trashed { items: gone, since })
        }
        Job::Zip { items, archive } => {
            ctx.total(size_of(&items));
            let seven = archive.extension().is_some_and(|e| e.eq_ignore_ascii_case("7z"));
            let made = if seven { seven_items(&items, &archive, ctx) } else { zip_items(&items, &archive, ctx) };
            match made {
                Ok(true) => Some(Undo::Created(vec![archive])),
                Ok(false) => None,
                Err(e) => {
                    ctx.fail(&archive, e);
                    let _ = fs::remove_file(&archive);
                    None
                }
            }
        }
        Job::Extract { archive, members, dest, open } => {
            let meter = ctx.meter.clone();
            let mut step = |name: &Path, size: u64| {
                if let Ok(mut p) = meter.progress.lock() {
                    p.current = name.display().to_string();
                }
                meter.add(size);
                meter.go_on()
            };
            let mut x = crate::archive::Extraction { dest: &dest, step: &mut step, created: Vec::new(), count: 0 };
            let result = crate::archive::extract(&archive, &members, &mut x);
            let (created, count) = (std::mem::take(&mut x.created), x.count);
            ctx.count = count;
            if let Err(e) = result {
                ctx.fail(&archive, e);
            }
            if open {
                // Fichier ouvert depuis l'archive : rien à annuler.
                ctx.open = created.first().cloned();
                return None;
            }
            (!created.is_empty()).then_some(Undo::Created(created))
        }
        Job::Sync { copies, deletes } => {
            ctx.conflict = Conflict::Replace;
            for p in deletes {
                if ctx.cancelled() {
                    return None;
                }
                ctx.progress(p.display());
                delete(&p, false, ctx);
            }
            let sources: Vec<PathBuf> = copies.iter().map(|p| p.from.clone()).collect();
            ctx.total(size_of(&sources));
            for pair in copies {
                if ctx.cancelled() {
                    break;
                }
                if let Some(parent) = pair.to.parent() {
                    if let Err(e) = fs::create_dir_all(parent) {
                        ctx.fail(parent, e);
                        continue;
                    }
                }
                transfer(&pair.from, &pair.to, false, ctx);
            }
            None
        }
        Job::EmptyTrash => {
            ctx.progress(tr("Vidage de la corbeille…"));
            // La barre part de zéro, avant même que Windows ait compté.
            if let Ok(mut state) = ctx.meter.progress.lock() {
                state.work = true;
                state.total = 1;
            }
            match crate::recycle::empty_reporting(deletion_report(ctx.meter.clone(), true, true)) {
                Ok(count) => ctx.count = count,
                Err(e) => ctx.errors.push(e),
            }
            None
        }
        Job::FtpMove { site, items, dest } => {
            match download(&site, &items, &dest, ctx) {
                Ok(arrived) => {
                    if let Err(e) = remove_from_server(&site, &arrived, ctx) {
                        ctx.errors.push(e);
                    }
                }
                Err(e) => ctx.errors.push(e),
            }
            None
        }
        Job::FtpMoveUp { site, items, remote } => {
            ctx.total(size_of(&items));
            match upload(&site, &items, &remote, ctx) {
                Ok(()) if ctx.errors.is_empty() && !ctx.cancelled() => {
                    if let Err(e) = crate::recycle::delete(&items) {
                        ctx.errors.push(tf!("Envoyés, mais les originaux sont restés : {e}"));
                    }
                }
                Ok(()) => ctx.errors.push(tr("Tout n'a pas été envoyé : les originaux sont gardés").into()),
                Err(e) => ctx.errors.push(e),
            }
            None
        }
        Job::Download { site, items, dest, open } => {
            if let Err(e) = download(&site, &items, &dest, ctx) {
                ctx.errors.push(e);
            }
            if open {
                ctx.open = ctx.created.first().cloned();
                return None;
            }
            created_undo(ctx)
        }
        Job::Upload { site, items, remote } => {
            ctx.total(size_of(&items));
            if let Err(e) = upload(&site, &items, &remote, ctx) {
                ctx.errors.push(e);
            }
            None
        }
        Job::RemoteDelete { site, items } => {
            let result = crate::ftp::Session::open(&site).and_then(|mut session| {
                for (remote, dir) in &items {
                    let meter = ctx.meter.clone();
                    session.delete(remote, *dir, &mut |name| {
                        if let Ok(mut p) = meter.progress.lock() {
                            p.current = name.to_string();
                        }
                        meter.wake(false);
                        meter.go_on()
                    })?;
                    ctx.count += 1;
                }
                Ok(())
            });
            if let Err(e) = result {
                ctx.errors.push(e);
            }
            None
        }
        Job::Phone(op) => {
            ctx.progress(tr("Téléphone…"));
            match crate::phone::run(&op) {
                Ok(count) => {
                    ctx.count = count;
                    if let crate::phone::Op::CopyOut { items, dest, open: true } = &op {
                        ctx.open = items.first().and_then(|i| i.file_name()).map(|n| dest.join(n));
                    }
                }
                Err(e) => ctx.errors.push(e),
            }
            None
        }
        Job::ZipEdit { archive, change } => {
            ctx.progress(archive.display());
            let meter = ctx.meter.clone();
            match crate::zipedit::apply(&archive, &change, &|| meter.go_on()) {
                Ok(count) => ctx.count = count,
                Err(e) => ctx.fail(&archive, e),
            }
            None
        }
        Job::RemoteRename { site, from, to } => {
            let result = crate::ftp::Session::open(&site).and_then(|mut s| s.rename(&from, &to));
            match result {
                Ok(()) => ctx.count = 1,
                Err(e) => ctx.errors.push(e),
            }
            None
        }
        Job::RemoteMakeDir { site, path } => {
            match crate::ftp::Session::open(&site).and_then(|mut s| s.make_dir(&path)) {
                Ok(()) => ctx.count = 1,
                Err(e) => ctx.errors.push(e),
            }
            None
        }
        Job::Shred { items, passes } => {
            ctx.total(size_of(&items).saturating_mul(passes.max(1) as u64));
            for p in items {
                if ctx.cancelled() {
                    break;
                }
                shred_path(&p, passes.max(1), ctx);
            }
            None
        }
        Job::Convert { items, spec } => {
            let count = items.len();
            for (i, source) in items.iter().enumerate() {
                if ctx.cancelled() {
                    break;
                }
                ctx.progress(format!("{} ({}/{count})", source.display(), i + 1));
                match crate::imaging::convert(source, &spec) {
                    Ok(out) => {
                        ctx.count += 1;
                        ctx.created.push(out);
                    }
                    Err(e) => ctx.fail(source, e),
                }
            }
            created_undo(ctx)
        }
        Job::ConvertUpload { items, spec, site, remote } => {
            let made = convert_aside(&items, spec, ctx)?;
            ctx.total(size_of(&made));
            if let Err(e) = upload(&site, &made, &remote, ctx) {
                ctx.errors.push(e);
            }
            None
        }
        Job::ConvertToPhone { items, spec, folder } => {
            let made = convert_aside(&items, spec, ctx)?;
            if !made.is_empty() {
                match crate::phone::run(&crate::phone::Op::CopyIn { files: made, folder }) {
                    Ok(count) => ctx.count = count,
                    Err(e) => ctx.errors.push(e),
                }
            }
            None
        }
        Job::Undo(undo) => {
            revert(undo, ctx);
            None
        }
    }
}

/// Suite de nombres imprévisibles pour écraser un fichier : l'aléa de Windows
/// (chaque `RandomState` est tiré au hasard), sans dépendance de plus.
struct Noise(u64);

impl Noise {
    fn new() -> Noise {
        use std::hash::{BuildHasher, Hasher};
        Noise(std::collections::hash_map::RandomState::new().build_hasher().finish() | 1)
    }

    fn fill(&mut self, buffer: &mut [u8]) {
        for chunk in buffer.chunks_mut(8) {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            chunk.copy_from_slice(&self.0.to_le_bytes()[..chunk.len()]);
        }
    }
}

/// Écrase le contenu d'un fichier : des données au hasard, et des zéros à la dernière
/// passe quand il y en a plusieurs. Rend faux si on a interrompu.
fn overwrite_file(path: &Path, passes: u32, ctx: &Ctx) -> io::Result<bool> {
    use std::io::{Seek, SeekFrom};
    let mut permissions = fs::metadata(path)?.permissions();
    if permissions.readonly() {
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        fs::set_permissions(path, permissions)?;
    }
    let mut file = File::options().write(true).open(path)?;
    let size = file.metadata()?.len();
    let mut noise = Noise::new();
    let mut block = vec![0u8; 1024 * 1024];
    for pass in 0..passes {
        file.seek(SeekFrom::Start(0))?;
        let zeros = passes > 1 && pass + 1 == passes;
        let mut left = size;
        while left > 0 {
            let n = left.min(block.len() as u64) as usize;
            if zeros {
                block[..n].fill(0);
            } else {
                noise.fill(&mut block[..n]);
            }
            file.write_all(&block[..n])?;
            left -= n as u64;
            ctx.meter.add(n as u64);
            if !ctx.meter.go_on() {
                return Ok(false);
            }
        }
        // Le disque doit vraiment recevoir chaque passe.
        file.sync_all()?;
    }
    Ok(true)
}

fn shred_path(path: &Path, passes: u32, ctx: &mut Ctx) {
    ctx.progress(path.display());
    let Some(entry) = Entry::stat(path) else { return };
    let result: io::Result<()> = (|| {
        if entry.is_link {
            // Un lien est retiré sans toucher à ce qu'il désigne.
            return if entry.is_dir { fs::remove_dir(path) } else { fs::remove_file(path) };
        }
        if entry.is_dir {
            for child in crate::fs::read_dir(path).map_err(io::Error::other)? {
                shred_path(&child.path, passes, ctx);
            }
            return fs::remove_dir(path);
        }
        if !overwrite_file(path, passes, ctx)? {
            return Ok(());
        }
        // Le nom est brouillé aussi, puis le fichier vidé et supprimé.
        File::options().write(true).open(path)?.set_len(0)?;
        let mut name = [0u8; 8];
        Noise::new().fill(&mut name);
        let scrambled = path.with_file_name(name.iter().map(|b| format!("{b:02x}")).collect::<String>());
        let last = if fs::rename(path, &scrambled).is_ok() { scrambled } else { path.to_path_buf() };
        fs::remove_file(last)
    })();
    match result {
        Ok(()) if !ctx.meter.cancel.load(Ordering::Relaxed) => ctx.count += 1,
        Ok(()) => {}
        Err(e) => ctx.fail(path, e),
    }
}

/// Retire du serveur ce qui a été téléchargé : les fichiers un par un, puis les dossiers
/// seulement s'ils sont vides (un fichier ignoré reste donc en place).
fn remove_from_server(site: &str, arrived: &[(String, bool)], ctx: &mut Ctx) -> Result<(), String> {
    let mut session = crate::ftp::Session::open(site)?;
    for (remote, _) in arrived.iter().filter(|a| !a.1) {
        if let Err(e) = session.remove_file(remote) {
            ctx.errors.push(tf!("Copié, mais resté sur le serveur : {remote} ({e})"));
        }
    }
    for (remote, _) in arrived.iter().rev().filter(|a| a.1) {
        if session.remove_empty_dir(remote).is_err() {
            ctx.errors.push(tf!("Dossier gardé sur le serveur (il n'est pas vide) : {remote}"));
        }
    }
    Ok(())
}

/// Rend ce qui est bien arrivé : (chemin distant, dossier ?).
fn download(site: &str, items: &[(String, bool)], dest: &Path, ctx: &mut Ctx) -> Result<Vec<(String, bool)>, String> {
    let mut arrived = Vec::new();
    let mut session = crate::ftp::Session::open(site)?;
    let mut waiting: Vec<(String, bool, PathBuf)> = items
        .iter()
        .filter_map(|(remote, dir)| {
            let name = remote.rsplit('/').next()?;
            Some((remote.clone(), *dir, dest.join(crate::archive::safe_relative(name)?)))
        })
        .collect();
    while let Some((remote, dir, target)) = waiting.pop() {
        if ctx.cancelled() {
            break;
        }
        ctx.progress(&remote);
        if dir {
            if fs::symlink_metadata(&target).is_err() {
                ctx.made(&target);
            }
            if let Err(e) = fs::create_dir_all(&target) {
                ctx.fail(&target, e);
                continue;
            }
            for child in session.list(&remote, &target)? {
                if !child.is_link {
                    waiting.push((crate::ftp::join(&remote, &child.name), child.is_dir, child.path));
                }
            }
            arrived.push((remote, true));
        } else {
            // Un fichier existant n'est jamais écrasé.
            let target = if fs::symlink_metadata(&target).is_ok() { free_name(&target) } else { target };
            let meter = ctx.meter.clone();
            // Coupure : on se reconnecte et on reprend là où on en était. Les attentes
            // s'allongent : environ une minute en tout pour que le serveur revienne.
            const WAITS: [u64; 6] = [2, 4, 8, 10, 15, 20];
            let mut attempt = 0;
            let result = loop {
                let result = session.fetch(&remote, &target, attempt > 0, &mut |n| {
                    meter.add(n);
                    meter.go_on()
                });
                if result.is_ok() || attempt >= WAITS.len() || ctx.cancelled() {
                    break result;
                }
                let wait = WAITS[attempt];
                attempt += 1;
                // Attente seconde par seconde, pour pouvoir interrompre.
                for left in (1..=wait).rev() {
                    ctx.progress(tf!("Connexion coupée — nouvel essai {attempt}/{} dans {left} s : {remote}", WAITS.len()));
                    if ctx.cancelled() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_secs(1));
                }
                if let Ok(again) = crate::ftp::Session::open(site) {
                    session = again;
                }
            };
            match result {
                Ok(true) => {
                    ctx.made(&target);
                    ctx.count += 1;
                    arrived.push((remote, false));
                }
                Ok(false) => break,
                Err(e) => {
                    crate::ftp::discard_partial(&target);
                    ctx.errors.push(format!("{remote} : {e}"));
                    // La connexion peut être désynchronisée après une erreur.
                    session = crate::ftp::Session::open(site)?;
                }
            }
        }
    }
    Ok(arrived)
}

/// Convertit des images dans un dossier provisoire, avant de les envoyer ailleurs.
fn convert_aside(items: &[PathBuf], mut spec: crate::imaging::Spec, ctx: &mut Ctx) -> Option<Vec<PathBuf>> {
    match crate::archive::temp_dir("convertir") {
        Ok(d) => spec.dest = Some(d),
        Err(e) => {
            ctx.errors.push(e.to_string());
            return None;
        }
    }
    let mut made = Vec::new();
    for source in items {
        if ctx.cancelled() {
            break;
        }
        ctx.progress(source.display());
        match crate::imaging::convert(source, &spec) {
            Ok(out) => made.push(out),
            Err(e) => ctx.fail(source, e),
        }
    }
    Some(made)
}

fn upload(site: &str, items: &[PathBuf], remote: &str, ctx: &mut Ctx) -> Result<(), String> {
    let mut session = crate::ftp::Session::open(site)?;
    let existing: Vec<String> = session.list(remote, Path::new(""))?.into_iter().map(|e| e.name).collect();
    let mut waiting: Vec<(PathBuf, String)> = Vec::new();
    for item in items {
        let Some(name) = item.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue };
        if existing.contains(&name) {
            ctx.errors.push(tf!("« {name} » existe déjà sur le serveur : non envoyé"));
            continue;
        }
        waiting.push((item.clone(), crate::ftp::join(remote, &name)));
    }
    while let Some((local, target)) = waiting.pop() {
        if ctx.cancelled() {
            break;
        }
        ctx.progress(local.display());
        let Some(entry) = Entry::stat(&local) else { continue };
        if entry.is_link {
            continue;
        }
        if entry.is_dir {
            if let Err(e) = session.make_dir(&target) {
                ctx.fail(&local, e);
                continue;
            }
            match crate::fs::read_dir(&local) {
                Ok(children) => {
                    for child in children {
                        waiting.push((child.path, crate::ftp::join(&target, &child.name)));
                    }
                }
                Err(e) => ctx.fail(&local, e),
            }
        } else {
            let meter = ctx.meter.clone();
            match session.upload(&local, &target, &mut |n| {
                meter.add(n);
                meter.go_on()
            }) {
                Ok(true) => ctx.count += 1,
                Ok(false) => break,
                Err(e) => {
                    ctx.fail(&local, e);
                    session = crate::ftp::Session::open(site)?;
                }
            }
        }
    }
    Ok(())
}

/// Exécute une annulation, sans jamais écraser quoi que ce soit.
fn revert(undo: Undo, ctx: &mut Ctx) {
    match undo {
        Undo::Rename(pairs) => {
            let back: Vec<(PathBuf, PathBuf)> = pairs.into_iter().map(|(a, b)| (b, a)).collect();
            match crate::dialogs::rename_batch(&back) {
                Ok(()) => ctx.count = back.len(),
                Err(e) => ctx.errors.push(e),
            }
        }
        Undo::Move { moved, emptied, created } => {
            for dir in &emptied {
                if let Err(e) = fs::create_dir_all(dir) {
                    ctx.fail(dir, e);
                }
            }
            for (from, to) in moved.into_iter().rev() {
                if ctx.cancelled() {
                    return;
                }
                ctx.progress(to.display());
                if fs::symlink_metadata(&from).is_ok() && !same_path(&from, &to) {
                    ctx.fail(&from, tr("un élément porte déjà ce nom : non replacé"));
                    continue;
                }
                if let Some(parent) = from.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                // En cas de doute, on ne remplace rien.
                ctx.conflict = Conflict::Skip;
                transfer(&to, &from, true, ctx);
            }
            // Dossiers ajoutés par le déplacement : retirés seulement s'ils sont vides.
            for dir in created.iter().rev() {
                remove_empty(dir);
            }
        }
        Undo::Created(items) => {
            for p in items {
                if ctx.cancelled() {
                    return;
                }
                if fs::symlink_metadata(&p).is_ok() {
                    ctx.progress(p.display());
                    delete(&p, false, ctx);
                }
            }
        }
        Undo::Trashed { items, since } => restore(&items, since, ctx),
    }
}

fn remove_empty(dir: &Path) {
    if let Ok(children) = fs::read_dir(dir) {
        for c in children.flatten() {
            if c.file_type().is_ok_and(|t| t.is_dir()) {
                remove_empty(&c.path());
            }
        }
    }
    let _ = fs::remove_dir(dir);
}

fn restore(items: &[PathBuf], since: i64, ctx: &mut Ctx) {
    let all = match trash::os_limited::list() {
        Ok(all) => all,
        Err(e) => {
            ctx.errors.push(e.to_string());
            return;
        }
    };
    let same = |a: &Path, b: &Path| a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase();
    let mut picked = Vec::new();
    for wanted in items {
        let found = all
            .iter()
            .filter(|t| t.time_deleted >= since && same(&t.original_path(), wanted))
            .max_by_key(|t| t.time_deleted);
        match found {
            Some(_) if fs::symlink_metadata(wanted).is_ok() => ctx.fail(wanted, tr("un élément porte déjà ce nom")),
            Some(t) => picked.push(t.clone()),
            None => ctx.fail(wanted, tr("introuvable dans la corbeille")),
        }
    }
    let n = picked.len();
    if n > 0 {
        match trash::os_limited::restore_all(picked) {
            Ok(()) => ctx.count = n,
            Err(e) => ctx.errors.push(e.to_string()),
        }
    }
}

fn delete(p: &Path, permanent: bool, ctx: &mut Ctx) {
    let result = if permanent {
        match Entry::stat(p) {
            Some(e) if e.is_dir && e.is_link => fs::remove_dir(p).map_err(|e| e.to_string()),
            Some(e) if e.is_dir => {
                let meter = ctx.meter.clone();
                match crate::fast::remove_folder(p, &|| meter.go_on()) {
                    Ok(true) => Ok(()),
                    Ok(false) => return, // arrêt demandé
                    Err(e) => Err(e),
                }
            }
            _ => fs::remove_file(p).map_err(|e| e.to_string()),
        }
    } else {
        crate::recycle::delete(&[p.to_path_buf()])
    };
    match result {
        Ok(()) => ctx.count += 1,
        Err(e) => ctx.fail(p, e),
    }
}

/// « nom (1).ext », premier numéro libre.
pub fn free_name(target: &Path) -> PathBuf {
    let parent = target.parent().map(Path::to_path_buf).unwrap_or_default();
    let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let (stem, ext) = if target.is_dir() { (name.as_str(), "") } else { crate::rules::split_ext(&name) };
    (1..)
        .map(|i| parent.join(format!("{stem} ({i}){ext}")))
        .find(|p| fs::symlink_metadata(p).is_err())
        .unwrap_or_else(|| target.to_path_buf())
}

fn same_path(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

/// La cible est-elle à l'intérieur du dossier source ?
pub fn is_inside(target: &Path, source: &Path) -> bool {
    let Ok(source) = source.canonicalize() else { return false };
    let mut p = Some(target);
    while let Some(x) = p {
        if let Ok(c) = x.canonicalize() {
            return c.starts_with(&source);
        }
        p = x.parent();
    }
    false
}

fn newer(a: Option<SystemTime>, b: Option<SystemTime>) -> bool {
    matches!((a, b), (Some(a), Some(b)) if a > b)
}

fn ask(ctx: &mut Ctx, source: &Entry, target: &Entry) -> Conflict {
    if ctx.conflict != Conflict::Ask {
        return ctx.conflict;
    }
    let _ = ctx.tx.send(Event::Conflict { source: source.clone(), target: target.clone() });
    ctx.meter.wake(true);
    match ctx.answers.recv() {
        Ok((choice, all)) => {
            if all {
                ctx.conflict = choice;
            }
            choice
        }
        Err(_) => {
            ctx.meter.cancel.store(true, Ordering::Relaxed);
            Conflict::Skip
        }
    }
}

fn transfer(from: &Path, to: &Path, moving: bool, ctx: &mut Ctx) {
    if ctx.cancelled() {
        return;
    }
    let Some(source) = Entry::stat(from) else {
        ctx.fail(from, tr("introuvable"));
        return;
    };
    ctx.progress(from.display());
    if source.is_link {
        ctx.fail(from, tr("les liens et jonctions sont ignorés"));
        return;
    }
    let mut to = to.to_path_buf();
    if let Some(target) = Entry::stat(&to) {
        if same_path(from, &to) {
            if moving {
                // Changement de casse seulement.
                if from.file_name() != to.file_name() {
                    match fs::rename(from, &to) {
                        Ok(()) => {
                            ctx.count += 1;
                            ctx.moved.push((from.to_path_buf(), to.clone()));
                        }
                        Err(e) => ctx.fail(from, e),
                    }
                }
                return;
            }
            to = free_name(&to);
        } else if source.is_dir && target.is_dir && !target.is_link {
            // Les dossiers de même nom sont fusionnés.
        } else if source.is_dir != target.is_dir || target.is_link {
            to = free_name(&to);
        } else {
            match ask(ctx, &source, &target) {
                Conflict::Skip | Conflict::Ask => return,
                Conflict::Replace => {}
                Conflict::KeepNewer => {
                    if !newer(source.modified, target.modified) {
                        return;
                    }
                }
                Conflict::Rename => to = free_name(&to),
                Conflict::RenameOld => {
                    let aside = free_name(&to);
                    if let Err(e) = fs::rename(&to, &aside) {
                        ctx.fail(&to, e);
                        return;
                    }
                }
            }
        }
    }
    if source.is_dir {
        if is_inside(&to, from) {
            ctx.fail(from, tr("impossible de copier un dossier dans lui-même"));
            return;
        }
        let new = fs::symlink_metadata(&to).is_err();
        if moving && new && fs::rename(from, &to).is_ok() {
            ctx.count += 1;
            ctx.moved.push((from.to_path_buf(), to));
            return;
        }
        // Copie vers un dossier neuf : aucun conflit possible, les petits fichiers vont par 4.
        if !moving && new {
            copy_new_folder(from, &to, ctx);
            return;
        }
        if let Err(e) = fs::create_dir_all(&to) {
            ctx.fail(&to, e);
            return;
        }
        if new {
            ctx.made(&to);
        }
        match crate::fs::read_dir(from) {
            Ok(children) => {
                for child in children {
                    transfer(&child.path, &to.join(&child.name), moving, ctx);
                }
            }
            Err(e) => ctx.fail(from, e),
        }
        // Ne réussit que si tout a été déplacé.
        if moving && fs::remove_dir(from).is_ok() {
            ctx.emptied.push(from.to_path_buf());
        }
        ctx.count += 1;
    } else {
        let new = fs::symlink_metadata(&to).is_err();
        match copy_file(from, &to, moving, &ctx.meter) {
            Ok(()) => {
                ctx.count += 1;
                if moving {
                    ctx.moved.push((from.to_path_buf(), to));
                } else if new {
                    ctx.made(&to);
                }
            }
            // Interruption demandée : ce n'est pas une erreur.
            Err(_) if ctx.meter.cancel.load(Ordering::Relaxed) => {}
            Err(e) => ctx.fail(from, e),
        }
    }
}

/// Au-dessus de cette taille, les fichiers sont copiés un par un : en même temps, ils se
/// gêneraient.
const SMALL_FILE: u64 = 4 * 1024 * 1024;

/// Copie un dossier vers un emplacement qui n'existe pas encore.
fn copy_new_folder(from: &Path, to: &Path, ctx: &mut Ctx) {
    let tree = crate::fast::walk(from);
    let target = |p: &Path| p.strip_prefix(from).map(|rest| if rest.as_os_str().is_empty() { to.to_path_buf() } else { to.join(rest) });
    for folder in &tree.folders {
        let Ok(dest) = target(folder) else { continue };
        if let Err(e) = fs::create_dir_all(&dest) {
            ctx.fail(&dest, e);
            if folder == from {
                return;
            }
        } else {
            ctx.count += 1;
        }
    }
    ctx.made(to);
    for link in &tree.links {
        ctx.fail(link, tr("les liens et jonctions sont ignorés"));
    }
    for (folder, reason) in &tree.unreadable {
        ctx.fail(folder, reason);
    }
    let mut small = Vec::new();
    let mut big = Vec::new();
    for (file, size) in &tree.files {
        let Ok(dest) = target(file) else { continue };
        let list = if *size < SMALL_FILE { &mut small } else { &mut big };
        list.push((file.clone(), dest));
    }
    let meter = ctx.meter.clone();
    let copy = |(source, dest): &(PathBuf, PathBuf)| -> Option<io::Result<()>> {
        if !meter.go_on() {
            return None;
        }
        if let Ok(mut state) = meter.progress.lock() {
            state.current = source.display().to_string();
        }
        Some(copy_file(source, dest, false, &meter))
    };
    for (list, at_once) in [(&small, 4), (&big, 1)] {
        for (i, result) in crate::fast::parallel(list, at_once, copy) {
            match result {
                Some(Ok(())) => ctx.count += 1,
                Some(Err(e)) if !ctx.meter.cancel.load(Ordering::Relaxed) => ctx.fail(&list[i].0, e),
                _ => {}
            }
        }
    }
}

/// Copie par Windows (attributs conservés), avec progression, pause et arrêt.
#[cfg(windows)]
fn copy_data(from: &Path, to: &Path, meter: &Meter) -> io::Result<()> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::Storage::FileSystem::{CopyFileExW, LPPROGRESS_ROUTINE_CALLBACK_REASON};

    struct State<'a> {
        meter: &'a Meter,
        seen: u64,
    }

    unsafe extern "system" fn step(
        _total: i64,
        done: i64,
        _stream_size: i64,
        _stream_done: i64,
        _stream: u32,
        _reason: LPPROGRESS_ROUTINE_CALLBACK_REASON,
        _source: HANDLE,
        _target: HANDLE,
        data: *const c_void,
    ) -> u32 {
        // SAFETY: `data` désigne l'état vivant pendant tout l'appel de CopyFileExW,
        // qui appelle cette fonction sur le même fil.
        let state = unsafe { &mut *(data as *mut State) };
        let done = done.max(0) as u64;
        state.meter.add(done.saturating_sub(state.seen));
        state.seen = done;
        if state.meter.go_on() {
            0 // continuer
        } else {
            1 // annuler
        }
    }

    // Les chemins longs ont besoin du préfixe « \\?\ ».
    let wide = |p: &Path| -> Vec<u16> {
        let text = p.as_os_str().to_string_lossy();
        let long = text.len() >= 248 && p.is_absolute() && !text.starts_with(r"\\");
        let mut out: Vec<u16> = if long { r"\\?\".encode_utf16().collect() } else { Vec::new() };
        out.extend(p.as_os_str().encode_wide());
        out.push(0);
        out
    };
    let (source, target) = (wide(from), wide(to));
    let mut state = State { meter, seen: 0 };
    let data = std::ptr::addr_of_mut!(state) as *const c_void;
    // SAFETY: chaînes terminées par zéro ; l'état survit à l'appel.
    let ok = unsafe { CopyFileExW(source.as_ptr(), target.as_ptr(), Some(step), data, std::ptr::null_mut(), 0) };
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn copy_data(from: &Path, to: &Path, meter: &Meter) -> io::Result<()> {
    let n = fs::copy(from, to)?;
    meter.add(n);
    Ok(())
}

/// La cible existante n'est remplacée qu'une fois la copie complète.
fn copy_file(from: &Path, to: &Path, moving: bool, meter: &Meter) -> io::Result<()> {
    if moving && fs::rename(from, to).is_ok() {
        return Ok(());
    }
    let mut tmp = to.as_os_str().to_owned();
    tmp.push(".openpane-tmp");
    let tmp = PathBuf::from(tmp);
    let modified = fs::metadata(from).and_then(|m| m.modified()).ok();
    if let Err(e) = copy_data(from, &tmp, meter) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    if let Some(m) = modified {
        if let Ok(f) = File::options().write(true).open(&tmp) {
            let _ = f.set_modified(m);
        }
    }
    if let Err(e) = fs::rename(&tmp, to) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    if moving {
        fs::remove_file(from)?;
    }
    Ok(())
}

/// Lit un fichier en comptant l'avancement ; s'arrête si on interrompt.
struct Counted<'a> {
    file: File,
    meter: &'a Meter,
}

impl io::Read for Counted<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if !self.meter.go_on() {
            return Err(io::Error::new(io::ErrorKind::Interrupted, tr("annulé")));
        }
        let n = io::Read::read(&mut self.file, buffer)?;
        self.meter.add(n as u64);
        Ok(n)
    }
}

/// Comme `zip_items`, au format 7z.
fn seven_items(items: &[PathBuf], archive: &Path, ctx: &mut Ctx) -> Result<bool, String> {
    use sevenz_rust2::{ArchiveEntry, ArchiveWriter};
    // Ne jamais écraser (ni effacer ensuite) une archive existante.
    let file = match File::options().write(true).create_new(true).open(archive) {
        Ok(f) => f,
        Err(e) => {
            ctx.fail(archive, e);
            return Ok(false);
        }
    };
    let mut writer = ArchiveWriter::new(file).map_err(|e| e.to_string())?;
    let meter = ctx.meter.clone();
    for item in items {
        let base = item.parent().unwrap_or(item);
        let Some(first) = Entry::stat(item) else { continue };
        let mut all = vec![first.clone()];
        if first.is_dir && !first.is_link {
            crate::fs::walk(item, true, &mut |e| {
                all.push(e.clone());
                !ctx.cancelled()
            });
        }
        for e in all {
            if ctx.cancelled() {
                return Err(tr("annulé").into());
            }
            if e.is_link || same_path(&e.path, archive) {
                continue;
            }
            let rel = e.path.strip_prefix(base).unwrap_or(&e.path).to_string_lossy().replace('\\', "/");
            ctx.progress(e.path.display());
            if e.is_dir {
                writer.push_archive_entry(ArchiveEntry::new_directory(&rel), None::<File>).map_err(|x| x.to_string())?;
            } else {
                let input = match File::open(&e.path) {
                    Ok(f) => Counted { file: f, meter: &meter },
                    Err(x) => {
                        ctx.fail(&e.path, x);
                        continue;
                    }
                };
                writer.push_archive_entry(ArchiveEntry::from_path(&e.path, rel), Some(input)).map_err(|x| x.to_string())?;
                ctx.count += 1;
            }
        }
    }
    writer.finish().map_err(|x| x.to_string())?;
    Ok(true)
}

/// Vrai si l'archive a été créée.
fn zip_items(items: &[PathBuf], archive: &Path, ctx: &mut Ctx) -> Result<bool, String> {
    let file = File::options().write(true).create_new(true).open(archive);
    // Ne jamais écraser (ni effacer ensuite) une archive existante.
    let file = match file {
        Ok(f) => f,
        Err(e) => {
            ctx.fail(archive, e);
            return Ok(false);
        }
    };
    let mut zip = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .large_file(true);
    for item in items {
        let base = item.parent().unwrap_or(item);
        let Some(first) = Entry::stat(item) else { continue };
        let mut all = vec![first.clone()];
        if first.is_dir && !first.is_link {
            crate::fs::walk(item, true, &mut |e| {
                all.push(e.clone());
                !ctx.cancelled()
            });
        }
        for e in all {
            if ctx.cancelled() {
                return Err(tr("annulé").into());
            }
            if e.is_link || same_path(&e.path, archive) {
                continue;
            }
            let rel = e.path.strip_prefix(base).unwrap_or(&e.path).to_string_lossy().replace('\\', "/");
            ctx.progress(e.path.display());
            if e.is_dir {
                zip.add_directory(rel, options).map_err(|x| x.to_string())?;
            } else {
                let mut input = match File::open(&e.path) {
                    Ok(f) => f,
                    Err(x) => {
                        ctx.fail(&e.path, x);
                        continue;
                    }
                };
                zip.start_file(rel, options).map_err(|x| x.to_string())?;
                io::copy(&mut input, &mut zip).map_err(|x| x.to_string())?;
                ctx.meter.add(e.size);
                ctx.count += 1;
            }
        }
    }
    zip.finish().map_err(|x| x.to_string())?.flush().map_err(|x| x.to_string())?;
    Ok(true)
}

pub fn read_head(path: &Path, limit: usize) -> io::Result<Vec<u8>> {
    let mut buf = Vec::new();
    File::open(path)?.take(limit as u64).read_to_end(&mut buf)?;
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finish(job: Job) -> (Vec<String>, Option<Undo>) {
        let r = start(job, Box::new(|| {}));
        for e in r.events.iter() {
            if let Event::Done { errors, undo, .. } = e {
                return (errors, undo);
            }
        }
        panic!("pas de fin");
    }

    fn run_job(job: Job) -> Vec<String> {
        finish(job).0
    }

    /// Passe par la vraie corbeille avec un fichier temporaire : `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn undo_recycle_bin() {
        let file = std::env::temp_dir().join(format!("openpane-corbeille-{}.txt", std::process::id()));
        fs::write(&file, "retour").unwrap();
        let (errors, undo) = finish(Job::Delete { items: vec![file.clone()], permanent: false });
        assert!(errors.is_empty() && !file.exists());
        assert!(run_job(Job::Undo(undo.unwrap())).is_empty());
        assert_eq!(fs::read_to_string(&file).unwrap(), "retour");
        fs::remove_file(file).unwrap();
    }

    /// Le contenu est bien écrasé avant la suppression, puis tout disparaît.
    #[test]
    fn shredding_overwrites_then_deletes() {
        let root = std::env::temp_dir().join(format!("openpane-shred-{}", std::process::id()));
        fs::create_dir_all(root.join("dossier")).unwrap();
        let secret = vec![0xA5u8; 3 * 1024 * 1024 + 17];
        let file = root.join("secret.bin");
        fs::write(&file, &secret).unwrap();
        fs::write(root.join("dossier").join("autre.txt"), "à effacer").unwrap();
        // Étape par étape, avant la suppression.
        let (_, ctx) = {
            let r = start(Job::Shred { items: Vec::new(), passes: 1 }, Box::new(|| {}));
            drop(r);
            let meter = Meter {
                progress: Arc::default(),
                paused: Arc::new(AtomicBool::new(false)),
                cancel: Arc::new(AtomicBool::new(false)),
                repaint: Arc::new(|| {}),
                last: Arc::new(Mutex::new(Instant::now())),
            };
            let (tx, _rx) = channel();
            let (_answers, answer_rx) = channel();
            (
                (),
                Ctx {
                    tx,
                    answers: answer_rx,
                    meter,
                    conflict: Conflict::Ask,
                    errors: Vec::new(),
                    count: 0,
                    moved: Vec::new(),
                    emptied: Vec::new(),
                    created: Vec::new(),
                    open: None,
                },
            )
        };
        assert!(overwrite_file(&file, 3, &ctx).unwrap());
        let after = fs::read(&file).unwrap();
        assert_eq!(after.len(), secret.len());
        assert!(after.iter().all(|b| *b == 0), "dernière passe : des zéros");
        assert!(ctx.meter.progress.lock().unwrap().done >= 3 * secret.len() as u64);
        // Une seule passe : des données au hasard, différentes de l'original.
        fs::write(&file, &secret).unwrap();
        assert!(overwrite_file(&file, 1, &ctx).unwrap());
        let random = fs::read(&file).unwrap();
        assert_ne!(random, secret);
        assert!(random.iter().filter(|b| **b == 0xA5).count() < random.len() / 100);
        // Puis la vraie suppression, dossier compris.
        let errors = run_job(Job::Shred { items: vec![file.clone(), root.join("dossier")], passes: 3 });
        assert!(errors.is_empty(), "{errors:?}");
        assert!(!file.exists() && !root.join("dossier").exists());
        assert_eq!(fs::read_dir(&root).unwrap().count(), 0, "aucun nom brouillé ne reste");
        fs::remove_dir_all(root).unwrap();
    }

    /// Les déplacements, copies et renommages doivent pouvoir être annulés.
    #[test]
    fn undo_move_and_rename() {
        let root = std::env::temp_dir().join(format!("openpane-undo-{}", std::process::id()));
        let (a, b) = (root.join("a"), root.join("b"));
        fs::create_dir_all(a.join("sub")).unwrap();
        fs::create_dir_all(b.join("sub")).unwrap();
        fs::write(a.join("sub").join("f.txt"), "un").unwrap();
        fs::write(a.join("g.txt"), "deux").unwrap();
        fs::write(b.join("sub").join("reste.txt"), "avant").unwrap();
        // Fusion : « sub » existe déjà dans la destination.
        let items =
            vec![Pair { from: a.join("sub"), to: b.join("sub") }, Pair { from: a.join("g.txt"), to: b.join("g.txt") }];
        let (errors, undo) = finish(Job::Transfer { items, moving: true, conflict: Conflict::Ask });
        assert!(errors.is_empty() && !a.join("sub").exists() && b.join("sub").join("f.txt").exists());
        assert!(run_job(Job::Undo(undo.unwrap())).is_empty());
        assert_eq!(fs::read_to_string(a.join("sub").join("f.txt")).unwrap(), "un");
        assert_eq!(fs::read_to_string(a.join("g.txt")).unwrap(), "deux");
        assert!(b.join("sub").join("reste.txt").exists());
        assert!(!b.join("sub").join("f.txt").exists() && !b.join("g.txt").exists());
        // L'annulation d'une copie ne vise que les éléments nouveaux.
        let items = vec![Pair { from: a.clone(), to: root.join("c") }];
        let (_, undo) = finish(Job::Transfer { items, moving: false, conflict: Conflict::Ask });
        assert!(matches!(undo, Some(Undo::Created(c)) if c == vec![root.join("c")]));
        fs::rename(a.join("g.txt"), a.join("h.txt")).unwrap();
        assert!(run_job(Job::Undo(Undo::Rename(vec![(a.join("g.txt"), a.join("h.txt"))]))).is_empty());
        assert!(a.join("g.txt").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn copy_move_zip() {
        let root = std::env::temp_dir().join(format!("openpane-test-{}", std::process::id()));
        let a = root.join("a");
        fs::create_dir_all(a.join("sub")).unwrap();
        fs::write(a.join("sub/f.txt"), "bonjour").unwrap();
        let b = root.join("b");
        let copy = Job::Transfer { items: vec![Pair { from: a.clone(), to: b.clone() }], moving: false, conflict: Conflict::Ask };
        assert!(run_job(copy).is_empty());
        assert_eq!(fs::read_to_string(b.join("sub/f.txt")).unwrap(), "bonjour");
        // Renommer au conflit : les deux fichiers restent.
        let again = Job::Transfer { items: vec![Pair { from: a.clone(), to: b.clone() }], moving: false, conflict: Conflict::Rename };
        assert!(run_job(again).is_empty());
        assert!(b.join("sub/f (1).txt").exists());
        // Un dossier ne peut pas être copié dans lui-même.
        let inside = Job::Transfer { items: vec![Pair { from: a.clone(), to: a.join("x") }], moving: false, conflict: Conflict::Ask };
        assert!(!run_job(inside).is_empty());
        let archive = root.join("a.zip");
        assert!(run_job(Job::Zip { items: vec![a.clone()], archive: archive.clone() }).is_empty());
        let out = root.join("out");
        assert!(run_job(Job::Extract { archive, members: Vec::new(), dest: out.clone(), open: false }).is_empty());
        assert!(out.join("a/sub/f.txt").exists());
        let moved = root.join("c");
        let mv = Job::Transfer { items: vec![Pair { from: a.clone(), to: moved.clone() }], moving: true, conflict: Conflict::Ask };
        assert!(run_job(mv).is_empty());
        assert!(!a.exists() && moved.join("sub/f.txt").exists());
        fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
mod seven_tests {
    use super::*;

    /// Une archive 7z créée par l'application se relit, avec son contenu.
    #[test]
    fn creates_a_7z_archive() {
        let root = crate::archive::temp_dir("sept").unwrap();
        let folder = root.join("dossier");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("été.txt"), "bonjour ".repeat(500)).unwrap();
        let archive = root.join("essai.7z");
        let running = start(Job::Zip { items: vec![folder], archive: archive.clone() }, Box::new(|| {}));
        loop {
            match running.events.recv_timeout(std::time::Duration::from_secs(30)).expect("fin de l'archivage") {
                Event::Done { errors, .. } => {
                    assert!(errors.is_empty(), "{errors:?}");
                    break;
                }
                _ => panic!("question inattendue"),
            }
        }
        let names: Vec<String> = crate::archive::list(&archive).unwrap().into_iter().map(|i| i.name).collect();
        assert!(names.iter().any(|n| n == "dossier/été.txt"), "{names:?}");
        assert!(std::fs::metadata(&archive).unwrap().len() < 1000, "compressée");
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
mod ftp_move_tests {
    use super::*;

    /// Déplacer depuis un serveur : les fichiers arrivent et disparaissent du serveur.
    #[test]
    fn moving_from_a_server() {
        let root = crate::archive::temp_dir("ftp-deplacer").unwrap();
        let remote = root.join("serveur");
        std::fs::create_dir_all(remote.join("photos")).unwrap();
        std::fs::write(remote.join("photos/a.txt"), "a").unwrap();
        std::fs::write(remote.join("b.txt"), "b").unwrap();
        let port = crate::ftp::tests::server(remote.clone());
        let site = format!("ftp://deplacer@127.0.0.1:{port}");
        crate::ftp::remember(&site, "deplacer", "secret");
        let dest = root.join("recu");
        std::fs::create_dir(&dest).unwrap();
        let items = vec![("/photos".to_string(), true), ("/b.txt".to_string(), false)];
        let running = start(Job::FtpMove { site: site.clone(), items, dest: dest.clone() }, Box::new(|| {}));
        match running.events.recv_timeout(std::time::Duration::from_secs(30)).expect("fin du déplacement") {
            Event::Done { errors, .. } => assert!(errors.is_empty(), "{errors:?}"),
            _ => panic!("question inattendue"),
        }
        assert_eq!(std::fs::read_to_string(dest.join("photos/a.txt")).unwrap(), "a");
        assert_eq!(std::fs::read_to_string(dest.join("b.txt")).unwrap(), "b");
        assert!(!remote.join("photos").exists() && !remote.join("b.txt").exists());
        crate::ftp::forget(&site);
        std::fs::remove_dir_all(root).unwrap();
    }
}
