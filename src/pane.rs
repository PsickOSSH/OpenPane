//! Un panneau : onglets, historique, liste de fichiers et sélection.

use crate::i18n::tr;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::time::SystemTime;

use crate::fs::{self, Entry};
use crate::rules::{compare_names, Matcher};
use crate::vfs;

pub const MAX_FLAT: usize = 20_000;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Column {
    Name,
    Size,
    Type,
    Modified,
    Created,
    Accessed,
    Extension,
    Attributes,
    Label,
    Note,
    Dimensions,
    Duration,
    Md5,
    Sha1,
    Sha256,
    Crc32,
}

impl Column {
    /// Colonnes que l'on peut afficher : (colonne, identifiant enregistré, titre).
    pub const ALL: [(Column, &'static str, &'static str); 16] = [
        (Column::Name, "name", "Nom"),
        (Column::Size, "size", "Taille"),
        (Column::Type, "type", "Type"),
        (Column::Modified, "modified", "Modifié"),
        (Column::Created, "created", "Créé"),
        (Column::Accessed, "accessed", "Dernier accès"),
        (Column::Extension, "extension", "Extension"),
        (Column::Attributes, "attributes", "Attributs"),
        (Column::Label, "label", "Étiquette"),
        (Column::Note, "note", "Note"),
        (Column::Dimensions, "dimensions", "Dimensions"),
        (Column::Duration, "duration", "Durée"),
        (Column::Md5, "md5", "MD5"),
        (Column::Sha1, "sha1", "SHA-1"),
        (Column::Sha256, "sha256", "SHA-256"),
        (Column::Crc32, "crc32", "CRC32"),
    ];

