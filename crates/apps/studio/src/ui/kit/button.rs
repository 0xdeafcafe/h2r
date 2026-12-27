//! What is pressed: a button, a tool (an icon alone), a split button, a
//! checkbox, a radio, a switch and a list of flags.

use std::cell::{Cell, RefCell};

use dear_imgui_rs::{Key, MouseButton, Ui};

use super::icon::{self, Icon};
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{Touch, end_at, fill, finish, in_hand, label, line, mid, text, tight, touch};
use crate::theme::{self, Paint};

/// What a [`Button`] is for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Tone {
    #[default]
    Plain,
    /// The one thing a dialog or a pane is there to do.
    Primary,
    /// It destroys work, and Undo does not bring it back. What Undo takes
    /// back is [`Tone::Plain`], a Delete too.
    Danger,
    /// A word that is pressed: a link.
    Link,
}

/// A button with a word, and an icon before it if it has one.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Button<'a> {
    id: &'a str,
    words: &'a str,
    does: &'a str,
    icon: Option<Icon>,
    tone: Tone,
    width: Option<f32>,
    key: Bound,
    height: Option<f32>,
    big: bool,
    off: Option<&'a str>,
}

impl<'a> Button<'a> {
    /// `does` is what it does, in one sentence.
    pub(crate) fn new(id: &'a str, words: &'a str, does: &'a str) -> Self {
        Self { id, words, does, ..Self::default() }
    }

    pub(crate) fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub(crate) fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }

    /// As tall as the field it stands beside.
    pub(crate) fn beside_field(mut self) -> Self {
        self.height = Some(size::FIELD);
        self
    }

    /// The one thing a page is there to do: taller, and its words strong.
    pub(crate) fn big(mut self) -> Self {
        (self.big, self.height) = (true, Some(size::BIG_BUTTON));
        self
    }

    /// A dialog's, at least as wide as they all are.
    pub(crate) fn dialog(mut self, ui: &Ui) -> Self {
        let [least, height] = size::DIALOG_BUTTON;
        self.width = Some(self.natural(ui).max(least));
        self.height = Some(height);
        self
    }

    pub(crate) fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    pub(crate) fn key(mut self, key: Bound) -> Self {
        self.key = key;
        self
    }

    /// Why it cannot be pressed now.
    pub(crate) fn off(mut self, why: Option<&'a str>) -> Self {
        self.off = why;
        self
    }

    fn content(&self, ui: &Ui) -> f32 {
        let _strong = self.big.then(|| theme::push_bold(ui));
        ui.calc_text_size(self.words)[0] + self.icon.map_or(0.0, |_| size::ICON + space::ICON)
    }

    pub(crate) fn natural(&self, ui: &Ui) -> f32 {
        let pad = match self.tone {
            Tone::Link => 0.0,
            _ if self.big => 4.0 * space::WORD,
            _ => 2.0 * space::WORD,
        };
        (self.content(ui) + pad).ceil()
    }

    /// Draw it at the cursor. Whether it was pressed.
    pub(crate) fn show(&self, ui: &Ui) -> bool {
        let w = self.width.unwrap_or_else(|| self.natural(ui));
        let h = self.height.unwrap_or(size::BUTTON);
        let _off = theme::off(ui, self.off);
        let on = touch(ui, &label(self.words, self.id), [w, h], &Tip::new(self.words, self.does).key(self.key));
        let dl = theme::paint();
        let face = |rest, hover, held| super::touch::wash(&dl, on.min, on.max, on.ease(rest, hover, held));
        let ink = match self.tone {
            Tone::Plain => {
                face(t::BUTTON, t::BUTTON_HOVER, t::BUTTON_PRESS);
                line(&dl, on.min, on.max, t::BUTTON_LINE);
                t::TEXT
            }
            Tone::Primary => {
                face(t::ACCENT, t::ACCENT_HOVER, t::ACCENT_PRESS);
                line(&dl, on.min, on.max, t::LINK);
                t::ON_SELECTED
            }
            Tone::Danger => {
                face(theme::DANGER_FILL, theme::DANGER_FILL_HOVER, theme::DANGER_FILL_PRESS);
                t::ON_SELECTED
            }
            Tone::Link => on.ease(t::LINK, t::ACCENT_HOVER, t::ACCENT_PRESS),
        };
        let mut x = on.min[0] + ((w - self.content(ui)) * 0.5).max(0.0).round();
        if let Some(icon) = self.icon {
            icon::draw(ui, icon, [x, mid(on.min[1], h, size::ICON)]);
            x += size::ICON + space::ICON;
        }
        {
            let _strong = self.big.then(|| theme::push_bold(ui));
            text(ui, &dl, x, on.min[1], h, on.max[0] - x, ink, self.words);
        }
        if self.tone == Tone::Link && on.hovered {
            fill(&dl, [x, on.max[1] - 4.0], [on.max[0], on.max[1] - 3.0], ink);
        }
        on.ring(ui, &dl, matches!(self.tone, Tone::Primary | Tone::Danger));
        on.clicked
    }
}

