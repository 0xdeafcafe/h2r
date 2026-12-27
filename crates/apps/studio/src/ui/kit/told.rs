//! Every control says what it does (docs/apps/studio/component-kit.md,
//! "Tooltips"): this counts the controls with caller-supplied tips in each file
//! that give no tooltip, against `untold_counts.txt`. A file's count may
//! only fall. The kit's own parts take a [`super::tips::Tip`], so they
//! cannot be drawn without one. `H2_KIT_COUNTS=lower` rewrites the file
//! with every count that fell.
//!
//! A control is told when `tips::told` or `tips::told_key` is round it, or
//! a tip is given after it and before the next control. A control whose
//! tooltip is given somewhere else says where on its own line, in a comment
//! that starts `// tip:`.

/// Kit shortcuts whose explanation can come from the caller.
const CONTROLS: &[&str] = &[
    "tab", "segmented", "segmented_off", "segments", "choice", "action_off", "primary_action_off", "label_action", "action",
    "ghost", "picker", "toggle", "toggle_button", "filter_chip", "switch", "named_tool", "tool", "value_bar",
    "value_bar_shown", "count_bar", "dial", "direction_ball", "range_bar", "value_row", "section_tabs", "scrub_bar", "entry",
];
/// The controls of `theme`.
const THEME: &[&str] = &[
    "button", "chip", "segmented", "combo", "field_button", "checkbox", "number_f32", "number_f32_lettered", "number_i64",
    "number_whole", "number_hex", "number_row_f32", "slider_f32", "value_bar", "value_bar_shown", "toggle_button",
    "filter_chip", "tool_label", "nav_tab", "tab_button", "menu_button", "press_box", "level_card",
];
/// Those that take a tooltip among their arguments: told unless it is empty.
const TIPPED: &[&str] = &[
    "menu", "menu_key", "drop_menu", "field_menu", "rich_menu", "icon_button", "icon_button_sized", "search_button", "chevron_button",
    "swatch", "colour_chip", "icon_toggle", "inset_dots",
];
/// Dear ImGui's own.
const RAW: &[&str] = &[
    "button", "button_with_size", "small_button", "selectable", "selectable_config", "checkbox", "input_text",
    "input_text_multiline", "input_float", "input_float3", "input_int", "slider_f32", "slider_config", "invisible_button",
    "invisible_button_flags", "radio_button", "collapsing_header", "begin_combo",
];
/// The items of a row of actions (`bar::ActionGroup`).
const ROW: &[&str] = &["button", "action_off", "primary_action_off", "ghost", "labelled_bar"];

/// How many lines after a control its tooltip may come.
const REACH: usize = 30;

/// A control called in a file: where its path starts, where its arguments
/// do, and where the call ends.
struct Call {
    start: usize,
    args: usize,
    end: usize,
    /// It takes a tooltip, or the tips of its parts, as an argument.
    tipped: bool,
    /// `drawer::Act::button`, whose tooltip is a method after it.
    act: bool,
}

/// `text` without its tests and with its comments blanked, so every place
/// in it is the place in `text`.
fn code(text: &str) -> String {
    let text = text.split("\n#[cfg(test)]\nmod ").next().unwrap_or("");
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let at = line.match_indices("//").map(|(at, _)| at).find(|at| !line[..*at].ends_with(':')).unwrap_or(line.len());
        out.push_str(&line[..at]);
        out.extend(line[at..].bytes().map(|b| if b == b'\n' { '\n' } else { ' ' }));
    }
    out
}

/// Where the call whose arguments start at `args` ends: after its last
/// bracket.
fn end_of(code: &str, args: usize) -> usize {
    let b = code.as_bytes();
    let (mut at, mut depth, mut text) = (args, 1, false);
    while at < b.len() && depth > 0 {
        match b[at] {
            b'\\' if text => at += 1,
            b'"' => text = !text,
            b'(' if !text => depth += 1,
            b')' if !text => depth -= 1,
            _ => {}
        }
        at += 1;
    }
    at.min(b.len())
}

/// The word that ends at `end`, and where it starts.
fn word(code: &str, end: usize) -> (usize, &str) {
    let start = code[..end].rfind(|c: char| !c.is_ascii_alphanumeric() && c != '_').map_or(0, |at| at + code[at..].chars().next().map_or(1, char::len_utf8));
    (start, &code[start..end])
}

/// The controls called in `code`, in order.
fn calls(code: &str) -> Vec<Call> {
    let mut out = Vec::new();
    for (open, _) in code.match_indices('(') {
        let (name_at, name) = word(code, open);
        if name.is_empty() {
            continue;
        }
        let before = &code[..name_at];
        let (tipped, act, owner_end) = if let Some(path) = before.strip_suffix("::") {
            let (_, owner) = word(code, path.len());
            match owner {
                "button" | "sheet" if CONTROLS.contains(&name) => (false, false, path.len()),
                "tabs" if name == "segmented" => (false, false, path.len()),
                "theme" if THEME.contains(&name) => (name == "segmented", false, path.len()),
                "rich" | "theme" if TIPPED.contains(&name) => (true, false, path.len()),
                "Act" if name == "button" => (false, true, path.len()),
                _ => continue,
            }
        } else if let Some(path) = before.trim_end().strip_suffix('.') {
            let path = path.trim_end();
            let (owner_at, owner) = word(code, path.len());
            match owner {
                "ui" if RAW.contains(&name) => (false, false, path.len()),
                "row" | "group" | "g" if ROW.contains(&name) => (false, false, path.len()),
                _ if matches!(name, "draw" | "draw_sized") && code[..owner_at].ends_with("ButtonKind::") => (false, false, path.len()),
                _ => continue,
            }
        } else {
            continue;
        };
        let start = word(code, owner_end).0;
        out.push(Call { start, args: open + 1, end: end_of(code, open + 1), tipped, act });
    }
    out
}

