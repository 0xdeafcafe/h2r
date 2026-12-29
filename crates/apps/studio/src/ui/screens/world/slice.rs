//! Slice (docs/apps/studio/whole-levels.md, "The Slice tool"): a flat cut
//! through what is selected. The cut and its handles are
//! `viewport::slice_tool`'s; this is the pane beside it.
//!
//! ```text
//!   Turn, Tilt, Moved by ──> the cut ──> Slice ──> two things, Move in hand
//!                                   └──> Leave it ──> as it was, Select
//! ```

use super::hand::Hand;
use super::metres::METRES;
use super::{land, parts, takes};
use crate::app::App;
use crate::app::world_tool::WorldTool;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::Number;
use crate::ui::kit::form::{self, Property};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::Area;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::kit::words::thousands;
use crate::ui::shell::{Cell, Cx, Pane, Place, Status};
use crate::viewport::slice_tool::{Ask, SIDES};

const SIDE: [&str; 2] = ["The part before the cut", "The part behind the cut, which is a thing of its own once it is sliced"];

pub(super) struct Slice {
    open: [bool; 3],
    /// Which way the cut faces, while there is one.
    turn: Option<f32>,
}

impl Default for Slice {
    fn default() -> Self {
        Self { open: [true; 3], turn: None }
    }
}

/// "1 thing", "3 things".
fn things(n: usize) -> String {
    if n == 1 { "1 thing".to_owned() } else { format!("{n} things") }
}

/// What is sliced, by name.
fn called(app: &App, ids: &[u32]) -> String {
    match ids {
        [one] => app.structure_name(*one).unwrap_or_default(),
        many => things(many.len()),
    }
}

/// A side of the cut, in a line.
fn wide(units: f32) -> String {
    format!("{:.0} m wide", units * METRES)
}

impl Slice {
    fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let ids = cx.studio.viewport.tools.slice.ids().to_vec();
        let name = if ids.is_empty() { String::new() } else { called(cx.app, &ids) };
        form::band(ui, "slice", "Slice", &name, &mut self.open[0]);
        if self.open[0] {
            if ids.is_empty() {
                land::say(ui, Level::Info, "Select what to slice: click it in the picture, or in Level");
            }
            form::names_whole(ui, ["Everything selected"], || self.numbers(cx, ids.is_empty()));
            acts(cx, &ids);
        }
        if ids.is_empty() {
            return;
        }
        form::band(ui, "slice-sides", "The two sides", "", &mut self.open[1]);
        if self.open[1] {
            sides(cx);
        }
        takes::draw(cx, "slice-limits", &mut self.open[2]);
    }

    fn numbers(&mut self, cx: &mut Cx<'_, '_>, none: bool) {
        let ui = cx.ui;
        let off = none.then_some("Nothing is selected to slice");
        let slice = &mut cx.studio.viewport.tools.slice;
        let mut blade = slice.blade;
        let tip = Tip::new("Turn", "Which way the cut faces, round from X towards Y").note("Degrees");
        land::property(ui, "slice-turn", tip, None, |w| {
            let field = Number::new("slice-turn", tip, w).ends([0.0, 360.0]).step(0.5, 1).unit("\u{b0}").off(off);
            if field.show_meter(ui, &mut blade.turn, Some([0.0, 360.0])) {
                blade = blade.turned(blade.turn);
            }
        });
        let tip = Tip::new("Tilt", "How far the cut leans back from standing straight").note("Degrees");
        land::property(ui, "slice-tilt", tip, None, |w| {
            let field = Number::new("slice-tilt", tip, w).ends([-90.0, 90.0]).step(0.5, 1).unit("\u{b0}").off(off);
            if field.show_meter(ui, &mut blade.tilt, Some([-90.0, 90.0])) {
                blade = blade.tilted(blade.tilt);
            }
        });
        let tip = Tip::new("Moved by", "How far the cut is from the middle").note("World units");
        land::property(ui, "slice-moved", tip, None, |w| {
            Number::new("slice-moved", tip, w).step(0.05, 2).unit("units").off(off).show(ui, &mut blade.moved);
        });
        let tip = Tip::new("Upright", "Keeps the cut standing straight. A drag on the top handle turns this off");
        let mut upright = blade.upright;
        if (Property { id: "slice-upright", tip, ..Property::default() }).tick(ui, &mut upright) {
            blade = blade.upright(upright);
        }
        let tip = Tip::new("Everything selected", "Cuts all of it at once, not only the last one picked");
        (Property { id: "slice-everything", tip, off, ..Property::default() }).tick_says(ui, &mut blade.everything, &things(slice.picked()));
        slice.blade = blade;
    }
}

/// Why there is nothing to cut now, if there is not.
fn slice_off(cx: &Cx<'_, '_>, ids: &[u32]) -> Option<String> {
    cx.app.slice_off(ids).or_else(|| {
        let is_cut = cx.studio.viewport.tools.slice.halves().is_some_and(|h| h.is_cut());
        (!is_cut).then(|| "The cut does not go through it: move it, or turn it".to_owned())
    })
}

