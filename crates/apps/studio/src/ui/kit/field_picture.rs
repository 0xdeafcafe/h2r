//! The pictures a tag's numbers open (docs/apps/studio/field-pictures.md):
//! a range on a bar, an angle as a cone, a chance, a list's weights, the
//! times of one thing on one line, and a point, a circle and a box over a
//! model. Which picture a field has, and the maths of its handles, is the
//! `field-pictures` crate's.
//!
//! Each draws in the area it is given and answers the new numbers while a
//! handle is dragged or moved with the arrows. The caller writes them and
//! ends its undo step when [`Asked::done`] says so.

use std::cell::Cell;

use dear_imgui_rs::{Key, MouseButton, MouseCursor, TextureId, Ui};
use field_pictures::bars::{self, Bar};
use field_pictures::cone::{Wedge, half_width};
use field_pictures::{shares, solid, times};

use super::layout::{Area, Pad};
use super::steer::Lens;
use super::tips::Tip;
use super::tokens::{self as t, size, space};
use super::touch::{Touch, fill, line, text, touch};
use crate::theme::{self, AXES, Paint};

type V2 = [f32; 2];
type V3 = [f32; 3];

const HANDLE: f32 = 6.0;
/// How big a handle is to the pointer.
const REACH: f32 = 16.0;
const BAR: f32 = 8.0;
const FAT: f32 = 26.0;
const LINE: f32 = 18.0;
const FINER: f32 = 0.1;

/// The colours of the parts of one picture, in order.
const PARTS: [[f32; 4]; 6] = [t::ink::PICTURE, t::ink::PERSON, t::ink::LIGHT, t::ink::SOUND, t::ink::THING, t::ink::PARTICLE];

/// What a picture asks for this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Asked<T> {
    pub to: Option<T>,
    /// A drag was let go, or a key was pressed: one step of undo ends.
    pub done: bool,
    /// A handle is held: what is under it stays as it is.
    pub held: bool,
}

impl<T> Default for Asked<T> {
    fn default() -> Self {
        Self { to: None, done: false, held: false }
    }
}

thread_local! {
    /// The handle held, by its id, and the scale its picture had when it
    /// was taken: a bar does not grow under a drag.
    static HELD: Cell<Option<(u32, [f32; 2])>> = const { Cell::new(None) };
}

fn live() -> bool {
    super::touch::disabled::off_now().is_none() && super::touch::posed().is_none()
}

/// The scale to draw at: the one at the start of a drag while it lasts.
fn scale(ids: &[u32], now: [f32; 2]) -> [f32; 2] {
    HELD.get().filter(|(id, _)| ids.contains(id)).map_or(now, |(_, at)| at)
}

/// A handle's state, kept between frames: whether it is held, and whether
/// it was let go now.
fn follow(ui: &Ui, on: &Touch, now: [f32; 2]) -> (bool, bool) {
    if !live() {
        return (false, false);
    }
    if on.pressed {
        HELD.set(Some((on.id, now)));
    }
    let mine = HELD.get().is_some_and(|(id, _)| id == on.id);
    if mine && !ui.is_mouse_down(MouseButton::Left) {
        HELD.set(None);
        return (false, true);
    }
    (mine, false)
}

fn finer(ui: &Ui) -> f32 {
    if ui.io().key_shift() { FINER } else { 1.0 }
}

fn steps(ui: &Ui, on: &Touch, down: Key, up: Key) -> f32 {
    if !live() {
        return 0.0;
    }
    let one = f32::from(u8::from(on.key(ui, up))) - f32::from(u8::from(on.key(ui, down)));
    if ui.io().key_shift() { one * 10.0 } else { one }
}

/// The well a picture is drawn in, with the edge of an open one.
fn well(dl: &Paint, area: Area) {
    let (a, b) = area.corners();
    fill(dl, a, b, theme::WELL);
    line(dl, a, b, t::ACCENT);
}

/// A handle's item, its middle at `at`.
fn grip(ui: &Ui, id: &str, at: V2, tip: Tip<'_>) -> Touch {
    ui.set_cursor_screen_pos(at.map(|v| (v - REACH * 0.5).floor()));
    touch(ui, &format!("##{id}"), [REACH; 2], &tip)
}

fn knob(dl: &Paint, at: V2, hot: bool, filled: bool) {
    dl.add_circle(at, HANDLE, theme::ink(if filled { t::ACCENT } else { theme::WELL })).build();
    dl.add_circle(at, HANDLE, theme::ink(if hot { theme::TEXT } else { theme::ACCENT_BRIGHT })).filled(false).thickness(2.0).build();
}

fn square(dl: &Paint, at: V2, hot: bool) {
    let (a, b) = (at.map(|v| v - 4.0), at.map(|v| v + 4.0));
    fill(dl, a, b, if hot { t::ACCENT } else { theme::WELL });
    line(dl, a, b, if hot { theme::TEXT } else { theme::ACCENT_BRIGHT });
}

