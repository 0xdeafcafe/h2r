//! The command pane (Command K, Command P): one search over everything
//! with a name. A first letter narrows it to one kind (`#` tags, `>`
//! commands), the results stand in groups with their counts, and the side
//! shows the picked one's picture, its facts and what the keys do with it
//! (docs/apps/studio/component-kit.md, "Command pane").

use std::ops::Range;

use dear_imgui_rs::{Key, TextureId, Ui, sys};

use super::icon::{self, Icon};
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{end_at, fill, label, line, scroll, text, tight, touch};
use crate::theme::{self, Paint};

/// What the search is narrowed to, in the order the groups stand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Tag,
    /// Something placed in the open level.
    Placed,
    /// A field of the tag in front.
    Field,
    Command,
    Setting,
    Help,
    /// Where you were, which nothing narrows to: it comes last.
    Recent,
}

impl Kind {
    pub(crate) const ALL: [Kind; 7] = [Kind::Tag, Kind::Placed, Kind::Field, Kind::Command, Kind::Setting, Kind::Help, Kind::Recent];

    /// The first letter that narrows to it.
    pub(crate) const fn prefix(self) -> Option<char> {
        match self {
            Kind::Tag => Some('#'),
            Kind::Placed => Some('@'),
            Kind::Field => Some(':'),
            Kind::Command => Some('>'),
            Kind::Setting => Some('/'),
            Kind::Help => Some('?'),
            Kind::Recent => None,
        }
    }

    pub(crate) const fn title(self) -> &'static str {
        match self {
            Kind::Tag => "Tags",
            Kind::Placed => "In this level",
            Kind::Field => "Fields",
            Kind::Command => "Commands",
            Kind::Setting => "Settings",
            Kind::Help => "Help",
            Kind::Recent => "Recent",
        }
    }

    const fn does(self) -> &'static str {
        match self {
            Kind::Tag => "Shows only tags",
            Kind::Placed => "Shows only what stands in the open level",
            Kind::Field => "Shows only fields of the open tag",
            Kind::Command => "Shows only what Studio can do",
            Kind::Setting => "Shows only settings",
            Kind::Help => "Shows only help",
            Kind::Recent => "Shows where you were",
        }
    }
}

/// What is typed, split into the kind it is narrowed to and the words.
pub(crate) fn asked(typed: &str) -> (Option<Kind>, &str) {
    let typed = typed.trim_start();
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
fn matched(words: &str, typed: &str) -> Vec<Range<usize>> {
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
    pub words: String,
    /// Where it is, or what it does.
    pub note: String,
    /// A command's keys.
    pub keys: Bound,
    /// What the side says of it, a line each.
    pub facts: Vec<String>,
    pub picture: Option<TextureId>,
    /// The tree that shows it (`Tag Explorer`), and whether it can be
    /// searched inside.
    pub tree: &'static str,
    pub inside: bool,
    /// Why it cannot be run now.
    pub off: Option<String>,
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
}

impl Go {
    const ALL: [Go; 4] = [Go::Open, Go::Beside, Go::InTree, Go::Inside];

    fn keys(self) -> &'static str {
        match self {
            Go::Open => "Return",
            Go::Beside => "Cmd+Return",
            Go::InTree => "Alt+Return",
            Go::Inside => "Tab",
        }
    }

    /// What it is called for `f`, if `f` takes it.
    fn words(self, f: &Found) -> Option<String> {
        let opens = matches!(f.kind, Kind::Tag | Kind::Recent);
        match self {
            Go::Open => Some(if f.kind == Kind::Command { "Run" } else { "Open" }.into()),
            Go::Beside => opens.then(|| "Open beside".into()),
            Go::InTree => (!f.tree.is_empty()).then(|| format!("Show in {}", f.tree)),
            Go::Inside => f.inside.then(|| "Search inside it".into()),
        }
    }
}

/// The pane's state, kept by the window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CommandPane {
    pub typed: String,
    pub on: usize,
    /// What the fields are searched in: the open tag's name.
    pub inside: String,
    /// The Kit page shows it among other parts: Tab stays the page's.
    pub shown_only: bool,
}

