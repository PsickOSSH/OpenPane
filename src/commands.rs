//! Liste des commandes : nom, icône, raccourci par défaut ; raccourcis personnalisés.

use crate::i18n::tr;
use std::collections::HashMap;

use eframe::egui::{Key, Modifiers};

use crate::app::Cmd;
use crate::theme::Icon;

pub struct Info {
    pub cmd: Cmd,
    /// Identifiant enregistré dans les réglages.
    pub id: &'static str,
    /// Nom complet (menus, fenêtre des raccourcis).
    pub label: &'static str,
    /// Nom court (bouton de la barre d'outils).
    pub short: &'static str,
    pub icon: Icon,
    /// Raccourci d'origine ; vide s'il n'y en a pas.
    pub key: &'static str,
    /// Le raccourci ne peut pas être changé (géré par Windows ou par la fenêtre).
    pub fixed: bool,
    /// Inutilisable sans sélection (grisé dans la barre d'outils).
    pub needs_selection: bool,
}

const fn info(
    cmd: Cmd,
    id: &'static str,
    label: &'static str,
    short: &'static str,
    icon: Icon,
    key: &'static str,
    needs_selection: bool,
) -> Info {
    Info { cmd, id, label, short, icon, key, fixed: false, needs_selection }
}

const fn fixed(i: Info) -> Info {
    Info { fixed: true, ..i }
}

