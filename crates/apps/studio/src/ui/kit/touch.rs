//! What the pointer and the keys do to a part this frame, in one place, so
//! every part has the same states: at rest, under the pointer, held,
//! focused by the keyboard, off and busy. Selected and changed are the
//! part's own.

pub(crate) mod disabled;

use std::cell::{Cell, RefCell};

use dear_imgui_rs::{ItemFlags, Key, MouseButton, MouseCursor, StyleStackToken, StyleVar, Ui, WindowFlags, WindowHoveredFlags, sys};

use super::popup_anchor::Rect;
use super::tips::{self, Tip};
use super::tokens as t;
use crate::theme::{self, Paint, motion};

/// Says to a test that listens (`headless::hits`) that a press was acted on.
/// For one that may leave the page as it was, and so would pass for dead: the
/// playhead sent to the start where it is, a pane brought to the front that is
/// in front. Called where the press is acted on, never where the part is
/// drawn. The shipped program has nothing of it.
#[inline]
pub(crate) fn acted(what: &str) {
    acted_on(what, "");
}

/// [`acted`], saying which of several it was done to: two panes brought to the
/// front by one press are not one thing done twice.
#[inline]
pub(crate) fn acted_on(what: &str, which: &str) {
    #[cfg(test)]
    drop(heard::enter(what, || which.to_owned()));
    #[cfg(not(test))]
    let _ = (what, which);
}

/// One part's state this frame, and where it lies.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Touch {
    /// Pressed and let go on it, or Return or Space while it has the ring.
    pub clicked: bool,
    /// The left button went down on it this frame.
    pub pressed: bool,
    pub hovered: bool,
    pub held: bool,
    /// It has the keyboard, and the keyboard is steering.
    pub focused: bool,
    pub min: [f32; 2],
    pub max: [f32; 2],
    /// Its Dear ImGui id, for what it keeps between frames.
    pub id: u32,
}

/// Which of a bar's parts are drawn.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Room {
    /// Those that end at or before this place on the screen.
    To(f32),
    /// Those that are true here, in the order they are drawn: what
    /// [`Room::To`] left out.
    Rest(Vec<bool>),
}

/// The parts of one bar, drawn or left out.
#[derive(Clone, Debug)]
pub(super) struct Parts {
    /// The window they are in, by where it lies.
    window: [f32; 2],
    /// 0 for parts side by side, 1 for one under another.
    axis: usize,
    room: Room,
    /// Where each ends, left out or not.
    pub ends: Vec<f32>,
    /// One of those left out is the tool in hand.
    pub lit: bool,
    /// One was run.
    pub hit: bool,
}

impl Parts {
    /// Takes the next part, which ends at `end`. Whether it is drawn.
    fn take(&mut self, end: f32) -> bool {
        self.ends.push(end);
        match &self.room {
            Room::To(limit) => end <= limit + 0.5,
            Room::Rest(out) => out.get(self.ends.len() - 1).copied().unwrap_or(true),
        }
    }
}

thread_local! {
    static PARTS: RefCell<Option<Parts>> = const { RefCell::new(None) };
    /// The part last pressed and the frame of it: what a press opens lies
    /// beside it.
    static PRESSED: Cell<Option<(usize, Rect)>> = const { Cell::new(None) };
}

/// Where the part pressed in this frame lies, by the pointer or the keyboard.
/// Nothing when what runs came from a key of its own or the agent API.
pub(crate) fn pressed_here(ui: &Ui) -> Option<Rect> {
    PRESSED.get().filter(|(frame, _)| *frame == ui.frame_count()).map(|(_, rect)| rect)
}

fn note_press(ui: &Ui, rect: Rect) {
    PRESSED.set(Some((ui.frame_count(), rect)));
}

/// Draws the parts of a bar that have `room`. One that has none is not an
/// item: neither the pointer nor Tab finds it, and it keeps its place.
pub(super) fn parts(ui: &Ui, axis: usize, room: Room, draw: impl FnOnce()) -> Parts {
    let mine = Parts { window: ui.window_pos(), axis, room, ends: Vec::new(), lit: false, hit: false };
    let before = PARTS.replace(Some(mine.clone()));
    draw();
    PARTS.replace(before).unwrap_or(mine)
}