/// Words with their middle at `x`, inside `area`.
fn middle(ui: &Ui, dl: &Paint, area: Area, x: f32, y: f32, ink: [f32; 4], words: &str) {
    let ([left, _], [right, _]) = area.corners();
    let w = ui.calc_text_size(words)[0];
    let from = (x - w * 0.5).clamp(left, (right - w).max(left));
    text(ui, dl, from, y, LINE, right - from, ink, words);
}

fn short(v: f32) -> String {
    let words = format!("{v:.2}");
    if words.contains('.') { words.trim_end_matches('0').trim_end_matches('.').to_owned() } else { words }
}

/// The thin track of a range at the foot of its row's boxes.
pub(crate) fn track(area: Area, [lo, hi]: V2, bar: Bar) {
    let dl = theme::paint();
    let ([x0, _], [x1, y1]) = area.corners();
    let to = |v: f32| x0 + (x1 - x0) * bar.at(v);
    fill(&dl, [x0, y1 - 2.0], [x1, y1], theme::RULE);
    fill(&dl, [to(lo), y1 - 3.0], [to(hi), y1], theme::ACCENT_BRIGHT);
    for v in [lo, hi] {
        fill(&dl, [to(v) - 2.0, y1 - 5.0], [to(v) + 2.0, y1], theme::ACCENT_BRIGHT);
    }
}

/// Two ends on one bar, and the numbers over them.
pub(crate) fn range(ui: &Ui, id: &str, area: Area, ends: V2, bar: Bar, unit: &str) -> Asked<V2> {
    let mut out = Asked::default();
    area.draw(ui, |area| {
        let dl = theme::paint();
        well(&dl, area);
        let inner = area.pad(Pad::sides(size::TOOL, 0.0));
        let ([x0, top], [x1, foot]) = inner.corners();
        let y = ((top + foot) * 0.5).round();
        ui.set_cursor_screen_pos([x0 - HANDLE, y - REACH * 0.5]);
        let shown = format!("{} to {}{unit}", short(ends[0]), short(ends[1]));
        let tip = Tip::new("Range", "Drag either end. Up and Down pick an end, Left and Right move it").note(&shown);
        let on = touch(ui, &format!("##{id}"), [x1 - x0 + 2.0 * HANDLE, REACH], &tip);
        let [lo, hi] = scale(&[on.id], [bar.lo, bar.hi]);
        let bar = Bar { lo, hi };
        let (held, done) = follow(ui, &on, [lo, hi]);
        let to = |v: f32| x0 + (x1 - x0) * bar.at(v);
        thread_local!(static UPPER: Cell<(u32, bool)> = const { Cell::new((0, false)) });
        let at = bar.value((ui.io().mouse_pos()[0] - x0) / (x1 - x0).max(1.0));
        if on.pressed {
            UPPER.set((on.id, bars::takes_upper(at, ends[0], ends[1])));
        }
        let pick = steps(ui, &on, Key::DownArrow, Key::UpArrow);
        if pick != 0.0 {
            UPPER.set((on.id, pick > 0.0));
        }
        let upper = UPPER.get() == (on.id, true);
        let by = steps(ui, &on, Key::LeftArrow, Key::RightArrow);
        let want = if held { Some(at) } else { (by != 0.0).then(|| bar.stepped(ends[usize::from(upper)], by)) };
        let now = want.map_or(ends, |v| bars::moved(ends, upper, v));
        out = Asked { to: (now != ends).then_some(now), done: done || by != 0.0, held };
        fill(&dl, [x0, y - BAR * 0.5], [x1, y + BAR * 0.5], theme::RULE);
        fill(&dl, [to(now[0]), y - BAR * 0.5], [to(now[1]), y + BAR * 0.5], t::ACCENT);
        for (n, v) in now.into_iter().enumerate() {
            knob(&dl, [to(v), y], (held || on.focused) && upper == (n == 1), n == 1);
        }
        // Two numbers in one place stand to either side of it.
        let [a, b] = now.map(short);
        let near = to(now[1]) - to(now[0]) < 40.0;
        let aside = if near { 20.0 } else { 0.0 };
        middle(ui, &dl, inner, to(now[0]) - aside, y - LINE - space::EDGE, theme::TEXT, &a);
        middle(ui, &dl, inner, to(now[1]) + aside, y - LINE - space::EDGE, theme::TEXT, &b);
        middle(ui, &dl, inner, x0, y + space::EDGE, theme::DIM, &short(bar.lo));
        middle(ui, &dl, inner, x1, y + space::EDGE, theme::DIM, &format!("{}{unit}", short(bar.hi)));
        if on.hovered || held {
            ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
        }
    });
    out
}