pub const COMMANDS: &[Info] = &[
    info(Cmd::Back, "back", "Précédent", "Précédent", Icon::Back, "Alt+←", false),
    info(Cmd::Forward, "forward", "Suivant", "Suivant", Icon::Forward, "Alt+→", false),
    info(Cmd::Up, "up", "Dossier parent", "Parent", Icon::Up, "", false),
    info(Cmd::Home, "home", "Dossier personnel", "Accueil", Icon::Home, "", false),
    info(Cmd::Refresh, "refresh", "Actualiser", "Actualiser", Icon::Refresh, "F5", false),
    info(Cmd::NewTab, "new_tab", "Nouvel onglet", "Onglet", Icon::Plus, "Ctrl+T", false),
    info(Cmd::CloseTab, "close_tab", "Fermer l'onglet", "Fermer onglet", Icon::Close, "Ctrl+W", false),
    fixed(info(Cmd::CopyToOther, "copy_to_other", "Copier vers l'autre panneau", "Copier", Icon::Copy, "Ctrl+Maj+C", true)),
    info(Cmd::MoveToOther, "move_to_other", "Déplacer vers l'autre panneau", "Déplacer", Icon::Move, "Ctrl+Maj+M", true),
    info(Cmd::CopyAs, "copy_as", "Copier vers…", "Copier vers", Icon::Copy, "", true),
    fixed(info(Cmd::ClipCopy, "clip_copy", "Copier", "Copier", Icon::Copy, "Ctrl+C", true)),
    fixed(info(Cmd::ClipCut, "clip_cut", "Couper", "Couper", Icon::Cut, "Ctrl+X", true)),
    fixed(info(Cmd::ClipPaste, "clip_paste", "Coller", "Coller", Icon::Paste, "Ctrl+V", false)),
    info(Cmd::CopyNames, "copy_names", "Copier le chemin", "Chemin", Icon::Copy, "", true),
    info(Cmd::Delete, "delete", "Supprimer (corbeille)", "Supprimer", Icon::Trash, "Suppr", true),
    info(Cmd::DeletePermanent, "delete_permanent", "Supprimer définitivement", "Suppr. définitive", Icon::Delete, "Maj+Suppr", true),
    info(Cmd::SecureDelete, "secure_delete", "Suppression sécurisée…", "Effacer", Icon::Shred, "", true),
    info(Cmd::Rename, "rename", "Renommer", "Renommer", Icon::Rename, "F2", true),
    info(Cmd::AdvancedRename, "advanced_rename", "Renommage avancé", "Renommage", Icon::Rename, "Ctrl+F2", true),
    info(Cmd::UndoLast, "undo", "Annuler la dernière opération", "Annuler", Icon::Back, "Ctrl+Z", false),
    info(Cmd::NewFolder, "new_folder", "Nouveau dossier", "Nouveau dossier", Icon::NewFolder, "F7", false),
    info(Cmd::NewFile, "new_file", "Nouveau fichier", "Nouveau fichier", Icon::File, "", false),
    info(Cmd::DatedFolder, "dated_folder", "Dossier daté", "Dossier daté", Icon::NewFolder, "", false),
    info(Cmd::Zip, "archive", "Archiver en ZIP", "Archiver", Icon::Archive, "", true),
    info(Cmd::Unzip, "extract", "Extraire l'archive", "Extraire", Icon::Archive, "", true),
    info(Cmd::Properties, "properties", "Propriétés", "Propriétés", Icon::Props, "Alt+Entrée", false),
    info(Cmd::FolderSizes, "folder_sizes", "Taille des dossiers", "Tailles", Icon::Props, "Ctrl+G", false),
    info(Cmd::SelectAll, "select_all", "Tout sélectionner", "Tout", Icon::List, "Ctrl+A", false),
    info(Cmd::SelectNone, "select_none", "Tout désélectionner", "Rien", Icon::List, "", false),
    info(Cmd::SelectInvert, "select_invert", "Inverser la sélection", "Inverser", Icon::List, "Ctrl+I", false),
    info(Cmd::SelectPattern, "select_pattern", "Sélectionner par motif", "Motif", Icon::Search, "Ctrl+S", false),
    info(Cmd::ToggleHidden, "toggle_hidden", "Afficher les éléments cachés", "Cachés", Icon::Folder, "", false),
    info(Cmd::ToggleFlat, "toggle_flat", "Vue à plat", "Vue à plat", Icon::Flat, "", false),
    info(Cmd::TogglePreview, "toggle_preview", "Volet d'aperçu", "Aperçu", Icon::Preview, "F8", false),
    info(Cmd::ToggleMeta, "toggle_meta", "Volet des métadonnées", "Métadonnées", Icon::Meta, "F9", false),
    info(Cmd::SwapPanes, "swap_panes", "Échanger les panneaux", "Échanger", Icon::Move, "Ctrl+U", false),
    info(Cmd::SameAsOther, "same_as_other", "Même dossier dans l'autre panneau", "Même dossier", Icon::SplitV, "", false),
    info(Cmd::Find, "find", "Rechercher", "Rechercher", Icon::Search, "Ctrl+F", false),
    info(Cmd::Duplicates, "duplicates", "Trouver les doublons", "Doublons", Icon::Copy, "", false),
    info(Cmd::Sync, "sync", "Synchroniser les dossiers", "Synchroniser", Icon::Refresh, "", false),
    info(Cmd::Slideshow, "slideshow", "Diaporama", "Diaporama", Icon::Slides, "", false),
    info(Cmd::Hashes, "hashes", "Empreintes de fichiers…", "Empreintes", Icon::Hash, "Ctrl+Maj+H", true),
    info(Cmd::ConvertImages, "convert", "Convertir les images…", "Convertir", Icon::Convert, "", true),
    info(Cmd::PrintList, "print_list", "Imprimer ou enregistrer la liste…", "Imprimer", Icon::Print, "Ctrl+P", false),
    info(Cmd::EditNote, "note", "Étiquette et note…", "Étiquette", Icon::Tag, "", true),
    info(Cmd::EditMetadata, "edit_metadata", "Modifier les métadonnées…", "Métadonnées", Icon::Meta, "", true),
    info(Cmd::NewCollection, "new_collection", "Nouvelle collection…", "Collection", Icon::Collection, "", false),
    info(Cmd::AddFavorite, "add_favorite", "Ajouter aux favoris", "Favoris", Icon::Star, "", false),
    info(Cmd::Admin, "admin", "Relancer en administrateur", "Admin", Icon::Shield, "", false),
    info(Cmd::Help, "help", "Aide", "Aide", Icon::Info, "", false),
    info(Cmd::QuickFindRepeat, "quickfind_repeat", "Répéter la dernière recherche rapide", "Suivant", Icon::Search, "Maj+F3", false),
    info(Cmd::RestoreFilter, "restore_filter", "Restaurer le filtre", "Filtre", Icon::Search, "Ctrl+Maj+8", false),
    info(Cmd::TaskManager, "task_manager", "Gestionnaire de tâches", "Tâches", Icon::List, "Ctrl+Maj+F1", false),
    info(Cmd::NewWindow, "new_window", "Nouvelle fenêtre (Win+Maj+E partout dans Windows)", "Nouvelle fenêtre", Icon::Plus, "Ctrl+N", false),
    info(Cmd::Share, "share", "Partager…", "Partager", Icon::Share, "", true),
    info(Cmd::Redo, "redo", "Rétablir (refaire ce qui a été annulé)", "Rétablir", Icon::Forward, "Ctrl+Y", false),
];

