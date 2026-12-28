//! Every part's tooltip: its name in semibold, what it does in one plain
//! sentence, then its shortcut, its limits, or why it is off
//! (docs/apps/studio/component-kit.md, "Tooltips"). A part offers its tip
//! as it draws, and the one under the pointer is drawn after the frame's
//! last window ([`draw`]), so an off part's tip is not greyed. It stands
//! beside its part, never over it, and covers what is under it whole.
//!
//! A row of a menu or a list has no tooltip, which would lie over its
//! neighbours: what it does, or why it is off, is in the status bar while it
//! is pointed at ([`row_said`]).

use std::cell::RefCell;

use dear_imgui_rs::{ItemHoveredFlags, MouseButton, StyleColor, StyleVar, TextureId, Ui, sys};
use host_shell::words::say;

use super::bar;
use super::keys::cap;
use super::tokens as t;
use super::touch::{fill, line, mid};
use crate::app::shortcuts::{self, Command};
use crate::theme;

/// The keys that do what a part does, from the shortcut table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Bound {
    #[default]
    None,
    /// A row the shell runs.
    Shell(Command),
    /// A row a panel runs itself, by its label in the table.
    Panel(&'static str),
    /// Keys the page answers itself, as they are written.
    Own(&'static str),
    /// Keys the part answers while it has the ring (`Return`, `Space`):
    /// Option shows them on that part alone.
    Focused(&'static str),
}

impl Bound {
    /// The keys as the Mac writes them; empty for none.
    pub(crate) fn chord(self) -> String {
        host_shell::words::keys(&match self {
            Bound::None => String::new(),
            Bound::Shell(command) => shortcuts::text(command),
            Bound::Panel(label) => shortcuts::panel_text(label),
            Bound::Own(keys) | Bound::Focused(keys) => keys.to_owned(),
        })
    }
}

/// What a part says of itself. A part with no name fails
/// `every_part_has_a_name`.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Tip<'a> {
    pub name: &'a str,
    /// What it does, in one plain sentence.
    pub does: &'a str,
    /// Its limits and unit, its bit, its full path.
    pub note: &'a str,
    pub key: Bound,
    /// A tag reference's picture.
    pub picture: Option<TextureId>,
    /// That is of a whole screen, 4:3.
    pub screen: bool,
    /// It shows beside the window the part is in, level with the part, so
    /// that what is round the part stays in view.
    pub beside: bool,
    /// It is a row of a menu or a list: the status bar says it.
    pub row: bool,
}

impl<'a> Tip<'a> {
    pub(crate) fn new(name: &'a str, does: &'a str) -> Self {
        Self { name, does, ..Self::default() }
    }

    pub(crate) fn note(mut self, note: &'a str) -> Self {
        self.note = note;
        self
    }

    /// With all of `whole`, which its part has no room for, kept in `room`:
    /// as it was if it says that already.
    pub(crate) fn telling<'b>(self, whole: &str, room: &'b mut String) -> Tip<'b>
    where
        'a: 'b,
    {
        if [self.name, self.does, self.note].iter().any(|said| said.contains(whole)) {
            return self;
        }
        *room = if self.note.is_empty() { whole.to_owned() } else { format!("{}\n{whole}", self.note) };
        Tip { note: room, ..self }
    }

    pub(crate) fn key(mut self, key: Bound) -> Self {
        self.key = key;
        self
    }

    pub(crate) fn beside(mut self) -> Self {
        self.beside = true;
        self
    }

    pub(crate) fn row(mut self) -> Self {
        self.row = true;
        self
    }

    pub(crate) fn picture(mut self, picture: Option<TextureId>) -> Self {
        self.picture = picture;
        self
    }

    /// The picture of a whole screen.
    pub(crate) fn screen(self, picture: Option<TextureId>) -> Self {
        Self { screen: true, ..self.picture(picture) }
    }

    /// Its picture and whether it is a whole screen.
    fn shown(&self) -> Option<(TextureId, bool)> {
        self.picture.map(|picture| (picture, self.screen))
    }
}

/// The tip under the pointer this frame.
struct Asked {
    id: u32,
    name: String,
    does: String,
    note: String,
    why: String,
    key: String,
    /// The picture and whether it is a whole screen.
    picture: Option<(TextureId, bool)>,
    cutout: Option<(TextureId, [f32; 2])>,
    /// The sides of the window the part is in, and the part's top.
    beside: Option<([f32; 2], f32)>,
    /// The part, which the tip stands clear of.
    part: Option<[[f32; 2]; 2]>,
}

#[derive(Default)]
struct Tips {
    asked: Option<Asked>,
    /// The part pointed at, and since when.
    over: Option<(u32, f64)>,
    /// When a tip was last on screen.
    shown: Option<f64>,
    /// Labels of the parts drawn with no name this frame.
    nameless: Vec<String>,
    /// Rows of tabs drawn this frame, which a tip leaves in sight.
    clear: Vec<[[f32; 2]; 2]>,
    /// The control of the old panels drawn last.
    old: Old,
    /// The window the frame is drawn in: Dear ImGui's context, by address.
    home: usize,
    /// The controls of the old panels drawn with no tip: item, label and
    /// window, since the last [`untold`].
    #[cfg(test)]
    untold: Vec<(u32, String, String)>,
    /// The item that said what it does last.
    #[cfg(test)]
    told: u32,
}