/// A link that opens a page of the web, in the browser the window's
/// platform has for it. Its tooltip is the address.
pub(crate) fn web_link(ui: &Ui, id: &str, words: &str, url: &str) {
    if Button::new(id, words, url).tone(Tone::Link).show(ui) {
        open_web(ui, url);
    }
}

/// Open `url` in the browser the window's platform has for it.
pub(crate) fn open_web(ui: &Ui, url: &str) {
    let Ok(url) = std::ffi::CString::new(url) else { return };
    // SAFETY: the handler the window's own context holds, called on its
    // thread with a string that outlives the call.
    ui.with_bound_context(|| unsafe {
        let ctx = dear_imgui_rs::sys::igGetCurrentContext();
        if let Some(open) = dear_imgui_rs::sys::igGetPlatformIO_Nil().as_ref().and_then(|io| io.Platform_OpenInShellFn) {
            open(ctx, url.as_ptr());
        }
    });
}

/// What was done to a [`Tool`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ToolHit {
    Run,
    /// Held, right-clicked, or Down: open the others of its kind with
    /// [`fly_out`].
    More,
}

/// An icon that is pressed: a toolbar's button, a tool of the strip.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tool<'a> {
    id: &'a str,
    icon: Icon,
    name: &'a str,
    does: &'a str,
    key: Bound,
    on: bool,
    lit: bool,
    more: bool,
    side: f32,
    accent: bool,
    off: Option<&'a str>,
}

thread_local! {
    /// A tool held since when, until its others open.
    static HELD: Cell<Option<(u32, f64)>> = const { Cell::new(None) };
}

impl<'a> Tool<'a> {
    pub(crate) fn new(id: &'a str, icon: Icon, name: &'a str, does: &'a str) -> Self {
        Self { id, icon, name, does, key: Bound::None, on: false, lit: false, more: false, side: size::TOOL, accent: false, off: None }
    }

    pub(crate) fn key(mut self, key: Bound) -> Self {
        self.key = key;
        self
    }

    /// The tool in hand: the accent's face.
    pub(crate) fn on(mut self, on: bool) -> Self {
        self.on = on;
        self
    }

    /// A switch, and whether it is on: a dark face with a blue edge, so it
    /// never reads as the tool in hand.
    pub(crate) fn switch(mut self, on: bool) -> Self {
        self.lit = on;
        self
    }

    /// It has others of its kind behind it: a corner mark.
    pub(crate) fn more(mut self) -> Self {
        self.more = true;
        self
    }

    /// Its square, when not [`size::TOOL`] (a tab's pin and cross).
    pub(crate) fn side(mut self, side: f32) -> Self {
        self.side = side;
        self
    }

    /// It sits on the accent (a focused title, the tab in front).
    pub(crate) fn over_accent(mut self, accent: bool) -> Self {
        self.accent = accent;
        self
    }

    pub(crate) fn off(mut self, why: Option<&'a str>) -> Self {
        self.off = why;
        self
    }

    /// Whether it was run.
    pub(crate) fn show(&self, ui: &Ui) -> bool {
        self.answer(ui) == Some(ToolHit::Run)
    }

