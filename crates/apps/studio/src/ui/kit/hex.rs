//! The bytes of something, sixteen (or eight) to a row, with how far in each
//! row starts at its left and the same bytes as text at its right. What a
//! byte is, by its colour, is the page's to say, and so is what is done with
//! what is typed: the grid keeps the caret and the bytes picked round it.

use std::fmt::Write as _;

use dear_imgui_rs::{Key, MouseButton, Ui, sys};

use super::grid::{popup_open, typed_now};
use super::keys;
use super::menu;
use super::tips::Tip;
use super::tokens::{self as t, size, space};
use super::touch::{Touch, end_at, fill, line, mid, scroll, text, tight, touch};
use crate::theme;

/// Beside a byte's two digits, between the two halves of a row, and before
/// the bytes and the text.
const PAD: f32 = 4.0;
const HALVES: f32 = 8.0;
const APART: f32 = 16.0;
const ADDRESS_LANE: f32 = 64.0;
const ADDRESS_DIGITS: u32 = 6;
// Tag Bytes supplies the outer pane inset before the grid.
const LEAD_INSET: f32 = space::EDGE;
const TRAIL_INSET: f32 = space::EDGE * 2.0;
const PICK_HEIGHT: f32 = 18.0;
const OFFSET_INK: [f32; 4] = theme::rgb(119, 119, 124);
const ZERO_INK: [f32; 4] = theme::rgb(106, 106, 110);
const HEADER_RULE: [f32; 4] = theme::rgb(51, 51, 51);
/// The ground under a byte that was changed, or that a search found.
const CHANGED: f32 = 0.28;
const FOUND: f32 = 0.34;
/// The square that says a colour.
const SWATCH: f32 = 10.0;

/// The caret, and the bytes picked round it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Caret {
    at: u32,
    /// The first and the last byte picked.
    span: [u32; 2],
    /// Where the picking began: Shift and a drag go on from it.
    from: u32,
    /// The byte's first digit is typed, and its second is next.
    low: bool,
    /// Bring it into sight.
    bring: bool,
    /// The last press was in the grid: the bare keys are its.
    keys: bool,
    dragging: bool,
}

impl Caret {
    pub(crate) fn at(&self) -> u32 {
        self.at
    }

    /// The first and the last byte picked.
    pub(crate) fn span(&self) -> (u32, u32) {
        (self.span[0], self.span[1])
    }

    pub(crate) fn len(&self) -> u32 {
        self.span[1] - self.span[0] + 1
    }

    /// Whether the next digit is the byte's second.
    pub(crate) fn low(&self) -> bool {
        self.low
    }

    /// Pick `len` bytes from `at`, and bring them into sight.
    pub(crate) fn pick(&mut self, at: u32, len: u32) {
        (self.at, self.from, self.low, self.bring) = (at, at, false, true);
        self.span = [at, at.saturating_add(len.max(1) - 1)];
    }

    /// Pick `len` bytes from `from` about the caret, which stays.
    pub(crate) fn about(&mut self, from: u32, len: u32) {
        let to = from.saturating_add(len.max(1) - 1);
        if (from..=to).contains(&self.at) {
            self.span = [from, to];
        }
    }

    /// Go to `at`, picking what is between when it grows.
    fn put(&mut self, at: u32, grow: bool) {
        (self.at, self.low) = (at, false);
        if !grow {
            self.from = at;
        }
        self.span = [at.min(self.from), at.max(self.from)];
    }

    /// A digit was typed over a thing `size` bytes long: on to the next.
    /// Whether that left the bytes picked.
    pub(crate) fn typed(&mut self, size: u32) -> bool {
        self.low = !self.low;
        if self.low || self.at + 1 >= size {
            return false;
        }
        (self.at, self.from, self.bring) = (self.at + 1, self.at + 1, true);
        let left = self.at > self.span[1];
        if left {
            self.span = [self.at; 2];
        }
        left
    }

    /// Keep to a thing `size` bytes long.
    pub(crate) fn fit(&mut self, size: u32) {
        let last = size.saturating_sub(1);
        self.at = self.at.min(last);
        self.from = self.from.min(last);
        self.span = self.span.map(|v| v.min(last));
    }
}

/// How a byte is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Look {
    pub ink: [f32; 4],
    pub changed: bool,
    pub found: bool,
}

