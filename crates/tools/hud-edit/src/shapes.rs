//! One HUD in several windows at once: at 4:3, 16:9 and 21:9, and in each
//! as one player, two and four see it (docs/tools/hud-edit/hud-editor.md,
//! "Every shape").
//!
//! The game lays a HUD out at 640 by 480 and has no other place for a
//! piece on a wide window. What it does there is move each piece by the
//! point of its view it is held to ([`canvas_fit::anchor_fit`], which this
//! calls and does not repeat), so a sheet is drawn from the 640 by 480
//! pictures: every pixel of one goes where its piece goes.
//!
//! The windows are 480 lines high, so a HUD pixel is a pixel of the sheet
//! and a piece moves across and never down.

pub use canvas_fit::Anchor;

use crate::layout::Mode;
use crate::place::{Frame, Rect};
use crate::render::{Canvas, Cover, H, Placed, W};

/// A shape of the window, `size` pixels at 480 lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    pub name: &'static str,
    pub size: [u32; 2],
}

pub const WINDOWS: [Window; 3] = [
    Window { name: "4:3", size: [640, 480] },
    Window { name: "16:9", size: [853, 480] },
    Window { name: "21:9", size: [1120, 480] },
];

impl Window {
    /// The shape of a window of `pixels`, at the 480 lines a sheet has.
    pub fn of(name: &'static str, pixels: [u32; 2]) -> Self {
        let [w, h] = pixels.map(|v| v.max(1) as f32);
        Self { name, size: [(w * H as f32 / h).round().clamp(1.0, MOST as f32) as u32, H] }
    }
}

/// The widest a window of a sheet is.
pub(crate) const MOST: u32 = 2400;

/// Clear pixels between the cells.
pub const GAP: u32 = 32;

/// Leave a line under each row for window names, even at one eighth size.
const ROW_GAP: u32 = 160;

/// What of a widget's anchor and flags holds it on a window that is not
/// 4:3: its corner, or for a converted widget the middle its flags name
/// (`render_bridge::native_hud::walk`, `widget_fit`). A widget that
/// follows the aim is held to the middle here.
pub fn held_by(anchor: u16, flags: u16) -> Anchor {
    use tags::hud_fit;
    match (anchor, flags & hud_fit::MASK) {
        (1, hud_fit::TOP) => Anchor::Top,
        (1, hud_fit::CENTRE) => Anchor::Centre,
        (2, hud_fit::BOTTOM) => Anchor::Bottom,
        _ => Anchor::hud(anchor.into(), [f32::NAN; 2]),
    }
}

/// One player's view of a mode, at 640 by 480.
fn view(mode: Mode) -> [f32; 4] {
    let [w, h] = [W as f32, H as f32];
    match mode {
        Mode::Full => [0.0, 0.0, w, h],
        Mode::Half => [0.0, 0.0, w, h / 2.0],
        Mode::Quarter => [0.0, 0.0, w / 2.0, h / 2.0],
    }
}

/// How far right of its place at 640 by 480 the game draws what is held at
/// `anchor`, in one player's view on `window`. `pinned` is the setting HUD
/// Position: to the window's edges, or in the 4:3 box in its middle.
pub fn shift(window: Window, mode: Mode, anchor: Anchor, pinned: bool) -> i32 {
    let [w, h] = window.size;
    let art = canvas_fit::stretch_ratio((w, h)).map_or(1.0, f32::recip);
    let [_, _, across, _] = canvas_fit::anchor_fit(anchor, view(mode), art, art, pinned);
    (across * w as f32 / W as f32).round() as i32
}

/// One view of the sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    /// Its number among the windows of the sheet.
    pub window: usize,
    pub of: Window,
    pub mode: Mode,
    /// Its top left on the sheet, and its size.
    pub at: [u32; 2],
    pub size: [u32; 2],
}

impl Cell {
    fn new(window: usize, of: Window, mode: Mode, at: [u32; 2]) -> Self {
        let [_, _, w, h] = view(mode);
        let wide = w * of.size[0] as f32 / W as f32;
        Self { window, of, mode, at, size: [wide.round() as u32, h as u32] }
    }

    /// From a place at 640 by 480 to one on the sheet, for what is held at
    /// `anchor`.
    pub fn offset(&self, anchor: Anchor, pinned: bool) -> [i32; 2] {
        [self.at[0] as i32 + shift(self.of, self.mode, anchor, pinned), self.at[1] as i32]
    }