    pub(crate) fn answer(&self, ui: &Ui) -> Option<ToolHit> {
        let _off = theme::off(ui, self.off);
        let tip = Tip::new(self.name, self.does).key(self.key);
        let on = touch(ui, &format!("##{}", self.id), [self.side, self.side], &tip);
        if on.id == 0 {
            // Its bar has no room for it.
            if self.on {
                in_hand();
            }
            return None;
        }
        let dl = theme::paint();
        let face = if self.on {
            on.ease(t::ACCENT, t::ACCENT_HOVER, t::ACCENT_PRESS)
        } else if self.lit {
            on.ease(t::PANE, t::BUTTON, t::ACCENT)
        } else {
            let hot = if self.accent { t::ON_ACCENT_HOVER } else { theme::Surface::Chrome.hover() };
            on.ease(theme::FLAT_BUTTON, hot, if self.accent { t::ACCENT_PRESS } else { t::ACCENT })
        };
        fill(&dl, on.min, on.max, face);
        if self.lit {
            line(&dl, on.min, on.max, t::LINK);
        }
        let side = size::ICON.min(self.side - 2.0);
        let inset = ((self.side - side) * 0.5).round();
        icon::draw_at(ui, self.icon, [on.min[0] + inset, on.min[1] + inset], side, 1.0);
        if self.more {
            corner(&dl, on.max, if self.on { t::ON_SELECTED } else { t::DIM });
        }
        on.ring(ui, &dl, self.on || self.accent);
        if self.more && self.opens(ui, &on) {
            return Some(ToolHit::More);
        }
        on.clicked.then_some(ToolHit::Run)
    }

    fn opens(&self, ui: &Ui, on: &Touch) -> bool {
        if ui.is_item_clicked_with_button(MouseButton::Right) || on.key(ui, Key::DownArrow) {
            return true;
        }
        let now = ui.time();
        let held = HELD.get().filter(|(id, _)| *id == on.id);
        if on.pressed {
            HELD.set(Some((on.id, now)));
        } else if !on.held && held.is_some() {
            HELD.set(None);
        } else if let Some((_, since)) = held {
            crate::perf::keep_drawing("tool held");
            if now - since >= 0.3 {
                HELD.set(None);
                return true;
            }
        }
        false
    }
}

/// The mark of a tool with others behind it.
fn corner(dl: &Paint, b: [f32; 2], ink: [f32; 4]) {
    dl.add_poly(&[[b[0] - 6.0, b[1] - 1.0], [b[0] - 1.0, b[1] - 1.0], [b[0] - 1.0, b[1] - 6.0]], ink);
}

/// The others of a tool, under it, from the frame `open` is true:
/// `rows` draws them as [`super::menu::MenuRow`]s, and letting go of the
/// press that opened it over one picks it.
pub(crate) fn fly_out(ui: &Ui, id: &str, open: bool, rows: impl FnOnce()) {
    let list = format!("##{id}-more");
    if open {
        super::menu::open_below(ui, &list, ui.is_mouse_down(MouseButton::Left));
    }
    if let Some(_list) = super::menu::popup(ui, &list) {
        rows();
    }
}

/// What was pressed of a [`split`] button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Split {
    Main,
    Menu,
}

/// A command with a menu of its kind at its right: Play here. `lit` while
/// what it starts is running.
pub(crate) fn split(ui: &Ui, id: &str, icon: Icon, tip: &Tip<'_>, lit: bool, off: Option<&str>) -> Option<Split> {
    let words = tip.name;
    let w = size::ICON + space::ICON + ui.calc_text_size(words)[0] + 2.0 * space::FIELD;
    let _off = theme::off(ui, off);
    let main = touch(ui, &label(words, id), [w.ceil(), size::TOOL], tip);
    let dl = theme::paint();
    let hot = theme::Surface::Chrome.hover();
    let rest = if lit { t::PLAY_ON } else { theme::FLAT_BUTTON };
    fill(&dl, main.min, main.max, main.ease(rest, hot, t::ACCENT));
    icon::draw(ui, icon, [main.min[0] + space::FIELD, mid(main.min[1], size::TOOL, size::ICON)]);
    let x = main.min[0] + space::FIELD + size::ICON + space::ICON;
    text(ui, &dl, x, main.min[1], size::TOOL, main.max[0] - x, t::TEXT, words);
    main.ring(ui, &dl, false);
    ui.same_line_with_spacing(0.0, 0.0);
    let more = touch(ui, &format!("##{id}-more"), [14.0, size::TOOL], &Tip::new("More", "Shows the other ways to do it"));
    fill(&dl, more.min, more.max, more.ease(rest, hot, t::ACCENT));
    icon::draw_at(ui, Icon::Down, [more.min[0], mid(more.min[1], size::TOOL, 14.0)], 14.0, 1.0);
    more.ring(ui, &dl, false);
    if more.pressed || more.clicked && more.focused || main.key(ui, Key::DownArrow) {
        Some(Split::Menu)
    } else {
        main.clicked.then_some(Split::Main)
    }
}

