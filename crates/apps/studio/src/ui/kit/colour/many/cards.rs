//! The pictures of the sheet as cards: each as it is to be, with a corner as
//! it was, and under it its name, its size and how many other levels have
//! the same one.

use std::sync::Arc;

use dear_imgui_rs::{MouseButton, TextureId, Ui};

use super::{Faces, Open, Own, Told, tell};
use crate::theme;
use crate::ui::kit::button::tick;
use crate::ui::kit::colour::swatches;
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::layout::{Area, Stick};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, fill, fill_value, line, mid, text, tight, touch};

/// A card is this wide at the least, and its picture this many times as wide
/// as it is tall.
const LEAST: f32 = 98.0;
const SHAPE: f32 = 1.6;
const APART: f32 = 8.0;
const SHEET_ASPECT: f32 = 1.8;
const SHEET_COLUMNS: usize = 8;
const SHEET_LEAST: f32 = 92.0;
const SHEET_PICTURE: f32 = 56.0;
const SHEET_CAPTION_PAD: f32 = 2.0;
pub(super) const ROW_GAP: f32 = 4.0;
/// A line of its words.
const WORDS: f32 = 16.0;
/// How far the corner that stays as it was goes along the top and down the
/// side, as shares of the card's picture.
const CORNER: [f32; 2] = [0.52, 0.78];
/// Levels a tooltip names.
const NAMED: usize = 12;

/// What a card shows.
#[derive(Clone, Debug, Default)]
pub(crate) struct Face {
    /// As it is to be, but for the corner ([`in_corner`]).
    pub card: Option<TextureId>,
    /// All of it as it is to be, and as it was when that is another.
    pub now: Option<TextureId>,
    pub was: Option<TextureId>,
    /// The other levels that have the picture.
    pub elsewhere: Arc<Vec<String>>,
}

/// The part of a picture with sides `size` that a card shows: its left, top,
/// right and bottom, 0 to 1.
fn shown([w, h]: [u32; 2], aspect: f32) -> [f32; 4] {
    let shape = w.max(1) as f32 / h.max(1) as f32;
    if shape > aspect {
        let out = (1.0 - aspect / shape) * 0.5;
        [out, 0.0, 1.0 - out, 1.0]
    } else {
        let out = (1.0 - shape / aspect) * 0.5;
        [0.0, out, 1.0, 1.0 - out]
    }
}

/// Whether `at`, 0 to 1 from the left and the top of a picture with sides
/// `size`, is in the corner of its card that stays as it was.
pub(crate) fn in_corner(at: [f32; 2], size: [u32; 2]) -> bool {
    corner_value(at, shown(size, SHEET_ASPECT)) < 1.0
}

/// Whether `at`, 0 to 1 over a card's picture, is in that corner.
fn in_corner_of([u, v]: [f32; 2]) -> bool {
    u >= 0.0 && v >= 0.0 && corner_value([u, v], [0.0, 0.0, 1.0, 1.0]) < 1.0
}

fn corner_value([u, v]: [f32; 2], [left, top, right, bottom]: [f32; 4]) -> f32 {
    (u - left) / (right - left) / CORNER[0] + (v - top) / (bottom - top) / CORNER[1]
}

/// The baked corner's edge in the displayed crop's coordinates.
fn corner_line(size: [u32; 2], [left, top, right, bottom]: [f32; 4]) -> Option<[[f32; 2]; 2]> {
    let crop = shown(size, SHEET_ASPECT);
    let start = corner_value([left, top], crop);
    let x = corner_value([right, top], crop) - start;
    let y = corner_value([left, bottom], crop) - start;
    let edge = 1.0 - start;
    let a = ((edge - y) / x).max(0.0);
    let b = (edge / x).min(1.0);
    (a < b).then(|| [a, b].map(|u| [u, ((edge - u * x) / y).clamp(0.0, 1.0)]))
}

/// Small texture groups share one row. Groups with several rows use the full grid.
pub(super) struct PictureGrid {
    pub cell: f32,
    pub inset: f32,
    columns: usize,
    column: usize,
    top: f32,
    height: f32,
}