    /// The frame the HUD's corners are counted from, on the sheet.
    pub fn frame(&self, pinned: bool) -> Rect {
        let r = Frame::for_mode(self.mode).rect();
        let [left, top] = self.offset(Anchor::TopLeft, pinned).map(|v| v as f32);
        let [right, _] = self.offset(Anchor::TopRight, pinned).map(|v| v as f32);
        Rect { x0: r.x0 + left, y0: r.y0 + top, x1: r.x1 + right, y1: r.y1 + top }
    }
}

/// Where each cell of a sheet of `windows` in `modes` goes, and how large
/// the sheet is. A HUD has one row per window and a column per player count.
/// Menus and other single-mode sheets pair the windows across a common gap.
pub fn cells(windows: &[Window], modes: &[Mode]) -> (Vec<Cell>, [u32; 2]) {
    let modes = if modes.is_empty() { &[Mode::Full][..] } else { modes };
    let paired = modes.len() == 1;
    let across = if paired { 2 } else { modes.len() };
    let mut out = Vec::with_capacity(windows.len() * modes.len());
    let mut widths = vec![0; across];
    let mut height = 0;
    for (n, &window) in windows.iter().enumerate() {
        for &mode in modes {
            let cell = Cell::new(n, window, mode, [0, 0]);
            let col = out.len() % across;
            widths[col] = widths[col].max(cell.size[0]);
            height = height.max(cell.size[1]);
            out.push(cell);
        }
    }
    for (row, cells) in out.chunks_mut(across).enumerate() {
        let mut x = 0;
        let single = paired && cells.len() == 1 && row > 0;
        for (col, (cell, &width)) in cells.iter_mut().zip(&widths).enumerate() {
            let spare = width - cell.size[0];
            let inset = match (paired, single, col) {
                (false, ..) => spare / 2,
                (_, true, _) => (spare + GAP + widths[1]) / 2,
                (_, _, 0) => spare,
                _ => 0,
            };
            cell.at = [x + inset, row as u32 * (height + ROW_GAP) + height - cell.size[1]];
            x += width + GAP;
        }
    }
    let far = |i: usize| out.iter().map(|c| c.at[i] + c.size[i]).max().unwrap_or(0);
    let size = [far(0), far(1)];
    (out, size)
}

/// What one piece of a picture covers, and where it is held.
#[derive(Clone, Copy, Debug)]
pub struct Held<'a> {
    pub anchor: Anchor,
    pub rect: Option<Rect>,
    pub cover: Option<&'a Cover>,
}

impl<'a> From<&'a Placed> for Held<'a> {
    fn from(p: &'a Placed) -> Self {
        Held { anchor: p.held, rect: p.rect.filter(|_| p.drawn), cover: p.cover.as_ref() }
    }
}

/// Every view of a HUD, side by side. What is between the cells is clear.
pub struct Sheet {
    pub canvas: Canvas,
    pub cells: Vec<Cell>,
    pub pinned: bool,
}

impl Sheet {
    /// Every cell of [`WINDOWS`] empty.
    pub fn new(modes: &[Mode], pinned: bool) -> Self {
        Self::over(&WINDOWS, modes, pinned)
    }

    /// Every cell of `windows` empty.
    pub fn over(windows: &[Window], modes: &[Mode], pinned: bool) -> Self {
        let (cells, [width, height]) = cells(windows, modes);
        let mut canvas = Canvas { width, height, rgba: vec![0; (width * height * 4) as usize] };
        for c in &cells {
            for y in 0..c.size[1] {
                for x in 0..c.size[0] {
                    let i = (((c.at[1] + y) * width + c.at[0] + x) * 4) as usize;
                    canvas.rgba[i..i + 4].copy_from_slice(&Canvas::behind(x, y));
                }
            }
        }
        Self { canvas, cells, pinned }
    }

