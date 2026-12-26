//! The piece Place has in hand (docs/apps/studio/design/world.md, "Place"):
//! how it goes down as a scatter over an area, and along a path. One at a
//! press is `viewport::placing`.

use ::tags::repo::TagKey;
use scenario_edit::Role;
use scenario_edit::edit::Command;

use super::App;
use super::interact::asset_tag;
use super::place_bring::Thing;
use super::place_tools::{AreaKind, Item};
use super::world_tool::{WorldTool, piece_block};
use crate::viewport::scatter::{self, Scatter};

/// The piece in hand as the tools lay it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum InHand {
    /// The open level holds it.
    Here(Item),
    /// Another map does: what is laid waits until the level holds it.
    Away(TagKey),
}

impl App {
    /// What a scatter or a path would lay, or why neither can.
    pub(crate) fn piece_in_hand(&self) -> Result<InHand, String> {
        let id = self.world.piece.as_deref().ok_or("Pick a piece in the Library first")?;
        if piece_block(id).is_some() {
            return Err("A new entry goes down one at a time: pick a piece in the Library".into());
        }
        if let Ok(tag) = asset_tag(&self.tags, id) {
            let item = self.brush_item(tag.id)?;
            return self.scatter_item_refusal(&item).map_or(Ok(InHand::Here(item)), Err);
        }
        let (key, _) = self.foreign_tag(id).ok_or("No level at hand holds this piece")?;
        match self.placing_block(key.group) {
            Some(_) => Ok(InHand::Away(key)),
            None => Err("No level places this".into()),
        }
    }

    /// Whether the piece in hand is of a kind that can be larger or smaller.
    pub(crate) fn piece_scales(&self) -> bool {
        let block = match self.piece_in_hand() {
            Ok(InHand::Here(item)) => Some(item.block),
            Ok(InHand::Away(key)) => self.placing_block(key.group),
            Err(_) => None,
        };
        block.is_some_and(|b| scenario_edit::layout::block(b).role(Role::Scale).is_some())
    }

    /// Place scatters: a drag draws the area. Paint's brush is not that.
    pub(crate) fn place_scatters(&self) -> bool {
        let tool = &self.place_tools.scatter;
        tool.armed && tool.kind != AreaKind::Brush
    }

    /// Scatter from here on, over an area still to be drawn, or stop.
    pub(crate) fn place_scatter(&mut self, on: bool) {
        if on == self.place_scatters() {
            return;
        }
        let tool = &mut self.place_tools.scatter;
        (tool.armed, tool.region, tool.drawing) = (on, None, None);
        if on && !matches!(tool.kind, AreaKind::Box | AreaKind::Circle) {
            tool.kind = AreaKind::Box;
        }
    }

    /// Where the points of the scatter are now.
    pub(crate) fn place_points(&mut self) -> Option<Scatter> {
        self.desk_mut().scatter_preview().cloned()
    }

    /// The next points: another seed.
    pub(crate) fn place_reroll(&mut self) {
        let seed = &mut self.place_tools.scatter.spec.seed;
        *seed = scatter::reroll(*seed) & 0x7fff_ffff_ffff_ffff;
    }

    /// Put one of the piece in hand at every point, as one step of Undo.
    /// The next area is drawn from nothing, with other points.
    pub(crate) fn place_scattered(&mut self) -> Result<(), String> {
        let made = self.place_points().ok_or("Drag over the ground first")?;
        if made.points.is_empty() {
            return Err("There is no ground in the area".into());
        }
        match self.piece_in_hand()? {
            InHand::Here(item) => {
                self.scatter_commit(&item, &made.points)?;
            }
            InHand::Away(key) => {
                let previews = self.takes_preview(std::slice::from_ref(&key))?;
                let one = Scatter { pieces: vec![0; made.points.len()], ..made };
                let stroke = self.stroke_wait(&[Thing::Foreign(key)], &one, &previews)?;
                self.info(format!("{} wait here until the level is opened again with {}", stroke.points.len(), stroke.package));
            }
        }
        self.place_tools.scatter.region = None;
        self.place_reroll();
        Ok(())
    }