/// A chance from never to every time, and what it comes to in words.
pub(crate) fn chance(ui: &Ui, id: &str, area: Area, v: f32, words: &str) -> Asked<f32> {
    let mut out = Asked::default();
    area.draw(ui, |area| {
        let dl = theme::paint();
        well(&dl, area);
        let ([x0, top], [x1, foot]) = area.pad(Pad::sides(size::TOOL, 0.0)).corners();
        let y = ((top + foot) * 0.5).round();
        ui.set_cursor_screen_pos([x0, y - FAT * 0.5]);
        let tip = Tip::new("Chance", "Drag it, or Left and Right. Shift moves it further").note(words);
        let on = touch(ui, &format!("##{id}"), [(x1 - x0).max(1.0), FAT], &tip);
        let (held, done) = follow(ui, &on, [0.0, 1.0]);
        let bar = Bar { lo: 0.0, hi: 1.0 };
        let by = steps(ui, &on, Key::LeftArrow, Key::RightArrow);
        let now = if held { bar.value((ui.io().mouse_pos()[0] - x0) / (x1 - x0).max(1.0)) } else if by != 0.0 { (v + by * 0.01).clamp(0.0, 1.0) } else { v };
        out = Asked { to: (now != v).then_some(now), done: done || by != 0.0, held };
        let at = x0 + (x1 - x0) * bar.at(now);
        fill(&dl, [x0, y - FAT * 0.5], [x1, y + FAT * 0.5], theme::RULE);
        fill(&dl, [x0, y - FAT * 0.5], [at, y + FAT * 0.5], t::ACCENT);
        knob(&dl, [at, y], held || on.focused || on.hovered, true);
        text(ui, &dl, x0, y - FAT * 0.5 - LINE - space::EDGE, LINE, x1 - x0, theme::TEXT, words);
        on.ring(ui, &dl, false);
        if on.hovered || held {
            ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
        }
    });
    out
}

/// A person 0.7 units tall, standing on `foot`.
fn person(dl: &Paint, foot: V2, tall: f32) {
    let ink = theme::ink(theme::DIM);
    let at = |x: f32, y: f32| [foot[0] + x * tall, foot[1] - y * tall];
    dl.add_circle(at(0.0, 0.9), tall * 0.1, ink).build();
    let thick = (tall * 0.06).max(1.0);
    for (a, b) in [((0.0, 0.8), (0.0, 0.4)), ((-0.2, 0.68), (0.2, 0.68)), ((0.0, 0.4), (-0.1, 0.0)), ((0.0, 0.4), (0.1, 0.0))] {
        dl.add_line(at(a.0, a.1), at(b.0, b.1), ink).thickness(thick).build();
    }
}

/// How tall a person of the game is, in world units.
const PERSON: f32 = 0.7;
/// How far off the person stands.
const AWAY: f32 = 10.0;

/// An angle from the middle line, in radians, as a wedge seen from the
/// side, at its true width, with a person ten units off for scale.
pub(crate) fn cone(ui: &Ui, id: &str, area: Area, v: f32) -> Asked<f32> {
    let mut out = Asked::default();
    area.draw(ui, |area| {
        let dl = theme::paint();
        well(&dl, area);
        let (min, max) = area.corners();
        let _in = dl.clip(min, max);
        let wedge = |angle: f32| Wedge::in_box(area.size(), size::TOOL, angle);
        let here = |p: V2| [min[0] + p[0], min[1] + p[1]];
        let edge = here(wedge(v).end(v));
        let shown = format!("{}\u{b0} each side of the middle", short(v.to_degrees()));
        let on = grip(ui, id, edge, Tip::new("Angle", "Drag the edge, or Up and Down. Shift moves it further").note(&shown));
        let (held, done) = follow(ui, &on, [0.0; 2]);
        let by = steps(ui, &on, Key::DownArrow, Key::UpArrow);
        let mouse = ui.io().mouse_pos();
        let degrees = |v: f32, step: f32| (v.to_degrees() / step).round() * step;
        let now = if held {
            degrees(wedge(v).angle([mouse[0] - min[0], mouse[1] - min[1]]), 0.1).to_radians()
        } else if by != 0.0 {
            (v.to_degrees() + by * 0.1).clamp(0.0, 90.0).to_radians()
        } else {
            v
        };
        out = Asked { to: (now != v).then_some(now), done: done || by != 0.0, held };
        let shape = wedge(now);
        let tip = here(shape.tip);
        let arc: Vec<V2> = shape.arc(now, 24).into_iter().map(here).collect();
        for pair in arc.windows(2) {
            dl.triangle(tip, pair[1], pair[0], theme::ink(theme::ACCENT_SOFT));
        }
        // The person, as big as the wedge is wide ten units off.
        if let Some(half) = half_width(now, AWAY).filter(|h| *h > 0.0) {
            let unit = shape.long * now.cos() / (AWAY * 1.2);
            let tall = PERSON * unit;
            if tall > 6.0 {
                let x = tip[0] + AWAY * unit;
                person(&dl, [x, tip[1] + tall * 0.5], tall);
                middle(ui, &dl, area.pad(Pad::sides(space::EDGE, 0.0)), x, max[1] - LINE - space::GROUP, theme::DIM, &format!("At 10 units, {} each side", short(half)));
            }
        }
        let mut x = tip[0];
        while x < tip[0] + shape.long {
            dl.add_line([x, tip[1]], [(x + 5.0).min(tip[0] + shape.long), tip[1]], theme::ink(theme::DIM)).build();
            x += 9.0;
        }
        let edges: Vec<V2> = std::iter::once(tip).chain(arc.iter().copied()).collect();
        dl.add_polyline(edges, theme::ink(theme::ACCENT_BRIGHT)).closed(true).thickness(1.5).build();
        dl.add_circle(tip, 4.0, theme::ink(theme::TEXT)).build();
        knob(&dl, arc.last().copied().unwrap_or(edge), held || on.hovered || on.focused, true);
        if on.hovered || held {
            ui.set_mouse_cursor(Some(MouseCursor::ResizeNS));
        }
    });
    out
}

