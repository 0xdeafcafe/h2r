//! Screens draw through the kit (docs/apps/studio/component-kit.md,
//! "Checks"): this counts the calls each file outside it still makes on
//! Dear ImGui's own widgets and draw lists, against `raw_counts.txt`. A
//! file's count may only fall. After moving a file to the kit, lower its
//! line (or delete it at none); `H2_KIT_COUNTS=lower` rewrites the file
//! with every count that fell.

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
/// theme and the controls it replaces, the 3D view's overlays, or a test.
fn screen(path: &str) -> bool {
    let screen = path.starts_with("ui/") || path.starts_with("fields/") || matches!(path, "ui.rs" | "fields.rs");
    let own = ["ui/kit/", "ui/controls/", "ui/controls.rs"];
    screen && !own.iter().any(|p| path.starts_with(p)) && !path.contains("test")
}

/// The raw calls in `text`, but for its comments and the tests at its end.
fn count(text: &str) -> usize {
    let code = text.split("\n#[cfg(test)]\nmod ").next().unwrap_or("");
    code.lines().map(|l| l.split("//").next().unwrap_or("")).map(|l| RAW.iter().map(|r| l.matches(r).count()).sum::<usize>()).sum()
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

#[test]
fn screens_draw_through_the_kit() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let src = root.join("src");
    let mut all = Vec::new();
    files(&src, &mut all);
    let mut now = BTreeMap::new();
    for path in all {
        let name = path.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
        if screen(&name) {
            let n = count(&std::fs::read_to_string(&path).unwrap());
            if n > 0 {
                now.insert(name, n);
            }
        }
    }
    let listed = std::fs::read_to_string(root.join(COUNTS)).unwrap();
    let allowed: BTreeMap<String, usize> = listed
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(|l| {
            let (n, name) = l.trim().split_once(' ').expect("a count, then a file");
            (name.trim().to_owned(), n.parse().expect("a count"))
        })
        .collect();
    let more: Vec<String> = now
        .iter()
        .filter(|(name, n)| **n > allowed.get(*name).copied().unwrap_or(0))
        .map(|(name, n)| format!("{name}: {n} raw calls, {} allowed", allowed.get(name).copied().unwrap_or(0)))
        .collect();
    assert!(more.is_empty(), "draw these with ui::kit instead: {more:#?}");
    if std::env::var("H2_KIT_COUNTS").is_ok_and(|v| v == "lower") {
        let head: String = listed.lines().filter(|l| l.starts_with('#')).map(|l| format!("{l}\n")).collect();
        let rows: String = now.iter().map(|(name, n)| format!("{n} {name}\n")).collect();
        std::fs::write(root.join(COUNTS), head + &rows).unwrap();
    }
}

#[test]
fn a_raw_call_is_counted_once_and_not_in_a_comment() {
    assert_eq!(count("dl.add_rect(a, b, c).build(); // ui.button(\"x\")\nui.button(\"y\");"), 2);
    assert_eq!(count("kit::touch(ui)\n\n#[cfg(test)]\nmod tests {\n ui.button(\"y\");"), 0);
    assert!(screen("ui/tags.rs") && !screen("ui/kit/button.rs") && !screen("viewport/menus.rs"));
}
