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
//!
//! The mouse button going down on the list takes the focus from the box
//! before a row's click lands (on release). So a press that starts on the
//! list neither commits the typed text nor closes the list
//! ([`Open::press`]); the text is committed by a later click elsewhere if
//! the press chose nothing.
use dear_imgui_rs::{Key, MouseButton, WindowFlags};
use map::TagId;

use super::{Cx, Row, le, rows};
use crate::app::tag_doc::strings::{self, Found, Match};
use crate::app::{Action, TagAction, TagDoc};
use crate::theme;
use crate::ui::kit::button::Button;
use crate::ui::kit::field::{Boxed, typed};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row as list_row;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch;
use crate::ui::kit::menu::rule;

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
    /// The list window's corners as last drawn (empty before that).
    rect: [[f32; 2]; 2],
    /// The mouse button is down from a press on the list.
    held: bool,
    /// A press on the list took the focus, so leaving the box has not
    /// committed the text yet.
    owed: bool,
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
            rect: [[0.0; 2]; 2],
            held: false,
            owed: false,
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

    /// Whether this frame belongs to a press that started on the list,
    /// its release frame included.
    fn press(&mut self, clicked: bool, down: bool, mouse: [f32; 2]) -> bool {
        if clicked {
            let [min, max] = self.rect;
            self.held = (0..2).all(|i| mouse[i] >= min[i] && mouse[i] < max[i]);
        }
        let on_list = self.held;
        self.held &= down;
        on_list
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

/// What the box says of text the map has no string for, before it is
/// committed: **Add as new string ID** writes it.
pub(super) const NEW_STRING: &str = "New string";

/// Whether the box shows [`NEW_STRING`]: text typed, changed from the
/// field's, that the map has no string for.
pub(super) fn is_new(typed: &str, current: &str, exact: Option<u32>) -> bool {
    !typed.is_empty() && typed != current && exact.is_none()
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

/// Whether the list closes on a frame where no row or **Add** was taken,
/// and what that does. `idle`: neither the box nor a press on the list is
/// in progress. `owed`: see [`Open::owed`].
fn dismiss(
    typed: &str,
    current: &str,
    found: &Found,
    owed: bool,
    escape: bool,
    clicked_away: bool,
    idle: bool,
) -> Option<Commit> {
    if escape {
        return Some(Commit::Close);
    }
    if clicked_away {
        if !owed {
            return Some(Commit::Close);
        }
        return Some(match commit(typed, current, found, None, false) {
            Commit::Keep => Commit::Close,
            c => c,
        });
    }
    (idle && typed == current).then_some(Commit::Close)
}

impl Cx<'_, '_> {
    /// The row's string ID box (`b` its bytes): the text of its value, the
    /// list while editing, and the Add row for new text.
    pub(super) fn string_id(&mut self, r: &Row, b: &[u8], width: f32) {
        let ui = self.ui;
        let (a, f) = (r.address, r.field);
        let key = (self.tag, a);
        let v = le(b, 0, 4) as u32;
        let current = match self.doc.string(v) {
            Some(s) => s.to_owned(),
            None if v == u32::MAX => String::new(),
            None => format!("#{v:#010x}"),
        };
        let facts = self.facts(r);
        let change = self.change(r);
        let text = self.st.text.entry(key).or_insert_with(|| current.clone());
        let boxed = Boxed { tip: rows::tip(r, &facts), width, icon: Some(Icon::Label), change, ..Boxed::default() };
        let entered = boxed.show(ui, |w| typed(ui, "##v", text, "None", w));
        let active = ui.is_item_active();
        let left = ui.is_item_deactivated_after_edit() || (ui.is_item_active() && ui.is_key_pressed(Key::Tab));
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
        open.width = max[0] - min[0];
        // Text the map has no string for says so in the box before it is
        // committed.
        if active && is_new(&typed, &current, open.found.exact) {
            let w = ui.calc_text_size(NEW_STRING)[0];
            let x = max[0] - w - space::FIELD;
            if x > min[0] + ui.calc_text_size(&typed)[0] + 16.0 {
                touch::text(ui, &theme::paint(), x, min[1], size::FIELD, w + 1.0, theme::WARN, NEW_STRING);
            }
        }
        if active && ui.is_key_pressed(Key::DownArrow) {
            open.step(true);
        }
        if active && ui.is_key_pressed(Key::UpArrow) {
            open.step(false);
        }
        let clicked = ui.is_mouse_clicked(MouseButton::Left);
        let on_list = open.press(clicked, ui.is_mouse_down(MouseButton::Left), ui.mouse_pos());
        open.owed |= left && on_list;
        let mut done = None;
        if entered || (left && !on_list) {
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
        if done.is_none() {
            let mut rect = open.rect;
            let flags = WindowFlags::NO_DECORATION
                | WindowFlags::ALWAYS_AUTO_RESIZE
                | WindowFlags::NO_SAVED_SETTINGS
                | WindowFlags::NO_FOCUS_ON_APPEARING
                | WindowFlags::NO_NAV
                | WindowFlags::NO_DOCKING;
            let open = &*open;
            crate::ui::controls::anchored_window(ui, &format!("##string-ids-{:x}-{a:x}", self.tag.0), crate::ui::controls::Host::point(open.anchor), crate::ui::controls::Anchor::TopLeft, [0.0, 0.0], flags)
                .build(|| {
                    // Over the panel that holds the box, even once it is
                    // clicked (a plain window falls behind it).
                    unsafe {
                        dear_imgui_rs::sys::igBringWindowToDisplayFront(dear_imgui_rs::sys::igGetCurrentWindow())
                    };
                    (chosen, add) = list(ui, open, &typed);
                    let ([x, y], [w, h]) = (ui.window_pos(), ui.window_size());
                    rect = [[x, y], [x + w, y + h]];
                });
            if let Some(open) = self.st.strings.as_mut() {
                open.rect = rect;
            }
        }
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
        } else if done.is_none()
            && let Some(open) = self.st.strings.as_ref()
        {
            done = dismiss(
                &typed,
                &current,
                &open.found,
                open.owed,
                ui.is_key_pressed(Key::Escape),
                clicked && !hovered && !on_list && !active,
                !active && !on_list,
            );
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
    // The rows fill the window, which is as wide as the field.
    ui.dummy([(open.width - 2.0 * theme::GAP).max(1.0), 0.0]);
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
            rule(ui);
        }
        let note = if m.added { "added, unsaved" } else if m.close { "close" } else { "" };
        let id = format!("string-{i}");
        let row = list_row::Row::new(&id, &m.text).list().note(note).does("Uses this string").selected(open.pick == Some(i), true);
        if row.show(ui).clicked {
            chosen = Some(m.value);
        }
    }
    let mut add = false;
    if found.exact.is_none() && !typed.is_empty() {
        if shown > 0 {
            rule(ui);
        }
        let tone = if open.asked { theme::WARN } else { theme::DIM };
        ui.text_colored(tone, format!("\"{typed}\" is not in this map"));
        add = Button::new("string-id-add", "Add as new string ID", "Adds it and uses it here in one undo step. It is written when you save the map")
            .icon(Icon::New)
            .beside_field()
            .off(open.problem.as_deref())
            .show(ui);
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

    /// An open list drawn from (0, 20) to (100, 80).
    fn drawn() -> Open {
        let mut o = Open::new((TagId(1), 0));
        o.rect = [[0.0, 20.0], [100.0, 80.0]];
        o
    }

    #[test]
    fn a_press_on_the_list_lasts_until_its_release_frame() {
        let mut o = drawn();
        assert!(o.press(true, true, [5.0, 30.0]));
        // Dragging off the list does not end it.
        assert!(o.press(false, true, [500.0, 500.0]));
        assert!(o.press(false, false, [5.0, 30.0]));
        assert!(!o.press(false, false, [5.0, 30.0]));
    }

    #[test]
    fn a_press_elsewhere_or_before_the_list_is_drawn_is_not_on_it() {
        assert!(!drawn().press(true, true, [5.0, 10.0]));
        assert!(!drawn().press(true, true, [100.0, 30.0]));
        assert!(!Open::new((TagId(1), 0)).press(true, true, [0.0, 0.0]));
    }

    #[test]
    fn an_unchanged_box_keeps_its_list_while_a_row_is_pressed() {
        let f = found(None, &["rifle_heavy"]);
        assert_eq!(dismiss("", "", &f, false, false, false, false), None);
        assert_eq!(dismiss("", "", &f, false, false, false, true), Some(Commit::Close));
    }

    #[test]
    fn text_a_list_press_did_not_commit_is_committed_by_a_click_away() {
        let exact = found(Some(7), &["rifle", "rifle_heavy"]);
        // After the press chose nothing, the list stays.
        assert_eq!(dismiss("rifle", "old", &exact, true, false, false, true), None);
        assert_eq!(dismiss("rifle", "old", &exact, true, false, true, true), Some(Commit::Set(7)));
        assert_eq!(dismiss("", "old", &found(None, &[]), true, false, true, true), Some(Commit::Clear));
    }

    #[test]
    fn a_click_away_never_adds_new_text_and_escape_never_commits() {
        assert_eq!(dismiss("brand_new", "old", &found(None, &[]), true, false, true, true), Some(Commit::Close));
        assert_eq!(dismiss("rifle", "old", &found(Some(7), &["rifle"]), true, true, false, true), Some(Commit::Close));
    }

    /// The box says `New string` only for changed text the map lacks.
    #[test]
    fn new_text_says_new_string_before_it_is_committed() {
        assert!(is_new("plasma_rifle_new", "plasma_rifle", None));
        assert!(!is_new("plasma_rifle", "plasma_rifle", None), "unchanged");
        assert!(!is_new("", "plasma_rifle", None), "cleared");
        assert!(!is_new("plasma_pistol", "plasma_rifle", Some(7)), "the map has it");
    }
}
