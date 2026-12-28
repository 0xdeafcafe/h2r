//! A string id: a name the game matches things by, and how many places use
//! it.
//!
//! It is typed straight into the field. While it is, the strings that fit
//! are listed under it: Up and Down walk them, Return uses the one marked,
//! or the text when the level has it. Text the level lacks is never made by
//! Return or by leaving the field, so a typo makes no string: the list says
//! it is new and **New** makes it.
//!
//! The mouse button going down on the list takes the keyboard from the
//! field before a row's click lands (on its release). So a press that began
//! on the list neither takes the typed text nor closes the list
//! ([`Typing::press`]); a later click elsewhere takes it, if the press chose
//! nothing.

use dear_imgui_rs::{Key, MouseButton, Ui, WindowFlags, sys};

use super::button::Button;
use super::field::{ActionBounds, Boxed, Change, action_end, action_pitch, field_action, field_off, typed};
use super::icon::Icon;
use super::menu;
use super::row::{self, Row};
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{end_at, text};
use crate::theme;
use crate::ui::kit::anchored::Anchor;
use crate::ui::kit::anchored::Host;

/// A string the level knows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Known {
    pub name: String,
    /// How many places use it, once they are counted.
    pub used: Option<usize>,
    /// Made since the level was opened, and not saved.
    pub yours: bool,
    /// Not what was typed, but one letter or a separator off it.
    pub near: bool,
}

/// What fits the text that is typed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Found {
    /// The best first, those that are [`Known::near`] before the rest.
    pub list: Vec<Known>,
    /// How many there are in all.
    pub total: usize,
    /// The level has this very text.
    pub exact: bool,
    /// Why the text cannot be a string.
    pub refused: Option<String>,
}

/// What was asked of a [`StringField`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum StringHit {
    /// Use this string; "" for none.
    Set(String),
    /// Make this string, and use it.
    New(String),
    /// Show the string and what uses it.
    Open,
}

/// The one string field of a page that is typed in, and its list.
#[derive(Default)]
pub(crate) struct Typing {
    /// Which field, by its item.
    of: Option<u32>,
    /// The frames left to send the keyboard to the field: its arrow was
    /// pressed, which lists the strings at once.
    waits: u8,
    text: String,
    /// What the list was found for.
    asked: Option<(String, u64)>,
    found: Found,
    /// The row marked with Up and Down.
    pick: Option<usize>,
    /// Return was pressed on text the level lacks: **New** is the answer.
    insist: bool,
    /// Where the list lies, once it was drawn.
    rect: [[f32; 2]; 2],
    /// The mouse button is down from a press on the list.
    held: bool,
    /// A press on the list took the keyboard, so leaving the field has not
    /// taken the typed text yet.
    owed: bool,
}

/// What finishing the text does.
#[derive(Debug, PartialEq, Eq)]
enum Commit {
    /// Nothing changed.
    Close,
    Set(String),
    /// Text the level lacks: Return asks for **New**, and leaving the field
    /// keeps the list until a click elsewhere.
    Ask,
    Keep,
}

/// How long a field takes to have the keyboard once it is sent there.
const WAITS: u8 = 4;

impl Typing {
    fn begin(&mut self, of: u32) {
        *self = Self { of: Some(of), ..Self::default() };
    }

    /// Look again where the text or the strings changed.
    fn refresh(&mut self, stamp: u64, find: impl FnOnce(&str) -> Found) {
        if self.asked.as_ref().is_some_and(|(text, at)| *text == self.text && *at == stamp) {
            return;
        }
        if self.asked.as_ref().is_none_or(|(text, _)| *text != self.text) {
            self.pick = None;
            self.insist = false;
        }
        self.found = find(&self.text);
        self.asked = Some((self.text.clone(), stamp));
    }

    /// Whether this frame is part of a press that began on the list, the
    /// frame it ends in too.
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
        let n = self.found.list.len();
        self.pick = match (self.pick, down) {
            _ if n == 0 => None,
            (None, true) => Some(0),
            (None, false) => Some(n - 1),
            (Some(i), true) => Some((i + 1) % n),
            (Some(i), false) => Some((i + n - 1) % n),
        };
    }
}