/// What was done in the grid. The caret has moved already.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum HexHit {
    /// The caret went to a byte, or the bytes picked grew.
    Moved { grew: bool },
    /// Typed over the caret's byte, a digit at a time.
    Digits(Vec<u8>),
    /// Tab: to the field after this one, or with Shift the one before.
    Field { back: bool },
    /// A double click, or Return.
    Opened,
    Copy,
    Paste,
}

/// Where the parts of a row are, from its left edge.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Geom {
    /// The width of a character.
    cw: f32,
    digits: u32,
    cols: u32,
}

impl Geom {
    fn of(ui: &Ui, bytes: u32, cols: u32) -> Self {
        let _code = crate::ui::kit::words::push_code(ui);
        Self { cw: ui.calc_text_size("0")[0], digits: digits(bytes), cols }
    }

    fn first(self) -> f32 {
        ADDRESS_LANE + self.digits.saturating_sub(ADDRESS_DIGITS) as f32 * self.cw
    }

    fn step(self) -> f32 {
        2.0 * (self.cw + PAD)
    }

    fn gap(self, k: u32) -> f32 {
        if k >= 8 { HALVES } else { 0.0 }
    }

    /// The left of byte `k` of a row.
    fn cell(self, k: u32) -> f32 {
        self.first() + self.step() * k as f32 + self.gap(k)
    }

    fn text(self) -> f32 {
        self.cell(self.cols - 1) + self.step() + APART
    }

    fn width(self) -> f32 {
        self.text() + self.cols as f32 * self.cw
    }

    /// The byte of a row at `x`, in the bytes or in the text.
    fn under(self, x: f32) -> Option<u32> {
        if x >= self.text() {
            let k = ((x - self.text()) / self.cw) as u32;
            return (k < self.cols).then_some(k);
        }
        (0..self.cols).find(|&k| (self.cell(k)..self.cell(k) + self.step()).contains(&x))
    }

    /// The byte of a row nearest `x`, for a drag.
    fn nearest(self, x: f32) -> u32 {
        let last = self.cols - 1;
        self.under(x).unwrap_or(if x < self.first() {
            0
        } else if x < self.cell(8.min(last)) {
            7.min(last)
        } else {
            last
        })
    }
}

/// How many digits say how far in a row of `bytes` starts: at least six.
fn digits(bytes: u32) -> u32 {
    let bits = 32 - bytes.saturating_sub(1).leading_zeros();
    bits.div_ceil(4).max(ADDRESS_DIGITS)
}

/// The room for `cols` to a row. The scrollbar shares the trailing inset.
pub(crate) fn width(ui: &Ui, bytes: u32, cols: u32) -> f32 {
    (LEAD_INSET + Geom::of(ui, bytes, cols).width() + TRAIL_INSET.max(ui.clone_style().scrollbar_size())).ceil()
}

/// The grid. Arrows move the caret, Shift picks, digits type over, Tab
/// goes by field until there is none, and then on.
pub(crate) struct HexGrid<'a> {
    pub id: &'a str,
    /// How many bytes there are, and how many to a row: 16 or 8.
    pub bytes: u32,
    pub cols: u32,
    /// The bytes from an offset, as many as asked for.
    pub read: &'a dyn Fn(u32, u32) -> Vec<u8>,
    pub look: &'a dyn Fn(u32, u8) -> Look,
    /// The name of what is under the pointer, and what is said of it.
    pub names: &'a dyn Fn(Option<u32>) -> (String, String),
    /// Whether there is a field after the caret's, and one before it.
    pub fields: [bool; 2],
}

