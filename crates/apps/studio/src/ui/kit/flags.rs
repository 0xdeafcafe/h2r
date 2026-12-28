//! A bordered flag list with a compact view, inline search and drag painting.

use std::cell::RefCell;
use std::collections::HashMap;

use dear_imgui_rs::{InputTextFlags, Key, MouseButton, Ui, sys};

use super::button::{Mark, box_face};
use super::field::Search;
use super::icon::{self, Icon};
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{Touch, end_at, fill, finish, label, line, mid, text, tight, touch};
use crate::theme;

const WHOLE: usize = 10;
const COMPACT: usize = 8;
const PAD: f32 = 5.0;
fn name_x() -> f32 {
    PAD + size::CHECK + space::tab()
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Flag<'a> {
    pub bit: u32,
    /// Empty for a bit the definition does not name.
    pub name: &'a str,
    pub does: &'a str,
}

impl Flag<'_> {
    fn mask(&self) -> u64 {
        1u64.checked_shl(self.bit).unwrap_or(0)
    }
}

/// Named bits stay in definition order. Unnamed bits come after them.
fn visible<'a>(list: &[Flag<'a>], open: bool, keep: u64, query: &str, from_page: bool, compact: Option<usize>) -> Vec<Flag<'a>> {
    let named = list.iter().copied().filter(|f| !f.name.is_empty());
    if from_page {
        return named.filter(|f| name_matches(f.name, query)).collect();
    }
    if open {
        return named.chain(list.iter().copied().filter(|f| f.name.is_empty())).filter(|f| matches(*f, query)).collect();
    }
    if named.clone().count() <= compact.unwrap_or(WHOLE) {
        return named.collect();
    }
    let required = named.clone().filter(|f| f.mask() & keep != 0).count();
    let mut extra = compact.unwrap_or(COMPACT).saturating_sub(required);
    named
        .filter(|f| {
            if f.mask() & keep != 0 {
                true
            } else if extra > 0 {
                extra -= 1;
                true
            } else {
                false
            }
        })
        .collect()
}

/// Does a flag's displayed name contain all the words?
pub(crate) fn name_matches(name: &str, query: &str) -> bool {
    let name = name.to_ascii_lowercase();
    query.split_whitespace().all(|word| name.contains(&word.to_ascii_lowercase()))
}