impl PictureGrid {
    pub(super) fn new(width: f32) -> Self {
        let inset = space::EDGE.min(width * 0.25);
        let room = (width - 2.0 * inset).max(1.0);
        let columns = (((room + APART) / (SHEET_LEAST + APART)) as usize).clamp(1, SHEET_COLUMNS);
        let cell = ((room + APART) / columns as f32 - APART).floor().max(1.0);
        Self { cell, inset, columns, column: 0, top: 0.0, height: 0.0 }
    }

    pub(super) fn row_height() -> f32 {
        SHEET_PICTURE + size::BODY_LINE + size::CAPTION_LINE + 2.0 * SHEET_CAPTION_PAD + ROW_GAP
    }

    /// Origin and width of the group heading, relative to the sheet.
    pub(super) fn place(&mut self, count: usize, open: bool) -> ([f32; 2], f32) {
        let span = count.clamp(1, self.columns);
        if self.column + span > self.columns {
            self.top = self.bottom();
            (self.column, self.height) = (0, 0.0);
        }
        let origin = [self.inset + self.column as f32 * (self.cell + APART), self.top];
        let width = span as f32 * (self.cell + APART) - APART;
        let rows = if open { count.div_ceil(self.columns) } else { 0 };
        self.height = self.height.max(size::BAND + ROW_GAP + rows as f32 * Self::row_height());
        self.column += span;
        (origin, width)
    }

    pub(super) fn bottom(&self) -> f32 {
        self.top + self.height
    }

    pub(super) fn tile(&self, n: usize) -> [f32; 2] {
        [(n % self.columns) as f32 * (self.cell + APART), (n / self.columns) as f32 * Self::row_height()]
    }
}

/// `512`, or `512 by 256`.
fn sides([w, h]: [u32; 2]) -> String {
    match (w, h) {
        (0, _) | (_, 0) => String::new(),
        _ if w == h => w.to_string(),
        _ => format!("{w} by {h}"),
    }
}

fn named(levels: &[String]) -> String {
    let some = levels.iter().take(NAMED).cloned().collect::<Vec<_>>().join(", ");
    match levels.len().saturating_sub(NAMED) {
        0 => some,
        more => format!("{some} and {more} more"),
    }
}

impl Open {
    /// `here` as cards, as many to a row as there is room for.
    pub(super) fn cards(&mut self, ui: &Ui, here: &[usize], faces: &mut Faces<'_>) {
        let [x, y] = ui.cursor_screen_pos();
        let room = (ui.content_region_avail()[0] - APART).max(1.0);
        let across = ((room / (LEAST + APART)).floor() as usize).max(1);
        let wide = (room / across as f32).floor();
        let picture = ((wide - APART) / SHAPE).floor().max(1.0);
        let tall = picture + 2.0 * WORDS + space::icon() + APART;
        for (i, n) in here.iter().enumerate() {
            let at = [x + APART + (i % across) as f32 * wide, y + APART + (i / across) as f32 * tall];
            // Off the screen it takes its room and no more.
            if ui.is_rect_visible_min_max(at, [at[0] + wide, at[1] + tall]) {
                self.card(ui, *n, at, [(wide - APART).max(1.0), picture], faces);
            }
        }
        end_at(ui, [x, y + APART + here.len().div_ceil(across) as f32 * tall]);
    }

    /// Whether the pointer is on it.
    pub(super) fn texture_card(&mut self, ui: &Ui, n: usize, at: [f32; 2], width: f32, faces: &mut Faces<'_>) -> bool {
        self.card(ui, n, at, [width, SHEET_PICTURE], faces)
    }