/// A part of `size` at the cursor that its bar has no room for: its place,
/// with no id.
pub(super) fn left_out(ui: &Ui, size: [f32; 2]) -> Option<Touch> {
    let at = ui.cursor_screen_pos();
    let (rest, drawn) = PARTS.with_borrow_mut(|parts| {
        let parts = parts.as_mut().filter(|p| p.window == ui.window_pos())?;
        let drawn = parts.take(at[parts.axis] + size[parts.axis]);
        Some((matches!(parts.room, Room::Rest(_)), drawn))
    })?;
    if drawn {
        return None;
    }
    if rest {
        // The bar itself has it: its place here is nowhere.
        const AWAY: [f32; 2] = [-1.0e6; 2];
        return Some(Touch { min: AWAY, max: AWAY, ..Touch::default() });
    }
    ui.dummy(size);
    Some(Touch { min: at, max: [at[0] + size[0], at[1] + size[1]], ..Touch::default() })
}

/// The part just left out is the tool in hand.
pub(super) fn in_hand() {
    PARTS.with_borrow_mut(|parts| parts.iter_mut().for_each(|p| p.lit = true));
}

/// Whether the part before this one was drawn, and so the line after it is.
pub(super) fn follows() -> bool {
    PARTS.with_borrow(|parts| match parts {
        Some(Parts { room: Room::Rest(out), ends, .. }) => ends.len().checked_sub(1).and_then(|n| out.get(n)).copied().unwrap_or(false),
        _ => true,
    })
}

/// What `draw` draws past `limit` is not content of the window: nothing
/// scrolls to it, or counts it as out of reach.
pub(super) fn within<T>(limit: [f32; 2], draw: impl FnOnce() -> T) -> T {
    // SAFETY: the current window on the UI thread inside a frame, read and
    // written between two items; null outside one.
    let ends = || unsafe {
        let window = sys::igGetCurrentWindow();
        (!window.is_null()).then(|| (&raw mut (*window).DC.CursorMaxPos, &raw mut (*window).DC.IdealMaxPos))
    };
    // SAFETY: as above.
    let before = ends().map(|(a, b)| unsafe { (a.read(), b.read()) });
    let out = draw();
    if let (Some((a, b)), Some(before)) = (ends(), before) {
        for (at, before) in [(a, before.0), (b, before.1)] {
            // SAFETY: as above.
            unsafe {
                (*at).x = (*at).x.min(before.x.max(limit[0]));
                (*at).y = (*at).y.min(before.y.max(limit[1]));
            }
        }
    }
    out
}

/// An item of `size` at the cursor. `label` is its Dear ImGui label:
/// `word###id`, or `##id` for one with no word. `tip` names it.
pub(crate) fn touch(ui: &Ui, label: &str, size: [f32; 2], tip: &Tip<'_>) -> Touch {
    let on = bare_touch(ui, label, size);
    if on.id != 0 { tips::offer(ui, tip, on.min, on.max); }
    on
}

/// For a row that already shows its complete explanation in the list.
pub(super) fn bare_touch(ui: &Ui, label: &str, size: [f32; 2]) -> Touch {
    if let Some(out) = left_out(ui, size) {
        return out;
    }
    let (clicked, hovered, held) = press_box(ui, label, size);
    if clicked {
        PARTS.with_borrow_mut(|parts| parts.iter_mut().filter(|p| p.window == ui.window_pos()).for_each(|p| p.hit = true));
    }
    // SAFETY: reads the last item's id on the UI thread's context.
    let id = unsafe { sys::igGetItemID() };
    let on = Touch {
        clicked,
        pressed: crate::ui::kit::touch::posed().is_none() && ui.is_item_activated() && ui.is_mouse_down(MouseButton::Left),
        hovered,
        held,
        focused: crate::ui::kit::focus::keyboard_focus(ui),
        min: ui.item_rect_min(),
        max: ui.item_rect_max(),
        id,
    };
    on
}

impl Touch {
    /// A colour eased between its three states.
    pub(crate) fn ease(&self, rest: [f32; 4], hover: [f32; 4], held: [f32; 4]) -> [f32; 4] {
        let (h, p) = motion::item_states(self.hovered, self.held);
        motion::blend(motion::blend(rest, hover, h), held, p)
    }

