//! What the pointer and the keys do to a part this frame, in one place, so
//! every part has the same states: at rest, under the pointer, held,
//! focused by the keyboard, off and busy. Selected and changed are the
//! part's own.

use std::cell::{Cell, RefCell};

use dear_imgui_rs::{ItemFlags, Key, MouseButton, StyleStackToken, StyleVar, Ui, WindowFlags, sys};

use super::tips::{self, Tip};
use super::tokens as t;
use crate::theme::{self, Paint, motion};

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

thread_local! {
    /// The window whose parts are measured, by where it lies, and where
    /// each part of it ends so far.
    static ENDS: RefCell<Option<([f32; 2], Vec<f32>)>> = const { RefCell::new(None) };
}

/// Where each part `draw` draws in this window ends, left to right, drawn
/// in full or not.
pub(super) fn ends_of(ui: &Ui, draw: impl FnOnce()) -> Vec<f32> {
    let before = ENDS.replace(Some((ui.window_pos(), Vec::new())));
    draw();
    ENDS.replace(before).map(|(_, ends)| ends).unwrap_or_default()
}

/// An item of `size` at the cursor. `label` is its Dear ImGui label:
/// `word###id`, or `##id` for one with no word. `tip` names it.
pub(crate) fn touch(ui: &Ui, label: &str, size: [f32; 2], tip: &Tip<'_>) -> Touch {
    let (clicked, hovered, held) = theme::press_box(ui, label, size);
    ENDS.with_borrow_mut(|e| {
        if let Some((window, ends)) = e
            && *window == ui.window_pos()
        {
            ends.push(ui.item_rect_max()[0]);
        }
    });
    // SAFETY: reads the last item's id on the UI thread's context.
    let id = unsafe { sys::igGetItemID() };
    let on = Touch {
        clicked,
        pressed: theme::posed().is_none() && ui.is_item_activated() && ui.is_mouse_down(MouseButton::Left),
        hovered,
        held,
        focused: theme::keyboard_focus(ui),
        min: ui.item_rect_min(),
        max: ui.item_rect_max(),
        id,
    };
    tips::offer(ui, tip, on.min, on.max);
    on
}

impl Touch {
    /// A colour eased between its three states.
    pub(crate) fn ease(&self, rest: [f32; 4], hover: [f32; 4], held: [f32; 4]) -> [f32; 4] {
        let (h, p) = motion::item_states(self.hovered, self.held);
        motion::blend(motion::blend(rest, hover, h), held, p)
    }

    /// A key pressed while it has the keyboard. The part owns the key for
    /// as long as it has the ring, so the arrows that move inside it do
    /// not also move the ring on.
    pub(crate) fn key(&self, ui: &Ui, key: Key) -> bool {
        if !self.focused || theme::posed().is_some() {
            return false;
        }
        // SAFETY: names the key's owner on the UI thread's context.
        unsafe { sys::igSetKeyOwner(key as sys::ImGuiKey, self.id, 0) };
        ui.is_key_pressed(key)
    }

    /// Its menu is asked for: a right click on it, or the menu key or
    /// Shift+F10 while it has the keyboard.
    pub(crate) fn asks_menu(&self, ui: &Ui) -> bool {
        let clicked = self.hovered && theme::posed().is_none() && ui.is_mouse_clicked(MouseButton::Right);
        clicked || self.key(ui, Key::Menu) || (ui.io().key_shift() && self.key(ui, Key::F10))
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
        dl.add_rect([a[0] + 1.0, a[1] + 1.0], [b[0] - 1.0, b[1] - 1.0], theme::ink(colour)).thickness(2.0).build();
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
    Busy { _off: theme::off(ui, what), _alpha: alpha, was }
}

/// The scope of [`busy`]. The disabled block ends before its alpha pops.
pub(crate) struct Busy<'ui> {
    _off: theme::Off<'ui>,
    _alpha: Option<StyleStackToken<'ui>>,
    was: bool,
}

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        BUSY.set(self.was);
    }
}

/// `a`..`b` filled.
pub(crate) fn fill(dl: &Paint, a: [f32; 2], b: [f32; 2], colour: [f32; 4]) {
    if colour[3] > 0.0 && b[0] > a[0] && b[1] > a[1] {
        dl.add_rect(a, b, theme::ink(colour)).filled(true).build();
    }
}

