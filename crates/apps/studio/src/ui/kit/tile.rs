//! A tool shown by its picture and its name, for a pane that has a dozen of
//! them, and a layer of what is painted: whether it shows, its picture, its
//! name over what lays it, and its share; and a small picture of many.

use dear_imgui_rs::{TextureId, Ui};

use super::icon::{self, Icon};
use super::row::row_fill;
use super::tips::Tip;
use super::tokens::{self as t, size, space};
use super::touch::{Touch, end_at, fill, label, line, mid, text, tight, touch};
use crate::theme;

/// How tall a tile is.
pub(crate) const TILE: f32 = 50.0;
const TILE_ICON: f32 = 20.0;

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
        let _off = theme::off(ui, self.off);
        let on = touch(ui, &label(self.tip.name, self.id), [width, TILE], &self.tip);
        let dl = theme::paint();
        let face = if self.on { t::SELECTED_CARD } else { on.ease(theme::FLAT_BUTTON, t::BUTTON_HOVER, t::BUTTON_PRESS) };
        fill(&dl, on.min, on.max, face);
        if self.on {
            line(&dl, on.min, on.max, t::LINK);
        }
        icon::draw_at(ui, self.icon, [(on.min[0] + (width - TILE_ICON) * 0.5).round(), on.min[1] + space::ICON + 1.0], TILE_ICON, 1.0);
        let words = theme::fit(ui, self.tip.name, width - space::ICON);
        let x = (on.min[0] + (width - ui.calc_text_size(&words)[0]) * 0.5).round();
        text(ui, &dl, x, on.max[1] - size::ROW, size::ROW, width, t::TEXT, &words);
        on.ring(ui, &dl, false);
        on.clicked
    }
}

/// `tiles` in rows of `columns` across the pane. The one that was pressed.
pub(crate) fn grid(ui: &Ui, columns: usize, tiles: &[Tile<'_>]) -> Option<usize> {
    let [x, y] = ui.cursor_screen_pos();
    let across = ui.content_region_avail()[0] - 2.0 * space::ICON;
    let w = ((across - (columns - 1) as f32 * space::ICON) / columns as f32).floor().max(1.0);
    let mut hit = None;
    for (n, tile) in tiles.iter().enumerate() {
        let (column, row) = ((n % columns) as f32, (n / columns) as f32);
        ui.set_cursor_screen_pos([x + space::ICON + column * (w + space::ICON), y + space::ICON + row * (TILE + space::ICON)]);
        if tile.show(ui, w) {
            hit = Some(n);
        }
    }
    end_at(ui, [x, y + space::ICON + tiles.len().div_ceil(columns) as f32 * (TILE + space::ICON)]);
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
        let at = ui.cursor_screen_pos();
        let on = touch(ui, &format!("##{}", self.id), [side; 2], &self.tip);
        let dl = theme::paint();
        fill(&dl, on.min, on.max, t::WELL);
        match self.picture {
            Some(picture) => {
                ui.set_cursor_screen_pos([at[0] + 2.0, at[1] + 2.0]);
                icon::fitted(ui, picture, self.size.map(|s| s as f32), [side - 4.0; 2]);
            }
            None => icon::draw_at(ui, Icon::Picture, [mid(at[0], side, size::ICON), mid(at[1], side, size::ICON)], size::ICON, 0.5),
        }
        line(&dl, on.min, on.max, if self.on { t::LINK } else { on.ease(t::FIELD_LINE, t::TEXT, t::ACCENT) });
        on.ring(ui, &dl, self.on);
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

impl Plate<'_> {
    /// How tall one `width` wide is.
    pub(crate) fn height(width: f32) -> f32 {
        (width * 0.75).round() + size::ROW
    }

    /// Draw it `width` wide.
    pub(crate) fn show(&self, ui: &Ui, width: f32) -> Touch {
        let on = touch(ui, &label(self.tip.name, self.id), [width, Self::height(width)], &self.tip);
        let dl = theme::paint();
        fill(&dl, on.min, on.max, if self.selected { t::SELECTED_CARD } else { on.ease(theme::FLAT_BUTTON, t::BUTTON_HOVER, t::BUTTON_PRESS) });
        let foot = [on.max[0], on.max[1] - size::ROW];
        fill(&dl, on.min, foot, t::WELL);
        match self.picture {
            Some(picture) => {
                ui.get_window_draw_list().add_image(picture, on.min, foot, [0.0; 2], [1.0; 2], theme::ink([1.0; 4]));
            }
            None => {
                let words = theme::fit(ui, self.nothing, width - 2.0 * space::ICON);
                let x = on.min[0] + ((width - ui.calc_text_size(&words)[0]) * 0.5).floor();
                text(ui, &dl, x, on.min[1], foot[1] - on.min[1], width, t::DIM, &words);
            }
        }
        line(&dl, on.min, foot, if self.selected { t::LINK } else { on.ease(t::LINE, t::BUTTON_LINE, t::ACCENT) });
        let mut end = on.max[0] - space::ICON;
        if let Some((icon, words)) = self.mark {
            let w = ui.calc_text_size(words)[0].ceil();
            end -= w;
            text(ui, &dl, end, foot[1], size::ROW, w + 1.0, t::DIM, words);
            end -= size::ICON + 2.0;
            icon::draw(ui, icon, [end, mid(foot[1], size::ROW, size::ICON)]);
            end -= space::ICON;
        }
        let x = on.min[0] + space::ICON;
        text(ui, &dl, x, foot[1], size::ROW, end - x, t::TEXT, self.tip.name);
        on.ring(ui, &dl, false);
        on
    }
}

/// The least and the most of a [`Strip`]'s picture that shows.
const STRIP: [f32; 2] = [14.0, 48.0];

/// A row of a list with a picture under its name, a point for each of its
/// pixels and cut off at the row's end: a font, by a line drawn in it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Strip<'a> {
    pub id: &'a str,
    /// Its name stands over the picture.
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
    /// How tall one with a picture `tall` pixels high is.
    pub(crate) fn height(tall: Option<u32>) -> f32 {
        size::ROW + tall.map_or(STRIP[0], |tall| (tall as f32).clamp(STRIP[0], STRIP[1])) + space::WORD
    }

    /// Draw it across the pane.
    pub(crate) fn show(&self, ui: &Ui) -> Touch {
        let w = ui.content_region_avail()[0];
        let tall = Self::height(self.picture.map(|p| p.1[1]));
        let on = tight(ui, || touch(ui, &label(self.tip.name, self.id), [w, tall], &self.tip));
        let [selected, focused] = self.selected;
        let lit = selected && focused;
        let dl = theme::paint();
        fill(&dl, on.min, on.max, row_fill(&on, selected, focused));
        let (x, end) = (on.min[0] + space::EDGE, on.max[0] - space::EDGE);
        let note_w = ui.calc_text_size(self.note)[0].ceil();
        let name_w = text(ui, &dl, x, on.min[1], size::ROW, end - x, if lit { t::ON_SELECTED } else { t::TEXT }, self.tip.name);
        if x + name_w + space::WORD + note_w <= end {
            text(ui, &dl, end - note_w, on.min[1], size::ROW, note_w + 1.0, if lit { t::ON_SELECTED_NOTE } else { t::DIM }, self.note);
        }
        let top = on.min[1] + size::ROW;
        match self.picture {
            Some((picture, [wide, high])) if wide > 0 && high > 0 => {
                let shown = [(end - x).clamp(1.0, wide as f32), (high as f32).min(STRIP[1])];
                let part = [shown[0] / wide as f32, shown[1] / high as f32];
                super::easel::square(ui, true, || icon::part(ui, picture, [x, top], [x + shown[0], top + shown[1]], [0.0; 2], part));
            }
            _ => _ = text(ui, &dl, x, top, STRIP[0], end - x, if lit { t::ON_SELECTED_NOTE } else { t::DIM }, self.nothing),
        }
        on.ring(ui, &dl, lit);
        on
    }
}

