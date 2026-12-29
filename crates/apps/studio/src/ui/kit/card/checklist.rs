//! A pictured choice with its requirements inside a single control.

use dear_imgui_rs::{Key, Ui};

use super::{Shown, picture};
use crate::theme;
use crate::ui::kit::{
    focus,
    icon::{self, Icon},
    tips::{Bound, Tip},
    tokens::{self as t, size, space},
    touch::{fill, label, line, mid, name_of, text, touch},
    words,
};

pub(crate) type Entry = (&'static str, Icon);

pub(crate) struct Checklist<'a> {
    pub id: &'a str,
    pub tip: Tip<'a>,
    pub picture: Option<Shown>,
    pub icon: Icon,
    pub selected: bool,
    pub groups: &'a [(&'a str, &'a [Entry])],
}

const PICTURE_H: f32 = 150.0;
const PAD_X: f32 = 12.0;
const PAD_Y: f32 = 10.0;
const ROW_H: f32 = 22.0;
const SECTION_GAP: f32 = 6.0;

impl Checklist<'_> {
    pub(crate) fn height(groups: &[(&str, &[Entry])]) -> f32 {
        let sections = groups.len();
        let rows = groups.iter().map(|(_, rows)| rows.len()).sum::<usize>();
        PICTURE_H + 2.0 * PAD_Y + ROW_H + space::EDGE
            + (sections + rows) as f32 * ROW_H + sections.saturating_sub(1) as f32 * SECTION_GAP
    }

    pub(crate) fn show(&self, ui: &Ui, width: f32, height: f32) -> bool {
        let tip = self.tip.key(Bound::Focused("Return")).taken(self.selected);
        let on = touch(ui, &label(tip.name, self.id), [width, height], &tip);
        focus::row(ui);

        let dl = theme::paint();
        let ground = if self.selected { t::SELECTED_CARD } else { on.ease(t::PANE, t::WINDOW, t::BUTTON_PRESS) };
        let edge = if self.selected { t::LINK } else { on.ease(t::LINE, t::BUTTON_LINE, t::ACCENT) };
        fill(&dl, on.min, on.max, ground);
        let [x, y] = on.min;
        let foot = y + PICTURE_H;
        let end = on.max[0];
        let image_end = [end, foot];
        match self.picture {
            Some(picture) => picture::cover_on(&dl, picture, on.min, image_end, [0.5; 2]),
            None => picture::plain(ui, &dl, on.min, image_end, self.icon),
        }
        fill(&dl, [x, foot], [end, foot + 1.0], t::LINE);
        line(&dl, on.min, on.max, edge);

        let _clip = dl.clip(on.min, on.max);
        let left = x + PAD_X;
        let caption = left + size::ICON + space::EDGE;
        let mut top = foot + PAD_Y;
        icon::draw_at(ui, self.icon, [left, mid(top, ROW_H, size::ICON)], size::ICON, 1.0);
        {
            let _font = words::push_title(ui);
            name_of(ui, &dl, &on, [caption, top], ROW_H, end - caption - PAD_X, t::TEXT, tip.name);
        }
        top += ROW_H + space::EDGE;
        for (heading, rows) in self.groups {
            text(ui, &dl, left, top, ROW_H, end - left - PAD_X, t::DIM, heading);
            top += ROW_H;
            for (name, icon) in *rows {
                icon::draw_at(ui, *icon, [left, mid(top, ROW_H, size::ICON)], size::ICON, 1.0);
                text(ui, &dl, caption, top, ROW_H, end - caption - PAD_X, t::TEXT, name);
                top += ROW_H;
            }
            top += SECTION_GAP;
        }
        on.ring(ui, &dl, false);
        on.clicked || on.key(ui, Key::Enter) || on.key(ui, Key::KeypadEnter)
    }
}
