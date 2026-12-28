//! A compact picture row on a numbered line. Its grip and settings take
//! the same drag as the name. The row has one keyboard focus target.

use dear_imgui_rs::{ItemFlags, TextureId, Ui};

use super::card::Card;
use super::coin;
use super::row::{row_fill, row_lit};
use super::tokens::{self as t, size};
use super::touch::{Touch, fill, mid, text, tight, touch};
use crate::theme;

pub(crate) struct Mission<'a> {
    pub card: Card<'a>,
    pub number: usize,
    pub last: bool,
    pub difficulty: &'a str,
    /// No lit bars when the player chooses.
    pub bars: usize,
    pub skulls: &'a [TextureId],
    pub count: usize,
}

const LEAD: f32 = 40.0;
const BARS: f32 = 25.0;
const COIN: f32 = 17.0;

impl Mission<'_> {
    pub(crate) fn show(&self, ui: &Ui, width: f32) -> Touch {
        let [x, y] = ui.cursor_screen_pos();
        let h = size::row();
        // Keep the names legible as the pane narrows. Lose the difficulty
        // word first, then the coins. The tooltip keeps the whole setting.
        let spare = (width - LEAD - 130.0).max(0.0);
        let coins = ((spare - BARS) / COIN).floor().clamp(0.0, 5.0) * COIN;
        let words = if spare - BARS - coins >= 104.0 { 104.0 } else { 0.0 };
        let tail = if spare >= BARS { BARS + words + coins } else { 0.0 };
        let edge = x + width - tail;
        let side = |part: &str, at: f32, w: f32| {
            let _plain = ui.push_item_flag(ItemFlags::NO_NAV, true);
            ui.set_cursor_screen_pos([at, y]);
            tight(ui, || touch(ui, &format!("##{}-{part}", self.card.id), [w, h], &self.card.tip))
        };
        let grip = side("grip", x, LEAD);
        let marks = (tail > 0.0).then(|| side("settings", edge, tail));
        ui.set_cursor_screen_pos([x + LEAD, y]);
        let mut on = self.card.compact(ui, (width - LEAD - tail).max(1.0));
        for part in [Some(grip), marks].into_iter().flatten() {
            on.hovered |= part.hovered;
            on.clicked |= part.clicked;
            on.held |= part.held;
            on.pressed |= part.pressed;
        }
        on.min[0] = x;
        on.max[0] = x + width;
        let dl = theme::paint();
        let focused = ui.is_window_focused();
        let bg = row_fill(&on, self.card.selected, focused);
        fill(&dl, [x, y], [x + LEAD, y + h], bg);
        let centre = [x + 25.0, y + h * 0.5];
        let [u, v] = centre;
        let dot = grip.ease(t::GRIP, t::TEXT, t::LINK);
        for dy in [-5.0, -1.0, 3.0] {
            fill(&dl, [x + 3.0, v + dy], [x + 5.0, v + dy + 2.0], dot);
        }
        let start = if self.number == 1 { v } else { y - 1.0 };
        let end = if self.last { v } else { y + h + 1.0 };
        fill(&dl, [u, start], [u + 1.0, end], t::BUTTON_LINE);
        let picked = self.card.selected;
        dl.add_circle(centre, 9.5, theme::ink(if picked { t::ACCENT } else { t::BAND })).filled(true).build();
        dl.add_circle(centre, 9.5, theme::ink(if picked { t::LINK } else { t::BUTTON_LINE })).build();
        let number = self.number.to_string();
        let n = ui.calc_text_size(&number)[0].ceil();
        text(ui, &dl, u - (n * 0.5).ceil(), y, h, n + 1.0, if picked { t::ON_SELECTED } else { t::TEXT }, &number);

        if tail > 0.0 {
            fill(&dl, [edge, y], [x + width, y + h], bg);
            let ink = if row_lit(&on, picked, focused) { t::ON_SELECTED_NOTE } else { t::DIM };
            for i in 0..4 {
                let left = edge + i as f32 * 5.0;
                let top = v + 2.0 - i as f32 * 3.0;
                fill(&dl, [left, top], [left + 3.0, v + 6.0], if i < self.bars { t::GOLD } else { t::GRIP });
            }
            text(ui, &dl, edge + BARS, y, h, words, ink, self.difficulty);
            let at = edge + BARS + words;
            let slots = (coins / COIN) as usize;
            let room = if self.count > self.skulls.len().min(slots) { slots.saturating_sub(2) } else { slots };
            let shown = self.skulls.len().min(room);
            coin::miniatures(ui, [at, mid(y, h, COIN)], coins, &self.skulls[..shown]);
            if shown < self.count {
                let right = at + shown as f32 * COIN;
                text(ui, &dl, right, y, h, x + width - right, ink, &format!("+{}", self.count - shown));
            }
        }
        on
    }
}