    /// Put the picture `from` of `mode` in each of its cells. `held` has
    /// its pieces, the last on top; what none of them drew is held at
    /// `rest`.
    pub fn put(&mut self, mode: Mode, from: &Canvas, held: &[Held<'_>], rest: Anchor) {
        if [from.width, from.height] != [W, H] {
            return;
        }
        let mut anchors = vec![rest];
        let owner = owners(held, &mut anchors);
        let [_, _, wide, high] = view(mode).map(|v| v as u32);
        for c in self.cells.iter().filter(|c| c.mode == mode) {
            let by: Vec<i32> = anchors.iter().map(|a| shift(c.of, mode, *a, self.pinned)).collect();
            for y in 0..high {
                for x in 0..wide {
                    let n = (y * W + x) as usize;
                    let texel = &from.rgba[n * 4..n * 4 + 4];
                    if *texel == Canvas::behind(x, y) {
                        continue;
                    }
                    let to = x as i32 + by[usize::from(owner[n])];
                    if to >= 0 && to < c.size[0] as i32 {
                        let i = (((c.at[1] + y) * self.canvas.width + c.at[0] + to as u32) * 4) as usize;
                        self.canvas.rgba[i..i + 4].copy_from_slice(texel);
                    }
                }
            }
        }
    }
}

impl Sheet {
    /// Put the picture of a menu, 640 by 480 in RGBA, in the middle of each
    /// cell, where the game keeps it (`render_bridge::ui_layout::menu_fit`).
    /// `wide` is its background alone, which the game draws across the whole
    /// window. Without one the margins stay empty.
    pub fn put_menu(&mut self, from: &[u8], wide: Option<&[u8]>) {
        let whole = (W * H * 4) as usize;
        if from.len() != whole || wide.is_some_and(|w| w.len() != whole) {
            return;
        }
        let texel = |of: &[u8], x: u32, y: u32| -> [u8; 4] {
            let n = ((y * W + x) * 4) as usize;
            [of[n], of[n + 1], of[n + 2], of[n + 3]]
        };
        for c in &self.cells {
            // A window that is not as wide as the menu cuts its sides.
            let by = shift(c.of, c.mode, Anchor::Centre, self.pinned);
            for y in 0..c.size[1] {
                let row = (c.at[1] + y) * self.canvas.width + c.at[0];
                let mut put = |x: u32, colour: [u8; 4]| {
                    let i = ((row + x) * 4) as usize;
                    self.canvas.rgba[i..i + 4].copy_from_slice(&colour);
                };
                if let Some(wide) = wide {
                    (0..c.size[0]).for_each(|x| put(x, texel(wide, x * W / c.size[0], y)));
                }
                for x in 0..W {
                    let (to, colour) = (x as i32 + by, texel(from, x, y));
                    if (0..c.size[0] as i32).contains(&to) && wide.is_none_or(|w| texel(w, x, y) != colour) {
                        put(to as u32, colour);
                    }
                }
            }
        }
    }
}

/// Which of `anchors` holds each pixel: that of the top piece that covers
/// it, else of the top one it is in the box of (a soft edge), else the
/// first. The anchors of `held` are added to them.
fn owners(held: &[Held<'_>], anchors: &mut Vec<Anchor>) -> Vec<u8> {
    let mut owner = vec![0_u8; (W * H) as usize];
    let ids: Vec<u8> = held
        .iter()
        .map(|p| {
            let n = anchors.iter().position(|a| *a == p.anchor).unwrap_or_else(|| {
                anchors.push(p.anchor);
                anchors.len() - 1
            });
            n as u8
        })
        .collect();
    for (p, id) in held.iter().zip(&ids) {
        let Some([x0, y0, x1, y1]) = p.rect.map(|r| r.pixels()) else { continue };
        for y in y0.clamp(0, H as i32)..y1.clamp(0, H as i32) {
            let row = y as usize * W as usize;
            let [from, to] = [x0, x1].map(|x| row + x.clamp(0, W as i32) as usize);
            if from < to {
                owner[from..to].fill(*id);
            }
        }
    }
    for (p, id) in held.iter().zip(&ids) {
        for n in p.cover.into_iter().flat_map(Cover::pixels) {
            if let Some(o) = owner.get_mut(n) {
                *o = *id;
            }
        }
    }
    owner
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: [u8; 4] = [200, 20, 20, 255];
    const BLUE: [u8; 4] = [20, 20, 200, 255];

    fn pixel(s: &Sheet, cell: usize, x: i32, y: u32) -> [u8; 4] {
        let c = s.cells[cell];
        let i = (((c.at[1] + y) * s.canvas.width + (c.at[0] as i32 + x) as u32) * 4) as usize;
        s.canvas.rgba[i..i + 4].try_into().unwrap()
    }

    fn block(on: &mut Canvas, r: Rect, colour: [u8; 4]) -> Cover {
        let [x0, y0, x1, y1] = r.pixels();
        for y in y0..y1 {
            for x in x0..x1 {
                on.blend(x, y, colour);
            }
        }
        Cover::rect(&r)
    }

    #[test]
    fn a_corner_keeps_its_distance_from_the_edge_of_every_window() {
        for window in WINDOWS {
            for mode in Mode::ALL {
                let [_, _, w, _] = view(mode);
                let wide = (w * window.size[0] as f32 / W as f32).round() as i32;
                let more = wide - w as i32;
                let at = |a, pinned| shift(window, mode, a, pinned);
                assert_eq!([at(Anchor::TopLeft, true), at(Anchor::BottomLeft, true)], [0, 0]);
                assert!((at(Anchor::TopRight, true) - more).abs() <= 1, "{window:?} {mode:?}");
                // In the box in the middle nothing leaves the others.
                let middle = at(Anchor::Centre, true);
                assert!((middle * 2 - more).abs() <= 1, "{window:?} {mode:?}");
                for a in Anchor::HELD {
                    assert_eq!(at(a, false), middle, "{window:?} {mode:?} {a:?}");
                }
            }
        }
    }

    #[test]
    fn a_4_3_window_is_the_picture_itself() {
        let mut from = Canvas::backdrop();
        let rect = Rect { x0: 500.0, y0: 40.0, x1: 520.0, y1: 50.0 };
        let cover = block(&mut from, rect, RED);
        let mut sheet = Sheet::new(&[Mode::Full], true);
        sheet.put(Mode::Full, &from, &[Held { anchor: Anchor::TopRight, rect: Some(rect), cover: Some(&cover) }], Anchor::Centre);
        for y in 0..H {
            for x in 0..W {
                let i = ((y * W + x) * 4) as usize;
                assert_eq!(pixel(&sheet, 0, x as i32, y), from.rgba[i..i + 4], "{x}, {y}");
            }
        }
    }

    #[test]
    fn a_piece_goes_with_its_own_corner_and_leaves_nothing_behind() {
        let mut from = Canvas::backdrop();
        let [a, b] = [Rect { x0: 60.0, y0: 40.0, x1: 80.0, y1: 50.0 }, Rect { x0: 560.0, y0: 40.0, x1: 580.0, y1: 50.0 }];
        let covers = [block(&mut from, a, RED), block(&mut from, b, BLUE)];
        let held = [
            Held { anchor: Anchor::TopLeft, rect: Some(a), cover: Some(&covers[0]) },
            Held { anchor: Anchor::TopRight, rect: Some(b), cover: Some(&covers[1]) },
        ];
        let mut sheet = Sheet::new(&[Mode::Full], true);
        sheet.put(Mode::Full, &from, &held, Anchor::Centre);
        assert_eq!(pixel(&sheet, 2, 60, 45), RED);
        assert_eq!(pixel(&sheet, 2, 560 + 480, 45), BLUE);
        assert_eq!(pixel(&sheet, 2, 560, 45), Canvas::behind(560, 45));
    }

    #[test]
    fn a_soft_edge_goes_with_the_piece_it_is_in_the_box_of() {
        let mut from = Canvas::backdrop();
        let rect = Rect { x0: 560.0, y0: 40.0, x1: 580.0, y1: 50.0 };
        from.blend(570, 45, [255, 255, 255, 60]);
        let soft = Cover::new();
        let mut sheet = Sheet::new(&[Mode::Full], true);
        sheet.put(Mode::Full, &from, &[Held { anchor: Anchor::TopRight, rect: Some(rect), cover: Some(&soft) }], Anchor::TopLeft);
        assert_ne!(pixel(&sheet, 1, 570 + 213, 45), Canvas::behind(570 + 213, 45));
        assert_eq!(pixel(&sheet, 1, 570, 45), Canvas::behind(570, 45));
    }

    #[test]
    fn a_menu_stays_in_the_middle_and_its_background_goes_to_the_edges() {
        let fill = |colour: [u8; 4]| colour.repeat((W * H) as usize);
        let wide = fill(BLUE);
        let mut from = wide.clone();
        let n = ((100 * W + 10) * 4) as usize;
        from[n..n + 4].copy_from_slice(&RED);
        let mut sheet = Sheet::new(&[Mode::Full], true);
        sheet.put_menu(&from, Some(&wide));
        assert_eq!(pixel(&sheet, 0, 10, 100), RED);
        assert_eq!(pixel(&sheet, 2, 10 + 240, 100), RED);
        for x in [0, 10, 560, 1119] {
            assert_eq!(pixel(&sheet, 2, x, 100), BLUE, "{x}");
        }
        let mut bare = Sheet::new(&[Mode::Full], true);
        bare.put_menu(&from, None);
        assert_eq!(pixel(&bare, 2, 10 + 240, 100), RED);
        assert_eq!(pixel(&bare, 2, 240, 100), BLUE);
        assert_eq!(pixel(&bare, 2, 239, 100), Canvas::behind(239, 100));
    }

    #[test]
    fn each_window_has_an_even_row_and_each_player_count_a_column() {
        let mut windows = WINDOWS.to_vec();
        windows.push(Window::of("Phone", [2556, 1179]));
        let (grid, _) = cells(&windows, &Mode::ALL);
        let twice_centre = |c: &Cell| 2 * c.at[0] + c.size[0];
        for (row, group) in grid.chunks_exact(Mode::ALL.len()).enumerate() {
            for (col, cell) in group.iter().enumerate() {
                assert_eq!((cell.window, cell.mode), (row, Mode::ALL[col]));
                assert!(twice_centre(cell).abs_diff(twice_centre(&grid[col])) <= 1);
                assert_eq!(cell.at[1] + cell.size[1], H + row as u32 * (H + ROW_GAP));
            }
        }
        let (menus, _) = cells(&windows, &[Mode::Full]);
        assert_eq!(menus[1].at[0], menus[3].at[0]);
        for pair in menus.chunks_exact(2) {
            assert_eq!(pair[0].at[1], pair[1].at[1]);
            assert_eq!(pair[0].at[0] + pair[0].size[0] + GAP, pair[1].at[0]);
        }
    }

    #[test]
    fn no_cell_lies_over_another() {
        for modes in [&Mode::ALL[..], &[Mode::Full]] {
            let (cells, size) = cells(&WINDOWS, modes);
            assert_eq!(cells.len(), WINDOWS.len() * modes.len());
            for (n, a) in cells.iter().enumerate() {
                assert!((0..2).all(|i| a.at[i] + a.size[i] <= size[i]));
                for b in &cells[n + 1..] {
                    let apart = (0..2).any(|i| a.at[i] + a.size[i] + GAP <= b.at[i] || b.at[i] + b.size[i] + GAP <= a.at[i]);
                    assert!(apart, "{a:?} {b:?}");
                }
            }
        }
    }

    #[test]
    fn a_window_of_any_size_is_a_sheet_of_one_cell() {
        let phone = Window::of("Phone", [2556, 1179]);
        assert_eq!(phone.size, [1041, 480]);
        assert_eq!(Window::of("4:3", [1600, 1200]), WINDOWS[0]);
        for mode in Mode::ALL {
            let sheet = Sheet::over(&[phone], &[mode], true);
            assert_eq!((sheet.cells.len(), sheet.cells[0].mode, sheet.cells[0].at), (1, mode, [0, 0]));
            assert_eq!([sheet.canvas.width, sheet.canvas.height], sheet.cells[0].size);
        }
        // Narrower than the menu: its sides are cut, and nothing wraps round.
        let mut tall = Sheet::over(&[Window::of("Tall", [480, 480])], &[Mode::Full], true);
        let from = RED.repeat((W * H) as usize);
        tall.put_menu(&from, None);
        assert_eq!(pixel(&tall, 0, 0, 0), RED);
    }

    #[test]
    fn the_frame_goes_to_the_edges_or_stays_in_the_middle() {
        let (cells, _) = cells(&WINDOWS, &[Mode::Full]);
        let wide = cells[2];
        let [pinned, boxed] = [true, false].map(|p| wide.frame(p));
        let from = |r: &Rect| [r.x0 - wide.at[0] as f32, wide.at[0] as f32 + wide.size[0] as f32 - r.x1];
        assert_eq!(from(&pinned), [48.0, 48.0]);
        assert_eq!(from(&boxed), [288.0, 288.0]);
        assert_eq!(boxed.width(), 544.0);
    }

    #[test]
    fn a_converted_widget_is_held_where_its_flags_say() {
        use tags::hud_fit;
        assert_eq!(held_by(1, hud_fit::TOP | 3), Anchor::Top);
        assert_eq!(held_by(1, hud_fit::CENTRE), Anchor::Centre);
        assert_eq!(held_by(2, hud_fit::BOTTOM), Anchor::Bottom);
        assert_eq!(held_by(3, hud_fit::BOTTOM), Anchor::BottomRight);
        assert_eq!(held_by(0, 0), Anchor::TopRight);
        assert_eq!(held_by(4, 0), Anchor::Centre);
    }
}