/// Whether the call at `start` is an argument of `tips::told`.
fn inside_told(code: &str, start: usize) -> bool {
    let Some(at) = code[..start].rfind("tips::told") else {
        return false;
    };
    let mut depth = 0;
    for c in code[at..start].chars() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            '\n' | ';' if depth == 0 => return false,
            _ => {}
        }
    }
    depth == 1 && !code[at..start].contains('{')
}

/// Whether one of the methods called on what ends at `end` is `method`.
fn chained(code: &str, mut end: usize, method: &str) -> bool {
    loop {
        let rest = code[end..].trim_start();
        let Some(rest) = rest.strip_prefix('.') else {
            return false;
        };
        let at = code.len() - rest.len();
        let Some(open) = rest.find('(') else {
            return false;
        };
        if &rest[..open] == method {
            return true;
        }
        end = end_of(code, at + open + 1);
    }
}

/// Whether a tooltip is given in `after`, what follows a control up to the
/// next one, before its function ends.
fn told_after(after: &str) -> bool {
    let mut reach = 0;
    for line in after.lines().take(REACH + 1) {
        let words = line.trim_start();
        if reach > 0 && (line.starts_with('}') || line.starts_with("pub") || words.starts_with("fn ") || words.starts_with("pub fn ")) {
            return false;
        }
        if line.contains("tooltip") || line.match_indices("tips::").any(|(at, _)| !line[at..].starts_with("tips::told")) {
            return true;
        }
        reach += 1;
    }
    false
}

/// The lines of `text`, from 1, with a control that gives no tooltip.
fn untold(text: &str) -> Vec<usize> {
    let code = code(text);
    let calls = calls(&code);
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    for (n, c) in calls.iter().enumerate() {
        let args = &code[c.args..c.end];
        // The first argument of a menu is its words, which may be none.
        let words = args.trim_start_matches("ui, \"\"");
        if c.tipped && !words.contains(", \"\"") && !words.contains("&[],") {
            continue;
        }
        if inside_told(&code, c.start) || (c.act && chained(&code, c.end, "tip")) {
            continue;
        }
        let next = calls.get(n + 1).map_or(code.len(), |next| next.start).max(c.end);
        if !c.act && told_after(&code[c.end..next]) {
            continue;
        }
        let line = code[..c.start].matches('\n').count();
        if lines.get(line).is_some_and(|l| l.contains("// tip:")) {
            continue;
        }
        out.push(line + 1);
    }
    out
}

/// Whether the file at `path` (from `src`) draws controls of its own.
fn screen(path: &str) -> bool {
    super::raw::screen(path) || path.starts_with("viewport/") && !path.contains("test")
}

#[test]
fn every_control_says_what_it_does() {
    super::raw::may_only_fall(
        "src/ui/kit/untold_counts.txt",
        "controls with no tooltip",
        "say what each one does with ui::kit::tips, or draw it with ui::kit",
        screen,
        untold,
    );
}

#[test]
fn a_control_is_told_round_it_or_after_it() {
    let n = |s: &str| untold(s).len();
    assert_eq!(n("if kit::button::action(ui, \"Go\", \"go\") {\n    go();\n}\n"), 1);
    assert_eq!(n("if tips::told(ui, kit::button::action(ui, \"Go\", \"go\"), \"Starts it\") {\n    go();\n}\n"), 0);
    assert_eq!(n("if tips::told(ui, super::kit::button::action(ui, \"Go\", \"go\"), \"Starts it\") {}\n"), 0);
    assert_eq!(n("kit::button::action(ui, \"Go\", \"go\");\ntips::says(ui, \"Starts it\");\n"), 0);
    // The tip of the next control is not this one's.
    assert_eq!(n("theme::button(ui, \"A\", kind);\ntips::told(ui, theme::button(ui, \"B\", kind), \"Starts it\");\n"), 1);
    assert_eq!(n("ui\n    .input_text(\"##a\", &mut s)\n    .build();\nui.button(\"b\");\ntips::says(ui, \"b\");\n"), 1);
    assert_eq!(n("crate::theme::ButtonKind::Ghost.draw(ui, \"x\");\n"), 1);
    assert_eq!(n("row.ghost(\"Back\", \"back\"); // tip: the row's own\n"), 0);
    assert_eq!(n("// kit::button::action(ui, \"Go\", \"go\")\n"), 0);
}

#[test]
fn a_control_that_takes_a_tooltip_needs_words_in_it() {
    let n = |s: &str| untold(s).len();
    assert_eq!(n("kit::menu::rich::menu(ui, \"\", \"more\", \"The other ways on\");\n"), 0);
    assert_eq!(n("kit::menu::rich::menu(ui, \"More\", \"more\", \"\");\n"), 1);
    assert_eq!(n("theme::segmented(ui, \"view\", &names, &[], &mut at);\n"), 1);
    assert_eq!(n("theme::segmented(ui, \"view\", &names, &DOES, &mut at);\n"), 0);
    assert_eq!(n("drawer::Act::button(\"Clear\", \"clear\", kind).off(None);\n"), 1);
    assert_eq!(n("drawer::Act::button(\"Clear\", \"clear\", kind).off(f(1)).tip(\"Lets go of all\");\n"), 0);
}
