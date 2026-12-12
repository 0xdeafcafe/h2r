//! A string ID field's box: type to search the map's strings, pick one
//! from the list under the box, or add the text as a new string after
//! saying so. See docs/apps/studio/string-ids.md.
//!
//! The list ([`crate::app::tag_doc::strings::find`]) opens while the box is
//! being typed in and stays until the text is set, Esc, or a click
//! elsewhere. ↑/↓ move through it; Enter sets the picked string, or the
//! text if the map has it. Text the map lacks is never added by Enter or
//! by leaving the box: the list says it is new, shows close names first
//! (another case or separator, or one letter off) and offers **Add as new
//! string ID**, off with the reason when the text cannot be one
//! ([`TagDoc::check_new_string`]). Adding is a [`TagAction::SetString`]:
//! one undo step with the write, saved with the map.
use dear_imgui_rs::{Condition, Key, MouseButton, WindowFlags};
use map::TagId;
use tags::registry::Field;

use super::{Cx, le};
use crate::app::tag_doc::strings::{self, Found, Match};
use crate::app::{Action, TagAction, TagDoc};
use crate::theme::{self, icon};

/// The list under one string ID box, while open.
pub(super) struct Open {
    key: (TagId, u32),
    /// The text listed for, and the document revision it was listed at.
    query: String,
    rev: u64,
    found: Found,
    /// Why the text cannot be added as it is (None: it can, or it is a
    /// string the map has).
    problem: Option<String>,
    /// The highlighted suggestion (↑/↓), if any.
    pick: Option<usize>,
    /// Enter was pressed on text the map lacks: the Add row is the answer.
    asked: bool,
    /// Where the list hangs: the box's bottom left, and its width.
    anchor: [f32; 2],
    width: f32,
}

impl Open {
    fn new(key: (TagId, u32)) -> Self {
        Self {
            key,
            query: String::new(),
            rev: u64::MAX,
            found: Found::default(),
            problem: None,
            pick: None,
            asked: false,
            anchor: [0.0; 2],
            width: 0.0,
        }
    }

    /// List again when the text or the document changed.
    fn refresh(&mut self, doc: &TagDoc, typed: &str) {
        if self.query == typed && self.rev == doc.rev() {
            return;
        }
        self.found = doc.string_matches(typed, strings::SHOWN);
        self.problem = match self.found.exact {
            Some(_) => None,
            None if typed.is_empty() => None,
            None => doc.check_new_string(typed).err(),
        };
        if self.query != typed {
            self.pick = None;
            self.asked = false;
        }
        self.query = typed.to_owned();
        self.rev = doc.rev();
    }

    fn step(&mut self, down: bool) {
        let n = self.found.matches.len();
        if n == 0 {
            self.pick = None;
            return;
        }
        self.pick = Some(match (self.pick, down) {
            (None, true) => 0,
            (None, false) => n - 1,
            (Some(i), true) => (i + 1) % n,
            (Some(i), false) => (i + n - 1) % n,
        });
    }
}

/// What finishing an edit of the box does.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Commit {
    /// Nothing changed: close.
    Close,
    /// Set the field to this string ID's value.
    Set(u32),
    /// Set the field to no string.
    Clear,
    /// New text: keep the list open on its Add row (Enter asks; leaving
    /// the box keeps it until a click elsewhere reverts it).
    Ask,
    Keep,
}

/// What Enter (`entered`) or leaving the box does with `typed`: the picked
/// suggestion wins on Enter; text the map has sets it; text it lacks is
/// never added here.
pub(super) fn commit(typed: &str, current: &str, found: &Found, pick: Option<&Match>, entered: bool) -> Commit {
    if entered && let Some(m) = pick {
        return Commit::Set(m.value);
    }
    if typed == current {
        return Commit::Close;
    }
    if typed.is_empty() {
        return Commit::Clear;
    }
    match found.exact {
        Some(v) => Commit::Set(v),
        None if entered => Commit::Ask,
        None => Commit::Keep,
    }
}