/// How tall a layer is, and its picture.
pub(crate) const LAYER: f32 = 42.0;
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
        let eye_w = size::ICON + 2.0 * space::ICON;
        let dl = theme::paint();
        let ground = if self.selected { if self.focused { t::SELECTED } else { t::SELECTED_IDLE } } else { theme::FLAT_BUTTON };
        fill(&dl, [x, y], [x + w, y + LAYER], ground);
        let mut hit = LayerHit::default();
        if let Some(shown) = self.shown {
            let (name, does) = if shown { ("Hide", "Hides the layer. Option hides the others") } else { ("Show", "Shows the layer") };
            let eye = tight(ui, || touch(ui, &format!("##{}-eye", self.id), [eye_w, LAYER], &Tip::new(name, does)));
            icon::draw_at(ui, Icon::Show, [eye.min[0] + space::ICON, mid(y, LAYER, size::ICON)], size::ICON, if shown { 1.0 } else { 0.3 });
            eye.ring(ui, &dl, self.selected);
            hit.eye = eye.clicked;
        }
        ui.set_cursor_screen_pos([x + eye_w, y]);
        let on = tight(ui, || touch(ui, &label(self.tip.name, self.id), [w - eye_w, LAYER], &self.tip));
        if !self.selected {
            fill(&dl, on.min, on.max, on.ease(theme::FLAT_BUTTON, t::BUTTON_HOVER, t::BUTTON_PRESS));
        }
        let a = [on.min[0] + space::ICON, mid(y, LAYER, LAYER_PICTURE)];
        let b = [a[0] + LAYER_PICTURE, a[1] + LAYER_PICTURE];
        fill(&dl, a, b, t::WELL);
        match self.picture {
            Some(picture) => {
                ui.get_window_draw_list().add_image(picture, a, b, [0.0; 2], [1.0; 2], theme::ink([1.0; 4]));
            }
            None => icon::draw(ui, self.icon, [mid(a[0], LAYER_PICTURE, size::ICON), mid(a[1], LAYER_PICTURE, size::ICON)]),
        }
        line(&dl, a, b, t::LINE);
        let share_w = ui.calc_text_size(self.share)[0].ceil();
        let end = on.max[0] - share_w - space::EDGE;
        let lit = self.selected && self.focused;
        let ink = |rest| if lit { t::ON_SELECTED } else { rest };
        let hidden = self.shown == Some(false);
        let at = b[0] + space::WORD;
        text(ui, &dl, at, y + 2.0, size::ROW - 1.0, end - at - space::WORD, ink(if hidden { t::DIM } else { t::TEXT }), self.tip.name);
        text(ui, &dl, at, y + size::ROW, size::ROW - 1.0, end - at - space::WORD, ink(t::DIM), self.note);
        text(ui, &dl, end, y, LAYER, share_w + 1.0, ink(t::DIM), self.share);
        on.ring(ui, &dl, lit);
        end_at(ui, [x, y + LAYER]);
        hit.clicked = on.clicked;
        hit.touch = on;
        hit
    }
}
