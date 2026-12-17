//! Fenêtre « Empreintes de fichiers » : calcul en arrière-plan, comparaison avec une valeur attendue.

use crate::i18n::tr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

use eframe::egui::{self, RichText};

use crate::hashing::{hash_file, Algorithm};
use crate::rules::format_size;
use crate::theme;

type Digests = Vec<(Algorithm, String)>;

pub struct Row {
    pub path: PathBuf,
    pub result: Option<Result<Digests, String>>,
}

pub struct HashWindow {
    wanted: [bool; 5],
    pub rows: Vec<Row>,
    expected: String,
    receive: Option<Receiver<(usize, Result<Option<Digests>, String>)>>,
    stop: Arc<AtomicBool>,
    done: Arc<AtomicU64>,
    total: u64,
}

impl Drop for HashWindow {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl HashWindow {
    pub fn new(files: Vec<PathBuf>) -> HashWindow {
        let total = files.iter().map(|f| std::fs::metadata(f).map(|m| m.len()).unwrap_or(0)).sum();
        HashWindow {
            // Par défaut les deux plus courantes pour vérifier un téléchargement.
            wanted: [false, false, true, false, false],
            rows: files.into_iter().map(|path| Row { path, result: None }).collect(),
            expected: String::new(),
            receive: None,
            stop: Arc::new(AtomicBool::new(false)),
            done: Arc::new(AtomicU64::new(0)),
            total,
        }
    }

    fn algorithms(&self) -> Vec<Algorithm> {
        Algorithm::ALL.iter().zip(self.wanted).filter(|(_, on)| *on).map(|(a, _)| *a).collect()
    }

