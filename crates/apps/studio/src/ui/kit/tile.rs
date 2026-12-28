//! A tool shown by its picture and its name, for a pane that has a dozen of
//! them, and a layer of what is painted: whether it shows, its picture, its
//! name over what lays it, and its share; and a small picture of many.

use dear_imgui_rs::{TextureId, Ui};

use super::audit::{Kind, record};
use super::card::{CAPTION_LINE, CAPTION_PAD, NAME_LINE, THUMB, picture, thumb_edge};
use super::icon::{self, Icon};
use super::row::row_fill;
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{Touch, cut_to, end_at, fill, label, line, mid, text, tight, touch};
use crate::theme::{self, Paint};

mod thumbnail;
pub(crate) use thumbnail::{RowThumb, THUMB_PICTURE, THUMB_ROW_H, ThumbHit, ThumbRow, media_image, thumb_row, thumb_row_with};

/// How tall a tile is.
pub(crate) const TILE: f32 = 52.0;
const TILE_ICON: f32 = 20.0;
const TILE_GAP: f32 = 4.0;

/// A tool of a pane's grid.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tile<'a> {
    pub id: &'a str,
    pub icon: Icon,
    /// Its name stands under the icon.
    pub tip: Tip<'a>,
    pub on: bool,
    pub off: Option<&'a str>,
}

impl Tile<'_> {
    /// Draw it `width` wide. Whether it was pressed.
    pub(crate) fn show(&self, ui: &Ui, width: f32) -> bool {
        let _off = crate::ui::kit::touch::disabled::off(ui, self.off);
        let on = touch(ui, &label(self.tip.name, self.id), [width, TILE], &self.tip);
        let dl = theme::paint();
        let rest = if self.on { t::SELECTED_CARD } else { theme::FLAT_BUTTON };
        let face = on.ease(rest, t::FIELD_HOVER, t::FIELD_HOVER);
        fill(&dl, on.min, on.max, face);
        if self.on {
            line(&dl, on.min, on.max, t::LINK);
        }
        let top = mid(on.min[1], TILE, TILE_ICON + TILE_GAP + CAPTION_LINE);
        icon::draw_at(ui, self.icon, [mid(on.min[0], width, TILE_ICON), top], TILE_ICON, 1.0);
        let _caption = crate::ui::kit::words::push_caption(ui);
        let words = crate::ui::kit::words::fit(ui, self.tip.name, width - space::icon());
        let x = mid(on.min[0], width, ui.calc_text_size(&words)[0]);
        text(ui, &dl, x, top + TILE_ICON + TILE_GAP, CAPTION_LINE, width, t::TEXT, &words);
        on.ring(ui, &dl, false);
        on.clicked
    }
}

/// `tiles` in rows of `columns` across the pane. The one that was pressed.
pub(crate) fn grid(ui: &Ui, columns: usize, tiles: &[Tile<'_>]) -> Option<usize> {
    let [x, y] = ui.cursor_screen_pos();
    let across = ui.content_region_avail()[0] - 2.0 * space::edge();
    let w = ((across - (columns - 1) as f32 * space::icon()) / columns as f32).floor().max(1.0);
    let mut hit = None;
    for (n, tile) in tiles.iter().enumerate() {
        let (column, row) = ((n % columns) as f32, (n / columns) as f32);
        ui.set_cursor_screen_pos([x + space::edge() + column * (w + space::icon()), y + space::icon() + row * (TILE + space::icon())]);
        if tile.show(ui, w) {
            hit = Some(n);
        }
    }
    end_at(ui, [x, y + space::icon() + tiles.len().div_ceil(columns) as f32 * (TILE + space::icon())]);
    hit
}

/// A small picture that is one of many: a frame, a side, one that was made.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Small<'a> {
    pub id: &'a str,
    pub tip: Tip<'a>,
    pub picture: Option<TextureId>,
    /// How large it is, in its own pixels.
    pub size: [u32; 2],
    /// It is the one that is worked on.
    pub on: bool,
}