fn matches(flag: Flag<'_>, query: &str) -> bool {
    let name = flag.name.to_ascii_lowercase();
    let words = query.split_whitespace();
    let by_bit = words.clone().any(|word| word.eq_ignore_ascii_case("bit"));
    words.into_iter().all(|word| match word.parse::<u32>() {
        Ok(bit) if by_bit => bit == flag.bit,
        Ok(bit) if bit == flag.bit => true,
        _ => word.eq_ignore_ascii_case("bit") || name.contains(&word.to_ascii_lowercase()),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Bit(u32),
    Fold,
}

#[derive(Clone, Copy)]
pub(crate) enum Command {
    Move(Key),
    Space,
    Return,
    Escape,
}

/// The tag form owns its row cursor. Other lists use native navigation.
#[derive(Default)]
pub(crate) struct Keys {
    pub focused: bool,
    pub editing: bool,
    pub command: Option<Command>,
}

fn moved(here: Target, shown: &[Flag<'_>], across: usize, fold: bool, key: Key) -> Target {
    if here == Target::Fold {
        return if key == Key::UpArrow { shown.last().map_or(here, |flag| Target::Bit(flag.bit)) } else { here };
    }
    let Some(i) = shown.iter().position(|f| here == Target::Bit(f.bit)) else {
        return here;
    };
    let next = match key {
        Key::UpArrow => i.checked_sub(across),
        Key::DownArrow if i / across + 1 < shown.len().div_ceil(across) => Some((i + across).min(shown.len() - 1)),
        Key::DownArrow if fold => return Target::Fold,
        Key::LeftArrow if !i.is_multiple_of(across) => Some(i - 1),
        Key::RightArrow if i % across + 1 < across => Some(i + 1),
        _ => None,
    };
    next.and_then(|i| shown.get(i)).map_or(here, |flag| Target::Bit(flag.bit))
}

#[derive(Default)]
pub(crate) struct State {
    /// A page can give the closed list a smaller target. Active and changed flags still win.
    pub compact: Option<usize>,
    open: bool,
    /// An open box supplied by the page search. It does not change the
    /// expansion the user last picked.
    page_open: bool,
    page_query: String,
    query: String,
    keep: u64,
    here: Option<Target>,
    search_active: Option<u32>,
    caret_at_end: bool,
}

impl State {
    pub(crate) fn new(open: bool) -> Self {
        Self { open, ..Self::default() }
    }

    pub(crate) fn is_open(&self) -> bool {
        self.open || self.page_open
    }

    pub(crate) fn search_active(&self) -> bool {
        // SAFETY: reads the active widget on the UI thread.
        self.search_active == Some(unsafe { sys::igGetActiveID() })
    }

    pub(crate) fn handles_return(&self, editing: bool) -> bool {
        (editing && self.here == Some(Target::Fold)) || (self.is_open() && !self.query.trim().is_empty())
    }

    pub(crate) fn page_search(&mut self, query: &str) {
        if self.page_query != query {
            let was_open = self.page_open;
            self.page_query = query.to_owned();
            self.page_open = !query.is_empty();
            if self.page_open || was_open {
                self.query = query.to_owned();
                self.keep = 0;
                self.here = None;
            }
        }
    }

    /// Keep changes against the other form baseline in the compact list too.
    pub(crate) fn keep_changed(&mut self, changed: u64) {
        if !self.is_open() {
            self.keep |= changed;
        }
    }

    fn set_open(&mut self, open: bool) {
        self.open = open;
        self.page_open = false;
        self.query.clear();
        self.keep = 0;
        self.search_active = None;
        self.caret_at_end = false;
    }

    fn shown<'a>(&mut self, list: &[Flag<'a>], value: u64, was: Option<u64>) -> Vec<Flag<'a>> {
        let open = self.is_open();
        if !open {
            // A bit switched off in the compact view keeps its place.
            self.keep |= value | (was.unwrap_or(value) ^ value);
        }
        visible(list, open, self.keep, &self.query, self.page_open && self.query == self.page_query, self.compact)
    }
}

pub(crate) struct Flags<'a> {
    pub id: &'a str,
    pub list: &'a [Flag<'a>],
    pub width: f32,
    pub was: Option<u64>,
    pub off: Option<&'a str>,
}

#[derive(Default)]
pub(crate) struct Response {
    /// An explicit press to open or close, including Escape.
    pub fold: Option<bool>,
    /// Type to search or Return from search enters the form's flag cursor.
    pub take_keys: bool,
}