/// What a control of the old panels says of itself as it is drawn: its item,
/// the words on it, its range with the unit, and why it is off.
#[derive(Default)]
struct Old {
    id: u32,
    name: String,
    note: String,
    why: String,
}

thread_local! {
    static TIPS: RefCell<Tips> = RefCell::default();
    /// What the row pointed at says, and the frame it said it in.
    static POINTED: RefCell<(usize, String)> = const { RefCell::new((0, String::new())) };
}

/// What the row under the pointer does, or why it is off, for the status bar.
/// The bar may be drawn before the row is, so last frame's counts.
pub(crate) fn row_said(ui: &Ui) -> Option<String> {
    POINTED.with_borrow(|(frame, words)| (ui.frame_count().wrapping_sub(*frame) <= 1 && !words.is_empty()).then(|| words.clone()))
}

/// What the row pointed at last said, and forget it.
#[cfg(test)]
pub(crate) fn row_taken() -> String {
    POINTED.take().1
}

/// The one line a row has in the status bar. A `named` row leads with its
/// name, which its list may have cut; a menu is as wide as its rows.
fn row_words(named: bool, name: &str, does: &str, note: &str, why: &str) -> String {
    let what = if why.is_empty() { does } else { why };
    let mut said = String::new();
    if named || (what.is_empty() && note.is_empty()) {
        said.push_str(name);
    }
    if !what.is_empty() {
        said.push_str(if said.is_empty() { "" } else { ": " });
        said.push_str(what);
    }
    if !note.is_empty() && why.is_empty() {
        said.push_str(if said.is_empty() { "" } else { " \u{b7} " });
        said.push_str(note);
    }
    said.replace('\n', " \u{b7} ")
}

/// Before the frame's first part: the context it is drawn in.
pub(super) fn begin() {
    TIPS.with(|s| {
        let mut s = s.borrow_mut();
        s.home = here();
        s.old = Old::default();
        s.clear.clear();
    });
}

/// A row of tabs was drawn from `a` to `b`: a tip goes elsewhere while there
/// is room.
pub(crate) fn keep_clear(a: [f32; 2], b: [f32; 2]) {
    TIPS.with(|s| s.borrow_mut().clear.push([a, b]));
}

/// A menu or a list is open. A dialog is not one.
fn menu_open() -> bool {
    // SAFETY: reads the open popups on the UI thread's context.
    unsafe {
        let open = &(*sys::igGetCurrentContext()).OpenPopupStack;
        (0..open.Size.max(0) as usize).any(|n| {
            let window = (*open.Data.add(n)).Window;
            !window.is_null() && (*window).Flags & sys::ImGuiWindowFlags_Modal == 0
        })
    }
}

/// Dear ImGui's current context, by address.
fn here() -> usize {
    // SAFETY: reads the UI thread's current context.
    unsafe { sys::igGetCurrentContext() as usize }
}

/// The words of `label` that name it: without its id, an icon or the mark
/// of a picker or a menu.
fn words(label: &str) -> &str {
    let shown = label.split("##").next().unwrap_or("");
    let shown = shown.trim_matches(|c: char| c.is_whitespace() || matches!(c, '\u{2026}' | '\u{25be}' | '\u{e000}'..='\u{f8ff}'));
    if shown.contains(char::is_alphabetic) { shown } else { "" }
}

/// A control of the old panels was drawn as `label` and is the last item
/// (`crate::ui::kit::touch::press_box`): [`says`] takes its name from here.
pub(crate) fn drawn(label: &str) {
    // SAFETY: reads the last item's id on the UI thread's context.
    let id = unsafe { sys::igGetItemID() };
    TIPS.with(|s| {
        let mut s = s.borrow_mut();
        let old = &mut s.old;
        old.id = id;
        old.name.clear();
        old.name.push_str(words(label));
        old.note.clear();
        old.why.clear();
        if let Some(why) = crate::ui::kit::touch::disabled::off_now() {
            old.why = why;
        }
    });
}

/// [`drawn`] for a control whose name stands beside it: the last item keeps
/// its range and has `name` for its tip.
pub(crate) fn called(name: &str) {
    // SAFETY: as in [`drawn`].
    let id = unsafe { sys::igGetItemID() };
    TIPS.with(|s| {
        let mut s = s.borrow_mut();
        if s.old.id != id {
            s.old = Old { id, ..Old::default() };
        }
        s.old.name = words(name).to_owned();
    });
}

/// The last item, a control of the old panels, goes from `lo` to `hi`, both
/// as it writes them, with their unit.
pub(crate) fn range(lo: &str, hi: &str) {
    // SAFETY: as in [`drawn`].
    let id = unsafe { sys::igGetItemID() };
    TIPS.with(|s| {
        let mut s = s.borrow_mut();
        let old = &mut s.old;
        if old.id != id {
            *old = Old { id, ..Old::default() };
        }
        old.note = format!("{lo} to {hi}");
    });
}

/// The last item, a control of the old panels, has to say what it does:
/// the kit's walk of the window looks for [`says`] or [`last`].
#[cfg(test)]
pub(crate) fn owed(label: &str) {
    // SAFETY: as in [`drawn`].
    let id = unsafe { sys::igGetItemID() };
    TIPS.with(|s| {
        let mut s = s.borrow_mut();
        if s.told != id {
            s.untold.push((id, label.to_owned(), crate::probe::current_window()));
        }
    });
}

