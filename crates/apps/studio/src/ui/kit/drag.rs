//! Dragging things from anywhere to anywhere
//! (docs/apps/studio/component-kit.md, "Drag and drop"). A part that can be
//! carried calls [`carry`] after it draws; a place that takes things calls
//! [`land`]. What is carried follows the pointer as a card, with one line
//! that says what a drop would do or why it can't ([`draw`]).

use std::cell::RefCell;

use dear_imgui_rs::{Key, MouseButton, MouseCursor, TextureId, Ui, WindowHoveredFlags, sys};

use super::colour::{Clip, Colour};
use super::icon::{self, Icon};
use super::tokens::{self as t, size, space};
use super::touch::{Touch, fill, line};
use crate::theme;

/// How far a press moves before it is a drag, in points.
const SLOP: f32 = 3.0;
/// How long a drag rests on a closed group or a tab before it opens.
const SPRING: f64 = 0.6;
/// How near a list's edge a drag scrolls it, and how fast at most.
const EDGE: f32 = 24.0;
const EDGE_SPEED: f32 = 12.0;

/// What is carried.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Cargo {
    /// A tag, by its path and its class (`vehi`).
    Tag { path: String, class: String },
    /// A thing of the open level, by its address.
    Thing(String),
    /// A structure of the player's own pack, by its key.
    Structure(String),
    Colour(Colour),
    /// A gradient, for another's field.
    Gradient(Clip),
    /// A property's value: which property, and the value as text.
    Value { field: String, text: String },
    /// A document's tab, a pane, a list's entry: `of` says which strip,
    /// dock or list it belongs to.
    Entry { of: String, key: String },
}

/// A thing carried, and its card.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Carried {
    pub what: Cargo,
    pub name: String,
    pub icon: Icon,
    pub picture: Option<TextureId>,
    /// How many things go along.
    pub count: usize,
}

struct Live {
    carried: Carried,
    /// What a drop here does, or why it can't.
    said: Option<Result<String, String>>,
    /// The place the pointer rests on, and since when.
    rest: Option<(u32, f64)>,
}

