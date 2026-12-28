//! The character that is picked, large: its pixels to paint, and the three
//! lines it is placed by. A line is taken by its end, outside the picture,
//! so that a press on the picture always paints. With the keyboard the
//! arrows move a mark, Return paints under it and Delete clears.

use std::sync::Arc;

use bitmap_edit::Stroke;
use dear_imgui_rs::{Key, MouseButton, MouseCursor, Ui};

use super::{Ask, BRUSH, bare, named, once};
use crate::app::font_edit::label;
use crate::app::map_pack::Picture;
use crate::theme;
use crate::ui::kit::bar;
use crate::ui::kit::easel::{Easel, EaselHit, Mark, View};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Len, Pad, Stick};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{fill, text};
use crate::ui::shell::Cx;

const KEY: &str = "fonts/glyph";
pub(super) const HINT: &str = "Left paints, right rubs out. Drag a guide by its end. Escape goes back to the sheet.";
/// How near the end of a line the pointer takes it, in points.
const REACH: f32 = space::EDGE;

/// The three lines a character is placed by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Guide {
    /// The line the letters stand on.
    Baseline,
    /// Where the pen is before it.
    Pen,
    /// Where the next one starts.
    Next,
}

impl Guide {
    const ALL: [Guide; 3] = [Guide::Baseline, Guide::Pen, Guide::Next];

    /// The axis a drag moves it along.
    fn axis(self) -> usize {
        usize::from(self == Guide::Baseline)
    }

