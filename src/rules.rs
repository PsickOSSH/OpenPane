//! Règles de calcul (voir MECHANICS.md) : tailles, dates, jokers, tri, renommage.

use crate::i18n::tr;
use std::cmp::Ordering;
use std::time::SystemTime;

use chrono::{DateTime, Local};
use regex::{Regex, RegexBuilder};

pub const SIZE_BASE: u64 = 1024;
/// Au-delà de 1000 unités on passe à l'unité suivante (sauf octets → Ko à 1024).
pub const SIZE_STEP_UP: u64 = 1000;

/// Quotient avec décimales automatiques : < 10 → 2, < 100 → 1, sinon 0 ;
/// arrondi au demi supérieur, partie décimale nulle omise.
pub fn divide_to_string(value: u64, divisor: u64) -> String {
    let decimals_for = |w: u64| -> u32 {
        if w < 10 {
            2
        } else if w < 100 {
            1
        } else {
            0
        }
    };
    let mut whole = value / divisor;
    let mut decimals = decimals_for(whole);
    let rest = (value % divisor) as u128;
    let scale = 10u128.pow(decimals);
    let mut frac = rest * scale / divisor as u128;
    let remainder = rest * scale - frac * divisor as u128;
    if remainder >= (divisor / 2) as u128 {
        frac += 1;
        if frac >= scale {
            whole += 1;
            decimals = decimals_for(whole);
            frac = 0;
        }
    }
    let whole_s = group_digits(whole);
    if decimals > 0 && frac != 0 {
        format!("{whole_s},{:0width$}", frac, width = decimals as usize)
    } else {
        whole_s
    }
}

pub fn group_digits(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push('\u{00a0}');
        }
        out.push(c);
    }
    out
}

pub fn format_size(bytes: u64) -> String {
    if bytes < SIZE_BASE {
        let unit = if bytes == 1 { tr("octet") } else { tr("octets") };
        return format!("{bytes} {unit}");
    }
    let units = [tr("Ko"), tr("Mo"), tr("Go"), tr("To"), tr("Po")];
    let mut idx = 0;
    let mut divisor = SIZE_BASE;
    while idx + 1 < units.len() && bytes >= SIZE_STEP_UP * divisor {
        divisor *= SIZE_BASE;
        idx += 1;
    }
    format!("{} {}", divide_to_string(bytes, divisor), units[idx])
}

pub fn format_date(t: Option<SystemTime>) -> String {
    let Some(t) = t else { return String::new() };
    let d: DateTime<Local> = t.into();
    let today = Local::now().date_naive();
    let day = d.date_naive();
    let label = if day == today {
        tr("Aujourd'hui").to_string()
    } else if Some(day) == today.pred_opt() {
        tr("Hier").to_string()
    } else {
        d.format("%d/%m/%Y").to_string()
    };
    format!("{label}  {}", d.format("%H:%M"))
}

/// Nom de dossier daté : modèle « {date|yyyy-MM-dd} {time|HH-mm-ss} ».
pub fn dated_folder_name() -> String {
    Local::now().format("%Y-%m-%d %H-%M-%S").to_string()
}

/// « jpg png;gif » (extensions de 3 lettres) devient « *.(jpg|png|gif) ».
pub fn expand_extension_list(pattern: &str) -> Option<String> {
    let tokens: Vec<&str> = pattern.split([' ', ',', ';']).collect();
    if tokens.len() < 2 {
        return None;
    }
    let mut exts = Vec::new();
    for t in tokens {
        let t = t.strip_prefix('.').unwrap_or(t);
        if t.chars().count() != 3 || t.contains(['*', '?', '(', ')', '|']) {
            return None;
        }
        exts.push(t);
    }
    Some(format!("*.({})", exts.join("|")))
}

fn wildcard_to_regex(pattern: &str, captures: bool) -> String {
    let mut re = String::from("^");
    let mut depth = 0;
    for c in pattern.chars() {
        match c {
            '*' => re.push_str(if captures { "(.*?)" } else { ".*" }),
            '?' => re.push_str(if captures { "(.)" } else { "." }),
            '(' if !captures => {
                depth += 1;
                re.push_str("(?:");
            }
            ')' if !captures && depth > 0 => {
                depth -= 1;
                re.push(')');
            }
            '|' if !captures && depth > 0 => re.push('|'),
            _ => re.push_str(&regex::escape(&c.to_string())),
        }
    }
    for _ in 0..depth {
        re.push(')');
    }
    re.push('$');
    re
}

/// Filtre de noms : jokers `*` `?` `(a|b)` ; sans joker, recherche partielle.
pub struct Matcher(Option<Regex>);