/// One of the times of a thing, in seconds.
pub(crate) struct Time<'a> {
    pub label: &'a str,
    /// The field's own name, which says what follows what.
    pub name: &'a str,
    pub seconds: f32,
}

/// How tall the line of so many times is.
pub(crate) fn times_height(count: usize) -> f32 {
    size::FIELD_PICTURE.max(LINE * 2.0 + size::TOOL * count as f32)
}

/// The times of one thing on one line of seconds. Answers the time dragged
/// and what it is now.
pub(crate) fn time_line(ui: &Ui, id: &str, area: Area, all: &[Time<'_>]) -> Asked<(usize, f32)> {
    let mut out = Asked::default();
    if all.is_empty() {
        return out;
    }
    area.draw(ui, |area| {
        let dl = theme::paint();
        well(&dl, area);
        let named: Vec<(&str, f32)> = all.iter().map(|x| (x.name, x.seconds)).collect();
        let spans = times::line(&named);
        let room = area.pad(Pad { left: space::EDGE, top: space::GROUP, right: size::TOOL, bottom: space::EDGE });
        let ([left, top], [right, foot]) = room.corners();
        let label_w = all.iter().map(|x| ui.calc_text_size(x.label)[0]).fold(0.0, f32::max).min(room.width() * 0.4);
        let x0 = left + label_w + space::WORD;
        let (end, step) = times::marks(&spans);
        // The end of each bar is a handle; the scale of a held one stays.
        let ids: Vec<u32> = (0..all.len()).map(|n| ui.get_id(format!("##{id}-{n}").as_str()).raw()).collect();
        let [end, step] = scale(&ids, [end, step]);
        let to = |s: f32| x0 + (right - x0) * (s / end).clamp(0.0, 1.0);
        let mut mark = 0.0;
        while mark <= end + step * 0.01 {
            let x = to(mark).round();
            fill(&dl, [x, top + LINE], [x + 1.0, foot], theme::RULE);
            middle(ui, &dl, area, x, top, theme::DIM, &times::mark_words(mark));
            mark += step;
        }
        let row = (foot - top - LINE) / all.len() as f32;
        for (n, (one, span)) in all.iter().zip(&spans).enumerate() {
            let y = top + LINE + row * n as f32;
            let mid = y + row * 0.5;
            let w = ui.calc_text_size(one.label)[0].min(label_w);
            text(ui, &dl, x0 - space::WORD - w, mid - LINE * 0.5, LINE, w, theme::TEXT, one.label);
            let shown = format!("{} seconds", short(one.seconds));
            let on = grip(ui, &format!("{id}-{n}"), [to(span.to), mid], Tip::new(one.label, "Drag its end, or Left and Right. Shift moves it further").note(&shown));
            let (held, done) = follow(ui, &on, [end, step]);
            let by = steps(ui, &on, Key::LeftArrow, Key::RightArrow);
            let along = (ui.io().mouse_pos()[0] - x0) / (right - x0).max(1.0) * end;
            let now = if held { times::dragged(*span, along, end) } else if by != 0.0 { (one.seconds + by * bars::step(end)).max(0.0) } else { one.seconds };
            out.held |= held;
            out.done |= done || by != 0.0;
            if now != one.seconds {
                out.to = Some((n, now));
            }
            let tall = (row * 0.6).min(FAT * 0.75);
            let hot = held || on.hovered || on.focused;
            fill(&dl, [to(span.from), mid - tall * 0.5], [to(span.from + now).max(to(span.from) + 1.0), mid + tall * 0.5], PARTS[n % PARTS.len()]);
            if hot {
                fill(&dl, [to(span.from + now) - 2.0, mid - tall * 0.5], [to(span.from + now) + 1.0, mid + tall * 0.5], theme::TEXT);
                ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
            }
        }
    });
    out
}

/// How tall the weights of so many entries are; the rest are counted.
pub(crate) fn shares_height(count: usize) -> f32 {
    size::FIELD_PICTURE.max(size::TOOL + FAT + space::EDGE * 2.0 + LINE * count.min(MOST) as f32)
}

/// The most entries listed under the strip.
const MOST: usize = 12;

/// Every entry of a list by its part of the whole. The line between two of
/// them moves both; a press on one opens it. Answers the entry before the
/// line and the two weights.
pub(crate) fn whole(ui: &Ui, id: &str, area: Area, entries: &[(String, f32)], own: usize) -> (Asked<(usize, V2)>, Option<usize>) {
    let mut out = Asked::default();
    let mut opened = None;
    area.draw(ui, |area| {
        let dl = theme::paint();
        well(&dl, area);
        let ([x0, top], [x1, _]) = area.pad(Pad::sides(size::TOOL, 0.0)).corners();
        let weights: Vec<f32> = entries.iter().map(|(_, w)| *w).collect();
        let (parts, percents) = (shares::parts(&weights), shares::percents(&weights));
        let y = top + size::TOOL;
        let to = |p: f32| x0 + (x1 - x0) * p;
        if parts.iter().all(|p| *p == 0.0) {
            fill(&dl, [x0, y], [x1, y + FAT], theme::RULE);
            text(ui, &dl, x0 + space::WORD, y, FAT, x1 - x0, theme::DIM, "No entry has a weight, so none is picked");
        }
        let mut from = 0.0;
        for (n, part) in parts.iter().enumerate() {
            let (a, b) = (to(from), to(from + part));
            from += part;
            if b - a < 0.5 {
                continue;
            }
            fill(&dl, [a, y], [b - 1.0, y + FAT], PARTS[n % PARTS.len()]);
            let words = format!("{}%", percents[n]);
            if ui.calc_text_size(&words)[0] + 2.0 * space::GROUP < b - a {
                text(ui, &dl, a + space::WORD.min((b - a) * 0.2), y, FAT, b - a, theme::TEXT, &words);
            }
            if n + 1 < parts.len() {
                let two = format!("{} and {}", entries[n].0, entries[n + 1].0);
                let on = grip(ui, &format!("{id}-{n}"), [b, y + FAT * 0.5], Tip::new(&two, "Drag the line between them, or Left and Right. The others keep their weight"));
                let (held, done) = follow(ui, &on, [0.0; 2]);
                let by = steps(ui, &on, Key::LeftArrow, Key::RightArrow);
                let along = if held { Some((ui.io().mouse_pos()[0] - x0) / (x1 - x0).max(1.0)) } else { (by != 0.0).then_some(from + by * 0.01) };
                let now = along.and_then(|p| shares::moved(&weights, n, p)).filter(|(a, _)| *a != weights[n]);
                out.held |= held;
                out.done |= done || by != 0.0;
                if let Some((a, b)) = now {
                    out.to = Some((n, [a, b]));
                }
                if held || on.hovered || on.focused {
                    fill(&dl, [b - 2.0, y - 2.0], [b + 1.0, y + FAT + 2.0], theme::TEXT);
                    ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
                }
            }
        }
        let mut line_y = y + FAT + space::EDGE;
        // The own entry is always among those listed.
        let first = own.saturating_sub(MOST.saturating_sub(1)).min(entries.len().saturating_sub(MOST));
        for (n, (name, weight)) in entries.iter().enumerate().skip(first).take(MOST) {
            ui.set_cursor_screen_pos([x0, line_y]);
            let on = touch(ui, &format!("##{id}-entry-{n}"), [(x1 - x0).max(1.0), LINE], &Tip::new(name, "Opens this entry"));
            if on.clicked && n != own {
                opened = Some(n);
            }
            let words = short(*weight);
            let w = ui.calc_text_size(&words)[0];
            fill(&dl, [x0, line_y + 5.0], [x0 + 8.0, line_y + 13.0], PARTS[n % PARTS.len()]);
            let ink = if n == own || on.hovered { theme::TEXT } else { theme::DIM };
            text(ui, &dl, x0 + 8.0 + space::WORD, line_y, LINE, x1 - x0 - w - 8.0 - 2.0 * space::WORD, ink, name);
            text(ui, &dl, x1 - w, line_y, LINE, w, ink, &words);
            on.ring(ui, &dl, false);
            line_y += LINE;
        }
    });
    (out, opened)
}

/// What the point, the circle and the box are drawn over.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ground {
    /// The model's picture, when the numbers are in its space.
    pub picture: Option<TextureId>,
    pub lens: Lens,
}