    pub fn title(self) -> &'static str {
        Column::ALL.iter().find(|c| c.0 == self).map(|c| crate::i18n::tr(c.2)).unwrap_or("")
    }

    pub fn id(self) -> &'static str {
        Column::ALL.iter().find(|c| c.0 == self).map(|c| c.1).unwrap_or("")
    }

    pub fn from_id(id: &str) -> Option<Column> {
        Column::ALL.iter().find(|c| c.1 == id).map(|c| c.0)
    }

    /// Les valeurs de ces colonnes viennent de Windows, élément par élément : pas de tri.
    pub fn sortable(self) -> bool {
        !matches!(self, Column::Dimensions | Column::Duration | Column::Md5 | Column::Sha1 | Column::Sha256 | Column::Crc32)
    }

    pub fn default_width(self) -> f32 {
        match self {
            Column::Name => 255.0,
            Column::Size => 63.0,
            Column::Type => 99.0,
            Column::Modified | Column::Created | Column::Accessed => 111.0,
            Column::Extension | Column::Attributes | Column::Duration => 70.0,
            Column::Label | Column::Dimensions => 90.0,
            Column::Note => 180.0,
            Column::Md5 => 250.0,
            Column::Sha1 => 300.0,
            Column::Sha256 => 470.0,
            Column::Crc32 => 80.0,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum FolderOrder {
    First,
    Mixed,
    Last,
}

#[derive(Clone, Copy, PartialEq)]
pub enum ViewMode {
    Details,
    List,
    Thumbs,
}

#[derive(Clone, Copy)]
pub struct ViewOptions {
    pub show_hidden: bool,
    pub numeric: bool,
    pub order: FolderOrder,
}

impl Default for ViewOptions {
    fn default() -> Self {
        ViewOptions { show_hidden: false, numeric: true, order: FolderOrder::First }
    }
}

pub struct Row {
    pub entry: Entry,
    pub depth: usize,
}

#[derive(Default)]
pub struct Status {
    pub dirs: usize,
    pub files: usize,
    pub sel_dirs: usize,
    pub sel_files: usize,
    pub hidden: usize,
    /// Les éléments cachés sont-ils affichés ?
    pub show_hidden: bool,
    pub bytes: u64,
    pub sel_bytes: u64,
    /// Extensions des fichiers sélectionnés avec leur nombre, les plus nombreuses d'abord.
    pub exts: Vec<(String, usize)>,
}

pub struct Tab {
    pub path: PathBuf,
    back: Vec<PathBuf>,
    forward: Vec<PathBuf>,
    entries: Vec<Entry>,
    expanded: HashMap<PathBuf, Vec<Entry>>,
    pub rows: Vec<Row>,
    pub selected: HashSet<PathBuf>,
    pub focus: Option<PathBuf>,
    anchor: Option<PathBuf>,
    pub error: Option<String>,
    pub sort: Column,
    pub reverse: bool,
    pub view: ViewMode,
    /// Dossier et affichage vus à la dernière image (pour l'affichage retenu par dossier).
    pub seen: Option<(PathBuf, ViewMode)>,
    /// Affichage à reprendre en quittant les dossiers qui ont le leur.
    pub usual_view: Option<ViewMode>,
    /// Pareil pour le tri et le regroupement.
    pub seen_sort: Option<(PathBuf, crate::folderviews::Sorting)>,
    pub usual_sort: Option<crate::folderviews::Sorting>,
    pub flat: bool,
    pub filter: String,
    pub folder_sizes: HashMap<PathBuf, u64>,
    /// « Grouper par » (vue Détails).
    pub group: Option<crate::grouping::GroupBy>,
    stamp: Option<SystemTime>,
    pub scroll_to_focus: bool,
    pub dirty: bool,
    /// Dossier d'origine des éléments, quand le panneau montre la corbeille.
    pub origins: HashMap<PathBuf, PathBuf>,
    /// Liste d'un serveur FTP en cours de réception.
    pending: Option<Receiver<Result<Vec<Entry>, String>>>,
    /// Rubrique dont le contenu n'est pas encore arrivé.
    waiting: bool,
}

/// Ligne d'une liste de lieux (disque, ordinateur, favori…).
fn listed(name: String, path: PathBuf, is_dir: bool) -> Entry {
    Entry { name, path, is_dir, is_link: false, size: 0, modified: None, created: None, accessed: None, attrs: 0, hidden: false, system: false }
}

impl Tab {
    pub fn new(path: PathBuf) -> Tab {
        let mut t = Tab {
            path,
            back: Vec::new(),
            forward: Vec::new(),
            entries: Vec::new(),
            expanded: HashMap::new(),
            rows: Vec::new(),
            selected: HashSet::new(),
            focus: None,
            anchor: None,
            error: None,
            sort: Column::Name,
            reverse: false,
            view: ViewMode::Details,
            seen: None,
            usual_view: None,
            seen_sort: None,
            usual_sort: None,
            flat: false,
            filter: String::new(),
            folder_sizes: HashMap::new(),
            group: None,
            stamp: None,
            scroll_to_focus: false,
            dirty: true,
            origins: HashMap::new(),
            pending: None,
            waiting: false,
        };
        t.reload();
        t
    }

    pub fn title(&self) -> String {
        if self.in_trash() {
            return tr("Corbeille").into();
        }
        if vfs::is_computer(&self.path) {
            return tr("Ce PC").into();
        }
        if vfs::is_view(&self.path) {
            return vfs::view_title(&self.path);
        }
        if let Some(name) = vfs::collection_name(&self.path).filter(|_| vfs::is_collection(&self.path)) {
            return name;
        }
        if vfs::is_ftp_root(&self.path) {
            return vfs::display(&self.path).trim_end_matches('/').to_string();
        }
        match self.path.file_name() {
            Some(n) => n.to_string_lossy().into_owned(),
            None => self.path.display().to_string().trim_end_matches('\\').to_string(),
        }
    }

    pub fn reload(&mut self) {
        self.error = None;
        self.entries.clear();
        self.origins.clear();
        self.pending = None;
        self.waiting = false;
        if let Some((site, remote)) = vfs::ftp_split(&self.path) {
            // Le réseau peut être lent : la liste est demandée en arrière-plan.
            self.flat = false;
            let (send, receive) = std::sync::mpsc::channel();
            let base = self.path.clone();
            std::thread::spawn(move || {
                let list = crate::ftp::Session::open(&site).and_then(|mut s| s.list(&remote, &base));
                let _ = send.send(list);
            });
            self.pending = Some(receive);
        } else if vfs::is_view(&self.path) {
            // Rempli par l'application (voir `set_listing`).
            self.flat = false;
            self.waiting = true;
        } else if vfs::is_host(&self.path) {
            // Les partages d'un ordinateur du réseau.
            self.flat = false;
            let (send, receive) = std::sync::mpsc::channel();
            let host = self.path.display().to_string();
            std::thread::spawn(move || {
                let shares = crate::places::shares_of(host);
                let answer = if shares.is_empty() {
                    Err(tr("Aucun partage visible (identifiants requis ?)").to_string())
                } else {
                    Ok(shares.into_iter().map(|(name, path)| listed(name, path, true)).collect())
                };
                let _ = send.send(answer);
            });
            self.pending = Some(receive);
        } else if vfs::is_computer(&self.path) {
            // Les disques et les appareils ; chercher les appareils peut prendre un instant.
            self.flat = false;
            let (send, receive) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let places = fs::drives().into_iter().map(|d| (d.label, d.path)).chain(crate::phone::devices());
                let list = places.map(|(name, path)| listed(name, path, true)).collect();
                let _ = send.send(Ok(list));
            });
            self.pending = Some(receive);
        } else if crate::phone::is_phone(&self.path) {
            // Un téléphone répond lentement : la liste est demandée en arrière-plan.
            self.flat = false;
            let (send, receive) = std::sync::mpsc::channel();
            let folder = self.path.clone();
            std::thread::spawn(move || {
                let _ = send.send(crate::phone::list(&folder));
            });
            self.pending = Some(receive);
        } else if let Some(name) = vfs::collection_name(&self.path).filter(|_| vfs::is_collection(&self.path)) {
            // Une collection : des éléments de dossiers différents, dont on montre l'origine.
            self.flat = false;
            let list = crate::store::collections().get(&name).cloned();
            match list {
                Some(lines) => {
                    for line in lines {
                        let path = PathBuf::from(&line);
                        if let Some(entry) = Entry::stat(&path) {
                            if let Some(parent) = path.parent() {
                                self.origins.insert(path.clone(), parent.to_path_buf());
                            }
                            self.entries.push(entry);
                        }
                    }
                }
                None => self.error = Some(tr("Cette collection n'existe plus").into()),
            }
        } else if let Some((archive, inner)) = vfs::in_archive(&self.path) {
            self.flat = false;
            match crate::archive::list(&archive) {
                Ok(items) => self.entries = crate::archive::children(&items, &inner, &self.path),
                Err(e) => self.error = Some(e),
            }
        } else if self.in_trash() {
            self.flat = false;
            match crate::bin_view::read() {
                Ok((entries, origins)) => {
                    self.entries = entries;
                    self.origins = origins;
                }
                Err(e) => self.error = Some(e),
            }
        } else if self.flat {
            let list = &mut self.entries;
            fs::walk(&self.path, true, &mut |e| {
                if !e.is_dir {
                    list.push(e.clone());
                }
                list.len() < MAX_FLAT
            });
        } else {
            match fs::read_dir(&self.path) {
                Ok(list) => self.entries = list,
                Err(e) => self.error = Some(e),
            }
        }
        self.expanded.retain(|dir, list| match fs::read_dir(dir) {
            Ok(l) => {
                *list = l;
                true
            }
            Err(_) => false,
        });
        self.stamp = std::fs::metadata(&self.path).and_then(|m| m.modified()).ok();
        if vfs::is_ftp(&self.path)
            || vfs::is_listing(&self.path)
            || crate::phone::is_phone(&self.path)
            || vfs::in_archive(&self.path).is_some()
        {
            if self.pending.is_none() {
                let present: HashSet<&PathBuf> = self.entries.iter().map(|e| &e.path).collect();
                self.selected.retain(|p| present.contains(p));
            }
        } else {
            self.selected.retain(|p| p.exists());
        }
        self.dirty = true;
    }

    pub fn loading(&self) -> bool {
        self.pending.is_some() || self.waiting
    }

    /// Contenu d'une rubrique : (nom, lieu). `None` tant qu'il n'est pas connu.
    pub fn set_listing(&mut self, places: Option<Vec<(String, PathBuf)>>) {
        let Some(places) = places else { return };
        let same = !self.waiting
            && self.entries.len() == places.len()
            && self.entries.iter().zip(&places).all(|(e, (name, path))| e.name == *name && e.path == *path);
        if same {
            return;
        }
        self.waiting = false;
        self.entries = places
            .into_iter()
            .map(|(name, path)| {
                let is_dir = !path.is_file();
                listed(name, path, is_dir)
            })
            .collect();
        self.dirty = true;
    }

    /// Prend la réponse du serveur quand elle est arrivée.
    pub fn poll(&mut self) {
        let Some(receive) = &self.pending else { return };
        let answer = match receive.try_recv() {
            Ok(answer) => answer,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(_) => Err(tr("La connexion a été interrompue").into()),
        };
        self.pending = None;
        match answer {
            Ok(entries) => self.entries = entries,
            Err(e) => self.error = Some(e),
        }
        self.dirty = true;
    }

    /// Archive, serveur FTP ou corbeille : pas un dossier du disque.
    pub fn is_virtual(&self) -> bool {
        vfs::is_virtual(&self.path)
    }

    pub fn in_trash(&self) -> bool {
        fs::is_trash(&self.path)
    }

    /// Recharge si le dossier a changé sur le disque.
    pub fn check_changed(&mut self) {
        let now = std::fs::metadata(&self.path).and_then(|m| m.modified()).ok();
        if now != self.stamp {
            self.reload();
        }
    }

    fn show(&mut self, path: PathBuf) {
        self.path = path;
        self.selected.clear();
        self.expanded.clear();
        self.folder_sizes.clear();
        self.filter.clear();
        self.focus = None;
        self.anchor = None;
        self.flat = false;
        self.scroll_to_focus = false;
        self.reload();
    }

    pub fn navigate(&mut self, path: PathBuf) {
        if path == self.path {
            self.reload();
            return;
        }
        self.back.push(self.path.clone());
        self.forward.clear();
        self.show(path);
    }

    pub fn can_back(&self) -> bool {
        !self.back.is_empty()
    }
    pub fn can_forward(&self) -> bool {
        !self.forward.is_empty()
    }
    pub fn history(&self) -> impl Iterator<Item = &PathBuf> {
        self.back.iter().rev()
    }

    pub fn go_back(&mut self) {
        if let Some(p) = self.back.pop() {
            self.forward.push(self.path.clone());
            self.show(p);
        }
    }

    pub fn go_forward(&mut self) {
        if let Some(p) = self.forward.pop() {
            self.back.push(self.path.clone());
            self.show(p);
        }
    }

    /// Remonte d'un niveau et laisse le dossier quitté sélectionné.
    pub fn go_up(&mut self) {
        if self.in_trash() || vfs::is_listing(&self.path) || vfs::is_ftp_root(&self.path) {
            return;
        }
        let from = self.path.clone();
        if let Some(parent) = from.parent().map(Path::to_path_buf) {
            self.navigate(parent);
            self.focus = Some(from.clone());
            self.selected.insert(from);
            self.scroll_to_focus = true;
        }
    }

    pub fn toggle_expand(&mut self, dir: &Path) {
        // Le dépliage sur place ne concerne que les dossiers du disque.
        if self.is_virtual() {
            return;
        }
        if self.expanded.remove(dir).is_none() {
            if let Ok(list) = fs::read_dir(dir) {
                self.expanded.insert(dir.to_path_buf(), list);
            }
        }
        self.dirty = true;
    }

    pub fn is_expanded(&self, dir: &Path) -> bool {
        self.expanded.contains_key(dir)
    }

    pub fn rebuild(&mut self, opts: ViewOptions) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        let matcher = Matcher::new(&self.filter);
        let mut rows = Vec::new();
        self.push_rows(&self.entries, 0, opts, &matcher, &mut rows);
        self.rows = rows;
        let visible: HashSet<&PathBuf> = self.rows.iter().map(|r| &r.entry.path).collect();
        // Rien d'invisible ne doit rester sélectionné (et donc pouvoir être supprimé).
        self.selected.retain(|p| visible.contains(p));
    }

    fn group_key(&self, by: crate::grouping::GroupBy, e: &Entry, now: chrono::DateTime<chrono::Local>) -> (u8, String) {
        let size = if e.is_dir { self.folder_sizes.get(&e.path).copied() } else { Some(e.size) };
        crate::grouping::group_of(by, e, size, now)
    }

    /// Les lignes avec leurs titres de groupe ; `None` si la liste n'est pas groupée.
    pub fn grouped_lines(&self) -> Option<Vec<crate::grouping::Line>> {
        let by = self.group?;
        let now = chrono::Local::now();
        let titles: Vec<Option<String>> =
            self.rows.iter().map(|r| (r.depth == 0).then(|| self.group_key(by, &r.entry, now).1)).collect();
        Some(crate::grouping::lines(&titles))
    }

    fn push_rows(&self, list: &[Entry], depth: usize, opts: ViewOptions, matcher: &Matcher, out: &mut Vec<Row>) {
        let mut sorted: Vec<&Entry> =
            list.iter().filter(|e| (opts.show_hidden || !e.concealed()) && matcher.matches(&e.name)).collect();
        let now = chrono::Local::now();
        sorted.sort_by(|a, b| {
            // Groupés : d'abord par groupe, puis le tri habituel à l'intérieur.
            if let Some(by) = self.group.filter(|_| depth == 0) {
                let groups = self.group_key(by, a, now).cmp(&self.group_key(by, b, now));
                if groups != std::cmp::Ordering::Equal {
                    return groups;
                }
            }
            if opts.order != FolderOrder::Mixed && a.is_dir != b.is_dir {
                let folders_first = a.is_dir == (opts.order == FolderOrder::First);
                return if folders_first { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater };
            }
            let size = |e: &Entry| self.folder_sizes.get(&e.path).copied().unwrap_or(e.size);
            let by = match self.sort {
                Column::Name | Column::Dimensions | Column::Duration | Column::Md5 | Column::Sha1 | Column::Sha256 | Column::Crc32 => {
                    std::cmp::Ordering::Equal
                }
                Column::Size => size(a).cmp(&size(b)),
                Column::Type => compare_names(&a.type_name(), &b.type_name(), opts.numeric),
                Column::Modified => a.modified.cmp(&b.modified),
                Column::Created => a.created.cmp(&b.created),
                Column::Accessed => a.accessed.cmp(&b.accessed),
                Column::Extension => compare_names(&a.extension(), &b.extension(), opts.numeric),
                Column::Attributes => a.attrs.cmp(&b.attrs),
                Column::Label | Column::Note => {
                    let labels = crate::store::labels();
                    let get = |e: &Entry| labels.get(&e.path).cloned().unwrap_or_default();
                    let (la, lb) = (get(a), get(b));
                    if self.sort == Column::Label {
                        // Les éléments sans étiquette viennent en dernier.
                        la.color.unwrap_or(u8::MAX).cmp(&lb.color.unwrap_or(u8::MAX))
                    } else {
                        compare_names(&la.note, &lb.note, opts.numeric)
                    }
                }
            }
            .then_with(|| compare_names(&a.name, &b.name, opts.numeric));
            if self.reverse {
                by.reverse()
            } else {
                by
            }
        });
        for e in sorted {
            out.push(Row { entry: e.clone(), depth });
            if let Some(children) = self.expanded.get(&e.path) {
                self.push_rows(children, depth + 1, opts, matcher, out);
            }
        }
    }

    pub fn status(&self, opts: ViewOptions) -> Status {
        let mut s = Status::default();
        s.hidden = self.entries.iter().filter(|e| e.concealed()).count();
        s.show_hidden = opts.show_hidden;
        for r in &self.rows {
            let e = &r.entry;
            let size = if e.is_dir { self.folder_sizes.get(&e.path).copied().unwrap_or(0) } else { e.size };
            let sel = self.selected.contains(&e.path);
            if e.is_dir {
                s.dirs += 1;
                s.sel_dirs += sel as usize;
            } else {
                s.files += 1;
                s.sel_files += sel as usize;
                if sel {
                    let ext = e.path.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_else(|| "—".into());
                    match s.exts.iter_mut().find(|(x, _)| *x == ext) {
                        Some((_, n)) => *n += 1,
                        None => s.exts.push((ext, 1)),
                    }
                }
            }
            s.bytes += size;
            if sel {
                s.sel_bytes += size;
            }
        }
        s.exts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        s
    }

    /// Éléments sélectionnés, dans l'ordre d'affichage.
    pub fn selection(&self) -> Vec<Entry> {
        self.rows.iter().filter(|r| self.selected.contains(&r.entry.path)).map(|r| r.entry.clone()).collect()
    }

    /// Comme `selection`, sans les éléments déjà contenus dans un dossier sélectionné.
    pub fn selection_roots(&self) -> Vec<Entry> {
        let all = self.selection();
        all.iter()
            .filter(|e| !all.iter().any(|d| d.is_dir && d.path != e.path && e.path.starts_with(&d.path)))
            .cloned()
            .collect()
    }

    fn index_of(&self, path: Option<&PathBuf>) -> Option<usize> {
        path.and_then(|p| self.rows.iter().position(|r| &r.entry.path == p))
    }

    pub fn focus_index(&self) -> Option<usize> {
        self.index_of(self.focus.as_ref())
    }

    pub fn click(&mut self, index: usize, ctrl: bool, shift: bool) {
        let Some(path) = self.rows.get(index).map(|r| r.entry.path.clone()) else { return };
        if shift {
            let from = self.index_of(self.anchor.as_ref()).unwrap_or(index);
            if !ctrl {
                self.selected.clear();
            }
            for r in &self.rows[from.min(index)..=from.max(index)] {
                self.selected.insert(r.entry.path.clone());
            }
        } else if ctrl {
            if !self.selected.remove(&path) {
                self.selected.insert(path.clone());
            }
            self.anchor = Some(path.clone());
        } else {
            self.selected.clear();
            self.selected.insert(path.clone());
            self.anchor = Some(path.clone());
        }
        self.focus = Some(path);
    }

    pub fn move_focus(&mut self, delta: isize, shift: bool) {
        if self.rows.is_empty() {
            return;
        }
        let last = self.rows.len() as isize - 1;
        let next = match self.focus_index() {
            Some(i) => (i as isize).saturating_add(delta).clamp(0, last),
            None => 0,
        };
        self.click(next as usize, false, shift);
        self.scroll_to_focus = true;
    }

    pub fn select_where(&mut self, test: impl Fn(&Entry) -> bool) {
        self.selected = self.rows.iter().filter(|r| test(&r.entry)).map(|r| r.entry.path.clone()).collect();
    }

    pub fn invert(&mut self) {
        self.selected = self
            .rows
            .iter()
            .filter(|r| !self.selected.contains(&r.entry.path))
            .map(|r| r.entry.path.clone())
            .collect();
    }

    /// Saisie au clavier : place le curseur sur le premier nom qui commence ainsi.
    /// Va au nom suivant qui commence par `prefix` (en repartant du début si besoin).
    pub fn jump_next(&mut self, prefix: &str) -> bool {
        let p = prefix.to_lowercase();
        let n = self.rows.len();
        let start = self.focus_index().map(|i| i + 1).unwrap_or(0);
        for k in 0..n {
            let i = (start + k) % n;
            if self.rows[i].entry.name.to_lowercase().starts_with(&p) {
                if Some(i) == self.focus_index() {
                    return false;
                }
                self.click(i, false, false);
                self.scroll_to_focus = true;
                return true;
            }
        }
        false
    }

    pub fn jump_to(&mut self, prefix: &str) {
        let p = prefix.to_lowercase();
        if let Some(i) = self.rows.iter().position(|r| r.entry.name.to_lowercase().starts_with(&p)) {
            self.click(i, false, false);
            self.scroll_to_focus = true;
        }
    }
}