impl Matcher {
    pub fn new(pattern: &str) -> Matcher {
        let pattern = pattern.trim();
        if pattern.is_empty() {
            return Matcher(None);
        }
        let expanded = expand_extension_list(pattern).unwrap_or_else(|| pattern.to_string());
        let source = if expanded.contains(['*', '?', '|']) {
            wildcard_to_regex(&expanded, false)
        } else {
            regex::escape(&expanded)
        };
        Matcher(RegexBuilder::new(&source).case_insensitive(true).build().ok())
    }

    pub fn matches(&self, name: &str) -> bool {
        self.0.as_ref().is_none_or(|r| r.is_match(name))
    }
}

/// Même comparaison que l'original : CompareStringW, locale utilisateur,
/// SORT_STRINGSORT + ignorer la casse ; les chiffres comme des nombres en option.
#[cfg(windows)]
pub fn compare_names(a: &str, b: &str, numeric: bool) -> Ordering {
    use windows_sys::Win32::Globalization::CompareStringW;
    const LOCALE_USER_DEFAULT: u32 = 0x400;
    const NORM_IGNORECASE: u32 = 0x1;
    const SORT_DIGITSASNUMBERS: u32 = 0x8;
    const SORT_STRINGSORT: u32 = 0x1000;
    let wa: Vec<u16> = a.encode_utf16().collect();
    let wb: Vec<u16> = b.encode_utf16().collect();
    let mut flags = NORM_IGNORECASE | SORT_STRINGSORT;
    if numeric {
        flags |= SORT_DIGITSASNUMBERS;
    }
    // SAFETY: les deux tampons sont valides et leurs longueurs sont exactes.
    let r = unsafe {
        CompareStringW(LOCALE_USER_DEFAULT, flags, wa.as_ptr(), wa.len() as i32, wb.as_ptr(), wb.len() as i32)
    };
    match r {
        1 => Ordering::Less,
        3 => Ordering::Greater,
        _ => Ordering::Equal,
    }
}

