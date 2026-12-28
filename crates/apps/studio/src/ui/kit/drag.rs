//! Dragging things from anywhere to anywhere
//! (docs/apps/studio/component-kit.md, "Drag and drop"). A part that can be
//! carried calls [`carry`] after it draws; a place that takes things calls
//! [`land`]. What is carried follows the pointer as a card, with one line
//! that says what a drop would do or why it can't ([`draw`]).

use std::cell::RefCell;

use dear_imgui_rs::{Condition, Key, MouseButton, MouseCursor, StyleVar, TextureId, Ui, WindowFlags, WindowHoveredFlags, sys};

use super::bar;
use super::colour::{Clip, Colour};
use super::icon::{self, Icon};
use super::tokens::{self as t, size, space};
use super::touch::{Touch, fill, line, mid};
use crate::theme;

/// How far a press moves before it is a drag, in points.
const SLOP: f32 = 3.0;
/// How long a drag rests on a closed group or a tab before it opens.
const SPRING: f64 = 0.6;
/// How near a list's edge a drag scrolls it, and how fast at most.
const EDGE: f32 = 24.0;
const EDGE_SPEED: f32 = 12.0;
const CARD_INSET: f32 = 5.0;
const CARD_GAP: f32 = 8.0;
/// The card's picture, and its two lines.
const PICTURE: [f32; 2] = [56.0, 40.0];
const NAME_H: f32 = 16.0;
const ANSWER_H: f32 = 14.0;
/// How far a card over a picture stands above what it is of.
const LIFT: f32 = 60.0;

/// What is carried.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Cargo {
    /// A tag, by its path and its class (`vehi`).
    Tag { path: String, class: String },
    /// A tag field looking for the tag at its destination.
    Link(crate::app::interact::LinkField),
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
    /// An icon travels at its own aspect ratio, in a single line on a plate.
    icon_size: Option<[f32; 2]>,
    /// What a drop here does, or why it can't.
    said: Option<Result<String, String>>,
    /// The place the pointer rests on, and since when.
    rest: Option<(u32, f64)>,
    /// The centre of a link handle, at the start of the drag.
    wire: Option<[f32; 2]>,
}