/// The controls of the old panels drawn since the last call that did not
/// say what they do, as `window>label`.
#[cfg(test)]
pub(crate) fn untold() -> Vec<String> {
    let left = TIPS.with(|s| std::mem::take(&mut s.borrow_mut().untold));
    left.into_iter().map(|(_, label, window)| format!("{window}>{label}")).collect()
}

/// What the last item does, a control of the old panels. Its tip has the
/// words on it for a name; where it shows only an icon or a value, `does`
/// starts with the name, then a full stop or a colon.
pub(crate) fn says(ui: &Ui, does: impl AsRef<str>) {
    says_key(ui, does, Bound::None);
}

/// [`says`], with the keys that do the same.
pub(crate) fn says_key(ui: &Ui, does: impl AsRef<str>, key: Bound) {
    let does = does.as_ref();
    if TIPS.with(|s| s.borrow().home) != here() {
        // The Game window has no kit frame of its own.
        let (keys, does) = (key.chord(), say(does));
        ui.set_item_tooltip(if keys.is_empty() { does.into_owned() } else { format!("{does} ({keys})") });
        return;
    }
    // SAFETY: as in [`drawn`].
    let id = unsafe { sys::igGetItemID() };
    let (name, note) = TIPS.with(|s| {
        let s = s.borrow();
        let old = &s.old;
        if old.id == id { (old.name.clone(), old.note.clone()) } else { Default::default() }
    });
    let (name, does) = named(&name, does);
    last(ui, &Tip { name, does, note: &note, key, ..Tip::default() });
}

/// `drawn`, the answer of the control of the old panels just drawn, which
/// [`says`] what it does: the two in one expression.
pub(crate) fn told<T>(ui: &Ui, drawn: T, does: impl AsRef<str>) -> T {
    says(ui, does);
    drawn
}

/// [`told`], with the keys that do the same.
pub(crate) fn told_key<T>(ui: &Ui, drawn: T, does: impl AsRef<str>, key: Bound) -> T {
    says_key(ui, does, key);
    drawn
}

/// A name and what it does out of `does`: `name` where there is one, else
/// what comes before the first full stop or colon.
fn named<'a>(name: &'a str, does: &'a str) -> (&'a str, &'a str) {
    let after = |at: usize| does[at..].trim_start_matches(['.', ':', ' ']);
    if name.is_empty() {
        let end = [". ", ": "].into_iter().filter_map(|m| does.find(m)).min();
        return end.map_or((does, ""), |at| (&does[..at], after(at)));
    }
    match does.get(..name.len()) {
        Some(head) if head.eq_ignore_ascii_case(name) && !does[head.len()..].starts_with(|c: char| c.is_alphanumeric() || c == ' ') => (name, after(name.len())),
        _ => (name, does),
    }
}

/// The last item is off, and the scope that says `why` has ended
/// (`crate::ui::kit::touch::disabled::Off`). Whether the kit's tip has it; else the scope shows it.
pub(crate) fn off(ui: &Ui, why: &str) -> bool {
    if TIPS.with(|s| s.borrow().home) != here() {
        return false;
    }
    // SAFETY: as in [`drawn`].
    let id = unsafe { sys::igGetItemID() };
    let name = TIPS.with(|s| {
        let mut s = s.borrow_mut();
        let old = &mut s.old;
        if old.id != id {
            *old = Old { id, ..Old::default() };
        }
        old.why = why.to_owned();
        old.name.clone()
    });
    let why = say(why).into_owned();
    let (name, why) = if name.is_empty() { (why, String::new()) } else { (name, why) };
    let asked = Asked { id, name, does: String::new(), note: String::new(), why, key: String::new(), picture: None, cutout: None, beside: None, part: Some([ui.item_rect_min(), ui.item_rect_max()]) };
    if !ui.is_mouse_down(MouseButton::Left) && !menu_open() {
        TIPS.with(|s| s.borrow_mut().asked = Some(asked));
    }
    true
}