    /// [`Self::ease`] with nothing eased: a row of a list, where a colour that
    /// lingers would trail the pointer.
    pub(super) fn at_once(&self, rest: [f32; 4], hover: [f32; 4], held: [f32; 4]) -> [f32; 4] {
        if self.held {
            held
        } else if self.hovered {
            hover
        } else {
            rest
        }
    }

    /// A key pressed while it has the keyboard. The part owns the key for
    /// as long as it has the ring, so the arrows that move inside it do
    /// not also move the ring on.
    pub(crate) fn key(&self, ui: &Ui, key: Key) -> bool {
        if !self.focused || crate::ui::kit::touch::posed().is_some() {
            return false;
        }
        // SAFETY: names the key's owner on the UI thread's context.
        unsafe { sys::igSetKeyOwner(key as sys::ImGuiKey, self.id, 0) };
        ui.is_key_pressed(key)
    }

    /// Activate a preview or row that explicitly offers Return after a
    /// pointer pick, even while the navigation ring is hidden.
    pub(crate) fn return_pressed(&self, ui: &Ui) -> bool {
        let pressed = crate::ui::kit::touch::posed().is_none()
            && !crate::ui::interact::text_active(ui)
            && super::focus::owns(ui, self.id)
            && [Key::Enter, Key::KeypadEnter].into_iter().any(|key| ui.is_key_pressed_with_repeat(key, false));
        if pressed {
            note_press(ui, self.rect());
        }
        pressed
    }

    /// Its menu is asked for: a right click on it, or the menu key or
    /// Shift+F10 while it has the keyboard.
    pub(crate) fn asks_menu(&self, ui: &Ui) -> bool {
        self.right_click(ui) || self.menu_key(ui)
    }

    pub(crate) fn right_click(&self, ui: &Ui) -> bool {
        self.hovered && crate::ui::kit::touch::posed().is_none() && ui.is_mouse_clicked(MouseButton::Right)
    }

    pub(crate) fn rect(&self) -> crate::ui::kit::popup_anchor::Rect {
        crate::ui::kit::popup_anchor::Rect { min: self.min, max: self.max }
    }

    pub(crate) fn menu_key(&self, ui: &Ui) -> bool {
        let io = ui.io();
        let key = if io.key_shift() { Key::F10 } else { Key::Menu };
        if crate::ui::kit::touch::posed().is_some() || crate::ui::interact::text_active(ui)
            || io.key_ctrl() || io.key_super() || io.key_alt()
            || !ui.is_key_pressed_with_repeat(key, false) || !super::focus::owns(ui, self.id)
        {
            return false;
        }
        // SAFETY: claims the non-repeating key in the current UI context.
        unsafe { sys::igSetKeyOwner(key as sys::ImGuiKey, self.id, 0) };
        true
    }

    /// The keyboard's ring inside its edge (white on the accent), and the
    /// sweep of a [`busy`] part.
    pub(crate) fn ring(&self, ui: &Ui, dl: &Paint, on_accent: bool) {
        finish(ui, dl, self.min, self.max, self.focused, on_accent);
    }
}

/// A part's last strokes: the ring and the busy sweep over `a`..`b`.
pub(crate) fn finish(ui: &Ui, dl: &Paint, a: [f32; 2], b: [f32; 2], focused: bool, on_accent: bool) {
    if focused {
        let colour = if on_accent { t::ON_SELECTED } else { t::LINK };
        line(dl, a, b, colour);
    }
    if BUSY.get() {
        let along = (ui.time() % 1.4 / 1.4) as f32;
        let w = b[0] - a[0];
        let part = (w * 0.3).max(8.0).min(w);
        let x = a[0] - part + (w + part) * along;
        fill(dl, [x.max(a[0]), b[1] - 2.0], [(x + part).min(b[0]), b[1]], if on_accent { t::ON_SELECTED } else { t::LINK });
        crate::perf::keep_drawing("busy");
    }
}

thread_local! {
    static BUSY: Cell<bool> = const { Cell::new(false) };
}

