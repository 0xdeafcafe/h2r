//! Things shown by their picture: a card of a picker's grid, a small one
//! for a pane, a wide row with a picture at its left, and a [`Shot`], a
//! picture that is never stretched with its name under it, as the Start
//! Page lists levels.

pub(crate) mod captioned;
pub(crate) mod level;
pub(crate) mod picture;
pub(crate) mod poster;

use dear_imgui_rs::{TextureId, Ui};

use super::button::{Mark, box_face};
use super::icon::{self, Icon};
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{Touch, fill, label, line, mid, text, touch};
use crate::theme::{self, Paint};

/// A picture on the GPU, and its own size in pixels.
pub(crate) type Shown = (TextureId, [u32; 2]);

/// The .th face shared by picture cards and tiles.
pub(super) const THUMB: [f32; 4] = [26.0 / 255.0, 26.0 / 255.0, 28.0 / 255.0, 1.0];
pub(super) const NAME_LINE: f32 = 16.0;
pub(super) const CAPTION_LINE: f32 = 14.0;
pub(super) const CAPTION_PAD: f32 = 2.0;

/// One point inside the thumbnail and, when selected, one outside it.
pub(super) fn thumb_edge(dl: &Paint, a: [f32; 2], b: [f32; 2], selected: bool) {
    line(dl, a, b, if selected { t::LINK } else { t::LINE });
    if selected {
        line(dl, a.map(|p| p - 1.0), b.map(|p| p + 1.0), t::LINK);
    }
}

/// The part of a picture of `size` pixels that fills `room`, never
/// stretched: cut on its long side, about `focus` (0 to 1 each way).
pub(crate) fn cover_uv(size: [u32; 2], room: [f32; 2], focus: [f32; 2]) -> ([f32; 2], [f32; 2]) {
    let have = size[0].max(1) as f32 / size[1].max(1) as f32;
    let want = room[0].max(1.0) / room[1].max(1.0);
    let keep = [(want / have).min(1.0), (have / want).min(1.0)];
    let from = [0, 1].map(|i| (1.0 - keep[i]) * focus[i]);
    (from, [from[0] + keep[0], from[1] + keep[1]])
}

/// Draw a picture over `a`..`b`, filled as [`cover_uv`] says.
pub(crate) fn cover(ui: &Ui, (texture, size): Shown, a: [f32; 2], b: [f32; 2], focus: [f32; 2]) {
    let (from, to) = cover_uv(size, [b[0] - a[0], b[1] - a[1]], focus);
    picture::part(ui, texture, [a, b], [from, to], theme::ink([1.0; 4]));
}

/// A square application mark with a quiet inset plate while it uploads.
pub(crate) fn mark(ui: &Ui, picture: Option<TextureId>, side: f32) {
    let [x, y] = ui.cursor_screen_pos().map(f32::round);
    ui.dummy([side, side]);
    if let Some(picture) = picture {
        self::picture::part(ui, picture, [[x, y], [x + side, y + side]], [[0.0; 2], [1.0; 2]], theme::IMAGE);
    } else {
        let inset = side * 0.1;
        fill(&theme::paint(), [x + inset, y + inset], [x + side - inset, y + side - inset], theme::BG);
    }
}

/// A level by its picture: the picture alone, or with its name under it as
/// a link and a dim line under that.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Shot<'a> {
    pub id: &'a str,
    pub tip: Tip<'a>,
    /// When it was open, whose it is.
    pub note: &'a str,
    /// Its picture, or while it has none the icon of its kind.
    pub picture: Option<Shown>,
    pub icon: Icon,
    pub off: Option<&'a str>,
}

/// The two lines under a [`Shot`]'s picture.
const SHOT_WORDS: f32 = 34.0;
/// The same in a grid to pick from, inside its face, and how tall the tag
/// over its picture is.
const PICK_WORDS: f32 = NAME_LINE + CAPTION_LINE + 2.0 * CAPTION_PAD;
const PICK_TAG: f32 = 16.0;

