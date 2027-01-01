//! The command pane. A field, one ranked list, and a picture only when
//! one is ready (docs/apps/studio/component-kit.md, "Command pane").
use std::ops::Range;

use dear_imgui_rs::{Key, MouseButton, Ui, WindowHoveredFlags, sys};

use super::field::Search;
use super::icon::{self, Icon};
use super::weapon_mark;
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{end_at, fill, label, line, mid, past_tab, scroll, text, tight, bare_touch};
use super::menu::{self, MenuRow};
use crate::theme::{self, Paint};

/// What a result is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Tag,
    /// Something placed in the open level.
    Placed,
    /// A level, a project, a package or something in one.
    File,
    /// A field of the tag in front.
    Field,
    Command,
    Setting,
    Help,
    /// Where you were.
    Recent,
    /// What is typed, as a message to the agent.
    Agent,
    /// A method of Studio's API, only when asked for.
    Method,
}

impl Kind {
    pub(crate) const ALL: [Kind; 10] =
        [Kind::Tag, Kind::Placed, Kind::File, Kind::Field, Kind::Command, Kind::Setting, Kind::Help, Kind::Recent, Kind::Agent, Kind::Method];

    /// A prefix restricts the sources. The API shares the command prefix.
    pub(crate) const fn prefix(self) -> Option<char> {
        match self {
            Kind::Tag => Some('#'),
            Kind::Placed => Some('@'),
            Kind::Field => Some(':'),
            Kind::Command => Some('>'),
            Kind::Setting => Some('/'),
            Kind::Help => Some('?'),
            Kind::File | Kind::Recent | Kind::Agent | Kind::Method => None,
        }
    }

}

/// What is typed, split into the kind it is narrowed to and the words.
/// `=` finds a field by its value alone.
pub(crate) fn asked(typed: &str) -> (Option<Kind>, &str) {
    let typed = typed.trim_start();
    if let Some(value) = typed.strip_prefix('=') {
        return (Some(Kind::Field), value.trim());
    }
    let first = typed.chars().next();
    match Kind::ALL.into_iter().find(|k| first.is_some() && k.prefix() == first) {
        // Every prefix is one byte.
        Some(kind) => (Some(kind), typed[1..].trim()),
        None => (None, typed.trim()),
    }
}

/// How well `words` fit what was typed: every word of it is in there, the
/// earlier the better. `None` when they don't.
pub(crate) fn fits(words: &str, typed: &str) -> Option<usize> {
    let words = words.to_lowercase();
    let mut score = 0;
    for part in typed.to_lowercase().split_whitespace() {
        let at = words.find(part)?;
        // A match where a word begins beats one inside it.
        let begins = at == 0 || words[..at].ends_with([' ', '\\', '_', '.', '/']);
        score += at + if begins { 0 } else { 100 };
    }
    Some(score)
}

/// Where in `words` what was typed is, in order and apart.
pub(super) fn matched(words: &str, typed: &str) -> Vec<Range<usize>> {
    // ASCII case alone keeps the places true in the words as they are.
    let lower = words.to_ascii_lowercase();
    let mut all: Vec<Range<usize>> = typed
        .to_ascii_lowercase()
        .split_whitespace()
        .filter_map(|part| lower.find(part).map(|at| at..at + part.len()))
        .collect();
    all.sort_by_key(|r| r.start);
    let mut apart: Vec<Range<usize>> = Vec::new();
    for r in all {
        match apart.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => apart.push(r),
        }
    }
    apart
}

/// A result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Found {
    pub kind: Kind,
    pub icon: Icon,
    /// The tag it is (`weap:path`), for the glyph of an item.
    pub tag: String,
    pub words: String,
    /// Where it is, or what it does.
    pub note: String,
    /// A command's keys, as the shortcut table writes them.
    pub keys: String,
    /// What Return does with it, when its kind's own word is wrong.
    pub verb: &'static str,
    /// It can be opened beside what is in front.
    pub beside: bool,
    /// The tree that shows it (`the Library`), and whether it can be
    /// searched inside.
    pub tree: &'static str,
    pub inside: bool,
    /// Other things can use it, and are listed.
    pub used: bool,
    /// It has a path to copy.
    pub copies: bool,
    /// It is heard: whether it is playing now.
    pub plays: Option<bool>,
    /// Why it cannot be opened or run now.
    pub off: Option<String>,
}

