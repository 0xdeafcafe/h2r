//! The model and its flat picture, with a second view for comparing stretch
//! and squares. Weapons keep the comparison and their piece cards beside
//! the sheet. Other models have their piece cards below the views.

use super::super::picture;
use super::super::{Bench, Facts, Model};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::pane::Splitter;
use crate::ui::kit::tokens::size;
use crate::ui::kit::touch::end_at;
use crate::ui::shell::Cx;

const WEAPON_SHEET: f32 = 628.0;
const PIECES_HEIGHT: f32 = 168.0;
const LEAST_VIEW: f32 = 160.0;

pub(super) fn weapon(f: &Facts) -> bool {
    f.setup.target.group.0 == *b"weap"
}

/// The width of each view, or one over the other when room is tight.
fn cut(room: f32, asked: Option<f32>, weapon: bool) -> Option<[f32; 2]> {
    let all = room - size::PANE_GAP;
    if all < 2.0 * LEAST_VIEW {
        return None;
    }
    let usual = if weapon { WEAPON_SHEET.min(all - LEAST_VIEW) } else { all * 0.5 };
    let flat = asked.unwrap_or(usual).clamp(LEAST_VIEW, all - LEAST_VIEW).round();
    Some([all - flat, flat])
}

impl Model {
    pub(in crate::ui::screens::model) fn wrap(&mut self, cx: &mut Cx<'_, '_>, f: &Facts) {
        let ui = cx.ui;
        let room = cx.room;
        let [x, y] = ui.cursor_screen_pos();
        let weapon = weapon(f);
        self.lay.weapon = weapon;
        self.lay.hands = f.setup.target.other.map(|_| f.setup.target.hands);
        let gap = size::PANE_GAP;
        let footer = !weapon && room[1] >= LEAST_VIEW + PIECES_HEIGHT + gap;
        self.lay.footer = footer;
        let height = room[1] - if footer { PIECES_HEIGHT + gap } else { 0.0 };
        let sides = cut(room[0], self.lay.wide, weapon);
        let models = sides.map_or(room[0], |s| s[0]);
        let stacked = sides.is_none();
        let diagnostic = !stacked && (weapon || self.lay.diagnostic()) && height >= 2.0 * LEAST_VIEW + gap;
        let split = stacked || diagnostic;
        let least = LEAST_VIEW.min(((height - gap) * 0.5).max(1.0));
        let ends = [least, (height - gap - least).max(least)];
        let usual = ((height - gap) * 0.5).round().clamp(ends[0], ends[1]);
        let tall = if split { self.lay.tall.unwrap_or(usual).clamp(ends[0], ends[1]) } else { height };
        cx.room = [models, tall];
        self.view.draw(cx, f, &mut self.desk, &mut self.lay, &mut self.shape, &mut self.bumps, Bench::Wrap);
        if let Some(piece) = self.view.piece() {
            self.lay.follow(cx, f, &self.desk, &piece);
        }
        if split {
            ui.set_cursor_screen_pos([x, y + tall]);
            let mut to = tall;
            if (Splitter { id: "model-lay-tall", upright: false, length: models, after: false, usual: &[usual], ends }).show(ui, &mut to) {
                self.lay.tall = Some(to);
            }
            ui.set_cursor_screen_pos([x, y + tall + gap]);
            cx.room = [models, (height - tall - gap).max(1.0)];
            if diagnostic {
                self.view.beneath(cx, f, &mut self.desk, &mut self.lay);
            }
        }
        if let Some([_, flat]) = sides {
            ui.set_cursor_screen_pos([x + models, y]);
            let mut to = flat;
            let usual = cut(room[0], None, weapon).map(|s| s[1]).unwrap_or(flat);
            let ends = [LEAST_VIEW, room[0] - gap - LEAST_VIEW];
            if (Splitter { id: "model-lay-wide", upright: true, length: height, after: true, usual: &[usual], ends }).show(ui, &mut to) {
                self.lay.wide = Some(to);
            }
            ui.set_cursor_screen_pos([x + models + gap, y]);
            self.flat(cx, [flat, height]);
        } else {
            let flat = cx.room;
            self.flat(cx, flat);
        }
        cx.room = room;
        end_at(ui, [x, y + height]);
        if footer {
            ui.set_cursor_screen_pos([x, y + height + gap]);
            self.lay.pieces_pane(cx, [room[0], PIECES_HEIGHT]);
        }
    }

    fn flat(&mut self, cx: &mut Cx<'_, '_>, room: [f32; 2]) {
        if self.lay.shows.is_some() {
            return self.lay.flat(cx, room);
        }
        let (words, hint) = match self.view.piece() {
            Some(_) => ("Nothing it shows has a material", "Pick a version of a part that draws something"),
            None => (picture::NOT_YET, "Its picture shows here with it"),
        };
        feedback::empty(cx.ui, "model-lay-none", Icon::Picture, words, hint, None, room);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn models_split_evenly_and_weapons_give_the_sheet_628_points() {
        let gap = size::PANE_GAP;
        assert_eq!(cut(1200.0 + gap, None, false), Some([600.0, 600.0]));
        assert_eq!(cut(1000.0 + gap, None, true), Some([372.0, 628.0]));
        assert_eq!(cut(600.0 + gap, None, true), Some([160.0, 440.0]));
        assert_eq!(cut(1200.0 + gap, Some(2000.0), false), Some([160.0, 1040.0]));
        assert_eq!(cut(300.0, None, false), None);
    }
}
