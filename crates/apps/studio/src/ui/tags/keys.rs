//! The tag page's keys as it writes them (docs/apps/studio/tag-editing.md,
//! "Keys"): one table, read by the head's tooltips, Tag actions' rows and
//! the status bar, so no key is written by hand. The keys are in the Mac's
//! glyphs (`⌘ ⌥ ⇧ ⌃ ⏎ ⌫ ⎋`), which the UI font merges (`theme::TEXT_SYMBOLS`);
//! elsewhere `⌘` reads `Ctrl+`. Where the shell binds a key
//! (`app::shortcuts`), this table says the same chord.

use crate::ui::kit::tips::Bound;

/// One key of the page: its id, what it does, and its keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    pub id: &'static str,
    pub words: &'static str,
    pub keys: &'static str,
}

const fn k(id: &'static str, words: &'static str, keys: &'static str) -> Key {
    Key { id, words, keys }
}

/// Every key of the tag page, in the order its help lists them.
pub const TAG_PAGE: &[Key] = &[
    k("save", "Save", "\u{2318}S"),
    k("undo", "Undo", "\u{2318}Z"),
    k("redo", "Redo", "\u{21e7}\u{2318}Z"),
    k("find", "Find", "\u{2318}F"),
    k("find_next", "Next hit", "\u{2318}G"),
    k("find_previous", "Previous hit", "\u{21e7}\u{2318}G"),
    k("back", "Back", "\u{2318}["),
    k("forward", "Forward", "\u{2318}]"),
    k("aside", "Fold or show the side panel", "\u{2325}\u{2318}0"),
    k("tab_1", "The first tab", "\u{2325}\u{2318}1"),
    k("tab_2", "The second tab", "\u{2325}\u{2318}2"),
    k("tab_3", "The third tab", "\u{2325}\u{2318}3"),
    k("tab_4", "The fourth tab", "\u{2325}\u{2318}4"),
    k("tab_5", "The fifth tab", "\u{2325}\u{2318}5"),
    k("bytes", "Form or bytes", "\u{21e7}\u{2318}B"),
    k("open_new_tab", "Open in new tab", "\u{2318}\u{23ce}"),
    k("reveal", "Reveal in library", "\u{21e7}\u{2318}L"),
    k("quick_open", "Quick open", "\u{2318}P"),
    k("commands", "Command bar", "\u{2318}K"),
    k("up", "Previous row or step up", "↑"),
    k("down", "Next row or step down", "↓"),
    k("left", "Fold or move left", "←"),
    k("right", "Unfold or move right", "→"),
    k("next", "Edit next row", "Tab"),
    k("previous", "Edit previous row", "⇧Tab"),
    k("menu", "Row menu", "⌥⏎"),
    k("section_up", "Previous section", "⌥⌘↑"),
    k("section_down", "Next section", "⌥⌘↓"),
    k("jump", "Jump to section or field", "⌘J"),
    k("escape", "Cancel edit or clear cursor", "\u{238b}"),
    k("edit", "Edit, commit or toggle head", "\u{23ce}"),
    k("copy", "Copy", "\u{2318}C"),
    k("cut", "Cut", "\u{2318}X"),
    k("paste", "Paste", "\u{2318}V"),
    k("duplicate", "Duplicate", "\u{2318}D"),
    k("revert", "Reset to saved", "\u{2318}\u{232b}"),
    k("revert_disc", "Reset to disc", "\u{2325}\u{2318}\u{232b}"),
    k("help", "Tag data shortcuts", "?"),
    k("add", "Add an element", "+"),
    k("remove", "Delete the element", "\u{232b}"),
    k("move_up", "Move the element up", "\u{2325}\u{2191}"),
    k("move_down", "Move the element down", "\u{2325}\u{2193}"),
    k("play", "Toggle switch or play sound", "Space"),
];

/// The modifiers' glyphs in the Mac's order, and their words elsewhere.
const MODS: [(&str, &str); 4] = [("\u{2303}", "Ctrl+"), ("\u{2325}", "Alt+"), ("\u{21e7}", "Shift+"), ("\u{2318}", "Ctrl+")];

