//! The command pane (Command K, Command P): one search over everything
//! with a name. A first letter narrows it to one kind (`#` tags, `>`
//! commands), the results stand in groups with their counts, and the side
//! shows the picked one's picture, its facts and what the keys do with it
//! (docs/apps/studio/component-kit.md, "Command pane").

use std::ops::Range;

use dear_imgui_rs::{Key, MouseButton, Ui, WindowFlags, WindowHoveredFlags, sys};

use super::field::Search;
use super::icon::{self, Icon};
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{end_at, fill, label, line, mid, past_tab, scroll, text, tight, touch};
use super::words;
use crate::theme::{self, Paint};

/// What a result is, in the order the groups stand.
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
    /// A method of Studio's API: folded away while every kind shows.
    Method,
}

impl Kind {
    pub(crate) const ALL: [Kind; 10] =
        [Kind::Tag, Kind::Placed, Kind::File, Kind::Field, Kind::Command, Kind::Setting, Kind::Help, Kind::Recent, Kind::Agent, Kind::Method];

    /// The first letter that narrows to it; the rest show with everything.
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

    pub(crate) const fn title(self) -> &'static str {
        match self {
            Kind::Tag => "Tags",
            Kind::Placed => "In this level",
            Kind::File => "Levels and packages",
            Kind::Field => "Fields",
            Kind::Command => "Commands",
            Kind::Setting => "Settings",
            Kind::Help => "Help",
            Kind::Recent => "Recent",
            Kind::Agent => "Agent",
            Kind::Method => "API methods",
        }
    }

    const fn does(self) -> &'static str {
        match self {
            Kind::Tag => "Shows only tags",
            Kind::Placed => "Shows only what stands in the open level",
            Kind::File => "Shows only levels and packages",
            Kind::Field => "Shows only fields of the open tag",
            Kind::Command => "Shows only what Studio can do",
            Kind::Setting => "Shows only settings",
            Kind::Help => "Shows only help",
            Kind::Recent => "Shows where you were",
            Kind::Agent => "Sends what is typed to the agent",
            Kind::Method => "Shows only the API's methods",
        }
    }

    /// Whether a search narrowed to this kind shows `kind` too: a setting,
    /// a page of help and an API method are run as a command is.
    fn holds(self, kind: Kind) -> bool {
        self == kind || (self == Kind::Command && matches!(kind, Kind::Setting | Kind::Help | Kind::Method))
    }

    /// Whether its best result can put its group first.
    fn leads(self) -> bool {
        !matches!(self, Kind::Help | Kind::Recent | Kind::Agent | Kind::Method)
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
    pub words: String,
    /// Where it is, or what it does.
    pub note: String,
    /// A command's keys, as the shortcut table writes them.
    pub keys: String,
    /// What the side says of it, a paragraph each.
    pub facts: Vec<String>,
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
            words: words.into(),
            note: note.into(),
            keys: String::new(),
            facts: Vec::new(),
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
    fn words(self, f: &Found) -> Option<String> {
        match self {
            Go::Open if !f.verb.is_empty() => Some(f.verb.into()),
            Go::Open => Some(
                match f.kind {
                    Kind::Command | Kind::Method => "Run",
                    Kind::Setting => "Change",
                    Kind::Placed | Kind::Field => "Go to it",
                    Kind::Agent => "Send to the agent",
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
    fn off(self, f: &Found) -> Option<&str> {
        f.off.as_deref().filter(|_| matches!(self, Go::Open | Go::Beside))
    }

    /// The one the keys pressed this frame ask for.
    fn pressed(ui: &Ui) -> Option<Go> {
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

/// What the pane is on: a result, or the row that shows the rest of a group.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum On {
    /// The first there is.
    #[default]
    First,
    Result(usize),
    More(Kind),
}

/// The pane's state, kept by the window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CommandPane {
    pub typed: String,
    pub on: On,
    /// Whose fields the fields are: the open tag's name.
    pub inside: String,
    /// What it searches inside of, when it is not everything.
    pub within: String,
    /// It lists what uses that, not what is in it.
    pub users: bool,
    /// What went wrong, over the foot's words until something is typed.
    pub wrong: String,
    /// There is more than it was given.
    pub cut: bool,
    /// What it says when nothing is found: the words, and the hint.
    pub none: Option<(&'static str, &'static str)>,
    /// The Kit page shows it among other parts: Tab stays the page's.
    pub shown_only: bool,
    /// The groups shown whole.
    pub(super) opened: Vec<Kind>,
    /// The search had the keyboard last frame, wants it, and wants its
    /// caret at the end when it has it.
    pub(super) typing: bool,
    pub(super) wants: bool,
    pub(super) caret: bool,
}

/// The pane at its full size, its list and the picture at its side.
pub(crate) const SIZE: [f32; 2] = [860.0, 520.0];
const LIST_W: f32 = 558.0;
const PICTURE_H: f32 = 190.0;
const HEAD_H: f32 = 36.0;
const TABS_H: f32 = 24.0;
const FOOT_H: f32 = 26.0;
/// The results of one kind while every kind shows.
const FEW: usize = 3;
/// The rows Page Up and Page Down move in a list of one group.
const PAGE: i32 = 12;
/// How far down the window it stands.
const TOP: f32 = 80.0;

/// A line of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Line {
    Head(Kind, usize),
    Result(usize),
    /// The rest of a group, and how many that is.
    More(Kind, usize),
}

impl Line {
    fn height(self) -> f32 {
        if matches!(self, Line::Head(..)) { size::BAND } else { size::row() }
    }

    fn on(self) -> Option<On> {
        match self {
            Line::Head(..) => None,
            Line::Result(n) => Some(On::Result(n)),
            Line::More(kind, _) => Some(On::More(kind)),
        }
    }
}

/// The results in their groups, a header over each: a few of each kind
/// with a row for the rest, or all of a kind it is narrowed to, that stands
/// alone or was opened. The group of the best result comes first and the
/// others keep their order, with where you were near the end.
fn grouped(kinds: &[Kind], narrowed: Option<Kind>, opened: &[Kind]) -> Vec<Line> {
    let mut order: Vec<Kind> = Kind::ALL.into_iter().filter(|k| kinds.contains(k) && narrowed.is_none_or(|n| n.holds(*k))).collect();
    let lead = kinds.first().copied().filter(|k| *k == Kind::Agent).or_else(|| kinds.iter().copied().find(|k| k.leads()));
    if let Some(at) = lead.and_then(|k| order.iter().position(|o| *o == k)) {
        order[..=at].rotate_right(1);
    }
    let whole = narrowed.is_some() || order.len() == 1;
    let mut lines = Vec::new();
    for kind in order {
        let of: Vec<usize> = (0..kinds.len()).filter(|n| kinds[*n] == kind).collect();
        let shown = match kind {
            _ if whole || opened.contains(&kind) => of.len(),
            Kind::Method => 0,
            // One left over takes the room of the row that would offer it.
            _ if of.len() <= FEW + 1 => of.len(),
            _ => FEW,
        };
        lines.push(Line::Head(kind, of.len()));
        lines.extend(of[..shown].iter().copied().map(Line::Result));
        if shown < of.len() {
            lines.push(Line::More(kind, of.len() - shown));
        }
    }
    lines
}

/// The place in `order` a page down (or up) from `at`: the next group's
/// first row, or a page of rows in a list of one group.
fn paged(lines: &[Line], at: usize, down: bool) -> usize {
    let mut starts = Vec::new();
    let mut rows = 0_usize;
    for l in lines {
        match l {
            Line::Head(..) => starts.push(rows),
            _ => rows += 1,
        }
    }
    let last = rows.saturating_sub(1);
    if starts.len() < 2 {
        let step = if down { PAGE } else { -PAGE };
        return (at as i32 + step).clamp(0, last as i32) as usize;
    }
    let here = starts.iter().rposition(|s| *s <= at).unwrap_or(0);
    let next = if down { (here + 1) % starts.len() } else { (here + starts.len() - 1) % starts.len() };
    starts[next].min(last)
}

/// The window of the command pane, over the page near its top, with the
/// page dimmed. `size` is cut to the window; a height of 0 fits what `body`
/// draws. Whether it is open.
pub(crate) fn window(ui: &Ui, id: &str, size: [f32; 2], body: impl FnOnce()) -> bool {
    let [x, y] = ui.main_viewport().work_pos();
    let [w, h] = ui.main_viewport().work_size();
    let top = TOP.min(h * 0.1).round();
    let size = [size[0].min(w - 2.0 * space::WORD), size[1].min(h - top - space::WORD)];
    // SAFETY: plain next-window requests on the UI thread, read by the
    // modal begun next (condition 1 is Always).
    unsafe {
        sys::igSetNextWindowPos(sys::ImVec2 { x: (x + w * 0.5).round(), y: y + top }, 1, sys::ImVec2 { x: 0.5, y: 0.0 });
        sys::igSetNextWindowSize(sys::ImVec2 { x: size[0], y: size[1] }, 1);
    }
    let still = WindowFlags::NO_TITLE_BAR | WindowFlags::NO_RESIZE | WindowFlags::NO_MOVE | WindowFlags::NO_SAVED_SETTINGS;
    super::focus::before_popup(ui, id);
    theme::push_flat_window();
    let modal = ui.begin_modal_popup_config(id).flags(still | WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE).begin();
    // Inside it when it is open, so what it opens has the plain style.
    theme::pop_vars(3);
    if modal.is_none() {
        return false;
    }
    theme::accent_edge();
    body();
    true
}

/// The bar over a page the command pane turns to: what it is about.
pub(crate) fn title(ui: &Ui, icon: Icon, words: &str) {
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0];
    let dl = theme::paint();
    fill(&dl, [x, y], [x + w, y + HEAD_H], t::WINDOW);
    icon::draw(ui, icon, [x + 10.0, y + 10.0]);
    let _bold = crate::ui::kit::words::push_bold(ui);
    text(ui, &dl, x + 34.0, y, HEAD_H, w - 44.0, t::TEXT, words);
    end_at(ui, [x, y + HEAD_H]);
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
    /// It opens with `typed` in the search, the caret after it.
    pub(crate) fn with(typed: String) -> Self {
        Self { typed, wants: true, caret: true, ..Self::default() }
    }

    /// Put the keyboard back in the search, the caret at its end.
    pub(crate) fn type_on(&mut self) {
        (self.wants, self.caret) = (true, true);
    }

    /// What is typed is no longer what the list was for.
    fn afresh(&mut self) {
        self.on = On::First;
        self.opened.clear();
        self.wrong.clear();
        crate::perf::keep_drawing("command pane");
    }

    /// Show the whole of `kind`, on the first row that was not shown.
    fn open_group(&mut self, kinds: &[Kind], kind: Kind) {
        let shown = if kind == Kind::Method { 0 } else { FEW };
        let next = kinds.iter().enumerate().filter(|(_, k)| **k == kind).map(|(n, _)| n).nth(shown);
        self.on = next.map_or(On::First, On::Result);
        self.opened.push(kind);
        self.type_on();
    }

    /// Draw it at the cursor, `room` big: the search, the kinds, the
    /// results of what is typed (`found`, the best first) and the side.
    /// `well` draws a result's picture in the size it is given and says
    /// whether it had one. The result to go to, and how. Its window and
    /// Escape are the caller's.
    pub(crate) fn show(&mut self, ui: &Ui, room: [f32; 2], found: &[Found], well: &mut dyn FnMut(&Ui, usize, [f32; 2]) -> bool) -> Option<(usize, Go)> {
        let [x, y] = ui.cursor_screen_pos();
        let b = [x + room[0], y + room[1]];
        let dl = theme::paint();
        fill(&dl, [x, y], b, t::PANE);
        let live = crate::ui::kit::touch::posed().is_none();
        let before = self.typed.clone();
        let typing = self.head(ui, room[0], found);
        self.kinds(ui, [x + space::WORD, y + HEAD_H]);
        let old = self.typed != before;
        let kinds: Vec<Kind> = found.iter().map(|f| f.kind).collect();
        let lines = grouped(&kinds, asked(&self.typed).0, &self.opened);
        let order: Vec<On> = lines.iter().filter_map(|l| l.on()).collect();
        let mut at = order.iter().position(|o| *o == self.on).unwrap_or(0);
        let mut moved = false;
        if live && typing && !order.is_empty() {
            claim(&[Key::UpArrow, Key::DownArrow, Key::PageUp, Key::PageDown]);
            let of = |down, up| i32::from(ui.is_key_pressed(down)) - i32::from(ui.is_key_pressed(up));
            let (step, page) = (of(Key::DownArrow, Key::UpArrow), of(Key::PageDown, Key::PageUp));
            if step != 0 {
                at = (at as i32 + step).rem_euclid(order.len() as i32) as usize;
            } else if page != 0 {
                at = paged(&lines, at, page > 0);
            }
            moved = step != 0 || page != 0;
        }
        self.on = order.get(at).copied().unwrap_or_default();
        let mut go = None;
        let top = y + HEAD_H + TABS_H;
        let body = (room[1] - HEAD_H - TABS_H - FOOT_H).max(size::row());
        let list_w = LIST_W.min((room[0] * 0.65).round());
        ui.set_cursor_screen_pos([x + 1.0, top]);
        let mut opens = None;
        scroll(ui, "##command-pane-list", [list_w - 1.0, body], || {
            (go, opens) = self.list(ui, found, &lines, body, moved);
        });
        let mut go = go.map(|n| (n, Go::Open));
        if order.is_empty() {
            let (words, hint) = self.none.unwrap_or(("Nothing by that name", "A kind over the list narrows the search"));
            ui.set_cursor_screen_pos([x, top]);
            super::feedback::empty(ui, "command-pane-none", Icon::Search, words, hint, None, [list_w, body]);
        }
        fill(&dl, [x + list_w, top], [x + list_w + 1.0, top + body], t::LINE);
        let key = (live && typing).then(|| Go::pressed(ui)).flatten();
        match self.on {
            On::Result(n) if n < found.len() => {
                let f = &found[n];
                if f.inside && typing && !self.shown_only {
                    // The search box would pass Tab on to the next part.
                    claim(&[Key::Tab]);
                }
                let tab = |how: &Go| *how != Go::Inside || !self.shown_only;
                let side = self.side(ui, [x + list_w + 1.0, top], [room[0] - list_w - 2.0, body], n, f, well);
                let how = side.or(key.filter(tab)).filter(|how| how.words(f).is_some());
                if let Some(why) = how.and_then(|how| how.off(f)) {
                    self.wrong = why.to_owned();
                } else {
                    go = go.or(how.map(|how| (n, how)));
                }
            }
            On::More(kind) if key == Some(Go::Open) => opens = Some(kind),
            _ => {}
        }
        if let Some(kind) = opens {
            self.open_group(&kinds, kind);
        }
        // Return and a press both take the keyboard out of the search.
        let pressed = ui.is_mouse_released(MouseButton::Left) && ui.is_window_hovered_with_flags(WindowHoveredFlags::ROOT_AND_CHILD_WINDOWS);
        if pressed || key.is_some_and(|how| how != Go::Inside) {
            self.type_on();
        }
        if old {
            // `found` is of the words before these: a place in it is some
            // other result's in the list to come.
            self.on = On::First;
        }
        self.foot(ui, &dl, [x, b[1] - FOOT_H], room[0]);
        line(&dl, [x, y], b, t::ACCENT);
        end_at(ui, [x, b[1]]);
        go
    }

    /// The search and how much it found. Whether it is being typed in: the
    /// frame Return leaves it counts.
    fn head(&mut self, ui: &Ui, wide: f32, found: &[Found]) -> bool {
        let [x, y] = ui.cursor_screen_pos();
        let dl = theme::paint();
        fill(&dl, [x, y], [x + wide, y + HEAD_H], t::WINDOW);
        let words = match found.iter().filter(|f| f.kind != Kind::Agent).count() {
            0 if self.none.is_some() => String::new(),
            n if self.cut => format!("The best {}", crate::ui::kit::words::thousands(n)),
            1 => "1 match".to_owned(),
            n => format!("{} matches", crate::ui::kit::words::thousands(n)),
        };
        let mut left = x + space::edge();
        let mut hint = "Search everything, or ask the agent".to_owned();
        if !self.within.is_empty() {
            let name = if self.users { format!("Uses {} \u{203a}", self.within) } else { format!("{} \u{203a}", self.within) };
            left += text(ui, &dl, left, y, HEAD_H, wide * 0.4, t::LINK, &name) + space::edge();
            hint = if self.users { "Search the tags that use it" } else { "Search its fields" }.to_owned();
        }
        ui.set_cursor_screen_pos([left, mid(y, HEAD_H, size::SEARCH)]);
        let tip = Tip::new("Search everything", "Finds anything with a name and goes there or runs it").key(Bound::Own("Cmd+K"));
        let live = crate::ui::kit::touch::posed().is_none() && !self.shown_only;
        if live && ui.is_window_appearing() {
            self.type_on();
        }
        if live && self.wants {
            ui.set_keyboard_focus_here();
        }
        let search = Search { id: "command-pane-search", tip, hint: &hint, width: x + wide - space::edge() - left, count: &words };
        // Inside a tag it is another box: one that is being typed in keeps
        // its own words, and would put the last ones back over these.
        let inside = (!self.within.is_empty()).then(|| ui.push_id("inside"));
        let (typed, typing) = search.show(ui, &mut self.typed, &mut self.caret);
        drop(inside);
        // A window still finding its size drops the request: it is asked
        // for until the search has the keyboard.
        self.wants &= !typing;
        if typed {
            self.afresh();
        }
        std::mem::replace(&mut self.typing, typing) || typing
    }

    /// The kinds, each with the letter that narrows to it.
    fn kinds(&mut self, ui: &Ui, at: [f32; 2]) {
        ui.set_cursor_screen_pos(at);
        if !self.within.is_empty() {
            let words = match self.users {
                true => "The tags that use it, in any level. Backspace goes back to everything",
                false => "Its fields, by name or value. Backspace goes back to everything",
            };
            text(ui, &theme::paint(), at[0], at[1], size::BLOCK, SIZE[0], t::DIM, words);
            return;
        }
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
                self.afresh();
            }
        }
    }

    /// The lines in sight. The result pressed twice, or with Return, and
    /// the group to show whole.
    fn list(&mut self, ui: &Ui, found: &[Found], lines: &[Line], h: f32, moved: bool) -> (Option<usize>, Option<Kind>) {
        let [x, y] = ui.cursor_screen_pos();
        let w = ui.content_region_avail()[0];
        let top = ui.scroll_y();
        let words = asked(&self.typed).1.to_owned();
        let (mut go, mut opens) = (None, None);
        let mut at = 0.0;
        for l in lines {
            let tall = l.height();
            if moved && l.on() == Some(self.on) {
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
                    Line::More(kind, count) => opens = self.more(ui, kind, count, w).then_some(kind).or(opens),
                }
            }
            at += tall;
        }
        end_at(ui, [x, y + at]);
        (go, opens)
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
        // The agent's row is one thing to do, not a count of results.
        let count = if kind == Kind::Agent { String::new() } else { crate::ui::kit::words::thousands(count) };
        let cw = ui.calc_text_size(&count)[0];
        text(ui, &dl, x + w - cw - space::WORD, y, size::BAND, cw + 1.0, t::DIM, &count);
    }

    /// The row that shows the rest of a group. One press is enough.
    fn more(&mut self, ui: &Ui, kind: Kind, count: usize, w: f32) -> bool {
        let words = match kind {
            Kind::Method => format!("Show {} API methods", crate::ui::kit::words::thousands(count)),
            _ => format!("{} more", crate::ui::kit::words::thousands(count)),
        };
        let id = format!("command-pane-more-{}", kind as usize);
        let lit = self.on == On::More(kind);
        let tip = Tip::new(&words, "Shows the rest of the group");
        let on = stop(ui, lit, || touch(ui, &label(&words, &id), [w, size::row()], &tip));
        let dl = theme::paint();
        fill(&dl, on.min, on.max, if lit { t::SELECTED } else { on.ease(theme::FLAT_BUTTON, t::POPUP_HOVER, t::ACCENT) });
        let x = on.min[0] + space::WORD + size::ICON + space::tab();
        text(ui, &dl, x, on.min[1], size::row(), w, if lit { t::ON_SELECTED } else { t::LINK }, &words);
        on.ring(ui, &dl, lit);
        if on.focused {
            self.on = On::More(kind);
        }
        on.clicked
    }

    /// A result: a click picks it, and a double click or Return goes to
    /// it. One that is off can be picked, and says why.
    fn result(&mut self, ui: &Ui, n: usize, f: &Found, typed: &str, w: f32) -> bool {
        let keys = host_shell::words::keys(&f.keys);
        let tip = Tip::new(&f.words, f.off.as_deref().unwrap_or(&f.note)).note(&keys);
        let lit = self.on == On::Result(n);
        let on = stop(ui, lit, || touch(ui, &label(&f.words, &format!("command-pane-{n}")), [w, size::row()], &tip));
        let dl = theme::paint();
        fill(&dl, on.min, on.max, if lit { t::SELECTED } else { on.ease(theme::FLAT_BUTTON, t::POPUP_HOVER, t::ACCENT) });
        let (ink, dim) = match (lit, f.off.is_some()) {
            (true, _) => (t::ON_SELECTED, t::ON_SELECTED),
            (_, true) => (t::DIM, t::DIM),
            _ => (t::TEXT, t::DIM),
        };
        let y = on.min[1];
        icon::draw_at(ui, f.icon, [on.min[0] + space::WORD, mid(y, size::row(), size::ICON)], size::ICON, if f.off.is_some() && !lit { 0.5 } else { 1.0 });
        let keys = if lit && keys.is_empty() { Bound::Own("Return").chord() } else { keys };
        let kw = ui.calc_text_size(&keys)[0];
        let right = on.max[0] - kw - space::WORD;
        text(ui, &dl, right, y, size::row(), kw + 1.0, ink, &keys);
        let mut x = on.min[0] + space::WORD + size::ICON + space::tab();
        // The name keeps two thirds of the row from a long note.
        let note_w = ui.calc_text_size(&f.note)[0].min((right - x) * 0.34);
        let room = right - x - note_w - 2.0 * space::WORD;
        x += marked(ui, &dl, [x, y], size::row(), room, ink, &f.words, &matched(&f.words, typed)) + space::WORD;
        text(ui, &dl, x, y, size::row(), right - x - space::WORD, dim, &f.note);
        on.ring(ui, &dl, lit);
        let double = crate::ui::kit::touch::posed().is_none() && lit && on.hovered && ui.is_mouse_double_clicked(MouseButton::Left);
        if on.focused || on.clicked {
            self.on = On::Result(n);
        }
        (double || on.key(ui, Key::Enter) || on.key(ui, Key::KeypadEnter)) && f.off.is_none()
    }

    /// The picked result's picture, name, facts and what can be done.
    #[allow(clippy::too_many_arguments)]
    fn side(&self, ui: &Ui, [x, y]: [f32; 2], [w, h]: [f32; 2], n: usize, f: &Found, well: &mut dyn FnMut(&Ui, usize, [f32; 2]) -> bool) -> Option<Go> {
        let mut top = y;
        if f.kind != Kind::Agent {
            fill(&theme::paint(), [x, y], [x + w, y + PICTURE_H], t::WELL);
            ui.set_cursor_screen_pos([x, y]);
            scroll(ui, "##command-pane-well", [w, PICTURE_H], || {
                if !well(ui, n, [w, PICTURE_H]) {
                    icon::draw_at(ui, f.icon, [x + (w - 48.0) * 0.5, y + (PICTURE_H - 48.0) * 0.5], 48.0, 1.0);
                }
            });
            top += PICTURE_H;
        }
        let mut go = None;
        ui.set_cursor_screen_pos([x, top]);
        scroll(ui, "##command-pane-facts", [w, h - (top - y)], || {
            let room = w - 2.0 * space::WORD;
            let left = ui.cursor_pos()[0] + space::WORD;
            ui.dummy([1.0, space::edge()]);
            let say = |words: &str, ink| {
                if !words.is_empty() {
                    ui.set_cursor_pos([left, ui.cursor_pos()[1]]);
                    words::paragraph(ui, words, ink, room);
                }
            };
            {
                let _bold = crate::ui::kit::words::push_bold(ui);
                say(&f.words, t::TEXT);
            }
            say(&f.note, t::DIM);
            for fact in &f.facts {
                say(fact, t::TEXT);
            }
            say(f.off.as_deref().unwrap_or_default(), t::WARN);
            ui.dummy([1.0, space::edge()]);
            for (n, how) in Go::ALL.into_iter().enumerate() {
                let Some(words) = how.words(f) else { continue };
                let _off = crate::ui::kit::touch::disabled::off(ui, how.off(f));
                let chord = Bound::Own(how.keys()).chord();
                let tip = Tip::new(&words, "What the keys beside it do too").note(&chord);
                let on = tight(ui, || touch(ui, &label(&words, &format!("command-pane-go-{n}")), [w - 1.0, size::BLOCK], &tip));
                let dl = theme::paint();
                fill(&dl, on.min, on.max, on.ease(theme::FLAT_BUTTON, t::POPUP_HOVER, t::ACCENT));
                let from = on.min[0] + space::WORD;
                text(ui, &dl, from, on.min[1], size::BLOCK, 36.0, t::LABEL, &chord);
                text(ui, &dl, from + 36.0, on.min[1], size::BLOCK, room - 36.0, t::TEXT, &words);
                on.ring(ui, &dl, false);
                if on.clicked {
                    go = Some(how);
                }
            }
        });
        go
    }

    /// The keys that work anywhere in it, or what went wrong.
    fn foot(&self, ui: &Ui, dl: &Paint, [x, y]: [f32; 2], w: f32) {
        fill(dl, [x, y], [x + w, y + FOOT_H], t::WINDOW);
        let mut at = x + space::WORD;
        if !self.wrong.is_empty() {
            text(ui, dl, at, y, FOOT_H, w - 2.0 * space::WORD, t::ERROR, &self.wrong);
            return;
        }
        let tab = format!("{} go inside", Bound::Own("Tab").chord());
        let esc = format!("{} {}", Bound::Own("Esc").chord(), if self.within.is_empty() { "closes" } else { "back" });
        for words in ["\u{2191}\u{2193} move", &tab, &esc] {
            at += text(ui, dl, at, y, FOOT_H, w, t::DIM, words) + 2.0 * space::WORD;
        }
        let words = format!("{} or {} from anywhere", Bound::Own("Cmd+K").chord(), Bound::Own("Cmd+P").chord());
        let ww = ui.calc_text_size(&words)[0];
        if at + ww + 2.0 * space::WORD < x + w {
            text(ui, dl, x + w - ww - space::WORD, y, FOOT_H, ww + 1.0, t::DIM, &words);
        }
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
    fn every_kind_has_a_letter_of_its_own() {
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
    fn recent_stands_last_and_a_group_shows_a_few() {
        let mut kinds = vec![Kind::Recent];
        kinds.extend([Kind::Tag; 7]);
        let lines = grouped(&kinds, None, &[]);
        assert_eq!(lines[0], Line::Head(Kind::Tag, 7));
        assert_eq!(lines[1 + FEW], Line::More(Kind::Tag, 7 - FEW));
        assert_eq!(lines[lines.len() - 1], Line::Result(0));
        assert_eq!(grouped(&kinds, Some(Kind::Tag), &[]).len(), 8, "one kind shows whole");
        assert_eq!(grouped(&kinds, None, &[Kind::Tag]).len(), 8 + 2, "and so does a group that was opened");
    }

    #[test]
    fn the_best_results_group_is_first_and_the_apis_methods_are_folded() {
        let kinds = [Kind::Method, Kind::Recent, Kind::Command, Kind::Tag, Kind::Setting];
        let lines = grouped(&kinds, None, &[]);
        assert_eq!(lines[0], Line::Head(Kind::Command, 1), "where you were and the methods never lead");
        assert_eq!(lines[lines.len() - 1], Line::More(Kind::Method, 1));
        assert_eq!(grouped(&[Kind::Agent, Kind::Tag], None, &[])[0], Line::Head(Kind::Agent, 1), "a message to the agent does");
        let commands = grouped(&kinds, Some(Kind::Command), &[]);
        assert!(commands.contains(&Line::Result(4)) && commands.contains(&Line::Result(0)), "a setting and a method are run as commands are");
    }

    #[test]
    fn a_page_down_goes_to_the_next_group() {
        let kinds = [Kind::Tag, Kind::Tag, Kind::Command, Kind::Command];
        let lines = grouped(&kinds, None, &[]);
        assert_eq!(paged(&lines, 1, true), 2);
        assert_eq!(paged(&lines, 3, true), 0, "and round");
        let one = grouped(&[Kind::Tag; 30], None, &[]);
        assert_eq!(paged(&one, 0, true), PAGE as usize);
        assert_eq!(paged(&one, 25, true), 29);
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
