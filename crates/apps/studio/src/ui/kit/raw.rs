//! Screens draw through the kit (docs/apps/studio/component-kit.md,
//! "Checks"): this counts the calls each file outside it still makes on
//! Dear ImGui's own widgets and draw lists, against `raw_counts.txt`. A
//! file's count may only fall. After moving a file to the kit, lower its
//! line (or delete it at none); `H2_KIT_COUNTS=lower` rewrites the file
//! with every count that fell. An inline comment records why a screen's drawing remains.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Raw widgets, draw-list strokes, words and row layout in screens.
const RAW: &[&str] = &[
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
    "ui.text(",
    ".text_disabled(",
    ".text_wrapped(",
    ".text_colored(",
    ".progress_bar(",
    ".same_line(",
    ".same_line_with_pos(",
    ".same_line_with_spacing(",
    ".set_next_item_width(",
];

const COUNTS: &str = "src/ui/kit/raw_counts.txt";
const THEME_COUNTS: &str = "src/ui/kit/legacy_theme_counts.txt";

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
            if matches!(list, COUNTS | THEME_COUNTS) {
                assert!(!why.trim().is_empty(), "{list}: give a reason beside {name}");
            }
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
    assert_eq!(count(r#"ui.text("Ok"); ui.progress_bar(p); ui.same_line(); ui.set_next_item_width(w);"#), 4);
    assert_eq!(count("amount.text();"), 0);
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

/// Names the kit owns. The ledger admits the existing modal callers.
const KIT_THEME_PARTS: &[&str] = &[
    "Density", "DensityGuard", "Off", "Pose", "ReadOnly", "Space",
    "accent_edge", "active_field_ring", "bold_text", "bounded_list", "boxed", "caption",
    "caption_fit_middle", "caption_label", "caption_line", "caption_text", "caption_width", "card_key_ring",
    "card_nav_ring", "cell_right", "cell_right_coloured", "chevron", "chevron_on", "code_pane",
    "control_h", "current_density", "cursor_set_last", "density", "editing_input", "enter_ring",
    "fade_floating", "field_input", "field_row", "fit", "fit_caption", "fit_key",
    "fit_middle", "fixed_pane", "flagged_pane", "float_edges", "focus_ring", "focus_ring_ink",
    "form_well", "gap_after_item", "group_header", "group_header_reserving", "hero", "icon_size",
    "inset_pane", "key_glyphs", "keyboard_focus", "leave_panel", "leave_text", "level_with_cell",
    "nav_ring", "off", "off_if", "off_now", "off_tip", "off_told",
    "paint_card_face", "paint_face", "paint_face_at_radius", "panel_body", "panel_body_with", "panel_face",
    "panel_list_above", "panel_pane", "placed_pane", "popup_padding", "popup_style", "pose",
    "posed", "preview_alpha", "preview_skeleton", "preview_slot", "primary_key_ring", "push_bold",
    "push_caption", "push_code", "push_medium", "push_title", "push_title_at", "read_only",
    "read_only_now", "row_h", "scroll_region", "section", "section_gap", "settle_cursor",
    "space", "table_flags", "table_head", "text_top", "thousands", "title",
    "type_glyph::lead", "unset_ink", "wrap_lines",
];

fn legacy_theme(text: &str) -> Vec<usize> {
    let code = crate::source_scan::shipped(text);
    let mut lines = Vec::new();
    for (at, _) in code.match_indices("theme::") {
        if code[..at].bytes().last().is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_') {
            continue;
        }
        let line = code[..at].bytes().filter(|b| *b == b'\n').count() + 1;
        let tail = code[at + "theme::".len()..].trim_start();
        if let Some((imports, _)) = tail.strip_prefix('{').and_then(|tail| tail.split_once('}')) {
            lines.extend(imports.split(',').filter(|part| {
                KIT_THEME_PARTS.contains(&part.split_whitespace().next().unwrap_or(""))
            }).map(|_| line));
        } else if KIT_THEME_PARTS.iter().any(|name| {
            tail.strip_prefix(*name).is_some_and(|rest| {
                !rest.bytes().next().is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_')
            })
        }) {
            lines.push(line);
        }
    }
    lines
}

#[test]
fn drawing_helpers_are_owned_by_the_kit() {
    may_only_fall(
        THEME_COUNTS,
        "legacy theme references",
        "use the kit's own part",
        |path| path != "theme.rs" && path != "source_scan.rs" && !path.contains("test"),
        legacy_theme,
    );
}
