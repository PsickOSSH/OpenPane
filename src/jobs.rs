//! File d'attente des opérations : lancement, barre de progression, annulation.

use crate::i18n::tr;
use std::sync::atomic::Ordering;

use eframe::egui;

use crate::app::App;
use crate::dialogs::Dialog;
use crate::ops::{self, Conflict, Event, Job, Undo};
use crate::rules::{format_date, format_size};

/// Nombre d'opérations que l'on peut annuler.
const UNDO_LIMIT: usize = 50;

impl App {
    /// Ajoute une opération ; elles s'exécutent l'une après l'autre.
    pub fn queue(&mut self, job: Job) {
        // Une nouvelle action : ce qui avait été annulé ne se rétablit plus.
        if !matches!(job, Job::Undo(_)) {
            self.redo.clear();
        }
        self.waiting.push_back(job);
        if self.job.is_some() {
            self.say(tf!("Ajouté à la file d'attente ({} en attente)", self.waiting.len()));
        }
    }

    /// Une question « le fichier existe déjà » est-elle affichée ?
    pub fn asking(&self) -> bool {
        self.job.as_ref().is_some_and(|j| j.question.is_some())
    }

    pub fn remember(&mut self, undo: Undo) {
        self.undo.push(undo);
        if self.undo.len() > UNDO_LIMIT {
            self.undo.remove(0);
        }
    }

    fn start_next(&mut self, ctx: &egui::Context) {
        if self.job.is_none() {
            if let Some(job) = self.waiting.pop_front() {
                let wake = ctx.clone();
                self.job = Some(ops::start(job, Box::new(move || wake.request_repaint())));
            }
        }
    }

    fn collect(&mut self) {
        let Some(job) = &mut self.job else { return };
        let mut done = None;
        while let Ok(event) = job.events.try_recv() {
            match event {
                Event::Conflict { source, target } => job.question = Some((source, target)),
                Event::Done { title, count, errors, undo, open } => done = Some((title, count, errors, undo, open)),
            }
        }
        let Some((title, count, errors, undo, open)) = done else { return };
        self.job = None;
        self.job_ended = Some((title.clone(), std::time::Instant::now()));
        if let Some(undo) = undo {
            self.remember(undo);
        }
        self.refresh_all();
        self.tools.job_finished();
        if let Some(file) = open.filter(|_| errors.is_empty()) {
            if let Err(e) = crate::fs::open_with_system(&file) {
                self.say(e);
            }
        } else if errors.is_empty() {
            self.say(tf!("{title} terminée : {count} élément(s)"));
        } else {
            self.dialog = Some(Dialog::Report { title: tf!("{title} : {} erreur(s)", errors.len()), lines: errors });
        }
    }
}