impl Ground {
    /// Nothing under it: seen from the front left and above, `lo` to `hi`
    /// in view.
    pub(crate) fn bare(area: Area, lo: V3, hi: V3) -> Self {
        let away = [-0.72, -0.55, -0.42];
        let long = away.iter().map(|v| v * v).sum::<f32>().sqrt();
        let away = away.map(|v| v / long);
        let flat = away[0].hypot(away[1]);
        let across = [away[1] / flat, -away[0] / flat, 0.0];
        let up = [
            across[1] * away[2] - across[2] * away[1],
            across[2] * away[0] - across[0] * away[2],
            across[0] * away[1] - across[1] * away[0],
        ];
        let reach = (0..3).map(|i| (hi[i] - lo[i]).powi(2)).sum::<f32>().sqrt().max(0.01) * 0.5;
        let tall = 0.3;
        let far = reach / tall * 1.3;
        let (min, max) = area.corners();
        let eye = std::array::from_fn(|i| (lo[i] + hi[i]) * 0.5 - away[i] * far);
        Self { picture: None, lens: Lens { eye, across, up, away, tall, min, max } }
    }

    fn paint(&self, ui: &Ui, dl: &Paint) {
        let Lens { min, max, .. } = self.lens;
        fill(dl, min, max, theme::WELL);
        if let Some(picture) = self.picture {
            ui.get_window_draw_list().add_image(picture, min, max, [0.0; 2], [1.0; 2], theme::value_ink(theme::IMAGE));
        }
        line(dl, min, max, t::ACCENT);
    }