impl HexGrid<'_> {
    /// Draw it `w` by `h` at the cursor. `menu` draws the rows of its
    /// right-click menu.
    pub(crate) fn show(&self, ui: &Ui, caret: &mut Caret, [w, h]: [f32; 2], menu: impl FnOnce()) -> Option<HexHit> {
        caret.fit(self.bytes);
        let [x, y] = ui.cursor_screen_pos();
        let left = x + LEAD_INSET;
        let right = x + w - TRAIL_INSET;
        if right <= left || h <= 0.0 {
            end_at(ui, [x, y + h]);
            return None;
        }
        let geom = Geom::of(ui, self.bytes, self.cols);
        let over = size::BAND + space::icon();
        let (mut hit, mut pointed) = (None, None);
        if h > over {
            let body = [w - LEAD_INSET, h - over];
            ui.set_cursor_screen_pos([left, y + over]);
            scroll(ui, &format!("##{}-rows", self.id), body, || {
                hit = self.rows(ui, caret, geom, [right, body[1]], &mut pointed, menu);
            });
        }
        let _code = crate::ui::kit::words::push_code(ui);
        let dl = theme::paint();
        {
            let _clip = dl.clip([left, y], [right, y + size::BAND.min(h)]);
            for k in 0..self.cols {
                let ink = if pointed.is_some_and(|p| p % self.cols == k) { t::TEXT } else { offset_ink() };
                text(ui, &dl, left + geom.cell(k) + PAD, y, size::BAND, geom.step(), ink, &format!("{k:02X}"));
            }
            let rule = if theme::is_light() { t::LINE } else { HEADER_RULE };
            fill(&dl, [left, y + size::BAND - 1.0], [right, y + size::BAND], rule);
        }
        end_at(ui, [x, y + h]);
        hit
    }

    fn rows(&self, ui: &Ui, caret: &mut Caret, geom: Geom, [right, h]: [f32; 2], pointed: &mut Option<u32>, menu: impl FnOnce()) -> Option<HexHit> {
        // The rows move, and the grid's one part stays over what is in
        // sight of them.
        let [x, top] = ui.cursor_screen_pos();
        let seen = ui.scroll_y();
        let rows = self.bytes.div_ceil(self.cols).max(1);
        if std::mem::take(&mut caret.bring)
            && let Some(to) = in_sight(seen, (caret.at / self.cols) as f32 * size::row(), h)
        {
            ui.set_scroll_y(to);
        }
        let mouse = ui.io().mouse_pos();
        let row = ((mouse[1] - top) / size::row()).floor();
        let room = ui.content_region_avail()[0].min(right - x);
        if room <= 0.0 {
            return None;
        }
        let inside = crate::ui::kit::touch::posed().is_none() && ui.is_window_hovered() && row >= 0.0 && mouse[0] < x + room;
        *pointed = geom.under(mouse[0] - x).filter(|_| inside).map(|k| row as u32 * self.cols + k).filter(|b| *b < self.bytes);

        let (name, does) = (self.names)(*pointed);
        ui.set_cursor_screen_pos([x, top + seen]);
        let on = tight(ui, || touch(ui, &format!("##{}-bytes", self.id), [room, h], &Tip::new(&name, &does)));
        let mut hit = None;
        if on.hovered && ui.is_mouse_clicked(MouseButton::Right) {
            caret.keys = true;
            if let Some(b) = pointed.filter(|b| !(caret.span[0]..=caret.span[1]).contains(b)) {
                caret.put(b, false);
                hit = Some(HexHit::Moved { grew: false });
            }
        }
        if let Some(_menu) = menu::context(ui, self.id, &on) {
            menu();
        }
        hit = self.pressed(ui, caret, geom, &on, *pointed, [mouse[0] - x, row]).or(hit);
        hit = self.keyed(ui, caret, &on, h).or(hit);
        {
            let dl = theme::paint();
            let _clip = dl.clip([x, top + seen], [x + room, top + seen + h]);
            self.paint(ui, caret, geom, [x, top], [seen, h], *pointed, on.focused || caret.keys);
        }
        on.ring(ui, &theme::paint(), false);
        end_at(ui, [x, top + rows as f32 * size::row()]);
        hit
    }

    fn pressed(&self, ui: &Ui, caret: &mut Caret, geom: Geom, on: &Touch, pointed: Option<u32>, [x, row]: [f32; 2]) -> Option<HexHit> {
        if ui.is_mouse_clicked(MouseButton::Left) && !popup_open(ui) {
            caret.keys = on.hovered;
        }
        if on.pressed {
            caret.dragging = pointed.is_some();
            let grew = ui.io().key_shift();
            caret.put(pointed?, grew);
            return Some(HexHit::Moved { grew });
        }
        if on.hovered && pointed.is_some() && ui.is_mouse_double_clicked(MouseButton::Left) {
            return Some(HexHit::Opened);
        }
        caret.dragging &= on.held;
        if !caret.dragging {
            return None;
        }
        let row = row.clamp(0.0, (self.bytes.div_ceil(self.cols).max(1) - 1) as f32) as u32;
        let to = (row * self.cols + geom.nearest(x)).min(self.bytes.saturating_sub(1));
        if to == caret.at {
            return None;
        }
        caret.put(to, true);
        caret.bring = true;
        Some(HexHit::Moved { grew: true })
    }

    fn keyed(&self, ui: &Ui, caret: &mut Caret, on: &Touch, h: f32) -> Option<HexHit> {
        let io = ui.io();
        let mine = on.focused || (caret.keys && !keys::steering());
        if !mine || io.want_text_input() || crate::ui::kit::touch::posed().is_some() || popup_open(ui) || self.bytes == 0 {
            return None;
        }
        let key = |k: Key| if on.focused { on.key(ui, k) } else { ui.is_key_pressed(k) };
        let (command, shift) = (io.key_super() || io.key_ctrl(), io.key_shift());
        if command {
            if key(Key::A) {
                caret.span = [0, self.bytes - 1];
                return Some(HexHit::Moved { grew: true });
            }
            return if key(Key::C) {
                Some(HexHit::Copy)
            } else {
                key(Key::V).then_some(HexHit::Paste)
            };
        }
        if io.key_alt() {
            return None;
        }
        // Past the last field Tab is the window's again.
        if self.fields[usize::from(shift)] {
            keys::hold_tab();
            own(on, Key::Tab);
            if ui.is_key_pressed(Key::Tab) {
                return Some(HexHit::Field { back: shift });
            }
        }
        let (cols, last) = (i64::from(self.cols), i64::from(self.bytes - 1));
        let page = (h / size::row()).floor().max(1.0) as i64 * cols;
        let along = i64::from(caret.at) % cols;
        let steps = [
            (Key::LeftArrow, -1),
            (Key::RightArrow, 1),
            (Key::UpArrow, -cols),
            (Key::DownArrow, cols),
            (Key::PageUp, -page),
            (Key::PageDown, page),
            (Key::Home, -along),
            (Key::End, cols - 1 - along),
        ];
        // Every key is asked, so that each stays the grid's.
        let by = steps.into_iter().fold(None, |by, (k, step)| if key(k) { Some(step) } else { by });
        if let Some(by) = by {
            caret.put((i64::from(caret.at) + by).clamp(0, last) as u32, shift);
            caret.bring = true;
            return Some(HexHit::Moved { grew: shift });
        }
        if key(Key::Enter) {
            return Some(HexHit::Opened);
        }
        // Escape leaves the one byte.
        if ui.is_key_pressed(Key::Escape) && caret.len() > 1 {
            caret.put(caret.at, false);
            return None;
        }
        let digits: Vec<u8> = typed_now().chars().filter_map(|c| c.to_digit(16)).map(|d| d as u8).collect();
        (!digits.is_empty()).then_some(HexHit::Digits(digits))
    }

    #[allow(clippy::too_many_arguments)]
    fn paint(&self, ui: &Ui, caret: &Caret, geom: Geom, [x, top]: [f32; 2], [seen, h]: [f32; 2], pointed: Option<u32>, mine: bool) {
        let first = (seen / size::row()).floor().max(0.0) as u32;
        let last = (((seen + h) / size::row()).ceil().max(0.0) as u32).min(self.bytes.div_ceil(self.cols));
        let from = first * self.cols;
        if last <= first {
            return;
        }
        let bytes = (self.read)(from, ((last - first) * self.cols).min(self.bytes - from));
        let _code = crate::ui::kit::words::push_code(ui);
        let dl = theme::paint();
        let down = crate::ui::kit::words::text_top(ui, 0.0, size::row());
        let mut words = String::new();
        for (n, row) in bytes.chunks(self.cols as usize).enumerate() {
            let start = from + n as u32 * self.cols;
            let y = top + (start / self.cols) as f32 * size::row();
            let put = |at: f32, ink: [f32; 4], words: &str| dl.add_text([x + at, y + down], theme::ink(ink), words);
            words.clear();
            let _ = write!(words, "{start:0width$X}", width = geom.digits as usize);
            put(0.0, offset_ink(), &words);
            let pick_top = mid(y, size::row(), PICK_HEIGHT);
            for (k, &b) in row.iter().enumerate() {
                let (k, at) = (k as u32, start + k as u32);
                let look = (self.look)(at, b);
                let picked = (caret.span[0]..=caret.span[1]).contains(&at);
                let hex = geom.cell(k);
                let ascii = geom.text() + k as f32 * geom.cw;
                let ground = match (picked, look.found, look.changed) {
                    (true, ..) => theme::FLAT_BUTTON,
                    (_, true, _) => theme::faded(t::GOLD, FOUND),
                    (_, _, true) => theme::faded(t::LINK, CHANGED),
                    _ => theme::FLAT_BUTTON,
                };
                if picked {
                    fill(&dl, [x + hex, pick_top], [x + hex + geom.step(), pick_top + PICK_HEIGHT], t::SELECTED);
                }
                for (left, w) in [(x + hex, geom.step()), (x + ascii, geom.cw)] {
                    let (a, b) = ([left, y], [left + w, y + size::row()]);
                    fill(&dl, a, b, ground);
                    if pointed == Some(at) {
                        fill(&dl, a, b, t::OVER_ANY);
                    }
                }
                words.clear();
                let _ = write!(words, "{b:02X}");
                let ink = if picked { t::ON_SELECTED } else { byte_ink(look.ink) };
                put(hex + PAD, ink, &words);
                words.clear();
                words.push(if b.is_ascii_graphic() || b == b' ' { b as char } else { '\u{b7}' });
                put(ascii, t::DIM, &words);
                if at == caret.at && mine {
                    let left = x + hex;
                    line(&dl, [left, pick_top], [left + geom.step(), pick_top + PICK_HEIGHT], t::ON_SELECTED);
                    // Under the digit the next one typed takes.
                    let digit = left + PAD + if caret.low { geom.cw } else { 0.0 };
                    let underline = pick_top + PICK_HEIGHT - 3.0;
                    fill(&dl, [digit, underline], [digit + geom.cw, underline + 1.0], t::ON_SELECTED);
                }
            }
        }
    }
}