/// What a box is ticked with.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mark {
    Tick,
    Dot,
    Switch,
}

/// A box's face at `a`. `hot` is its row's.
pub(super) fn box_face(dl: &Paint, a: [f32; 2], mark: Mark, on: bool, changed: bool, edge: [f32; 4]) {
    let side = size::CHECK;
    let edge = if changed { t::LINK } else { edge };
    match mark {
        Mark::Dot => {
            let c = [a[0] + side * 0.5, a[1] + side * 0.5];
            dl.add_circle(c, side * 0.5, theme::ink(t::DOCUMENT)).build();
            dl.add_circle(c, side * 0.5 - 0.5, theme::ink(if on { t::LINK } else { edge })).filled(false).build();
            if on {
                dl.add_circle(c, 3.5, theme::ink(t::LINK)).build();
            }
        }
        Mark::Tick => {
            let b = [a[0] + side, a[1] + side];
            fill(dl, a, b, if on { t::ACCENT } else { t::DOCUMENT });
            line(dl, a, b, if on { t::LINK } else { edge });
            if on {
                let p = |x: f32, y: f32| [a[0] + 1.0 + x, a[1] + 1.0 + y];
                dl.add_polyline(vec![p(2.0, 5.5), p(4.5, 8.0), p(9.0, 3.0)], theme::ink(t::ON_SELECTED)).thickness(1.8).build();
            }
        }
        Mark::Switch => {
            let b = [a[0] + 2.0 * side, a[1] + side];
            fill(dl, a, b, if on { t::ACCENT } else { t::DOCUMENT });
            line(dl, a, b, if on { t::LINK } else { edge });
            let x = if on { b[0] - side } else { a[0] };
            fill(dl, [x + 3.0, a[1] + 3.0], [x + side - 3.0, b[1] - 3.0], t::TEXT);
        }
    }
}

/// The face of a tick at `a`, for a row that is ticked by a press anywhere on
/// it.
pub(super) fn tick_face(dl: &Paint, a: [f32; 2], on: bool, edge: [f32; 4]) {
    box_face(dl, a, Mark::Tick, on, false, edge);
}

fn boxed(ui: &Ui, id: &str, tip: &Tip<'_>, on: bool, changed: bool, off: Option<&str>, mark: Mark) -> bool {
    let box_w = if mark == Mark::Switch { 2.0 * size::CHECK } else { size::CHECK };
    let w = (box_w + space::TAB + ui.calc_text_size(tip.name)[0]).ceil();
    let _off = theme::off(ui, off);
    let at = touch(ui, &label(tip.name, id), [w, size::BUTTON], tip);
    let dl = theme::paint();
    let a = [at.min[0], mid(at.min[1], size::BUTTON, size::CHECK)];
    box_face(&dl, a, mark, on, changed, at.ease(t::DIM, t::TEXT, t::ACCENT));
    text(ui, &dl, a[0] + box_w + space::TAB, at.min[1], size::BUTTON, f32::MAX, t::TEXT, tip.name);
    at.ring(ui, &dl, false);
    at.clicked
}

/// A checkbox and its words. Whether it was flipped.
pub(crate) fn check(ui: &Ui, id: &str, tip: &Tip<'_>, on: &mut bool, changed: bool, off: Option<&str>) -> bool {
    let hit = boxed(ui, id, tip, *on, changed, off, Mark::Tick);
    *on ^= hit;
    hit
}