/// The last item's tip, and its shortcut label while Option is held.
pub(super) fn offer(ui: &Ui, tip: &Tip<'_>, min: [f32; 2], max: [f32; 2]) {
    if crate::ui::kit::touch::disabled::off_now().is_some() {
        crate::ui::kit::touch::disabled::off_told();
    }
    if tip.name.is_empty() {
        TIPS.with(|s| s.borrow_mut().nameless.push(format!("{min:?}")));
    }
    #[cfg(feature = "native")]
    crate::probe::tip_last_item([tip.name, tip.does, tip.note]);
    // SAFETY: reads the last item's state on the UI thread's context.
    let (id, visible) = unsafe { (sys::igGetItemID(), sys::igIsItemVisible()) };
    #[cfg(test)]
    {
        super::touch::roll::call(id, tip.name);
        TIPS.with(|s| {
            let mut s = s.borrow_mut();
            s.untold.retain(|(of, ..)| *of != id);
            s.told = id;
        });
    }
    #[cfg(feature = "native")]
    super::pointed::saw(tip.name, tip.does, crate::ui::kit::touch::disabled::off_now(), min, max);
    if visible {
        super::colour::dropper::passes(tip.name, min, max);
    }
    if visible && super::keys::labels() {
        // SAFETY: as above.
        let ring = || unsafe { sys::igIsItemFocused() };
        match tip.key {
            Bound::None => {}
            Bound::Focused(_) if !ring() => {}
            Bound::Focused(_) => super::keys::label(tip.key.chord(), min, max, false),
            _ => super::keys::label(tip.key.chord(), min, max, true),
        }
    }
    if crate::ui::kit::touch::posed().is_some() || !ui.is_item_hovered_with_flags(ItemHoveredFlags::ALLOW_WHEN_DISABLED) {
        return;
    }
    let ended = || TIPS.with(|s| Some(s.borrow().old.why.clone()).filter(|_| s.borrow().old.id == id));
    let why = crate::ui::kit::touch::disabled::off_now().or_else(ended).unwrap_or_default();
    // SAFETY: reads the window being drawn on the UI thread's context.
    let ([x, w], menu, cut, dialog) = unsafe {
        let window = sys::igGetCurrentWindow();
        let root = if (*window).RootWindow.is_null() { window } else { (*window).RootWindow };
        let menu = (*root).Flags & sys::ImGuiWindowFlags_Popup != 0 && (*root).Flags & sys::ImGuiWindowFlags_Modal == 0;
        ([(*root).Pos.x, (*root).Size.x], menu, window != root, !sys::igGetTopMostPopupModal().is_null())
    };
    // What is behind an open menu says nothing over it.
    if !menu && menu_open() {
        return;
    }
    // A dialog lies over the status bar, and a picture needs a tooltip: a
    // row's then stands beside the row, clear of its neighbours.
    let aside = tip.row && (dialog || tip.picture.is_some());
    if tip.row && !aside {
        let words = row_words(!menu || cut, &say(tip.name), &say(tip.does), &say(tip.note), &say(&why));
        POINTED.set((ui.frame_count(), words));
        return;
    }
    // In a menu or a list the tip stands beside the whole of it.
    let beside = if tip.beside || menu {
        Some(([x, x + w], min[1]))
    } else {
        aside.then_some(([min[0], max[0]], min[1]))
    };
    let asked = Asked {
        id,
        name: say(tip.name).into_owned(),
        does: say(tip.does).into_owned(),
        note: say(tip.note).into_owned(),
        why: say(&why).into_owned(),
        key: tip.key.chord(),
        picture: tip.shown(),
        cutout: None,
        beside,
        part: Some([min, max]),
    };
    TIPS.with(|s| s.borrow_mut().asked = Some(asked));
}

/// The tip of the item just drawn by something that is not a part of the
/// kit: an edge that is dragged, a picture.
pub(crate) fn last(ui: &Ui, tip: &Tip<'_>) {
    offer(ui, tip, ui.item_rect_min(), ui.item_rect_max());
}

/// A tip for a picture handle whose shape supplies its own hover test.
pub(super) fn over_mark(ui: &Ui, id: &str, tip: Tip<'_>) {
    let asked = Asked {
        id: ui.get_id(id).raw(),
        name: say(tip.name).into_owned(),
        does: say(tip.does).into_owned(),
        note: say(tip.note).into_owned(),
        why: String::new(),
        key: tip.key.chord(),
        picture: None,
        cutout: None,
        beside: None,
        part: None,
    };
    TIPS.with(|s| s.borrow_mut().asked = Some(asked));
}

/// A model alongside its list. Preserve the crop's aspect ratio, including
/// long weapons, and keep the preview inside the window at the last row.
pub(crate) fn cutout(at: &super::touch::Touch, name: &str, used: &str, picture: Option<(TextureId, [f32; 2])>) {
    if super::touch::posed().is_some() {
        return;
    }
    // Anchor to the row rather than the root window. A dock can share its
    // root with the viewport, particularly in the browser.
    TIPS.with_borrow_mut(|s| {
        s.asked = Some(Asked {
            id: at.id,
            name: say(name).into_owned(),
            does: say(used).into_owned(),
            note: String::new(),
            why: String::new(),
            key: String::new(),
            picture: None,
            cutout: picture,
            beside: Some(([at.min[0], at.max[0]], at.min[1])),
            part: None,
        });
    });
}

/// A page shows a card of its own for what is under the pointer: no tip
/// this frame.
pub(crate) fn withdraw() {
    TIPS.with(|s| s.borrow_mut().asked = None);
}

/// The names missing since the last call: what the kit's test reads.
#[cfg(test)]
pub(crate) fn nameless() -> Vec<String> {
    TIPS.with(|s| std::mem::take(&mut s.borrow_mut().nameless))
}

/// How long the pointer rests before the tip shows, at `now`: not at all
/// when one was up a moment ago.
fn due(since: f64, shown: Option<f64>, now: f64) -> bool {
    shown.is_some_and(|at| now - at < theme::TOOLTIP_SWAP) || now - since >= f64::from(theme::TOOLTIP_DELAY)
}

/// A part as large as this both ways is a picture or a page of its own.
const LARGE: f32 = 240.0;