impl Small<'_> {
    /// Draw it in a square of `side`.
    pub(crate) fn show(&self, ui: &Ui, side: f32) -> Touch {
        self.show_in(ui, [side; 2])
    }

    /// A landscape thumbnail keeps the same framing as its model preview.
    pub(crate) fn show_in(&self, ui: &Ui, room: [f32; 2]) -> Touch {
        let at = ui.cursor_screen_pos();
        let on = touch(ui, &format!("##{}", self.id), room, &self.tip);
        let dl = theme::paint();
        fill(&dl, on.min, on.max, THUMB);
        match self.picture {
            Some(picture) => {
                ui.set_cursor_screen_pos(at.map(|p| p + 1.0));
                icon::fitted(ui, picture, self.size.map(|s| s as f32), room.map(|v| (v - 2.0).max(1.0)));
            }
            None => icon::draw_at(ui, Icon::Picture, [0, 1].map(|i| mid(at[i], room[i], size::ICON)), size::ICON, 0.5),
        }
        thumb_edge(&dl, on.min, on.max, self.on);
        on.ring(ui, &dl, false);
        end_at(ui, [on.min[0], on.max[1]]);
        on
    }
}

/// A picture that stands for a whole screen, four wide to three high, with
/// its name under it: one of a page of them.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Plate<'a> {
    pub id: &'a str,
    /// Its name stands under the picture.
    pub tip: Tip<'a>,
    pub picture: Option<TextureId>,
    /// Stands for the picture while there is none.
    pub nothing: &'a str,
    /// At the right of its name: what is wrong with it.
    pub mark: Option<(Icon, &'a str)>,
    pub selected: bool,
}

/// One layer in a viewport. All three rectangles use the viewport's
/// coordinates, including the part of the layer outside its edges.
pub(crate) struct Projection {
    pub pixels: [f32; 2],
    pub frame: [f32; 4],
    pub layer: [f32; 4],
    /// Bottom right of the part of the texture used by this view.
    pub uv: [f32; 2],
    pub piece: [f32; 4],
}