/// Parts drawn while this lives wait for work under way: they keep their
/// colours, take no press, say `what` in their tooltip and carry a sweep
/// along their foot. `None` is nothing under way.
pub(crate) fn busy<'ui>(ui: &'ui Ui, what: Option<&str>) -> Busy<'ui> {
    let alpha = what.map(|_| ui.push_style_var(StyleVar::DisabledAlpha(1.0)));
    let was = BUSY.get();
    BUSY.set(was || what.is_some());
    Busy { _off: crate::ui::kit::touch::disabled::off(ui, what), _alpha: alpha, was }
}

/// The scope of [`busy`]. The disabled block ends before its alpha pops.
pub(crate) struct Busy<'ui> {
    _off: crate::ui::kit::touch::disabled::Off<'ui>,
    _alpha: Option<StyleStackToken<'ui>>,
    was: bool,
}

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        BUSY.set(self.was);
    }
}

/// How wide one pixel of the screen is, in points: a line this wide is never
/// thicker, however near a picture is looked at.
pub(crate) fn hair(ui: &Ui) -> f32 {
    1.0 / ui.io().display_framebuffer_scale()[0].max(1.0)
}

/// `a`..`b` filled.
pub(crate) fn fill(dl: &Paint, a: [f32; 2], b: [f32; 2], colour: [f32; 4]) {
    fill_value(dl, a, b, theme::look_colour(colour));
}

/// A swatch of a colour value shows its own RGBA.
#[inline]
pub(crate) fn fill_value(dl: &Paint, a: [f32; 2], b: [f32; 2], colour: [f32; 4]) {
    if colour[3] > 0.0 && b[0] > a[0] && b[1] > a[1] {
        let rule = b[0] - a[0] == 1.0 || b[1] - a[1] == 1.0;
        let (a, b) = if rule { (theme::pixel_edge(a), theme::pixel_edge(b)) } else { (a, b) };
        dl.add_rect(a, b, theme::value_ink(colour)).filled(true).build();
    }
}

/// A one point line just inside `a`..`b`.
pub(crate) fn line(dl: &Paint, a: [f32; 2], b: [f32; 2], colour: [f32; 4]) {
    dl.outline(a, b, theme::ink(colour));
}

/// The flat face and edge of what lies over a picture.
pub(crate) fn plate(dl: &Paint, a: [f32; 2], b: [f32; 2]) {
    let (a, b) = (a.map(f32::round), b.map(f32::round));
    fill(dl, a, b, t::WINDOW);
    line(dl, a, b, t::LINE);
}

/// The flat face and edge of a section's heading, `face` at rest or under
/// the pointer.
pub(crate) fn band(dl: &Paint, a: [f32; 2], b: [f32; 2], face: [f32; 4]) {
    let (a, b) = (a.map(f32::round), b.map(f32::round));
    fill(dl, a, b, face);
    line(dl, a, b, t::BAND_EDGE);
}

/// One line of text, centred down a row `h` tall from `y`, cut to `room`
/// with an ellipsis. Answers its width.
#[allow(clippy::too_many_arguments)]
pub(crate) fn text(ui: &Ui, dl: &Paint, x: f32, y: f32, h: f32, room: f32, colour: [f32; 4], words: &str) -> f32 {
    if words.is_empty() || room <= 0.0 {
        return 0.0;
    }
    let shown = crate::ui::kit::words::fit(ui, words, room);
    dl.add_text([x, crate::ui::kit::words::text_top(ui, y, h)], theme::ink(colour), &shown);
    #[cfg(all(test, feature = "native"))]
    if ui.is_rect_visible_min_max([x, y], [x + ui.calc_text_size(&shown)[0], y + h]) {
        crate::probe::painted(&shown);
    }
    ui.calc_text_size(&shown)[0]
}

/// [`text`] that is the name of the part `on`, just drawn: shortened to
/// `room`, it says so ([`cut_to`]).
#[allow(clippy::too_many_arguments)]
pub(crate) fn name_of(ui: &Ui, dl: &Paint, on: &Touch, [x, y]: [f32; 2], h: f32, room: f32, colour: [f32; 4], name: &str) -> f32 {
    // SAFETY: reads the last item's id on the UI thread's context.
    if on.id != 0 && unsafe { dear_imgui_rs::sys::igGetItemID() } == on.id {
        let shown = if room > 0.0 { crate::ui::kit::words::fit_name(ui, name, room) } else { String::new() };
        cut_to(name, &shown);
    }
    text(ui, dl, x, y, h, room, colour, &crate::ui::kit::words::fit_name(ui, name, room.max(0.0)))
}