fn acts(cx: &mut Cx<'_, '_>, ids: &[u32]) {
    let ui = cx.ui;
    let why = slice_off(cx, ids);
    let slice = &mut cx.studio.viewport.tools.slice;
    land::action_row(ui, |w, buttons| {
        let each = land::half(w);
        let go = Button::new("slice-go", "Slice", "Cuts it into two things that stand where it stood").tone(Tone::Primary).key(Bound::Own("Return"));
        if buttons.show(go.off(why.as_deref()).width(each)) {
            slice.asks(Ask::Slice);
        }
        if buttons.show(Button::new("slice-leave", "Leave it", "Leaves it whole and takes Select").key(Bound::Own("Esc")).width(each)) {
            slice.asks(Ask::Leave);
        }
    });
}

fn sides(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let Some(halves) = cx.studio.viewport.tools.slice.halves() else { return };
    for (n, (side, [r, g, b, _])) in halves.sides.iter().zip(SIDES).enumerate() {
        let words = format!("{} solid faces", thousands(side.solids));
        Row::new(["slice-front", "slice-behind"][n], &words).list().swatch([r, g, b]).note(&wide(side.wide)).does(SIDE[n]).says(ui);
    }
}

/// Cuts it, and takes Move with the front part selected.
fn slice(cx: &mut Cx<'_, '_>) {
    let slice = &cx.studio.viewport.tools.slice;
    let (ids, plane) = (slice.ids().to_vec(), slice.plane());
    let Some(plane) = plane else { return };
    let name = called(cx.app, &ids);
    let done = cx.app.slice_structures(&ids, &plane, false).and_then(|sliced| {
        cx.app.take_world_tool(WorldTool::Move)?;
        Ok(sliced)
    });
    match done {
        Err(why) => cx.app.info(why),
        Ok(sliced) if sliced.parts.len() == 1 && ids.len() == 1 => {
            cx.app.info(format!("{name} is two things now. Delete takes this one out, \u{2318}Z makes it whole again."));
        }
        Ok(sliced) => {
            let missed = if sliced.missed.is_empty() { String::new() } else { format!(" The cut does not meet {}.", things(sliced.missed.len())) };
            cx.app.info(format!("Sliced {}. \u{2318}Z makes them whole again.{missed}", things(sliced.parts.len())));
        }
    }
}

impl Hand for Slice {
    fn tool(&self) -> WorldTool {
        WorldTool::Slice
    }

    fn icon(&self) -> Icon {
        Icon::Slice
    }

    fn name(&self) -> &'static str {
        "Slice"
    }

    fn does(&self) -> &'static str {
        "Cuts what is selected in two with a flat plane"
    }

    fn options(&mut self, cx: &mut Cx<'_, '_>) {
        parts::snap(cx);
    }

    fn panes(&self, _app: &App) -> Vec<Pane> {
        vec![Pane::new("slice", "Slice", Icon::Slice, Place::Right).size(size::RIGHT.0)]
    }

    fn pane(&mut self, _id: &str, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        Area::here(ui, room).scroll(ui, "##slice-pane", |body| body.put(|_| self.draw(cx)));
    }

    fn facts(&self, app: &App) -> Option<(String, String)> {
        parts::selected(app)
    }

    fn status(&self, app: &App) -> Status {
        let Some(turn) = self.turn.filter(|_| app.session.selected_stood().is_some()) else {
            return Status { hint: "Click what to slice. Esc puts the tool away.".to_owned(), cells: Vec::new() };
        };
        let cell = |id, words: String, does, acts| Cell { id, words, does, acts };
        Status {
            hint: "Drag the cut to move it, an end to turn it, the top to tilt it. Return slices. Escape leaves it whole.".to_owned(),
            cells: vec![
                cell("slice-x", "X".to_owned(), "Stands the cut across X, through the middle. The key is X", true),
                cell("slice-y", "Y".to_owned(), "Stands the cut across Y, through the middle. The key is Y", true),
                cell("slice-turned", format!("Turn {turn:.0}\u{b0}"), "Which way the cut faces", false),
            ],
        }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        let slice = &mut cx.studio.viewport.tools.slice;
        match id {
            "slice-x" => slice.stand_across(0),
            "slice-y" => slice.stand_across(1),
            _ => {}
        }
    }

    fn taken(&mut self, cx: &mut Cx<'_, '_>) {
        cx.studio.viewport.disarm();
    }

    fn put_away(&mut self, cx: &mut Cx<'_, '_>) {
        cx.studio.viewport.tools.slice.put_away();
    }

    fn frame(&mut self, cx: &mut Cx<'_, '_>) {
        let slice = &mut cx.studio.viewport.tools.slice;
        slice.on = true;
        // The pane is right though no picture of the level is drawn.
        slice.follow(&cx.app.standing, &cx.app.session);
    }

    fn drawn(&mut self, cx: &mut Cx<'_, '_>) {
        let tool = &mut cx.studio.viewport.tools.slice;
        self.turn = tool.plane().map(|_| tool.blade.turn);
        match tool.asked() {
            Some(Ask::Slice) => slice(cx),
            Some(Ask::Leave) => {
                if let Err(why) = cx.app.take_world_tool(WorldTool::Select) {
                    cx.app.info(why);
                }
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_side_says_how_wide_it_is_in_metres() {
        assert_eq!(wide(13.1), "40 m wide");
        assert_eq!((things(1), things(3)), ("1 thing".to_owned(), "3 things".to_owned()));
    }
}