impl Plate<'_> {
    /// How tall one `width` wide is.
    pub(crate) fn height(width: f32) -> f32 {
        (width * 0.75).round() + size::row()
    }

    /// Draw it `width` wide.
    pub(crate) fn show(&self, ui: &Ui, width: f32) -> Touch {
        self.show_as(ui, width, [4, 3])
    }

    pub(crate) fn show_as(&self, ui: &Ui, width: f32, pixels: [u32; 2]) -> Touch {
        let caption = size::row();
        let picture_h = Self::height(width) - caption;
        self.show_with(ui, [width, picture_h], caption, |dl, min, max| self.preview(ui, dl, min, max, pixels))
    }

    /// The same picture with its name beside it, in a vertical strip.
    pub(crate) fn beside(&self, ui: &Ui, width: f32, image_w: f32, pixels: [u32; 2]) -> Touch {
        let edge = space::edge();
        let tall = Self::beside_height(image_w);
        let on = touch(ui, &label(self.tip.name, self.id), [width, tall], &self.tip);
        let dl = theme::paint();
        let rest = if self.selected { t::SELECTED_CARD } else { t::PANE };
        fill(&dl, on.min, on.max, on.ease(rest, t::FIELD_HOVER, t::FIELD_HOVER));
        let a = on.min.map(|v| v + edge);
        let b = [a[0] + image_w, on.max[1] - edge];
        fill(&dl, a, b, THUMB);
        self.preview(ui, &dl, a, b, pixels);
        thumb_edge(&dl, a, b, self.selected);
        let left = b[0] + space::word();
        let mut right = on.max[0] - edge;
        if let Some((icon, _)) = self.mark {
            right -= size::ICON;
            icon::draw_at(ui, icon, [right, mid(on.min[1], tall, size::ICON)], size::ICON, 1.0);
            right -= space::word();
        }
        let room = right - left;
        let name = crate::ui::kit::words::fit_key(ui, self.tip.name, room.max(0.0));
        text(ui, &dl, left, on.min[1], tall, room, t::TEXT, &name);
        cut_to(self.tip.name, &name);
        on.ring(ui, &dl, false);
        on
    }

    pub(crate) fn beside_height(image_w: f32) -> f32 {
        (image_w * 0.75).round() + 2.0 * space::edge()
    }

    fn preview(&self, ui: &Ui, dl: &Paint, min: [f32; 2], max: [f32; 2], pixels: [u32; 2]) {
        let [w, h] = [max[0] - min[0], max[1] - min[1]];
        if let Some(texture) = self.picture {
            picture::fitted(ui, texture, pixels.map(|n| n as f32), [min, [w, h]], f32::INFINITY, theme::value_ink(theme::IMAGE));
        } else {
            let words = crate::ui::kit::words::fit(ui, self.nothing, (w - 2.0 * space::edge()).max(0.0));
            let x = mid(min[0], w, ui.calc_text_size(&words)[0]);
            text(ui, dl, x, min[1], h, w, t::DIM, &words);
        }
    }

    /// Scale every view in a comparison by the same amount. A piece can
    /// still be placed by its outline while its pixels are unavailable.
    pub(crate) fn projected(&self, ui: &Ui, view: &Projection, scale: f32, ground: Option<super::card::Shown>) -> Touch {
        let size = view.pixels.map(|v| (v * scale).round().max(1.0));
        self.show_with(ui, size, size::row(), |dl, min, max| {
            let rect = |[l, t, r, b]: [f32; 4]| {
                [[l, t], [r, b]].map(|p| [0, 1].map(|i| (min[i] + p[i] * scale).round()))
            };
            if let Some(ground) = ground {
                super::card::cover(ui, ground, min, max, [0.5; 2]);
            }
            let [a, b] = rect(view.frame);
            super::flat::dashed_frame(dl, a, b);
            if let Some(texture) = self.picture {
                picture::part(ui, texture, rect(view.layer), [[0.0; 2], view.uv], theme::ink(theme::IMAGE));
            }
            let [a, b] = rect(view.piece);
            line(dl, a.map(|v| v - 1.0), b.map(|v| v + 1.0), if self.picture.is_some() { t::LINK } else { t::GOLD });
        })
    }

    /// The same plate with an image supplied by a drawing, such as a
    /// small preview of a light rig or a brush profile.
    fn show_with(
        &self,
        ui: &Ui,
        [width, picture_h]: [f32; 2],
        caption_h: f32,
        paint: impl FnOnce(&theme::Paint, [f32; 2], [f32; 2]),
    ) -> Touch {
        let on = touch(ui, &label(self.tip.name, self.id), [width, picture_h + caption_h], &self.tip);
        let dl = theme::paint();
        if self.selected {
            fill(&dl, on.min, on.max, t::SELECTED_CARD);
        }
        let foot = [on.max[0], on.min[1] + picture_h];
        fill(&dl, on.min, foot, THUMB);
        {
            let _clip = dl.clip(on.min, foot);
            paint(&dl, on.min, foot);
        }
        if on.held {
            fill(&dl, on.min, foot, theme::SCRIM);
        }
        thumb_edge(&dl, on.min, foot, self.selected);
        if on.hovered && !self.selected {
            line(&dl, on.min, foot, t::BUTTON_LINE);
        }
        let mut end = on.max[0] - space::icon();
        if let Some((icon, words)) = self.mark {
            let w = ui.calc_text_size(words)[0].ceil();
            end -= w;
            text(ui, &dl, end, foot[1], caption_h, w + 1.0, t::DIM, words);
            end -= size::ICON + 2.0;
            icon::draw(ui, icon, [end, mid(foot[1], caption_h, size::ICON)]);
            end -= space::icon();
        }
        let x = on.min[0] + CAPTION_PAD;
        let shown = crate::ui::kit::words::fit(ui, self.tip.name, end - x);
        text(ui, &dl, x, foot[1] + CAPTION_PAD, NAME_LINE, end - x, t::TEXT, &shown);
        cut_to(self.tip.name, &shown);
        on.ring(ui, &dl, false);
        on
    }
}