impl Found {
    pub(crate) fn new(kind: Kind, icon: Icon, words: impl Into<String>, note: impl Into<String>) -> Self {
        Self {
            kind,
            icon,
            tag: String::new(),
            words: words.into(),
            note: note.into(),
            keys: String::new(),
            verb: "",
            beside: false,
            tree: "",
            inside: false,
            used: false,
            copies: false,
            plays: None,
            off: None,
        }
    }
}

/// What to do with a result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Go {
    /// Open it, or run it.
    Open,
    Beside,
    /// Show it in its tree.
    InTree,
    /// Search inside it.
    Inside,
    /// List what uses it.
    Users,
    /// Copy its path. The pane stays.
    Copy,
    /// Play it, or stop it. The pane stays.
    Play,
}

impl Go {
    const ALL: [Go; 7] = [Go::Open, Go::Beside, Go::InTree, Go::Inside, Go::Users, Go::Copy, Go::Play];

    fn keys(self) -> &'static str {
        match self {
            Go::Open => "Return",
            Go::Beside => "Cmd+Return",
            Go::InTree => "Alt+Return",
            Go::Inside => "Tab",
            Go::Users => "Cmd+U",
            Go::Copy => "Shift+Cmd+C",
            Go::Play => "Cmd+Y",
        }
    }

    /// What it is called for `f`, if `f` takes it.
    pub(crate) fn words(self, f: &Found) -> Option<String> {
        match self {
            Go::Open if !f.verb.is_empty() => Some(f.verb.into()),
            Go::Open => Some(
                match f.kind {
                    Kind::Command | Kind::Method => "Run",
                    Kind::Setting => "Change",
                    Kind::Placed | Kind::Field => "Go to it",
                    Kind::Agent => "Ask",
                    _ => "Open",
                }
                .into(),
            ),
            Go::Beside => f.beside.then(|| "Open beside".into()),
            Go::InTree => (!f.tree.is_empty()).then(|| format!("Show in {}", f.tree)),
            Go::Inside => f.inside.then(|| "Search inside it".into()),
            Go::Users => f.used.then(|| "List what uses it".into()),
            Go::Copy => f.copies.then(|| "Copy its path".into()),
            Go::Play => f.plays.map(|on| if on { "Stop" } else { "Play" }.into()),
        }
    }

    /// Why it is off for `f`: what stops a result being opened does not
    /// stop its path being copied.
    pub(crate) fn off(self, f: &Found) -> Option<&str> {
        f.off.as_deref().filter(|_| matches!(self, Go::Open | Go::Beside))
    }

    /// The one the keys pressed this frame ask for.
    pub(crate) fn pressed(ui: &Ui) -> Option<Go> {
        let io = ui.io();
        let cmd = io.key_super() || io.key_ctrl();
        // Held, the press that opened the pane would also run its first row.
        if [Key::Enter, Key::KeypadEnter].into_iter().any(|k| ui.is_key_pressed_with_repeat(k, false)) {
            return Some(match () {
                () if cmd => Go::Beside,
                () if io.key_alt() => Go::InTree,
                () => Go::Open,
            });
        }
        match () {
            () if ui.is_key_pressed(Key::Tab) && !io.key_shift() && !cmd => Some(Go::Inside),
            () if cmd && io.key_shift() && ui.is_key_pressed(Key::C) => Some(Go::Copy),
            () if cmd && ui.is_key_pressed(Key::Y) => Some(Go::Play),
            () if cmd && ui.is_key_pressed(Key::U) => Some(Go::Users),
            () => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum On {
    #[default]
    First,
    Result(usize),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CommandPane {
    pub typed: String,
    /// While a search runs the labels still belong to this spelling.
    pub answered: Option<String>,
    pub on: On,
    pub within: String,
    pub users: bool,
    pub wrong: String,
    /// A single line above the assistant when nothing matched.
    pub none: Option<&'static str>,
    pub shown_only: bool,
    pub(super) typing: bool,
    pub(super) wants: bool,
    pub(super) caret: bool,
    /// `typed` was not typed: the search has not read it yet.
    pub(super) unread: bool,
}

pub(crate) const SIZE: [f32; 2] = [860.0, 520.0];
const HEAD_H: f32 = 36.0;
const FOOT_H: f32 = 26.0;
const RESULT_H: f32 = size::BLOCK;

pub(super) fn height(rows: usize) -> f32 {
    HEAD_H + FOOT_H + rows.max(2) as f32 * RESULT_H
}

fn visible(count: usize, top: f32, height: f32) -> Range<usize> {
    let first = (top / RESULT_H).floor() as usize;
    let end = ((top + height) / RESULT_H).ceil() as usize;
    first.min(count)..end.min(count)
}

fn moved(at: usize, count: usize, step: i32, page: i32, rows: usize) -> usize {
    if step != 0 {
        (at as i32 + step).rem_euclid(count as i32) as usize
    } else {
        (at as i32 + page * rows as i32).clamp(0, count as i32 - 1) as usize
    }
}

/// Keep `keys` from moving the keyboard's ring while the search has them.
fn claim(keys: &[Key]) {
    // SAFETY: claims keys on the UI thread's context, inside a window, for
    // the frame to come.
    unsafe {
        let owner = sys::igGetID_Str(c"command-pane-keys".as_ptr());
        for key in keys {
            sys::igSetKeyOwner(*key as sys::ImGuiKey, owner, 0);
        }
    }
}


impl CommandPane {
    pub(crate) fn with(typed: String) -> Self {
        Self { typed, wants: true, caret: true, unread: true, ..Self::default() }
    }

    pub(crate) fn type_on(&mut self) {
        (self.wants, self.caret) = (true, true);
    }

    /// The list owns no ordering of its own. Its indices are precisely
    /// those of the reply, including the final assistant row.
    pub(crate) fn show(&mut self, ui: &Ui, room: [f32; 2], found: &[Found], well: &mut dyn FnMut(&Ui, usize, [f32; 2]) -> bool) -> Option<(usize, Go)> {
        let [x, y] = ui.cursor_screen_pos();
        let bottom = y + room[1];
        let dl = theme::paint();
        fill(&dl, [x, y], [x + room[0], bottom], t::PANE);
        let typing = self.head(ui, room[0]) && super::touch::posed().is_none();
        let notice = self.none.is_some() && (found.is_empty() || found[0].kind == Kind::Agent);
        let top = y + HEAD_H + if notice { RESULT_H } else { 0.0 };
        let body = (bottom - top - FOOT_H).max(1.0);
        let mut reveal = self.on == On::First;
        let mut page_scroll = 0.0;
        let mut at = match self.on { On::Result(n) if n < found.len() => n, _ => 0 };
        if typing && !found.is_empty() {
            claim(&[Key::UpArrow, Key::DownArrow, Key::PageUp, Key::PageDown, Key::Home, Key::End]);
            let delta = |down, up| i32::from(ui.is_key_pressed(down)) - i32::from(ui.is_key_pressed(up));
            let step = delta(Key::DownArrow, Key::UpArrow);
            let page = delta(Key::PageDown, Key::PageUp);
            if ui.is_key_pressed(Key::Home) {
                at = 0;
                reveal = true;
            } else if ui.is_key_pressed(Key::End) {
                at = found.len() - 1;
                reveal = true;
            } else if step != 0 || page != 0 {
                let rows = ((body / RESULT_H) as usize).max(1);
                at = moved(at, found.len(), step, page, rows);
                if step == 0 { page_scroll = page as f32 * rows as f32 * RESULT_H; }
                reveal = true;
            }
        }
        if matches!(self.on, On::Result(n) if n != at) { self.wrong.clear(); }
        self.on = if found.is_empty() { On::First } else { On::Result(at) };
        let current = found.get(at);
        if typing && !self.shown_only && current.is_some_and(|f| f.inside) { claim(&[Key::Tab]); }
        if notice {
            text(ui, &dl, x + space::WORD, y + HEAD_H, RESULT_H, room[0] - space::WORD, t::DIM, self.none.unwrap_or_default());
        }
        let mut width = room[0];
        // No child, placeholder or divider when the picture is missing.
        if current.is_some() && width >= 480.0 {
            let picture = (room[0] * 0.34).min(body * 1.4).round();
            ui.set_cursor_screen_pos([x + width - picture, top]);
            if well(ui, at, [picture, body]) {
                width -= picture + 1.0;
                fill(&dl, [x + width, top], [x + width + 1.0, top + body], t::LINE);
            }
        }
        let mut go = None;
        ui.set_cursor_screen_pos([x, top]);
        if reveal && at == 0 {
            // SAFETY: this is the next child on the current UI context.
            // Reset before drawing, so a shorter reply never paints a blank frame.
            unsafe { sys::igSetNextWindowScroll(sys::ImVec2_c { x: -1.0, y: 0.0 }); }
        }
        scroll(ui, "##command-pane-list", [width, body], || {
            let [left, start] = ui.cursor_screen_pos();
            let wide = ui.content_region_avail()[0];
            let top = ui.scroll_y();
            if reveal {
                let row = at as f32 * RESULT_H;
                let min = (row + RESULT_H - body).clamp(0.0, row);
                let next = (top + page_scroll).clamp(min, row);
                if next != top {
                    ui.set_scroll_y(next);
                    crate::perf::keep_drawing("command pane scroll");
                }
            }
            let words = asked(self.answered.as_deref().unwrap_or(&self.typed)).1.to_owned();
            // One with a glyph widens the place of every icon, so that the
            // names keep one column.
            let glyphs = found.iter().any(|f| weapon_mark::has_place(&f.tag));
            for n in visible(found.len(), top, body) {
                ui.set_cursor_screen_pos([left, start + n as f32 * RESULT_H]);
                if let Some(how) = self.result(ui, n, &found[n], &words, wide, glyphs) {
                    go = Some((n, how));
                }
            }
            end_at(ui, [left, start + found.len() as f32 * RESULT_H]);
        });
        let key = typing.then(|| Go::pressed(ui)).flatten().filter(|how| *how != Go::Inside || !self.shown_only);
        if let Some(how) = key && current.is_some_and(|f| how.words(f).is_some()) {
            go = Some((at, how));
        }
        if let Some((n, how)) = go && let Some(why) = how.off(&found[n]) {
            self.wrong = why.to_owned();
            go = None;
        }
        if key.is_some() || ui.is_mouse_released(MouseButton::Left) && ui.is_window_hovered_with_flags(WindowHoveredFlags::ROOT_AND_CHILD_WINDOWS) {
            self.type_on();
        }
        let selected = match self.on { On::Result(n) => found.get(n), _ => None };
        let hint = if !self.wrong.is_empty() {
            self.wrong.clone()
        } else if let Some(why) = selected.and_then(|f| f.off.as_ref()) {
            why.clone()
        } else {
            let mut hints = vec!["↑↓ Move".to_owned()];
            if let Some(f) = selected {
                for how in [Go::Open, Go::Beside, Go::Inside] {
                    if let Some(words) = how.words(f) {
                        hints.push(format!("{} {words}", Bound::Own(how.keys()).chord()));
                    }
                }
            }
            hints.join("   ")
        };
        let ink = if self.wrong.is_empty() { t::DIM } else { t::ERROR };
        text(ui, &dl, x + space::WORD, bottom - FOOT_H, FOOT_H, room[0] - 2.0 * space::WORD, ink, &hint);
        if self.shown_only { line(&dl, [x, y], [x + room[0], bottom], t::ACCENT); }
        end_at(ui, [x, bottom]);
        go
    }

    /// The search. Whether it is being typed in: the
    /// frame Return leaves it counts.
    fn head(&mut self, ui: &Ui, wide: f32) -> bool {
        let [x, y] = ui.cursor_screen_pos();
        let dl = theme::paint();
        fill(&dl, [x, y], [x + wide, y + HEAD_H], t::WINDOW);
        let mut left = x;
        let mut hint = "Search everything, or ask the assistant".to_owned();
        if !self.within.is_empty() {
            let name = if self.users { format!("Uses {} \u{203a}", self.within) } else { format!("{} \u{203a}", self.within) };
            left += text(ui, &dl, left, y, HEAD_H, wide * 0.4, t::LINK, &name) + space::edge();
            hint = if self.users { "Search the tags that use it" } else { "Search its fields" }.to_owned();
        }
        ui.set_cursor_screen_pos([left, mid(y, HEAD_H, super::dialog::field_height(size::SEARCH))]);
        let tip = Tip::new("Search everything", "Finds anything with a name and goes there or runs it").key(Bound::Own("Cmd+K"));
        let live = crate::ui::kit::touch::posed().is_none() && !self.shown_only;
        if live && ui.is_window_appearing() {
            self.type_on();
        }
        if live && self.wants {
            ui.set_keyboard_focus_here();
        }
        let search = Search { id: "command-pane-search", tip, hint: &hint, width: x + wide - left, count: "" };
        // Inside a tag it is another box: one that is being typed in keeps
        // its own words, and would put the last ones back over these.
        let inside = (!self.within.is_empty()).then(|| ui.push_id("inside"));
        if std::mem::take(&mut self.unread) {
            super::field::state::read_again(ui, &theme::hidden(search.id));
        }
        let (typed, typing) = search.show(ui, &mut self.typed, &mut self.caret);
        drop(inside);
        // A window still finding its size drops the request: it is asked
        // for until the search has the keyboard.
        self.wants &= !typing;
        if typed {
            self.wrong.clear();
            crate::perf::keep_drawing("command pane");
        }
        std::mem::replace(&mut self.typing, typing) || typing
    }


    fn result(&mut self, ui: &Ui, n: usize, f: &Found, typed: &str, w: f32, glyphs: bool) -> Option<Go> {
        let lit = self.on == On::Result(n);
        let id = format!("command-pane-{n}");
        let on = stop(ui, lit, || bare_touch(ui, &label(&f.words, &id), [w, RESULT_H]));
        let dl = theme::paint();
        fill(&dl, on.min, on.max, if lit { t::SELECTED } else { on.ease(theme::FLAT_BUTTON, t::POPUP_HOVER, t::ACCENT) });
        let (ink, bright, dim) = match (lit, f.off.is_some()) {
            (true, _) => (t::ON_SELECTED_NOTE, t::ON_SELECTED, t::ON_SELECTED_NOTE),
            (_, true) => (t::DIM, t::LABEL, t::DIM),
            _ => (t::LABEL, t::TEXT, t::DIM),
        };
        let y = on.min[1];
        let mut grid = super::row::RowGrid::new(ui, on.min[0], w, 0, 0.0);
        let alpha = if f.off.is_some() && !lit { 0.5 } else { 1.0 };
        if glyphs {
            let slot = weapon_mark::NARROW;
            let mark = weapon_mark::at(&f.tag).unwrap_or(weapon_mark::Mark::Icon);
            weapon_mark::draw(ui, mark, f.icon, [grid.icon, mid(y, RESULT_H, slot[1])], slot, alpha, lit);
            grid.name += slot[0] - size::ICON;
        } else {
            icon::draw_at(ui, f.icon, [grid.icon, mid(y, RESULT_H, size::ICON)], size::ICON, alpha);
        }
        super::audit::row(ui, &f.words, grid, y, RESULT_H);
        let note = if f.keys.is_empty() { f.note.clone() } else { format!("{}   {}", f.note, host_shell::words::keys(&f.keys)) };
        let fit = grid.fit(ui, &f.words, &note);
        let parts = if f.kind == Kind::Agent { Vec::new() } else { command_search::highlights(&f.words, typed) };
        let mut used = 0.0;
        let mut from = 0;
        for part in parts {
            used += text(ui, &dl, grid.name + used, y, RESULT_H, fit.room - used, ink, &f.words[from..part.start]);
            let _bold = super::words::push_bold(ui);
            used += text(ui, &dl, grid.name + used, y, RESULT_H, fit.room - used, bright, &f.words[part.clone()]);
            from = part.end;
        }
        text(ui, &dl, grid.name + used, y, RESULT_H, fit.room - used, ink, &f.words[from..]);
        text(ui, &dl, fit.x, y, RESULT_H, fit.width, dim, fit.value);
        on.ring(ui, &dl, lit);
        if on.focused || on.clicked || on.asks_menu(ui) {
            self.on = On::Result(n);
        }
        if let Some(_popup) = menu::context(ui, &id, &on) {
            for (i, how) in Go::ALL.into_iter().enumerate() {
                let Some(words) = how.words(f) else { continue };
                let entry = label(&words, &format!("command-pane-go-{i}"));
                if MenuRow::from_label(&entry).key(Bound::Own(how.keys())).off(how.off(f)).show(ui) {
                    self.type_on();
                    return Some(how);
                }
            }
        }
        on.clicked.then_some(if f.beside && (ui.io().key_ctrl() || ui.io().key_super()) { Go::Beside } else { Go::Open })
    }
}

/// A row of the results. Tab stops at the `picked` one alone and the arrows
/// go to the rest: a row picks itself as the keyboard reaches it, so Tab over
/// every row would leave only the last one's actions to go on to.
fn stop<T>(ui: &Ui, picked: bool, row: impl FnOnce() -> T) -> T {
    tight(ui, || if picked { row() } else { past_tab(ui, row) })
}

/// `words` on one line with `parts` of them in semibold, underlined.
/// Answers the width.
#[allow(clippy::too_many_arguments)]
pub(super) fn marked(ui: &Ui, dl: &Paint, [x, y]: [f32; 2], height: f32, room: f32, ink: [f32; 4], words: &str, parts: &[Range<usize>]) -> f32 {
    let mut at = 0.0;
    let mut from = 0;
    for part in parts {
        at += text(ui, dl, x + at, y, height, room - at, ink, &words[from..part.start]);
        let _bold = crate::ui::kit::words::push_bold(ui);
        let w = text(ui, dl, x + at, y, height, room - at, ink, &words[part.clone()]);
        let foot = crate::ui::kit::words::text_top(ui, y, height) + ui.text_line_height();
        fill(dl, [x + at, foot - 1.0], [x + at + w, foot], ink);
        at += w;
        from = part.end;
    }
    at + text(ui, dl, x + at, y, height, room - at, ink, &words[from..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_letter_narrows_the_search() {
        assert_eq!(asked("warthog"), (None, "warthog"));
        assert_eq!(asked("#warthog"), (Some(Kind::Tag), "warthog"));
        assert_eq!(asked("> save all "), (Some(Kind::Command), "save all"));
        assert_eq!(asked(""), (None, ""));
    }

    #[test]
    fn the_filter_letters_are_distinct() {
        let mut letters: Vec<char> = Kind::ALL.iter().filter_map(|k| k.prefix()).collect();
        letters.sort_unstable();
        letters.dedup();
        assert_eq!(letters, ['#', '/', ':', '>', '?', '@']);
    }

    #[test]
    fn a_name_that_begins_with_it_comes_first() {
        let whole = fits("warthog.vehicle", "wart").unwrap();
        let inside = fits("stalwart", "wart").unwrap();
        assert!(whole < inside);
        assert!(fits("objects\\vehicles\\warthog", "veh wart").is_some(), "every word of it, in any place");
        assert_eq!(fits("banshee", "wart"), None);
    }

    #[test]
    fn the_part_that_matched_is_marked() {
        assert_eq!(matched("Place a Warthog", "wart"), [8..12]);
        assert_eq!(matched("warthog", "hog wart"), [0..7], "parts that touch are one");
        assert!(matched("warthog", "").is_empty());
    }

    #[test]
    fn only_rows_in_view_are_visited() {
        assert_eq!(visible(200, 0.0, RESULT_H * 12.0), 0..12);
        assert_eq!(visible(200, RESULT_H * 191.5, RESULT_H * 12.0), 191..200);
        assert_eq!(visible(2, 0.0, RESULT_H * 12.0), 0..2);
        assert!(visible(2, 999.0, 100.0).is_empty());
    }

    #[test]
    fn a_page_is_a_screenful_and_stops_at_either_end() {
        assert_eq!(moved(2, 50, 0, 1, 13), 15);
        assert_eq!(moved(2, 50, 0, -1, 13), 0);
        assert_eq!(moved(49, 50, 0, 1, 13), 49);
        assert_eq!(moved(49, 50, 1, 0, 13), 0);
        assert_eq!(moved(0, 50, -1, 0, 13), 49);
    }

    #[test]
    fn a_result_says_what_its_keys_do_and_why_it_is_off() {
        let mut f = Found::new(Kind::Command, Icon::Play, "Play", "Game");
        assert_eq!(Go::Open.words(&f).as_deref(), Some("Run"));
        assert_eq!(Go::Copy.words(&f), None);
        f.off = Some("No level is open".into());
        assert_eq!(Go::Open.off(&f), Some("No level is open"));
        assert_eq!(Go::Copy.off(&f), None, "what stops it running does not stop its path being copied");
    }
}
