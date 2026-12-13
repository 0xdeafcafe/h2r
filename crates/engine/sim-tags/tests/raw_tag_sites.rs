//! The raw-read ratchet (docs/engine/sim-tags/tag-store.md, "Ratchet"):
//! `raw-tag-sites.toml` bounds the lines per crate that call `tag_data(`.
//! Read a tag through the typed store instead, and lower its line.

// The tag definitions for these tests (`tags::defs::install`).
tag_defs_data::install_for_tests!();

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// The `[sites]` table, as `(crate, allowed)`.
fn allowed() -> BTreeMap<String, usize> {
    let mut in_table = false;
    let mut out = BTreeMap::new();
    for line in include_str!("../raw-tag-sites.toml")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        if line.starts_with('[') {
            in_table = line == "[sites]";
        } else if in_table {
            let (name, n) = line.split_once('=').expect("crate = number");
            out.insert(name.trim().to_owned(), n.trim().parse().expect("a count"));
        }
    }
    out
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// A test of the raw accessor itself is not a runtime read. Only exempt a
/// separate tests.rs if its parent actually gates that module on cfg(test).
fn test_module(path: &Path) -> bool {
    if !path.ends_with("tests.rs") {
        return false;
    }
    let Some(dir) = path.parent() else { return false };
    [dir.with_extension("rs"), dir.join("mod.rs"), dir.join("lib.rs")]
        .iter()
        .filter_map(|p| fs::read_to_string(p).ok())
        .any(|parent| parent.contains("#[cfg(test)]\nmod tests;"))
}

/// Runtime lines that call `tag_data(`, excluding definitions and comments.
fn sites(src: &Path) -> usize {
    let mut files = Vec::new();
    rust_files(src, &mut files);
    files
        .iter()
        .filter(|f| !test_module(f))
        .filter_map(|f| fs::read_to_string(f).ok())
        .flat_map(|t| t.lines().map(str::to_owned).collect::<Vec<_>>())
        .filter(|l| {
            let l = l.trim_start();
            l.contains("tag_data(") && !l.contains("fn tag_data") && !l.starts_with("//")
        })
        .count()
}

#[test]
fn raw_tag_reads_do_not_grow() {
    let allowed = allowed();
    let rewrites = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut seen = BTreeMap::new();
    for e in fs::read_dir(&rewrites).expect("crates/engine").flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name == "sim-tags" {
            continue;
        }
        let n = sites(&e.path().join("src"));
        if n > 0 {
            seen.insert(name, n);
        }
    }
    for (name, n) in &seen {
        let Some(max) = allowed.get(name) else {
            panic!("{name}: {n} raw tag_data reads, raw-tag-sites.toml has no line for it");
        };
        assert!(n <= max, "{name}: {n} raw tag_data reads, raw-tag-sites.toml allows {max}");
    }
    for name in allowed.keys() {
        assert!(
            seen.contains_key(name),
            "{name} has no raw tag_data reads left: delete its line in raw-tag-sites.toml"
        );
    }
}
