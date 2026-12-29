//! The Getting started grid, with compact and picture-led cards.

use dear_imgui_rs::Ui;

use super::{CAPTION_LINE, NAME_LINE, Shown, picture};
use crate::theme;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, space};
use crate::ui::kit::touch::{end_at, fill, label, line, mid, text, tight, touch};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Topic<'a> {
    pub id: &'a str,
    pub tip: Tip<'a>,
    pub about: &'a str,
    pub picture: Option<Shown>,
    pub icon: Icon,
    pub selected: bool,
}

const GAP: f32 = 6.0;
const PAD: f32 = 8.0;
const LEAST: f32 = 164.0;
const COMPACT_PICTURE: [f32; 2] = [60.0, 40.0];
const MAX_PICTURE_HEIGHT: f32 = 144.0;
const MAX_NARROW_PICTURE_HEIGHT: f32 = 80.0;

/// The grid has ten cards, so each row is full at either breakpoint.
#[derive(Clone, Copy)]
pub(crate) struct Grid {
    pub across: usize,
    pub width: f32,
    pub height: f32,
    picture: [f32; 2],
    large: bool,
}

impl Grid {
    pub(crate) fn new(width: f32, large: bool) -> Self {
        let room = |n: usize| (width - 2.0 * PAD - (n - 1) as f32 * GAP) / n as f32;
        let across = [5, 2].into_iter().find(|&n| room(n) >= LEAST).unwrap_or(1);
        let width = room(across).floor().max(1.0);
        let picture = if large {
            let wide = (width - 2.0 * PAD).max(1.0);
            let limit = if across == 5 { MAX_PICTURE_HEIGHT } else { MAX_NARROW_PICTURE_HEIGHT };
            [wide, (wide * 9.0 / 16.0).round().clamp(1.0, limit)]
        } else {
            [COMPACT_PICTURE[0].min((width - 2.0 * PAD).max(1.0)), COMPACT_PICTURE[1]]
        };
        let words = NAME_LINE + CAPTION_LINE;
        let height = 2.0 * PAD + if large { picture[1] + space::ICON + words } else { picture[1].max(words) };
        Self { across, width, height, picture, large }
    }

    pub(crate) fn bounds(self, n: usize) -> [[f32; 2]; 2] {
        let a = [PAD + (n % self.across) as f32 * (self.width + GAP), PAD + (n / self.across) as f32 * (self.height + GAP)];
        [a, [a[0] + self.width, a[1] + self.height]]
    }

    fn foot(self, count: usize) -> f32 {
        let rows = count.div_ceil(self.across) as f32;
        2.0 * PAD + rows * self.height + (rows - 1.0).max(0.0) * GAP
    }
}

/// Pictures, names and captions share the same positions throughout the
/// grid. The full name and caption also appear in the card's tip.
pub(crate) fn show(ui: &Ui, cards: &[Topic<'_>], width: f32, large: bool) -> Option<usize> {
    let [x, y] = ui.cursor_screen_pos();
    let grid = Grid::new(width, large);
    let mut hit = None;
    for (n, card) in cards.iter().enumerate() {
        let [dx, dy] = grid.bounds(n)[0];
        ui.set_cursor_screen_pos([x + dx, y + dy]);
        let tip = card.tip.note(card.about).key(Bound::Focused("Return")).taken(card.selected);
        let on = tight(ui, || touch(ui, &label(card.tip.name, card.id), [grid.width, grid.height], &tip));
        super::super::focus::row(ui);
        let dl = theme::paint();
        let face = if card.selected { t::SELECTED_CARD } else { on.ease(t::PANE, t::WINDOW, t::BUTTON_PRESS) };
        fill(&dl, on.min, on.max, face);
        line(&dl, on.min, on.max, if card.selected { t::LINK } else { on.ease(t::LINE, t::BUTTON_LINE, t::ACCENT) });
        let a = [on.min[0] + PAD, on.min[1] + PAD];
        let b = [a[0] + grid.picture[0], a[1] + grid.picture[1]];
        picture::preview(ui, &dl, a, b, card.picture, card.icon);
        line(&dl, a, b, t::LINE);
        let [left, top] =
            if grid.large { [a[0], b[1] + space::ICON] } else { [b[0] + PAD, mid(on.min[1], grid.height, NAME_LINE + CAPTION_LINE)] };
        let room = on.max[0] - left - PAD;
        text(ui, &dl, left, top, NAME_LINE, room, t::TEXT, card.tip.name);
        {
            let _small = crate::ui::kit::words::push_caption(ui);
            text(ui, &dl, left, top + NAME_LINE, CAPTION_LINE, room, t::DIM, card.about);
        }
        on.ring(ui, &dl, false);
        if on.clicked {
            hit = Some(n);
        }
    }
    end_at(ui, [x, y + grid.foot(cards.len())]);
    hit
}