    /// Points on the screen for one unit along `axis` at `p`.
    fn unit(&self, p: V3, axis: V3) -> V2 {
        let ends = [p, std::array::from_fn(|i| p[i] + axis[i] * 0.01)].map(|q| self.lens.see(q));
        match ends {
            [Some(a), Some(b)] => [0, 1].map(|i| (b[i] - a[i]) * 100.0),
            _ => [0.0; 2],
        }
    }

    /// How far a drag of `by` points takes a thing at `p` across the
    /// picture.
    fn dragged(&self, p: V3, by: V2) -> V3 {
        let (over, up) = (self.unit(p, self.lens.across), self.unit(p, self.lens.up));
        let (x, y) = (solid::along(over, by), solid::along(up, by));
        std::array::from_fn(|i| self.lens.across[i] * x + self.lens.up[i] * y)
    }
}

const WAYS: [V3; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
const NAMES: [&str; 3] = ["X", "Y", "Z"];

/// A number a person would type, to a thousandth.
fn tidy(v: f32) -> f32 {
    (v * 1000.0).round() / 1000.0
}

thread_local! {
    /// The parts of a thousandth a slow drag has gone since the last whole
    /// one, by axis: rounding must not swallow it.
    static OWED: Cell<V3> = const { Cell::new([0.0; 3]) };
}

/// `at` moved by `by`, tidied, with what the tidying left out kept for the
/// next frame of the drag.
fn go(at: V3, by: V3, fresh: bool) -> V3 {
    let owed = if fresh { [0.0; 3] } else { OWED.get() };
    let whole: V3 = std::array::from_fn(|i| at[i] + by[i] + owed[i]);
    let now = std::array::from_fn(|i| if by[i] == 0.0 && owed[i] == 0.0 { at[i] } else { tidy(whole[i]) });
    OWED.set(std::array::from_fn(|i| whole[i] - now[i]));
    now
}

/// A point: X in red, Y in green and Z in blue lead to it from the ground.
/// The point goes across the picture, the end of a line along its axis.
pub(crate) fn point(ui: &Ui, id: &str, area: Area, on: &Ground, at: V3) -> Asked<V3> {
    let mut out = Asked::default();
    area.draw(ui, |area| {
        let dl = theme::paint();
        on.paint(ui, &dl);
        let (min, max) = area.corners();
        let _in = dl.clip(min, max);
        let Some(p) = on.lens.see(at) else { return };
        let foot = [at[0], at[1], 0.0];
        // How long the two level lines are: the same on the screen at any
        // size of model.
        let long = 44.0 / WAYS.iter().map(|w| { let u = on.unit(foot, *w); u[0].hypot(u[1]) }).fold(1.0, f32::max);
        let shown = format!("{}, {}, {}", short(at[0]), short(at[1]), short(at[2]));
        let main = grip(ui, id, p, Tip::new("Point", "Drag it across the picture. The arrows move X and Y, Page Up and Page Down Z").note(&shown));
        let mut now = at;
        let mut hold = |touch: &Touch, by: &dyn Fn(V2) -> V3| {
            let (held, done) = follow(ui, touch, [0.0; 2]);
            out.held |= held;
            out.done |= done;
            if held {
                let k = finer(ui);
                now = go(at, by(ui.io().mouse_delta().map(|d| d * k)), touch.pressed);
            }
        };
        hold(&main, &|by| on.dragged(at, by));
        for (n, way) in WAYS.iter().enumerate() {
            let from = if n == 2 { at } else { foot };
            let end: V3 = std::array::from_fn(|i| from[i] + way[i] * long);
            let (Some(a), Some(b)) = (on.lens.see(foot), on.lens.see(end)) else { continue };
            let does = format!("Drag it to move {} alone", NAMES[n]);
            let tip = grip(ui, &format!("{id}-{n}"), b, Tip::new(NAMES[n], &does));
            hold(&tip, &|by| way.map(|w| w * solid::along(on.unit(at, *way), by)));
            dl.add_line(a, b, theme::ink(AXES[n])).thickness(2.0).build();
            square(&dl, b, tip.hovered || tip.focused);
        }
        let keys = [
            steps(ui, &main, Key::LeftArrow, Key::RightArrow),
            steps(ui, &main, Key::DownArrow, Key::UpArrow),
            steps(ui, &main, Key::PageDown, Key::PageUp),
        ];
        if keys != [0.0; 3] {
            now = std::array::from_fn(|i| if keys[i] == 0.0 { at[i] } else { tidy(at[i] + keys[i] * 0.01) });
            out.done = true;
        }
        out.to = (now != at).then_some(now);
        dl.add_circle(p, 5.0, theme::ink(theme::TEXT)).build();
        if main.hovered || main.focused || out.held {
            dl.add_circle(p, 8.0, theme::ink(theme::ACCENT_BRIGHT)).filled(false).thickness(2.0).build();
            ui.set_mouse_cursor(Some(MouseCursor::ResizeAll));
        }
    });
    out
}

/// A level circle round `centre`, with a handle on its edge.
pub(crate) fn round(ui: &Ui, id: &str, area: Area, on: &Ground, centre: V3, radius: f32) -> Asked<f32> {
    let mut out = Asked::default();
    area.draw(ui, |area| {
        let dl = theme::paint();
        on.paint(ui, &dl);
        let (min, max) = area.corners();
        let _in = dl.clip(min, max);
        // The handle is where the circle is widest across the picture.
        let flat = on.lens.across[0].hypot(on.lens.across[1]).max(1e-3);
        let way = [on.lens.across[0] / flat, on.lens.across[1] / flat, 0.0];
        let edge = |r: f32| on.lens.see(std::array::from_fn(|i| centre[i] + way[i] * r));
        let Some(at) = edge(radius) else { return };
        let shown = format!("{} units", short(radius));
        let knob_on = grip(ui, id, at, Tip::new("Radius", "Drag the edge, or Left and Right. Shift is finer").note(&shown));
        let (held, done) = follow(ui, &knob_on, [0.0; 2]);
        let by = steps(ui, &knob_on, Key::LeftArrow, Key::RightArrow);
        let mut now = radius;
        if held {
            let gone = solid::along(on.unit(centre, way), ui.io().mouse_delta().map(|d| d * finer(ui)));
            now = go([radius, 0.0, 0.0], [gone, 0.0, 0.0], knob_on.pressed)[0].max(0.0);
        } else if by != 0.0 {
            now = tidy(radius + by * 0.01).max(0.0);
        }
        out = Asked { to: (now != radius).then_some(now), done: done || by != 0.0, held };
        let ring: Vec<V2> = solid::ring(centre, now, 48).into_iter().filter_map(|p| on.lens.see(p)).collect();
        let Some(c) = on.lens.see(centre) else { return };
        for pair in ring.windows(2) {
            dl.triangle(c, pair[0], pair[1], theme::ink([t::ACCENT[0], t::ACCENT[1], t::ACCENT[2], 0.25]));
        }
        dl.add_polyline(ring, theme::ink(theme::ACCENT_BRIGHT)).closed(true).thickness(2.0).build();
        dl.add_circle(c, 4.0, theme::ink(theme::TEXT)).build();
        knob(&dl, edge(now).unwrap_or(at), held || knob_on.hovered || knob_on.focused, true);
        if held || knob_on.hovered {
            ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
        }
    });
    out
}

/// A box by its least and its most. `upper` is a box that starts at its own
/// corner: only its far sides move.
pub(crate) fn cube(ui: &Ui, id: &str, area: Area, on: &Ground, [lo, hi]: [V3; 2], upper: bool) -> Asked<[V3; 2]> {
    let mut out = Asked::default();
    area.draw(ui, |area| {
        let dl = theme::paint();
        on.paint(ui, &dl);
        let (min, max) = area.corners();
        let _in = dl.clip(min, max);
        let mut now = [lo, hi];
        let mut marks: Vec<(V2, bool, bool)> = Vec::new();
        for n in 0..6 {
            let (axis, far) = (n / 2, n % 2 == 1);
            if upper && !far {
                continue;
            }
            let Some(at) = on.lens.see(solid::side(lo, hi, axis, far)) else { continue };
            let name = format!("{} {}", if far { "Far side," } else { "Near side," }, NAMES[axis]);
            let side = grip(ui, &format!("{id}-side-{n}"), at, Tip::new(&name, "Drag it, or Left and Right. Shift is finer"));
            let (held, done) = follow(ui, &side, [0.0; 2]);
            let by = steps(ui, &side, Key::LeftArrow, Key::RightArrow);
            if held || by != 0.0 {
                let delta = ui.io().mouse_delta().map(|d| d * finer(ui));
                let gone = if held { solid::along(on.unit(solid::side(lo, hi, axis, far), WAYS[axis]), delta) } else { by * 0.01 };
                let end = if far { hi } else { lo };
                let moved = go(end, WAYS[axis].map(|w| w * gone), side.pressed || by != 0.0);
                now[usize::from(far)][axis] = if far { moved[axis].max(lo[axis]) } else { moved[axis].min(hi[axis]) };
            }
            out.held |= held;
            out.done |= done || by != 0.0;
            marks.push((at, side.hovered || side.focused || held, true));
        }
        for (n, corner) in solid::corners(lo, hi).into_iter().enumerate() {
            if upper && n != 7 {
                continue;
            }
            let Some(at) = on.lens.see(corner) else { continue };
            let tip = grip(ui, &format!("{id}-corner-{n}"), at, Tip::new("Corner", "Drag it across the picture: the three sides at it follow"));
            let (held, done) = follow(ui, &tip, [0.0; 2]);
            if held {
                let delta = ui.io().mouse_delta().map(|d| d * finer(ui));
                let moved = go(corner, on.dragged(corner, delta), tip.pressed);
                for i in 0..3 {
                    let far = n >> i & 1 == 1;
                    now[usize::from(far)][i] = if far { moved[i].max(lo[i]) } else { moved[i].min(hi[i]) };
                }
            }
            out.held |= held;
            out.done |= done;
            marks.push((at, tip.hovered || tip.focused || held, false));
        }
        out.to = (now != [lo, hi]).then_some(now);
        let seen = solid::corners(now[0], now[1]).map(|c| on.lens.see(c));
        for (a, b) in solid::edges() {
            if let (Some(a), Some(b)) = (seen[a], seen[b]) {
                dl.add_line(a, b, theme::ink(theme::ACCENT_BRIGHT)).thickness(1.5).build();
            }
        }
        for (at, hot, side) in marks {
            // A corner says it can be dragged under the pointer: six
            // squares are enough at rest.
            if side || hot {
                square(&dl, at, hot);
            }
            if hot {
                ui.set_mouse_cursor(Some(MouseCursor::ResizeAll));
            }
        }
    });
    out
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bare_picture_holds_what_is_in_it_the_right_way_up() {
        let area = Area::new([0.0; 2], [360.0, 152.0]);
        let ground = Ground::bare(area, [-1.0, -1.0, 0.0], [1.0, 1.0, 1.0]);
        for corner in solid::corners([-1.0, -1.0, 0.0], [1.0, 1.0, 1.0]) {
            let [x, y] = ground.lens.see(corner).unwrap();
            assert!((0.0..=360.0).contains(&x) && (0.0..=152.0).contains(&y), "{corner:?} {x} {y}");
        }
        let (low, high) = (ground.lens.see([0.0; 3]).unwrap(), ground.lens.see([0.0, 0.0, 1.0]).unwrap());
        assert!(high[1] < low[1], "up is up");
    }

    #[test]
    fn a_drag_takes_the_point_under_the_pointer() {
        let area = Area::new([0.0; 2], [360.0, 152.0]);
        let ground = Ground::bare(area, [-1.0; 3], [1.0; 3]);
        let by = ground.dragged([0.0; 3], [12.0, -7.0]);
        let (a, b) = (ground.lens.see([0.0; 3]).unwrap(), ground.lens.see(by).unwrap());
        assert!((b[0] - a[0] - 12.0).abs() < 0.2 && (b[1] - a[1] + 7.0).abs() < 0.2, "{a:?} {b:?}");
    }

    #[test]
    fn a_slow_drag_is_not_rounded_away() {
        let mut at = [0.0; 3];
        for n in 0..10 {
            at = go(at, [0.0003, 0.0, 0.0], n == 0);
        }
        assert_eq!(at, [0.003, 0.0, 0.0]);
    }
}
