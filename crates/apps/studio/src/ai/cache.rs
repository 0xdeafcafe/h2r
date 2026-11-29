//! The result cache. An entry is `<root>/cache/<kind>/<key>/`: the output
//! files and, written last, `provenance.json`. A hit costs nothing. The
//! key is the SHA-256 of the provider, model, kind, prompt, seed, params
//! (keys sorted) and the digests of the input files.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::Value;
use sha2::{Digest, Sha256};

use super::provenance::Provenance;
use super::provider::{Kind, Request};

/// The lower-case hex of `bytes`.
pub fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(DIGITS[(b >> 4) as usize] as char);
        s.push(DIGITS[(b & 15) as usize] as char);
    }
    s
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// `v` as text with every object's keys sorted.
pub fn canonical(v: &Value) -> String {
    match v {
        Value::Object(o) => {
            let mut keys: Vec<&String> = o.keys().collect();
            keys.sort();
            let parts: Vec<String> = keys
                .into_iter()
                .map(|k| format!("{}:{}", Value::String(k.clone()), canonical(&o[k])))
                .collect();
            format!("{{{}}}", parts.join(","))
        }
        Value::Array(a) => {
            let parts: Vec<String> = a.iter().map(canonical).collect();
            format!("[{}]", parts.join(","))
        }
        other => other.to_string(),
    }
}

/// The cache key of `req` made with `model` over inputs with `digests`.
pub fn key(req: &Request, model: &str, digests: &[String]) -> String {
    let text = format!(
        "{}\0{}\0{}\0{}\0{:?}\0{}\0{}",
        req.provider,
        model,
        req.kind.name(),
        req.prompt,
        req.seed,
        canonical(&req.params),
        digests.join(",")
    );
    sha256_hex(text.as_bytes())
}

pub fn entry_dir(root: &Path, kind: Kind, key: &str) -> PathBuf {
    root.join("cache").join(kind.name()).join(key)
}

/// A finished entry's record, if the entry is there.
pub fn lookup(root: &Path, kind: Kind, key: &str) -> Option<Provenance> {
    let dir = entry_dir(root, kind, key);
    let text = fs::read_to_string(dir.join("provenance.json")).ok()?;
    let prov = Provenance::from_json(&serde_json::from_str(&text).ok()?)?;
    prov.outputs
        .iter()
        .all(|o| dir.join(o).is_file())
        .then_some(prov)
}

fn dir_size(dir: &Path) -> u64 {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.metadata().ok())
        .filter(|m| m.is_file())
        .map(|m| m.len())
        .sum()
}

/// Removes the oldest finished entries until the cache is at most
/// `cap_bytes`. Entries still being made (`*.tmp-*`) stay.
pub fn evict(root: &Path, cap_bytes: u64) {
    let mut entries: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
    for kind in fs::read_dir(root.join("cache")).into_iter().flatten().flatten() {
        for e in fs::read_dir(kind.path()).into_iter().flatten().flatten() {
            let p = e.path();
            if p.to_string_lossy().contains(".tmp-") {
                continue;
            }
            let Ok(meta) = fs::metadata(p.join("provenance.json")) else {
                continue;
            };
            let when = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            entries.push((when, dir_size(&p), p));
        }
    }
    let mut total: u64 = entries.iter().map(|e| e.1).sum();
    entries.sort();
    for (_, size, path) in entries {
        if total <= cap_bytes {
            break;
        }
        if fs::remove_dir_all(&path).is_ok() {
            total = total.saturating_sub(size);
        }
    }
}