impl Shot<'_> {
    /// How tall one `width` wide is.
    pub(crate) fn height(width: f32) -> f32 {
        Self::picture_h(width) + SHOT_WORDS
    }

    fn picture_h(width: f32) -> f32 {
        (width * 9.0 / 16.0).round()
    }

    fn face(&self, ui: &Ui, on: &Touch, foot: f32) {
        let dl = theme::paint();
        let (a, b) = (on.min, [on.max[0], foot]);
        fill(&dl, a, b, THUMB);
        match self.picture {
            Some(picture) => cover(ui, picture, a, b, [0.5; 2]),
            None => icon::draw_at(ui, self.icon, [mid(a[0], b[0] - a[0], 24.0), mid(a[1], b[1] - a[1], 24.0)], 24.0, 0.6),
        }
    }

    /// Its picture alone, `size`.
    pub(crate) fn alone(&self, ui: &Ui, size: [f32; 2]) -> Touch {
        let _off = crate::ui::kit::touch::disabled::off(ui, self.off);
        let on = touch(ui, &label(self.tip.name, self.id), size, &self.tip);
        super::focus::row(ui);
        self.face(ui, &on, on.max[1]);
        let dl = theme::paint();
        thumb_edge(&dl, on.min, on.max, false);
        on.ring(ui, &dl, false);
        on
    }

    /// The picture with its words under it, `width` wide.
    pub(crate) fn show(&self, ui: &Ui, width: f32) -> Touch {
        let _off = crate::ui::kit::touch::disabled::off(ui, self.off);
        let on = touch(ui, &label(self.tip.name, self.id), [width, Self::height(width)], &self.tip);
        super::focus::row(ui);
        let foot = on.min[1] + Self::picture_h(width);
        self.face(ui, &on, foot);
        let dl = theme::paint();
        thumb_edge(&dl, on.min, [on.max[0], foot], false);
        let ink = on.ease(t::LINK, t::ACCENT_HOVER, t::ACCENT_PRESS);
        text(ui, &dl, on.min[0], foot + 2.0, 18.0, width, ink, self.tip.name);
        let _small = crate::ui::kit::words::push_caption(ui);
        text(ui, &dl, on.min[0], foot + 19.0, 14.0, width, t::DIM, self.note);
        on.ring(ui, &dl, false);
        on
    }

    /// How tall one of a grid to pick from is, `width` wide.
    pub(crate) fn pick_height(width: f32) -> f32 {
        Self::picture_h(width) + PICK_WORDS
    }

    /// One of a grid to pick from: its picture over its name and its note,
    /// on a face that says whether it is picked. `tag` (how long it is, how
    /// big) stands on glass in the corner of the picture.
    pub(crate) fn pick(&self, ui: &Ui, width: f32, selected: bool, tag: &str) -> Touch {
        let _off = crate::ui::kit::touch::disabled::off(ui, self.off);
        let on = touch(ui, &label(self.tip.name, self.id), [width, Self::pick_height(width)], &self.tip);
        super::focus::row(ui);
        let dl = theme::paint();
        if selected {
            fill(&dl, on.min, on.max, t::SELECTED_CARD);
        }
        let foot = on.min[1] + Self::picture_h(width);
        self.face(ui, &on, foot);
        card_caption(ui, &dl, &on, foot, self.tip.name, self.note);
        {
            let _small = crate::ui::kit::words::push_caption(ui);
            if !tag.is_empty() {
                let w = ui.calc_text_size(tag)[0].ceil() + 2.0 * space::icon();
                let b = [on.max[0] - space::icon(), foot - space::icon()];
                let a = [b[0] - w, b[1] - PICK_TAG];
                fill(&dl, a, b, t::GLASS);
                text(ui, &dl, a[0] + space::icon(), a[1], PICK_TAG, w, t::LABEL, tag);
            }
        }
        thumb_edge(&dl, on.min, [on.max[0], foot], selected);
        on.ring(ui, &dl, false);
        on
    }
}

fn card_caption(ui: &Ui, dl: &Paint, on: &Touch, foot: f32, name: &str, note: &str) {
    let x = on.min[0] + CAPTION_PAD;
    let y = foot + CAPTION_PAD;
    let room = on.max[0] - x - CAPTION_PAD;
    text(ui, dl, x, y, NAME_LINE, room, t::TEXT, name);
    let _caption = crate::ui::kit::words::push_caption(ui);
    text(ui, dl, x, y + NAME_LINE, CAPTION_LINE, room, t::DIM, note);
}