/// The pane, its list and the picture at its side.
pub(crate) const SIZE: [f32; 2] = [860.0, 520.0];
const LIST_W: f32 = 558.0;
const PICTURE_H: f32 = 190.0;
const HEAD_H: f32 = 36.0;
const TABS_H: f32 = 24.0;
const FOOT_H: f32 = 26.0;
const RESULT_H: f32 = 24.0;
/// The results of one kind while every kind shows.
const FEW: usize = 3;

/// A line of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Line {
    Head(Kind, usize),
    Result(usize),
}

impl Line {
    fn height(self) -> f32 {
        if matches!(self, Line::Head(..)) { size::BAND } else { RESULT_H }
    }
}

/// `found` in its groups, a header over each: a few of each kind, or all
/// of the one it is narrowed to.
fn grouped(kinds: &[Kind], narrowed: Option<Kind>) -> Vec<Line> {
    let mut lines = Vec::new();
    for kind in Kind::ALL.into_iter().filter(|k| narrowed.is_none_or(|n| n == *k)) {
        let of = || kinds.iter().enumerate().filter(move |(_, k)| **k == kind).map(|(n, _)| n);
        let count = of().count();
        if count > 0 {
            lines.push(Line::Head(kind, count));
            lines.extend(of().take(if narrowed.is_some() { count } else { FEW }).map(Line::Result));
        }
    }
    lines
}

impl CommandPane {
    /// Draw it at the cursor: the search, the kinds, the results of what
    /// is typed (`found`, the best of each kind first) and the side. The
    /// result to go to, and how. Its window and Escape are the caller's.
    pub(crate) fn show(&mut self, ui: &Ui, found: &[Found]) -> Option<(usize, Go)> {
        let [x, y] = ui.cursor_screen_pos();
        let b = [x + SIZE[0], y + SIZE[1]];
        let dl = theme::paint();
        fill(&dl, [x, y], b, t::PANE);
        let live = theme::posed().is_none();
        if ui.is_window_appearing() && live && !self.shown_only {
            ui.set_keyboard_focus_here();
        }
        let typing = self.head(ui, found.len());
        self.kinds(ui, [x + space::WORD, y + HEAD_H]);
        let kinds: Vec<Kind> = found.iter().map(|f| f.kind).collect();
        let lines = grouped(&kinds, asked(&self.typed).0);
        let order: Vec<usize> = lines.iter().filter_map(|l| if let Line::Result(n) = l { Some(*n) } else { None }).collect();
        let mut at = order.iter().position(|n| *n == self.on).unwrap_or(0);
        let mut moved = false;
        if live && typing && !order.is_empty() {
            let step = i32::from(ui.is_key_pressed(Key::DownArrow)) - i32::from(ui.is_key_pressed(Key::UpArrow));
            at = (at as i32 + step).rem_euclid(order.len() as i32) as usize;
            moved = step != 0;
        }
        self.on = order.get(at).copied().unwrap_or(0);
        let mut go = None;
        let top = y + HEAD_H + TABS_H;
        let body = SIZE[1] - HEAD_H - TABS_H - FOOT_H;
        ui.set_cursor_screen_pos([x + 1.0, top]);
        scroll(ui, "##command-pane-list", [LIST_W - 1.0, body], || {
            go = self.list(ui, found, &lines, body, moved).map(|n| (n, Go::Open));
        });
        if order.is_empty() {
            ui.set_cursor_screen_pos([x, top]);
            super::feedback::empty(ui, "command-pane-none", Icon::Search, "Nothing by that name", "A kind over the list narrows the search", None, [LIST_W, body]);
        }
        fill(&dl, [x + LIST_W, top], [x + LIST_W + 1.0, top + body], t::LINE);
        if let Some(f) = order.get(at).and_then(|n| found.get(*n)) {
            let side = self.side(ui, &dl, [x + LIST_W + 1.0, top], f);
            let key = (live && typing).then(|| self.pressed(ui, f)).flatten();
            go = go.or(side.or(key).filter(|_| f.off.is_none()).map(|how| (self.on, how)));
        }
        foot(ui, &dl, [x, b[1] - FOOT_H], SIZE[0]);
        line(&dl, [x, y], b, t::ACCENT);
        end_at(ui, [x, b[1]]);
        go
    }