pub fn info_for(cmd: Cmd) -> Option<&'static Info> {
    COMMANDS.iter().find(|i| i.cmd == cmd)
}

pub fn info_by_id(id: &str) -> Option<&'static Info> {
    COMMANDS.iter().find(|i| i.id == id)
}

/// Boutons de la barre d'outils au départ, comme celle de l'Explorateur de Windows :
/// « Nouveau », couper / copier / coller / renommer / supprimer, « Trier », « Afficher »,
/// « ••• » et, à droite, « Détails » (« | » sépare les groupes).
pub const DEFAULT_TOOLBAR: &[&str] = &[
    "menu_new",
    "|",
    "clip_cut",
    "clip_copy",
    "clip_paste",
    "rename",
    "share",
    "delete",
    "|",
    "menu_sort",
    "menu_view",
    "|",
    "menu_more",
    "|",
    "zoom",
    "spacer",
    "admin",
];

/// Barre par défaut d'avant le bouton « Partager ».
pub const PREVIOUS_DEFAULT_TOOLBAR_4: &[&str] = &[
    "menu_new", "|", "clip_cut", "clip_copy", "clip_paste", "rename", "delete", "|", "menu_sort", "menu_view", "|", "menu_more", "|", "zoom", "spacer", "admin",
];

/// Barre par défaut d'avant le zoom.
pub const PREVIOUS_DEFAULT_TOOLBAR_3: &[&str] = &[
    "menu_new", "|", "clip_cut", "clip_copy", "clip_paste", "rename", "delete", "|", "menu_sort", "menu_view", "|", "menu_more", "spacer", "admin",
];

/// Barre par défaut de la version précédente (sans le bouton administrateur).
pub const PREVIOUS_DEFAULT_TOOLBAR_2: &[&str] = &[
    "menu_new", "|", "clip_cut", "clip_copy", "clip_paste", "rename", "delete", "|", "menu_sort", "menu_view", "|", "menu_more", "spacer", "admin", "|", "details",
];
pub const PREVIOUS_DEFAULT_TOOLBAR: &[&str] = &[
    "menu_new", "|", "clip_cut", "clip_copy", "clip_paste", "rename", "delete", "|", "menu_sort", "menu_view", "|", "menu_more", "spacer", "details",
];

/// Anciennes barres par défaut : remplacées par la nouvelle si on n'y a rien changé.
pub const OLD_DEFAULT_TOOLBAR: &[&str] = &[
    "copy_to_other",
    "move_to_other",
    "rename",
    "|",
    "new_folder",
    "|",
    "delete",
    "|",
    "archive",
    "properties",
    "|",
    "slideshow",
];

/// Éléments particuliers de la barre : (identifiant, nom dans la fenêtre de réglage).
pub const SPECIALS: &[(&str, &str)] = &[
    ("menu_new", "Menu « Nouveau »"),
    ("menu_sort", "Menu « Trier »"),
    ("menu_view", "Menu « Afficher »"),
    ("menu_more", "Menu « ••• » (autres commandes)"),
    ("details", "Bouton « Détails » (volet des métadonnées)"),
    ("zoom", "Zoom de l'affichage (− / +)"),
    ("spacer", "Espace : pousse la suite à droite"),
];

/// Boutons sans texte (le nom s'affiche au survol).
pub const ICON_ONLY: &[&str] = &[];

