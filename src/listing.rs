//! Impression ou enregistrement de la liste d'un dossier : texte, CSV ou page web.

use crate::i18n::tr;
use crate::fs::Entry;
use crate::rules::{format_date, format_size};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    Csv,
    Html,
}

fn html(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Une cellule CSV : entre guillemets si besoin. Un texte commençant par =, +, - ou @
/// serait pris pour une formule par un tableur : on le neutralise.
fn csv(text: &str) -> String {
    let safe = if text.starts_with(['=', '+', '-', '@']) { format!("'{text}") } else { text.to_string() };
    if safe.contains([';', '"', '\n', '\r']) {
        format!("\"{}\"", safe.replace('"', "\"\""))
    } else {
        safe
    }
}

fn row(e: &Entry) -> [String; 4] {
    [
        e.name.clone(),
        if e.is_dir { String::new() } else { format_size(e.size) },
        e.type_name(),
        format_date(e.modified),
    ]
}

/// `print` ajoute à la page web la demande d'impression au chargement.
pub fn render(title: &str, entries: &[Entry], kind: Kind, print: bool) -> String {
    let head = [tr("Nom"), tr("Taille"), tr("Type"), tr("Modifié")];
    let rows: Vec<[String; 4]> = entries.iter().map(row).collect();
    let files = entries.iter().filter(|e| !e.is_dir).count();
    let total: u64 = entries.iter().filter(|e| !e.is_dir).map(|e| e.size).sum();
    let summary = tf!("{} dossier(s), {files} fichier(s), {}", entries.len() - files, format_size(total));
    match kind {
        Kind::Text => {
            let width: Vec<usize> = (0..4)
                .map(|c| rows.iter().map(|r| r[c].chars().count()).chain([head[c].chars().count()]).max().unwrap_or(0))
                .collect();
            let line = |cells: &[String; 4]| {
                (0..4).map(|c| format!("{:<w$}", cells[c], w = width[c])).collect::<Vec<_>>().join("  ").trim_end().to_string()
            };
            let mut out = format!("{title}\r\n{summary}\r\n\r\n{}\r\n", line(&head.map(String::from)));
            for r in &rows {
                out.push_str(&line(r));
                out.push_str("\r\n");
            }
            out
        }
        Kind::Csv => {
            // Le BOM permet à Excel de lire correctement les accents.
            let mut out = String::from("\u{feff}");
            out.push_str(&head.join(";"));
            out.push_str("\r\n");
            for r in &rows {
                out.push_str(&r.iter().map(|c| csv(c)).collect::<Vec<_>>().join(";"));
                out.push_str("\r\n");
            }
            out
        }
        Kind::Html => {
            let mut out = format!(
                "<!DOCTYPE html><html lang=\"fr\"><head><meta charset=\"utf-8\"><title>{t}</title><style>\
                 body{{font:13px Segoe UI,sans-serif;margin:24px}}table{{border-collapse:collapse;width:100%}}\
                 td,th{{border-bottom:1px solid #ccc;padding:3px 8px;text-align:left}}td:nth-child(2){{text-align:right}}\
                 </style></head><body><h2>{t}</h2><p>{s}</p><table><tr>",
                t = html(title),
                s = html(&summary)
            );
            for h in head {
                out.push_str(&format!("<th>{h}</th>"));
            }
            out.push_str("</tr>");
            for r in &rows {
                out.push_str("<tr>");
                for c in r {
                    out.push_str(&format!("<td>{}</td>", html(c)));
                }
                out.push_str("</tr>");
            }
            out.push_str("</table>");
            if print {
                out.push_str("<script>window.onload=function(){window.print()}</script>");
            }
            out.push_str("</body></html>");
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, size: u64) -> Entry {
        Entry {
            name: name.into(),
            path: name.into(),
            is_dir: false,
            is_link: false,
            size,
            modified: None,
            created: None,
            accessed: None,
            attrs: 0,
            hidden: false,
            system: false,
        }
    }

    #[test]
    fn exports_are_safe() {
        let list = [entry("=cmd|' /C calc'!A0", 12), entry("a;b \"c\".txt", 2048), entry("<b>.txt", 0)];
        let csv_text = render("Dossier", &list, Kind::Csv, false);
        assert!(csv_text.contains("'=cmd"));
        assert!(csv_text.contains("\"a;b \"\"c\"\".txt\""));
        let page = render("A & B", &list, Kind::Html, true);
        assert!(page.contains("&lt;b&gt;.txt") && page.contains("A &amp; B") && page.contains("window.print()"));
        assert!(!render("x", &list, Kind::Html, false).contains("window.print"));
        let text = render("Dossier", &list, Kind::Text, false);
        assert!(text.lines().count() >= 6 && text.contains("2 Ko"));
    }
}