    /// Take the Path tool with the piece in hand as what it lays. With no
    /// piece the path keeps the ones it has.
    pub(crate) fn place_along(&mut self) -> Result<(), String> {
        if self.world.piece.as_deref().is_none_or(|id| piece_block(id).is_some()) {
            return self.take_world_tool(WorldTool::Path);
        }
        let InHand::Here(item) = self.piece_in_hand()? else {
            return Err(AWAY.into());
        };
        let mut palette = item.palette;
        if let Some(slot) = item.tag.and_then(|id| self.palette_slot(id)) {
            if let Some(why) = self.session.palette_growth_refusal(&slot) {
                return Err(why.into());
            }
            let ops = slot.op().into_iter().collect();
            self.session.apply(Command { label: "bring a piece to the level".into(), ops, merge: None }).map_err(|e| e.to_string())?;
            palette = usize::try_from(slot.index).ok();
        }
        let palette = palette.ok_or("It is painted over the ground: use Paint")?;
        let mut desk = self.desk_mut();
        desk.path_select(None)?;
        desk.path_pick_piece(0, item.block, palette)?;
        self.take_world_tool(WorldTool::Path)
    }

    /// Why the piece in hand cannot go along a path, if it cannot.
    pub(crate) fn place_along_off(&self) -> Option<String> {
        let id = self.world.piece.as_deref().filter(|id| piece_block(id).is_none())?;
        if asset_tag(&self.tags, id).is_ok() {
            return self.piece_in_hand().err();
        }
        Some(AWAY.into())
    }
}

const AWAY: &str = "The level does not hold this piece yet: place one, then open the level again";

#[cfg(test)]
mod tests {
    use scenario_edit::BlockKind;
    use scenario_edit::geometry::Tri;

    use super::*;
    use crate::app::Action;
    use crate::app::shell_tests::{Temp, level_app};
    use crate::viewport::scatter::Region;

    /// The invented level over a floor, with a weapon of its own in hand.
    fn level(t: &Temp) -> App {
        let mut app = level_app(&t.0);
        app.dispatch(Action::SetAllowGrowth(true));
        let (at, n) = (|x: f32, y: f32| [x, y, 0.0], [0.0, 0.0, 1.0]);
        app.session.set_world_for_tests(vec![Tri { p: [at(-1e2, -1e2), at(1e2, -1e2), at(1e2, 1e2)], n }, Tri { p: [at(-1e2, -1e2), at(1e2, 1e2), at(-1e2, 1e2)], n }]);
        let tag = app.session.scenario().unwrap().block(BlockKind::Weapons).palette[0].id;
        app.world.piece = app.tags.tags().iter().find(|t| t.id == tag).map(|t| format!("tag:weap:{}", t.name));
        assert!(app.world.piece.is_some());
        app
    }

    fn weapons(app: &App) -> usize {
        app.session.scenario().unwrap().block(BlockKind::Weapons).len()
    }

    #[test]
    fn a_scatter_lays_the_piece_in_hand_as_one_step_and_starts_over() {
        let t = Temp::new("place-scattered");
        let mut app = level(&t);
        assert!(app.place_scattered().is_err(), "nothing is drawn");
        app.place_scatter(true);
        assert!(app.place_scatters());
        let tool = &mut app.place_tools.scatter;
        tool.region = Some(Region::Box { min: [-20.0, -20.0, -2.0], max: [20.0, 20.0, 6.0] });
        (tool.count, tool.spec.spacing) = (5, 1.0);
        let (before, seed) = (weapons(&app), app.place_tools.scatter.spec.seed);
        assert_eq!(app.place_points().unwrap().points.len(), 5);
        app.place_scattered().unwrap();
        assert_eq!(weapons(&app), before + 5);
        assert!(app.place_tools.scatter.region.is_none(), "a second press does not lay them twice");
        assert_ne!(app.place_tools.scatter.spec.seed, seed);
        app.dispatch(Action::Undo);
        assert_eq!(weapons(&app), before);
    }

    #[test]
    fn paints_brush_is_not_places_scatter() {
        let t = Temp::new("place-scatter-brush");
        let mut app = level(&t);
        let tool = &mut app.place_tools.scatter;
        (tool.armed, tool.kind) = (true, AreaKind::Brush);
        assert!(!app.place_scatters());
        app.place_scatter(false);
        assert!(app.place_tools.scatter.brushing(), "and is left in its hand");
    }

    #[test]
    fn a_piece_goes_along_a_path_and_a_new_entry_does_not() {
        let t = Temp::new("place-along");
        let mut app = level(&t);
        assert_eq!(app.place_along_off(), None);
        let Ok(InHand::Here(item)) = app.piece_in_hand() else { panic!("the level holds it") };
        app.place_along().unwrap();
        assert_eq!(app.world_tool(), WorldTool::Path);
        let first = app.path_tool.doc.pieces[0];
        assert_eq!((first.block, Some(first.palette)), (item.block, item.palette));
        app.world.piece = Some(super::super::world_tool::block_piece(BlockKind::Scenery));
        assert!(app.piece_in_hand().is_err());
        app.world.piece = Some("tag:weap:objects\\nowhere".into());
        assert!(app.piece_in_hand().is_err() && app.place_along_off().is_some());
    }
}