/// Identifiant valable dans la barre d'outils ?
pub fn is_tool_id(id: &str) -> bool {
    id == "|" || SPECIALS.iter().any(|s| s.0 == id) || info_by_id(id).is_some()
}

/// Entrées du petit menu à côté de certains boutons.
pub fn extras(id: &str) -> &'static [&'static str] {
    match id {
        "copy_to_other" => &["copy_as", "clip_copy"],
        "move_to_other" => &["clip_cut"],
        "rename" => &["advanced_rename", "undo"],
        "new_folder" => &["dated_folder", "new_file"],
        "delete" => &["delete_permanent", "secure_delete"],
        "archive" => &["extract", "convert"],
        "properties" => &["folder_sizes", "hashes", "edit_metadata"],
        _ => &[],
    }
}

/// Un raccourci : une touche et ses modificateurs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Binding {
    pub key: Key,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

const KEY_NAMES: [(Key, &str); 14] = [
    (Key::ArrowLeft, "←"),
    (Key::ArrowRight, "→"),
    (Key::ArrowUp, "↑"),
    (Key::ArrowDown, "↓"),
    (Key::Delete, "Suppr"),
    (Key::Backspace, "Retour arrière"),
    (Key::Enter, "Entrée"),
    (Key::Escape, "Échap"),
    (Key::Insert, "Inser"),
    (Key::Home, "Début"),
    (Key::End, "Fin"),
    (Key::PageUp, "Pg. préc."),
    (Key::PageDown, "Pg. suiv."),
    (Key::Space, "Espace"),
];

impl Binding {
    pub fn parse(text: &str) -> Option<Binding> {
        let mut b = Binding { key: Key::A, ctrl: false, shift: false, alt: false };
        let mut key = None;
        for part in text.split('+').map(str::trim) {
            match part.to_lowercase().as_str() {
                "ctrl" => b.ctrl = true,
                "maj" | "shift" => b.shift = true,
                "alt" => b.alt = true,
                _ => {
                    key = KEY_NAMES
                        .iter()
                        .find(|(_, n)| n.eq_ignore_ascii_case(part))
                        .map(|(k, _)| *k)
                        .or_else(|| Key::from_name(part))
                        .or_else(|| Key::from_name(&part.to_uppercase()));
                }
            }
        }
        b.key = key?;
        Some(b)
    }

    /// Le raccourci tel qu'on l'affiche (`text` est celui qu'on enregistre).
    pub fn shown(&self) -> String {
        self.text().split('+').map(tr).collect::<Vec<_>>().join("+")
    }

    pub fn text(&self) -> String {
        let name = KEY_NAMES.iter().find(|(k, _)| *k == self.key).map(|(_, n)| n.to_string()).unwrap_or_else(|| self.key.name().to_string());
        let mut out = String::new();
        for (on, label) in [(self.ctrl, "Ctrl"), (self.shift, "Maj"), (self.alt, "Alt")] {
            if on {
                out.push_str(label);
                out.push('+');
            }
        }
        out + &name
    }

    pub fn from_event(key: Key, m: Modifiers) -> Binding {
        Binding { key, ctrl: m.command, shift: m.shift, alt: m.alt }
    }
}

/// Raccourcis choisis par l'utilisateur, par-dessus ceux d'origine.
#[derive(Default, Clone, PartialEq, Debug)]
pub struct Keymap {
    /// Identifiant de commande → raccourci ; vide = aucun raccourci.
    changes: HashMap<String, String>,
}

impl Keymap {
    pub fn binding(&self, i: &Info) -> Option<Binding> {
        match self.changes.get(i.id) {
            Some(text) => Binding::parse(text),
            None => Binding::parse(i.key),
        }
    }

    pub fn binding_for(&self, cmd: Cmd) -> Option<(bool, Option<Binding>)> {
        info_for(cmd).map(|i| (true, self.binding(i)))
    }

    /// Commande qui répond à cette combinaison de touches.
    pub fn lookup(&self, key: Key, m: Modifiers) -> Option<Cmd> {
        let wanted = Binding::from_event(key, m);
        COMMANDS.iter().filter(|i| !i.fixed).find(|i| self.binding(i) == Some(wanted)).map(|i| i.cmd)
    }