thread_local! {
    static LIVE: RefCell<Option<Live>> = const { RefCell::new(None) };
    /// Escape put a drag back, and the button is still down.
    static ENDED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The part just drawn can be carried: past [`SLOP`] points a press on it
/// picks up what `make` says.
pub(crate) fn carry(ui: &Ui, on: &Touch, make: impl FnOnce() -> Carried) {
    let past = || {
        let [x, y] = ui.mouse_drag_delta_with_threshold(MouseButton::Left, 0.0);
        x.hypot(y) > SLOP
    };
    if on.held && theme::posed().is_none() && !carrying() && !ENDED.get() && past() {
        LIVE.with(|l| *l.borrow_mut() = Some(Live { carried: make(), said: None, rest: None }));
    }
}

/// What is carried, out of the way of parts that are only seen
/// ([`super::keys::seen`]), until [`pick_up`].
pub(super) struct Down(Option<Live>);

pub(super) fn set_down() -> Down {
    Down(LIVE.with(|l| l.borrow_mut().take()))
}

pub(super) fn pick_up(down: Down) {
    LIVE.with(|l| *l.borrow_mut() = down.0);
}

/// Whether something is carried.
pub(crate) fn carrying() -> bool {
    LIVE.with(|l| l.borrow().is_some())
}

/// Whether an entry of `of` is carried.
pub(crate) fn carries(of: &str) -> bool {
    LIVE.with(|l| l.borrow().as_ref().is_some_and(|v| matches!(&v.carried.what, Cargo::Entry { of: from, .. } if from == of)))
}

/// Whether the drop copies instead of moving.
pub(crate) fn copies(ui: &Ui) -> bool {
    ui.io().key_alt() || ui.io().key_ctrl()
}

/// Escape belongs to the drag before the page, its panes or a drop
/// target see the press. The button may be released in this very frame.
pub(super) fn begin(ui: &Ui) {
    if !ui.is_key_pressed_with_repeat(Key::Escape, false) {
        return;
    }
    let payload = crate::ui::interact::cancel_drag();
    if !payload && !carrying() {
        return;
    }
    LIVE.with(|l| *l.borrow_mut() = None);
    ENDED.set(true);
    // SAFETY: the UI thread's active frame, before drawing any source
    // or target. Forget the held button so release cannot click the row.
    unsafe {
        if payload {
            sys::igClearDragDrop();
        }
        sys::igClearActiveID();
        sys::igSetKeyOwner(Key::Escape as sys::ImGuiKey, 1, sys::ImGuiInputFlags_LockUntilRelease as sys::ImGuiInputFlags);
    }
}

fn say(said: Result<String, String>) {
    LIVE.with(|l| {
        if let Some(live) = l.borrow_mut().as_mut() {
            live.said = Some(said);
        }
    });
}

/// `a`..`b` of the window being drawn takes things. `takes` says what a
/// drop does (`Use as model`) or why it can't, and `None` leaves the place
/// as if it were not there. The thing dropped on it this frame.
pub(crate) fn land(ui: &Ui, a: [f32; 2], b: [f32; 2], takes: impl FnOnce(&Carried) -> Option<Result<String, String>>) -> Option<Carried> {
    if !carrying() || !ui.is_mouse_hovering_rect(a, b) {
        return None;
    }
    let answer = LIVE.with(|l| l.borrow().as_ref().and_then(|live| takes(&live.carried)))?;
    let ok = answer.is_ok();
    say(answer);
    if !ok {
        return None;
    }
    let dl = theme::paint();
    dl.add_rect([a[0] + 1.0, a[1] + 1.0], [b[0] - 1.0, b[1] - 1.0], t::ACCENT_HOVER).thickness(2.0).build();
    ui.is_mouse_released(MouseButton::Left).then(taken).flatten()
}

fn taken() -> Option<Carried> {
    LIVE.with(|l| l.borrow_mut().take()).map(|live| live.carried)
}

/// Rows from `a` to `b`, each `row` tall: a line shows between two of them
/// where a drop lands. The place it was dropped at, counting from 0.
pub(crate) fn land_between(ui: &Ui, a: [f32; 2], b: [f32; 2], row: f32, takes: impl FnOnce(&Carried) -> Option<Result<String, String>>) -> Option<(usize, Carried)> {
    if !carrying() || !ui.is_mouse_hovering_rect(a, b) {
        return None;
    }
    let answer = LIVE.with(|l| l.borrow().as_ref().and_then(|live| takes(&live.carried)))?;
    let ok = answer.is_ok();
    say(answer);
    if !ok {
        return None;
    }
    let slot = slot(ui.io().mouse_pos()[1] - a[1], row, ((b[1] - a[1]) / row).round() as usize);
    let y = a[1] + slot as f32 * row;
    fill(&theme::paint(), [a[0], y - 1.0], [b[0], y + 1.0], t::ACCENT_HOVER);
    if !ui.is_mouse_released(MouseButton::Left) {
        return None;
    }
    taken().map(|c| (slot, c))
}

/// A row of parts from `a` to `b`, with a gap at each of `stops` along it: a
/// line shows at the gap nearest the pointer. The gap it was dropped at.
pub(crate) fn land_along(ui: &Ui, a: [f32; 2], b: [f32; 2], stops: &[f32], takes: impl FnOnce(&Carried, usize) -> Option<Result<String, String>>) -> Option<(usize, Carried)> {
    if !carrying() || !ui.is_mouse_hovering_rect(a, b) {
        return None;
    }
    let slot = nearest(ui.io().mouse_pos()[0], stops)?;
    let answer = LIVE.with(|l| l.borrow().as_ref().and_then(|live| takes(&live.carried, slot)))?;
    let ok = answer.is_ok();
    say(answer);
    if !ok {
        return None;
    }
    fill(&theme::paint(), [stops[slot] - 1.0, a[1]], [stops[slot] + 1.0, b[1]], t::ON_SELECTED);
    if !ui.is_mouse_released(MouseButton::Left) {
        return None;
    }
    taken().map(|c| (slot, c))
}

/// Which of `stops` is nearest `x`.
fn nearest(x: f32, stops: &[f32]) -> Option<usize> {
    (0..stops.len()).min_by(|&i, &j| (stops[i] - x).abs().total_cmp(&(stops[j] - x).abs()))
}

/// The gap between rows nearest `y`, of a list of `rows`.
fn slot(y: f32, row: f32, rows: usize) -> usize {
    ((y / row).round().max(0.0) as usize).min(rows)
}

/// Whether a drag has rested on the part just drawn long enough to open it.
pub(crate) fn sprung(ui: &Ui, on: &Touch) -> bool {
    if !carrying() || !ui.is_mouse_hovering_rect(on.min, on.max) {
        return false;
    }
    let now = ui.time();
    LIVE.with(|l| {
        let mut l = l.borrow_mut();
        let Some(live) = l.as_mut() else { return false };
        let since = live.rest.filter(|(id, _)| *id == on.id).map_or(now, |(_, at)| at);
        live.rest = Some((on.id, since));
        crate::perf::keep_drawing("drag");
        now - since >= SPRING
    })
}

/// Scroll the window being drawn while a drag is near its top or its foot.
pub(crate) fn scroll_near_edge(ui: &Ui) {
    if !carrying() || !ui.is_window_hovered_with_flags(WindowHoveredFlags::ALLOW_WHEN_BLOCKED_BY_ACTIVE_ITEM) {
        return;
    }
    let (top, h) = (ui.window_pos()[1], ui.window_size()[1]);
    let by = edge_speed(ui.io().mouse_pos()[1] - top, h);
    let next = (ui.scroll_y() + by).clamp(0.0, ui.scroll_max_y().max(0.0));
    if next != ui.scroll_y() {
        ui.set_scroll_y(next);
        crate::perf::keep_drawing("drag");
    }
}

fn edge_speed(y: f32, h: f32) -> f32 {
    let into = |d: f32| ((EDGE - d) / EDGE).clamp(0.0, 1.0) * EDGE_SPEED;
    into(h - y) - into(y)
}

/// The card at the pointer, and the end of a drag let go over nothing.
/// Called after the frame's last window.
pub(super) fn draw(ui: &Ui) {
    if ui.is_key_pressed(Key::Escape) && carrying() {
        ENDED.set(true);
    } else if !ui.is_mouse_down(MouseButton::Left) {
        ENDED.set(false);
    }
    if ui.is_key_pressed(Key::Escape) || !(ui.is_mouse_down(MouseButton::Left) || ui.is_mouse_released(MouseButton::Left)) {
        LIVE.with(|l| *l.borrow_mut() = None);
    }
    let Some((carried, said)) = LIVE.with(|l| l.borrow_mut().as_mut().map(|v| (v.carried.clone(), v.said.take()))) else {
        return;
    };
    if ui.is_mouse_released(MouseButton::Left) {
        LIVE.with(|l| *l.borrow_mut() = None);
        return;
    }
    if matches!(said, Some(Err(_))) {
        ui.set_mouse_cursor(Some(MouseCursor::NotAllowed));
    }
    let copies = copies(ui);
    let mut flags = dear_imgui_rs::WindowFlags::empty();
    flags |= dear_imgui_rs::WindowFlags::NO_DECORATION | dear_imgui_rs::WindowFlags::NO_INPUTS;
    flags |= dear_imgui_rs::WindowFlags::ALWAYS_AUTO_RESIZE | dear_imgui_rs::WindowFlags::NO_SAVED_SETTINGS;
    let [x, y] = ui.io().mouse_pos();
    let style = theme::popup_style(ui);
    ui.window("##kit-carried")
        .flags(flags)
        .position([x + 14.0, y + 10.0], dear_imgui_rs::Condition::Always)
        .build(|| card(ui, &carried, said.as_ref(), copies));
    drop(style);
}

/// The card: its picture or icon, its name, its count, and what a drop does.
fn card(ui: &Ui, carried: &Carried, said: Option<&Result<String, String>>, copies: bool) {
    const PICTURE: [f32; 2] = [52.0, 32.0];
    let [x, y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    let (side, h) = if carried.picture.is_some() { (PICTURE[0], PICTURE[1]) } else { (size::ICON, size::ROW) };
    match carried.picture {
        Some(picture) => {
            fill(&dl, [x, y], [x + side, y + h], t::WELL);
            ui.get_window_draw_list().add_image(picture, [x, y], [x + side, y + h], [0.0; 2], [1.0; 2], [1.0; 4]);
            line(&dl, [x, y], [x + side, y + h], t::LINE);
        }
        None => icon::draw(ui, carried.icon, [x, y + 1.0]),
    }
    if copies {
        icon::draw_at(ui, Icon::Add, [x + side - 8.0, y + h - 9.0], 10.0, 1.0);
    }
    ui.dummy([side, h]);
    ui.same_line_with_spacing(0.0, space::EDGE);
    ui.group(|| {
        let _tight = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([space::ICON, 1.0]));
        ui.text_colored(t::TEXT, &carried.name);
        if carried.count > 1 {
            ui.same_line();
            ui.text_colored(t::LINK, format!("and {} more", carried.count - 1));
        }
        match said {
            Some(Ok(does)) => ui.text_colored(t::LABEL, does),
            Some(Err(why)) => ui.text_colored(t::WARN, why),
            None => {}
        }
    });
}

/// The card drawn in place, for the kit's page.
pub(crate) fn specimen(ui: &Ui, carried: &Carried, said: &Result<String, String>, copies: bool) {
    super::menu::popup_face(ui, || card(ui, carried, Some(said), copies));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drop_lands_between_the_nearest_rows() {
        assert_eq!([0.0, 8.0, 10.0, 27.0, 500.0].map(|y| slot(y, 18.0, 4)), [0, 0, 1, 2, 4]);
    }

    #[test]
    fn a_drop_along_a_row_lands_at_the_nearest_gap() {
        let stops = [0.0, 100.0, 140.0];
        assert_eq!([-20.0, 49.0, 51.0, 121.0, 900.0].map(|x| nearest(x, &stops)), [Some(0), Some(0), Some(1), Some(2), Some(2)]);
        assert_eq!(nearest(10.0, &[]), None);
    }

    #[test]
    fn a_list_scrolls_only_near_its_edges() {
        assert_eq!(edge_speed(100.0, 200.0), 0.0);
        assert!(edge_speed(2.0, 200.0) < 0.0);
        assert!(edge_speed(199.0, 200.0) > 0.0);
    }
}