/// A one-line row with a short specimen to the right of its name.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Strip<'a> {
    pub id: &'a str,
    /// Its name stands beside the picture.
    pub tip: Tip<'a>,
    /// At the right of its name.
    pub note: &'a str,
    /// The picture, and its size.
    pub picture: Option<(TextureId, [u32; 2])>,
    /// Stands for the picture while there is none.
    pub nothing: &'a str,
    /// Selected, and whether its pane has the keyboard.
    pub selected: [bool; 2],
}

impl Strip<'_> {
    /// Draw it across the pane.
    pub(crate) fn show(&self, ui: &Ui) -> Touch {
        let w = ui.content_region_avail()[0];
        let tall = size::row();
        let tip = self.tip.note(if self.picture.is_none() { self.nothing } else { self.note });
        let on = tight(ui, || touch(ui, &label(tip.name, self.id), [w, tall], &tip));
        let [selected, focused] = self.selected;
        let lit = selected && focused;
        let dl = theme::paint();
        fill(&dl, on.min, on.max, row_fill(&on, selected, focused));
        let (x, end) = (on.min[0] + space::edge(), on.max[0] - space::edge());
        let note_w = ui.calc_text_size(self.note)[0].ceil();
        let name_w = text(ui, &dl, x, on.min[1], size::row(), end - x, if lit { t::ON_SELECTED } else { t::TEXT }, self.tip.name);
        let start = x + name_w + space::word();
        let mut stop = end;
        if start + 54.0 + note_w <= end {
            text(ui, &dl, end - note_w, on.min[1], tall, note_w + 1.0, if lit { t::ON_SELECTED_NOTE } else { t::DIM }, self.note);
            stop -= note_w + space::word();
        }
        if let Some((picture, [wide, high])) = self.picture
            && wide > 0 && high > 0 && stop > start
        {
            let h = (high as f32).min(tall - 2.0);
            let full = wide as f32 * h / high as f32;
            let w = full.min(stop - start);
            let top = mid(on.min[1], tall, h);
            super::easel::square(ui, true, || icon::part(ui, picture, [start, top], [start + w, top + h], [0.0; 2], [w / full, 1.0]));
        }
        on.ring(ui, &dl, lit);
        on
    }
}

/// How tall a layer is, and its picture.
pub(crate) const LAYER: f32 = 44.0;
const LAYER_PICTURE: f32 = 32.0;

/// What was done to a [`Layer`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct LayerHit {
    pub clicked: bool,
    /// Its eye was pressed.
    pub eye: bool,
    /// The layer but for its eye: for its menu, and to drag it by.
    pub touch: Touch,
}

/// A layer: one on top of the next, as in a picture editor.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Layer<'a> {
    pub id: &'a str,
    pub tip: Tip<'a>,
    /// Under its name: what lays it.
    pub note: &'a str,
    /// At its right: how much of the whole it is.
    pub share: &'a str,
    pub picture: Option<TextureId>,
    /// Stands for the picture while there is none.
    pub icon: Icon,
    pub selected: bool,
    /// Its pane has the keyboard.
    pub focused: bool,
    /// Whether it shows; `None` for one that always does, which has no eye.
    pub shown: Option<bool>,
}