/// The keys of `id` as this platform writes them; empty for an unknown id.
pub fn keys(id: &str) -> String {
    TAG_PAGE.iter().find(|k| k.id == id).map_or_else(String::new, |k| platform(k.keys))
}

/// The help line while no row is current: the keys that drive the rows,
/// each from this table as the platform writes it.
pub fn hint() -> String {
    format!("{} {} rows · {} edits · {} next row · {} every key", keys("up"), keys("down"), keys("edit"), keys("next"), keys("help"))
}

/// The keys of `id` for a part's tooltip and its menu row.
pub(crate) fn bound(id: &str) -> Bound {
    TAG_PAGE.iter().find(|k| k.id == id).map_or(Bound::None, |k| Bound::Own(k.keys))
}

/// `words` and the keys of `id`, as a tooltip shows them: `Save  ⌘S`.
pub fn tip(words: &str, id: &str) -> String {
    match keys(id) {
        k if k.is_empty() => words.to_owned(),
        k => format!("{words}  {k}"),
    }
}

/// `keys` (the Mac's glyphs) as this platform writes them.
pub fn platform(keys: &str) -> String {
    if cfg!(target_os = "macos") { keys.to_owned() } else { words(keys) }
}

/// The Mac's glyphs as words: `⇧⌘Z` is `Shift+Ctrl+Z`.
fn words(keys: &str) -> String {
    let mut out = String::new();
    let mut rest = keys;
    'outer: while !rest.is_empty() {
        for (glyph, word) in MODS {
            if let Some(r) = rest.strip_prefix(glyph) {
                out.push_str(word);
                rest = r;
                continue 'outer;
            }
        }
        for (glyph, word) in [("\u{23ce}", "Enter"), ("\u{232b}", "Backspace"), ("\u{238b}", "Esc")] {
            if let Some(r) = rest.strip_prefix(glyph) {
                out.push_str(word);
                rest = r;
                continue 'outer;
            }
        }
        let c = rest.chars().next().unwrap_or_default();
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// A shell chord in the Mac's glyphs: `Shift+Cmd+Z` is `⇧⌘Z`.
fn glyphs(chord: &crate::app::shortcuts::Chord) -> String {
    if chord.shift && !chord.alt && !chord.ctrl && !chord.cmd {
        match chord.key {
            "/" => return "?".into(),
            "=" => return "+".into(),
            _ => {}
        }
    }
    let mut s = String::new();
    for (on, glyph) in [(chord.ctrl, "\u{2303}"), (chord.alt, "\u{2325}"), (chord.shift, "\u{21e7}"), (chord.cmd, "\u{2318}")] {
        if on {
            s.push_str(glyph);
        }
    }
    s.push_str(match chord.key {
        "Enter" => "\u{23ce}",
        "Backspace" => "\u{232b}",
        "Escape" => "\u{238b}",
        "Up" => "\u{2191}",
        "Down" => "\u{2193}",
        "Left" => "\u{2190}",
        "Right" => "\u{2192}",
        key => key,
    });
    s
}

/// Resolve only tag panel chords. Shell commands still use the same
/// table through Studio::shortcuts. Cache the join outside the frame loop.
pub(crate) fn pressed(ui: &dear_imgui_rs::Ui) -> Option<&'static str> {
    use crate::app::shortcuts::{Chord, Context, TABLE};
    static BINDINGS: std::sync::OnceLock<Vec<(Chord, &'static str)>> = std::sync::OnceLock::new();
    let bindings = BINDINGS.get_or_init(|| TABLE.iter().filter(|s| s.context == Context::TagData)
        .filter_map(|s| {
            let text = glyphs(&s.chord);
            TAG_PAGE.iter().find(|k| k.keys == text).map(|k| (s.chord, k.id))
        }).collect());
    let io = ui.io();
    let mods = (io.key_ctrl() || io.key_super(), io.key_shift(), io.key_alt());
    if mods == (false, false, false) && ui.is_key_pressed(dear_imgui_rs::Key::KeypadAdd) {
        return Some("add");
    }
    bindings.iter().find_map(|(c, id)| {
        let repeat = matches!(c.key, "Up" | "Down" | "Left" | "Right");
        (mods == (c.cmd, c.shift, c.alt)
            && crate::ui::interact::key_of(c.key).is_some_and(|k| ui.is_key_pressed_with_repeat(k, repeat)))
            .then_some(*id)
    })
}

pub(in crate::ui) fn sheet(ui: &dear_imgui_rs::Ui, open: &mut bool) {
    use crate::{theme, ui::controls};
    controls::dialog(ui, "Tag data shortcuts###tag-shortcuts", open, [740.0, 400.0], [980.0, 620.0], || {
        let width = ui.content_region_avail()[0] / 3.0;
        let start = ui.cursor_pos();
        let pitch = theme::row_h();
        let rows = TAG_PAGE.len().div_ceil(3);
        for (i, key) in TAG_PAGE.iter().enumerate() {
            let x = start[0] + (i / rows) as f32 * width;
            ui.set_cursor_pos([x, start[1] + (i % rows) as f32 * pitch]);
            ui.text_colored(theme::ACCENT_BRIGHT, platform(key.keys));
            ui.same_line_with_pos(x + 78.0);
            let shown = controls::fit_text(ui, key.words, width - 84.0);
            ui.text(&shown);
            if shown != key.words {
                ui.set_item_tooltip(key.words);
            }
        }
        false
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::shortcuts::{self, Command};

    /// Where the shell binds a key the page names, both say one chord.
    #[test]
    fn the_page_says_the_shells_chords() {
        let data: Vec<_> = shortcuts::TABLE.iter().filter(|s| s.context == shortcuts::Context::TagData).collect();
        for row in &data {
            let glyph = glyphs(&row.chord);
            assert_eq!(TAG_PAGE.iter().filter(|k| k.keys == glyph).count(), 1, "{glyph}");
        }
        for id in ["up", "down", "left", "right", "edit", "play", "next", "previous", "escape", "menu",
            "revert", "revert_disc", "section_up", "section_down", "jump", "find_next", "find_previous",
            "add", "remove", "duplicate", "move_up", "move_down", "help"] {
            let page = TAG_PAGE.iter().find(|k| k.id == id).unwrap();
            assert!(data.iter().any(|r| glyphs(&r.chord) == page.keys), "{id}");
        }
        for (id, command) in [
            ("save", Command::Save),
            ("undo", Command::Undo),
            ("redo", Command::Redo),
            ("find", Command::Find),
            ("back", Command::ChainBack),
            ("forward", Command::ChainForward),
            ("aside", Command::ToggleAside),
            ("tab_1", Command::TagTab(1)),
            ("tab_5", Command::TagTab(5)),
        ] {
            let bound = shortcuts::all()
                .into_iter()
                .find(|r| r.run == shortcuts::Run::Shell(command))
                .map(|r| glyphs(&r.chord))
                .unwrap_or_else(|| panic!("{id}: no shell row"));
            let page = TAG_PAGE.iter().find(|k| k.id == id).unwrap().keys;
            assert_eq!(page, bound, "{id}");
        }
    }

    #[test]
    fn ids_are_unique_and_keys_read_as_words_elsewhere() {
        for (i, a) in TAG_PAGE.iter().enumerate() {
            assert!(TAG_PAGE[i + 1..].iter().all(|b| b.id != a.id), "{}", a.id);
        }
        assert_eq!(words("\u{21e7}\u{2318}Z"), "Shift+Ctrl+Z");
        assert_eq!(words("\u{2325}\u{2318}\u{232b}"), "Alt+Ctrl+Backspace");
        assert_eq!(tip("Save", "save"), format!("Save  {}", platform("\u{2318}S")));
        assert_eq!(tip("Nothing", "nope"), "Nothing");
    }
}