impl Cx<'_, '_> {
    /// The string ID box at `a` (`b` its bytes): the text of its value, the
    /// list while editing, and the Add row for new text.
    pub(super) fn string_id(&mut self, a: u32, f: &Field, b: &[u8]) {
        let ui = self.ui;
        let key = (self.tag, a);
        let v = le(b, 0, 4) as u32;
        let current = match self.doc.string(v) {
            Some(s) => s.to_owned(),
            None if v == u32::MAX => String::new(),
            None => format!("#{v:#010x}"),
        };
        let text = self.st.text.entry(key).or_insert_with(|| current.clone());
        let entered = ui
            .input_text("##v", text)
            .hint("no string")
            .enter_returns_true(true)
            .build();
        let active = ui.is_item_active();
        let left = ui.is_item_deactivated_after_edit();
        let hovered = ui.is_item_hovered();
        let (min, max) = (ui.item_rect_min(), ui.item_rect_max());
        let typed = text.clone();
        let mine = self.st.strings.as_ref().is_some_and(|o| o.key == key);
        if active && !mine {
            self.st.strings = Some(Open::new(key));
        }
        let Some(open) = self.st.strings.as_mut().filter(|o| o.key == key) else {
            if !active {
                // Follow the field (undo, another element) while not typing.
                self.st.text.insert(key, current);
            }
            return;
        };
        open.refresh(self.doc, &typed);
        open.anchor = [min[0], max[1] + 2.0];
        open.width = (max[0] - min[0]).max(super::TEXT_BOX);
        if active && ui.is_key_pressed(Key::DownArrow) {
            open.step(true);
        }
        if active && ui.is_key_pressed(Key::UpArrow) {
            open.step(false);
        }
        let mut done = None;
        if entered || left {
            let pick = open.pick.and_then(|i| open.found.matches.get(i));
            match commit(&typed, &current, &open.found, pick, entered) {
                Commit::Ask => open.asked = true,
                Commit::Keep => {}
                c => done = Some(c),
            }
        }
        // The list: suggestions, the new-text row, and what keys do.
        let mut chosen = None;
        let mut add = false;
        let mut list_hovered = false;
        if done.is_none() {
            let flags = WindowFlags::NO_DECORATION
                | WindowFlags::ALWAYS_AUTO_RESIZE
                | WindowFlags::NO_SAVED_SETTINGS
                | WindowFlags::NO_FOCUS_ON_APPEARING
                | WindowFlags::NO_NAV
                | WindowFlags::NO_DOCKING;
            let open = &*open;
            ui.window(format!("##string-ids-{:x}-{a:x}", self.tag.0))
                .flags(flags)
                .position(open.anchor, Condition::Always)
                .build(|| {
                    // Over the panel that holds the box, even once it is
                    // clicked (a plain window falls behind it).
                    unsafe {
                        dear_imgui_rs::sys::igBringWindowToDisplayFront(dear_imgui_rs::sys::igGetCurrentWindow())
                    };
                    list_hovered = ui.is_window_hovered();
                    (chosen, add) = list(ui, open, &typed);
                });
        }
        let clicked_away = ui.is_mouse_clicked(MouseButton::Left) && !hovered && !list_hovered && !active;
        if let Some(v) = chosen {
            done = Some(Commit::Set(v));
        } else if add {
            self.actions.push(Action::Tag(TagAction::SetString {
                tag: self.tag,
                address: a,
                text: typed.clone(),
                label: f.name.clone(),
            }));
            done = Some(Commit::Close);
        } else if done.is_none() && (ui.is_key_pressed(Key::Escape) || clicked_away || (!active && typed == current)) {
            done = Some(Commit::Close);
        }
        let Some(c) = done else {
            return;
        };
        let to = match c {
            Commit::Set(id) => Some(id),
            Commit::Clear => Some(u32::MAX),
            _ => None,
        };
        if let Some(id) = to.filter(|id| *id != v) {
            // One undo step of its own, not merged into a drag.
            self.write(a, id.to_le_bytes().to_vec(), &f.name);
            self.actions.push(Action::Tag(TagAction::Seal));
        }
        self.st.strings = None;
        // The box shows the field again (the write lands next frame).
        self.st.text.remove(&key);
    }
}

