//! Where the parts of the Wrap bench stand: the model over the model in
//! squares and colours at the left, its picture flat at the right.

use super::super::picture;
use super::super::{Facts, Model};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::feedback;
use crate::ui::kit::pane::Splitter;
use crate::ui::kit::tokens::size;
use crate::ui::kit::touch::end_at;
use crate::ui::shell::Cx;

/// How wide the picture is to start with, and the most of the room it takes
/// then.
const FLAT_W: f32 = 628.0;
const FLAT_SHARE: f32 = 0.575;
/// The least of either side, side by side. With less they stand one over the
/// other.
const SIDE_W: f32 = 420.0;
/// The least there is of any part once it is dragged.
const LEAST: f32 = 160.0;

/// How the room is cut: the models' width, and the picture's; one over the
/// other when there is too little for both.
fn cut(room: f32, asked: Option<f32>) -> Option<[f32; 2]> {
    let all = room - size::PANE_GAP;
    if all < 2.0 * SIDE_W {
        return None;
    }
    let flat = asked.unwrap_or(FLAT_W.min(all * FLAT_SHARE)).clamp(SIDE_W, all - SIDE_W).round();
    Some([all - flat, flat])
}

impl Model {
    /// The document of the bench.
    pub(in crate::ui::screens::model) fn wrap(&mut self, cx: &mut Cx<'_, '_>, f: &Facts) {
        let ui = cx.ui;
        let (room, [x, y]) = (cx.room, ui.cursor_screen_pos());
        let sides = cut(room[0], self.lay.wide);
        // The models: both with room for both, else the one over the picture.
        let (models, gap) = (sides.map_or(room[0], |s| s[0]), size::PANE_GAP);
        let ends = [LEAST, (room[1] - gap - LEAST).max(LEAST)];
        let usual = ((room[1] - gap) * 0.5).round();
        let tall = self.lay.tall.unwrap_or(usual).clamp(ends[0], ends[1]);
        cx.room = [models, tall];
        self.view.draw(cx, f, &mut self.desk, &mut self.lay, &mut self.shape, &mut self.bumps, super::super::Bench::Wrap);
        if let Some(piece) = self.view.piece() {
            self.lay.follow(cx, f, &self.desk, &piece);
        }
        ui.set_cursor_screen_pos([x, y + tall]);
        let mut to = tall;
        if (Splitter { id: "model-lay-tall", upright: false, length: models, after: false, usual: &[usual], ends }).show(ui, &mut to) {
            self.lay.tall = Some(to);
        }
        let left = (room[1] - tall - gap).max(1.0);
        ui.set_cursor_screen_pos([x, y + tall + gap]);
        let Some([_, flat]) = sides else {
            self.flat(cx, [room[0], left]);
            cx.room = room;
            return end_at(ui, [x, y + room[1]]);
        };
        cx.room = [models, left];
        self.view.beneath(cx, f, &mut self.desk, &mut self.lay);
        ui.set_cursor_screen_pos([x + models, y]);
        let all = room[0] - gap;
        let mut to = flat;
        let usual = FLAT_W.min(all * FLAT_SHARE).max(SIDE_W).round();
        if (Splitter { id: "model-lay-wide", upright: true, length: room[1], after: true, usual: &[usual], ends: [SIDE_W, all - SIDE_W] }).show(ui, &mut to) {
            self.lay.wide = Some(to);
        }
        ui.set_cursor_screen_pos([x + models + gap, y]);
        self.flat(cx, [flat, room[1]]);
        cx.room = room;
        end_at(ui, [x, y + room[1]]);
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
    fn the_picture_has_most_of_the_room_and_the_models_enough() {
        let gap = size::PANE_GAP;
        assert_eq!(cut(1200.0 + gap, None), Some([572.0, 628.0]));
        assert_eq!(cut(1000.0 + gap, None), Some([425.0, 575.0]));
        assert_eq!(cut(850.0 + gap, None), Some([420.0, 430.0]), "the models keep what they need");
        assert_eq!(cut(1200.0 + gap, Some(2000.0)), Some([420.0, 780.0]));
        assert_eq!(cut(800.0, None), None, "one over the other");
    }
}