impl Layer<'_> {
    /// Draw it across `ui`'s width.
    pub(crate) fn show(&self, ui: &Ui) -> LayerHit {
        let [x, y] = ui.cursor_screen_pos();
        let w = ui.content_region_avail()[0].max(LAYER);
        let eye_w = space::edge() + size::ICON + space::word();
        let dl = theme::paint();
        let ground = if self.selected {
            if self.focused { t::SELECTED_CARD } else { t::SELECTED_IDLE }
        } else {
            theme::FLAT_BUTTON
        };
        fill(&dl, [x, y], [x + w, y + LAYER], ground);
        let mut hit = LayerHit::default();
        if let Some(shown) = self.shown {
            let (name, does) = if shown { ("Hide", "Hides the layer. Option hides the others") } else { ("Show", "Shows the layer") };
            let eye = tight(ui, || touch(ui, &format!("##{}-eye", self.id), [eye_w, LAYER], &Tip::new(name, does)));
            icon::draw_at(ui, Icon::Show, [eye.min[0] + space::edge(), mid(y, LAYER, size::ICON)], size::ICON, if shown { 1.0 } else { 0.3 });
            eye.ring(ui, &dl, false);
            hit.eye = eye.clicked;
        }
        ui.set_cursor_screen_pos([x + eye_w, y]);
        let on = tight(ui, || touch(ui, &label(self.tip.name, self.id), [w - eye_w, LAYER], &self.tip));
        if !self.selected {
            fill(&dl, on.min, on.max, on.ease(theme::FLAT_BUTTON, t::FIELD_HOVER, t::FIELD_HOVER));
        }
        let a = [on.min[0], mid(y, LAYER - 1.0, LAYER_PICTURE)];
        let b = [a[0] + LAYER_PICTURE, a[1] + LAYER_PICTURE];
        fill(&dl, a, b, THUMB);
        match self.picture {
            Some(picture) => {
                picture::part(ui, picture, [a, b], [[0.0; 2], [1.0; 2]], theme::value_ink(theme::IMAGE));
            }
            None => icon::draw(ui, self.icon, [mid(a[0], LAYER_PICTURE, size::ICON), mid(a[1], LAYER_PICTURE, size::ICON)]),
        }
        thumb_edge(&dl, a, b, false);
        fill(&dl, [x, y + LAYER - 1.0], [x + w, y + LAYER], t::ROW_LINE);
        let share_w = ui.calc_text_size(self.share)[0].ceil();
        let end = on.max[0] - share_w - space::edge();
        let hidden = self.shown == Some(false);
        let at = b[0] + space::word();
        let room = end - at - if self.share.is_empty() { 0.0 } else { space::word() };
        let top = mid(y, LAYER - 1.0, NAME_LINE + CAPTION_LINE);
        text(ui, &dl, at, top, NAME_LINE, room, if hidden { t::DIM } else { t::TEXT }, self.tip.name);
        text(ui, &dl, end, y, LAYER - 1.0, share_w + 1.0, t::DIM, self.share);
        {
            let _caption = crate::ui::kit::words::push_caption(ui);
            text(ui, &dl, at, top + NAME_LINE, CAPTION_LINE, room, t::DIM, self.note);
        }
        on.ring(ui, &dl, false);
        end_at(ui, [x, y + LAYER]);
        hit.clicked = on.clicked;
        hit.touch = on;
        hit
    }
}

/// One tile of a [`thumbnail_grid`].
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Thumb {
    pub id: String,
    /// The short name under the picture.
    pub label: String,
    pub tip: String,
}

impl Thumb {
    pub(crate) fn new(id: impl Into<String>, label: impl Into<String>, tip: impl Into<String>) -> Self {
        Thumb { id: id.into(), label: label.into(), tip: tip.into() }
    }
}

