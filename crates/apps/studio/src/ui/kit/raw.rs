//! Screens draw through the kit (docs/apps/studio/component-kit.md,
//! "Checks"): this counts the calls each file outside it still makes on
//! Dear ImGui's own widgets and draw lists, against `raw_counts.txt`. A
//! file's count may only fall. After moving a file to the kit, lower its
//! line (or delete it at none); `H2_KIT_COUNTS=lower` rewrites the file
//! with every count that fell. An inline comment records why a screen's drawing remains.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// A widget of Dear ImGui's, a stroke on a draw list, or the hit box one
/// is made with.
const RAW: [&str; 24] = [
    ".add_rect(",
    ".add_rect_down(",
    ".add_rect_across(",
    ".add_rect_filled_multicolor(",
    ".add_line(",
    ".add_polyline(",
    ".add_circle(",
    ".add_triangle(",
    ".add_poly(",
    ".add_text(",
    ".add_image(",
    ".button(",
    ".small_button(",
    ".invisible_button(",
    ".invisible_button_flags(",
    ".checkbox(",
    ".radio_button(",
    ".selectable(",
    ".selectable_config(",
    ".input_text(",
    ".begin_combo(",
    ".begin_menu(",
    ".menu_item(",
    "theme::press_box(",
];

const COUNTS: &str = "src/ui/kit/raw_counts.txt";

/// Whether the file at `path` (from `src`) is a screen's: not the kit, the
/// theme, the 3D view's overlays, or a test.
pub(super) fn screen(path: &str) -> bool {
    let screen = path.starts_with("ui/") || path.starts_with("fields/") || matches!(path, "ui.rs" | "fields.rs");
    screen && !path.starts_with("ui/kit/") && !path.contains("test")
}

/// The line of each raw call in `text`, from 1, but for its comments and
/// the tests at its end.
fn raw(text: &str) -> Vec<usize> {
    let code = text.split("\n#[cfg(test)]\nmod ").next().unwrap_or("");
    let mut out = Vec::new();
    for (n, line) in code.lines().enumerate() {
        let line = line.split("//").next().unwrap_or("");
        out.extend(RAW.iter().flat_map(|r| line.matches(r)).map(|_| n + 1));
    }
    out
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Fails when a file that `screen` takes has more of `what` than `list`
/// allows it, with the lines `found` gives and what to do instead (`fix`).
pub(super) fn may_only_fall(list: &str, what: &str, fix: &str, screen: fn(&str) -> bool, found: fn(&str) -> Vec<usize>) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let src = root.join("src");
    let mut all = Vec::new();
    files(&src, &mut all);
    let mut now = BTreeMap::new();
    for path in all {
        let name = path.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
        if screen(&name) {
            let lines = found(&std::fs::read_to_string(&path).unwrap());
            if !lines.is_empty() {
                now.insert(name, lines);
            }
        }
    }
    let listed = std::fs::read_to_string(root.join(list)).unwrap();
    let allowed: BTreeMap<String, (usize, &str)> = listed
        .lines()
        .filter_map(|line| {
            let (entry, why) = line.split_once('#').unwrap_or((line, ""));
            let entry = entry.trim();
            if entry.is_empty() {
                return None;
            }
            let (n, name) = entry.split_once(' ').expect("a count, then a file");
            Some((name.trim().to_owned(), (n.parse().expect("a count"), why.trim())))
        })
        .collect();
    let limit = |name: &str| allowed.get(name).map_or(0, |(count, _)| *count);
    let more: Vec<String> = now
        .iter()
        .filter(|(name, lines)| lines.len() > limit(name))
        .map(|(name, lines)| format!("{name}: {} {what}, {} allowed, on lines {lines:?}", lines.len(), limit(name)))
        .collect();
    assert!(more.is_empty(), "{fix}: {more:#?}");
    if std::env::var("H2_KIT_COUNTS").is_ok_and(|v| v == "lower") {
        let head: String = listed.lines().filter(|l| l.starts_with('#')).map(|l| format!("{l}\n")).collect();
        let rows: String = now.iter().map(|(name, lines)| {
            let why = allowed.get(name).map_or("", |(_, why)| *why);
            if why.is_empty() {
                format!("{} {name}\n", lines.len())
            } else {
                format!("{} {name} # {why}\n", lines.len())
            }
        }).collect();
        std::fs::write(root.join(list), head + &rows).unwrap();
    }
}

#[test]
fn screens_draw_through_the_kit() {
    may_only_fall(COUNTS, "raw calls", "draw these with ui::kit instead", screen, raw);
}

#[test]
fn a_raw_call_is_counted_once_and_not_in_a_comment() {
    let count = |text| raw(text).len();
    assert_eq!(count("dl.add_rect(a, b, c).build(); // ui.button(\"x\")\nui.button(\"y\");"), 2);
    assert_eq!(count("kit::touch(ui)\n\n#[cfg(test)]\nmod tests {\n ui.button(\"y\");"), 0);
    assert!(screen("ui/tags.rs") && !screen("ui/kit/button.rs") && !screen("viewport/menus.rs"));
}


/// Includes the kit itself and every native and browser source file.
/// A second wrapper would split focus, closing and layout between paths.
#[cfg(feature = "native")]
#[test]
fn every_studio_modal_uses_the_dialog_part() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut paths = Vec::new();
    files(&src, &mut paths);
    let mut calls = Vec::new();
    for path in paths {
        let source = std::fs::read_to_string(&path).unwrap();
        let code = crate::source_scan::code(&source);
        for name in code.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
            if matches!(name, "begin_modal_popup" | "begin_modal_popup_config" | "igBeginPopupModal" | "BeginPopupModal") {
                calls.push(path.clone());
            }
        }
    }
    assert_eq!(calls, [src.join("ui/kit/dialog.rs")], "Use kit::dialog::Dialog for every modal");
}
