//! The flags a source file reads, for [`crate::assert_help_documented!`].

use std::collections::BTreeSet;
use std::path::Path;

use crate::Help;

/// Panics when the flags `file` reads and the flags `helps` list differ,
/// except `ignore`. `file` is `file!()` of the caller (relative to the
/// workspace); `manifest_dir` is the caller's `CARGO_MANIFEST_DIR`.
pub fn check_source(helps: &[&Help], file: &str, manifest_dir: &str, ignore: &[&str]) {
    let path = Path::new(manifest_dir)
        .ancestors()
        .map(|a| a.join(file))
        .find(|p| p.is_file())
        .unwrap_or_else(|| panic!("source {file} not found above {manifest_dir}"));
    let source = std::fs::read_to_string(&path).expect("read source");
    let read = parser_flags(&source);
    let listed: BTreeSet<String> = helps.iter().flat_map(|h| h.flags()).collect();
    let name = helps.first().map_or("help", |h| h.name);
    let ignore: BTreeSet<&str> = ignore.iter().copied().collect();
    let undocumented: Vec<&String> = read
        .iter()
        .filter(|f| !listed.contains(*f) && !ignore.contains(f.as_str()))
        .collect();
    let missing: Vec<&String> = listed
        .iter()
        .filter(|f| !read.contains(*f) && !ignore.contains(f.as_str()))
        .filter(|f| !matches!(f.as_str(), "-h" | "--help"))
        .collect();
    assert!(
        undocumented.is_empty() && missing.is_empty(),
        "{}: parser reads {undocumented:?} that the help omits; help lists {missing:?} that {file} never reads",
        name
    );
}

/// The `"--flag"` and `"-f"` string literals of `source`, outside the help
/// definition (`static HELP: Help = Help {` to the `};` that closes it)
/// and the test module.
fn parser_flags(source: &str) -> BTreeSet<String> {
    let mut kept = String::new();
    let mut in_help = false;
    let lines: Vec<&str> = source.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        let next = lines.get(i + 1).map_or("", |l| l.trim_start());
        if line.trim_start().starts_with("#[cfg(test)]") && next.starts_with("mod ") {
            break;
        }
        if !in_help && (line.contains(": Help = Help {") || line.contains(": Help = Help{")) {
            in_help = true;
        }
        if !in_help {
            kept.push_str(line);
            kept.push('\n');
        } else if *line == "};" {
            in_help = false;
        }
    }
    let mut flags = BTreeSet::new();
    for (i, seg) in kept.split('"').enumerate() {
        if i % 2 == 0 {
            continue;
        }
        let seg = seg.strip_suffix('=').unwrap_or(seg);
        let body = seg.strip_prefix("--").or_else(|| seg.strip_prefix('-'));
        let Some(body) = body else { continue };
        let long = seg.starts_with("--");
        let ok = body.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
            && body.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            && (long && body.len() > 1 || !long && body.len() == 1);
        if ok {
            flags.insert(seg.to_owned());
        }
    }
    flags
}