    /// Autre commande qui utilise déjà ce raccourci.
    pub fn taken_by(&self, binding: Binding, except: &str) -> Option<&'static Info> {
        COMMANDS.iter().find(|i| i.id != except && self.binding(i) == Some(binding))
    }

    /// Change un raccourci ; la commande qui l'avait perd le sien. Rend son nom.
    pub fn set(&mut self, id: &str, binding: Option<Binding>) -> Option<&'static str> {
        let mut taken = None;
        if let Some(b) = binding {
            if let Some(other) = self.taken_by(b, id) {
                if other.fixed {
                    return Some(tr(other.label));
                }
                self.changes.insert(other.id.to_string(), String::new());
                taken = Some(tr(other.label));
            }
        }
        let text = binding.map(|b| b.text()).unwrap_or_default();
        let default = info_by_id(id).map(|i| i.key).unwrap_or("");
        if Binding::parse(default) == binding && !(default.is_empty() && binding.is_some()) {
            self.changes.remove(id);
        } else {
            self.changes.insert(id.to_string(), text);
        }
        taken
    }

    pub fn reset(&mut self) {
        self.changes.clear();
    }

    pub fn to_lines(&self) -> Vec<String> {
        let mut lines: Vec<String> = self.changes.iter().map(|(id, text)| format!("{id}={text}")).collect();
        lines.sort();
        lines
    }

    pub fn load_line(&mut self, id: &str, text: &str) {
        if info_by_id(id).is_some_and(|i| !i.fixed) && (text.is_empty() || Binding::parse(text).is_some()) {
            self.changes.insert(id.to_string(), text.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bindings_and_changes() {
        for i in COMMANDS {
            if !i.key.is_empty() {
                let b = Binding::parse(i.key).unwrap_or_else(|| panic!("raccourci illisible : {}", i.key));
                assert_eq!(Binding::parse(&b.text()), Some(b), "{}", i.key);
            }
        }
        // Les identifiants et les raccourcis d'origine ne se répètent pas.
        let mut ids: Vec<&str> = COMMANDS.iter().map(|i| i.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), COMMANDS.len());
        let keys: Vec<Binding> = COMMANDS.iter().filter_map(|i| Binding::parse(i.key)).collect();
        for (n, k) in keys.iter().enumerate() {
            assert!(!keys[n + 1..].contains(k), "doublon : {}", k.text());
        }
        for id in DEFAULT_TOOLBAR.iter().chain(OLD_DEFAULT_TOOLBAR) {
            assert!(is_tool_id(id), "{id}");
        }
        for info in COMMANDS {
            for id in extras(info.id) {
                assert!(info_by_id(id).is_some(), "{id}");
            }
        }

        let mut map = Keymap::default();
        let f2 = Binding::from_event(Key::F2, Modifiers::NONE);
        assert_eq!(map.lookup(Key::F2, Modifiers::NONE), Some(Cmd::Rename));
        // Prendre F2 pour le dossier daté : « Renommer » le perd.
        let lost = map.set("dated_folder", Some(f2));
        assert_eq!(lost, Some("Renommer"));
        assert_eq!(map.lookup(Key::F2, Modifiers::NONE), Some(Cmd::DatedFolder));
        assert_eq!(map.binding(info_by_id("rename").unwrap()), None);
        // Un raccourci réservé (Ctrl+C) ne se prend pas.
        let ctrl_c = Binding::parse("Ctrl+C").unwrap();
        assert_eq!(map.set("rename", Some(ctrl_c)), Some("Copier"));
        assert!(map.binding(info_by_id("rename").unwrap()).is_none());
        // Enregistrement et relecture.
        let mut again = Keymap::default();
        for line in map.to_lines() {
            let (id, text) = line.split_once('=').unwrap();
            again.load_line(id, text);
        }
        assert_eq!(again, map);
        map.reset();
        assert_eq!(map.lookup(Key::F2, Modifiers::NONE), Some(Cmd::Rename));
    }
}