#[cfg(not(windows))]
pub fn compare_names(a: &str, b: &str, _numeric: bool) -> Ordering {
    a.to_lowercase().cmp(&b.to_lowercase())
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RenameMode {
    Wildcard,
    FindReplace,
    Regex,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CaseMode {
    Keep,
    Upper,
    Lower,
    FirstWord,
    AllWords,
    ExtUpper,
    ExtLower,
}

impl CaseMode {
    pub const ALL: [(CaseMode, &'static str); 7] = [
        (CaseMode::Keep, "Ne pas changer"),
        (CaseMode::Upper, "MAJUSCULES"),
        (CaseMode::Lower, "minuscules"),
        (CaseMode::FirstWord, "Première lettre en majuscule"),
        (CaseMode::AllWords, "Chaque Mot En Majuscule"),
        (CaseMode::ExtUpper, "Extension en MAJUSCULES"),
        (CaseMode::ExtLower, "extension en minuscules"),
    ];
}

#[derive(Clone)]
pub struct RenameSpec {
    pub mode: RenameMode,
    pub old: String,
    pub new: String,
    pub match_case: bool,
    pub ignore_ext: bool,
    pub case: CaseMode,
    pub numbering: bool,
    /// Le nombre de chiffres saisis fixe la largeur (« 001 » → 3).
    pub start: String,
    pub step: i64,
}

impl Default for RenameSpec {
    fn default() -> Self {
        RenameSpec {
            mode: RenameMode::Wildcard,
            old: "*".into(),
            new: "*".into(),
            match_case: false,
            ignore_ext: true,
            case: CaseMode::Keep,
            numbering: false,
            start: "001".into(),
            step: 1,
        }
    }
}

pub fn split_ext(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    }
}

fn title_words(s: &str, every_word: bool) -> String {
    let mut out = String::new();
    let mut start = true;
    let mut done = false;
    for c in s.chars() {
        if c.is_alphanumeric() {
            if start && (every_word || !done) {
                out.extend(c.to_uppercase());
                done = true;
            } else {
                out.extend(c.to_lowercase());
            }
            start = false;
        } else {
            start = c != '\'';
            out.push(c);
        }
    }
    out
}

/// Nouveau nom pour le fichier numéro `index` de la sélection.
pub fn rename_one(spec: &RenameSpec, name: &str, index: usize, is_dir: bool) -> Result<String, String> {
    let (stem, ext) = if spec.ignore_ext && !is_dir { split_ext(name) } else { (name, "") };
    let build = |p: &str| {
        RegexBuilder::new(p)
            .case_insensitive(!spec.match_case)
            .build()
            .map_err(|_| tr("Expression invalide").to_string())
    };
    let mut result = match spec.mode {
        RenameMode::Wildcard => {
            let old = if spec.old.is_empty() { "*" } else { &spec.old };
            // Un « * » final capture tout le reste.
            let source = wildcard_to_regex(old, true);
            match build(&source)?.captures(stem) {
                Some(caps) => {
                    let new = if spec.new.is_empty() { "*" } else { &spec.new };
                    let mut group = 1;
                    let mut out = String::new();
                    for c in new.chars() {
                        if c == '*' || c == '?' {
                            if let Some(m) = caps.get(group) {
                                out.push_str(m.as_str());
                            }
                            group += 1;
                        } else {
                            out.push(c);
                        }
                    }
                    out
                }
                None => return Ok(name.to_string()),
            }
        }
        RenameMode::FindReplace => {
            if spec.old.is_empty() {
                stem.to_string()
            } else {
                let re = build(&regex::escape(&spec.old))?;
                re.replace_all(stem, regex::NoExpand(&spec.new)).into_owned()
            }
        }
        RenameMode::Regex => {
            if spec.old.is_empty() {
                stem.to_string()
            } else {
                // Accepte « \1 » comme « $1 ».
                let repl = Regex::new(r"\\(\d)").unwrap().replace_all(&spec.new, "$${$1}").into_owned();
                build(&spec.old)?.replace(stem, repl.as_str()).into_owned()
            }
        }
    };
    let mut ext = ext.to_string();
    match spec.case {
        CaseMode::Keep => {}
        CaseMode::Upper => {
            result = result.to_uppercase();
            ext = ext.to_uppercase();
        }
        CaseMode::Lower => {
            result = result.to_lowercase();
            ext = ext.to_lowercase();
        }
        CaseMode::FirstWord => result = title_words(&result, false),
        CaseMode::AllWords => result = title_words(&result, true),
        CaseMode::ExtUpper | CaseMode::ExtLower => {
            if ext.is_empty() && !is_dir {
                let (s, e) = split_ext(&result);
                ext = e.to_string();
                result = s.to_string();
            }
            ext = if spec.case == CaseMode::ExtUpper { ext.to_uppercase() } else { ext.to_lowercase() };
        }
    }
    if spec.numbering {
        let start: i64 = spec.start.trim().parse().map_err(|_| tr("Numéro de départ invalide").to_string())?;
        let width = spec.start.trim().len();
        let n = start.saturating_add(spec.step.saturating_mul(index as i64));
        let number = format!("{n:0width$}");
        if result.contains('#') {
            result = result.replace('#', &number);
        } else {
            result.push_str(&number);
        }
    }
    result.push_str(&ext);
    validate_name(&result)?;
    Ok(result)
}

pub fn validate_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name == "." || name == ".." {
        return Err(tr("Nom vide ou réservé").into());
    }
    if name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) {
        return Err(tr("Caractère interdit dans le nom").into());
    }
    if name.ends_with('.') || name.ends_with(' ') {
        return Err(tr("Le nom ne peut pas finir par un point ou un espace").into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(format_size(0), "0 octets");
        assert_eq!(format_size(1023), "1023 octets");
        assert_eq!(format_size(12288), "12 Ko");
        assert_eq!(format_size(1536), "1,50 Ko");
        assert_eq!(format_size(1000 * 1024), "0,98 Mo");
        assert_eq!(format_size(150 * 1024 * 1024 + 700_000), "151 Mo");
    }

    #[test]
    fn wildcards() {
        assert!(Matcher::new("jpg png").matches("a.PNG"));
        assert!(!Matcher::new("jpg png").matches("a.txt"));
        assert!(Matcher::new("*.txt").matches("a.txt"));
        assert!(Matcher::new("rap").matches("Rapport.doc"));
    }

    #[test]
    fn renaming() {
        let mut s = RenameSpec { old: "img_*".into(), new: "photo-*".into(), ..Default::default() };
        assert_eq!(rename_one(&s, "img_12.jpg", 0, false).unwrap(), "photo-12.jpg");
        s = RenameSpec { numbering: true, new: "fichier #".into(), ..Default::default() };
        assert_eq!(rename_one(&s, "a.txt", 1, false).unwrap(), "fichier 002.txt");
        s = RenameSpec { mode: RenameMode::Regex, old: r"(\d+)-(\w+)".into(), new: r"\2_\1".into(), ..Default::default() };
        assert_eq!(rename_one(&s, "12-ab.txt", 0, false).unwrap(), "ab_12.txt");
    }
}
