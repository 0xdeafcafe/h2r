//! Things shown by their picture: a card of a picker's grid, a small one
//! for a pane, a wide row with a picture at its left, and a [`Shot`], a
//! picture that is never stretched with its name under it, as the Start
//! Page lists levels.

pub(crate) mod captioned;
pub(crate) mod checklist;
pub(crate) mod level;
pub(crate) mod picture;
pub(crate) mod poster;
#[cfg(feature = "native")]
pub(crate) mod tile;
pub(crate) mod topic;

use dear_imgui_rs::{TextureId, Ui};

use super::button::{Mark, box_face};
use super::icon::{self, Icon};
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{Touch, cut_to, fill, label, line, mid, name_of, text, touch};
use crate::theme::{self, Paint};

/// A picture on the GPU, and its own size in pixels.
pub(crate) type Shown = (TextureId, [u32; 2]);

/// The .th face shared by picture cards and tiles.
pub(super) const THUMB: [f32; 4] = t::THUMB;
pub(super) const NAME_LINE: f32 = size::BODY_LINE;
pub(super) const CAPTION_LINE: f32 = size::CAPTION_LINE;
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
pub(crate) fn cover(_ui: &Ui, picture: Shown, a: [f32; 2], b: [f32; 2], focus: [f32; 2]) {
    picture::cover_on(&theme::paint(), picture, a, b, focus);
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

/// A photograph's geometry in a gallery or shelf.
#[allow(dead_code)] // Fixed-height shelves opt in when measuring their cells.
#[derive(Clone, Copy)]
pub(crate) enum ShotSize {
    Standard,
    Shelf,
    Object,
    SkyPicker,
}

impl ShotSize {
    fn picture_height(self, width: f32) -> f32 {
        match self {
            Self::Standard => (width * 9.0 / 16.0).round(),
            Self::Shelf => 84.0,
            Self::Object => size::OBJECT_PICTURE[1],
            Self::SkyPicker => size::SKY_PICKER_PICTURE.min(width * 9.0 / 12.0),
        }
    }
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
        Self::height_as(width, ShotSize::Standard)
    }

    pub(crate) fn height_as(width: f32, format: ShotSize) -> f32 {
        format.picture_height(width) + SHOT_WORDS
    }

    fn face(&self, ui: &Ui, on: &Touch, foot: f32) {
        let dl = theme::paint();
        let (a, b) = (on.min, [on.max[0], foot]);
        picture::preview(ui, &dl, a, b, self.picture, self.icon);
    }

    /// Its picture alone, `size`.
    pub(crate) fn alone(&self, ui: &Ui, size: [f32; 2]) -> Touch {
        if size.into_iter().any(|side| side <= 0.0) { return Touch::default(); }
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
        self.show_as(ui, width, ShotSize::Standard)
    }

    pub(crate) fn show_as(&self, ui: &Ui, width: f32, format: ShotSize) -> Touch {
        if width <= 0.0 { return Touch::default(); }
        let _off = crate::ui::kit::touch::disabled::off(ui, self.off);
        let on = touch(ui, &label(self.tip.name, self.id), [width, Self::height_as(width, format)], &self.tip);
        super::focus::row(ui);
        let foot = on.min[1] + format.picture_height(width);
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

    pub(crate) fn recent_height(width: f32) -> f32 {
        ShotSize::Standard.picture_height(width) + 48.0
    }

    /// A recently opened document: a photo and two lines in its border.
    pub(crate) fn recent(&self, ui: &Ui, width: f32, first: bool) -> Touch {
        let on = touch(ui, &label(self.tip.name, self.id), [width, Self::recent_height(width)], &self.tip);
        super::focus::row(ui);
        let dl = theme::paint();
        let foot = on.min[1] + ShotSize::Standard.picture_height(width);
        fill(&dl, on.min, on.max, on.ease(t::PANE, t::FIELD_HOVER, t::FIELD));
        self.face(ui, &on, foot);
        let edge = if first || on.hovered || on.focused { t::LINK } else { t::LINE };
        line(&dl, on.min, on.max, edge);
        let left = on.min[0] + space::WORD;
        let room = width - 2.0 * space::WORD;
        {
            let _bold = super::words::push_bold(ui);
            text(ui, &dl, left, foot + 5.0, size::BODY_LINE, room, t::TEXT, self.tip.name);
        }
        text(ui, &dl, left, foot + 23.0, size::BODY_LINE, room, t::DIM, self.note);
        on.ring(ui, &dl, false);
        on
    }

    /// How tall one of a grid to pick from is, `width` wide.
    pub(crate) fn pick_height(width: f32) -> f32 {
        Self::pick_height_as(width, ShotSize::Standard)
    }

    pub(crate) fn pick_height_as(width: f32, format: ShotSize) -> f32 {
        format.picture_height(width) + PICK_WORDS
    }

    /// One of a grid to pick from: its picture over its name and its note,
    /// on a face that says whether it is picked. `tag` (how long it is, how
    /// big) stands on glass in the corner of the picture.
    pub(crate) fn pick(&self, ui: &Ui, width: f32, selected: bool, tag: &str) -> Touch {
        self.pick_as(ui, width, selected, tag, ShotSize::Standard)
    }

    pub(crate) fn pick_as(&self, ui: &Ui, width: f32, selected: bool, tag: &str, format: ShotSize) -> Touch {
        if width <= 0.0 { return Touch::default(); }
        let _off = crate::ui::kit::touch::disabled::off(ui, self.off);
        let on = touch(ui, &label(self.tip.name, self.id), [width, Self::pick_height_as(width, format)], &self.tip.taken(selected));
        super::focus::row(ui);
        let dl = theme::paint();
        if selected {
            fill(&dl, on.min, on.max, t::SELECTED_CARD);
        }
        let foot = on.min[1] + format.picture_height(width);
        self.face(ui, &on, foot);
        let inset = if matches!(format, ShotSize::Shelf) { space::icon() } else { CAPTION_PAD };
        card_caption(ui, &dl, &on, foot, inset, self.tip.name, self.note);
        {
            let _small = crate::ui::kit::words::push_caption(ui);
            let pad = space::icon();
            let w = (ui.calc_text_size(tag)[0].ceil() + 2.0 * pad).min(width - 2.0 * pad);
            if !tag.is_empty() && w > 2.0 * pad && foot - on.min[1] >= PICK_TAG + 2.0 * pad {
                let b = [on.max[0] - pad, foot - pad];
                let a = [b[0] - w, b[1] - PICK_TAG];
                fill(&dl, a, b, t::WINDOW);
                text(ui, &dl, a[0] + pad, a[1], PICK_TAG, w - 2.0 * pad, t::LABEL, tag);
            }
        }
        thumb_edge(&dl, on.min, [on.max[0], foot], selected);
        on.ring(ui, &dl, false);
        on
    }
}

fn card_caption(ui: &Ui, dl: &Paint, on: &Touch, foot: f32, inset: f32, name: &str, note: &str) {
    let _clip = dl.clip([on.min[0], foot], on.max);
    let x = on.min[0] + inset;
    let y = foot + CAPTION_PAD;
    let room = on.max[0] - x - inset;
    name_of(ui, dl, on, [x, y], NAME_LINE, room, t::TEXT, name);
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
const CARD_PICTURE_H: f32 = 84.0;
pub(crate) const CARD: [f32; 2] = [132.0, CARD_PICTURE_H + PICK_WORDS];
/// A pane's card, three across, and its picture.
pub(crate) const SMALL: [f32; 2] = [SMALL_PICTURE[0], SMALL_PICTURE[1] + PICK_WORDS];
pub(crate) const SMALL_PICTURE: [f32; 2] = [88.0, 52.0];
const BUILDING_PICTURE: [f32; 2] = [92.0, 84.0];
/// A piece in the Place library keeps its source under the name.
pub(crate) const PLACE: [f32; 2] = [104.0, size::PLACE_PICTURE + PICK_WORDS];
pub(crate) const BUILDING: [f32; 2] = [BUILDING_PICTURE[0], BUILDING_PICTURE[1] + PICK_WORDS];
/// A list uses a square preview. The full picture is in the tooltip.
pub(crate) const PICTURE_ROW: f32 = size::ROW;
/// How tall a way to go on is, and the inset and size of its icon.
pub(crate) const CHOICE: f32 = 52.0;
const CHOICE_ICON: [f32; 2] = [13.0, 24.0];
/// The room of the box at the right of a [`Card::member`].
const MEMBER_BOX: f32 = 32.0;

/// Pictured choices with different row pitches and framing in the drawings.
#[allow(dead_code)] // Callers opt in with a cell tall enough for their kind of choice.
#[derive(Clone, Copy)]
pub(crate) enum PicturedChoice {
    TestLevel,
    Rotation,
    Recent,
    Package,
    CampaignSaved,
    CampaignSource,
    SkullSetMember,
}

impl PicturedChoice {
    fn metrics(self) -> (f32, [f32; 2], f32) {
        match self {
            Self::TestLevel => (45.0, size::TEST_LEVEL_PICTURE, 4.0),
            Self::Rotation => (80.0, size::ROTATION_PICTURE, 8.0),
            Self::Recent => (52.0, size::RECENT_PICTURE, 6.0),
            Self::Package => (84.0, size::PACKAGE_THUMB, 4.0),
            Self::CampaignSaved => (52.0, [72.0, 40.0], 6.0),
            Self::CampaignSource => (56.0, [84.0, 44.0], 6.0),
            Self::SkullSetMember => (48.0, [32.0; 2], 8.0),
        }
    }

    pub(crate) fn height(self) -> f32 {
        self.metrics().0
    }

    /// Fit the crop to the allotted cell, reserving room for the name.
    fn art(self, [w, h]: [f32; 2]) -> [f32; 2] {
        let (_, [pw, ph], pad) = self.metrics();
        let scale = (((w - 2.0 * pad) * 0.6 / pw).min((h - 2.0 * pad) / ph)).clamp(0.0, 1.0);
        [pw * scale, ph * scale]
    }
}

enum CardCaption {
    Pair,
    Small,
    Name,
}

impl Card<'_> {
    pub(super) fn picture(&self, ui: &Ui, a: [f32; 2], b: [f32; 2]) {
        let dl = theme::paint();
        match self.picture {
            Some(picture) => {
                fill(&dl, a, b, THUMB);
                dl.image(picture, a, b, [0.0; 2], [1.0; 2], theme::IMAGE);
            }
            None => picture::preview(ui, &dl, a, b, None, self.icon),
        }
    }

    /// A card of a grid.
    pub(crate) fn show(&self, ui: &Ui) -> Touch {
        let off = crate::ui::kit::touch::disabled::off(ui, self.off);
        let width = CARD[0].min(ui.content_region_avail()[0]);
        if width <= 0.0 { return Touch::default(); }
        let on = touch(ui, &label(self.tip.name, self.id), [width, CARD[1]], &self.tip.key(Bound::Focused("Return")));
        super::focus::row(ui);
        let dl = theme::paint();
        if self.selected {
            fill(&dl, on.min, on.max, t::SELECTED_CARD);
        }
        let foot = [on.max[0], on.min[1] + CARD_PICTURE_H];
        self.picture(ui, on.min, foot);
        thumb_edge(&dl, on.min, foot, self.selected);
        card_caption(ui, &dl, &on, foot[1], CAPTION_PAD, self.tip.name, self.note);
        on.ring(ui, &dl, false);
        drop(off);
        on
    }

    /// One of a few ways to go on, `width` wide: its icon, what it is and a
    /// line about it. The one Return takes is `selected`.
    pub(crate) fn choice(&self, ui: &Ui, width: f32) -> Touch {
        if width <= 0.0 { return Touch::default(); }
        let off = crate::ui::kit::touch::disabled::off(ui, self.off);
        let tip = if self.selected { self.tip.key(Bound::Focused("Return")) } else { self.tip };
        let on = touch(ui, &label(self.tip.name, self.id), [width, CHOICE], &tip.taken(self.selected));
        super::focus::row(ui);
        self.words(ui, &on, on.max[0]);
        on.ring(ui, &theme::paint(), false);
        drop(off);
        on
    }

    /// A [`Self::choice`] with a drawing where its icon would be, `art` wide:
    /// `draw` is given the middle of the room it has, and how big that is.
    pub(crate) fn drawn(&self, ui: &Ui, width: f32, art: f32, draw: impl FnOnce([f32; 2], [f32; 2])) -> Touch {
        if width <= 0.0 { return Touch::default(); }
        let off = crate::ui::kit::touch::disabled::off(ui, self.off);
        let tip = if self.tip.key == Bound::None { self.tip.key(Bound::Focused("Return")) } else { self.tip };
        let on = touch(ui, &label(self.tip.name, self.id), [width, CHOICE], &tip);
        super::focus::row(ui);
        self.ground(&on, on.max[0]);
        let art = art.clamp(0.0, (width - 2.0 * space::edge()).max(0.0));
        let room = [art, CHOICE - 2.0 * space::edge()];
        if art > 0.0 {
            let dl = theme::paint();
            // Legacy drawings may paint beyond the nominal art height.
            let _clip = dl.clip(on.min, [on.min[0] + space::edge() + art, on.max[1]]);
            draw([on.min[0] + space::edge() + art * 0.5, (on.min[1] + on.max[1]) * 0.5], room);
        }
        self.lines(ui, &on, on.min[0] + art + 2.0 * space::edge());
        on.ring(ui, &theme::paint(), false);
        drop(off);
        on
    }

    /// A named pictured choice constrained to the caller's cell.
    #[allow(dead_code)] // The page supplies the picture dimensions and cell.
    pub(crate) fn pictured(&self, ui: &Ui, [w, h]: [f32; 2], format: PicturedChoice, shown: Option<Shown>) -> Touch {
        self.pictured_with_trail(ui, [w, h], format, shown, "")
    }

    /// A pictured choice with a passive value at the end of the row.
    pub(crate) fn pictured_with_trail(
        &self, ui: &Ui, [w, h]: [f32; 2], format: PicturedChoice, shown: Option<Shown>, trail: &str,
    ) -> Touch {
        let h = h.min(format.height());
        if w <= 0.0 || h <= 0.0 { return Touch::default(); }
        let _off = crate::ui::kit::touch::disabled::off(ui, self.off);
        let tip = if self.tip.key == Bound::None { self.tip.key(Bound::Focused("Return")) } else { self.tip };
        let on = touch(ui, &label(self.tip.name, self.id), [w, h], &tip);
        super::focus::row(ui);
        self.ground(&on, on.max[0]);
        let dl = theme::paint();
        let (_, _, pad) = format.metrics();
        let [pw, ph] = format.art([w, h]);
        let mut left = on.min[0] + pad;
        if pw >= size::ICON && ph >= size::ICON {
            let a = [left, mid(on.min[1], h, ph)];
            let b = [a[0] + pw, a[1] + ph];
            picture::preview(ui, &dl, a, b, shown, self.icon);
            thumb_edge(&dl, a, b, self.selected);
            left = b[0] + space::word();
        }
        // A row that adds its level says so at its end.
        let adds = matches!(format, PicturedChoice::CampaignSource) && self.off.is_none();
        let kept = if adds { size::ICON + space::WORD } else { 0.0 };
        if adds {
            icon::draw_at(ui, Icon::Add, [on.max[0] - kept, mid(on.min[1], h, size::ICON)], size::ICON, 1.0);
        }
        self.lines_in(ui, &on, left, trail, kept);
        on.ring(ui, &dl, false);
        on
    }

    /// One of the things a set can have, `width` wide, laid out as a
    /// [`Self::choice`]. The box at its right says whether the set has it
    /// (`has`) and has a tip of its own. The card, and whether the box was pressed.
    pub(crate) fn member(&self, ui: &Ui, width: f32, has: bool, tick: &Tip<'_>) -> (Touch, bool) {
        let off = crate::ui::kit::touch::disabled::off(ui, self.off);
        let [x, y] = ui.cursor_screen_pos();
        if width <= 0.0 { return (Touch::default(), false); }
        let box_width = MEMBER_BOX.min(width * 0.5);
        let on = touch(ui, &label(self.tip.name, self.id), [width - box_width, CHOICE], &self.tip.key(Bound::Focused("Return")));
        super::focus::row(ui);
        self.words(ui, &on, x + width);
        let dl = theme::paint();
        on.ring(ui, &dl, false);
        if box_width < size::CHECK { return (on, false); }
        ui.set_cursor_screen_pos([x + width - box_width, y]);
        let boxed = touch(ui, &format!("##{}-has", self.id), [box_width, CHOICE], &tick.key(Bound::Focused("Space")));
        let at = [mid(boxed.min[0], box_width, size::CHECK), mid(y, CHOICE, size::CHECK)];
        box_face(&dl, at, Mark::Tick, has, false, boxed.ease(t::DIM, t::TEXT, t::ACCENT));
        boxed.ring(ui, &dl, false);
        super::touch::end_at(ui, [x, y + CHOICE]);
        drop(off);
        (on, boxed.clicked)
    }

    /// The face of a [`Self::choice`] and its words, as far as `end`.
    fn words(&self, ui: &Ui, on: &Touch, end: f32) {
        self.ground(on, end);
        let x = on.min[0] + CHOICE_ICON[0];
        let icon = CHOICE_ICON[1];
        if x + icon + space::word() <= on.max[0] {
            icon::draw_at(ui, self.icon, [x, mid(on.min[1], CHOICE, icon)], icon, 1.0);
            self.lines(ui, on, x + icon + space::edge());
        } else {
            self.lines(ui, on, on.min[0] + space::icon());
        }
    }

    fn ground(&self, on: &Touch, end: f32) {
        let dl = theme::paint();
        let b = [end, on.max[1]];
        fill(&dl, on.min, b, if self.selected { t::SELECTED_CARD } else { on.ease(t::PANE, t::WINDOW, t::BUTTON_PRESS) });
        line(&dl, on.min, b, if self.selected { t::LINK } else { on.ease(t::LINE, t::BUTTON_LINE, t::ACCENT) });
    }

    /// Its name and its note, one over the other, from `x`.
    fn lines(&self, ui: &Ui, on: &Touch, x: f32) {
        self.lines_in(ui, on, x, "", 0.0);
    }

    fn lines_in(&self, ui: &Ui, on: &Touch, x: f32, trail: &str, kept: f32) {
        let dl = theme::paint();
        let _clip = dl.clip(on.min, on.max);
        let end = on.max[0] - space::WORD - kept;
        let mut room = end - x;
        let h = on.max[1] - on.min[1];
        if !trail.is_empty() {
            let width = ui.calc_text_size(trail)[0].ceil();
            if width + space::WORD <= room * 0.5 {
                text(ui, &dl, end - width, on.min[1], h, width, t::TEXT, trail);
                room -= width + space::WORD;
            }
        }
        let pitch = if self.note.is_empty() || h < NAME_LINE + CAPTION_LINE { NAME_LINE } else { NAME_LINE + CAPTION_LINE };
        let y = mid(on.min[1], h, pitch);
        name_of(ui, &dl, on, [x, y], NAME_LINE, room, t::TEXT, self.tip.name);
        if pitch > NAME_LINE {
            let _caption = super::words::push_caption(ui);
            text(ui, &dl, x, y + NAME_LINE, CAPTION_LINE, room, t::DIM, self.note);
        }
    }

    /// Its picture alone, as large as `size`. Its name is not drawn, and is
    /// in its tooltip.
    pub(crate) fn plain(&self, ui: &Ui, size: [f32; 2]) -> Touch {
        if size.into_iter().any(|side| side <= 0.0) { return Touch::default(); }
        let off = crate::ui::kit::touch::disabled::off(ui, self.off);
        let on = touch(ui, &label("", self.id), size, &self.tip.key(Bound::Focused("Return")));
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
        self.small_with(ui, width, SMALL_PICTURE[1], nothing, CardCaption::Pair)
    }

    pub(crate) fn place(&self, ui: &Ui, width: f32) -> Touch {
        self.small_with(ui, width.min(PLACE[0]), size::PLACE_PICTURE, "", CardCaption::Pair)
    }

    pub(crate) fn building(&self, ui: &Ui, width: f32) -> Touch {
        self.small_with(ui, width.min(BUILDING_PICTURE[0]), BUILDING_PICTURE[1], "", CardCaption::Pair)
    }

    /// How much vertical room to keep for a swatch and its caption.
    pub(crate) const fn swatch_height(photo: f32) -> f32 {
        photo + CAPTION_LINE + 2.0 * CAPTION_PAD
    }

    /// How wide a [`Self::swatch`] is that has all of its caption.
    pub(crate) fn swatch_width(&self, ui: &Ui) -> f32 {
        let _small = super::words::push_caption(ui);
        let note = if self.note.is_empty() { 0.0 } else { ui.calc_text_size(self.note)[0] + CAPTION_PAD };
        (ui.calc_text_size(self.tip.name)[0] + note).ceil()
    }

    /// One cropped picture with a single caption. The host chooses the
    /// picture size, including a narrower last column if space is tight.
    pub(crate) fn swatch(&self, ui: &Ui, [width, photo]: [f32; 2]) -> Touch {
        self.small_with(ui, width, photo, "", CardCaption::Small)
    }

    /// A picture with one inset name in the body face.
    pub(crate) fn named_swatch(&self, ui: &Ui, [width, photo]: [f32; 2]) -> Touch {
        self.small_with(ui, width, photo, "", CardCaption::Name)
    }

    fn small_with(&self, ui: &Ui, width: f32, photo: f32, nothing: &str, caption: CardCaption) -> Touch {
        let height = match caption {
            CardCaption::Pair => photo + PICK_WORDS,
            CardCaption::Small => Self::swatch_height(photo),
            CardCaption::Name => photo + CAPTION_PAD + NAME_LINE,
        };
        if width <= 0.0 { return Touch::default(); }
        let off = crate::ui::kit::touch::disabled::off(ui, self.off);
        let on = touch(ui, &label(self.tip.name, self.id), [width, height], &self.tip.key(Bound::Focused("Return")).taken(self.selected));
        let inset = if matches!(caption, CardCaption::Small) { 0.0 } else { CAPTION_PAD };
        cut_to(self.tip.name, &super::words::fit_name(ui, self.tip.name, (width - 2.0 * inset).max(0.0)));
        super::focus::row(ui);
        let dl = theme::paint();
        if self.selected {
            fill(&dl, on.min, on.max, t::SELECTED_CARD);
        }
        let foot = [on.max[0], on.min[1] + photo];
        if nothing.is_empty() {
            self.picture(ui, on.min, foot);
        } else {
            fill(&dl, on.min, foot, THUMB);
            let x = on.min[0] + ((width - ui.calc_text_size(nothing)[0]) * 0.5).floor().max(0.0);
            text(ui, &dl, x, on.min[1], photo, on.max[0] - x, t::DIM, nothing);
        }
        thumb_edge(&dl, on.min, foot, self.selected);
        let y = foot[1] + CAPTION_PAD;
        match caption {
            CardCaption::Pair => card_caption(ui, &dl, &on, foot[1], CAPTION_PAD, self.tip.name, self.note),
            CardCaption::Small => {
                let _small = super::words::push_caption(ui);
                // How much of it there is, at the end of its line.
                let note = if self.note.is_empty() { 0.0 } else { ui.calc_text_size(self.note)[0] + CAPTION_PAD };
                name_of(ui, &dl, &on, [on.min[0], y], CAPTION_LINE, width - note, t::LABEL, self.tip.name);
                if note > 0.0 {
                    text(ui, &dl, on.min[0] + width - note + CAPTION_PAD, y, CAPTION_LINE, note, t::DIM, self.note);
                }
            }
            CardCaption::Name => {
                let room = (width - 2.0 * CAPTION_PAD).max(0.0);
                name_of(ui, &dl, &on, [on.min[0] + CAPTION_PAD, y], NAME_LINE, room, t::TEXT, self.tip.name);
            }
        }
        on.ring(ui, &dl, false);
        drop(off);
        on
    }

    /// A single list line with the full description and picture on hover.
    pub(crate) fn compact(&self, ui: &Ui, width: f32) -> Touch {
        self.line(ui, width, None)
    }

    /// The same row nested under a tree branch.
    pub(crate) fn child(&self, ui: &Ui, width: f32, depth: usize) -> Touch {
        self.line(ui, width, Some(depth))
    }

    fn line(&self, ui: &Ui, width: f32, depth: Option<usize>) -> Touch {
        let row = super::row::Row::new(self.id, self.tip.name);
        let hit = depth.map_or(row.list(), |n| row.tree(n, None))
            .picture(self.picture)
            .icon(self.icon)
            .note(self.note)
            .does(self.tip.does)
            .selected(self.selected, ui.is_window_focused())
            .off(self.off)
            .show_width(ui, width);
        super::focus::row(ui);
        if self.off.is_none() {
            let note = if self.tip.note.is_empty() || self.tip.note == self.note || self.note.is_empty() {
                if self.note.is_empty() { self.tip.note.to_owned() } else { self.note.to_owned() }
            } else {
                format!("{} · {}", self.note, self.tip.note)
            };
            let tip = Tip {
                picture: self.tip.picture.or(self.picture),
                note: &note,
                key: if self.tip.key == Bound::None { Bound::Focused("Return") } else { self.tip.key },
                ..self.tip
            };
            super::tips::last(ui, &tip);
        }
        hit.at
    }

    pub(crate) fn row(&self, ui: &Ui, width: f32) -> Touch {
        self.compact(ui, width)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictured_choices_keep_their_art_inside_the_assigned_row() {
        for (format, height, art) in [
            (PicturedChoice::TestLevel, 45.0, [64.0, 36.0]),
            (PicturedChoice::Rotation, 80.0, [140.0, 64.0]),
            (PicturedChoice::Recent, 52.0, [68.0, 40.0]),
            (PicturedChoice::Package, 84.0, [76.0, 76.0]),
        ] {
            assert_eq!(format.height(), height);
            assert_eq!(format.art([300.0, height]), art);
            let [w, h] = format.art([30.0, 20.0]);
            assert!(w < 30.0 && h < 20.0);
            assert!((w / h - art[0] / art[1]).abs() < 0.001);
        }
    }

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
