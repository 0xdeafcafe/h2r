//! The `.h2pkg` archive (docs/tools/workspace/tag-workspace.md, "Packages"): one
//! package folder as one file, to send to a friend and drop on Studio. Text
//! and our own sources only: the package's `package.toml`, `package.lock`,
//! `patches.yaml` and the files its manifest names. A package never holds
//! disc bytes, so none of the forbidden kinds (`forbidden_name`) go in or
//! come out.
//!
//! ```text
//! H2PKG 1\n
//! file <bytes> <sha256 hex> <path>\n<the bytes>\n      (one per file, path order)
//! ```
//!
//! The reader checks every file against its hash, refuses a path that leaves
//! the package, a path twice, a kind a package may not hold, and a file or an
//! archive over the content store's caps. It reads a whole archive in memory
//! before anything is written.
use std::collections::BTreeMap;

use content_hash::Sha256;

use crate::load::MAX_FILE_BYTES;

/// The first line of an archive.
pub const MAGIC: &str = "H2PKG 1";
/// The archive's extension, without the dot.
pub const EXT: &str = "h2pkg";
/// Files in one archive.
pub const MAX_FILES: usize = 4096;
/// Bytes in one archive.
pub const MAX_BYTES: u64 = 256 << 20;

/// A path inside a package: relative, no `..`, no backslash, no empty part.
pub fn safe_path(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains(['\\', '\n', '\0', ':'])
        && path.split('/').all(|p| !p.is_empty() && p != "." && p != "..")
}

/// Why a file may not be in a package, when it may not (by its name, as
/// `forbidden_files` says for a folder).
pub fn forbidden_name(path: &str) -> Option<&'static str> {
    let lower = path.to_ascii_lowercase();
    for part in lower.split('/').take(lower.matches('/').count()) {
        if matches!(part, "dataset" | "datasets" | "voice-dataset" | "weights") {
            return Some("a voice dataset or model weights folder");
        }
    }
    match lower.rsplit_once('.').map(|(_, x)| x) {
        Some("map") => Some("a cache map"),
        Some("h2tag") => Some("a .h2tag bundle"),
        Some("xbe" | "iso" | "xiso") => Some("disc files"),
        Some("safetensors" | "ckpt" | "pt" | "pth") => Some("model weights"),
        Some("h2lm") => Some("a lightmap bundle (each machine bakes its own from the recipe)"),
        Some("h2gi") => Some("a light transport cache (each machine bakes its own)"),
        Some("h2lb") => Some("a live sun bounce file (each machine bakes its own)"),
        _ => None,
    }
}

/// How much of a file's start says that it is [`model_weights`].
pub const WEIGHTS_HEAD: usize = 64 << 10;

/// Whether `start`, the first bytes of a file, is the head of model weights
/// (safetensors), whatever the file is called: a voice that learnt from the
/// disc stays on the computer it learnt on.
pub fn model_weights(start: &[u8]) -> bool {
    let Some((long, head)) = start.split_first_chunk::<8>() else { return false };
    let head = &head[..head.len().min(WEIGHTS_HEAD)];
    u64::from_le_bytes(*long) <= 100 << 20
        && head.first() == Some(&b'{')
        && head.windows(DATA_OFFSETS.len()).any(|w| w == DATA_OFFSETS)
}

/// What every tensor has in the head of such a file.
const DATA_OFFSETS: &[u8] = b"\"data_offsets\"";

/// `files` as an archive. A path that is unsafe or forbidden is refused by
/// name, and model weights by what is in them.
pub fn pack(files: &BTreeMap<String, Vec<u8>>) -> Result<Vec<u8>, String> {
    let mut out = format!("{MAGIC}\n").into_bytes();
    for (path, bytes) in files {
        if !safe_path(path) {
            return Err(format!("{path:?} is not a path inside the package"));
        }
        if let Some(what) = forbidden_name(path) {
            return Err(format!("{path}: {what}"));
        }
        if model_weights(bytes) {
            return Err(format!("{path}: model weights"));
        }
        out.extend(format!("file {} {} {path}\n", bytes.len(), Sha256::of(bytes)).as_bytes());
        out.extend(bytes);
        out.push(b'\n');
    }
    Ok(out)
}

/// The line at `at` without its newline; `at` moves past it.
fn line<'a>(data: &'a [u8], at: &mut usize) -> Option<&'a [u8]> {
    let rest = data.get(*at..)?;
    let n = rest.iter().position(|b| *b == b'\n')?;
    *at += n + 1;
    Some(&rest[..n])
}