/// Where a part `part` tall starts, to stand centred in a row `row` tall
/// that starts at `y`.
pub(crate) fn mid(y: f32, row: f32, part: f32) -> f32 {
    y + ((row - part) * 0.5).floor()
}

/// A label whose id does not move with its words.
pub(crate) fn label(words: &str, id: &str) -> String {
    format!("{words}###{id}")
}

/// Leave the cursor at `at`, on an item, with no space added after it: a
/// part that drew pieces at places of its own ends here.
pub(crate) fn end_at(ui: &Ui, at: [f32; 2]) {
    let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
    ui.set_cursor_screen_pos(at);
    ui.dummy([0.0, 0.0]);
}

/// Neither Tab nor the arrows stop at what is drawn while it is held.
#[must_use]
pub(crate) fn passed_by(ui: &Ui) -> impl Sized {
    let tab = ui.push_item_flag(ItemFlags::NO_TAB_STOP, true);
    let arrows = ui.push_item_flag(ItemFlags::NO_NAV, true);
    // A pair lets go of its first half first, and the last flag set has to
    // be the first one taken back.
    (arrows, tab)
}

/// Parts the keyboard does not stop at: the pieces of a larger part that
/// has its own keys for them, such as a node's dots.
pub(crate) fn aside<T>(ui: &Ui, body: impl FnOnce() -> T) -> T {
    let _still = passed_by(ui);
    let was = ASIDE.replace(true);
    let out = body();
    ASIDE.set(was);
    out
}

/// Parts Tab goes past and the arrows still reach: the lines of a log.
pub(crate) fn past_tab<T>(ui: &Ui, body: impl FnOnce() -> T) -> T {
    let _past = ui.push_item_flag(ItemFlags::NO_TAB_STOP, true);
    let was = ASIDE.replace(true);
    let out = body();
    ASIDE.set(was);
    out
}

thread_local! {
    static ASIDE: Cell<bool> = const { Cell::new(false) };
}

/// Items one under another with no gap: rows.
pub(crate) fn tight<T>(ui: &Ui, body: impl FnOnce() -> T) -> T {
    let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
    body()
}

/// Whether the pointer is over `a`..`b` in this window, or the kit's page
/// holds the part as if it were.
pub(crate) fn over(ui: &Ui, a: [f32; 2], b: [f32; 2]) -> bool {
    match crate::ui::kit::touch::posed() {
        Some(pose) => pose == crate::ui::kit::touch::Pose::Hovered,
        None => ui.is_window_hovered() && ui.is_mouse_hovering_rect(a, b),
    }
}

thread_local! {
    /// The form's row under the pointer, and how tall it was drawn.
    static LIT: Cell<Option<(u32, f32)>> = const { Cell::new(None) };
}

/// Whether the pointer is on `a`..`b`, a value of it being typed in or
/// dragged as well, and nothing opened over it.
pub(super) fn on_row(ui: &Ui, a: [f32; 2], b: [f32; 2]) -> bool {
    let flags = WindowHoveredFlags::ALLOW_WHEN_BLOCKED_BY_ACTIVE_ITEM | WindowHoveredFlags::CHILD_WINDOWS;
    ui.is_window_hovered_with_flags(flags) && ui.is_mouse_hovering_rect(a, b)
}

/// Before a form's row is drawn from `a` to `right`: its ground, lit from
/// end to end while the pointer is on it. A row's height is only known once
/// it is drawn, so a tall one is lit as tall as [`row_drawn`] last said.
pub(crate) fn row_light(ui: &Ui, id: u32, a: [f32; 2], right: f32) {
    let tall = LIT.get().filter(|(lit, _)| *lit == id).map_or(t::size::form_row(), |(_, tall)| tall);
    let b = [right, a[1] + tall];
    if on_row(ui, a, b) {
        fill(&theme::paint(), a, b, t::ROW_LIT);
    }
}