impl Flags<'_> {
    pub(crate) fn show(&self, ui: &Ui, value: &mut u64, state: &mut State, keys: Option<Keys>) -> Response {
        self.show_with_fold(ui, value, state, keys, "fold", &[])
    }

    /// A named group keeps its existing item IDs through filtering and reflow.
    /// The ID at each bit position belongs to that bit.
    pub(crate) fn show_named(&self, ui: &Ui, value: &mut u64, ids: &[&str]) {
        WIDGETS.with_borrow_mut(|widgets| {
            let state = widgets.entry(ui.get_id(self.id).raw()).or_default();
            self.show_with_fold(ui, value, state, None, "fold", ids);
        });
    }

    fn item(&self, name: &str, bit: u32, ids: &[&str]) -> String {
        match ids.get(bit as usize) {
            Some(id) => label(name, id),
            None => label(name, &format!("{}-{bit}", self.id)),
        }
    }

    fn show_with_fold(&self, ui: &Ui, value: &mut u64, state: &mut State, keys: Option<Keys>, fold: &str, ids: &[&str]) -> Response {
        let [x, y] = ui.cursor_screen_pos();
        let width = self.width.max(3.0);
        let right = x + width;
        let search_id = format!("{}-search", self.id);
        let fold_id = format!("{}-{fold}", self.id);
        let owning_input = state.is_open() && crate::ui::kit::field::state::editing_input(ui, &theme::hidden(&search_id));
        let can_use_keys = crate::ui::kit::touch::posed().is_none() && ui.is_window_focused() && !super::grid::popup_open(ui);
        let native = keys.is_none();
        let keys = keys.unwrap_or_default();
        let native_focus = native && can_use_keys && self.owns_nav(ui, &search_id, &fold_id, ids);
        let focused = can_use_keys && (keys.focused || native_focus || owning_input);
        let io = ui.io();
        let plain = !io.key_super() && !io.key_ctrl() && !io.key_alt() && !io.key_shift();
        let input_key = can_use_keys && (owning_input || native_focus) && plain;
        let escape = state.is_open()
            && (matches!(keys.command, Some(Command::Escape)) || (input_key && ui.is_key_pressed_with_repeat(Key::Escape, false)));
        let enter =
            input_key && (ui.is_key_pressed_with_repeat(Key::Enter, false) || ui.is_key_pressed_with_repeat(Key::KeypadEnter, false));
        let mut response = Response::default();
        let mut focus_search = false;
        if !focused || escape {
            state.caret_at_end = false;
        }
        if state.caret_at_end && !owning_input {
            // Navigation activates the input on the next frame and skips
            // any text queued for that frame. Keep those letters as well.
            state.query.push_str(&super::grid::typed_now());
        } else if !escape && keys.command.is_none() && focused && !crate::ui::interact::text_active(ui) {
            let typed = super::grid::typed_now();
            if let Some(first) = typed.chars().next()
                && first.is_alphabetic()
                && !io.key_super()
                && !io.key_ctrl()
                && !io.key_alt()
                && !crate::app::shortcuts::tag_letter_bound(first, io.key_shift())
            {
                if !state.is_open() {
                    state.set_open(true);
                    response.fold = Some(true);
                }
                state.query = typed;
                focus_search = true;
                state.caret_at_end = true;
                response.take_keys = true;
            }
        }

        // Mouse folds commit after drawing, so the pressed frame has
        // exactly the same geometry as the frame before it.
        let open = state.is_open();
        let had_query = !state.query.is_empty();
        let clear = escape && had_query;
        if escape && open && !had_query {
            response.fold = Some(false);
        }
        let mut top = y + 1.0;
        if open {
            ui.set_cursor_screen_pos([x + 1.0, top]);
            let search = Search {
                id: &search_id,
                tip: Tip::new("Search flags", "Finds names and bit numbers"),
                hint: "Search flags",
                width: width - 2.0,
                count: "",
            };
            let (_, active) = search.input(ui, &mut state.query, &mut state.caret_at_end, focus_search, InputTextFlags::empty());
            state.search_active = active.then(|| ui.get_id(&theme::hidden(&search_id)).raw());
            if clear {
                state.query.clear();
            }
            top += size::SEARCH;
        }

        let shown = state.shown(self.list, *value, self.was);
        let named = self.list.iter().filter(|f| !f.name.is_empty()).count();
        let unnamed = self.list.len() - named;
        let compact = named > state.compact.unwrap_or(WHOLE);
        let fold = open || compact || unnamed > 0;
        let across = across(ui, if open { self.list } else { &shown }, width);
        let cell = ((width - 2.0) / across as f32).floor();
        let first = shown.first().map(|f| Target::Bit(f.bit));
        let fallback = first.or(fold.then_some(Target::Fold));
        let mut here = state
            .here
            .filter(|target| match target {
                Target::Bit(bit) => shown.iter().any(|f| f.bit == *bit),
                Target::Fold => fold,
            })
            .or(fallback);
        let searching = (enter && owning_input)
            || (matches!(keys.command, Some(Command::Return)) && here != Some(Target::Fold) && open && !state.query.trim().is_empty());
        let mut flip = None;
        if searching {
            here = fallback;
            response.take_keys = true;
            flip = first.filter(|_| shown.len() == 1);
        } else {
            match keys.command {
                Some(Command::Move(key)) => here = here.map(|on| moved(on, &shown, across, fold, key)),
                Some(Command::Space) => flip = here,
                Some(Command::Return) if here == Some(Target::Fold) => flip = here,
                _ => {}
            }
        }
        if flip == Some(Target::Fold) {
            response.fold = Some(!open);
        }

        let empty_line = shown.is_empty() && (open || !fold);
        let rows = shown.len().div_ceil(across).max(usize::from(empty_line));
        let bottom = top + (rows + usize::from(fold)) as f32 * size::FLAG + 1.0;
        let dl = theme::paint();
        fill(&dl, [x, top], [right, bottom], t::LIST);
        let paint_id = ui.get_id(self.id).raw();
        if !ui.is_mouse_down(MouseButton::Left) {
            PAINT.set(None);
        }
        let ring = keys.editing || matches!(keys.command, Some(Command::Space)) || response.take_keys;
        for (i, flag) in shown.iter().enumerate() {
            let left = x + 1.0 + (i % across) as f32 * cell;
            let row = top + (i / across) as f32 * size::FLAG;
            let mask = flag.mask();
            let on = *value & mask != 0;
            let bit = format!("Bit {}", flag.bit);
            let name = if flag.name.is_empty() { bit.as_str() } else { flag.name };
            let does = if !flag.does.is_empty() && flag.does.chars().count() <= 60 && !flag.does.contains('\u{2014}') {
                flag.does
            } else {
                "Toggles this bit"
            };
            let tip = Tip::new(name, does).note(&bit).key(Bound::Focused("Space"));
            let target = Target::Bit(flag.bit);
            ui.set_cursor_screen_pos([left, row]);
            let _off = crate::ui::kit::touch::disabled::off(ui, self.off);
            if native && searching && first == Some(target) {
                ui.set_keyboard_focus_here();
            }
            let at = tight(ui, || touch(ui, &self.item(name, flag.bit, ids), [cell, size::FLAG], &tip));
            fill(&dl, at.min, at.max, at.ease(theme::FLAT_BUTTON, t::LINE, t::BUTTON_PRESS));
            let changed = self.was.is_some_and(|was| (was ^ *value) & mask != 0);
            box_face(&dl, [left + PAD, mid(row, size::FLAG, size::CHECK)], Mark::Tick, on, changed, at.ease(t::DIM, t::TEXT, t::ACCENT));
            let nx = left + name_x();
            let mut room = cell - name_x() - PAD;
            let number_hit = !flag.name.is_empty() && state.query.split_whitespace().any(|word| word.parse::<u32>().ok() == Some(flag.bit));
            if number_hit {
                let bit_room = ui.calc_text_size(&bit)[0].ceil() + PAD;
                if room > bit_room + 24.0 {
                    room -= bit_room + PAD;
                    super::find::marked(
                        ui,
                        &dl,
                        [nx + room + PAD, row],
                        size::FLAG,
                        bit_room,
                        t::DIM,
                        &bit,
                        &super::find::matched(&bit, &state.query),
                    );
                }
            }
            super::find::marked(ui, &dl, [nx, row], size::FLAG, room, t::TEXT, name, &super::find::matched(name, &state.query));
            finish(ui, &dl, at.min, at.max, at.focused || (ring && here == Some(target)), false);
            if self.off.is_none() && (flip == Some(target) || painted(ui, paint_id, &at, on, native)) {
                if !open {
                    state.keep |= mask;
                }
                *value ^= mask;
                here = Some(target);
            }
            if here == Some(target) && (searching || matches!(keys.command, Some(Command::Move(_)))) && !ui.is_item_visible() {
                ui.set_scroll_here_y(0.5);
            }
        }
        let top = top + rows as f32 * size::FLAG;
        if empty_line {
            let words = if state.query.trim().is_empty() { "No flags" } else { "No matching flags" };
            text(ui, &dl, x + PAD, top - size::FLAG, size::FLAG, width - 2.0 * PAD, t::DIM, words);
        }
        if fold {
            ui.set_cursor_screen_pos([x + 1.0, top]);
            let words = if open {
                "Show fewer".to_owned()
            } else if compact || named == 0 {
                format!("Show all {}", if named == 0 { unnamed } else { named })
            } else {
                format!("Show unnamed ({unnamed})")
            };
            let tip = Tip::new(&words, "Opens or closes the flags list").key(Bound::Focused("Space"));
            let at = tight(ui, || touch(ui, &label(&words, &fold_id), [width - 2.0, size::FLAG], &tip));
            fill(&dl, at.min, at.max, at.ease(theme::FLAT_BUTTON, t::LINE, t::BUTTON_PRESS));
            icon::draw(ui, if open { Icon::Opened } else { Icon::Closed }, [x + 4.0, mid(top, size::FLAG, size::ICON)]);
            let count = if open { String::new() } else { format!("{} on", value.count_ones()) };
            let count_w = ui.calc_text_size(&count)[0].ceil();
            text(ui, &dl, x + 1.0 + name_x(), top, size::FLAG, width - name_x() - count_w - 3.0 * PAD, t::TEXT, &words);
            text(ui, &dl, right - count_w - PAD, top, size::FLAG, count_w, t::DIM, &count);
            finish(ui, &dl, at.min, at.max, at.focused || (ring && here == Some(Target::Fold)), false);
            if at.clicked && (native || ui.is_mouse_released(MouseButton::Left)) {
                here = Some(Target::Fold);
                response.fold = Some(!open);
            }
            if here == Some(Target::Fold) && matches!(keys.command, Some(Command::Move(_))) && !ui.is_item_visible() {
                ui.set_scroll_here_y(0.5);
            }
        }
        line(&dl, [x, y], [right, bottom], t::FIELD_LINE);
        end_at(ui, [x, bottom]);
        if let Some(open) = response.fold.filter(|open| *open != state.is_open()) {
            state.set_open(open);
        }
        if escape {
            crate::ui::interact::pane_escape(ui);
        }
        state.here = here;
        response
    }

    fn owns_nav(&self, ui: &Ui, search_id: &str, fold_id: &str, ids: &[&str]) -> bool {
        // SAFETY: reads the current navigation target on the UI thread.
        let nav = unsafe { (*sys::igGetCurrentContext()).NavId };
        nav == ui.get_id(&theme::hidden(search_id)).raw()
            || nav == ui.get_id(&label("", fold_id)).raw()
            || self.list.iter().any(|flag| nav == ui.get_id(&self.item("", flag.bit, ids)).raw())
    }
}