/// Barre en bas de la fenêtre : on peut continuer à travailler pendant ce temps.
pub fn panel(app: &mut App, ctx: &egui::Context) {
    app.collect();
    app.start_next(ctx);
    // Fin d'une opération : la barre pleine reste un instant, pour qu'une copie rapide se voie.
    if app.job.is_none() {
        if let Some((title, at)) = app.job_ended.clone() {
            if at.elapsed().as_millis() < 900 {
                egui::TopBottomPanel::bottom("jobs").show(ctx, |ui| {
                    ui.add_space(4.0);
                    ui.strong(tf!("{title} terminée"));
                    ui.add(egui::ProgressBar::new(1.0).show_percentage());
                    ui.add_space(3.0);
                });
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            } else {
                app.job_ended = None;
            }
        }
        return;
    }
    let Some(job) = &app.job else { return };
    let state = job.progress.lock().map(|p| p.clone()).unwrap_or_default();
    let paused = job.paused.load(Ordering::Relaxed);
    let mut remove = None;
    egui::TopBottomPanel::bottom("jobs").show(ctx, |ui| {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.strong(format!("{}{}", job.title, if paused { tr(" — en pause") } else { "" }));
            if ui.button(if paused { tr("Reprendre") } else { tr("Pause") }).clicked() {
                job.paused.store(!paused, Ordering::Relaxed);
            }
            if ui.button(tr("Interrompre")).clicked() {
                job.cancel.store(true, Ordering::Relaxed);
            }
            let seconds = job.started.elapsed().as_secs_f64().max(0.5);
            let speed = (state.done as f64 / seconds) as u64;
            if state.work {
                let mut text = tf!("{} élément(s) traité(s)", state.handled);
                if state.done > 0 && state.done < state.total && !paused {
                    let left = (seconds * (state.total - state.done) as f64 / state.done as f64) as u64;
                    text.push_str(&tf!(" — reste {} min {:02} s", left / 60, left % 60));
                }
                ui.label(text);
            } else if state.total > 0 && state.items {
                ui.label(tf!("{} sur {} élément(s)", state.done, state.total));
            } else if state.total > 0 {
                let mut text = tf!("{} sur {}", format_size(state.done), format_size(state.total));
                if speed > 0 && !paused {
                    let left = state.total.saturating_sub(state.done) / speed;
                    text.push_str(&tf!(" — {}/s — reste {} min {:02} s", format_size(speed), left / 60, left % 60));
                }
                ui.label(text);
            } else if state.done > 0 {
                ui.label(tf!("{} transférés", format_size(state.done)));
            }
        });
        if state.total > 0 {
            let part = (state.done as f64 / state.total as f64).clamp(0.0, 1.0) as f32;
            ui.add(egui::ProgressBar::new(part).show_percentage());
        } else if !paused {
            ui.add(egui::ProgressBar::new(1.0).animate(true).desired_height(6.0));
        }
        ui.add(egui::Label::new(&state.current).truncate());
        if !app.waiting.is_empty() {
            ui.collapsing(tf!("{} opération(s) en attente", app.waiting.len()), |ui| {
                for (i, next) in app.waiting.iter().enumerate() {
                    ui.horizontal(|ui| {
                        if ui.small_button(tr("Retirer")).clicked() {
                            remove = Some(i);
                        }
                        ui.label(format!("{}. {}", i + 1, next.title()));
                    });
                }
            });
        }
        ui.add_space(3.0);
    });
    if let Some(i) = remove {
        app.waiting.remove(i);
    }
    ctx.request_repaint_after(std::time::Duration::from_millis(300));
    question(app, ctx);
}

/// « Le fichier existe déjà » : la seule question qui bloque.
fn question(app: &mut App, ctx: &egui::Context) {
    let Some(job) = &mut app.job else { return };
    let Some((source, target)) = job.question.clone() else { return };
    egui::Modal::new(egui::Id::new("conflict")).show(ctx, |ui| {
        ui.set_width(520.0);
        ui.heading(tr("Le fichier existe déjà"));
        ui.label(target.path.display().to_string());
        for (label, e) in [(tr("Existant"), &target), (tr("Nouveau"), &source)] {
            ui.label(format!("{label} : {} — {}", format_size(e.size), format_date(e.modified)));
        }
        let all_id = egui::Id::new("conflict-all");
        let mut all: bool = ui.data(|d| d.get_temp(all_id)).unwrap_or(false);
        ui.checkbox(&mut all, tr("Faire pareil pour les suivants"));
        ui.data_mut(|d| d.insert_temp(all_id, all));
        let mut answer = None;
        let options = [
            (tr("Remplacer"), Conflict::Replace),
            (tr("Ignorer"), Conflict::Skip),
            (tr("Garder les deux"), Conflict::Rename),
            (tr("Renommer l'ancien"), Conflict::RenameOld),
            (tr("Garder le plus récent"), Conflict::KeepNewer),
        ];
        let mut items: Vec<(&str, bool)> = options.iter().map(|o| (o.0, true)).collect();
        items.push((tr("Interrompre"), true));
        // « Ignorer » est choisi au départ : valider trop vite ne remplace rien.
        match crate::dialogs::choices(ui, "conflit", &items, 1) {
            Some(i) if i < options.len() => answer = Some((options[i].1, all)),
            Some(_) => {
                job.cancel.store(true, Ordering::Relaxed);
                answer = Some((Conflict::Skip, false));
            }
            None => {}
        }
        if let Some(answer) = answer {
            let _ = job.answers.send(answer);
            job.question = None;
            ui.data_mut(|d| d.insert_temp(all_id, false));
        }
    });
}