/// What Return (`entered`) or leaving the field does with `typed`: the row
/// marked wins on Return, and text the level lacks is never made here.
fn commit(typed: &str, value: &str, found: &Found, pick: Option<&Known>, entered: bool) -> Commit {
    if entered && let Some(known) = pick {
        return Commit::Set(known.name.clone());
    }
    if typed == value {
        return Commit::Close;
    }
    match typed.is_empty() || found.exact {
        true => Commit::Set(typed.to_owned()),
        false if entered => Commit::Ask,
        false => Commit::Keep,
    }
}

/// Whether the list closes in a frame where nothing in it was taken, and
/// what that does. `idle`: neither the field nor a press on the list is
/// going on. `owed`: see [`Typing::owed`].
fn dismiss(typed: &str, value: &str, found: &Found, owed: bool, escape: bool, away: bool, idle: bool) -> Option<Commit> {
    if escape || (away && !owed) {
        return Some(Commit::Close);
    }
    if away {
        return Some(match commit(typed, value, found, None, false) {
            Commit::Keep => Commit::Close,
            done => done,
        });
    }
    (idle && typed == value).then_some(Commit::Close)
}

/// What the field says of changed text the level has no string for.
const NEW: &str = "New string";

fn is_new(typed: &str, value: &str, found: &Found) -> bool {
    !typed.is_empty() && typed != value && !found.exact
}

fn item(label: &str) -> u32 {
    let label = std::ffi::CString::new(label).unwrap_or_default();
    // SAFETY: hashes a string that outlives the call, on the UI thread.
    unsafe { sys::igGetID_Str(label.as_ptr()) }
}

/// A string id's field: typed in as it stands, how many places use the
/// string at its right, then open and pick.
#[derive(Clone, Copy, Debug)]
pub(crate) struct StringField<'a> {
    pub id: &'a str,
    pub tip: Tip<'a>,
    /// "" for none.
    pub value: &'a str,
    /// How many places use it, once they are counted.
    pub used: Option<usize>,
    /// Another number when the strings, or their counts, are others.
    pub stamp: u64,
    pub width: f32,
    pub change: Change,
    /// Why it cannot be changed. What uses it still opens.
    pub off: Option<&'a str>,
}