    fn card(&mut self, ui: &Ui, n: usize, [x, y]: [f32; 2], [w, h]: [f32; 2], faces: &mut Faces<'_>) -> bool {
        let item = self.items[n].clone();
        let face = faces(&item.key);
        let now = self.to_be(n, &self.last.0);
        let picked = self.picked == Some(n);
        let (lead, name_h, detail_h, pad) = if self.textures {
            (SHEET_CAPTION_PAD, size::BODY_LINE, size::CAPTION_LINE, SHEET_CAPTION_PAD)
        } else {
            (0.0, WORDS, WORDS, space::icon())
        };
        let first = y + h + lead;
        let second = first + name_h;
        let foot = second + detail_h + pad;
        let dl = theme::paint();
        fill(&dl, [x, y], [x + w, foot], if picked { t::SELECTED_CARD } else { t::WINDOW });
        let end = [x + w, y + h];
        match face.card {
            Some(card) => {
                fill(&dl, [x, y], end, t::WELL);
                let crop = shown(item.size, w / h);
                let [left, top, right, bottom] = crop;
                icon::part(ui, card, [x, y], end, [left, top], [right, bottom]);
                if self.moves(n, &self.last.0) && let Some(edge) = corner_line(item.size, crop) {
                    let [a, b] = edge.map(|[u, v]| [x + u * w, y + v * h]);
                    dl.add_line(a, b, theme::ink(theme::faded(t::MARK, 0.7))).build();
                }
            }
            None => fill_value(&dl, [x, y], end, now.ink()),
        }
        if item.off.is_some() {
            fill(&dl, [x, y], end, theme::faded(t::WINDOW, 0.6));
        }

        // What stands on the card takes the pointer before the card does.
        let at = [end[0] - size::CHECK - space::icon(), y + space::icon()];
        fill(&dl, at, [at[0] + size::CHECK, at[1] + size::CHECK], t::POPUP);
        ui.set_cursor_screen_pos([at[0], at[1] - ((size::BUTTON - size::CHECK) * 0.5).floor()]);
        let tip = Tip::new(&item.name, "Whether it changes with the others");
        tight(ui, || tick(ui, &format!("colour-many-{n}"), &tip, &mut self.on[n], item.off.as_deref()));
        if self.own[n] != Own::With {
            Area::new([x, y], [w, h]).stick(Stick::BottomRight, [size::field(); 2]).draw(ui, |_| self.own_mark(ui, n));
        }
        let mut words_w = w - 2.0 * pad;
        let quiet = if picked { t::ON_SELECTED_NOTE } else { t::DIM };
        if !face.elsewhere.is_empty() {
            let words = format!("+{}", face.elsewhere.len());
            let wide = ui.calc_text_size(&words)[0].ceil() + size::ICON + space::icon();
            let left = x + w - pad - wide;
            ui.set_cursor_screen_pos([left, second]);
            let names = named(&face.elsewhere);
            let tip = Tip::new("In other levels too", &names).note("They keep the picture they have");
            let on = tight(ui, || touch(ui, &format!("##colour-many-also-{n}"), [wide, detail_h], &tip));
            icon::draw(ui, Icon::Level, [left, mid(second, detail_h, size::ICON)]);
            text(ui, &dl, left + size::ICON + space::icon(), second, detail_h, wide, quiet, &words);
            on.ring(ui, &dl, picked);
            words_w -= wide + space::icon();
        }

        ui.set_cursor_screen_pos([x, y]);
        let does = if self.textures {
            "Press to see where it is in the level, twice to paint it. The corner is as it was"
        } else {
            "Press to see where it is in the level. The corner is as it was"
        };
        let does = item.off.as_deref().unwrap_or(does);
        // On its corner the tip has it as it was.
        let [px, py] = ui.io().mouse_pos();
        let corner = in_corner_of([(px - x) / w, (py - y) / h]);
        let tip = Tip::new(&item.name, does).note(&item.note).picture(if corner { face.was.or(face.now) } else { face.now });
        let on = tight(ui, || touch(ui, &format!("##colour-many-card-{n}"), [w, foot - y], &tip));
        let ink = match (picked, item.off.is_some()) {
            (true, _) => t::ON_SELECTED,
            (_, true) => t::DIM,
            _ => t::TEXT,
        };
        text(ui, &dl, x + pad, first, name_h, w - 2.0 * pad, ink, &item.name);
        text(ui, &dl, x + pad, second, detail_h, words_w, quiet, &sides(item.size));
        line(&dl, [x, y], [x + w, foot], if picked { t::LINK } else { on.ease(t::LINE, t::TEXT, t::ACCENT) });
        on.ring(ui, &dl, picked);
        if on.clicked {
            self.picked = Some(n);
            tell(Told::Flash(item.key.clone()));
        }
        if self.textures && on.hovered && ui.is_mouse_double_clicked(MouseButton::Left) {
            tell(Told::Paint(item.key.clone()));
        }
        swatches::carry(ui, &on, now);
        self.menu(ui, n, &item, now, &[&on]);
        on.hovered
    }

