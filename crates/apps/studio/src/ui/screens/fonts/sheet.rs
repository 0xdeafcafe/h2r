//! The sheet: every character of the open font that the search found, side
//! by side on the lines they stand on, a pixel of the font a whole number
//! of points. The whole sheet is one stop of the keyboard, whose arrows go
//! from one character to the next.

use std::collections::HashMap;
use std::sync::Arc;

use dear_imgui_rs::{Key, MouseButton, Ui};

use super::{Ask, bare, named, once};
use crate::app::font_edit::OpenFont;
use crate::app::map_pack::Picture;
use crate::theme;
use crate::ui::kit::popup_anchor::Rect;
use crate::ui::interact;
use crate::ui::kit::easel::square;
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::layout::Area;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size};
use crate::ui::kit::touch::{fill, label, line, touch};
use crate::ui::shell::Cx;

/// How large a pixel of the font may be.
pub(super) const ZOOMS: [&str; 6] = ["1×", "2×", "3×", "4×", "6×", "8×"];
const POINTS: [f32; 6] = [1.0, 2.0, 3.0, 4.0, 6.0, 8.0];
/// What the GPU has it as: a picture for every so many characters, with so
/// many of them side by side.
const KEY: &str = "fonts/sheet-";
const PART: usize = 256;
const COLUMNS: usize = 16;
/// Between two characters.
const GAP: f32 = size::DIALOG_BORDER;
const INSET_COLUMNS: usize = 9;
const INSET_ROW_AT_2X: f32 = size::WAVE_TRACK;

pub(super) struct Sheet {
    pub(super) zoom: usize,
    pub(super) has_keys: bool,
    /// Bring the one picked into sight.
    go: bool,
    /// The pictures are of the font as it was.
    stale: bool,
    parts: HashMap<usize, Arc<Picture>>,
    /// One character's room, in pixels.
    cell: [u32; 2],
    /// How much of a step a pinch has gone.
    pinch: f32,
}

impl Default for Sheet {
    fn default() -> Self {
        Self { zoom: 1, has_keys: false, go: true, stale: true, parts: HashMap::new(), cell: [1; 2], pinch: 0.0 }
    }
}

/// How the sheet is laid in the pane.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Laid {
    /// From one character to the next.
    pitch: [f32; 2],
    image: [f32; 2],
    across: usize,
    count: usize,
}

impl Laid {
    fn new(cell: [u32; 2], points: f32, width: f32, count: usize) -> Self {
        let image = cell.map(|side| side as f32 * points);
        let pitch = image.map(|side| side + GAP);
        Self { pitch, image, across: ((width - GAP) / pitch[0]).floor().max(1.0) as usize, count }
    }

    fn inset(mut self, width: f32, points: f32) -> Self {
        self.across = self.across.min(INSET_COLUMNS);
        self.pitch[0] = self.pitch[0].max((width - GAP) / self.across as f32);
        self.pitch[1] = self.pitch[1].max(INSET_ROW_AT_2X * points / POINTS[1] + GAP);
        self
    }

    fn rows(&self) -> usize {
        self.count.div_ceil(self.across)
    }

    /// Where character `n` is, from the sheet's corner.
    fn at(&self, n: usize) -> [f32; 2] {
        [GAP + (n % self.across) as f32 * self.pitch[0], GAP + (n / self.across) as f32 * self.pitch[1]]
    }

    /// The one `p` from the sheet's corner.
    fn under(&self, p: [f32; 2]) -> Option<usize> {
        let [x, y] = [0, 1].map(|i| ((p[i] - GAP) / self.pitch[i]).floor());
        if x < 0.0 || y < 0.0 || x as usize >= self.across {
            return None;
        }
        Some(y as usize * self.across + x as usize).filter(|n| *n < self.count)
    }

    /// The one a key goes to from `at`: so many on, or a row up or down. Past
    /// the last whole row it is the last one.
    fn step(&self, at: Option<usize>, by: isize, rows: isize) -> Option<usize> {
        let Some(at) = at else { return beside(None, 0, self.count) };
        let to = at as isize + by + rows * self.across as isize;
        let same_row = at / self.across == (self.count.max(1) - 1) / self.across;
        if rows < 0 && to < 0 || rows > 0 && same_row {
            // A page up or down goes as far as there is.
            let column = at % self.across;
            return if rows < -1 { Some(column) } else { Some(at) };
        }
        Some(to.clamp(0, self.count as isize - 1) as usize)
    }
}

