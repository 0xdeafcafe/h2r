//! The model and its flat picture, with a second view for comparing stretch
//! and squares. Weapons keep the comparison and their piece cards beside
//! the sheet. Other models have their piece cards below the views.

use super::super::picture;
use super::super::{Bench, Facts, Model};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Edge, Len};
use crate::ui::kit::pane::Splitter;
use crate::ui::kit::tokens::size;
use crate::ui::shell::Cx;

const PIECES_HEIGHT: f32 = size::LEVEL_CARD;
const LEAST_VIEW: f32 = size::LIST_SIDE_MIN;

pub(super) fn weapon(f: &Facts) -> bool {
    f.setup.target.group.0 == *b"weap"
}

/// The sheet width, its default and its drag limits, when two views fit.
fn sheet_width(room: f32, saved: Option<f32>, weapon: bool) -> Option<(f32, f32, [f32; 2])> {
    let room = room - size::PANE_GAP;
    let ends = [LEAST_VIEW, room - LEAST_VIEW];
    if ends[0] > ends[1] {
        return None;
    }
    let usual = if weapon { size::WEAPON_SHEET } else { (room * 0.5).round() };
    let usual = usual.clamp(ends[0], ends[1]);
    let width = saved.unwrap_or(usual).clamp(ends[0], ends[1]).round();
    Some((width, usual, ends))
}

impl Model {
    pub(in crate::ui::screens::model) fn wrap(&mut self, cx: &mut Cx<'_, '_>, f: &Facts) {
        let ui = cx.ui;
        let room = cx.room;
        let weapon = weapon(f);
        self.lay.weapon = weapon;
        // A pick lands on release, but the double click belongs to the press.
        if ui.is_mouse_clicked(dear_imgui_rs::MouseButton::Left) {
            self.lay.twice = ui.is_mouse_double_clicked(dear_imgui_rs::MouseButton::Left);
        }
        self.lay.hands = f.setup.target.other.map(|_| f.setup.target.hands);
        self.lay.footer = !weapon && room[1] >= LEAST_VIEW + PIECES_HEIGHT + size::PANE_GAP;

        let mut page = Dock::new(ui, Area::here(ui, room));
        page.gap(size::PANE_GAP);
        let pieces = self.lay.footer.then(|| page.cut(Edge::Bottom, Len::Is(PIECES_HEIGHT)));
        page.fill(|views| self.wrap_views(cx, f, views, weapon));
        cx.room = room;
        if let Some(pieces) = pieces {
            pieces.draw(ui, |area| self.lay.pieces_pane(cx, area));
        }
    }

    fn wrap_views(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, area: Area, weapon: bool) {
        let ui = cx.ui;
        let Some((mut flat, usual, ends)) = sheet_width(area.width(), self.lay.wide, weapon) else {
            self.wrap_stack(cx, f, area, false);
            return;
        };
        let columns = area.columns(&[Len::REST, Len::Is(size::PANE_GAP), Len::Is(flat)], 0.0);
        let [models, divider, sheet] = [columns[0], columns[1], columns[2]];
        models.draw(ui, |models| {
            if weapon && models.height() >= 2.0 * LEAST_VIEW + size::PANE_GAP {
                self.wrap_stack(cx, f, models, true);
            } else {
                self.wrap_model(cx, f, models);
            }
        });
        divider.draw(ui, |divider| {
            let splitter = Splitter { id: "model-lay-wide", upright: true, length: divider.height(), after: true, usual: &[usual], ends };
            if splitter.show(ui, &mut flat) {
                self.lay.wide = Some(flat);
            }
        });
        sheet.draw(ui, |sheet| self.wrap_sheet(cx, sheet));
    }

    /// The weapon's normal view above its comparison, or model above sheet
    /// when the window runs out of width.
    fn wrap_stack(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, area: Area, comparison: bool) {
        let ui = cx.ui;
        let room = (area.height() - size::PANE_GAP).max(0.0);
        let least = LEAST_VIEW.min(room * 0.5);
        let ends = [least, room - least];
        let usual = (room * 0.5).round().clamp(ends[0], ends[1]);
        let mut tall = self.lay.tall.unwrap_or(usual).clamp(ends[0], ends[1]);
        let rows = area.rows(&[Len::Is(tall), Len::Is(size::PANE_GAP), Len::REST], 0.0);
        let [model, divider, lower] = [rows[0], rows[1], rows[2]];
        model.draw(ui, |model| self.wrap_model(cx, f, model));
        divider.draw(ui, |divider| {
            let splitter = Splitter { id: "model-lay-tall", upright: false, length: divider.width(), after: false, usual: &[usual], ends };
            if splitter.show(ui, &mut tall) {
                self.lay.tall = Some(tall);
            }
        });
        lower.draw(ui, |lower| {
            if comparison {
                cx.room = lower.size();
                self.view.comparison(cx, f, &mut self.desk, &mut self.lay, false);
            } else {
                self.wrap_sheet(cx, lower);
            }
        });
    }

    fn wrap_model(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, area: Area) {
        cx.room = area.size();
        self.view.draw(cx, f, &mut self.desk, &mut self.lay, &mut self.shape, &mut self.bumps, Bench::Wrap);
        if let Some(piece) = self.view.piece() {
            self.lay.follow(cx, f, &self.desk, &piece);
        }
    }

    fn wrap_sheet(&mut self, cx: &mut Cx<'_, '_>, area: Area) {
        cx.room = area.size();
        if self.lay.shows.is_some() {
            return self.lay.flat(cx, area);
        }
        let (words, hint) = match self.view.piece() {
            Some(_) => ("Nothing it shows has a material", "Pick a version of a part that draws something"),
            None => (picture::NOT_YET, "Its picture shows here with it"),
        };
        feedback::empty(cx.ui, "model-lay-none", Icon::Picture, words, hint, None, area.size());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn models_split_evenly_and_weapons_start_with_a_wider_sheet() {
        let gap = size::PANE_GAP;
        let width = |room, saved, weapon| sheet_width(room, saved, weapon).map(|split| split.0);
        assert_eq!(width(1200.0 + gap, None, false), Some(600.0));
        assert_eq!(width(1000.0 + gap, None, true), Some(628.0));
        assert_eq!(width(600.0 + gap, None, true), Some(440.0));
        assert_eq!(width(1200.0 + gap, Some(2000.0), false), Some(1040.0));
        assert_eq!(width(300.0, None, false), None);
    }
}