    /// The search and how much it found. Whether it is being typed in.
    fn head(&mut self, ui: &Ui, count: usize) -> bool {
        let [x, y] = ui.cursor_screen_pos();
        let dl = theme::paint();
        fill(&dl, [x, y], [x + SIZE[0], y + HEAD_H], t::WINDOW);
        icon::draw(ui, Icon::Search, [x + 10.0, y + 10.0]);
        let words = match count {
            1 => "1 match".to_owned(),
            n => format!("{} matches", theme::thousands(n)),
        };
        let w = ui.calc_text_size(&words)[0];
        text(ui, &dl, x + SIZE[0] - w - 10.0, y, HEAD_H, w + 1.0, t::DIM, &words);
        ui.set_cursor_screen_pos([x + 30.0, y]);
        let tip = Tip::new("Search everything", "Finds anything with a name and goes there or runs it").key(Bound::Own("Cmd+K"));
        let hint = "Search tags, this level, fields, commands and settings";
        let (typed, typing) = super::field::line_edit(ui, "command-pane-search", tip, hint, &mut self.typed, [SIZE[0] - w - 50.0, HEAD_H]);
        if typed {
            self.on = usize::MAX;
        }
        typing
    }

    /// The kinds, each with the letter that narrows to it.
    fn kinds(&mut self, ui: &Ui, at: [f32; 2]) {
        ui.set_cursor_screen_pos(at);
        let now = asked(&self.typed).0;
        let every = [None].into_iter().chain(Kind::ALL.into_iter().filter(|k| k.prefix().is_some()).map(Some));
        for (n, kind) in every.enumerate() {
            if n > 0 {
                ui.same_line_with_spacing(0.0, 0.0);
            }
            let (words, does) = match kind {
                None => ("Everything".to_owned(), "Shows every kind of thing"),
                Some(k) => (format!("{} {}", k.title(), k.prefix().unwrap_or_default()), k.does()),
            };
            let w = (ui.calc_text_size(&words)[0] + 2.0 * space::WORD).ceil();
            let on = tight(ui, || touch(ui, &label(&words, &format!("command-pane-kind-{n}")), [w, size::BLOCK], &Tip::new(&words, does)));
            let dl = theme::paint();
            let lit = now == kind;
            fill(&dl, on.min, on.max, if lit { t::LINE } else { on.ease(theme::FLAT_BUTTON, t::POPUP_HOVER, t::ACCENT) });
            text(ui, &dl, on.min[0] + space::WORD, on.min[1], size::BLOCK, w, t::TEXT, &words);
            on.ring(ui, &dl, false);
            if on.clicked {
                let rest = asked(&self.typed).1.to_owned();
                self.typed = kind.and_then(Kind::prefix).map_or(rest.clone(), |c| format!("{c}{rest}"));
                self.on = usize::MAX;
            }
        }
    }

    /// The lines in sight. The result pressed twice, or with Return.
    fn list(&mut self, ui: &Ui, found: &[Found], lines: &[Line], h: f32, moved: bool) -> Option<usize> {
        let [x, y] = ui.cursor_screen_pos();
        let w = ui.content_region_avail()[0];
        let top = ui.scroll_y();
        let words = asked(&self.typed).1.to_owned();
        let mut go = None;
        let mut at = 0.0;
        for l in lines {
            let tall = l.height();
            if moved && *l == Line::Result(self.on) {
                // The first of a group brings its header with it.
                if at - size::BAND < top {
                    ui.set_scroll_y((at - size::BAND).max(0.0));
                } else if at + tall > top + h {
                    ui.set_scroll_y(at + tall - h);
                }
            }
            if at + tall >= top && at <= top + h {
                ui.set_cursor_screen_pos([x, y + at]);
                match *l {
                    Line::Head(kind, count) => self.group(ui, kind, count, w),
                    Line::Result(n) => go = self.result(ui, n, &found[n], &words, w).then_some(n).or(go),
                }
            }
            at += tall;
        }
        end_at(ui, [x, y + at]);
        go
    }