/// The one `by` further on than `at`, of `count`: the first when none is
/// picked.
pub(super) fn beside(at: Option<usize>, by: isize, count: usize) -> Option<usize> {
    let last = count.checked_sub(1)?;
    Some(at.map_or(0, |at| at.saturating_add_signed(by).min(last)))
}

impl Sheet {
    /// The font was changed, or the search finds others (`moved`).
    pub(super) fn another(&mut self, moved: bool) {
        self.stale = true;
        self.go |= moved;
    }

    pub(super) fn go(&mut self) {
        self.go = true;
    }

    pub(super) fn zoom_to(&mut self, n: usize) {
        self.zoom = n.min(POINTS.len() - 1);
        self.go = true;
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, found: &[u16], inset: bool) -> Option<Ask> {
        let (ui, room) = (cx.ui, cx.room);
        if std::mem::take(&mut self.stale) {
            // Before anything of this frame is drawn with them.
            cx.studio.map_list.forget(cx.gpu, KEY);
            self.parts.clear();
            self.cell = cx.app.font_edit.open.as_ref().map_or([1; 2], OpenFont::cell);
        }
        let mut ask = None;
        let id = if inset { "##fonts-inset" } else { "##fonts-sheet" };
        Area::here(ui, room).scroll(ui, id, |column| column.put(|width| ask = self.cells(cx, found, [width, room[1]], inset)));
        ask
    }

    fn cells(&mut self, cx: &mut Cx<'_, '_>, found: &[u16], room: [f32; 2], inset: bool) -> Option<Ask> {
        let ui = cx.ui;
        let [x, y] = Area::here(ui, room).corners().0;
        let wide = room[0];
        let points = POINTS[self.zoom];
        let laid = Laid::new(self.cell, points, wide, found.len());
        let laid = if inset { laid.inset(wide, points) } else { laid };
        let tall = GAP + laid.rows() as f32 * laid.pitch[1];
        let picked = found.iter().position(|u| Some(*u) == cx.app.font_edit.unit);

        let mouse = ui.io().mouse_pos();
        let under = laid.under([mouse[0] - x, mouse[1] - y]);
        let name = under.map_or_else(|| "Characters".to_owned(), |n| named(found[n]));
        let does = under.map_or("The arrows go from one to the next", |_| "A press shows its numbers. A double press paints it");
        let id = if inset { "fonts-inset-cells" } else { "fonts-cells" };
        let on = touch(ui, &label("", id), [wide, tall.max(1.0)], &Tip::new(&name, does).key(Bound::Focused("Return")));
        self.has_keys = on.focused;

        let right = on.right_click(ui);
        let menu_key = on.menu_key(ui);
        let mut to = under.filter(|_| on.pressed || right);
        let mut ask = None;
        if on.hovered && under.is_some() && ui.is_mouse_double_clicked(MouseButton::Left) || on.clicked && on.focused {
            ask = Some(Ask::Paint);
        }
        // The arrows, whether the ring is on it or only the keyboard.
        let free = bare(ui, cx.focused && (!inset || on.focused));
        let key = |k: Key| on.key(ui, k) || free && ui.is_key_pressed(k);
        let page = ((room[1] / laid.pitch[1]) as isize - 1).max(1);
        for (k, by, rows) in [
            (Key::LeftArrow, -1, 0),
            (Key::RightArrow, 1, 0),
            (Key::UpArrow, 0, -1),
            (Key::DownArrow, 0, 1),
            (Key::PageUp, 0, -page),
            (Key::PageDown, 0, page),
            (Key::Home, -(found.len() as isize), 0),
            (Key::End, found.len() as isize, 0),
        ] {
            if key(k) {
                to = laid.step(picked, by, rows);
                self.go = true;
            }
        }
        for (keys, by) in [([Key::Equal, Key::KeypadAdd], 1), ([Key::Minus, Key::KeypadSubtract], -1)] {
            if keys.into_iter().any(&key) {
                self.zoom_by(by);
            }
        }
        if free && once(ui, Key::Enter) {
            ask = Some(Ask::Paint);
        }
        if on.hovered {
            self.wheel(ui);
        }
        if let Some(n) = to {
            cx.app.font_edit.unit = Some(found[n]);
        }
        let picked = to.or(picked);
        if std::mem::take(&mut self.go)
            && let Some(n) = picked
        {
            let top = laid.at(n)[1];
            let from = ui.scroll_y();
            if top < from || top + laid.pitch[1] > from + room[1] {
                ui.set_scroll_y((top - (room[1] - laid.pitch[1]) * 0.5).max(0.0));
            }
        }

        self.paint(cx, found, &laid, [x, y], room[1], [under.filter(|_| on.hovered), picked]);
        on.ring(ui, &theme::paint(), false);
        if let Some(n) = picked {
            let at = laid.at(n);
            let min = [x + at[0], y + at[1]];
            let max = [0, 1].map(|i| min[i] + laid.pitch[i] - GAP);
            if let Some(_menu) = menu::context_at(ui, "fonts-cells", Rect { min, max }, menu_key || right && under.is_some()) {
                ask = rows(cx).or(ask);
            }
        }
        ask
    }

