//! Collections, dispositions, groupes d'onglets, étiquettes : actions de l'application.

use crate::i18n::tr;
use std::path::{Path, PathBuf};

use crate::app::App;
use crate::dialogs::Dialog;
use crate::extra::{Extra, Manage, Purpose};
use crate::store::{self, Named};
use crate::vfs;

fn file_of(kind: Manage) -> &'static str {
    match kind {
        Manage::Layouts => "layouts.txt",
        Manage::Groups => "groups.txt",
        Manage::Collections => "collections.txt",
    }
}

impl App {
    fn named(&self, kind: Manage) -> Named {
        match kind {
            Manage::Layouts => self.layouts.clone(),
            Manage::Groups => self.groups.clone(),
            Manage::Collections => store::collections().clone(),
        }
    }

    fn update_named(&mut self, kind: Manage, change: impl FnOnce(&mut Named)) {
        match kind {
            Manage::Layouts => change(&mut self.layouts),
            Manage::Groups => change(&mut self.groups),
            Manage::Collections => change(&mut store::collections()),
        }
        if store::saving() {
            self.named(kind).save(&store::data_dir().join(file_of(kind)));
        }
    }

    pub fn names_of(&self, kind: Manage) -> Vec<String> {
        self.named(kind).names()
    }

    pub fn rename_in(&mut self, kind: Manage, old: &str, new: &str) -> Result<(), String> {
        let mut result = Ok(());
        self.update_named(kind, |n| result = n.rename(old, new));
        if result.is_ok() && kind == Manage::Collections {
            // Les panneaux qui montraient la collection suivent son nouveau nom.
            for pane in &mut self.panes {
                for tab in &mut pane.tabs {
                    if vfs::collection_name(&tab.path).is_some_and(|n| n.eq_ignore_ascii_case(old)) && vfs::is_collection(&tab.path) {
                        tab.path = vfs::collection_path(new.trim());
                        tab.reload();
                    }
                }
            }
        }
        result
    }

    pub fn delete_from(&mut self, kind: Manage, name: &str) {
        self.update_named(kind, |n| n.remove(name));
        if kind == Manage::Collections {
            for pane in &mut self.panes {
                let tab = pane.tab_mut();
                if vfs::collection_name(&tab.path).is_some_and(|n| n.eq_ignore_ascii_case(name)) && vfs::is_collection(&tab.path) {
                    tab.navigate(crate::fs::home_dir());
                }
            }
        }
    }

    /// Valide le nom saisi pour une collection, une disposition ou un groupe.
    pub fn finish_name(&mut self, purpose: &Purpose, name: &str) -> Result<(), String> {
        match purpose {
            Purpose::NewCollection { add } => {
                if store::collections().get(name).is_some() {
                    return Err(tr("Une collection porte déjà ce nom").into());
                }
                let lines = add.iter().map(|p| p.display().to_string()).collect();
                self.update_named(Manage::Collections, |n| n.set(name, lines));
                self.tree.show_collections();
                self.say(tf!("Collection « {name} » créée"));
                Ok(())
            }
            Purpose::RenameCollection(old) => self.rename_in(Manage::Collections, old, name),
            Purpose::SaveLayout => {
                let lines = crate::layouts::capture(self);
                self.update_named(Manage::Layouts, |n| n.set(name, lines));
                self.say(tf!("Disposition « {name} » enregistrée"));
                Ok(())
            }
            Purpose::SaveGroup => {
                let lines = crate::layouts::tab_lines(&self.panes[self.active]);
                self.update_named(Manage::Groups, |n| n.set(name, lines));
                self.say(tf!("Groupe « {name} » enregistré"));
                Ok(())
            }
        }
    }

    pub fn load_layout(&mut self, name: &str) {
        if let Some(lines) = self.layouts.get(name).cloned() {
            crate::layouts::apply(self, &lines);
            self.save_config();
        }
    }

    pub fn load_group(&mut self, name: &str, replace: bool) {
        let Some(lines) = self.groups.get(name).cloned() else { return };
        let side = self.active;
        if crate::layouts::apply_tabs(self, side, &lines, replace) == 0 {
            self.say(tr("Aucun dossier de ce groupe n'existe encore"));
        }
    }

