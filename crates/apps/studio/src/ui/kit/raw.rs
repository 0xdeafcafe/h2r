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
const PLACED_COUNTS: &str = "src/ui/kit/placed_counts.txt";
const COLOUR_COUNTS: &str = "src/ui/kit/raw_colour_counts.txt";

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
            if matches!(list, COUNTS | THEME_COUNTS | COLOUR_COUNTS) {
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

/// Cursor calls that measure or set an ImGui position. A text callback has
/// a cursor in its buffer too. Only the UI's local cursor is a position.
fn placed(text: &str) -> Vec<usize> {
    let code = crate::source_scan::shipped(text);
    code.lines().enumerate().flat_map(|(n, line)| {
        line.match_indices('.').filter_map(move |(at, _)| {
            let call = line[at + 1..].trim_start();
            let method = call.split_once('(')?.0.trim_end();
            match method {
                "set_cursor_screen_pos" | "cursor_screen_pos" => Some(n + 1),
                "set_cursor_pos" | "cursor_pos" => {
                    let receiver = line[..at].trim_end().rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_').next();
                    (receiver == Some("ui")).then_some(n + 1)
                }
                _ => None,
            }
        })
    }).collect()
}

#[test]
fn pages_are_laid_out_by_the_kits_containers() {
    may_only_fall(PLACED_COUNTS, "direct cursor placements or measurements", "use ui::kit::layout", screen, placed);
}

#[test]
fn only_screen_positions_count_as_placements() {
    let count = |text: &str| placed(text).len();
    assert_eq!(count("let at = ui.cursor_screen_pos(); ui.set_cursor_screen_pos(at);"), 2);
    assert_eq!(count("let at = cx.ui.cursor_pos(); cx.ui.set_cursor_pos(at);"), 2);
    assert_eq!(count("let here = data.cursor_pos(); data.set_cursor_pos(here);"), 0);
    assert_eq!(count("const LIMIT: f32 = 640.0; const SNAP: f32 = 0.05; const ANGLE: f32 = 15.0;"), 0);
    assert_eq!(count("dock.top(size::TOOLBAR, |area| bar(area)); // ui.cursor_pos()"), 0);
    assert_eq!(count(r#"let words = "ui.set_cursor_pos(at)"; /* ui.set_cursor_screen_pos(at) */"#), 0);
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

/// Every file that may draw one colour running into another, and the values
/// the ramp shows there.
const RAMPS: &[(&str, &str)] = &[
    ("ui/kit/colour/", "the colour picker, a colour ramp's editor"),
    ("ui/kit/curve.rs", "a curve of colours"),
    ("ui/kit/day.rs", "the sky through a day"),
    ("ui/kit/marks/beside.rs", "a scale of values"),
    ("ui/kit/timeline.rs", "a track's colours through time"),
];

/// A face is one flat colour, as Visual Studio 2012 draws it: a gradient
/// shows values, and is drawn nowhere else.
#[test]
fn only_a_ramp_of_values_is_drawn_as_one() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut paths = Vec::new();
    files(&src, &mut paths);
    let mut faces = Vec::new();
    for path in paths {
        let name = path.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
        let code = crate::source_scan::shipped(&std::fs::read_to_string(&path).unwrap());
        let drawn = [".add_rect_down(", ".add_rect_across(", ".add_rect_filled_multicolor("].iter().any(|call| code.contains(call));
        if drawn && !RAMPS.iter().any(|(ramp, _)| name.starts_with(ramp)) {
            faces.push(name);
        }
    }
    assert!(faces.is_empty(), "Fill these with one colour (ui::kit::touch::fill): {faces:#?}");
}

/// The names in `text` that hold a pair of colours.
fn colour_pairs(text: &str) -> Vec<String> {
    let code = crate::source_scan::shipped(text);
    let pair = |kind: &str| kind.contains("[[f32; 4]; 2]") || kind.contains("([f32; 4], [f32; 4])");
    let named = code.lines().filter_map(|line| {
        let rest = line.split_once("const ")?.1;
        let (name, kind) = rest.split_once(if rest.starts_with("fn ") { "(" } else { ":" })?;
        let kind = if rest.starts_with("fn ") { kind.split_once("->")?.1 } else { kind.split_once('=').map_or(kind, |(kind, _)| kind) };
        pair(kind).then(|| name.trim_start_matches("fn ").to_owned())
    });
    named.collect()
}

/// No token gives a face one colour at its top and another at its foot.
/// The squares behind a picture with clear parts are two colours side by side.
#[test]
fn no_face_has_two_colours() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for file in ["ui/kit/tokens.rs", "theme.rs"] {
        let mut pairs = colour_pairs(&std::fs::read_to_string(src.join(file)).unwrap());
        pairs.retain(|name| name != "SQUARES");
        assert!(pairs.is_empty(), "{file}: give each of these one colour: {pairs:?}");
    }
    assert_eq!(colour_pairs("const FACE: [[f32; 4]; 2] = [A, B];\nconst INK: [f32; 4] = A;"), ["FACE"]);
    assert_eq!(colour_pairs("pub(crate) const fn wash(c: [f32; 4]) -> ([f32; 4], [f32; 4]) {"), ["wash"]);
}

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

/// Catch literal UI colours in the kit as well as in screens. An alpha
/// expression is common when a thumbnail or a disabled row fades. Three
/// fixed channels still identify the colour. Leave integer geometry
/// alone unless all four bytes form an opaque pixel.
fn colour_array(body: &str) -> bool {
    fn channel(part: &str) -> bool {
        let part = part.trim();
        if let Some(hex) = part.strip_prefix("0x") {
            return u8::from_str_radix(hex, 16).is_ok();
        }
        let (number, scale) = part.split_once('/').unwrap_or((part, "1"));
        let float = |s: &str| s.trim().trim_end_matches("f32").replace('_', "").parse::<f32>().ok();
        (part.contains('.') || part.contains("f32"))
            && matches!((float(number), float(scale)), (Some(v), Some(d)) if d > 0.0 && (0.0..=d).contains(&v))
    }

    if let Some((v, n)) = body.split_once(';') {
        return n.trim() == "4" && channel(v);
    }
    let body = body.trim_end().trim_end_matches(',');
    let mut parts = body.split(',');
    let Some(r) = parts.next() else { return false };
    let Some(g) = parts.next() else { return false };
    let Some(b) = parts.next() else { return false };
    // A triple of floats is often a position, a triple of hex bytes a swatch.
    let alpha = parts.next();
    if parts.next().is_some() {
        return false;
    }
    let byte = |v: &str| v.trim().trim_end_matches("u8").trim_end_matches('_').parse::<u8>().ok();
    if alpha.and_then(byte) == Some(255) && [r, g, b].into_iter().all(|v| byte(v).is_some()) {
        return true;
    }
    (alpha.is_some() || [r, g, b].iter().all(|v| v.trim().starts_with("0x"))) && [r, g, b].into_iter().all(channel)
}

fn raw_colours(text: &str) -> Vec<usize> {
    let code = crate::source_scan::without_test_items(crate::source_scan::code(text));
    let mut lines = Vec::new();
    for (at, open) in code.match_indices(['(', '[']) {
        let rest = &code[at + 1..];
        let raw = if open == "[" {
            // The innermost array supplies the channels. Keep the line
            // of its opening bracket, even for a multiline literal.
            rest.split_once([']', '[']).is_some_and(|(body, _)| colour_array(body))
        } else {
            let call = code[..at].trim_end();
            let prefix = call.trim_end_matches(|c: char| c.is_alphanumeric() || c == '_');
            let name = &call[prefix.len()..];
            if prefix.ends_with("fn ") {
                continue;
            }
            let checked = |arg: &str| {
                let arg = arg.trim_start();
                arg.starts_with("theme::look_colour(") || arg.starts_with("theme::FLAT_BUTTON") || arg.starts_with("HIDDEN_TEXT")
            };
            match name {
                "rgb" | "rgba" | "illustration_ink" | "from_rgb" | "from_rgba_f32s" | "from_rgba_u8s"
                | "from_rgb_f32s" | "from_rgb_u8s" => !prefix.ends_with('.'),
                // Converting an entire bitmap is a content operation.
                "from_rgba" => !prefix.ends_with("Canvas::") && !prefix.ends_with("Tip::"),
                "push_style_color" | "set_color" => !rest.split_once(',').is_some_and(|(_, arg)| checked(arg)),
                "text_colored" => !checked(rest),
                _ => name.starts_with("igPushStyleColor"),
            }
        };
        if raw {
            lines.push(code[..at].matches('\n').count() + 1);
        }
    }
    lines
}

#[test]
fn the_kit_and_screens_share_one_palette() {
    may_only_fall(
        COLOUR_COUNTS,
        "raw colours",
        "name the colour in theme.rs or ui/kit/tokens.rs and draw through the kit",
        |path| (screen(path) || path.starts_with("ui/kit/") && !path.contains("test")) && path != "ui/kit/tokens.rs",
        raw_colours,
    );
}

#[test]
fn raw_colours_cover_faded_ink_and_imgui_bypasses() {
    let text = r#"
        let a = theme::rgb (22, 32, 54);
        let b = [
            0.2, 0.6_f32, 31.0 / 255.0, alpha,
        ];
        ui.text_colored(t::TEXT, "raw");
        ui.push_style_color(StyleColor::Text, theme::WARN);
        let white = [1.0; 4];
        let c = theme::illustration_ink(0x123456);
        let d = [0x11, 0x22, 0x33];
        let e = [20u8, 40, 60, 255];
        let f = ImColor32::from_rgba_u8s(20, 40, 60, 255);
    "#;
    assert_eq!(raw_colours(text), [2, 3, 6, 7, 8, 9, 10, 11, 12]);
    let data = r#"
        // theme::rgb(3, 4, 5)
        let words = "[1.0; 4]";
        let w = [40.0, 60.0, 80.0, 100.0];
        let xyz = [0.0, 0.5, 1.0];
        let slots = [0, 1, 2, 3];
        fn rgba(&self) { self.rgba() }
        Canvas::from_rgba(w, h, &pixels);
        #[test]
        fn sample_pixel() { let pixel = [1, 2, 3, 255]; }
        ui.push_style_color(StyleColor::Text, theme::look_colour(t::TEXT));
        ui.text_colored(theme::look_colour(t::TEXT), "ok");
        #[cfg(test)]
mod tests { const WHITE: [f32; 4] = [1.0; 4]; }
    "#;
    assert!(raw_colours(data).is_empty());
}