pub struct Pane {
    pub tabs: Vec<Tab>,
    pub active: usize,
    /// Texte du champ chemin lorsqu'il est en cours de saisie.
    pub path_edit: Option<String>,
}

impl Pane {
    pub fn new(path: PathBuf) -> Pane {
        Pane { tabs: vec![Tab::new(path)], active: 0, path_edit: None }
    }
    pub fn tab(&self) -> &Tab {
        &self.tabs[self.active]
    }
    pub fn tab_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.active]
    }
    pub fn new_tab(&mut self, path: PathBuf) {
        let mut t = Tab::new(path);
        t.view = self.tab().view;
        self.tabs.push(t);
        self.active = self.tabs.len() - 1;
    }
    pub fn close_tab(&mut self, i: usize) {
        if self.tabs.len() > 1 && i < self.tabs.len() {
            self.tabs.remove(i);
            if self.active >= i && self.active > 0 {
                self.active -= 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait(tab: &mut Tab) {
        for _ in 0..500 {
            tab.poll();
            if !tab.loading() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        tab.rebuild(ViewOptions::default());
    }

    /// Un panneau parcourt un serveur et une archive comme des dossiers.
    #[test]
    fn tab_shows_server_and_archive() {
        let root = crate::archive::temp_dir("pane-test").unwrap();
        std::fs::create_dir_all(root.join("pub")).unwrap();
        std::fs::write(root.join("pub").join("a.txt"), "bonjour").unwrap();
        let port = crate::ftp::tests::server(root.clone());
        let site = format!("ftp://pane@127.0.0.1:{port}");
        crate::ftp::remember(&site, "pane", "secret");
        let mut tab = Tab::new(vfs::ftp_path(&site, ""));
        wait(&mut tab);
        assert_eq!(tab.rows.len(), 1, "{:?}", tab.error);
        let folder = tab.rows[0].entry.path.clone();
        tab.navigate(folder);
        wait(&mut tab);
        assert_eq!(tab.rows[0].entry.name, "a.txt");
        tab.go_up();
        wait(&mut tab);
        tab.go_up();
        assert!(vfs::is_ftp_root(&tab.path));
        crate::ftp::forget(&site);

        let zip_path = root.join("z.zip");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
        zip.start_file("d/e.txt", zip::write::SimpleFileOptions::default()).unwrap();
        zip.finish().unwrap();
        let mut tab = Tab::new(zip_path.clone());
        tab.rebuild(ViewOptions::default());
        assert_eq!(tab.rows[0].entry.name, "d");
        tab.navigate(zip_path.join("d"));
        tab.rebuild(ViewOptions::default());
        assert_eq!(tab.rows[0].entry.name, "e.txt");
        tab.go_up();
        tab.go_up();
        assert_eq!(tab.path, root);
        std::fs::remove_dir_all(root).unwrap();
    }
}