/// After it: the row took `a`..`b`.
pub(crate) fn row_drawn(ui: &Ui, id: u32, a: [f32; 2], b: [f32; 2]) {
    if on_row(ui, a, b) {
        LIT.set(Some((id, b[1] - a[1])));
    }
}

/// A child window of `size` whose parts are part of the window's own
/// keyboard order: Tab goes in and out of it.
pub(crate) fn scroll(ui: &Ui, id: &str, size: [f32; 2], body: impl FnOnce()) {
    child(ui, id, size, WindowFlags::empty(), || {
        super::row::tree::scope(ui, body);
        super::drag::scroll_near_edge(ui);
    });
}

/// [`scroll`] for things side by side: it goes on to the right.
pub(crate) fn across(ui: &Ui, id: &str, size: [f32; 2], body: impl FnOnce()) {
    child(ui, id, size, WindowFlags::HORIZONTAL_SCROLLBAR, body);
}

/// How tall what goes in an [`across`] of `room` can be when it is `wide`:
/// one that goes on to the right has a bar under it.
pub(crate) fn over_bar(ui: &Ui, room: [f32; 2], wide: f32) -> f32 {
    if wide > room[0] { (room[1] - ui.clone_style().scrollbar_size()).max(1.0) } else { room[1] }
}

/// [`scroll`] for a sheet that moves in its own way: no bars, and the
/// wheel is its own.
pub(crate) fn still(ui: &Ui, id: &str, size: [f32; 2], body: impl FnOnce()) {
    child(ui, id, size, WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE, body);
}

fn child(ui: &Ui, id: &str, size: [f32; 2], flags: WindowFlags, body: impl FnOnce()) {
    ui.child_window(id).size(size).child_flags(dear_imgui_rs::ChildFlags::NAV_FLATTENED).flags(flags).build(ui, || {
        if !flags.contains(WindowFlags::NO_SCROLLBAR) {
            crate::ui::restart_scroll::scroll(ui);
        }
        body();
        settle_cursor(ui);
    });
}

/// The part just drawn is as thin as it should be and as near to others like
/// it: a key at its time, the edge between two columns, the splitter between
/// two panes. The checks of the layout leave that alone.
pub(crate) fn exact(on: Touch) -> Touch {
    // One that a bar left out is not the last item.
    #[cfg(feature = "native")]
    if on.id != 0 {
        crate::probe::exact_last_item();
    }
    on
}

/// The part just drawn has its words reading downwards.
pub(crate) fn down() {
    #[cfg(feature = "native")]
    crate::probe::down_last_item();
}

/// The part just drawn shows `shown` of `words`: what the tests measure is
/// what is on the screen. Words shortened with a … are said to be, in the
/// font in hand, and the check of the layout then wants all of `words` in
/// the part's tooltip.
pub(crate) fn cut_to(words: &str, shown: &str) {
    if words == shown {
        return;
    }
    let dots = |s: &str| s.matches(theme::ELLIPSIS).count();
    if shown.is_empty() || dots(shown) > dots(words) {
        tips::cut_short();
        #[cfg(feature = "native")]
        crate::probe::cut_last_item(shown, words);
    } else {
        #[cfg(feature = "native")]
        crate::probe::shown_last_item(shown);
    }
}

/// The parts drawn in one frame that the keyboard should reach, for the
/// test that walks the kit's page.

/// Ends the current window's layout on an item when the last cursor call
/// was a `set_cursor_pos` / `set_cursor_screen_pos` with no item after it:
/// a zero-size dummy there, as Dear ImGui asks ("Please submit an item
/// e.g. Dummy() afterwards"), else its window end asserts. Nothing
/// otherwise, so a window whose last call drew an item keeps its content
/// size. Every region of the kit and every part of the frame ends with
/// this, so a page can finish on a cursor move.
pub(crate) fn settle_cursor(ui: &Ui) {
    if cursor_set_last(ui) {
        ui.dummy([0.0, 0.0]);
    }
}

/// Whether the current window's cursor was set with no item since
/// (`ImGuiWindowTempData::IsSetPos`).
pub(crate) fn cursor_set_last(_ui: &Ui) -> bool {
    // SAFETY: reads the current window on the UI thread, inside a frame
    // (`_ui` borrows it); null outside a window.
    unsafe {
        let window = dear_imgui_rs::sys::igGetCurrentWindow();
        !window.is_null() && (*window).DC.IsSetPos
    }
}

