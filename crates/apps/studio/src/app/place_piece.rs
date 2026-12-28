//! The piece Place has in hand (docs/apps/studio/design/world.md, "Place"):
//! how it goes down as a scatter over an area, and along a path. One at a
//! press is `viewport::placing`.

use scenario_edit::edit::Command;
use scenario_edit::{BlockKind, Role};

use super::App;
use super::place_tools::{AreaKind, Item};
use super::world_tool::{PickFrom, WorldTool, piece_block};
use crate::viewport::scatter::{self, Scatter};

/// How many pieces **More like this** shows, and **Pick from** takes.
pub(crate) const ALIKE: usize = 4;

/// The piece in hand as the tools lay it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum InHand {
    /// The open level holds it.
    Here(Item),
    /// Another map does: it comes in when the first is laid.
    Away(BlockKind),
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// What a scatter or a path would lay, or why neither can.
    pub(crate) fn piece_in_hand(&self) -> Result<InHand, String> {
        self.piece_laid(self.world.piece.as_deref().ok_or("Pick a piece in the Library first")?)
    }

    /// [`Self::piece_in_hand`] of any piece.
    fn piece_laid(&self, id: &str) -> Result<InHand, String> {
        if piece_block(id).is_some() {
            return Err("A new entry goes down one at a time: pick a piece in the Library".into());
        }
        if let Ok(tag) = self.placing_tag(id) {
            let item = self.brush_item(tag)?;
            return self.scatter_item_refusal(&item).map_or(Ok(InHand::Here(item)), Err);
        }
        let (key, _) = self.foreign_tag(id).ok_or("No level at hand holds this piece")?;
        let block = self.placing_block(key.group).ok_or("No level places this")?;
        self.bring_refusal().or_else(|| self.session.add_refusal(block).map(str::to_owned)).map_or(Ok(InHand::Away(block)), Err)
    }

    /// The piece a person picked: the one in hand, or the one it was given
    /// after.
    pub(crate) fn asset_picked(&self) -> Option<&str> {
        let hand = self.world.piece.as_deref()?;
        let given = self.world.given.as_ref().filter(|(_, given)| given == hand);
        Some(given.map_or(hand, |(picked, _)| picked))
    }

    /// What the next piece can be: the one picked, and with
    /// [`PickFrom::Alike`] those like it this level takes.
    pub(crate) fn pick_pool(&self, from: PickFrom) -> Vec<String> {
        let Some(picked) = self.asset_picked() else { return Vec::new() };
        let mut pool = vec![picked.to_owned()];
        if from == PickFrom::Alike
            && let Some(catalogue) = self.palettes.held()
        {
            let alike = catalogue.similar(picked, ALIKE).unwrap_or_default();
            pool.extend(alike.iter().map(|s| s.entry.id()).filter(|id| self.piece_laid(id).is_ok()));
        }
        pool
    }

    /// Why the piece in hand is the only one there is to pick from.
    pub(crate) fn pick_alike_off(&self) -> Option<&'static str> {
        let picked = self.asset_picked()?;
        if piece_block(picked).is_some() {
            return Some("A new entry has none like it");
        }
        if self.palettes.held().is_none() {
            return Some("The Library is still being read");
        }
        (self.pick_pool(PickFrom::Alike).len() < 2).then_some("The Library has none like this one that the level takes")
    }

    /// Pick the pieces after this one from `from`. The one that was picked
    /// comes back to hand when it is the only one.
    pub(crate) fn pick_from(&mut self, from: PickFrom) {
        if from == PickFrom::One {
            self.world.piece = self.asset_picked().map(str::to_owned);
            self.world.given = None;
        }
        self.world.pick_from = from;
    }

    /// One went down: take the next in hand.
    pub(crate) fn piece_went_down(&mut self) {
        if self.world.pick_from == PickFrom::One {
            return;
        }
        let mut pool = self.pick_pool(PickFrom::Alike);
        if pool.len() < 2 {
            return;
        }
        let picked = pool[0].clone();
        let next = pool.swap_remove(self.tool_options.one_of(pool.len()));
        self.world.given = Some((picked, next.clone()));
        self.world.piece = Some(next);
    }

    /// Whether the piece in hand is of a kind that can be larger or smaller.
    pub(crate) fn piece_scales(&self) -> bool {
        let block = match self.piece_in_hand() {
            Ok(InHand::Here(item)) => item.block,
            Ok(InHand::Away(block)) => block,
            Err(_) => return false,
        };
        scenario_edit::layout::block(block).role(Role::Scale).is_some()
    }

    /// The item that lays the piece in hand, brought in from the map that
    /// has it if the level does not.
    fn piece_item(&mut self) -> Result<Item, String> {
        if let InHand::Here(item) = self.piece_in_hand()? {
            return Ok(item);
        }
        let id = self.world.piece.clone().unwrap_or_default();
        let tag = self.bring_named(&id)?;
        self.brush_item(tag)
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
        let item = self.piece_item()?;
        self.scatter_commit(&item, &made.points)?;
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
        let item = self.piece_item()?;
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
        self.world.piece.as_deref().filter(|id| piece_block(id).is_none())?;
        self.piece_in_hand().err()
    }
}

#[cfg(test)]
mod tests {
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
        app.sync_tags();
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
    fn a_piece_with_none_like_it_is_the_only_one_to_pick_from() {
        let t = Temp::new("place-pick-one");
        let mut app = level(&t);
        let picked = app.world.piece.clone().unwrap();
        assert_eq!(app.pick_pool(PickFrom::One), [picked.clone()]);
        assert_eq!(app.pick_alike_off(), Some("The Library is still being read"));
        app.pick_from(PickFrom::Alike);
        app.piece_went_down();
        assert_eq!((app.world.piece.as_ref(), app.world.given.as_ref()), (Some(&picked), None), "the same goes down again");
        app.world.piece = Some(super::super::world_tool::block_piece(BlockKind::Scenery));
        assert_eq!(app.pick_alike_off(), Some("A new entry has none like it"));
    }

    #[test]
    fn the_piece_that_was_picked_is_kept_while_others_are_given() {
        let t = Temp::new("place-pick-given");
        let mut app = level(&t);
        let picked = app.world.piece.clone().unwrap();
        app.world.pick_from = PickFrom::Alike;
        app.world.given = Some((picked.clone(), "tag:weap:like".into()));
        app.world.piece = Some("tag:weap:like".into());
        assert_eq!(app.asset_picked(), Some(picked.as_str()), "what is like it is still asked of the one picked");
        app.world.piece = Some("tag:weap:another".into());
        assert_eq!(app.asset_picked(), Some("tag:weap:another"), "another that is picked takes its place");
        app.world.piece = Some("tag:weap:like".into());
        app.pick_from(PickFrom::One);
        assert_eq!((app.world.piece, app.world.given), (Some(picked), None), "This piece only is the one picked");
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
