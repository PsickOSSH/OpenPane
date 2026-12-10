//! Recherche instantanée : on interroge l'index que Windows tient déjà à jour, au lieu de
//! parcourir les dossiers un par un. L'index ne couvre pas forcément tout le disque : quand il
//! ne trouve rien, la recherche ordinaire prend le relais.

use std::path::Path;
use std::process::Command;

use crate::fs::Entry;

const LIMIT: usize = 500;

/// Le texte cherché sous la forme que l'index attend ; `None` si l'index ne sait pas le traiter
/// (plusieurs mots, liste…). Sans « * », on cherche les noms qui contiennent le texte.
pub fn pattern(term: &str) -> Option<String> {
    let term = term.trim();
    if term.is_empty() || term.contains([' ', ',', ';', '|']) || term.chars().any(char::is_control) {
        return None;
    }
    let wildcards = term.contains(['*', '?']);
    let mut out = String::new();
    for c in term.chars() {
        match c {
            '*' => out.push('%'),
            '?' => out.push('_'),
            // Ces signes ont un sens pour l'index : pris tels quels.
            '[' | '%' | '_' => {
                out.push('[');
                out.push(c);
                out.push(']');
            }
            _ => out.push(c),
        }
    }
    Some(if wildcards { out } else { format!("%{out}%") })
}

/// La requête est fixe ; ce que la personne a tapé passe par des variables et ses apostrophes
/// sont doublées.
const SCRIPT: &str = "$ErrorActionPreference='Stop'; [Console]::OutputEncoding=[Text.Encoding]::UTF8; \
$name = $env:OPENPANE_NAME.Replace(\"'\", \"''\"); $scope = $env:OPENPANE_SCOPE.Replace(\"'\", \"''\"); \
$db = New-Object -ComObject ADODB.Connection; \
$db.Open(\"Provider=Search.CollatorDSO;Extended Properties='Application=Windows';\"); \
$rows = $db.Execute(\"SELECT TOP 500 System.ItemUrl FROM SYSTEMINDEX WHERE SCOPE='file:$scope' AND System.FileName LIKE '$name'\"); \
while (-not $rows.EOF) { $rows.Fields.Item(0).Value; $rows.MoveNext() }";

/// « file:C:/Users/x » → « C:\Users\x ». On prend cette adresse et pas le chemin affiché par
/// Windows, qui traduit les noms (« Utilisateurs » au lieu de « Users »).
fn path_of(url: &str) -> Option<String> {
    let rest = url.trim_start_matches('\u{feff}').trim().strip_prefix("file:")?;
    Some(rest.replace('/', "\\"))
}

/// Fichiers trouvés par l'index sous `root` ; `None` si l'index ne peut pas répondre ou ne
/// trouve rien.
pub fn search(root: &Path, term: &str, show_hidden: bool) -> Option<Vec<Entry>> {
    if !cfg!(windows) || !root.is_dir() {
        return None;
    }
    let name = pattern(term)?;
    let mut command = Command::new("powershell.exe");
    command
        .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
        .env("OPENPANE_NAME", name)
        .env("OPENPANE_SCOPE", root.display().to_string().replace('\\', "/"));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // sans fenêtre
    }
    let out = command.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let found: Vec<Entry> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .take(LIMIT)
        .filter_map(|line| Entry::stat(Path::new(&path_of(line)?)))
        .filter(|e| show_hidden || !e.hidden)
        .collect();
    (!found.is_empty()).then_some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_typed_becomes_a_pattern() {
        assert_eq!(pattern("photo").as_deref(), Some("%photo%"));
        assert_eq!(pattern("*.txt").as_deref(), Some("%.txt"));
        assert_eq!(pattern("a_b?").as_deref(), Some("a[_]b_"));
        assert_eq!(pattern("l'été").as_deref(), Some("%l'été%"));
        assert_eq!(pattern("deux mots"), None);
        assert_eq!(pattern(""), None);
    }

    #[test]
    fn real_paths_from_the_index() {
        assert_eq!(path_of("file:C:/Users/x/a b.txt").as_deref(), Some("C:\\Users\\x\\a b.txt"));
        assert_eq!(path_of("mapi://boite/message"), None);
    }

    /// Lecture seule de l'index de la machine : `cargo test real_index -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real_index() {
        let home = crate::fs::home_dir();
        for term in ["*.png", "*.txt", "photo", "l'apostrophe"] {
            let start = std::time::Instant::now();
            let found = search(&home, term, false);
            println!("{term} : {:?} résultat(s) en {:.0?}", found.map(|f| f.len()), start.elapsed());
        }
    }
}