/// A state a control is held in, whatever the pointer and the keys do: how
/// the kit's page (`ui::kit::page`) shows every state at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pose {
    Rest,
    Hovered,
    Pressed,
    Focused,
}

thread_local! {
    static POSE: std::cell::Cell<Option<Pose>> = const { std::cell::Cell::new(None) };
}

/// Hold what is drawn while the guard lives in `p`.
pub(crate) fn pose(p: Option<Pose>) -> impl Drop {
    struct Guard(Option<Pose>);
    impl Drop for Guard {
        fn drop(&mut self) {
            POSE.set(self.0);
        }
    }
    Guard(POSE.replace(p))
}

/// The state what is drawn now is held in, if any.
pub(crate) fn posed() -> Option<Pose> {
    POSE.get()
}

/// crate::theme::Paint a control's surface over `a`..`b` on `dl`: its fill and border.
/// The style alpha fades the face in a disabled block.
/// The hover and press eases from rest to hovered to held (`crate::theme::motion`,
/// keyed by the last item), so a fill and border slide between their
/// states rather than flip.
pub(crate) fn paint_face(dl: &crate::theme::Paint, a: [f32; 2], b: [f32; 2], face: crate::theme::Face, s: crate::theme::Press) {
    paint_face_at_radius(dl, a, b, face, s, crate::theme::CONTROL_R);
}

pub(crate) fn paint_card_face(dl: &crate::theme::Paint, a: [f32; 2], b: [f32; 2], face: crate::theme::Face, s: crate::theme::Press) {
    paint_face_at_radius(dl, a, b, face, s, crate::theme::CONTAINER_R);
}

fn paint_face_at_radius(dl: &crate::theme::Paint, a: [f32; 2], b: [f32; 2], face: crate::theme::Face, s: crate::theme::Press, radius: f32) {
    let (h, p) = crate::theme::motion::item_states(s.hovered, s.held);
    let (fill, border) = crate::theme::eased_face(face, s.selected, h, p);
    if let Some(fill) = fill {
        dl.add_rect(a, b, crate::theme::ink(fill)).rounding(radius).filled(true).build();
    }
    if let Some(border) = border {
        dl.outline(a, b, crate::theme::ink(border));
    }
}

#[cfg(test)]
pub(crate) mod roll {
    use std::cell::RefCell;

    use dear_imgui_rs::sys;

    thread_local! {
        static ROLL: RefCell<Option<Vec<(u32, String)>>> = const { RefCell::new(None) };
        static PAGE: RefCell<String> = const { RefCell::new(String::new()) };
    }

    pub(crate) fn start() {
        ROLL.with(|r| *r.borrow_mut() = Some(Vec::new()));
        PAGE.with_borrow_mut(String::clear);
    }

    pub(crate) fn take() -> Vec<(u32, String)> {
        ROLL.with(|r| r.borrow_mut().take()).unwrap_or_default()
    }

    /// Record the specimen's actual host, including any shell split.
    pub(crate) fn page() {
        if ROLL.with_borrow(Option::is_some) {
            PAGE.with(|page| *page.borrow_mut() = crate::probe::current_window());
        }
    }

    /// Part `id` of the kit's page was drawn. One that is off, held in a
    /// state or [`aside`] is not on Tab's way.
    ///
    /// [`aside`]: super::aside
    pub(in crate::ui::kit) fn call(id: u32, name: &str) {
        if super::ASIDE.get() || crate::ui::kit::touch::posed().is_some() || crate::ui::kit::touch::disabled::off_now().is_some() {
            return;
        }
        ROLL.with_borrow_mut(|roll| {
            let Some(roll) = roll.as_mut().filter(|_| id != 0) else { return };
            // Tab goes round the specimen and its child windows.
            let window = crate::probe::current_window();
            let in_page = PAGE.with_borrow(|page| {
                !page.is_empty()
                    && (window == *page || window.strip_prefix(page.as_str()).is_some_and(|tail| tail.starts_with('/')))
            });
            if in_page {
                roll.push((id, name.to_owned()));
            }
        });
    }