    /// The characters in sight, on their grounds.
    fn paint(&mut self, cx: &mut Cx<'_, '_>, found: &[u16], laid: &Laid, corner: [f32; 2], tall: f32, [hovered, picked]: [Option<usize>; 2]) {
        let ui = cx.ui;
        let above = ((ui.window_pos()[1] - corner[1]) / laid.pitch[1]).floor().max(0.0) as usize;
        let from = above * laid.across;
        let to = (from + ((tall / laid.pitch[1]).ceil() as usize + 1) * laid.across).min(found.len());
        let size = [0, 1].map(|i| laid.pitch[i] - GAP);
        let place = |n: usize| {
            let at = laid.at(n);
            let a = [0, 1].map(|i| corner[i] + at[i]);
            (a, [a[0] + size[0], a[1] + size[1]])
        };
        let dl = theme::paint();
        for n in from..to {
            let (a, b) = place(n);
            let ground = if picked == Some(n) {
                t::SELECTED_CARD
            } else if hovered == Some(n) {
                t::FIELD_HOVER
            } else {
                t::WELL
            };
            fill(&dl, a, b, ground);
        }
        let Some(open) = &cx.app.font_edit.open else { return };
        for part in from / PART..to.div_ceil(PART) {
            let units = &found[part * PART..((part + 1) * PART).min(found.len())];
            let cell = self.cell;
            let picture = self.parts.entry(part).or_insert_with(|| Arc::new(open.cells(units, cell, COLUMNS as u32)));
            let (wide, high) = (picture.width as f32, picture.height as f32);
            let Some(id) = cx.studio.map_list.picture(cx.gpu, &format!("{KEY}{part}"), picture) else { continue };
            square(ui, true, || {
                for n in from.max(part * PART)..to.min((part + 1) * PART) {
                    let (a, b) = place(n);
                    let mid = [0, 1].map(|i| (a[i] + (b[i] - a[i] - laid.image[i]) * 0.5).floor());
                    let to = [0, 1].map(|i| mid[i] + laid.image[i]);
                    let (column, row) = ((n - part * PART) % COLUMNS, (n - part * PART) / COLUMNS);
                    let at = [column as f32 * cell[0] as f32, row as f32 * cell[1] as f32];
                    let share = |p: [f32; 2]| [p[0] / wide, p[1] / high];
                    icon::part(ui, id, mid, to, share(at), share([at[0] + cell[0] as f32, at[1] + cell[1] as f32]));
                }
            });
        }
        if let Some(n) = picked.filter(|n| (from..to).contains(n)) {
            let (a, b) = place(n);
            line(&dl, a, b, t::LINK);
        }
    }

    fn zoom_by(&mut self, by: isize) {
        self.zoom_to(self.zoom.saturating_add_signed(by));
    }

