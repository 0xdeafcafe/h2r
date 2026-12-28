//! A numbered campaign row. Its grip, picture and title share drag handling
//! and the row has one keyboard focus target.

use dear_imgui_rs::{ItemFlags, TextureId, Ui};

use super::card::{Card, Shown, picture, thumb_edge};
use super::coin::{self, MISSION_COIN};
use super::layout::{Area, Pad};
use super::row::{row_fill, row_lit};
use super::tokens::{self as t, size, space};
use super::touch::{Touch, end_at, fill, label, mid, text, tight, touch};
use crate::theme::{self, Paint};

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

const COMPACT_LEAD: f32 = 40.0;
const COMPACT_COIN: f32 = 17.0;
const PICTURE_LEAD: f32 = 66.0;
const PICTURE_WIDTH: f32 = 320.0;
const PICTURE_INSET: f32 = 6.0;
const DETAILS_HEADER: f32 = 48.0;
const NAME_ROOM: f32 = 130.0;
const DIFFICULTY_BARS: f32 = 25.0;
const DIFFICULTY_WORD: f32 = 104.0;
const MAX_COINS: usize = 5;

#[derive(Clone, Copy)]
struct Settings {
    word: f32,
    coins: f32,
}

impl Settings {
    fn width(self) -> f32 {
        DIFFICULTY_BARS + self.word + self.coins
    }
}

/// Campaign rows with a photo, and the selected row with space for its form.
#[allow(dead_code)] // Campaigns supplies the row cell and the form.
#[derive(Clone, Copy)]
pub(crate) enum MissionSize {
    Pictured,
    Expanded,
}

impl MissionSize {
    pub(crate) fn height(self) -> f32 {
        match self {
            Self::Pictured => 80.0,
            Self::Expanded => 220.0,
        }
    }

    fn photo(self, width: f32, height: f32, lead: f32) -> [f32; 2] {
        let photo_height = self.height() - 2.0 * PICTURE_INSET;
        let width = (width - lead - 2.0 * space::edge()).max(0.0);
        let scale = (width * 0.6 / PICTURE_WIDTH)
            .min((height - 2.0 * PICTURE_INSET) / photo_height)
            .clamp(0.0, 1.0);
        [PICTURE_WIDTH * scale, photo_height * scale]
    }
}