    /// The part that has the ring.
    pub(crate) fn focused() -> u32 {
        // SAFETY: reads the navigation id on the test's own context.
        unsafe { (*sys::igGetCurrentContext()).NavId }
    }

    /// The same once the ring shows: a window that opens has a part in hand
    /// before anyone pressed a key.
    pub(crate) fn ringed() -> u32 {
        // SAFETY: reads the current context's IO on the test's own thread.
        if unsafe { (*sys::igGetIO_Nil()).NavVisible } { focused() } else { 0 }
    }
}

/// The tallest control whose line [`control_baseline`] sets: a control,
/// not a card or a tile.
const BASELINE_MAX_H: f32 = theme::CONTROL_H + 2.0;

/// A painted control `h` high gives its line the text baseline a framed
/// widget gives (its label's [`crate::ui::kit::words::text_top`]), so plain text after it on the
/// same line sits on the control's text line instead of at its top
/// (design-standards.md, "Geometry", Baseline). An invisible button sets
/// none of its own. Taller items (cards, tiles) leave the line as it is.
fn control_baseline(ui: &Ui, h: f32) {
    if h > BASELINE_MAX_H {
        return;
    }
    let offset = ((h - ui.text_line_height()) * 0.5).round().max(0.0);
    // SAFETY: the current window on the UI thread inside a frame (`ui`
    // borrows it); null outside a window. Writes the line state the item
    // just submitted left for a `same_line` after it.
    unsafe {
        let window = dear_imgui_rs::sys::igGetCurrentWindow();
        if !window.is_null() {
            let dc = &mut (*window).DC;
            dc.PrevLineTextBaseOffset = dc.PrevLineTextBaseOffset.max(offset);
        }
    }
}

/// A button hit target with no painted face, following the label's Dear ImGui ID rules.
pub(crate) fn press_box(ui: &Ui, label: &str, size: [f32; 2]) -> (bool, bool, bool) {
    press_box_reaching(ui, label, size, 0.0)
}

/// [`press_box`] for one row of a stack (a tree row, a menu row): its hit
/// box reaches down over the item spacing to the next row, so rows tile
/// with no dead pixels and the hover never drops out between them. The
/// rows keep their pitch (`size[1]` plus the spacing) and their baseline.
pub(crate) fn row_press_box(ui: &Ui, label: &str, size: [f32; 2]) -> (bool, bool, bool) {
    // SAFETY: reads the current context's style on the UI thread.
    let gap = unsafe { (*dear_imgui_rs::sys::igGetStyle()).ItemSpacing.y }.max(0.0);
    press_box_reaching(ui, label, size, gap)
}

fn press_box_reaching(ui: &Ui, label: &str, size: [f32; 2], below: f32) -> (bool, bool, bool) {
    let box_size = [size[0].max(1.0), (size[1] + below).max(1.0)];
    if below > 0.0 {
        // SAFETY: reads the current context's style on the UI thread.
        let x = unsafe { (*dear_imgui_rs::sys::igGetStyle()).ItemSpacing.x };
        theme::push_padding(dear_imgui_rs::sys::ImGuiStyleVar_ItemSpacing, [x, 0.0]);
    }
    let clicked = ui.invisible_button_flags(label, box_size, dear_imgui_rs::ButtonFlags::ENABLE_NAV);
    if below > 0.0 {
        theme::pop_vars(1);
    }
    #[cfg(feature = "native")]
    crate::probe::label_last_item(label);
    control_baseline(ui, size[1]);
    // Inside an `off` scope the reason is this control's tooltip.
    crate::ui::kit::tips::drawn(label);
    crate::ui::kit::touch::disabled::off_tip(ui);
    if clicked && posed().is_none() {
        note_press(ui, super::popup_anchor::last_item_rect(ui));
    }
    let hovered = ui.is_item_hovered();
    // A disabled control is never hovered, so it keeps the arrow.
    if hovered {
        ui.set_mouse_cursor(Some(MouseCursor::Hand));
    }
    match crate::ui::kit::touch::posed() {
        None => (clicked, hovered, ui.is_item_active()),
        Some(p) => (false, matches!(p, crate::ui::kit::touch::Pose::Hovered | crate::ui::kit::touch::Pose::Pressed), p == crate::ui::kit::touch::Pose::Pressed),
    }
}