/// Where the tip of `part` goes, `size` large and clear of it: under it, over
/// it, or at its side, and the corner of the tip that is there: the first of
/// them with room that covers none of `clear`, else the first with room.
/// Along a part wider or taller than the tip it stays by the pointer. None
/// for a part so large that the tip can only be by the pointer.
fn place(
    [a, b]: [[f32; 2]; 2], [w, h]: [f32; 2], pointer: [f32; 2], screen: [f32; 2], clear: &[[[f32; 2]; 2]],
) -> Option<([f32; 2], [f32; 2])> {
    const CLEAR: f32 = 4.0;
    if b[0] - a[0] >= LARGE && b[1] - a[1] >= LARGE {
        return None;
    }
    let inside = |at: f32, size: f32, room: f32| at.min(room - CLEAR - size).max(CLEAR);
    let x = inside(if b[0] - a[0] > w { pointer[0].clamp(a[0], b[0] - w) } else { a[0] }, w, screen[0]);
    let y = inside(if b[1] - a[1] > h { pointer[1].clamp(a[1], b[1] - h) } else { a[1] }, h, screen[1]);
    let sides = [
        (b[1] + 2.0 * CLEAR + h <= screen[1], [x, b[1] + CLEAR], [0.0, 0.0]),
        (a[1] - 2.0 * CLEAR - h >= 0.0, [x, a[1] - CLEAR], [0.0, 1.0]),
        (b[0] + 2.0 * CLEAR + w <= screen[0], [b[0] + CLEAR, y], [0.0, 0.0]),
        (a[0] - 2.0 * CLEAR - w >= 0.0, [a[0] - CLEAR, y], [1.0, 0.0]),
    ];
    let covers = |at: [f32; 2], pivot: [f32; 2]| {
        let from = [at[0] - w * pivot[0], at[1] - h * pivot[1]];
        clear.iter().any(|[min, max]| from[0] < max[0] && min[0] < from[0] + w && from[1] < max[1] && min[1] < from[1] + h)
    };
    let fit = || sides.into_iter().filter(|(room, ..)| *room).map(|(_, at, pivot)| (at, pivot));
    fit().find(|(at, pivot)| !covers(*at, *pivot)).or_else(|| fit().next())
}

/// How large `tip` is with lines of `width`, as [`face`] draws it: it chooses
/// the side of the part, and the window is that large in the first frame a
/// tip is shown in. Left to itself the window has the size of the last tip,
/// and the words of a longer one lie on the page with no face under them.
fn measured(ui: &Ui, tip: &Asked, width: f32) -> [f32; 2] {
    let _spacing = ui.push_style_var(StyleVar::ItemSpacing([GAP, LINES]));
    let _body = ui.push_font_with_size(None, 12.0);
    let line = (ROW - ui.text_line_height()).max(0.0);
    // A small picture stands beside the words, a whole screen over them.
    let (beside, over, least) = match tip.picture {
        Some((_, true)) => (0.0, width * 0.75 + LINES, 0.0),
        Some((_, false)) => (PICTURE[0] + GAP, 0.0, PICTURE[1]),
        None => (0.0, 0.0, 0.0),
    };
    let room = width - beside;
    let key_w = cap::width(ui, &tip.key).min(room * 0.5);
    let key = if key_w == 0.0 { 0.0 } else { key_w + GAP };
    let [mut wide, mut tall] = {
        let _bold = crate::ui::kit::words::push_bold(ui);
        let _size = ui.push_font_with_size(None, 12.0);
        let [w, h] = ui.calc_text_size_with_opts(&tip.name, false, room - key);
        [w + key, (h + line).max(if key_w == 0.0 { 0.0 } else { cap::HEIGHT })]
    };
    for words in [&tip.does, &tip.note, &tip.why] {
        if !words.is_empty() {
            let [w, h] = ui.calc_text_size_with_opts(words, false, room);
            (wide, tall) = (wide.max(w), tall + LINES + h + line);
        }
    }
    let wide = if over > 0.0 { width } else { (wide + beside).min(width) };
    [(wide + 2.0 * INSET).ceil(), (tall.max(least) + over + 2.0 * INSET).ceil()]
}