    /// The wheel with Command held, and a pinch, a step at a time.
    fn wheel(&mut self, ui: &Ui) {
        let io = ui.io();
        let wheel = io.mouse_wheel();
        self.pinch += interact::pinch_take() * 5.0;
        let by = if wheel != 0.0 && (io.key_ctrl() || io.key_super()) { wheel.signum() } else { self.pinch.trunc() };
        if by != 0.0 {
            self.pinch = 0.0;
            self.zoom_by(by as isize);
        }
    }
}

/// What can be done to the character that is picked.
fn rows(cx: &mut Cx<'_, '_>) -> Option<Ask> {
    let ui = cx.ui;
    let unit = cx.app.font_edit.unit?;
    let mut ask = None;
    if MenuRow::new("font-cell-paint", "Paint it").icon(Icon::Paint).does("Shows it large, to paint and to place").key(Bound::Own("Return")).show(ui) {
        ask = Some(Ask::Paint);
    }
    if MenuRow::new("font-cell-add", "Add to your line").icon(Icon::Text).does("Puts it at the end of the line under the page").show(ui) {
        ask = Some(Ask::Add);
    }
    menu::rule(ui);
    let itself = char::from_u32(u32::from(unit)).filter(|c| !c.is_control());
    let off = itself.is_none().then_some("It is no character of its own");
    if MenuRow::new("font-cell-copy", "Copy it").icon(Icon::Copy).does("Puts the character on the clipboard").off(off).show(ui)
        && let Some(c) = itself
    {
        interact::set_system_text(ui, &c.to_string());
    }
    if MenuRow::new("font-cell-code", "Copy its code").does("Puts its code on the clipboard, such as U+0041").show(ui) {
        interact::set_system_text(ui, &format!("U+{unit:04X}"));
    }
    ask
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sheet_fits_its_characters_to_the_room() {
        // Two points a pixel: 21 across and 31 down with the gap.
        let laid = Laid::new([10, 15], 2.0, 100.0, 10);
        assert_eq!((laid.across, laid.rows()), (4, 3));
        assert_eq!(laid.at(5), [22.0, 32.0]);
        assert_eq!(laid.under([25.0, 40.0]), Some(5));
        assert_eq!(laid.under([90.0, 5.0]), None, "past the last column");
        assert_eq!(laid.under([60.0, 70.0]), None, "past the last one");
        assert_eq!(laid.under([-3.0, 5.0]), None);
        assert_eq!(Laid::new([200, 15], 8.0, 100.0, 3).across, 1, "one, however narrow");
        let inset = Laid::new([16, 16], 2.0, 339.0, 90).inset(339.0, 2.0);
        assert_eq!((inset.across, inset.rows()), (9, 10));
        assert_eq!(inset.pitch[1], INSET_ROW_AT_2X + GAP);
        assert_eq!(inset.image, [32.0, 32.0]);
    }

    #[test]
    fn the_arrows_stay_on_the_sheet() {
        let laid = Laid::new([10, 15], 2.0, 100.0, 10);
        let step = |at, by, rows| laid.step(Some(at), by, rows);
        assert_eq!((step(0, -1, 0), step(3, 1, 0), step(9, 1, 0)), (Some(0), Some(4), Some(9)));
        assert_eq!((step(5, 0, -1), step(2, 0, -1)), (Some(1), Some(2)));
        assert_eq!((step(5, 0, 1), step(7, 0, 1), step(9, 0, 1)), (Some(9), Some(9), Some(9)));
        assert_eq!((step(6, 0, -5), step(1, 0, 5)), (Some(2), Some(9)), "a page goes as far as there is");
        assert_eq!((step(6, -10, 0), step(6, 10, 0)), (Some(0), Some(9)), "Home and End");
        assert_eq!(laid.step(None, 1, 0), Some(0), "with none picked, the first");
        assert_eq!(Laid { count: 0, ..laid }.step(None, 1, 0), None);
        assert_eq!((beside(Some(2), -1, 3), beside(Some(2), 1, 3), beside(None, 1, 0)), (Some(1), Some(2), None));
    }
}