/// A one point line just inside `a`..`b`.
pub(crate) fn line(dl: &Paint, a: [f32; 2], b: [f32; 2], colour: [f32; 4]) {
    if colour[3] > 0.0 {
        dl.add_rect([a[0] + 0.5, a[1] + 0.5], [b[0] - 0.5, b[1] - 0.5], theme::ink(colour)).build();
    }
}

/// A bar's gradient over `a`..`b` ([`t::wash`]).
pub(crate) fn wash(dl: &Paint, a: [f32; 2], b: [f32; 2], colour: [f32; 4]) {
    let (top, foot) = t::wash(colour);
    dl.add_rect_down(a, b, theme::ink(top), theme::ink(foot));
}

/// One line of text, centred down a row `h` tall from `y`, cut to `room`
/// with an ellipsis. Answers its width.
#[allow(clippy::too_many_arguments)]
pub(crate) fn text(ui: &Ui, dl: &Paint, x: f32, y: f32, h: f32, room: f32, colour: [f32; 4], words: &str) -> f32 {
    if words.is_empty() || room <= 0.0 {
        return 0.0;
    }
    let shown = theme::fit(ui, words, room);
    dl.add_text([x, theme::text_top(ui, y, h)], theme::ink(colour), &shown);
    ui.calc_text_size(&shown)[0]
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
    match theme::posed() {
        Some(pose) => pose == theme::Pose::Hovered,
        None => ui.is_window_hovered() && ui.is_mouse_hovering_rect(a, b),
    }
}

/// A child window of `size` whose parts are part of the window's own
/// keyboard order: Tab goes in and out of it.
pub(crate) fn scroll(ui: &Ui, id: &str, size: [f32; 2], body: impl FnOnce()) {
    child(ui, id, size, WindowFlags::empty(), body);
}

/// [`scroll`] for a sheet that moves in its own way: no bars, and the
/// wheel is its own.
pub(crate) fn still(ui: &Ui, id: &str, size: [f32; 2], body: impl FnOnce()) {
    child(ui, id, size, WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE, body);
}

fn child(ui: &Ui, id: &str, size: [f32; 2], flags: WindowFlags, body: impl FnOnce()) {
    ui.child_window(id).size(size).child_flags(dear_imgui_rs::ChildFlags::NAV_FLATTENED).flags(flags).build(ui, body);
}

/// The part just drawn shows `shown`, its words cut to fit: what the tests
/// measure is what is on the screen.
pub(crate) fn cut_to(words: &str, shown: &str) {
    #[cfg(feature = "native")]
    if words != shown {
        crate::probe::shown_last_item(shown);
    }
    #[cfg(not(feature = "native"))]
    let _ = (words, shown);
}

/// The parts drawn in one frame that the keyboard should reach, for the
/// test that walks the kit's page.
#[cfg(test)]
pub(crate) mod roll {
    use std::cell::RefCell;

    use dear_imgui_rs::sys;

    thread_local! {
        static ROLL: RefCell<Option<Vec<(u32, String)>>> = const { RefCell::new(None) };
    }

    pub(crate) fn start() {
        ROLL.with(|r| *r.borrow_mut() = Some(Vec::new()));
    }

    pub(crate) fn take() -> Vec<(u32, String)> {
        ROLL.with(|r| r.borrow_mut().take()).unwrap_or_default()
    }

    /// Part `id` of the kit's page was drawn. One that is off, held in a
    /// state or [`aside`] is not on Tab's way.
    ///
    /// [`aside`]: super::aside
    pub(in crate::ui::kit) fn call(id: u32, name: &str) {
        if super::ASIDE.get() || crate::theme::posed().is_some() || crate::theme::off_now().is_some() {
            return;
        }
        // The window's own bars are not on the page's way either: Tab goes
        // round one window and what lies in it.
        if !crate::probe::current_window().contains("page-body-kit") {
            return;
        }
        ROLL.with(|r| {
            if let Some(roll) = r.borrow_mut().as_mut().filter(|_| id != 0) {
                roll.push((id, name.to_owned()));
            }
        });
    }

    /// The part that has the ring.
    pub(crate) fn focused() -> u32 {
        // SAFETY: reads the navigation id on the test's own context.
        unsafe { (*sys::igGetCurrentContext()).NavId }
    }
}
