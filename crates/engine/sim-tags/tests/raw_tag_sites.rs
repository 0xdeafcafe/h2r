//! The engine's tag reads use the typed store or live tag views
//! (docs/engine/sim-tags/tag-store.md, "Ratchet").

// The tag definitions for these tests (`tags::defs::install`).
tag_defs_data::install_for_tests!();

use std::fs;
use std::path::Path;

fn find_raw_reads(dir: &Path, sites: &mut Vec<String>) {
    for entry in fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
        let path = entry.unwrap().path();
        if path.is_dir() {
            find_raw_reads(&path, sites);
        } else if path.extension().is_some_and(|x| x == "rs") && !test_module(&path) {
            let text = fs::read_to_string(&path).unwrap();
            for (i, line) in text.lines().enumerate() {
                let line = line.trim_start();
                if line.contains("tag_data(") && !line.contains("fn tag_data") && !line.starts_with("//") {
                    sites.push(format!("{}:{}", path.display(), i + 1));
                }
            }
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

#[test]
fn raw_tag_reads_do_not_grow() {
    let engine = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut sites = Vec::new();
    for entry in fs::read_dir(engine).unwrap() {
        let entry = entry.unwrap();
        let src = entry.path().join("src");
        if entry.file_name() != "sim-tags" && src.is_dir() {
            find_raw_reads(&src, &mut sites);
        }
    }
    sites.sort();
    assert!(sites.is_empty(), "Use the typed tag store or a generated live view at\n{}", sites.join("\n"));
}