    /// Met des éléments dans une collection (sans doublon) ; rend le nombre ajouté.
    pub fn collection_add(&mut self, name: &str, paths: &[PathBuf]) -> usize {
        let mut added = 0;
        self.update_named(Manage::Collections, |n| {
            let Some(lines) = n.get_mut(name) else { return };
            for p in paths {
                let text = p.display().to_string();
                if !lines.iter().any(|l| l.eq_ignore_ascii_case(&text)) {
                    lines.push(text);
                    added += 1;
                }
            }
        });
        self.redraw_lists();
        added
    }

    pub fn collection_remove(&mut self, name: &str, paths: &[PathBuf]) {
        self.update_named(Manage::Collections, |n| {
            if let Some(lines) = n.get_mut(name) {
                lines.retain(|l| !paths.iter().any(|p| l.eq_ignore_ascii_case(&p.display().to_string())));
            }
        });
        for pane in &mut self.panes {
            pane.tab_mut().reload();
        }
    }

    /// Demande le nom d'une nouvelle collection qui recevra déjà ces éléments.
    pub fn ask_new_collection(&mut self, add: Vec<PathBuf>) {
        self.dialog = Some(Dialog::Extra(Extra::name(Purpose::NewCollection { add })));
    }

    /// Couleur d'étiquette appliquée à des éléments, sans toucher à leur note.
    pub fn set_label_color(&mut self, paths: &[PathBuf], color: Option<u8>) {
        for p in paths {
            let mut label = store::labels().get(p).cloned().unwrap_or_default();
            label.color = color;
            store::labels().set(p, label);
        }
        store::save_labels();
        self.redraw_lists();
    }

    pub fn redraw_lists(&mut self) {
        for pane in &mut self.panes {
            for tab in &mut pane.tabs {
                tab.dirty = true;
            }
        }
    }

    /// Les étiquettes suivent un élément renommé.
    pub fn labels_renamed(&mut self, old: &Path, new: &Path) {
        store::labels().renamed(old, new);
        store::save_labels();
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collections_hold_real_files() {
        let root = crate::archive::temp_dir("collection").unwrap();
        let (a, b) = (root.join("a.txt"), root.join("b.txt"));
        std::fs::write(&a, "1").unwrap();
        std::fs::write(&b, "2").unwrap();
        let mut app = App::new(Some(root.join("x.png")), Some(root.clone()));
        app.finish_name(&Purpose::NewCollection { add: vec![a.clone()] }, "Test essai").unwrap();
        assert!(app.finish_name(&Purpose::NewCollection { add: Vec::new() }, "test ESSAI").is_err());
        assert_eq!(app.collection_add("Test essai", &[a.clone(), b.clone()]), 1, "pas de doublon");
        app.panes[0].tab_mut().navigate(vfs::collection_path("Test essai"));
        app.panes[0].tab_mut().rebuild(app.options);
        let names: Vec<String> = app.panes[0].tab().rows.iter().map(|r| r.entry.name.clone()).collect();
        assert_eq!(names, ["a.txt", "b.txt"]);
        assert_eq!(app.panes[0].tab().origins.get(&a), Some(&root));
        // Un fichier disparu n'apparaît plus, la liste garde sa trace.
        std::fs::remove_file(&b).unwrap();
        app.panes[0].tab_mut().reload();
        app.panes[0].tab_mut().rebuild(app.options);
        assert_eq!(app.panes[0].tab().rows.len(), 1);
        app.rename_in(Manage::Collections, "Test essai", "Autre nom").unwrap();
        assert_eq!(vfs::collection_name(&app.panes[0].tab().path).as_deref(), Some("Autre nom"));
        app.collection_remove("Autre nom", &[a.clone()]);
        assert!(a.exists(), "retirer de la collection ne supprime pas le fichier");
        app.delete_from(Manage::Collections, "Autre nom");
        assert!(store::collections().get("Autre nom").is_none());
        assert_ne!(app.panes[0].tab().path, vfs::collection_path("Autre nom"));
        std::fs::remove_dir_all(root).unwrap();
    }
}