    fn words(self) -> &'static str {
        match self {
            Guide::Baseline => "Baseline",
            Guide::Pen => "Pen",
            Guide::Next => "Next",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Hand {
    #[default]
    None,
    /// The stroke under way, and whether it rubs out.
    Paint(bool),
    /// A line on its way, from where it was taken.
    Line(Guide, f32),
}

pub(super) struct Desk {
    pub(super) view: View,
    /// The left button rubs out.
    pub(super) rubs: bool,
    hand: Hand,
    /// The pixel the keyboard is on, once it is used.
    mark: Option<[u32; 2]>,
    pub(super) pixel: Option<[u32; 2]>,
    /// Bumped by everything painted, for the picture.
    painted: u64,
    picture: Option<((u64, u16, u64), Arc<Picture>)>,
}

impl Default for Desk {
    fn default() -> Self {
        let mut view = View::default();
        view.leave_arrows();
        Self { view, rubs: false, hand: Hand::None, mark: None, pixel: None, painted: 0, picture: None }
    }
}

/// Where the lines are in the picture, in its pixels: across for the pen and
/// the next one, down for the baseline.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Guides([f32; 3]);

impl Guides {
    /// Of a box whose corner is `left` of the pen and `top` of the baseline,
    /// with the pen going to `pen`.
    fn new(left: i32, top: i32, pen: i32) -> Self {
        Self([-top as f32, -left as f32, (pen - left) as f32])
    }

    fn of(&self, guide: Guide) -> f32 {
        self.0[guide as usize]
    }

    /// The one whose end is at `p`, outside a picture of `size` pixels.
    /// `reach` is in pixels.
    fn near(&self, p: [f32; 2], size: [f32; 2], reach: f32) -> Option<Guide> {
        let out = |i: usize| p[i] < 0.0 || p[i] > size[i];
        let far = |g: Guide| (p[g.axis()] - self.of(g)).abs();
        let mut near = Guide::ALL.into_iter().filter(|g| out(1 - g.axis()) && far(*g) <= reach);
        let first = near.next()?;
        Some(near.fold(first, |a, b| if far(b) < far(a) { b } else { a }))
    }
}

/// What a line moved by `by` pixels makes of the numbers `was` (how far the
/// pen goes, right of the pen, above the line), each `None` when it stays or
/// when no font can hold it. The pen moved right leaves the character as
/// much less far from it, and the baseline moved down leaves it higher.
fn moved([advance, x, y]: [i16; 3], guide: Guide, by: i32) -> [Option<i16>; 3] {
    let new = |was: i16, by: i32| if by == 0 { None } else { i16::try_from(i32::from(was) + by).ok() };
    match guide {
        Guide::Next => [new(advance, by), None, None],
        Guide::Pen => [None, new(x, -by), None],
        Guide::Baseline => [None, None, new(y, by)],
    }
}

/// The edges of pixel `[x, y]`.
fn edges([x, y]: [u32; 2]) -> [[[f32; 2]; 2]; 4] {
    let (a, b) = ([x as f32, y as f32], [x as f32 + 1.0, y as f32 + 1.0]);
    [[a, [b[0], a[1]]], [[b[0], a[1]], b], [b, [a[0], b[1]]], [[a[0], b[1]], a]]
}

impl Desk {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) -> Option<Ask> {
        self.pixel = None;
        let (ui, room) = (cx.ui, cx.room);
        let fe = &mut cx.app.font_edit;
        let Some(unit) = fe.unit else {
            let hit = feedback::empty(ui, "font-glyph-none", Icon::Text, "No character is picked", "", Some(("To the sheet", "Shows every character")), room);
            return hit.then_some(Ask::Sheet);
        };
        let bearing = fe.open.as_ref().and_then(|open| {
            let font = open.font();
            font.has_glyph(unit).then(|| font.record(font.glyph_index(unit)).ok()).flatten()
                .filter(|record| record.width > 0 && record.height > 0).map(|record| f32::from(record.y_offset))
        });
        let Some(p) = fe.painting() else {
            let act = Some(("To the sheet", "Shows every character"));
            let hit = feedback::empty(ui, "font-glyph-bad", Icon::Warning, "This character can't be read", "Import it again from a font file", act, room);
            return hit.then_some(Ask::Sheet);
        };
        let pixels = [p.bx.width, p.bx.height];
        let guides = Guides::new(p.bx.left, p.bx.top, p.bx.pen);
        let key = (p.rev, unit, self.painted);
        if self.picture.as_ref().is_none_or(|(was, _)| *was != key) {
            self.picture = Some((key, Arc::new(Picture { width: pixels[0], height: pixels[1], rgba: p.canvas.to_rgba() })));
        }
        let (across, whole) = (fe.brush.size, fe.brush.hardness);
        let picture = self.picture.as_ref().and_then(|(_, picture)| cx.studio.map_list.picture(cx.gpu, KEY, picture));

        self.mark = self.mark.map(|at| [0, 1].map(|i| at[i].min(pixels[i] - 1)));
        let ring = self.mark.filter(|_| cx.focused).map(edges);
        let size_of = pixels.map(|side| side as f32);
        let hand = self.hand;
        let on_it = |hit: &EaselHit| (0..2).all(|i| hit.at[i] >= 0.0 && hit.at[i] < size_of[i]);
        let taken = |hit: &EaselHit| match hand {
            Hand::Line(guide, from) => Some((guide, (hit.at[guide.axis()] - from).round())),
            Hand::Paint(_) => None,
            Hand::None => guides.near(hit.at, size_of, REACH / hit.lies.zoom).filter(|_| hit.touch.hovered && !hit.moving).map(|g| (g, 0.0)),
        };
        let ink_top = bearing.map(|bearing| guides.of(Guide::Baseline) - bearing);
        let top_edges = ink_top.map(|top| [[[0.0, top], [size_of[0], top]]]);
        let marks = |hit: &EaselHit| {
            let mut marks = Vec::new();
            let (a, b) = (hit.lies.pixel(hit.touch.min), hit.lies.pixel(hit.touch.max));
            let taken = taken(hit);
            if let Some(edges) = &top_edges {
                marks.push(Mark::Rim { lines: edges, ink: t::DIM, dashed: true });
            }
            for guide in Guide::ALL {
                let mine = taken.filter(|(g, _)| *g == guide);
                let at = guides.of(guide) + mine.map_or(0.0, |(_, by)| by);
                let ink = if mine.is_some() {
                    t::TEXT
                } else if guide == Guide::Baseline {
                    t::LINK
                } else {
                    t::GOLD
                };
                let (from, to) = if guide.axis() == 1 { ([a[0], at], [b[0], at]) } else { ([at, a[1]], [at, b[1]]) };
                marks.push(Mark::Line { from, to, ink });
            }
            if let Some(ring) = &ring {
                marks.push(Mark::Rim { lines: ring, ink: t::LINK, dashed: false });
            }
            if hit.touch.hovered && !hit.moving && on_it(hit) && taken.is_none() {
                marks.push(Mark::Ring { at: hit.at, across, whole });
            }
            marks
        };
        let name = named(unit);
        let easel = Easel {
            id: "font-glyph",
            tip: Tip::new(&name, "Left paints and right rubs out. The arrows move a mark, and Return paints under it").key(Bound::Focused("Return")),
            picture,
            size: pixels,
            around: false,
            grid: None,
        };
        let picture = Area::here(ui, room);
        let hit = easel.show(ui, room, &mut self.view, marks);
        let line = taken(&hit);
        names(ui, &hit, &guides, line);
        let [left, top] = hit.lies.screen([0.0, ink_top.unwrap_or_default()]);
        let [right, bottom] = hit.lies.screen(size_of);
        let edge = space::edge();
        let dl = theme::paint();
        if let Some(bearing) = bearing {
            let baseline = hit.lies.screen([0.0, guides.of(Guide::Baseline)])[1];
            let across = (hit.touch.max[0] - right - 2.0 * edge).max(0.0);
            text(ui, &dl, right + edge, top - size::ROW * 0.5, size::ROW, across, t::DIM, "Top");
            text(ui, &dl, right + edge, baseline - size::ROW * 0.5, size::ROW, across, t::LABEL, &format!("{bearing} px"));
        }
        let pen_width = guides.of(Guide::Next) - guides.of(Guide::Pen);
        let measure = format!("{pen_width} px");
        let text_w = ui.calc_text_size(&measure)[0].ceil();
        let centre = (left + right - text_w) * 0.5;
        if bottom + size::ROW <= hit.touch.max[1] {
            text(ui, &dl, centre, bottom, size::ROW, text_w + 1.0, t::DIM, &measure);
        }
        let footer = picture.pad(Pad::all(space::EDGE)).stick(Stick::Bottom, [room[0], size::TOOL]);
        let zoom = format!("{}×", hit.lies.zoom);
        let zoom_w = ui.calc_text_size(&zoom)[0].ceil() + 2.0 * space::WORD;
        let name_w = ui.calc_text_size(&name)[0].ceil() + 2.0 * space::WORD;
        let chips = footer.columns(&[Len::REST, Len::Is(zoom_w)], space::EDGE);
        for (area, words, width) in [(chips[0], name.as_str(), name_w), (chips[1], zoom.as_str(), zoom_w)] {
            area.stick(Stick::Left, [width, size::TOOL]).draw(ui, |chip| {
                bar::facts(ui, [chip.corners().0[0], chip.corners().1[1]], chip.width(), words, "");
            });
        }
        if let Some((guide, _)) = line {
            ui.set_mouse_cursor(Some(if guide.axis() == 0 { MouseCursor::ResizeEW } else { MouseCursor::ResizeNS }));
        }
        // A drag that Escape gives up goes no further back.
        let busy = self.hand != Hand::None;
        self.press(cx, &hit, line, unit);
        let ask = self.keys(cx, &hit, pixels, unit).filter(|_| !busy);
        self.pixel = if hit.touch.hovered && !hit.moving && on_it(&hit) && line.is_none() {
            Some(hit.at.map(|v| v.floor() as u32))
        } else {
            self.mark.filter(|_| cx.focused)
        };
        ask
    }

    /// Another font is open.
    pub(super) fn another(&mut self) {
        (self.hand, self.mark) = (Hand::None, None);
        self.painted += 1;
        self.view.fit();
    }

    /// What the buttons do: paint, rub out, or drag a line.
    fn press(&mut self, cx: &mut Cx<'_, '_>, hit: &EaselHit, line: Option<(Guide, f32)>, unit: u16) {
        let ui = cx.ui;
        let right = hit.touch.hovered && ui.is_mouse_clicked(MouseButton::Right);
        if self.hand == Hand::None && !hit.moving && (hit.touch.pressed || right) {
            self.hand = match line {
                Some((guide, _)) if !right => Hand::Line(guide, hit.at[guide.axis()]),
                _ => Hand::Paint(right || self.rubs),
            };
        }
        let held = ui.is_mouse_down(MouseButton::Left) || ui.is_mouse_down(MouseButton::Right);
        match self.hand {
            Hand::None => {}
            Hand::Paint(rubs) if held => self.paint(cx, hit.at, rubs),
            Hand::Paint(_) => {
                self.hand = Hand::None;
                self.done(cx, unit);
            }
            Hand::Line(guide, from) => {
                let by = (hit.at[guide.axis()] - from).round() as i32;
                if ui.is_key_pressed(Key::Escape) {
                    self.hand = Hand::None;
                } else if !held {
                    self.hand = Hand::None;
                    place(cx, unit, guide, by);
                }
            }
        }
    }

    /// More of the stroke under way, to pixel `at`.
    fn paint(&mut self, cx: &mut Cx<'_, '_>, at: [f32; 2], rubs: bool) {
        let fe = &mut cx.app.font_edit;
        let mut brush = fe.brush.clone();
        brush.erase = rubs;
        if let Some(p) = fe.painting() {
            p.stroke.get_or_insert_with(Stroke::new).to(&mut p.canvas, &brush, at[0], at[1]);
            self.painted += 1;
        }
    }

    /// The stroke is written to the font.
    fn done(&mut self, cx: &mut Cx<'_, '_>, unit: u16) {
        let fe = &mut cx.app.font_edit;
        let done = fe.end_stroke();
        fe.status = Some(done.map(|()| format!("{} painted", label(unit))));
        self.painted += 1;
    }

    fn keys(&mut self, cx: &mut Cx<'_, '_>, hit: &EaselHit, pixels: [u32; 2], unit: u16) -> Option<Ask> {
        let ui = cx.ui;
        let on = &hit.touch;
        let free = bare(ui, cx.focused);
        let key = |k: Key| on.key(ui, k) || free && ui.is_key_pressed(k);
        for (k, by) in [(Key::LeftArrow, [-1, 0]), (Key::RightArrow, [1, 0]), (Key::UpArrow, [0, -1]), (Key::DownArrow, [0, 1])] {
            if key(k) {
                self.mark = Some(match self.mark {
                    Some(at) => [0, 1].map(|i| at[i].saturating_add_signed(by[i]).min(pixels[i] - 1)),
                    None => pixels.map(|side| side / 2),
                });
            }
        }
        // Return on the ring is a press of the whole picture.
        let paints = on.clicked && on.focused || free && once(ui, Key::Enter);
        let rubs = key(Key::Delete) || key(Key::Backspace);
        if (paints || rubs) && self.hand == Hand::None {
            match self.mark {
                Some(at) => {
                    self.paint(cx, at.map(|v| v as f32 + 0.5), rubs || self.rubs);
                    self.done(cx, unit);
                }
                None => self.mark = Some(pixels.map(|side| side / 2)),
            }
        }
        if !free {
            return None;
        }
        if once(ui, Key::B) {
            self.rubs = false;
        }
        if once(ui, Key::E) {
            self.rubs = true;
        }
        if once(ui, Key::F) {
            self.view.fit();
        }
        for (k, nearer) in [(Key::Equal, true), (Key::Minus, false)] {
            if ui.is_key_pressed(k) {
                self.view.step(nearer);
            }
        }
        let brush = &mut cx.app.font_edit.brush.size;
        for (k, by) in [(Key::LeftBracket, -1.0), (Key::RightBracket, 1.0)] {
            if ui.is_key_pressed(k) {
                *brush = (brush.round() + by).clamp(BRUSH[0], BRUSH[1]);
            }
        }
        let beside = [(Key::Comma, -1), (Key::Period, 1)].into_iter().find(|(k, _)| ui.is_key_pressed(*k));
        if let Some((_, by)) = beside {
            return Some(Ask::Beside(by));
        }
        (self.hand == Hand::None && once(ui, Key::Escape)).then_some(Ask::Sheet)
    }
}

/// A line let go `by` pixels on: one step of Undo.
fn place(cx: &mut Cx<'_, '_>, unit: u16, guide: Guide, by: i32) {
    let fe = &mut cx.app.font_edit;
    let Some(open) = &mut fe.open else { return };
    let was = {
        let f = open.font();
        f.record(f.glyph_index(unit)).map(|r| [r.advance, r.x_offset, r.y_offset])
    };
    let Ok(was) = was else { return };
    let [advance, x, y] = moved(was, guide, by);
    if advance.is_none() && x.is_none() && y.is_none() {
        return;
    }
    fe.status = Some(open.set_metrics(unit, advance, x, y).map(|()| format!("{} placed", label(unit))));
}

/// The lines' names by their ends, and how far one has been dragged.
fn names(ui: &Ui, hit: &EaselHit, guides: &Guides, taken: Option<(Guide, f32)>) {
    let dl = theme::paint();
    let (min, max) = (hit.touch.min, hit.touch.max);
    let [left, top] = hit.lies.screen([0.0; 2]);
    for guide in Guide::ALL {
        let by = taken.filter(|(g, _)| *g == guide).map(|(_, by)| by);
        let words = match by {
            Some(by) if by != 0.0 => format!("{} {by:+}", guide.words()),
            _ => guide.words().to_owned(),
        };
        let place = guides.of(guide) + by.unwrap_or(0.0);
        let at = hit.lies.screen([place; 2]);
        let w = ui.calc_text_size(&words)[0].ceil();
        // Keep the handles and their names in the margins, including when zoomed in.
        let ink = if by.is_some() { t::TEXT } else if guide == Guide::Baseline { t::LINK } else { t::GOLD };
        let (a, b) = if guide == Guide::Baseline {
            ([left - 10.0, at[1] - 3.0], [left, at[1] + 3.0])
        } else {
            ([at[0] - 3.0, top - 10.0], [at[0] + 3.0, top])
        };
        if (0..2).all(|i| a[i] >= min[i] && b[i] <= max[i]) {
            fill(&dl, a, b, ink);
        }
        let corner = match guide {
            Guide::Baseline => [left - 10.0 - w - space::WORD, at[1] - size::ROW * 0.5],
            Guide::Pen => [at[0] - w - space::WORD, top - size::ROW - space::ICON],
            Guide::Next => [at[0] + space::WORD, top - size::ROW - space::ICON],
        };
        let end = [corner[0] + w + 2.0 * space::ICON, corner[1] + size::ROW];
        if corner[0] < min[0] || end[0] > max[0] || corner[1] < min[1] || end[1] > max[1] {
            continue;
        }
        fill(&dl, [corner[0] - space::ICON, corner[1]], [end[0] - space::ICON, end[1]], t::WINDOW);
        text(ui, &dl, corner[0], corner[1], size::ROW, w + 1.0, ink, &words);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dragged_line_sets_its_own_number_alone() {
        assert_eq!(moved([8, 1, 9], Guide::Next, 2), [Some(10), None, None]);
        // The pen one right: the character is one less far from it.
        assert_eq!(moved([8, 1, 9], Guide::Pen, 1), [None, Some(0), None]);
        // The baseline three down: the character stands three higher.
        assert_eq!(moved([8, 1, 9], Guide::Baseline, 3), [None, None, Some(12)]);
        assert_eq!(moved([8, 1, 9], Guide::Next, 0), [None; 3]);
        assert_eq!(moved([i16::MAX, 0, 0], Guide::Next, 5), [None; 3], "more than a font holds");
    }

    #[test]
    fn a_line_is_taken_by_its_end_and_never_on_the_picture() {
        // Two left of the pen, eight above the baseline, on to 6.
        let guides = Guides::new(-2, -8, 6);
        assert_eq!(guides, Guides([8.0, 2.0, 8.0]));
        let near = |p| guides.near(p, [10.0, 12.0], 0.5);
        assert_eq!(near([-3.0, 8.2]), Some(Guide::Baseline));
        assert_eq!(near([12.0, 7.8]), Some(Guide::Baseline));
        assert_eq!(near([2.1, -1.0]), Some(Guide::Pen));
        assert_eq!(near([8.0, 13.0]), Some(Guide::Next));
        assert_eq!(near([2.0, 8.0]), None, "on the picture a press paints");
        assert_eq!(near([5.0, -1.0]), None);
        // Of two on one another it is the nearer.
        assert_eq!(Guides([8.0, 2.0, 2.6]).near([2.5, -1.0], [10.0, 12.0], 1.0), Some(Guide::Next));
    }

    #[test]
    fn a_pixel_has_four_edges_that_meet() {
        let all = edges([3, 5]);
        assert!((0..4).all(|i| all[i][1] == all[(i + 1) % 4][0]));
        assert_eq!(all[0], [[3.0, 5.0], [4.0, 5.0]]);
    }
}