impl Mission<'_> {
    /// The compact row fits a caller that allocates one list line.
    pub(crate) fn show(&self, ui: &Ui, width: f32) -> Touch {
        if width <= 0.0 { return Touch::default(); }
        let [x, y] = ui.cursor_screen_pos();
        let h = size::row();
        let lead = if width >= 2.0 * COMPACT_LEAD { COMPACT_LEAD } else { 0.0 };
        let spare = (width - lead - NAME_ROOM).max(0.0);
        let settings = self.settings_layout(spare, COMPACT_COIN);
        let tail = settings.map_or(0.0, Settings::width);
        let edge = x + width - tail;
        let grip = (lead > 0.0).then(|| self.side(ui, "grip", [x, y], [lead, h]));
        let marks = settings.map(|_| self.side(ui, "settings", [edge, y], [tail, h]));
        ui.set_cursor_screen_pos([x + lead, y]);
        let mut on = self.card.compact(ui, width - lead - tail);
        Self::join(&mut on, grip);
        Self::join(&mut on, marks);
        on.min[0] = x;
        on.max[0] = x + width;
        let dl = theme::paint();
        let focused = ui.is_window_focused();
        let bg = row_fill(&on, self.card.selected, focused);
        if let Some(grip) = grip {
            fill(&dl, [x, y], [x + lead, y + h], bg);
            self.track(ui, &dl, [x, y], h, 25.0, 9.5, 3.0, grip);
        }
        if let Some(settings) = settings {
            fill(&dl, [edge, y], [x + width, y + h], bg);
            let ink = if row_lit(&on, self.card.selected, focused) { t::ON_SELECTED_NOTE } else { t::DIM };
            self.settings(ui, &dl, [edge, y], h, settings, COMPACT_COIN, ink);
        }
        end_at(ui, [x, y + h]);
        on
    }

    /// Paint a measured mission row. The expanded form gets its own bounds
    /// and keeps its input targets clear of the picture and title drag targets.
    #[allow(dead_code)] // Campaigns can use this when moving its inline form into the row.
    pub(crate) fn show_pictured(
        &self, ui: &Ui, room: [f32; 2], format: MissionSize, shown: Option<Shown>,
    ) -> (Touch, Option<Area>) {
        let [w, h] = [room[0], room[1].min(format.height())];
        if w <= 0.0 || h <= 0.0 { return (Touch::default(), None); }
        let [x, y] = ui.cursor_screen_pos();
        let _off = super::touch::disabled::off(ui, self.card.off);
        let row = Area::here(ui, [w, h]);
        let lead = if w >= 2.0 * PICTURE_LEAD && h >= 26.0 { PICTURE_LEAD } else { 0.0 };
        let [pw, ph] = format.photo(w, h, lead);
        let (pw, ph) = if pw >= size::ICON && ph >= size::ICON { (pw, ph) } else { (0.0, 0.0) };
        let left = lead + pw;
        let header = match format {
            MissionSize::Pictured => h,
            MissionSize::Expanded => DETAILS_HEADER.min(h),
        };
        let picture_hit = (left > 0.0).then(|| self.side(ui, "picture", [x, y], [left, h]));
        ui.set_cursor_screen_pos([x + left, y]);
        let mut on = tight(ui, || touch(ui, &label(self.card.tip.name, self.card.id), [w - left, header], &self.card.tip));
        super::focus::row(ui);
        Self::join(&mut on, picture_hit);
        let dl = theme::paint();
        let picked = self.card.selected;
        let focused = ui.is_window_focused();
        let lit = row_lit(&on, picked, focused);
        let bg = if picked { t::SELECTED_CARD } else { on.ease(t::DOCUMENT, t::ROW_HOVER, t::BUTTON_PRESS) };
        let (a, b) = row.corners();
        fill(&dl, a, b, bg);
        fill(&dl, [x, (b[1] - 1.0).max(y)], b, t::ROW_LINE);
        let clip = dl.clip(a, b);
        if let Some(grip) = picture_hit.filter(|_| lead > 0.0) {
            self.track(ui, &dl, a, h, 40.0, 13.0, 8.0, grip);
        }
        if pw > 0.0 {
            let at = [x + lead, mid(y, h, ph)];
            let to = [at[0] + pw, at[1] + ph];
            if shown.is_none() && self.card.picture.is_some() {
                self.card.picture(ui, at, to);
            } else {
                picture::preview(ui, &dl, at, to, shown, self.card.icon);
            }
            thumb_edge(&dl, at, to, picked);
        }
        let at = x + left + space::edge();
        let width = b[0] - space::edge() - at;
        let settings = self.settings_layout((width - NAME_ROOM).max(0.0), MISSION_COIN)
            .filter(|_| header >= MISSION_COIN);
        let words = width - settings.map_or(0.0, |settings| settings.width() + space::word());
        let top = mid(y, header, super::card::NAME_LINE + super::card::CAPTION_LINE);
        let (ink, note) = if lit { (t::ON_SELECTED, t::ON_SELECTED_NOTE) } else { (t::TEXT, t::DIM) };
        super::touch::cut_to(self.card.tip.name, &super::words::fit(ui, self.card.tip.name, words));
        text(ui, &dl, at, top, super::card::NAME_LINE, words, ink, self.card.tip.name);
        {
            let _caption = super::words::push_caption(ui);
            text(ui, &dl, at, top + super::card::NAME_LINE, super::card::CAPTION_LINE, words, note, self.card.note);
        }
        if let Some(settings) = settings {
            self.settings(ui, &dl, [b[0] - space::edge() - settings.width(), y], header, settings, MISSION_COIN, note);
        }
        drop(clip);
        on.ring(ui, &dl, false);
        (on.min, on.max) = (a, b);
        end_at(ui, [x, y + h]);
        let form = row.pad(Pad { left: left + space::edge(), top: header, right: space::edge(), bottom: PICTURE_INSET });
        (on, (!form.is_empty()).then_some(form))
    }

    fn side(&self, ui: &Ui, part: &str, at: [f32; 2], size: [f32; 2]) -> Touch {
        let _plain = ui.push_item_flag(ItemFlags::NO_NAV, true);
        ui.set_cursor_screen_pos(at);
        tight(ui, || touch(ui, &format!("##{}-{part}", self.card.id), size, &self.card.tip))
    }

    fn join(on: &mut Touch, part: Option<Touch>) {
        if let Some(part) = part {
            on.hovered |= part.hovered;
            on.clicked |= part.clicked;
            on.held |= part.held;
            on.pressed |= part.pressed;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn track(&self, ui: &Ui, dl: &Paint, [x, y]: [f32; 2], h: f32, centre: f32, radius: f32, grip_x: f32, grip: Touch) {
        let [u, v] = [x + centre, y + h * 0.5];
        let dot = grip.ease(t::GRIP, t::TEXT, t::LINK);
        for dy in [-5.0, -1.0, 3.0] {
            fill(dl, [x + grip_x, v + dy], [x + grip_x + 2.0, v + dy + 2.0], dot);
        }
        let start = if self.number == 1 { v } else { y };
        let end = if self.last { v } else { y + h };
        fill(dl, [u, start], [u + 1.0, end], t::BUTTON_LINE);
        let picked = self.card.selected;
        dl.add_circle([u, v], radius, theme::ink(if picked { t::ACCENT } else { t::FIELD })).filled(true).build();
        dl.add_circle([u, v], radius, theme::ink(if picked { t::LINK } else { t::BUTTON_LINE })).build();
        let number = if radius > 10.0 { format!("{:02}", self.number) } else { self.number.to_string() };
        let n = ui.calc_text_size(&number)[0].ceil().min(2.0 * radius);
        text(ui, dl, mid(u - radius, 2.0 * radius, n), y, h, n, if picked { t::ON_SELECTED } else { t::TEXT }, &number);
    }

    fn settings_layout(&self, spare: f32, coin: f32) -> Option<Settings> {
        if spare < DIFFICULTY_BARS { return None; }
        let all_coins = self.count.min(MAX_COINS) as f32 * coin;
        let coins = (((spare - DIFFICULTY_BARS) / coin).floor() * coin).min(all_coins);
        let word = if spare - DIFFICULTY_BARS - coins >= DIFFICULTY_WORD { DIFFICULTY_WORD } else { 0.0 };
        Some(Settings { word, coins })
    }

    #[allow(clippy::too_many_arguments)]
    fn settings(&self, ui: &Ui, dl: &Paint, [x, y]: [f32; 2], h: f32, settings: Settings, coin: f32, ink: [f32; 4]) {
        let v = y + h * 0.5;
        for i in 0..4 {
            let left = x + i as f32 * 5.0;
            let top = v + 2.0 - i as f32 * 3.0;
            fill(dl, [left, top], [left + 3.0, v + 6.0], if i < self.bars { t::GOLD } else { t::GRIP });
        }
        text(ui, dl, x + DIFFICULTY_BARS, y, h, settings.word, ink, self.difficulty);
        let at = x + DIFFICULTY_BARS + settings.word;
        let slots = (settings.coins / coin) as usize;
        let mut shown = self.skulls.len().min(self.count).min(slots);
        let overflow = |shown| format!("+{}", self.count - shown);
        while shown > 0 && shown < self.count
            && ui.calc_text_size(&overflow(shown))[0] > settings.coins - shown as f32 * coin
        {
            shown -= 1;
        }
        coin::miniature_strip(ui, [at, mid(y, h, coin)], settings.coins, coin, &self.skulls[..shown]);
        if shown < self.count {
            let used = shown as f32 * coin;
            text(ui, dl, at + used, y, h, settings.coins - used, ink, &overflow(shown));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mission_photos_have_drawn_sizes_and_shrink_to_the_cell() {
        for (format, height) in [(MissionSize::Pictured, 68.0), (MissionSize::Expanded, 208.0)] {
            assert_eq!(format.photo(800.0, format.height(), PICTURE_LEAD), [320.0, height]);
            let [w, h] = format.photo(180.0, 44.0, PICTURE_LEAD);
            assert!(w < 180.0 - PICTURE_LEAD && h <= 32.0);
            assert!((w / h - 320.0 / height).abs() < 0.001);
        }
    }
}