    /// The gold mark of one that does not go with the others, at the cursor.
    pub(super) fn own_mark(&mut self, ui: &Ui, n: usize) {
        let tip = Tip::new("On its own", "It does not go with the others. Press to have it go with them again");
        let mark = tight(ui, || touch(ui, &format!("##colour-many-own-{n}"), [size::field(); 2], &tip));
        let at = [mid(mark.min[0], size::field(), size::MARKER), mid(mark.min[1], size::field(), size::MARKER)];
        let dl = theme::paint();
        fill(&dl, at, [at[0] + size::MARKER, at[1] + size::MARKER], t::GOLD);
        mark.ring(ui, &dl, false);
        if mark.clicked {
            self.own[n] = Own::With;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_shows_the_middle_of_a_picture_of_any_shape() {
        assert_eq!(shown([160, 100], SHAPE), [0.0, 0.0, 1.0, 1.0]);
        let [left, top, right, bottom] = shown([512, 512], SHAPE);
        assert!(left == 0.0 && right == 1.0 && (bottom - top - 1.0 / SHAPE).abs() < 1e-6 && (top + bottom - 1.0).abs() < 1e-6);
        let [left, top, right, _] = shown([1024, 256], SHAPE);
        assert!(top == 0.0 && (right - left - SHAPE / 4.0).abs() < 1e-6);
    }

    #[test]
    fn the_corner_is_the_card_s_and_not_the_picture_s() {
        for size in [[512, 512], [1024, 256], [160, 100]] {
            let [left, top, right, bottom] = shown(size, SHEET_ASPECT);
            let at = |x: f32, y: f32| in_corner([left + (right - left) * x, top + (bottom - top) * y], size);
            assert!(at(0.1, 0.1) && at(0.5, 0.01) && at(0.01, 0.7), "{size:?}");
            assert!(!at(0.6, 0.1) && !at(0.3, 0.5), "{size:?}");
            for aspect in [1.0, 1.8, 2.6] {
                let crop = shown(size, aspect);
                let [l, t, r, b] = crop;
                let edge = corner_line(size, crop).unwrap();
                for [u, v] in edge {
                    let source = [l + u * (r - l), t + v * (b - t)];
                    assert!((corner_value(source, shown(size, SHEET_ASPECT)) - 1.0).abs() < 1e-5);
                }
            }
        }
    }

    #[test]
    fn texture_groups_share_eight_columns_and_wrap_when_the_pane_is_narrow() {
        let mut wide = PictureGrid::new(880.0);
        assert_eq!(wide.columns, 8);
        let ground = wide.place(2, true);
        let rock = wide.place(4, true);
        assert_eq!(rock.0, [ground.0[0] + ground.1 + APART, ground.0[1]]);
        assert_eq!(wide.place(2, true).0[1], ground.0[1]);
        let bottom = wide.bottom();
        assert_eq!(wide.place(9, true).0, [space::EDGE, bottom]);
        assert_eq!(wide.bottom(), bottom + size::BAND + ROW_GAP + 2.0 * PictureGrid::row_height());
        assert_eq!(PictureGrid::new(196.0).columns, 1);
    }

    #[test]
    fn a_size_and_the_other_levels_are_in_words() {
        assert_eq!([sides([512, 512]), sides([512, 256]), sides([0, 0])], ["512", "512 by 256", ""]);
        let levels: Vec<String> = (0..14).map(|n| format!("L{n}")).collect();
        assert_eq!(named(&levels[..2]), "L0, L1");
        assert!(named(&levels).ends_with("L11 and 2 more"));
    }
}