impl StringField<'_> {
    /// `find` answers the strings that fit a text. The part typed in stays
    /// the last item.
    pub(crate) fn show(&self, ui: &Ui, typing: &mut Typing, find: impl FnOnce(&str) -> Found) -> Option<StringHit> {
        self.show_measured(ui, typing, &mut ActionBounds::default(), find)
    }

    pub(crate) fn show_measured(
        &self, ui: &Ui, typing: &mut Typing, bounds: &mut ActionBounds, find: impl FnOnce(&str) -> Found,
    ) -> Option<StringHit> {
        *bounds = ActionBounds::default();
        let [x, y] = ui.cursor_screen_pos();
        let max = [x + self.width, y + size::field()];
        let can_open = !self.value.is_empty();
        let tools_w = (1 + usize::from(can_open)) as f32 * action_pitch() + action_end();
        let tools = max[0] - tools_w;
        let disabled = self.off.is_some() || crate::ui::kit::touch::disabled::off_now().is_some();
        let input = format!("##{}", self.id);
        let me = item(&input);
        let mine = typing.of == Some(me);
        let mut words = if mine { std::mem::take(&mut typing.text) } else { self.value.to_owned() };
        if mine && typing.waits == WAITS && !disabled {
            ui.set_keyboard_focus_here();
        }

        let used = self.used.filter(|_| !mine && !self.value.is_empty()).map(|n| format!("used by {n}"));
        let used_w = used.as_ref().map_or(0.0, |words| ui.calc_text_size(words)[0].ceil());
        let used = used.filter(|_| tools - x >= used_w + 64.0);
        let trail = used.as_ref().map_or(0.0, |_| used_w + 2.0 * space::icon());
        let off = field_off(ui, self.off);
        let boxed = Boxed { tip: self.tip, width: self.width, change: self.change, ..Boxed::default() };
        let entered = boxed.show(ui, |w| typed(ui, &input, &mut words, "None", (w - tools_w - trail).max(1.0)));
        let active = ui.is_item_active();
        let left = ui.is_item_deactivated_after_edit() || (active && ui.is_key_pressed(Key::Tab));
        let over = ui.is_item_hovered();
        drop(off);
        if let Some(used) = &used {
            let ink = if disabled { t::DISABLED } else { t::DIM };
            text(ui, &theme::paint(), tools - used_w - space::icon() * 0.5, y, size::field(), used_w + 1.0, ink, used);
        }
        let (mut hit, mut picks, mut picking) = (None, false, false);
        crate::ui::kit::popup_anchor::keep_last_item(|| {
            let does = match self.used {
                Some(1) => "Shows the string and the one place that uses it".to_owned(),
                Some(n) => format!("Shows the string and the {n} places that use it"),
                None => "Shows the string and everything that uses it".to_owned(),
            };
            if can_open && tools >= x {
                ui.set_cursor_screen_pos([tools, y]);
                let tip = Tip::new("Open", &does);
                let on = field_action(ui, &format!("{}-open", self.id), Icon::Open, tip, size::field(), None);
                bounds.open = Some(ActionBounds::area(&on));
                if on.clicked {
                    hit = Some(StringHit::Open);
                }
            }
            let pick_x = max[0] - action_pitch() - action_end();
            if pick_x >= x {
                ui.set_cursor_screen_pos([pick_x, y]);
                let tip = Tip::new("Pick", "Lists the level's strings").key(Bound::Focused("Return"));
                let on = field_action(ui, &format!("{}-pick", self.id), Icon::Search, tip, size::field(), self.off);
                bounds.pick = Some(ActionBounds::area(&on));
                picks = on.clicked;
                picking = on.held;
            }
            ui.set_cursor_screen_pos([x, y]);
            ui.dummy([self.width, size::field()]);
        });
        if disabled {
            if mine {
                *typing = Typing::default();
            }
            return hit;
        }
        if (active || picks) && !mine {
            typing.begin(me);
        }
        if typing.of != Some(me) {
            return hit;
        }
        typing.text = words;
        typing.waits = match typing.waits {
            _ if picks => WAITS,
            _ if active => 0,
            left => left.saturating_sub(1),
        };
        if typing.waits > 0 {
            crate::perf::keep_drawing("string list");
        }
        typing.refresh(self.stamp, find);

        // Text with no string says so before it is taken.
        if active && is_new(&typing.text, self.value, &typing.found) {
            let w = ui.calc_text_size(NEW)[0];
            let at = tools - w - space::FIELD;
            if at > x + ui.calc_text_size(&typing.text)[0] + 2.0 * space::edge() {
                text(ui, &theme::paint(), at, y, size::field(), w + 1.0, t::WARN, NEW);
            }
        }
        for (key, down) in [(Key::DownArrow, true), (Key::UpArrow, false)] {
            if active && ui.is_key_pressed(key) {
                typing.step(down);
            }
        }
        let clicked = ui.is_mouse_clicked(MouseButton::Left);
        let on_list = typing.press(clicked, ui.is_mouse_down(MouseButton::Left), ui.mouse_pos());
        typing.owed |= left && on_list;
        let mut done = None;
        if entered || (left && !on_list && !picking && typing.waits == 0) {
            let pick = typing.pick.and_then(|i| typing.found.list.get(i));
            match commit(&typing.text, self.value, &typing.found, pick, entered) {
                Commit::Ask => typing.insist = true,
                Commit::Keep => {}
                taken => done = Some(taken),
            }
        }
        if done.is_none() {
            match self.under(ui, typing, me, [x, max[1] + 2.0]) {
                Some(StringHit::New(name)) => {
                    *typing = Typing::default();
                    return Some(StringHit::New(name));
                }
                Some(StringHit::Set(name)) => done = Some(Commit::Set(name)),
                _ => {
                    let away = clicked && !over && !on_list && !active && !picking && typing.waits == 0;
                    let escape = ui.is_key_pressed(Key::Escape);
                    let idle = !active && !on_list && !picking && typing.waits == 0;
                    done = dismiss(&typing.text, self.value, &typing.found, typing.owed, escape, away, idle);
                }
            }
        }
        let Some(done) = done else { return hit };
        // The field shows the value again, which the page sets next frame.
        *typing = Typing::default();
        match done {
            Commit::Set(name) if name != self.value => Some(StringHit::Set(name)),
            _ => hit,
        }
    }

    /// The list, hung at `at`, over the panel that holds the field even once
    /// that is clicked.
    fn under(&self, ui: &Ui, typing: &mut Typing, me: u32, at: [f32; 2]) -> Option<StringHit> {
        let flags = WindowFlags::NO_DECORATION
            | WindowFlags::ALWAYS_AUTO_RESIZE
            | WindowFlags::NO_SAVED_SETTINGS
            | WindowFlags::NO_FOCUS_ON_APPEARING
            | WindowFlags::NO_NAV
            | WindowFlags::NO_DOCKING;
        let mut hit = None;
        let mut rect = typing.rect;
        let name = format!("##string-list-{me:x}");
        crate::ui::kit::anchored::anchored_window(ui, &name, Host::point(at), Anchor::TopLeft, [0.0, 0.0], flags).build(|| {
            // SAFETY: orders the window just begun, on the UI thread's context.
            unsafe { sys::igBringWindowToDisplayFront(sys::igGetCurrentWindow()) };
            hit = self.list(ui, typing);
            let ([x, y], [w, h]) = (ui.window_pos(), ui.window_size());
            rect = [[x, y], [x + w, y + h]];
        });
        typing.rect = rect;
        hit
    }

    fn list(&self, ui: &Ui, typing: &Typing) -> Option<StringHit> {
        let Found { list, total, exact, refused } = &typing.found;
        let mut hit = None;
        // The rows fill the window, which is as wide as the field.
        ui.dummy([(self.width - 2.0 * theme::GAP).max(1.0), 0.0]);
        let head = match (typing.text.is_empty(), *total) {
            (true, n) => format!("{n} strings in this level"),
            (false, 0) => "No string in this level has that text".to_owned(),
            (false, n) if list.len() < n => format!("{} of {n} strings", list.len()),
            _ if list.first().is_some_and(|k| k.near) => "Did you mean".to_owned(),
            (false, n) => format!("{n} strings"),
        };
        row::group(ui, &head);
        for (i, known) in list.iter().enumerate() {
            if i > 0 && list[i - 1].near && !known.near {
                menu::rule(ui);
            }
            let used = known.used.map(|n| format!("used by {n}"));
            let why = known.near.then_some("close").or(known.yours.then_some("yours"));
            let note = [why.map(str::to_owned), used].into_iter().flatten().collect::<Vec<_>>().join(", ");
            let id = format!("string-{i}");
            let row = Row::new(&id, &known.name).list().icon(Icon::Label).note(&note).does("Uses this string").selected(typing.pick == Some(i), true);
            if row.show(ui).clicked {
                hit = Some(StringHit::Set(known.name.clone()));
            }
        }
        if !exact && !typing.text.is_empty() {
            menu::rule(ui);
            let [x, y] = ui.cursor_screen_pos();
            let ink = if typing.insist { t::WARN } else { t::DIM };
            let words = format!("The level has no {}", typing.text);
            text(ui, &theme::paint(), x + space::edge(), y, size::row(), self.width - 2.0 * space::edge(), ink, &words);
            end_at(ui, [x, y + size::row()]);
            let new = Button::new("string-new", "New string", "Makes the string and uses it here, in one undo step. It is written when the level is saved");
            if new.icon(Icon::New).beside_field().off(refused.as_deref()).show(ui) {
                hit = Some(StringHit::New(typing.text.clone()));
            }
        }
        row::group(ui, "Up and Down choose, Return uses it, Esc leaves it");
        hit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(exact: bool, names: &[&str]) -> Found {
        let known = |name: &&str| Known { name: (*name).into(), ..Known::default() };
        Found { list: names.iter().map(known).collect(), total: names.len(), exact, refused: None }
    }

    fn set(name: &str) -> Commit {
        Commit::Set(name.into())
    }

    #[test]
    fn return_uses_the_marked_string_over_the_text() {
        let f = found(false, &["plasma_rifle", "plasma_pistol"]);
        assert_eq!(commit("plasma", "", &f, f.list.get(1), true), set("plasma_pistol"));
        // Leaving the field does not take the marked one.
        assert_eq!(commit("plasma", "", &f, f.list.get(1), false), Commit::Keep);
    }

    #[test]
    fn text_the_level_has_is_used_on_return_or_leaving() {
        let f = found(true, &["rifle"]);
        assert_eq!(commit("rifle", "", &f, None, true), set("rifle"));
        assert_eq!(commit("rifle", "", &f, None, false), set("rifle"));
    }

    #[test]
    fn new_text_is_never_made_without_new() {
        let f = found(false, &[]);
        assert_eq!(commit("brand_new", "old", &f, None, true), Commit::Ask);
        assert_eq!(commit("brand_new", "old", &f, None, false), Commit::Keep);
    }

    #[test]
    fn unchanged_text_closes_and_none_clears() {
        assert_eq!(commit("old", "old", &found(true, &["old"]), None, true), Commit::Close);
        assert_eq!(commit("", "old", &found(false, &[]), None, false), set(""));
    }

    #[test]
    fn the_arrows_go_round_the_list() {
        let mut typing = Typing { found: found(false, &["a", "b", "c"]), ..Typing::default() };
        typing.step(false);
        assert_eq!(typing.pick, Some(2));
        typing.step(true);
        assert_eq!(typing.pick, Some(0));
        typing.found = found(false, &[]);
        typing.step(true);
        assert_eq!(typing.pick, None);
    }

    /// A list drawn from (0, 20) to (100, 80).
    fn drawn() -> Typing {
        Typing { rect: [[0.0, 20.0], [100.0, 80.0]], ..Typing::default() }
    }

    #[test]
    fn a_press_on_the_list_lasts_until_the_frame_it_ends_in() {
        let mut typing = drawn();
        assert!(typing.press(true, true, [5.0, 30.0]));
        // Dragging off the list does not end it.
        assert!(typing.press(false, true, [500.0, 500.0]));
        assert!(typing.press(false, false, [5.0, 30.0]));
        assert!(!typing.press(false, false, [5.0, 30.0]));
    }

    #[test]
    fn a_press_elsewhere_or_before_the_list_is_drawn_is_not_on_it() {
        assert!(!drawn().press(true, true, [5.0, 10.0]));
        assert!(!drawn().press(true, true, [100.0, 30.0]));
        assert!(!Typing::default().press(true, true, [0.0, 0.0]));
    }

    #[test]
    fn an_unchanged_field_keeps_its_list_while_a_row_is_pressed() {
        let f = found(false, &["rifle_heavy"]);
        assert_eq!(dismiss("", "", &f, false, false, false, false), None);
        assert_eq!(dismiss("", "", &f, false, false, false, true), Some(Commit::Close));
    }

    #[test]
    fn text_a_press_on_the_list_did_not_take_is_taken_by_a_click_away() {
        let f = found(true, &["rifle", "rifle_heavy"]);
        // After the press chose nothing, the list stays.
        assert_eq!(dismiss("rifle", "old", &f, true, false, false, true), None);
        assert_eq!(dismiss("rifle", "old", &f, true, false, true, true), Some(set("rifle")));
        assert_eq!(dismiss("", "old", &found(false, &[]), true, false, true, true), Some(set("")));
    }

    #[test]
    fn a_click_away_never_makes_a_string_and_escape_takes_nothing() {
        assert_eq!(dismiss("brand_new", "old", &found(false, &[]), true, false, true, true), Some(Commit::Close));
        assert_eq!(dismiss("rifle", "old", &found(true, &["rifle"]), true, true, false, true), Some(Commit::Close));
    }

    /// Another text drops the mark; the same text found again keeps it.
    #[test]
    fn the_mark_stays_while_the_text_does() {
        let mut typing = Typing { text: "rifle".into(), ..Typing::default() };
        typing.refresh(1, |_| found(true, &["rifle", "rifle_heavy"]));
        typing.step(true);
        typing.refresh(1, |_| unreachable!("nothing changed"));
        typing.refresh(2, |_| found(true, &["rifle"]));
        assert_eq!(typing.pick, Some(0));
        typing.text = "pistol".into();
        typing.refresh(2, |text| found(false, &[text]));
        assert_eq!((typing.pick, typing.found.list[0].name.as_str()), (None, "pistol"));
    }

    /// The field says `New string` only of changed text the level lacks.
    #[test]
    fn new_text_says_so_before_it_is_taken() {
        let none = found(false, &[]);
        assert!(is_new("plasma_rifle_new", "plasma_rifle", &none));
        assert!(!is_new("plasma_rifle", "plasma_rifle", &none), "unchanged");
        assert!(!is_new("", "plasma_rifle", &none), "cleared");
        assert!(!is_new("plasma_pistol", "plasma_rifle", &found(true, &[])), "the level has it");
    }
}