thread_local! {
    static LIVE: RefCell<Option<Live>> = const { RefCell::new(None) };
    /// Escape put a drag back, and the button is still down.
    static ENDED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The part just drawn can be carried: past [`SLOP`] points a press on it
/// picks up what `make` says.
pub(crate) fn carry(ui: &Ui, on: &Touch, make: impl FnOnce() -> Carried) {
    start(ui, on, None, make);
}

pub(crate) fn carry_icon(ui: &Ui, on: &Touch, size: [f32; 2], make: impl FnOnce() -> Carried) {
    start(ui, on, Some(size), make);
}

fn start(ui: &Ui, on: &Touch, icon_size: Option<[f32; 2]>, make: impl FnOnce() -> Carried) {
    let past = || {
        let [x, y] = ui.mouse_drag_delta_with_threshold(MouseButton::Left, 0.0);
        x.hypot(y) > SLOP
    };
    if on.held && crate::ui::kit::touch::posed().is_none() && !carrying() && !ENDED.get() && past() {
        let carried = make();
        let wire = matches!(carried.what, Cargo::Link(_)).then(|| {
            std::array::from_fn(|i| (on.min[i] + on.max[i]) * 0.5)
        });
        LIVE.with(|l| *l.borrow_mut() = Some(Live { carried, icon_size, said: None, rest: None, wire }));
    }
}

/// Whether a link handle is being dragged.
pub(crate) fn linking() -> bool {
    LIVE.with_borrow(|live| live.as_ref().is_some_and(|v| v.wire.is_some()))
}

pub(crate) fn link_source() -> Option<crate::app::interact::LinkField> {
    LIVE.with_borrow(|live| match &live.as_ref()?.carried.what {
        Cargo::Link(from) => Some(from.clone()),
        _ => None,
    })
}

/// A folder that contains compatible destinations opens while the drag
/// rests on it. It keeps carrying the link when the folder opens.
pub(crate) fn link_branch(ui: &Ui, at: &Touch, fits: usize) -> bool {
    if fits > 0 {
        theme::paint().add_rect(at.min, at.max, theme::ink(t::GOLD)).build();
    }
    if ui.is_mouse_hovering_rect(at.min, at.max)
        && ui.is_window_hovered_with_flags(WindowHoveredFlags::ALLOW_WHEN_BLOCKED_BY_ACTIVE_ITEM)
    {
        if fits == 0 {
            say(Err("Nothing in this folder fits the field".into()));
        } else {
            say(Ok("Hold here to open the folder".into()));
            return sprung(ui, at);
        }
    }
    false
}

/// A link target lights whenever it fits. Under the pointer the card
/// names the operation or gives the refusal.
pub(crate) fn link_target(
    ui: &Ui,
    a: [f32; 2],
    b: [f32; 2],
    check: impl FnOnce(&crate::app::interact::LinkField) -> Result<String, String>,
) -> Option<crate::app::interact::LinkField> {
    let Cargo::Link(field) = marked_target(ui, a, b, |cargo| {
        let Cargo::Link(field) = cargo else { return None };
        Some(check(field))
    })? else { return None };
    Some(field)
}

/// A reference that receives a tag from its name or Library row.
pub(crate) fn tag_link_target(
    ui: &Ui, a: [f32; 2], b: [f32; 2],
    check: impl FnOnce(&str, &str) -> Result<String, String>,
) -> Option<(String, String)> {
    let Cargo::Tag { path, class } = marked_target(ui, a, b, |cargo| {
        let Cargo::Tag { path, class } = cargo else { return None };
        Some(check(class, path))
    })? else { return None };
    Some((class, path))
}

fn marked_target(
    ui: &Ui, a: [f32; 2], b: [f32; 2],
    check: impl FnOnce(&Cargo) -> Option<Result<String, String>>,
) -> Option<Cargo> {
    let answer = LIVE.with_borrow(|live| check(&live.as_ref()?.carried.what))?;
    let over = ui.is_mouse_hovering_rect(a, b)
        && ui.is_window_hovered_with_flags(WindowHoveredFlags::ALLOW_WHEN_BLOCKED_BY_ACTIVE_ITEM);
    if answer.is_ok() {
        let ink = theme::ink(t::GOLD);
        theme::paint().add_rect(a, b, ink).thickness(if over { 2.0 } else { 1.0 }).build();
    }
    if !over {
        return None;
    }
    let valid = answer.is_ok();
    say(answer);
    (valid && ui.is_mouse_released(MouseButton::Left)).then(taken).flatten().map(|c| c.what)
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
    }
    crate::ui::interact::consume_escape();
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
    // Icon drops have a more precise outline at the destination.
    if !LIVE.with_borrow(|live| live.as_ref().is_some_and(|v| v.icon_size.is_some())) {
        dl.add_rect([a[0] + 1.0, a[1] + 1.0], [b[0] - 1.0, b[1] - 1.0], crate::theme::ink(t::ACCENT_HOVER)).thickness(2.0).build();
    }
    ui.is_mouse_released(MouseButton::Left).then(taken).flatten()
}

fn taken() -> Option<Carried> {
    LIVE.with(|l| l.borrow_mut().take()).map(|live| live.carried)
}

/// The answer under a native drag target. The ring is over any child
/// windows and uses the same item bounds as Dear ImGui's target.
pub(crate) fn target_feedback(ui: &Ui, answer: &Result<String, String>) {
    let (colour, words) = match answer {
        Ok(words) => (t::OK, std::borrow::Cow::Borrowed(words.as_str())),
        Err(why) => (t::ERROR, std::borrow::Cow::Owned(format!("{} {why}", theme::icon::ALERT))),
    };
    {
        let dl = ui.get_foreground_draw_list();
        dl.add_rect(ui.item_rect_min(), ui.item_rect_max(), theme::ink(colour)).thickness(2.0).build();
    }
    crate::ui::kit::tips::now(ui, words);
}