/// Choices that change the look, as tiles showing it: `picture` paints
/// tile `i` into its rectangle. The current one has the accent outline.
/// Tiles wrap to the width left. The index clicked.
pub(crate) fn thumbnail_grid(
    ui: &Ui,
    tiles: &[Thumb],
    selected: Option<usize>,
    size: [f32; 2],
    mut picture: impl FnMut(&Paint, usize, [f32; 2], [f32; 2]),
) -> Option<usize> {
    let _spacing = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([space::edge(); 2]));
    let right = ui.cursor_screen_pos()[0] + ui.content_region_avail()[0];
    let mut picked = None;
    for (i, tile) in tiles.iter().enumerate() {
        if i > 0 && ui.item_rect_max()[0] + space::edge() + size[0] <= right {
            ui.same_line();
        }
        let plate = Plate {
            id: &tile.id,
            tip: Tip::new(&tile.label, &tile.tip).key(Bound::Focused("Return")),
            picture: None,
            nothing: "",
            mark: None,
            selected: selected == Some(i),
        };
        let on = plate.show_with(ui, size, CAPTION_PAD + NAME_LINE, |dl, min, max| picture(dl, i, min, max));
        record(Kind::Tool, &label(&tile.label, &tile.id));
        if on.clicked {
            picked = Some(i);
        }
    }
    picked
}

/// A [`size_cell`]'s width and height.
pub(crate) use super::tokens::size::SIZE_CELL;

/// What the pointer did to a [`size_cell`] this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CellPress {
    pub clicked: bool,
    pub hovered: bool,
}

/// How much of a size bar `part` of `most` fills: never less than a
/// sliver for something that is there, never more than all of it.
pub(crate) fn size_share(part: usize, most: usize) -> f32 {
    if part == 0 || most == 0 {
        return 0.0;
    }
    (part as f32 / most as f32).clamp(0.06, 1.0)
}

/// One of many like things as a small cell (a cluster of a BSP): its
/// short `text` over a bar whose fill is its size against the biggest
/// (`share`, 0 to 1). The selected one wears the accent; `faint` draws
/// one that is shown but not edited. Cells are laid out by the caller.
pub(crate) fn size_cell(ui: &Ui, id: &str, text: &str, share: f32, selected: bool, faint: bool) -> CellPress {
    let [w, h] = SIZE_CELL;
    let label = format!("{text}###{id}");
    let tip = Tip::new(text, "Select this cluster. The bar shows its size relative to the largest");
    let on = touch(ui, &label, [w, h], &tip);
    let [x, y] = on.min;
    let dl = theme::paint();
    let rest = if selected { t::SELECTED_CARD } else { theme::FLAT_BUTTON };
    fill(&dl, on.min, on.max, on.ease(rest, t::FIELD_HOVER, t::ACCENT_PRESS));
    let colour = match (selected || on.hovered || on.held, faint) {
        (true, _) => theme::TEXT,
        (_, true) => theme::FAINT,
        _ => theme::DIM,
    };
    let tw = crate::ui::kit::words::caption_width(ui, text);
    crate::ui::kit::words::caption_text(ui, &dl, [(x + (w - tw) * 0.5).round(), y + 4.0], theme::ink(colour), text);
    let (bx, by) = (x + 5.0, y + h - 9.0);
    let span = w - 10.0;
    dl.add_rect([bx, by], [bx + span, by + 4.0], theme::ink(theme::RULE)).filled(true).build();
    let fill = span * share.clamp(0.0, 1.0);
    if fill > 0.0 {
        let bar = if selected { theme::ACCENT } else if faint { theme::FAINT } else { theme::DIM };
        dl.add_rect([bx, by], [bx + fill.max(2.0), by + 4.0], theme::ink(bar)).filled(true).build();
    }
    on.ring(ui, &dl, false);
    record(Kind::Tool, &label);
    CellPress { clicked: on.clicked, hovered: on.hovered }
}

#[cfg(test)]
mod size_tests {
    use super::*;

    #[test]
    fn a_size_bar_shows_a_sliver_for_anything_there() {
        assert_eq!(size_share(0, 10), 0.0);
        assert_eq!(size_share(10, 10), 1.0);
        assert_eq!(size_share(1, 1000), 0.06);
        assert_eq!(size_share(5, 0), 0.0);
    }
}