/// A card, or a row with a picture.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Card<'a> {
    pub id: &'a str,
    /// Its name, what it is, and its keys.
    pub tip: Tip<'a>,
    /// Under the name: where it is, what game it is from.
    pub note: &'a str,
    /// Its picture, or while it has none the icon of its kind.
    pub picture: Option<TextureId>,
    pub icon: Icon,
    pub selected: bool,
    pub off: Option<&'a str>,
}

/// A card's picture and the words under it.
const CARD_PICTURE_H: f32 = 78.0;
pub(crate) const CARD: [f32; 2] = [132.0, CARD_PICTURE_H + PICK_WORDS];
/// A pane's card, three across, and its picture.
pub(crate) const SMALL: [f32; 2] = [SMALL_PICTURE[0], SMALL_PICTURE[1] + PICK_WORDS];
pub(crate) const SMALL_PICTURE: [f32; 2] = [88.0, 52.0];
/// A picture row, and the picture in it.
pub(crate) const PICTURE_ROW: f32 = 60.0;
const ROW_PICTURE: [f32; 2] = [92.0, 52.0];
/// How tall a way to go on is, its icon's inset and size, and how much its
/// two lines close up.
pub(crate) const CHOICE: f32 = 50.0;
const CHOICE_ICON: [f32; 2] = [13.0, 22.0];
const CHOICE_TIGHT: f32 = 4.0;
/// The room of the box at the right of a [`Card::member`].
const MEMBER_BOX: f32 = 32.0;