/// A checkbox alone, whose words stand elsewhere: they are its tooltip's.
/// Whether it was flipped.
pub(crate) fn tick(ui: &Ui, id: &str, tip: &Tip<'_>, on: &mut bool, off: Option<&str>) -> bool {
    let _off = theme::off(ui, off);
    let at = touch(ui, &label(tip.name, id), [size::CHECK, size::BUTTON], tip);
    let dl = theme::paint();
    box_face(&dl, [at.min[0], mid(at.min[1], size::BUTTON, size::CHECK)], Mark::Tick, *on, false, at.ease(t::DIM, t::TEXT, t::ACCENT));
    at.ring(ui, &dl, false);
    *on ^= at.clicked;
    at.clicked
}

/// What a thing has, in a list of what it could have: its name with a tick,
/// or dim with none. There is no box round the tick, for no press flips it.
pub(crate) fn has(ui: &Ui, id: &str, tip: &Tip<'_>, on: bool, w: f32) {
    let at = touch(ui, &label(tip.name, id), [w, size::ROW], tip);
    let dl = theme::paint();
    let y = mid(at.min[1], size::ROW, size::CHECK);
    if on {
        let p = |x: f32, down: f32| [at.min[0] + 1.0 + x, y + 1.0 + down];
        dl.add_polyline(vec![p(2.0, 5.5), p(4.5, 8.0), p(9.0, 3.0)], theme::ink(t::LINK)).thickness(1.8).build();
    }
    let x = at.min[0] + size::CHECK + space::ICON;
    text(ui, &dl, x, at.min[1], size::ROW, at.max[0] - x, if on { t::TEXT } else { t::DISABLED }, tip.name);
    at.ring(ui, &dl, false);
}

/// One choice of a few that are all in view. Whether it was picked.
pub(crate) fn radio(ui: &Ui, id: &str, tip: &Tip<'_>, on: bool, changed: bool, off: Option<&str>) -> bool {
    boxed(ui, id, tip, on, changed, off, Mark::Dot) && !on
}

/// A setting that acts at once. Whether it was flipped.
pub(crate) fn toggle(ui: &Ui, id: &str, tip: &Tip<'_>, on: &mut bool, changed: bool, off: Option<&str>) -> bool {
    let hit = boxed(ui, id, tip, *on, changed, off, Mark::Switch);
    *on ^= hit;
    hit
}

/// One flag of a [`flags`] list: its bit, its name ("" for a bit with
/// none) and what it does.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Flag<'a> {
    pub bit: u32,
    pub name: &'a str,
    pub does: &'a str,
}

