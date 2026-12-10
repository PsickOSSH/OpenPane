//! Empreintes de fichiers : MD5, SHA-1, SHA-256, SHA-512 et CRC32, en une seule lecture.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use md5::Md5;
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha512};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Algorithm {
    Md5,
    Sha1,
    Sha256,
    Sha512,
    Crc32,
}

impl Algorithm {
    pub const ALL: [Algorithm; 5] =
        [Algorithm::Md5, Algorithm::Sha1, Algorithm::Sha256, Algorithm::Sha512, Algorithm::Crc32];

    pub fn name(self) -> &'static str {
        match self {
            Algorithm::Md5 => "MD5",
            Algorithm::Sha1 => "SHA-1",
            Algorithm::Sha256 => "SHA-256",
            Algorithm::Sha512 => "SHA-512",
            Algorithm::Crc32 => "CRC32",
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Calcule les empreintes demandées ; `step` reçoit les octets lus et rend faux pour arrêter.
pub fn hash_file(
    path: &Path,
    wanted: &[Algorithm],
    step: &mut dyn FnMut(u64) -> bool,
) -> io::Result<Option<Vec<(Algorithm, String)>>> {
    let mut input = File::open(path)?;
    let has = |a: Algorithm| wanted.contains(&a);
    let (mut md5, mut sha1, mut sha256, mut sha512) = (Md5::new(), Sha1::new(), Sha256::new(), Sha512::new());
    let mut crc = crc32fast::Hasher::new();
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        let n = input.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        let chunk = &buffer[..n];
        if has(Algorithm::Md5) {
            md5.update(chunk);
        }
        if has(Algorithm::Sha1) {
            sha1.update(chunk);
        }
        if has(Algorithm::Sha256) {
            sha256.update(chunk);
        }
        if has(Algorithm::Sha512) {
            sha512.update(chunk);
        }
        if has(Algorithm::Crc32) {
            crc.update(chunk);
        }
        if !step(n as u64) {
            return Ok(None);
        }
    }
    let mut out = Vec::new();
    for a in wanted {
        let text = match a {
            Algorithm::Md5 => hex(&md5.clone().finalize()),
            Algorithm::Sha1 => hex(&sha1.clone().finalize()),
            Algorithm::Sha256 => hex(&sha256.clone().finalize()),
            Algorithm::Sha512 => hex(&sha512.clone().finalize()),
            Algorithm::Crc32 => format!("{:08x}", crc.clone().finalize()),
        };
        out.push((*a, text));
    }
    Ok(Some(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_values() {
        let path = std::env::temp_dir().join(format!("openpane-hash-{}.txt", std::process::id()));
        std::fs::write(&path, "abc").unwrap();
        let all = hash_file(&path, &Algorithm::ALL, &mut |_| true).unwrap().unwrap();
        let get = |a: Algorithm| all.iter().find(|(x, _)| *x == a).unwrap().1.clone();
        assert_eq!(get(Algorithm::Md5), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(get(Algorithm::Sha1), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(get(Algorithm::Sha256), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert!(get(Algorithm::Sha512).starts_with("ddaf35a193617aba"));
        std::fs::write(&path, "123456789").unwrap();
        let crc = hash_file(&path, &[Algorithm::Crc32], &mut |_| true).unwrap().unwrap();
        assert_eq!(crc[0].1, "cbf43926");
        // Un arrêt demandé en cours de route ne donne aucune empreinte.
        assert!(hash_file(&path, &[Algorithm::Md5], &mut |_| false).unwrap().is_none());
        std::fs::remove_file(path).unwrap();
    }
}