/// The files of an archive, each checked.
pub fn unpack(data: &[u8]) -> Result<BTreeMap<String, Vec<u8>>, String> {
    if data.len() as u64 > MAX_BYTES {
        return Err(format!("the archive is over {} MB", MAX_BYTES >> 20));
    }
    let mut at = 0usize;
    match line(data, &mut at) {
        Some(m) if m == MAGIC.as_bytes() => {}
        _ => return Err(format!("not a .h2pkg archive (it starts with {MAGIC:?})")),
    }
    let mut out = BTreeMap::new();
    while at < data.len() {
        let head = line(data, &mut at).ok_or("the archive ends inside a file header")?;
        let head = std::str::from_utf8(head).map_err(|_| "a file header is not text")?;
        let mut parts = head.splitn(4, ' ');
        let (Some("file"), Some(len), Some(hash), Some(path)) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(format!("a file header reads wrong: {head:?}"));
        };
        let len: usize = len.parse().map_err(|_| format!("{path}: the length {len:?} is not a number"))?;
        if len as u64 > MAX_FILE_BYTES {
            return Err(format!("{path}: over the {} MB file cap", MAX_FILE_BYTES >> 20));
        }
        if !safe_path(path) {
            return Err(format!("{path:?} is not a path inside the package"));
        }
        if let Some(what) = forbidden_name(path) {
            return Err(format!("{path}: {what}"));
        }
        let end = at.checked_add(len).filter(|e| *e < data.len()).ok_or_else(|| format!("{path}: the archive ends inside the file"))?;
        let bytes = &data[at..end];
        if model_weights(bytes) {
            return Err(format!("{path}: model weights"));
        }
        if data[end] != b'\n' {
            return Err(format!("{path}: the file is not the length its header says"));
        }
        if Sha256::of(bytes).to_string() != hash {
            return Err(format!("{path}: the bytes do not match the hash the archive names"));
        }
        if out.insert(path.to_owned(), bytes.to_vec()).is_some() {
            return Err(format!("{path}: the archive holds it twice"));
        }
        if out.len() > MAX_FILES {
            return Err(format!("the archive holds over {MAX_FILES} files"));
        }
        at = end + 1;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files() -> BTreeMap<String, Vec<u8>> {
        BTreeMap::from([
            ("package.toml".to_owned(), b"[package]\nid = \"x\"\n".to_vec()),
            ("patches.yaml".to_owned(), b"- id: p-0001\n".to_vec()),
            ("sources/empty.txt".to_owned(), Vec::new()),
            ("sources/bin.png".to_owned(), vec![0, 10, 255, 10, 0]),
        ])
    }

    #[test]
    fn an_archive_round_trips_every_file_byte_for_byte() {
        let packed = pack(&files()).unwrap();
        assert!(packed.starts_with(b"H2PKG 1\n"));
        assert_eq!(unpack(&packed).unwrap(), files());
    }

    #[test]
    fn a_changed_byte_is_refused_by_its_hash() {
        let mut packed = pack(&files()).unwrap();
        let at = packed.windows(5).position(|w| w == [0, 10, 255, 10, 0]).unwrap();
        packed[at + 2] = 1;
        let e = unpack(&packed).unwrap_err();
        assert!(e.contains("sources/bin.png") && e.contains("hash"), "{e}");
    }

    #[test]
    fn a_path_out_of_the_package_or_a_forbidden_kind_is_refused_both_ways() {
        for bad in ["../x.txt", "/abs", "a//b", "a\\b", ""] {
            let one = BTreeMap::from([(bad.to_owned(), vec![1])]);
            assert!(pack(&one).is_err(), "{bad:?}");
        }
        for bad in ["lockout.map", "x.h2tag", "disc.iso", "w.safetensors", "weights/x.txt", "lightmaps/a.h2lm", "transport.h2gi", "lightmaps/a.h2lb"] {
            let one = BTreeMap::from([(bad.to_owned(), vec![1])]);
            assert!(pack(&one).is_err(), "{bad:?}");
        }
        // Weights are refused under any name, and what only looks like them is not.
        let head = br#"{"dit.lora_A.weight":{"dtype":"F32","shape":[1],"data_offsets":[0,4]}}"#;
        let mut weights = (head.len() as u64).to_le_bytes().to_vec();
        weights.extend(head);
        weights.extend([0; 4]);
        for name in ["voice.txt", "sounds/line.wav", "a"] {
            assert!(pack(&BTreeMap::from([(name.to_owned(), weights.clone())])).is_err(), "{name}");
        }
        assert!(!model_weights(head) && !model_weights(b"RIFF") && !model_weights(&[]));
        // The reader refuses what a hand-made archive says.
        let hash = Sha256::of(b"x");
        for path in ["../x", "a.map"] {
            let text = format!("{MAGIC}\nfile 1 {hash} {path}\nx\n");
            assert!(unpack(text.as_bytes()).is_err(), "{path}");
        }
    }

    #[test]
    fn a_file_twice_a_short_file_and_a_wrong_start_are_refused() {
        let hash = Sha256::of(b"x");
        let twice = format!("{MAGIC}\nfile 1 {hash} a\nx\nfile 1 {hash} a\nx\n");
        assert!(unpack(twice.as_bytes()).unwrap_err().contains("twice"));
        let short = format!("{MAGIC}\nfile 9 {hash} a\nx\n");
        assert!(unpack(short.as_bytes()).is_err());
        assert!(unpack(b"PK\x03\x04").unwrap_err().contains("not a .h2pkg"));
        assert!(unpack(b"").is_err());
    }
}
