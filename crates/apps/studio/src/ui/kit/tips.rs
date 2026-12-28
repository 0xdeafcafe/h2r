//! Every part's tooltip: its name in semibold, what it does in one plain
//! sentence, then its shortcut, its limits, or why it is off
//! (docs/apps/studio/component-kit.md, "Tooltips"). A part offers its tip
//! as it draws, and the one under the pointer is drawn after the frame's
//! last window ([`draw`]), so an off part's tip is not greyed.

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
}

/// Before the frame's first part: the context it is drawn in.
pub(super) fn begin() {
    TIPS.with(|s| {
        let mut s = s.borrow_mut();
        s.home = here();
        s.old = Old::default();
    });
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
    let asked = Asked { id, name, does: String::new(), note: String::new(), why, key: String::new(), picture: None, cutout: None, beside: None };
    if !ui.is_mouse_down(MouseButton::Left) {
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
    let beside = tip.beside.then(|| {
        // SAFETY: reads the window being drawn on the UI thread's context.
        let (x, w) = unsafe {
            let window = sys::igGetCurrentWindow();
            let root = if (*window).RootWindow.is_null() { window } else { (*window).RootWindow };
            ((*root).Pos.x, (*root).Size.x)
        };
        ([x, x + w], min[1])
    });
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

fn surface(a: [f32; 2], b: [f32; 2]) {
    let top = theme::faded(theme::ink(t::TIP_TOP), 242.0 / 255.0);
    let bottom = theme::faded(theme::ink(t::TIP_BASE), 242.0 / 255.0);
    theme::paint().add_rect_down(a, b, top, bottom);
}

/// A tip's lines, `width` across from the cursor.
#[allow(clippy::too_many_arguments)]
fn face(ui: &Ui, name: &str, key: &str, does: &str, note: &str, why: &str, picture: Option<(TextureId, bool)>, mut width: f32) {
    let _spacing = ui.push_style_var(StyleVar::ItemSpacing([GAP, 4.0]));
    let _body = ui.push_font_with_size(None, 12.0);
    if let Some((picture, screen)) = picture {
        let [w, h] = if screen { [width, width * 0.75] } else { [104.0, 66.0] };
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
    use super::{Bound, Tip, due, named, words};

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