thread_local! {
    /// A press going down a flag list: the list, and what each row it
    /// passes is set to.
    static PAINT: RefCell<Option<(String, bool)>> = const { RefCell::new(None) };
    /// The lists whose unnamed bits are open.
    static UNNAMED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// How many flags a line of a list `width` wide holds: two when the longest
/// name of `list` fits half of it.
pub(crate) fn flags_across(ui: &Ui, list: &[Flag<'_>], width: f32) -> usize {
    let widest = list.iter().map(|f| ui.calc_text_size(f.name)[0]).fold(0.0, f32::max);
    1 + usize::from(widest + 6.0 + size::CHECK + 2.0 * space::TAB <= (width - 2.0) * 0.5)
}

/// Whether the bits with no name show in the list `id`, and open them.
pub(crate) fn unnamed_open(id: &str) -> bool {
    UNNAMED.with(|u| u.borrow().iter().any(|l| l == id))
}

pub(crate) fn open_unnamed(id: &str) {
    if !unnamed_open(id) {
        UNNAMED.with(|u| u.borrow_mut().push(id.to_owned()));
    }
}

/// Flags as a bordered list `width` wide, two to a line when their names
/// fit. The whole row takes
/// the press, and a press dragged down the list sets each row it passes to
/// the same. Bits with no name stay folded at its end. Whether `value`
/// changed; `was` is what the game shipped. `here` is the bit a page's own
/// row cursor is on.
#[allow(clippy::too_many_arguments)]
pub(crate) fn flags(ui: &Ui, id: &str, value: &mut u32, was: Option<u32>, list: &[Flag<'_>], width: f32, here: Option<u32>, off: Option<&str>) -> bool {
    let [x, y] = ui.cursor_screen_pos();
    let open = unnamed_open(id);
    let named = list.iter().filter(|f| !f.name.is_empty());
    let unnamed: Vec<&Flag<'_>> = list.iter().filter(|f| f.name.is_empty()).collect();
    let fold = usize::from(!unnamed.is_empty());
    let shown: Vec<&Flag<'_>> = named.chain(unnamed.iter().copied().filter(|_| open)).collect();
    let across = flags_across(ui, list, width);
    let cell = ((width - 2.0) / across as f32).floor();
    let height = (shown.len().div_ceil(across) + fold) as f32 * size::FLAG + 2.0;
    let b = [x + width, y + height];
    let dl = theme::paint();
    fill(&dl, [x, y], b, t::LIST);
    line(&dl, [x, y], b, t::FIELD_LINE);
    let before = *value;
    let _off = theme::off(ui, off);
    let mut top = y + 1.0;
    for (n, flag) in shown.iter().enumerate() {
        let left = x + 1.0 + (n % across) as f32 * cell;
        let mask = 1u32.checked_shl(flag.bit).unwrap_or(0);
        let on = *value & mask != 0;
        let bit = format!("Bit {}", flag.bit);
        let name = if flag.name.is_empty() { &bit } else { flag.name };
        let tip = Tip::new(name, flag.does).note(if flag.name.is_empty() { "It has no name" } else { &bit }).key(Bound::Focused("Space"));
        ui.set_cursor_screen_pos([left, top]);
        let at = tight(ui, || touch(ui, &label(name, &format!("{id}-{}", flag.bit)), [cell, size::FLAG], &tip));
        fill(&dl, at.min, at.max, at.ease(theme::FLAT_BUTTON, t::LINE, t::BUTTON_PRESS));
        let changed = was.is_some_and(|w| (w ^ *value) & mask != 0);
        box_face(&dl, [left + 5.0, mid(top, size::FLAG, size::CHECK)], Mark::Tick, on, changed, at.ease(t::DIM, t::TEXT, t::ACCENT));
        text(ui, &dl, left + 5.0 + size::CHECK + space::TAB, top, size::FLAG, cell - 30.0, t::TEXT, name);
        finish(ui, &dl, at.min, at.max, at.focused || here == Some(flag.bit), false);
        if painted(ui, id, &at, on, off.is_some()) {
            *value ^= mask;
        }
        if n % across + 1 == across || n + 1 == shown.len() {
            top += size::FLAG;
        }
    }
    if fold > 0 {
        ui.set_cursor_screen_pos([x + 1.0, top]);
        let words = format!("{} with no name", unnamed.len());
        let tip = Tip::new(&words, "Shows or hides the bits nobody has named");
        let at = tight(ui, || touch(ui, &label(&words, &format!("{id}-unnamed")), [width - 2.0, size::FLAG], &tip));
        fill(&dl, at.min, at.max, at.ease(theme::FLAT_BUTTON, t::LINE, t::BUTTON_PRESS));
        icon::draw(ui, if open { Icon::Opened } else { Icon::Closed }, [x + 4.0, mid(top, size::FLAG, size::ICON)]);
        text(ui, &dl, x + 6.0 + size::CHECK + space::TAB, top, size::FLAG, width - 32.0, t::DIM, &words);
        at.ring(ui, &dl, false);
        if at.clicked {
            if open {
                UNNAMED.with(|u| u.borrow_mut().retain(|l| l != id));
            } else {
                open_unnamed(id);
            }
        }
    }
    end_at(ui, [x, b[1]]);
    *value != before
}

/// Whether a flag's row flips this frame: pressed, or passed by a press
/// that is going down the list.
fn painted(ui: &Ui, id: &str, at: &Touch, on: bool, off: bool) -> bool {
    if off || theme::posed().is_some() {
        return false;
    }
    if !ui.is_mouse_down(MouseButton::Left) {
        PAINT.with(|p| *p.borrow_mut() = None);
        return at.clicked && at.focused;
    }
    if at.pressed {
        PAINT.with(|p| *p.borrow_mut() = Some((id.to_owned(), !on)));
        return true;
    }
    let to = PAINT.with(|p| p.borrow().as_ref().filter(|(l, _)| l == id).map(|(_, to)| *to));
    to.is_some_and(|to| to != on && ui.is_mouse_hovering_rect(at.min, at.max))
}