/// Show the tip under the pointer, once it has rested. Called after the
/// frame's last window.
pub(super) fn draw(ui: &Ui) {
    let now = ui.time();
    let asked = TIPS.with(|s| {
        let mut s = s.borrow_mut();
        s.nameless.truncate(64);
        let asked = s.asked.take();
        let Some(tip) = asked.filter(|_| !ui.is_mouse_down(MouseButton::Left)) else {
            s.over = None;
            return None;
        };
        let since = s.over.filter(|(id, _)| *id == tip.id).map_or(now, |(_, at)| at);
        s.over = Some((tip.id, since));
        // The frames the pointer's last move draws outlast the wait: a tip
        // that waits asks for none of its own.
        if !due(since, s.shown, now) {
            return None;
        }
        s.shown = Some(now);
        Some(tip)
    });
    let Some(tip) = asked else { return };
    let clear = TIPS.with(|s| s.borrow().clear.clone());
    let _pad = ui.push_style_var(StyleVar::WindowPadding([INSET; 2]));
    let _round = ui.push_style_var(StyleVar::WindowRounding(0.0));
    let _border = ui.push_style_var(StyleVar::PopupBorderSize(1.0));
    let _edge = ui.push_style_color(StyleColor::Border, theme::FLAT_BUTTON);
    let _fill = ui.push_style_color(StyleColor::PopupBg, theme::FLAT_BUTTON);
    let mut wide = WIDTH;
    if let Some(([left, right], y)) = tip.beside {
        const GAP: f32 = 4.0;
        const NARROW: f32 = 228.0;
        let w = if tip.cutout.is_some() { CUTOUT_WIDTH } else { NARROW };
        wide = w - 2.0 * INSET;
        let (x, pivot) = if left >= w + GAP { (left - GAP, 1.0) } else { (right + GAP, 0.0) };
        let y = if tip.cutout.is_some() {
            y.min((ui.io().display_size()[1] - CUTOUT_HEIGHT - 2.0 * INSET - 3.0 * ROW).max(0.0))
        } else { y };
        // SAFETY: sets the next window's place on the UI thread's context.
        unsafe { sys::igSetNextWindowPos(sys::ImVec2_c { x, y }, sys::ImGuiCond_Always, sys::ImVec2_c { x: pivot, y: 0.0 }) };
    } else if let Some((at, pivot)) =
        tip.part.and_then(|part| place(part, measured(ui, &tip, wide), ui.io().mouse_pos(), ui.io().display_size(), &clear))
    {
        // SAFETY: as above.
        unsafe {
            sys::igSetNextWindowPos(sys::ImVec2_c { x: at[0], y: at[1] }, sys::ImGuiCond_Always, sys::ImVec2_c { x: pivot[0], y: pivot[1] });
        }
    }
    if tip.cutout.is_none() {
        let [x, y] = measured(ui, &tip, wide);
        // SAFETY: sets the next window's size on the UI thread's context.
        unsafe { sys::igSetNextWindowSize(sys::ImVec2_c { x, y }, sys::ImGuiCond_Always) };
    }
    ui.tooltip(|| {
        let a = ui.window_pos();
        let [w, h] = ui.window_size();
        {
            let dl = ui.get_window_draw_list();
            let _clip = dl.push_clip_rect_full_screen();
            surface(a, [a[0] + w, a[1] + h]);
        }
        if let Some((texture, pixels)) = tip.cutout {
            let _spacing = ui.push_style_var(StyleVar::ItemSpacing([GAP, GAP]));
            let at = ui.cursor_screen_pos();
            super::card::picture::fitted(ui, texture, pixels, [at, [wide, CUTOUT_HEIGHT]], f32::INFINITY, theme::value_ink(theme::IMAGE));
            line(&theme::paint(), at, [at[0] + wide, at[1] + CUTOUT_HEIGHT], t::LINE);
            ui.dummy([wide, CUTOUT_HEIGHT]);
            let _body = ui.push_font_with_size(None, 12.0);
            let used = ui.calc_text_size(&tip.does)[0].ceil();
            let fits = {
                let _bold = super::words::push_bold(ui);
                let _size = ui.push_font_with_size(None, 12.0);
                let fits = ui.calc_text_size(&tip.name)[0].ceil() + GAP + used <= wide;
                if fits {
                    words_row(ui, &tip.name, t::TEXT, wide);
                }
                fits
            };
            if fits {
                if used > 0.0 {
                    ui.same_line_with_spacing(0.0, wide - ui.item_rect_size()[0] - used);
                    words_row(ui, &tip.does, t::DIM, used);
                }
                return;
            }
        }
        face(ui, &tip.name, &tip.key, &tip.does, &tip.note, &tip.why, tip.picture, wide);
    });
}

const PADDING: f32 = 8.0;
const INSET: f32 = PADDING + 1.0;
const WIDTH: f32 = 320.0 - 2.0 * INSET;
const CUTOUT_WIDTH: f32 = 328.0;
const CUTOUT_HEIGHT: f32 = 140.0;
const ROW: f32 = 16.0;
const GAP: f32 = 8.0;
/// Between two of its lines.
const LINES: f32 = 4.0;
/// A picture beside its words.
const PICTURE: [f32; 2] = [104.0, 66.0];

/// The face of a tip, top and foot. Nothing under it shows through, in
/// either theme and whatever opacity the page has.
fn surface_inks() -> [[f32; 4]; 2] {
    [t::TIP_TOP, t::TIP_BASE].map(|built| {
        let [r, g, b, _] = theme::look_colour(built);
        [r, g, b, 1.0]
    })
}

pub(super) fn surface(a: [f32; 2], b: [f32; 2]) {
    let [top, foot] = surface_inks();
    theme::paint().add_rect_down(a, b, top, foot);
}

/// A tip's lines, `width` across from the cursor.
#[allow(clippy::too_many_arguments)]
fn face(ui: &Ui, name: &str, key: &str, does: &str, note: &str, why: &str, picture: Option<(TextureId, bool)>, mut width: f32) {
    let _spacing = ui.push_style_var(StyleVar::ItemSpacing([GAP, LINES]));
    let _body = ui.push_font_with_size(None, 12.0);
    if let Some((picture, screen)) = picture {
        let [w, h] = if screen { [width, width * 0.75] } else { PICTURE };
        let a = ui.cursor_screen_pos();
        let b = [a[0] + w, a[1] + h];
        ui.get_window_draw_list().add_image(picture, a, b, [0.0; 2], [1.0; 2], theme::IMAGE);
        line(&theme::paint(), a, b, t::LINE);
        ui.dummy([w, h]);
        if !screen {
            width -= w + GAP;
            ui.same_line_with_spacing(0.0, GAP);
        }
    }
    ui.group(|| {
        let key_w = cap::width(ui, key).min(width * 0.5);
        {
            let _bold = crate::ui::kit::words::push_bold(ui);
            let _size = ui.push_font_with_size(None, 12.0);
            let room = if key_w == 0.0 { width } else { width - key_w - GAP };
            words_row(ui, name, t::TEXT, room);
        }
        if key_w > 0.0 {
            ui.same_line_with_spacing(0.0, GAP);
            key_plate(ui, key, key_w);
        }
        for (words, ink) in [(does, t::TIP_LABEL), (note, t::DIM), (why, t::WARN)] {
            if !words.is_empty() {
                words_row(ui, words, ink, width);
            }
        }
    });
}