/// The window's drop area while the host is carrying files over it.
pub(crate) fn files_feedback(ui: &Ui, words: &str) {
    let size = ui.io().display_size();
    let w = ui.calc_text_size(words)[0];
    let at = [(size[0] - w) * 0.5, size[1] - (size::toolbar() + 20.0)];
    let pad = space::edge() + 2.0;
    let dl = ui.get_foreground_draw_list();
    dl.add_rect([3.0; 2], size.map(|p| p - 3.0), theme::look_colour(t::ACCENT)).thickness(3.0).build();
    dl.add_rect([at[0] - pad, at[1] - 6.0], [at[0] + w + pad, at[1] + size::row() + 4.0], theme::look_colour(t::WINDOW)).filled(true).build();
    dl.add_text(at, theme::look_colour(t::TEXT), words);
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
    fill(&theme::paint(), [a[0], y - 1.0], [b[0], y + 1.0], t::LINK);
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
    fill(&theme::paint(), [stops[slot] - 1.0, a[1]], [stops[slot] + 1.0, b[1]], t::LINK);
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
    let Some((carried, said, icon_size, wire)) = LIVE.with_borrow_mut(|v| v.as_mut().map(|v| (v.carried.clone(), v.said.take(), v.icon_size, v.wire))) else {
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
    let flags = WindowFlags::NO_DECORATION | WindowFlags::NO_INPUTS | WindowFlags::NO_BACKGROUND
        | WindowFlags::ALWAYS_AUTO_RESIZE | WindowFlags::NO_SAVED_SETTINGS | WindowFlags::NO_DOCKING;
    let [x, y] = ui.io().mouse_pos();
    if let Some(from) = wire {
        draw_wire(ui, from, [x, y]);
    }
    let pad = if icon_size.is_some() { [space::EDGE, (size::TOOL - size::ROW) * 0.5] } else { [CARD_INSET; 2] };
    let _pad = ui.push_style_var(StyleVar::WindowPadding(pad));
    ui.window("##kit-carried")
        .flags(flags)
        .position([x + 14.0, y + 10.0], Condition::Always)
        .build(|| {
            let a = ui.window_pos();
            let [w, h] = ui.window_size();
            {
                let dl = ui.get_window_draw_list();
                let _clip = dl.push_clip_rect_full_screen();
                super::touch::plate(&theme::paint(), a, [a[0] + w, a[1] + h]);
            }
            if let Some(pixels) = icon_size {
                chip(ui, &carried, pixels, said.as_ref());
            } else {
                card(ui, &carried, said.as_ref(), copies);
            }
        });
}

fn draw_wire(ui: &Ui, from: [f32; 2], to: [f32; 2]) {
    let draw = ui.get_foreground_draw_list();
    let bend = ((to[0] - from[0]).abs() * 0.45).clamp(28.0, 170.0);
    let curve: Vec<_> = (0..=24).map(|i| {
        let t = i as f32 / 24.0;
        let u = 1.0 - t;
        [
            u.powi(3) * from[0] + 3.0 * u * u * t * (from[0] + bend)
                + 3.0 * u * t * t * (to[0] + bend) + t.powi(3) * to[0],
            from[1] + t * t * (3.0 - 2.0 * t) * (to[1] - from[1]),
        ]
    }).collect();
    let gold = theme::ink(t::GOLD);
    draw.add_polyline(curve.clone(), theme::ink(t::WINDOW)).thickness(4.0).build();
    draw.add_polyline(curve, gold).thickness(1.75).build();
    draw.add_circle(from, 4.0, gold).filled(true).build();
    draw.add_circle(to, 3.5, gold).filled(true).build();
}

fn chip(ui: &Ui, carried: &Carried, pixels: [f32; 2], said: Option<&Result<String, String>>) {
    let [x, y] = ui.cursor_screen_pos();
    let side = size::ROW;
    if let Some(texture) = carried.picture {
        icon::fitted(ui, texture, pixels, [side; 2]);
    } else {
        icon::draw_at(ui, carried.icon, [x, y], side, 1.0);
    }
    let dl = theme::paint();
    let mut width = side + bar::CHIP_GAP;
    let mut part = |words: &str, ink| {
        let top = super::words::text_top(ui, y, side);
        dl.add_text([x + width, top], theme::ink(ink), words);
        width += ui.calc_text_size(words)[0].ceil() + bar::CHIP_GAP;
    };
    {
        let _bold = super::words::push_bold(ui);
        part(&carried.name, t::TEXT);
    }
    match said {
        Some(Ok(does)) => part(does, t::OK),
        Some(Err(why)) => part(why, t::ERROR),
        None => {}
    }
    ui.dummy([width - bar::CHIP_GAP, side]);
}

/// The card: its picture or icon, its name, its count, and what a drop does.
fn card(ui: &Ui, carried: &Carried, said: Option<&Result<String, String>>, copies: bool) {
    let words_h = NAME_H + if said.is_some() { ANSWER_H } else { 0.0 };
    let [x, y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    let (side, h) = if carried.picture.is_some() { (PICTURE[0], PICTURE[1]) } else { (size::ICON, words_h.max(size::ICON)) };
    match carried.picture {
        Some(picture) => {
            fill(&dl, [x, y], [x + side, y + h], t::WELL);
            ui.get_window_draw_list().add_image(picture, [x, y], [x + side, y + h], [0.0; 2], [1.0; 2], theme::IMAGE);
            line(&dl, [x, y], [x + side, y + h], t::LINE);
        }
        None => icon::draw(ui, carried.icon, [x, mid(y, h, size::ICON)]),
    }
    if copies {
        icon::draw_at(ui, Icon::Add, [x + side - 8.0, y + h - 9.0], 10.0, 1.0);
    }
    let left = x + side + CARD_GAP;
    let top = mid(y, h, words_h);
    let _size = ui.push_font_with_size(None, 12.0);
    let name_y = crate::ui::kit::words::text_top(ui, top, NAME_H);
    dl.add_text([left, name_y], crate::theme::ink(t::TEXT), &carried.name);
    let mut w = ui.calc_text_size(&carried.name)[0];
    if carried.count > 1 {
        let more = format!("and {} more", carried.count - 1);
        dl.add_text([left + w + 4.0, name_y], crate::theme::ink(t::LINK), &more);
        w += 4.0 + ui.calc_text_size(&more)[0];
    }
    if let Some(answer) = said {
        let (words, ink) = match answer {
            Ok(does) => (does, t::OK),
            Err(why) => (why, t::ERROR),
        };
        let _caption = ui.push_font_with_size(None, 11.0);
        dl.add_text([left, crate::ui::kit::words::text_top(ui, top + NAME_H, ANSWER_H)], crate::theme::ink(ink), words);
        w = w.max(ui.calc_text_size(words)[0]);
    }
    ui.dummy([side + CARD_GAP + w.ceil(), h]);
}

/// The card over a picture, for a thing that goes down at the next press:
/// `words` say so. Its foot stands above `at` and a little to the left, as
/// far as `room` (its top left and its size) lets it.
pub(crate) fn over(ui: &Ui, carried: &Carried, words: &str, at: [f32; 2], room: [f32; 4]) {
    let wide = |text: &str, px: f32| {
        let _size = ui.push_font_with_size(None, px);
        ui.calc_text_size(text)[0]
    };
    let side = if carried.picture.is_some() { PICTURE[0] } else { size::ICON };
    let w = side + CARD_GAP + wide(&carried.name, 12.0).max(wide(words, 11.0)).ceil() + 2.0 * CARD_INSET;
    let h = if carried.picture.is_some() { PICTURE[1] } else { NAME_H + ANSWER_H } + 2.0 * CARD_INSET;
    let x = (at[0] - w * 0.75).min(room[0] + room[2] - w).max(room[0]).round();
    let y = (at[1] - h - LIFT).max(room[1]).round();
    let cursor = ui.cursor_screen_pos();
    super::touch::plate(&theme::paint(), [x, y], [x + w, y + h]);
    ui.set_cursor_screen_pos([x + CARD_INSET, y + CARD_INSET]);
    card(ui, carried, Some(&Ok(words.to_owned())), false);
    ui.set_cursor_screen_pos(cursor);
}

/// The card drawn in place, for the kit's page.
pub(crate) fn specimen(ui: &Ui, carried: &Carried, said: &Result<String, String>, copies: bool) {
    bar::surface_sample(ui, CARD_INSET, || card(ui, carried, Some(said), copies), |a, b| {
        super::touch::plate(&theme::paint(), a, b);
    });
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