    fn group(&self, ui: &Ui, kind: Kind, count: usize, w: f32) {
        let [x, y] = ui.cursor_screen_pos();
        let dl = theme::paint();
        fill(&dl, [x, y], [x + w, y + size::BAND], t::BAND);
        let title = match kind {
            Kind::Field if !self.inside.is_empty() => format!("Fields in {}", self.inside),
            _ => kind.title().to_owned(),
        };
        text(ui, &dl, x + space::WORD, y, size::BAND, w, t::LABEL, &title);
        let count = theme::thousands(count);
        let cw = ui.calc_text_size(&count)[0];
        text(ui, &dl, x + w - cw - space::WORD, y, size::BAND, cw + 1.0, t::DIM, &count);
    }

    /// A result: a press picks it, and a press on the picked one, or
    /// Return, goes to it.
    fn result(&mut self, ui: &Ui, n: usize, f: &Found, typed: &str, w: f32) -> bool {
        let _off = theme::off(ui, f.off.as_deref());
        let tip = Tip::new(&f.words, &f.note).key(f.keys);
        let on = tight(ui, || touch(ui, &label(&f.words, &format!("command-pane-{n}")), [w, RESULT_H], &tip));
        let dl = theme::paint();
        let lit = n == self.on;
        fill(&dl, on.min, on.max, if lit { t::SELECTED } else { on.ease(theme::FLAT_BUTTON, t::POPUP_HOVER, t::ACCENT) });
        let (ink, dim) = if lit { (t::ON_SELECTED, t::ON_SELECTED) } else { (t::TEXT, t::DIM) };
        let y = on.min[1];
        icon::draw(ui, f.icon, [on.min[0] + space::WORD, y + 4.0]);
        let keys = if lit && f.keys == Bound::None { Bound::Own("Return") } else { f.keys }.chord();
        let kw = ui.calc_text_size(&keys)[0];
        let right = on.max[0] - kw - space::WORD;
        text(ui, &dl, right, y, RESULT_H, kw + 1.0, ink, &keys);
        let mut x = on.min[0] + space::WORD + size::ICON + space::TAB;
        x += marked(ui, &dl, [x, y], right - x - space::WORD, ink, &f.words, &matched(&f.words, typed)) + space::WORD;
        text(ui, &dl, x, y, RESULT_H, right - x - space::WORD, dim, &f.note);
        on.ring(ui, &dl, lit);
        if on.focused {
            self.on = n;
        }
        if on.clicked {
            self.on = n;
            return lit && f.off.is_none();
        }
        false
    }

    /// The picked result's picture, name, facts and what can be done.
    fn side(&self, ui: &Ui, dl: &Paint, [x, y]: [f32; 2], f: &Found) -> Option<Go> {
        let w = SIZE[0] - LIST_W - 2.0;
        fill(dl, [x, y], [x + w, y + PICTURE_H], t::WELL);
        match f.picture {
            Some(picture) => ui.get_window_draw_list().add_image(picture, [x, y], [x + w, y + PICTURE_H], [0.0; 2], [1.0; 2], [1.0; 4]),
            None => icon::draw_at(ui, f.icon, [x + (w - 48.0) * 0.5, y + (PICTURE_H - 48.0) * 0.5], 48.0, 1.0),
        }
        let left = x + space::WORD;
        let room = w - 2.0 * space::WORD;
        let mut at = y + PICTURE_H + space::WORD;
        {
            let _bold = theme::push_bold(ui);
            text(ui, dl, left, at, size::BAND, room, t::TEXT, &f.words);
        }
        at += size::BAND;
        let facts = f.facts.iter().map(|w| (w.as_str(), t::TEXT));
        let why = f.off.iter().map(|w| (w.as_str(), t::WARN));
        for (words, ink) in std::iter::once((f.note.as_str(), t::DIM)).chain(facts).chain(why) {
            text(ui, dl, left, at, size::BAND, room, ink, words);
            at += size::BAND;
        }
        at += space::WORD;
        let mut go = None;
        let _off = theme::off(ui, f.off.as_deref());
        for (n, how) in Go::ALL.into_iter().enumerate() {
            let Some(words) = how.words(f) else { continue };
            ui.set_cursor_screen_pos([x + 1.0, at]);
            let tip = Tip::new(&words, "What the keys beside it do too").key(Bound::Own(how.keys()));
            let on = tight(ui, || touch(ui, &label(&words, &format!("command-pane-go-{n}")), [w - 2.0, size::BLOCK], &tip));
            fill(dl, on.min, on.max, on.ease(theme::FLAT_BUTTON, t::POPUP_HOVER, t::ACCENT));
            text(ui, dl, left, at, size::BLOCK, 30.0, t::LABEL, &Bound::Own(how.keys()).chord());
            text(ui, dl, left + 30.0, at, size::BLOCK, room - 30.0, t::TEXT, &words);
            on.ring(ui, dl, false);
            if on.clicked {
                go = Some(how);
            }
            at += size::BLOCK;
        }
        go
    }