    fn start(&mut self, ctx: &egui::Context) {
        let (send, receive) = channel();
        let (wanted, stop, done, ctx) = (self.algorithms(), Arc::new(AtomicBool::new(false)), self.done.clone(), ctx.clone());
        self.stop.store(true, Ordering::Relaxed);
        self.stop = stop.clone();
        self.receive = Some(receive);
        done.store(0, Ordering::Relaxed);
        for row in &mut self.rows {
            row.result = None;
        }
        let files: Vec<PathBuf> = self.rows.iter().map(|r| r.path.clone()).collect();
        std::thread::spawn(move || {
            for (i, path) in files.iter().enumerate() {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let result = hash_file(path, &wanted, &mut |n| {
                    done.fetch_add(n, Ordering::Relaxed);
                    !stop.load(Ordering::Relaxed)
                })
                .map_err(|e| e.to_string());
                if send.send((i, result)).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
    }

    fn collect(&mut self) {
        let Some(receive) = &self.receive else { return };
        while let Ok((i, result)) = receive.try_recv() {
            if let Some(row) = self.rows.get_mut(i) {
                row.result = match result {
                    Ok(Some(d)) => Some(Ok(d)),
                    Ok(None) => None,
                    Err(e) => Some(Err(e)),
                };
            }
        }
        if self.rows.iter().all(|r| r.result.is_some()) {
            self.receive = None;
        }
    }

    fn running(&self) -> bool {
        self.receive.is_some()
    }
}

/// Texte copiable : une ligne par fichier et par empreinte (format « empreinte *nom »).
pub fn report(rows: &[Row]) -> String {
    let mut out = String::new();
    for row in rows {
        if let Some(Ok(digests)) = &row.result {
            for (a, text) in digests {
                let name = row.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                out.push_str(&format!("{text} *{name}  ({})\r\n", a.name()));
            }
        }
    }
    out
}

/// Vrai si `expected` (espaces et casse ignorés) correspond à une empreinte de la ligne.
pub fn matches(digests: &Digests, expected: &str) -> bool {
    let wanted: String = expected.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_lowercase();
    !wanted.is_empty() && digests.iter().any(|(_, d)| *d == wanted)
}

/// Dessine la fenêtre ; rend faux quand on la ferme.
pub fn show(window: &mut HashWindow, ctx: &egui::Context, copy: &mut Option<String>) -> bool {
    window.collect();
    let mut open = true;
    egui::Window::new(tr("Empreintes de fichiers"))
        .open(&mut open)
        .collapsible(false)
        .default_size([760.0, 380.0])
        .default_pos([320.0, 160.0])
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(tr("Calculer :"));
                for (i, a) in Algorithm::ALL.iter().enumerate() {
                    ui.checkbox(&mut window.wanted[i], a.name());
                }
            });
            ui.horizontal(|ui| {
                let ready = window.wanted.iter().any(|w| *w);
                if window.running() {
                    ui.spinner();
                    let part = window.done.load(Ordering::Relaxed);
                    ui.label(tf!("{} sur {}", format_size(part), format_size(window.total)));
                    if ui.button(tr("Arrêter")).clicked() {
                        window.stop.store(true, Ordering::Relaxed);
                        window.receive = None;
                    }
                } else if ui.add_enabled(ready, egui::Button::new(tr("Calculer"))).clicked() {
                    window.start(ctx);
                }
                if ui.add_enabled(window.rows.iter().any(|r| matches!(r.result, Some(Ok(_)))), egui::Button::new(tr("Copier tout"))).clicked() {
                    *copy = Some(report(&window.rows));
                }
            });
            ui.horizontal(|ui| {
                ui.label(tr("Valeur attendue :"));
                ui.add(egui::TextEdit::singleline(&mut window.expected).hint_text(crate::theme::example(tr("collez l'empreinte donnée par le site"))).desired_width(480.0));
            });
            ui.separator();
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                for row in &window.rows {
                    let name = row.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    ui.label(RichText::new(name).strong());
                    match &row.result {
                        None => {
                            ui.label(RichText::new(tr("en attente")).color(theme::dim()));
                        }
                        Some(Err(e)) => {
                            ui.colored_label(theme::alert(), e);
                        }
                        Some(Ok(digests)) => {
                            let good = matches(digests, &window.expected);
                            for (a, text) in digests {
                                ui.horizontal(|ui| {
                                    ui.label(format!("{:<8}", a.name()));
                                    let hit = !window.expected.trim().is_empty()
                                        && text.eq_ignore_ascii_case(&window.expected.split_whitespace().collect::<String>());
                                    let color = if hit { egui::Color32::from_rgb(60, 180, 90) } else { theme::text_color() };
                                    ui.add(egui::Label::new(RichText::new(text).monospace().color(color)).selectable(true));
                                    if ui.small_button(tr("Copier")).clicked() {
                                        *copy = Some(text.clone());
                                    }
                                });
                            }
                            if !window.expected.trim().is_empty() {
                                if good {
                                    ui.colored_label(egui::Color32::from_rgb(60, 180, 90), tr("Identique à la valeur attendue"));
                                } else {
                                    ui.colored_label(theme::alert(), tr("Différent de la valeur attendue"));
                                }
                            }
                        }
                    }
                    ui.add_space(6.0);
                }
            });
        });
    open
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comparison_ignores_case_and_spaces() {
        let digests = vec![(Algorithm::Md5, "900150983cd24fb0d6963f7d28e17f72".to_string())];
        assert!(matches(&digests, " 900150983CD24FB0 D6963F7D28E17F72\n"));
        assert!(!matches(&digests, "900150983cd24fb0d6963f7d28e17f73"));
        assert!(!matches(&digests, "  "));
    }

    #[test]
    fn computes_in_the_background() {
        let path = std::env::temp_dir().join(format!("openpane-hashwin-{}.txt", std::process::id()));
        std::fs::write(&path, "abc").unwrap();
        let mut window = HashWindow::new(vec![path.clone(), path.with_extension("absent")]);
        window.wanted = [true, false, false, false, false];
        window.start(&egui::Context::default());
        for _ in 0..200 {
            window.collect();
            if !window.running() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(matches!(&window.rows[0].result, Some(Ok(d)) if d[0].1 == "900150983cd24fb0d6963f7d28e17f72"));
        assert!(matches!(&window.rows[1].result, Some(Err(_))));
        assert!(report(&window.rows).contains("*openpane-hashwin"));
        std::fs::remove_file(path).unwrap();
    }
}