/// Size compact columns from visible flags. Keep the open grid steady during search.
fn across(ui: &Ui, list: &[Flag<'_>], width: f32) -> usize {
    let widest = list
        .iter()
        .map(|f| if f.name.is_empty() { ui.calc_text_size(&format!("Bit {}", f.bit))[0] } else { ui.calc_text_size(f.name)[0] })
        .fold(0.0, f32::max);
    1 + usize::from(widest + name_x() + PAD <= (width - 2.0) * 0.5)
}

thread_local! {
    static PAINT: std::cell::Cell<Option<(u32, bool)>> = const { std::cell::Cell::new(None) };
    static WIDGETS: RefCell<HashMap<u32, State>> = RefCell::default();
}

/// A press going down a flag list gives each row it passes the same value.
fn painted(ui: &Ui, id: u32, at: &Touch, on: bool, native: bool) -> bool {
    if crate::ui::kit::touch::posed().is_some() {
        return false;
    }
    if at.pressed {
        PAINT.set(Some((id, !on)));
        return true;
    }
    if !ui.is_mouse_down(MouseButton::Left) {
        return native && at.clicked && at.focused && !ui.is_mouse_released(MouseButton::Left);
    }
    PAINT.get().is_some_and(|(list, to)| list == id && to != on && super::touch::on_row(ui, at.min, at.max))
}

/// Shared entry point for callers that leave focus and view state to the kit.
#[allow(clippy::too_many_arguments)]
pub(crate) fn flags(
    ui: &Ui,
    id: &str,
    value: &mut u32,
    was: Option<u32>,
    list: &[Flag<'_>],
    width: f32,
    here: Option<u32>,
    off: Option<&str>,
) -> bool {
    let before = *value;
    let mut word = u64::from(before);
    WIDGETS.with_borrow_mut(|widgets| {
        let state = widgets.entry(ui.get_id(id).raw()).or_default();
        if let Some(bit) = here {
            state.here = Some(Target::Bit(bit));
        }
        let keys = here.map(|_| Keys { editing: true, ..Keys::default() });
        Flags { id, list, width, was: was.map(u64::from), off }.show_with_fold(ui, &mut word, state, keys, "unnamed", &[]);
    });
    *value = word as u32;
    *value != before
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headless::{Headless, ONE_CONTEXT};
    use dear_imgui_rs::{Condition, WindowFlags};

    fn flags_of(names: &[&'static str]) -> Vec<Flag<'static>> {
        names.iter().enumerate().map(|(bit, name)| Flag { bit: bit as u32, name, does: "Toggles this bit" }).collect()
    }

    fn long_list() -> Vec<Flag<'static>> {
        flags_of(&[
            "Aiming",
            "Burst",
            "Casing",
            "Drop",
            "Empty",
            "Flash",
            "Grip",
            "Heat",
            "Idle",
            "Jam",
            "Kick",
            "Loose",
            "Magazine",
            "Noise",
            "Overheat",
            "Pickup",
            "Ready",
            "Steady",
            "Tight",
            "Unloaded",
            "Vent",
            "Water",
            "Zoom",
            "Fast reload",
            "Empty reload",
            "Quiet reload",
            "",
            "",
        ])
    }

    fn bits(flags: &[Flag<'_>]) -> Vec<u32> {
        flags.iter().map(|f| f.bit).collect()
    }

    #[test]
    fn short_lists_show_every_named_flag() {
        let flags = long_list();
        let mut state = State::default();
        assert_eq!(bits(&state.shown(&flags[..10], 0, None)), (0..10).collect::<Vec<_>>());
        assert_eq!(bits(&state.shown(&flags[..11], 0, None)), (0..8).collect::<Vec<_>>());
    }

    #[test]
    fn shorter_grids_keep_active_and_changed_bits_and_expand_in_place() {
        let flags = long_list();
        let mut state = State { compact: Some(4), ..State::default() };
        assert_eq!(bits(&state.shown(&flags[..9], 1 << 8, Some(1 << 7))), [0, 1, 7, 8]);
        assert_eq!(bits(&state.shown(&flags[..9], 0b11111, None)), [0, 1, 2, 3, 4, 7, 8]);
        state.set_open(true);
        assert_eq!(state.shown(&flags[..9], 0, None).len(), 9);
        state.set_open(false);
        assert_eq!(bits(&state.shown(&flags, 0, None)), [0, 1, 2, 3]);
    }

    #[test]
    fn compact_lists_make_room_for_on_and_changed_flags_in_definition_order() {
        let flags = long_list();
        let mut state = State::default();
        let on = 1 << 25 | 1 << 27;
        let old = on | 1 << 22;
        assert_eq!(bits(&state.shown(&flags, on, Some(old))), [0, 1, 2, 3, 4, 5, 22, 25]);
        let many = ((1 << 10) - 1) << 15;
        assert_eq!(bits(&State::default().shown(&flags, many, None)), (15..25).collect::<Vec<_>>());
        let shuffled = [flags[25], flags[0], flags[22]];
        assert_eq!(bits(&State::default().shown(&shuffled, 0, None)), [25, 0, 22]);
    }

    #[test]
    fn switched_off_flags_stay_until_a_fold_or_a_fresh_list() {
        let flags = long_list();
        let mut state = State::default();
        let before = bits(&state.shown(&flags, 1 << 25, None));
        assert_eq!(bits(&state.shown(&flags, 0, None)), before);
        state.set_open(true);
        assert_eq!(bits(&state.shown(&flags, 0, None)), (0..28).collect::<Vec<_>>());
        state.set_open(false);
        assert_eq!(bits(&state.shown(&flags, 0, None)), (0..8).collect::<Vec<_>>());
        assert_eq!(bits(&State::default().shown(&flags, 0, None)), (0..8).collect::<Vec<_>>());
    }

    #[test]
    fn searches_match_names_and_exact_bits_and_mark_the_words() {
        let flags = long_list();
        let shown = |query| bits(&visible(&flags, true, 0, query, false, None));
        assert_eq!(shown("load Fast"), [23]);
        assert_eq!(shown("bit 7"), [7]);
        assert_eq!(shown("27 bit"), [27]);
        assert_eq!(shown("25 Quiet"), [25]);
        assert!(shown("nothing like this").is_empty());
        assert_eq!(super::super::find::matched("Fast reload", "load Fast"), [0..4, 7..11]);
        let interleaved = [flags[27], flags[2], flags[26], flags[1]];
        assert_eq!(bits(&visible(&interleaved, true, 0, "", false, None)), [2, 1, 27, 26]);
    }

    #[test]
    fn arrows_follow_the_shown_grid_and_its_fold() {
        let flags = long_list();
        let shown = visible(&flags, false, 1 << 25, "", false, None);
        assert_eq!(moved(Target::Bit(5), &shown, 2, true, Key::DownArrow), Target::Bit(25));
        assert_eq!(moved(Target::Bit(25), &shown, 2, true, Key::DownArrow), Target::Fold);
        assert_eq!(moved(Target::Fold, &shown, 2, true, Key::UpArrow), Target::Bit(25));
        assert_eq!(moved(Target::Bit(6), &shown, 2, true, Key::LeftArrow), Target::Bit(6));
        assert_eq!(moved(Target::Bit(25), &shown, 2, true, Key::RightArrow), Target::Bit(25));
        assert_eq!(moved(Target::Bit(25), &shown, 2, false, Key::DownArrow), Target::Bit(25));
    }

    #[test]
    fn a_page_hit_opens_temporarily_and_keeps_its_own_search() {
        let flags = long_list();
        let mut state = State::default();
        state.page_search("reload quiet");
        assert!(state.is_open());
        assert_eq!(bits(&state.shown(&flags, 0, None)), [25]);
        state.set_open(false);
        state.page_search("reload quiet");
        assert!(!state.is_open(), "a local fold is respected while the page words stay");
        state.page_search("fast");
        assert_eq!(bits(&state.shown(&flags, 0, None)), [23]);
        state.page_search("");
        assert!(!state.is_open());
    }

    #[test]
    fn mouse_folds_resize_once_drag_paints_and_search_takes_the_first_letter() {
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([640.0, 520.0], 1.0) else {
            return;
        };
        let list = long_list();
        let mut state = State::default();
        let mut value = 1 << 25;
        let draw = |h: &mut Headless, state: &mut State, value: &mut u64, command| {
            let mut extent = ([0.0; 2], 0.0);
            h.draw(|ui| {
                ui.window("Flag kit test")
                    .position([0.0; 2], Condition::Always)
                    .size([630.0, 510.0], Condition::Always)
                    .flags(WindowFlags::NO_TITLE_BAR | WindowFlags::NO_SAVED_SETTINGS | WindowFlags::NO_NAV_INPUTS)
                    .build(|| {
                        let top = ui.cursor_screen_pos();
                        Flags { id: "kit-flags-test", list: &list, width: 420.0, was: None, off: None }.show(
                            ui,
                            value,
                            state,
                            Some(Keys { focused: true, editing: true, command }),
                        );
                        extent = (top, ui.cursor_screen_pos()[1]);
                    });
            })
            .unwrap();
            extent
        };
        let compact = draw(&mut h, &mut state, &mut value, None);
        let last = h.scene.find("###kit-flags-test-25").unwrap();
        h.mouse(last.1, true);
        draw(&mut h, &mut state, &mut value, None);
        h.mouse(last.1, false);
        assert_eq!(draw(&mut h, &mut state, &mut value, None), compact);
        assert_eq!(value, 0);
        assert_eq!(h.scene.find("###kit-flags-test-25").unwrap().0, last.0);

        let fold = h.scene.find("Show all 26###kit-flags-test-fold").unwrap().1;
        h.mouse(fold, true);
        assert_eq!(draw(&mut h, &mut state, &mut value, None), compact);
        h.mouse(fold, false);
        assert_eq!(draw(&mut h, &mut state, &mut value, None), compact);
        let opened = draw(&mut h, &mut state, &mut value, None);
        assert_eq!(opened.0, compact.0);
        assert!(opened.1 > compact.1);
        assert_eq!(draw(&mut h, &mut state, &mut value, None), opened);

        for bit in [0, 2, 4] {
            h.mouse(h.scene.find(&format!("###kit-flags-test-{bit}")).unwrap().1, true);
            draw(&mut h, &mut state, &mut value, None);
        }
        let end = h.scene.find("###kit-flags-test-4").unwrap().1;
        h.mouse(end, false);
        draw(&mut h, &mut state, &mut value, None);
        assert_eq!(value, 0b1_0101, "the release does not flip the last row again");

        let fold = h.scene.find("Show fewer###kit-flags-test-fold").unwrap().1;
        h.mouse(fold, true);
        assert_eq!(draw(&mut h, &mut state, &mut value, None), opened);
        h.mouse(fold, false);
        assert_eq!(draw(&mut h, &mut state, &mut value, None), opened);
        assert_eq!(draw(&mut h, &mut state, &mut value, None), compact);
        assert_eq!(draw(&mut h, &mut state, &mut value, None), compact);

        h.hold(Key::ModShift, true);
        h.type_text("I");
        draw(&mut h, &mut state, &mut value, None);
        assert!(!state.is_open(), "Shift+I belongs to Studio");
        h.hold(Key::ModShift, false);
        draw(&mut h, &mut state, &mut value, None);

        h.type_text("r");
        draw(&mut h, &mut state, &mut value, None);
        draw(&mut h, &mut state, &mut value, None);
        assert_eq!(state.query, "r");
        h.type_text("eload");
        draw(&mut h, &mut state, &mut value, None);
        draw(&mut h, &mut state, &mut value, None);
        assert_eq!(state.query, "reload");
        h.hold(Key::Enter, true);
        draw(&mut h, &mut state, &mut value, None);
        h.hold(Key::Enter, false);
        draw(&mut h, &mut state, &mut value, None);
        assert_eq!(state.here, Some(Target::Bit(23)));
        assert_eq!(value, 0b1_0101, "Return on several matches only moves");

        // A new letter starts over in the open list. The input also keeps
        // text sent on the frame in which it acquires keyboard focus.
        draw(&mut h, &mut state, &mut value, None);
        h.type_text("q");
        draw(&mut h, &mut state, &mut value, None);
        h.type_text("uiet reload");
        draw(&mut h, &mut state, &mut value, None);
        assert_eq!(state.query, "quiet reload");
        h.hold(Key::Enter, true);
        draw(&mut h, &mut state, &mut value, None);
        h.hold(Key::Enter, false);
        draw(&mut h, &mut state, &mut value, None);
        assert_eq!(value, (1 << 25) | 0b1_0101);
    }
}
