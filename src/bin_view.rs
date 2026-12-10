//! La corbeille affichée comme un dossier dans un panneau.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use crate::fs::Entry;

/// (éléments, dossier d'origine de chacun)
pub fn read() -> Result<(Vec<Entry>, HashMap<PathBuf, PathBuf>), String> {
    let items = trash::os_limited::list().map_err(|e| tf!("Impossible de lire la corbeille : {e}"))?;
    let mut entries = Vec::new();
    let mut origins = HashMap::new();
    for item in items {
        // L'identifiant est le fichier « $R… » conservé par Windows.
        let path = PathBuf::from(&item.id);
        let meta = std::fs::symlink_metadata(&path).ok();
        let is_dir = meta.as_ref().is_some_and(|m| m.is_dir());
        origins.insert(path.clone(), item.original_parent.clone());
        entries.push(Entry {
            name: item.name.to_string_lossy().into_owned(),
            path,
            is_dir,
            is_link: false,
            size: meta.map(|m| if is_dir { 0 } else { m.len() }).unwrap_or(0),
            // Dans la corbeille, la date affichée est celle de la suppression.
            modified: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(item.time_deleted.max(0) as u64)),
            created: None,
            accessed: None,
            attrs: 0,
            hidden: false,
            system: false,
        });
    }
    Ok((entries, origins))
}

#[cfg(test)]
mod tests {
    /// Lecture seule de la corbeille et des épinglés : `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn bin_and_pins() {
        let (entries, origins) = super::read().unwrap();
        let on_disk = entries.iter().filter(|e| e.path.exists()).count();
        println!("corbeille : {} élément(s), {on_disk} lisible(s), {} origine(s)", entries.len(), origins.len());
        let mut lookups = crate::places::Lookups::new();
        let ctx = eframe::egui::Context::default();
        let start = std::time::Instant::now();
        loop {
            if let Some(pins) = lookups.get(crate::places::Query::Pinned, &ctx) {
                let bin = pins.iter().any(|p| crate::fs::is_trash(&p.1));
                println!("épinglés : {} dont corbeille : {bin}", pins.len());
                break;
            }
            assert!(start.elapsed().as_secs() < 30);
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
}