impl Card<'_> {
    fn picture(&self, ui: &Ui, a: [f32; 2], b: [f32; 2]) {
        let dl = theme::paint();
        fill(&dl, a, b, THUMB);
        match self.picture {
            Some(picture) => {
                ui.get_window_draw_list().add_image(picture, a, b, [0.0; 2], [1.0; 2], theme::ink([1.0; 4]));
            }
            None => {
                let mid = [(a[0] + b[0] - 24.0) * 0.5, (a[1] + b[1] - 24.0) * 0.5];
                icon::draw_at(ui, self.icon, mid, 24.0, 0.6);
            }
        }
    }

    /// A card of a grid.
    pub(crate) fn show(&self, ui: &Ui) -> Touch {
        let off = crate::ui::kit::touch::disabled::off(ui, self.off);
        let on = touch(ui, &label(self.tip.name, self.id), CARD, &self.tip.key(Bound::Focused("Return")));
        super::focus::row(ui);
        let dl = theme::paint();
        if self.selected {
            fill(&dl, on.min, on.max, t::SELECTED_CARD);
        }
        let foot = [on.max[0], on.min[1] + CARD_PICTURE_H];
        self.picture(ui, on.min, foot);
        thumb_edge(&dl, on.min, foot, self.selected);
        card_caption(ui, &dl, &on, foot[1], self.tip.name, self.note);
        on.ring(ui, &dl, false);
        drop(off);
        on
    }

    /// One of a few ways to go on, `width` wide: its icon, what it is and a
    /// line about it. The one Return takes is `selected`.
    pub(crate) fn choice(&self, ui: &Ui, width: f32) -> Touch {
        let off = crate::ui::kit::touch::disabled::off(ui, self.off);
        let tip = if self.selected { self.tip.key(Bound::Focused("Return")) } else { self.tip };
        let on = touch(ui, &label(self.tip.name, self.id), [width, CHOICE], &tip);
        super::focus::row(ui);
        self.words(ui, &on, on.max[0], 1.0);
        on.ring(ui, &theme::paint(), false);
        drop(off);
        on
    }

    /// A [`Self::choice`] with a drawing where its icon would be, `art` wide:
    /// `draw` is given the middle of the room it has, and how big that is.
    pub(crate) fn drawn(&self, ui: &Ui, width: f32, art: f32, draw: impl FnOnce([f32; 2], [f32; 2])) -> Touch {
        let off = crate::ui::kit::touch::disabled::off(ui, self.off);
        let tip = if self.tip.key == Bound::None { self.tip.key(Bound::Focused("Return")) } else { self.tip };
        let on = touch(ui, &label(self.tip.name, self.id), [width, CHOICE], &tip);
        super::focus::row(ui);
        self.ground(&on, on.max[0]);
        let room = [art, CHOICE - 2.0 * space::edge()];
        draw([on.min[0] + space::edge() + art * 0.5, (on.min[1] + on.max[1]) * 0.5], room);
        self.lines(ui, &on, on.min[0] + art + 2.0 * space::edge());
        on.ring(ui, &theme::paint(), false);
        drop(off);
        on
    }

    /// One of the things a set can have, `width` wide, laid out as a
    /// [`Self::choice`]. The box at its right says whether the set has it
    /// (`has`) and has a tip of its own; its picture is faint while it has
    /// not. The card, and whether the box was pressed.
    pub(crate) fn member(&self, ui: &Ui, width: f32, has: bool, tick: &Tip<'_>) -> (Touch, bool) {
        let off = crate::ui::kit::touch::disabled::off(ui, self.off);
        let [x, y] = ui.cursor_screen_pos();
        let on = touch(ui, &label(self.tip.name, self.id), [width - MEMBER_BOX, CHOICE], &self.tip.key(Bound::Focused("Return")));
        super::focus::row(ui);
        self.words(ui, &on, x + width, if has { 1.0 } else { 0.4 });
        ui.set_cursor_screen_pos([x + width - MEMBER_BOX, y]);
        let boxed = touch(ui, &format!("##{}-has", self.id), [MEMBER_BOX, CHOICE], &tick.key(Bound::Focused("Space")));
        let dl = theme::paint();
        let at = [mid(boxed.min[0], MEMBER_BOX, size::CHECK), mid(y, CHOICE, size::CHECK)];
        box_face(&dl, at, Mark::Tick, has, false, boxed.ease(t::DIM, t::TEXT, t::ACCENT));
        on.ring(ui, &dl, false);
        boxed.ring(ui, &dl, false);
        drop(off);
        (on, boxed.clicked)
    }

    /// The face of a [`Self::choice`] and its words, as far as `end`.
    fn words(&self, ui: &Ui, on: &Touch, end: f32, bright: f32) {
        self.ground(on, end);
        let x = on.min[0] + CHOICE_ICON[0];
        icon::draw_at(ui, self.icon, [x, mid(on.min[1], CHOICE, CHOICE_ICON[1])], CHOICE_ICON[1], bright);
        self.lines(ui, on, x + CHOICE_ICON[1] + space::edge());
    }

    fn ground(&self, on: &Touch, end: f32) {
        let dl = theme::paint();
        let b = [end, on.max[1]];
        fill(&dl, on.min, b, if self.selected { t::SELECTED_CARD } else { on.ease(t::PANE, t::WINDOW, t::BUTTON_PRESS) });
        line(&dl, on.min, b, if self.selected { t::LINK } else { on.ease(t::LINE, t::BUTTON_LINE, t::ACCENT) });
    }

    /// Its name and its note, one over the other, from `x`.
    fn lines(&self, ui: &Ui, on: &Touch, x: f32) {
        let dl = theme::paint();
        let room = on.max[0] - x - space::WORD;
        let y = mid(on.min[1], CHOICE, 2.0 * size::ROW - CHOICE_TIGHT);
        text(ui, &dl, x, y, size::ROW, room, t::TEXT, self.tip.name);
        text(ui, &dl, x, y + size::ROW - CHOICE_TIGHT, size::ROW, room, t::DIM, self.note);
    }

    /// Its picture alone, as large as `size`.
    pub(crate) fn plain(&self, ui: &Ui, size: [f32; 2]) -> Touch {
        let off = crate::ui::kit::touch::disabled::off(ui, self.off);
        let on = touch(ui, &label(self.tip.name, self.id), size, &self.tip.key(Bound::Focused("Return")));
        super::focus::row(ui);
        self.picture(ui, on.min, on.max);
        let dl = theme::paint();
        thumb_edge(&dl, on.min, on.max, self.selected);
        on.ring(ui, &dl, false);
        drop(off);
        on
    }

    /// A card of a pane, `width` wide: its name and its note under it.
    /// With no picture and no icon to stand for one, `nothing` says so in
    /// its place.
    pub(crate) fn small(&self, ui: &Ui, width: f32, nothing: &str) -> Touch {
        let off = crate::ui::kit::touch::disabled::off(ui, self.off);
        let on = touch(ui, &label(self.tip.name, self.id), [width, SMALL[1]], &self.tip.key(Bound::Focused("Return")));
        super::focus::row(ui);
        let dl = theme::paint();
        if self.selected {
            fill(&dl, on.min, on.max, t::SELECTED_CARD);
        }
        let foot = [on.max[0], on.min[1] + SMALL_PICTURE[1]];
        if nothing.is_empty() {
            self.picture(ui, on.min, foot);
        } else {
            fill(&dl, on.min, foot, THUMB);
            let x = on.min[0] + ((width - ui.calc_text_size(nothing)[0]) * 0.5).floor().max(0.0);
            text(ui, &dl, x, on.min[1], SMALL_PICTURE[1], width, t::DIM, nothing);
        }
        thumb_edge(&dl, on.min, foot, self.selected);
        card_caption(ui, &dl, &on, foot[1], self.tip.name, self.note);
        on.ring(ui, &dl, false);
        drop(off);
        on
    }

    /// One list line with a small picture or icon. Keep the name ahead of
    /// the short note and show the full description and picture on hover.
    pub(crate) fn compact(&self, ui: &Ui, width: f32) -> Touch {
        let hit = super::row::Row::new(self.id, self.tip.name)
            .list()
            .picture(self.picture)
            .icon(self.icon)
            .note(self.note)
            .name_first()
            .does(self.tip.does)
            .selected(self.selected, ui.is_window_focused())
            .off(self.off)
            .show_width(ui, width);
        super::focus::row(ui);
        if self.off.is_none() {
            let tip = Tip {
                picture: self.tip.picture.or(self.picture),
                key: if self.tip.key == Bound::None { Bound::Focused("Return") } else { self.tip.key },
                ..self.tip
            };
            super::tips::last(ui, &tip);
        }
        hit.at
    }

    /// A row across `width`, its words beside the picture.
    pub(crate) fn row(&self, ui: &Ui, width: f32) -> Touch {
        let off = crate::ui::kit::touch::disabled::off(ui, self.off);
        let on = touch(ui, &label(self.tip.name, self.id), [width, PICTURE_ROW], &self.tip.key(Bound::Focused("Return")));
        super::focus::row(ui);
        let dl = theme::paint();
        fill(&dl, on.min, on.max, if self.selected { t::SELECTED_IDLE } else { on.ease(theme::FLAT_BUTTON, t::WINDOW, t::LINE) });
        let a = [on.min[0] + space::icon(), on.min[1] + space::icon()];
        let b = [a[0] + ROW_PICTURE[0], a[1] + ROW_PICTURE[1]];
        self.picture(ui, a, b);
        line(&dl, a, b, t::LINE);
        let x = b[0] + 12.0;
        let room = on.max[0] - x - space::WORD;
        let ink = on.ease(t::TEXT, t::ACCENT_HOVER, t::LINK);
        let y = mid(on.min[1], PICTURE_ROW, 2.0 * size::ROW);
        text(ui, &dl, x, y, size::ROW, room, ink, self.tip.name);
        text(ui, &dl, x, y + size::ROW, size::ROW, room, t::DIM, self.note);
        on.ring(ui, &dl, false);
        drop(off);
        on
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture is cut on its long side alone, about the point asked for.
    #[test]
    fn a_picture_fills_its_room_and_is_never_stretched() {
        for (size, room) in [([2232, 400], [1100.0, 176.0]), ([400, 400], [356.0, 200.0]), ([640, 360], [172.0, 97.0])] {
            let (a, b) = cover_uv(size, room, [0.5, 0.6]);
            let shown = [(b[0] - a[0]) * size[0] as f32, (b[1] - a[1]) * size[1] as f32];
            assert!((shown[0] / shown[1] - room[0] / room[1]).abs() < 0.01, "{size:?} in {room:?}: {shown:?}");
            assert!(a.iter().chain(&b).all(|v| (0.0..=1.0).contains(v)));
        }
        assert_eq!(cover_uv([100, 200], [100.0, 100.0], [0.5, 1.0]), ([0.0, 0.5], [1.0, 1.0]));
    }
}