fn words_row(ui: &Ui, words: &str, colour: [f32; 4], width: f32) {
    let [x, y] = ui.cursor_screen_pos();
    let [w, h] = ui.calc_text_size_with_opts(words, false, width);
    let at = [x, mid(y, ROW, ui.text_line_height())];
    ui.get_window_draw_list().add_text_with_font(ui.current_font(), ui.current_font_size(), at, theme::ink(colour), words, width, None);
    ui.dummy([w, h + (ROW - ui.text_line_height()).max(0.0)]);
}

fn key_plate(ui: &Ui, key: &str, width: f32) {
    let a = ui.cursor_screen_pos();
    let b = [a[0] + width, a[1] + cap::HEIGHT];
    cap::draw(ui, &theme::paint(), [a, b], key);
    ui.dummy([width, cap::HEIGHT]);
}

/// A tip drawn in place, for the kit's page.
pub(crate) fn specimen(ui: &Ui, tip: &Tip<'_>, why: &str) {
    bar::surface_sample(ui, INSET, || face(ui, tip.name, &tip.key.chord(), tip.does, tip.note, why, tip.shown(), WIDTH), |a, b| {
        let dl = theme::paint();
        bar::drop_shadow(a, b, 4.0, 12.0, 8.0 / 15.0, |a, b, ink| fill(&dl, a, b, ink));
        surface(a, b);
        line(&dl, a, b, t::TIP_EDGE);
    });
}

#[cfg(test)]
mod tests {
    use super::{Bound, Tip, due, named, place, row_words, surface_inks, words};

    const SCREEN: [f32; 2] = [1000.0, 700.0];

    #[test]
    fn a_tip_never_lies_over_its_part() {
        let size = [200.0, 60.0];
        for (at, part) in [
            ("a button", [[100.0, 100.0], [160.0, 124.0]]),
            ("at the foot", [[100.0, 676.0], [160.0, 700.0]]),
            ("at the right", [[960.0, 100.0], [1000.0, 124.0]]),
            ("a tall edge", [[500.0, 0.0], [504.0, 700.0]]),
            ("a tall edge at the right", [[990.0, 0.0], [1000.0, 700.0]]),
            ("a bar", [[0.0, 0.0], [1000.0, 28.0]]),
        ] {
            let [a, b] = part;
            let (corner, pivot) = place(part, size, [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5], SCREEN, &[]).expect(at);
            let min = [corner[0] - size[0] * pivot[0], corner[1] - size[1] * pivot[1]];
            let max = [min[0] + size[0], min[1] + size[1]];
            assert!(max[0] <= a[0] || min[0] >= b[0] || max[1] <= a[1] || min[1] >= b[1], "{at}: {min:?} to {max:?}");
            assert!(min[0] >= 0.0 && min[1] >= 0.0 && max[0] <= SCREEN[0] && max[1] <= SCREEN[1], "{at}: {min:?} to {max:?}");
        }
        assert_eq!(place([[0.0, 0.0], [900.0, 600.0]], size, [400.0, 300.0], SCREEN, &[]), None, "a picture: by the pointer");
    }

    /// A tool over the tabs at the foot has its tip over it, not on them, and
    /// on them only where there is no room anywhere else.
    #[test]
    fn a_tip_leaves_the_row_of_tabs_in_sight() {
        let size = [200.0, 60.0];
        let tool = [[100.0, 500.0], [120.0, 520.0]];
        let tabs = [[0.0, 530.0], [600.0, 552.0]];
        let at = |clear: &[[[f32; 2]; 2]], screen| place(tool, size, [110.0, 510.0], screen, clear).expect("there is room");
        assert_eq!(at(&[], SCREEN), ([100.0, 524.0], [0.0, 0.0]), "under it with no tabs there");
        assert_eq!(at(&[tabs], SCREEN), ([100.0, 496.0], [0.0, 1.0]), "over it with them");
        let low = [[100.0, 20.0], [120.0, 40.0]];
        let under = [[0.0, 50.0], [150.0, 72.0]];
        assert_eq!(place(low, size, [110.0, 30.0], [150.0 + 90.0, 700.0], &[under]).expect("under it").0[1], 44.0, "nowhere else");
        let tab = [[60.0, 530.0], [120.0, 552.0]];
        let (corner, pivot) = place(tab, size, [90.0, 540.0], [1000.0, 560.0], &[tabs]).expect("over the row");
        assert_eq!((corner[1], pivot[1]), (526.0, 1.0), "a tab's own tip leaves the others in sight");
    }

