//! The `PORTS` tables name each port twice: the guest address and the Rust path of its
//! function (`"clumps::clumps_update"`). Only the address is checked elsewhere
//! (`tests/differential`); nothing reads the path, so a rename that edits the string and not the
//! function, or the function and not the string, still compiles. These tests read the crate's
//! sources: the last segment of every row's path is a function the crate defines, and a
//! definition of that name carries the row's address in the doc, comment or attribute lines
//! above it (a ported function "opens its doc comment with the guest address", `lib.rs`).
//!
//! The path's module prefix is not checked: it follows the retail grouping, not the file
//! layout (`path::search` lists `path::head::..`).

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// How many lines above a `fn` its doc and attributes can reach.
const REACH: usize = 40;

/// The text of the crate's source files, tests left out.
fn sources(dir: &Path, out: &mut Vec<String>) {
    let mut paths: Vec<_> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    paths.sort();
    for p in paths {
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        if p.is_dir() {
            if name != "tests" {
                sources(&p, out);
            }
        } else if name.ends_with(".rs") && !name.ends_with("tests.rs") {
            out.push(fs::read_to_string(&p).unwrap());
        }
    }
}

/// The name a line defines with `fn`, when it does: `[pub] [async] fn name`.
fn fn_name(line: &str) -> Option<&str> {
    let line = line.trim_start();
    if line.starts_with("//") {
        return None;
    }
    let at = if line.starts_with("fn ") { 0 } else { line.find(" fn ")? + 1 };
    let rest = &line[at + 3..];
    let end = rest.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(rest.len());
    (end > 0).then(|| &rest[..end])
}

/// Each function name `src` defines, with the text of every definition: its line and the doc,
/// comment and attribute lines above it (an attribute may run over several lines).
fn definitions(src: &str, into: &mut BTreeMap<String, Vec<String>>) {
    let lines: Vec<&str> = src.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        let Some(name) = fn_name(line) else { continue };
        let mut text = (*line).to_owned();
        for above in lines[..i].iter().rev().take(REACH) {
            let t = above.trim();
            let leads = t.starts_with("//") || t.starts_with("#[") || t.starts_with(")]");
            if !leads && (t.is_empty() || t.ends_with(['{', '}', ';'])) {
                break;
            }
            text.push('\n');
            text.push_str(t);
        }
        into.entry(name.to_owned()).or_default().push(text);
    }
}

/// Whether `text` names `addr` as a standalone number, with or without `0x` (`1c83c0`,
/// `0x1C83C0`, `0c8fc0`), never inside a longer word (`x1c83c0` or `ai_1c83c0` is a name).
fn names(text: &str, addr: u32) -> bool {
    let want = format!("{addr:x}");
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).any(|w| {
        let w = w.strip_prefix("0x").or_else(|| w.strip_prefix("0X")).unwrap_or(w);
        w.bytes().all(|b| b.is_ascii_hexdigit()) && w.to_ascii_lowercase().trim_start_matches('0') == want
    })
}

#[test]
fn every_port_path_names_a_function_that_carries_its_address() {
    let mut texts = Vec::new();
    sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut texts);
    let mut defs = BTreeMap::new();
    for t in &texts {
        definitions(t, &mut defs);
    }
    let mut bad = Vec::new();
    for (module, rows) in crate::all_ports() {
        for &(addr, path) in rows {
            let last = path.rsplit("::").next().unwrap();
            if !defs.get(last).is_some_and(|d| d.iter().any(|t| names(t, addr))) {
                bad.push(format!("{module}: {addr:#x} {path}"));
            }
        }
    }
    assert!(bad.is_empty(), "ports whose path names no function with that address in its doc:\n{}", bad.join("\n"));
}

#[test]
fn an_address_named_path_ends_in_its_own_address() {
    for (module, rows) in crate::all_ports() {
        for &(addr, path) in rows {
            let last = path.rsplit("::").next().unwrap();
            let hex = last
                .strip_prefix('f')
                .filter(|h| (5..=7).contains(&h.len()) && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
            if let Some(hex) = hex {
                assert_eq!(u32::from_str_radix(hex, 16).unwrap(), addr, "{module}: {path}");
            }
        }
    }
}

#[test]
fn the_scan_reads_a_definition_and_its_address() {
    let src = "/// `1c83c0` (AI_UPDATE).\n#[allow(\n    clippy::too_many_arguments,\n)]\npub async fn ai_update(cx: &mut AiCx) {}\n\n/// A helper.\nfn other() {}\n// a fn in a comment\n";
    let mut defs = BTreeMap::new();
    definitions(src, &mut defs);
    assert_eq!(defs.keys().map(String::as_str).collect::<Vec<_>>(), ["ai_update", "other"]);
    assert!(defs["ai_update"].iter().any(|t| names(t, 0x1c_83c0)));
    assert!(!defs["other"].iter().any(|t| names(t, 0x1c_83c0)));
    assert!(names("see 0x1C83C0.", 0x1c_83c0));
    assert!(names("`0c8fc0`", 0xc_8fc0));
    for name in ["x1c83c0", "ai_1c83c0", "0x1c83c01", "1c83c0x"] {
        assert!(!names(name, 0x1c_83c0), "{name}");
    }
}
