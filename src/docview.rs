//! PDF dans l'aperçu : les pages sont dessinées par le moteur PDF de Windows.

use crate::i18n::tr;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

use eframe::egui::{self, Ui};

use crate::pictureview::{self, PictureView};
use crate::winmeta::Pixels;

/// Largeur en pixels d'une page dessinée : assez pour rester lisible en zoomant.
#[cfg(windows)]
const PAGE_WIDTH: u32 = 1600;

/// Un PDF ouvert dans l'aperçu.
pub struct Book {
    path: PathBuf,
    page: u32,
    count: u32,
    source: Pixels,
    view: PictureView,
    pending: Option<Receiver<Result<(u32, Pixels), String>>>,
    error: Option<String>,
}

impl Book {
    pub fn new(path: PathBuf, count: u32, first: Pixels) -> Book {
        Book { path, page: 0, count, source: first, view: PictureView::default(), pending: None, error: None }
    }

    /// Dessine une autre page en arrière-plan ; l'actuelle reste visible en attendant.
    fn turn(&mut self, page: u32, ctx: &egui::Context) {
        self.page = page;
        self.error = None;
        let (send, receive) = channel();
        let (path, ctx) = (self.path.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = send.send(pdf_page(&path, page));
            ctx.request_repaint();
        });
        self.pending = Some(receive);
    }

    pub fn show(&mut self, ui: &mut Ui) {
        if let Some(result) = self.pending.as_ref().and_then(|p| p.try_recv().ok()) {
            self.pending = None;
            match result {
                Ok((_, pixels)) => {
                    self.source = pixels;
                    self.view = PictureView::default();
                }
                Err(e) => self.error = Some(e),
            }
        }
        let mut wanted = None;
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(self.page > 0, egui::Button::new(tr("‹ Précédente"))).clicked() {
                wanted = Some(self.page - 1);
            }
            ui.label(tf!("Page {} / {}", self.page + 1, self.count));
            if ui.add_enabled(self.page + 1 < self.count, egui::Button::new(tr("Suivante ›"))).clicked() {
                wanted = Some(self.page + 1);
            }
            if self.pending.is_some() {
                ui.spinner();
            }
        });
        if let Some(page) = wanted {
            self.turn(page, ui.ctx());
        }
        if let Some(e) = &self.error {
            ui.label(e);
        }
        pictureview::show(ui, &mut self.source, &mut self.view);
    }
}

/// (nombre de pages, image de la page demandée).
#[cfg(windows)]
pub fn pdf_page(path: &Path, page: u32) -> Result<(u32, Pixels), String> {
    use windows::core::HSTRING;
    use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
    use windows::Storage::StorageFile;
    use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};

    let full = std::path::absolute(path).map_err(|e| e.to_string())?;
    let full = HSTRING::from(full.to_string_lossy().replace('/', "\\"));
    let render = || -> windows::core::Result<(u32, Vec<u8>)> {
        let file = StorageFile::GetFileFromPathAsync(&full)?.join()?;
        let document = PdfDocument::LoadFromFileAsync(&file)?.join()?;
        let count = document.PageCount()?;
        let sheet = document.GetPage(page.min(count.saturating_sub(1)))?;
        let stream = InMemoryRandomAccessStream::new()?;
        let options = PdfPageRenderOptions::new()?;
        options.SetDestinationWidth(PAGE_WIDTH)?;
        sheet.RenderWithOptionsToStreamAsync(&stream, &options)?.join()?;
        let size = stream.Size()? as u32;
        let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
        reader.LoadAsync(size)?.join()?;
        let mut bytes = vec![0u8; size as usize];
        reader.ReadBytes(&mut bytes)?;
        Ok((count, bytes))
    };
    let (count, bytes) = render().map_err(|e| tf!("PDF illisible (protégé par mot de passe ?) : {}", e.message()))?;
    let image = image::load_from_memory(&bytes).map_err(|e| e.to_string())?.to_rgba8();
    Ok((count, (image.width() as usize, image.height() as usize, image.into_raw())))
}

#[cfg(not(windows))]
pub fn pdf_page(_: &Path, _: u32) -> Result<(u32, Pixels), String> {
    Err(tr("Aperçu PDF disponible seulement sous Windows").into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un vrai PDF de deux pages, dessiné par Windows.
    #[cfg(windows)]
    #[test]
    fn windows_draws_pdf_pages() {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] >>",
        ];
        let mut pdf = String::from("%PDF-1.4\n");
        let mut offsets = Vec::new();
        for (i, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.push_str(&format!("{} 0 obj\n{body}\nendobj\n", i + 1));
        }
        let table = pdf.len();
        pdf.push_str(&format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1));
        for o in offsets {
            pdf.push_str(&format!("{o:010} 00000 n \n"));
        }
        pdf.push_str(&format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n", objects.len() + 1));
        let root = crate::archive::temp_dir("pdf").unwrap();
        let file = root.join("deux pages.pdf");
        std::fs::write(&file, pdf).unwrap();
        let (count, first) = pdf_page(&file, 0).unwrap();
        assert_eq!(count, 2);
        assert!(first.1 > first.0, "première page en hauteur");
        let (_, second) = pdf_page(&file, 1).unwrap();
        assert!(second.0 > second.1, "seconde page en largeur");
        std::fs::remove_dir_all(root).unwrap();
    }
}