    #[test]
    fn nothing_shows_through_a_tip_in_either_theme() {
        use crate::theme::{Theme, photograph};
        for theme in [Theme::Dark, Theme::Light] {
            let _theme = photograph(theme);
            assert!(surface_inks().iter().all(|ink| ink[3] == 1.0), "{}", theme.key());
        }
    }

    #[test]
    fn a_row_says_what_it_does_or_why_it_is_off() {
        assert_eq!(row_words(false, "Paste", "Puts it here", "", ""), "Puts it here");
        assert_eq!(row_words(false, "Paste", "Puts it here", "", "Nothing is copied"), "Nothing is copied");
        assert_eq!(row_words(false, "Paste", "", "", ""), "Paste");
        assert_eq!(row_words(true, "warthog", "Picks it", "12 uses", ""), "warthog: Picks it \u{b7} 12 uses");
        assert_eq!(row_words(true, "warthog", "", "objects\nvehicles", ""), "warthog \u{b7} objects \u{b7} vehicles");
    }

    #[test]
    fn a_tip_tells_the_whole_of_what_its_part_shortened_once() {
        let mut room = String::new();
        let said = Tip::new("Shader", "Picks it").telling("objects\\warthog\\warthog", &mut room);
        assert_eq!(said.note, "objects\\warthog\\warthog");
        let mut room = String::new();
        let noted = Tip::new("Shader", "Picks it").note("Used twice").telling("warthog", &mut room);
        assert_eq!(noted.note, "Used twice\nwarthog");
        let mut room = String::new();
        assert_eq!(Tip::new("warthog", "Picks it").telling("warthog", &mut room).note, "");
    }

    /// A row renamed in the table leaves no part naming the old one, which
    /// would show no key.
    #[test]
    fn every_panel_row_a_part_names_is_in_the_table() {
        const CALL: &str = "Bound::Panel(\"";
        let mut left = vec![std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui")];
        let (mut seen, mut lost) = (0, Vec::new());
        while let Some(at) = left.pop() {
            if at.is_dir() {
                left.extend(at.read_dir().unwrap().map(|e| e.unwrap().path()));
                continue;
            }
            let source = if at.extension().is_some_and(|e| e == "rs") { std::fs::read_to_string(&at).unwrap() } else { continue };
            for row in source.split(CALL).skip(1).filter_map(|rest| rest.split('"').next()).filter(|row| !row.ends_with('\\')) {
                seen += 1;
                let row: &'static str = Box::leak(row.to_owned().into_boxed_str());
                if Bound::Panel(row).chord().is_empty() {
                    lost.push(format!("{}: {row}", at.display()));
                }
            }
        }
        assert!(seen > 0);
        assert!(lost.is_empty(), "not in the shortcut table:\n{}", lost.join("\n"));
    }

    #[test]
    fn a_tip_waits_and_the_next_does_not() {
        assert!(!due(10.0, None, 10.2));
        assert!(due(10.0, None, 10.5));
        assert!(due(10.0, Some(9.9), 10.0), "one was up a moment ago");
        assert!(!due(10.0, Some(9.0), 10.1));
    }

    #[test]
    fn an_old_controls_tip_has_the_words_on_it_for_a_name() {
        assert_eq!(words("Bake\u{2026}###bake"), "Bake");
        assert_eq!(words("\u{e123}##fit"), "", "an icon is no name");
        assert_eq!(words("\u{e123} Fit##fit"), "Fit");
        assert_eq!(named("Bake", "Lights the level again"), ("Bake", "Lights the level again"));
        assert_eq!(named("Fit", "Fit: the whole model in the view"), ("Fit", "the whole model in the view"));
        assert_eq!(named("Fit", "Fits the model"), ("Fit", "Fits the model"));
        assert_eq!(named("Fit", "Fit the model"), ("Fit", "Fit the model"));
        assert_eq!(named("", "Fit. The whole model in the view"), ("Fit", "The whole model in the view"));
        assert_eq!(named("", "Fit the model"), ("Fit the model", ""));
    }
}

/// The most a tooltip says, in characters.
pub const TOOLTIP_MAX: usize = 90;

/// `text` on one line, cut to [`TOOLTIP_MAX`] characters.
pub fn tooltip(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= TOOLTIP_MAX {
        return line;
    }
    let cut: String = line.chars().take(TOOLTIP_MAX - 1).collect();
    format!("{}{}", cut.trim_end(), theme::ELLIPSIS)
}

/// The item's tooltip as data, one value a line (a path, then what it
/// holds), not prose. The one tooltip that breaks lines:
/// `tooltips_are_one_plain_line` checks prose tooltips and leaves this
/// one alone by its name. Empty lines are left out.
pub fn tooltip_data<S: AsRef<str>>(ui: &Ui, lines: &[S]) {
    let mut lines = lines.iter().map(AsRef::as_ref).filter(|l| !l.is_empty());
    let name = lines.next().unwrap_or_default();
    let rest = lines.collect::<Vec<_>>().join("\n");
    last(ui, &Tip::new(name, &rest));
}

/// [`tooltip_data`] shown now, for a hover the caller tested itself.
pub fn tooltip_data_now<S: AsRef<str>>(ui: &Ui, lines: &[S]) {
    ui.tooltip_text(data_lines(lines));
}

fn data_lines<S: AsRef<str>>(lines: &[S]) -> String {
    lines.iter().map(AsRef::as_ref).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}