    /// The keys pressed for the picked result while the search has them.
    fn pressed(&self, ui: &Ui, f: &Found) -> Option<Go> {
        let io = ui.io();
        if f.inside && !self.shown_only {
            // The search box would pass Tab on to the next part.
            // SAFETY: claims a key on the UI thread's context, inside a
            // window, for the frame to come.
            unsafe { sys::igSetKeyOwner(Key::Tab as sys::ImGuiKey, sys::igGetID_Str(c"command-pane-tab".as_ptr()), 0) };
            if ui.is_key_pressed(Key::Tab) && !io.key_shift() {
                return Some(Go::Inside);
            }
        }
        if !ui.is_key_pressed(Key::Enter) {
            return None;
        }
        let how = match () {
            () if io.key_super() || io.key_ctrl() => Go::Beside,
            () if io.key_alt() => Go::InTree,
            () => Go::Open,
        };
        how.words(f).map(|_| how)
    }
}

/// `words` on one line with `parts` of them in semibold, underlined.
/// Answers the width.
fn marked(ui: &Ui, dl: &Paint, [x, y]: [f32; 2], room: f32, ink: [f32; 4], words: &str, parts: &[Range<usize>]) -> f32 {
    let mut at = 0.0;
    let mut from = 0;
    for part in parts {
        at += text(ui, dl, x + at, y, RESULT_H, room - at, ink, &words[from..part.start]);
        let _bold = theme::push_bold(ui);
        let w = text(ui, dl, x + at, y, RESULT_H, room - at, ink, &words[part.clone()]);
        let foot = theme::text_top(ui, y, RESULT_H) + ui.text_line_height();
        fill(dl, [x + at, foot - 1.0], [x + at + w, foot], ink);
        at += w;
        from = part.end;
    }
    at + text(ui, dl, x + at, y, RESULT_H, room - at, ink, &words[from..])
}

fn foot(ui: &Ui, dl: &Paint, [x, y]: [f32; 2], w: f32) {
    fill(dl, [x, y], [x + w, y + FOOT_H], t::WINDOW);
    let mut at = x + space::WORD;
    let tab = format!("{} go inside", Bound::Own("Tab").chord());
    let esc = format!("{} closes", Bound::Own("Esc").chord());
    for words in ["\u{2191}\u{2193} move", &tab, &esc] {
        at += text(ui, dl, at, y, FOOT_H, w, t::DIM, words) + 2.0 * space::WORD;
    }
    let words = format!("{} or {} from anywhere", Bound::Own("Cmd+K").chord(), Bound::Own("Cmd+P").chord());
    let ww = ui.calc_text_size(&words)[0];
    text(ui, dl, x + w - ww - space::WORD, y, FOOT_H, ww + 1.0, t::DIM, &words);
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
    fn every_kind_has_a_letter_of_its_own() {
        let mut letters: Vec<char> = Kind::ALL.iter().filter_map(|k| k.prefix()).collect();
        letters.sort_unstable();
        letters.dedup();
        assert_eq!(letters.len(), Kind::ALL.len() - 1, "all but Recent");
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
    fn recent_stands_last_and_a_group_shows_a_few() {
        let mut kinds = vec![Kind::Recent];
        kinds.extend([Kind::Tag; 7]);
        let lines = grouped(&kinds, None);
        assert_eq!(lines[0], Line::Head(Kind::Tag, 7));
        assert_eq!(lines.len(), 1 + FEW + 2);
        assert_eq!(lines[lines.len() - 1], Line::Result(0));
        assert_eq!(grouped(&kinds, Some(Kind::Tag)).len(), 8);
    }
}