fn offset_ink() -> [f32; 4] {
    if theme::is_light() { t::DIM } else { OFFSET_INK }
}

fn byte_ink(ink: [f32; 4]) -> [f32; 4] {
    if theme::is_light() {
        ink
    } else if ink == t::DISABLED {
        ZERO_INK
    } else if ink == theme::BYTES_PAD {
        OFFSET_INK
    } else {
        ink
    }
}

/// The grid has `key` for as long as this is said: Tab, which goes to the
/// next part of the window even while no part has the ring.
fn own(on: &Touch, key: Key) {
    // SAFETY: names the key's owner on the UI thread's context.
    unsafe { sys::igSetKeyOwner(key as sys::ImGuiKey, on.id, 0) };
}

/// Where a room `h` tall scrolled to `seen` goes for a row at `y` to be in
/// it, if it is not. A row far off lands a third of the way down.
fn in_sight(seen: f32, y: f32, h: f32) -> Option<f32> {
    let foot = y + size::row() - h;
    if y >= seen && foot <= seen {
        return None;
    }
    let near = (y - seen).abs() < h || (foot - seen).abs() < h;
    Some(if !near { y - (h / 3.0).floor() } else if y < seen { y } else { foot }.max(0.0))
}

/// What each colour of the bytes is, two to a row.
pub(crate) fn colours(ui: &Ui, list: &[([f32; 4], &str)]) {
    let [x, y] = ui.cursor_screen_pos();
    let y = y + space::GROUP;
    let half = ((ui.content_region_avail()[0] - space::edge()) * 0.5).floor();
    let dl = theme::paint();
    for (n, (colour, words)) in list.iter().enumerate() {
        let (left, top) = (x + space::edge() + half * (n % 2) as f32, y + size::row() * (n / 2) as f32);
        let at = [left, mid(top, size::row(), SWATCH)];
        fill(&dl, at, at.map(|v| v + SWATCH), byte_ink(*colour));
        let gap = SWATCH + space::WORD;
        text(ui, &dl, left + gap, top, size::row(), half - gap - space::icon(), t::LABEL, words);
    }
    end_at(ui, [x, y + size::row() * list.len().div_ceil(2) as f32]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button, Step};
    use crate::ui::kit::page::{WHOLE, sample_bytes, show_part};

    #[test]
    fn a_press_finds_its_byte_in_the_bytes_and_in_the_text() {
        let g = Geom { cw: 7.0, digits: 6, cols: 16 };
        assert_eq!((g.first(), g.step()), (64.0, 22.0));
        assert_eq!(g.under(20.0), None, "how far in the row is");
        assert_eq!(g.under(63.0), None);
        assert_eq!(g.under(64.0), Some(0));
        assert_eq!(g.under(g.cell(7) + 21.0), Some(7));
        assert_eq!(g.under(g.cell(8) - 1.0), None, "between the halves");
        assert_eq!(g.under(g.cell(15)), Some(15));
        assert_eq!(g.under(g.text() + 3.0 * 7.0 + 1.0), Some(3));
        assert_eq!(g.under(g.width() + 1.0), None);
        // A drag off the row keeps to its ends.
        assert_eq!((g.nearest(0.0), g.nearest(g.cell(8) - 1.0), g.nearest(9e3)), (0, 7, 15));
        let g = Geom { cols: 8, ..g };
        assert_eq!(g.width(), g.first() + 8.0 * 22.0 + APART + 8.0 * 7.0);
        assert_eq!((g.under(g.cell(7)), g.nearest(9e3)), (Some(7), 7));
        assert_eq!([digits(20), digits(0x100_0000), digits(0x100_0001)], [6, 6, 7]);
        let g = Geom { digits: 8, ..g };
        assert_eq!(g.first(), 78.0);
        assert_eq!(g.under(g.first()), Some(0));
    }

    #[test]
    fn typing_goes_on_through_the_bytes_picked_and_out_of_them() {
        let mut c = Caret::default();
        c.pick(4, 2);
        assert_eq!((c.at(), c.span(), c.len()), (4, (4, 5), 2));
        assert!(!c.typed(8) && c.low(), "the first digit stays on its byte");
        assert!(!c.typed(8) && !c.low());
        assert_eq!((c.at(), c.span()), (5, (4, 5)));
        c.typed(8);
        assert!(c.typed(8), "out of them");
        assert_eq!((c.at(), c.span()), (6, (6, 6)));
        // The last byte is typed over again.
        c.pick(7, 1);
        c.typed(8);
        assert!(!c.typed(8));
        assert_eq!(c.at(), 7);
        // A byte picked is widened to its field, with the caret kept.
        c.put(6, false);
        c.about(4, 4);
        assert_eq!((c.at(), c.span()), (6, (4, 7)));
        c.about(0, 4);
        assert_eq!(c.span(), (4, 7), "not one it is not in");
        c.fit(5);
        assert_eq!((c.at(), c.span()), (4, (4, 4)));
    }

    #[test]
    fn a_row_out_of_sight_is_brought_into_it() {
        assert_eq!(in_sight(100.0, 120.0, 200.0), None);
        assert_eq!(in_sight(100.0, 80.0, 200.0), Some(80.0));
        assert_eq!(in_sight(100.0, 300.0, 200.0), Some(120.0));
        assert_eq!(in_sight(0.0, 2000.0, 300.0), Some(1900.0));
    }

    #[test]
    fn the_keys_move_the_caret_and_type_over_its_byte() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::new(WHOLE, 1.0).unwrap();
        let mut app = App::new();
        app.open_page("kit").unwrap();
        show_part(4);
        let mut run = |steps: &[Step]| {
            for step in steps {
                h.step(&mut app, step).unwrap();
                h.step(&mut app, &Step::Wait(1)).unwrap();
            }
        };
        run(&[Step::Wait(3), Step::Click("##kit-hex-bytes@100,30".into(), Button::Left), Step::Key(Key::Home, 1)]);
        assert_eq!(sample_bytes(|b| (b.caret.at(), b.bytes[16])), (16, 0x10));
        run(&[Step::Type("ab".into())]);
        assert_eq!(sample_bytes(|b| (b.caret.at(), b.bytes[16], b.bytes[17])), (17, 0xab, 0x11));
        run(&[Step::Key(Key::DownArrow, 1), Step::Key(Key::LeftArrow, 1)]);
        assert_eq!(sample_bytes(|b| b.caret.at()), 32);
        // Tab goes to the next field, and it is picked whole.
        run(&[Step::Key(Key::UpArrow, 2), Step::Key(Key::Tab, 1)]);
        assert_eq!(sample_bytes(|b| b.caret.span()), (4, 7));
    }
}