/// Draw the list for `typed`; returns a suggestion clicked (its value) and
/// whether **Add as new string ID** was pressed.
fn list(ui: &dear_imgui_rs::Ui, open: &Open, typed: &str) -> (Option<u32>, bool) {
    let found = &open.found;
    let mut chosen = None;
    let shown = found.matches.len();
    if typed.is_empty() {
        ui.text_disabled(format!("{} strings in this map", found.total));
    } else if found.total == 0 {
        ui.text_disabled("No string in this map has that text");
    } else if shown < found.total {
        ui.text_disabled(format!("{shown} of {} strings", found.total));
    }
    let first_close = found.matches.first().is_some_and(|m| m.close);
    if first_close {
        ui.text_colored(theme::WARN, "Did you mean");
    }
    for (i, m) in found.matches.iter().enumerate() {
        if i > 0 && found.matches[i - 1].close && !m.close {
            ui.separator();
        }
        let label = format!("{}##s{i}", m.text);
        if ui
            .selectable_config(&label)
            .selected(open.pick == Some(i))
            .size([open.width - 16.0, 0.0])
            .build()
        {
            chosen = Some(m.value);
        }
        if m.added || m.close {
            let note = if m.added { "added, unsaved" } else { "close" };
            ui.same_line();
            ui.text_disabled(note);
        }
    }
    let mut add = false;
    if found.exact.is_none() && !typed.is_empty() {
        if shown > 0 {
            ui.separator();
        }
        let tone = if open.asked { theme::WARN } else { theme::DIM };
        ui.text_colored(tone, format!("{} \"{typed}\" is not in this map", icon::ALERT));
        add = crate::ui::controls::action_off(
            ui,
            &format!("{} Add as new string ID", icon::PLUS),
            "string-id-add",
            open.problem.as_deref(),
        );
        if open.problem.is_none() && ui.is_item_hovered() {
            ui.set_item_tooltip(
                "Added after the map's own strings and set here, one undo step; written when the map is saved",
            );
        }
    }
    ui.text_disabled("Up/Down choose · Enter set · Esc cancel");
    (chosen, add)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(exact: Option<u32>, texts: &[&str]) -> Found {
        Found {
            matches: texts
                .iter()
                .enumerate()
                .map(|(i, t)| Match { text: (*t).into(), value: i as u32, added: false, close: false })
                .collect(),
            total: texts.len(),
            exact,
        }
    }

    #[test]
    fn enter_sets_the_picked_string_over_the_text() {
        let f = found(None, &["plasma_rifle", "plasma_pistol"]);
        assert_eq!(commit("plasma", "", &f, f.matches.get(1), true), Commit::Set(1));
        // Leaving the box does not take the highlighted one.
        assert_eq!(commit("plasma", "", &f, f.matches.get(1), false), Commit::Keep);
    }

    #[test]
    fn text_the_map_has_sets_on_enter_or_leaving() {
        let f = found(Some(7), &["rifle"]);
        assert_eq!(commit("rifle", "", &f, None, true), Commit::Set(7));
        assert_eq!(commit("rifle", "", &f, None, false), Commit::Set(7));
    }

    #[test]
    fn new_text_is_never_added_without_add() {
        let f = found(None, &[]);
        assert_eq!(commit("brand_new", "old", &f, None, true), Commit::Ask);
        assert_eq!(commit("brand_new", "old", &f, None, false), Commit::Keep);
    }

    #[test]
    fn unchanged_closes_and_empty_clears() {
        let f = found(Some(3), &["old"]);
        assert_eq!(commit("old", "old", &f, None, true), Commit::Close);
        assert_eq!(commit("", "old", &found(None, &[]), None, false), Commit::Clear);
    }

    #[test]
    fn arrows_wrap_through_the_list() {
        let mut o = Open::new((TagId(1), 0));
        o.found = found(None, &["a", "b", "c"]);
        o.step(false);
        assert_eq!(o.pick, Some(2));
        o.step(true);
        assert_eq!(o.pick, Some(0));
        o.found = found(None, &[]);
        o.step(true);
        assert_eq!(o.pick, None);
    }
}
