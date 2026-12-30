//! The tool in hand over the level (docs/apps/studio/design/world.md,
//! "Tools"). It decides the options bar, the pane at the right and what a
//! press on the picture does; `ui::screens::world` draws all three.
//!
//! Water, Path and Geometry have a switch of their own that the socket and
//! the old panels flip too, so [`App::world_tool`] reads those first: there
//! is one answer to which tool is in hand, whoever took it.

use scenario_edit::BlockKind;
#[cfg(feature = "native")]
use scenario_edit::native_view::Lighting;

use super::bsp_areas::AreaMode;
use super::bsp_edit::BspAction;
use super::bsp_whole::WholeAction;
use super::shortcuts::{self, Command};
use super::terrain::Holding;
use super::{Action, App};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum WorldTool {
    #[default]
    Select,
    Move,
    Rotate,
    Scale,
    Slice,
    Join,
    Place,
    Path,
    Volume,
    Ground,
    Paint,
    Water,
    Sky,
    Fog,
    Light,
    Geometry,
    Building,
    Squad,
    Creature,
    Event,
    Sound,
    Decal,
    Camera,
    Measure,
    Inspect,
}

impl WorldTool {
    /// The strip's order.
    pub const ALL: [WorldTool; 25] = [
        WorldTool::Select,
        WorldTool::Move,
        WorldTool::Rotate,
        WorldTool::Scale,
        WorldTool::Slice,
        WorldTool::Join,
        WorldTool::Place,
        WorldTool::Path,
        WorldTool::Volume,
        WorldTool::Ground,
        WorldTool::Paint,
        WorldTool::Water,
        WorldTool::Sky,
        WorldTool::Fog,
        WorldTool::Light,
        WorldTool::Geometry,
        WorldTool::Building,
        WorldTool::Squad,
        WorldTool::Creature,
        WorldTool::Event,
        WorldTool::Sound,
        WorldTool::Decal,
        WorldTool::Camera,
        WorldTool::Measure,
        WorldTool::Inspect,
    ];

    /// What the socket and the tests call it.
    pub const fn id(self) -> &'static str {
        match self {
            WorldTool::Select => "select",
            WorldTool::Move => "move",
            WorldTool::Rotate => "rotate",
            WorldTool::Scale => "scale",
            WorldTool::Slice => "slice",
            WorldTool::Join => "join",
            WorldTool::Place => "place",
            WorldTool::Path => "path",
            WorldTool::Volume => "volume",
            WorldTool::Ground => "ground",
            WorldTool::Paint => "paint",
            WorldTool::Water => "water",
            WorldTool::Sky => "sky",
            WorldTool::Fog => "fog",
            WorldTool::Light => "light",
            WorldTool::Geometry => "geometry",
            WorldTool::Building => "building",
            WorldTool::Squad => "squad",
            WorldTool::Creature => "creature",
            WorldTool::Event => "event",
            WorldTool::Sound => "sound",
            WorldTool::Decal => "decal",
            WorldTool::Camera => "camera",
            WorldTool::Measure => "measure",
            WorldTool::Inspect => "inspect",
        }
    }

    pub fn from_id(id: &str) -> Option<WorldTool> {
        Self::ALL.into_iter().find(|t| t.id() == id)
    }

    /// Which group of the strip it stands in; a line goes between two.
    pub const fn group(self) -> u8 {
        match self {
            WorldTool::Select | WorldTool::Move | WorldTool::Rotate | WorldTool::Scale | WorldTool::Slice | WorldTool::Join => 0,
            WorldTool::Place | WorldTool::Path | WorldTool::Volume => 1,
            WorldTool::Ground | WorldTool::Paint | WorldTool::Water | WorldTool::Sky | WorldTool::Fog | WorldTool::Light => 2,
            WorldTool::Geometry | WorldTool::Building => 3,
            WorldTool::Squad
            | WorldTool::Creature
            | WorldTool::Event
            | WorldTool::Sound
            | WorldTool::Decal
            | WorldTool::Camera
            | WorldTool::Measure | WorldTool::Inspect => 4,
        }
    }

    /// Whether the pointer works on the selection with it.
    pub const fn arranges(self) -> bool {
        matches!(self, WorldTool::Select | WorldTool::Move | WorldTool::Rotate | WorldTool::Scale)
    }

    /// The keys that take it, as the table has them.
    pub fn chord(self) -> Option<shortcuts::Chord> {
        shortcuts::shell_row(Command::Take(self)).map(|s| s.chord)
    }

    /// The same as the menus write them: `G`, `Shift+R`.
    pub fn key(self) -> Option<String> {
        self.chord().map(|c| c.label())
    }
}

/// A tool's key held this long only lends the tool: letting go gives the
/// last one back.
const LENT: f64 = 0.35;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Pressed {
    tool: WorldTool,
    before: WorldTool,
    since: f64,
}

/// A menu to open the next time the World options bar is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WorldViewMenu {
    Perspective,
    Show,
}

/// Presentation of the building in hand. The document and its history
/// do not change when choosing another storey.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum BuildingView {
    #[default]
    Outside,
    Inside,
    Cutaway,
}

impl BuildingView {
    pub(crate) const ALL: [Self; 3] = [Self::Outside, Self::Inside, Self::Cutaway];

    pub(crate) fn label(self) -> &'static str {
        match self { Self::Outside => "Outside", Self::Inside => "Inside", Self::Cutaway => "Cutaway" }
    }
}

/// The World's own state, `App::world`.
#[derive(Clone, Debug, Default)]
pub struct WorldState {
    /// Multiplayer spawns have no script-name field. Keep their display names
    /// with the open world, keyed by identity so undo and reordering are safe.
    pub(crate) spawn_names: std::collections::BTreeMap<(u64, scenario_edit::scenario::PlacementId), String>,
    hand: WorldTool,
    pressed: Option<Pressed>,
    pub(crate) view_menu: Option<WorldViewMenu>,
    pub(crate) building_view: BuildingView,
    pub(crate) building_floor: usize,
    /// Place was taken: the Library brings its pieces in front, and clears
    /// this.
    pub pieces_asked: bool,
    /// Browse the structure pack before selecting a specific cut.
    pub(crate) browse_structures: bool,
    /// What Place puts down at a press: `tag:<class>:<path>`, as the
    /// palettes name an entry, or `kind:<block>` for a new entry of a block
    /// that has no tag. None before one is picked.
    pub piece: Option<String>,
    /// What Place picks the next piece from, after each it puts down.
    pub pick_from: PickFrom,
    /// The piece that was picked, and the one Place gave after it. Another
    /// one in hand since was picked by a person, and is the piece itself.
    pub(crate) given: Option<(String, String)>,
    /// Last Library tag put down and number of successful presses on this level.
    pub(crate) last_piece: Option<(u64, String, usize)>,
    /// The structure is what is worked on: a press on the ground or a wall
    /// picks that part of it. Else it picks nothing.
    pub structure: bool,
    /// The picture is seen through the camera the Camera tool has picked
    /// (`super::world_cameras`).
    pub through: bool,
    /// The socket picked a face, to show on the next picture of this volume.
    pub picked_face: Option<(u64, usize, usize)>,
}

impl WorldState {
    /// Another level is about to be shown: the camera, the structure and the
    /// face that were picked are this one's.
    #[cfg(feature = "native")]
    pub(super) fn level_left(&mut self) {
        (self.through, self.structure, self.picked_face) = (false, false, None);
    }
}

/// What the next piece in Place's hand is picked from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PickFrom {
    /// The one that was picked, each time.
    #[default]
    One,
    /// That one and those its **More like this** shows, by chance.
    Alike,
}

impl PickFrom {
    pub const ALL: [PickFrom; 2] = [PickFrom::One, PickFrom::Alike];

    pub const fn id(self) -> &'static str {
        match self {
            PickFrom::One => "one",
            PickFrom::Alike => "alike",
        }
    }
}

/// The piece that is a new entry of `kind`, with no tag of its own.
pub fn block_piece(kind: BlockKind) -> String {
    format!("kind:{}", kind.name())
}

/// The block a [`block_piece`] names. None for a tag.
pub fn piece_block(piece: &str) -> Option<BlockKind> {
    piece.strip_prefix("kind:").and_then(BlockKind::from_name)
}

#[cfg(feature = "native")]
#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The tool in hand.
    pub fn world_tool(&self) -> WorldTool {
        if self.path_tool.on {
            return WorldTool::Path;
        }
        if self.water.on {
            return WorldTool::Water;
        }
        if self.areas.mode == AreaMode::Geometry {
            return WorldTool::Geometry;
        }
        match self.world.hand {
            WorldTool::Path | WorldTool::Water | WorldTool::Geometry => WorldTool::Select,
            tool => tool,
        }
    }

    /// Why `tool` cannot be taken here, in the user's words.
    pub fn world_tool_off(&self, tool: WorldTool) -> Option<String> {
        if let Some(why) = self.forge_tool_refusal(tool) {
            return Some(why.into());
        }
        if tool.arranges() {
            return None;
        }
        if !self.session.is_open() {
            return Some("Open a level first".into());
        }
        match tool {
            WorldTool::Path => self.desk().path_off().map(str::to_owned),
            WorldTool::Water => self.water_off(),
            _ => None,
        }
    }

    /// Put the tool in hand away and take `tool`. With an error nothing
    /// changed but what the last tool had under way.
    pub fn take_world_tool(&mut self, tool: WorldTool) -> Result<(), String> {
        let before = self.world_tool();
        if before == tool {
            return Ok(());
        }
        if let Some(why) = self.world_tool_off(tool) {
            return Err(why);
        }
        match before {
            WorldTool::Path => self.desk_mut().path_set_tool(false)?,
            WorldTool::Water => self.desk_mut().water_set_tool(false)?,
            WorldTool::Ground | WorldTool::Paint => self.terrain_let_go()?,
            WorldTool::Geometry => self.leave_geometry(),
            WorldTool::Fog => {
                self.fog.drag = None;
                self.fog.placing.take(super::mist_places::Way::Air);
                self.fog_let_go();
            }
            _ => {}
        }
        match tool {
            WorldTool::Path => self.desk_mut().path_set_tool(true)?,
            WorldTool::Water => self.desk_mut().water_set_tool(true)?,
            WorldTool::Ground => self.terrain_hold(Holding::Shape)?,
            WorldTool::Paint => self.paint_hold(None)?,
            WorldTool::Geometry => self.hold_geometry(),
            WorldTool::Place => self.world.pieces_asked = true,
            _ => {}
        }
        let creatures = tool == WorldTool::Creature;
        if creatures || self.creatures.on {
            self.creatures_in_hand(creatures);
        }
        if tool != WorldTool::Place {
            self.world.browse_structures = false;
        }
        self.pairing.inspect.on = tool == WorldTool::Inspect;
        self.world.hand = tool;
        self.world.structure &= tool.arranges();
        // The picked light has its arrows while Light is in hand.
        self.lighting_tool.moving = tool == WorldTool::Light;
        self.lighting_tool.grab = None;
        self.tab_with_tool(before, tool);
        Ok(())
    }

    /// Work on the structure, or on the things in the level again. Neither
    /// keeps what was selected of the other.
    pub fn work_on_structure(&mut self, on: bool) -> Result<(), String> {
        if on == self.world.structure {
            return Ok(());
        }
        if on {
            if !self.session.is_open() {
                return Err("Open a level first".into());
            }
            if !self.world_tool().arranges() {
                self.take_world_tool(WorldTool::Select)?;
            }
        }
        self.drop_world_pick();
        self.dispatch(Action::Select(None));
        self.world.structure = on;
        Ok(())
    }

    /// The light button, and Z: every 3D view lit, or not (`app::lit`). From
    /// a debug look of the World it goes back to the game's picture.
    pub fn other_light(&self) -> Action {
        Self::light_action(self.lighting != Lighting::Game)
    }
}

/// The browser's: the tools `viewport/no_tools.rs` leaves, and no level
/// closed (docs/apps/studio-web/viewport-desk.md, "The shell").
impl App {
    /// Why Forge mode does not take `tool`: a map variant holds nothing it
    /// makes.
    fn forge_tool_refusal(&self, tool: WorldTool) -> Option<&'static str> {
        if !self.forge_mode_on() {
            return None;
        }
        match tool {
            WorldTool::Scale => Some("A map variant has no scale"),
            WorldTool::Slice => Some("A map variant holds no structures to slice"),
            WorldTool::Join => Some("A map variant holds no structures to join"),
            WorldTool::Ground | WorldTool::Paint | WorldTool::Building | WorldTool::Place => Some(super::forge_mode::USE_PANEL),
            WorldTool::Volume => Some(super::forge_mode::VOLUMES),
            WorldTool::Creature => Some("A map variant holds no creatures"),
            WorldTool::Camera => Some("A map variant holds no cameras"),
            WorldTool::Geometry => Some(super::forge_mode::GEOMETRY),
            _ => None,
        }
    }
}

#[cfg(not(feature = "native"))]
impl App {
    pub fn world_tool(&self) -> WorldTool {
        match self.world.hand {
            _ if self.path_tool.on => WorldTool::Path,
            _ if self.water.on => WorldTool::Water,
            _ if self.areas.mode == AreaMode::Geometry => WorldTool::Geometry,
            WorldTool::Path | WorldTool::Water | WorldTool::Geometry => WorldTool::Select,
            tool => tool,
        }
    }

    pub fn world_tool_off(&self, tool: WorldTool) -> Option<String> {
        if let Some(why) = self.forge_tool_refusal(tool) {
            return Some(why.into());
        }
        match tool {
            WorldTool::Inspect => Some("Inspect needs a game paired with the desktop editor".into()),
            tool if tool.arranges() => None,
            WorldTool::Water => self.water_off(),
            WorldTool::Path => self.desk().path_off().map(str::to_owned),
            _ => (!self.session.is_open()).then(|| "Open a level first".into()),
        }
    }

    pub fn take_world_tool(&mut self, tool: WorldTool) -> Result<(), String> {
        let before = self.world_tool();
        if before == tool {
            return Ok(());
        }
        if let Some(why) = self.world_tool_off(tool) {
            return Err(why);
        }
        match before {
            WorldTool::Path => self.desk_mut().path_set_tool(false)?,
            WorldTool::Water => self.desk_mut().water_set_tool(false)?,
            WorldTool::Ground | WorldTool::Paint => self.terrain_let_go()?,
            WorldTool::Fog => {
                self.fog.drag = None;
                self.fog.placing.take(super::mist_places::Way::Air);
                self.fog_let_go();
            }
            WorldTool::Geometry => self.leave_geometry(),
            _ => {}
        }
        match tool {
            WorldTool::Path => self.desk_mut().path_set_tool(true)?,
            WorldTool::Water => self.desk_mut().water_set_tool(true)?,
            WorldTool::Ground => self.terrain_hold(Holding::Shape)?,
            WorldTool::Paint => self.paint_hold(None)?,
            WorldTool::Geometry => self.hold_geometry(),
            WorldTool::Place => self.world.pieces_asked = true,
            _ => {}
        }
        let creatures = tool == WorldTool::Creature;
        if creatures || self.creatures.on {
            self.creatures_in_hand(creatures);
        }
        self.lighting_tool.moving = tool == WorldTool::Light;
        self.lighting_tool.grab = None;
        self.world.hand = tool;
        // A tool with a pane of its own takes the place of a mode's.
        if super::level_tab::LevelTab::of_tool(tool) != super::level_tab::LevelTab::Outliner {
            self.game_setup.shown = None;
        }
        Ok(())
    }
}

impl App {
    /// The level's shape opened by a call or a click and not by its tool:
    /// Geometry is in hand. A tab that stands for another tool goes with
    /// that, or the next picture would take it again and close the shape.
    pub(super) fn geometry_in_hand(&mut self) {
        #[cfg(feature = "native")]
        let was = self.world_tool();
        self.areas.mode = AreaMode::Geometry;
        #[cfg(feature = "native")]
        if self.level_tab().is_some_and(super::level_tab::LevelTab::is_of_a_tool) {
            self.tab_with_tool(was, WorldTool::Geometry);
        }
    }

    /// Take Geometry: the whole level, not the one area picked last. A level
    /// with none to open says so (`WholeAction::Open`).
    fn hold_geometry(&mut self) {
        self.sync_modeling();
        self.areas.sync(&self.session);
        self.areas.mode = AreaMode::Geometry;
        self.areas.hover = None;
        if self.bsp.whole.is_none() && !self.reads.opening() {
            self.dispatch(Action::Bsp(BspAction::Whole(WholeAction::Open { tag: None, instances: false })));
        }
    }
}

impl App {
    /// `tool`'s key went down at `now`, in seconds. It is in hand at once.
    pub fn press_world_tool(&mut self, tool: WorldTool, now: f64) {
        let before = self.world_tool();
        match self.take_world_tool(tool) {
            Ok(()) => self.world.pressed = (before != tool).then_some(Pressed { tool, before, since: now }),
            Err(why) => self.info(why),
        }
    }

    /// The tool whose key is still to come up.
    pub fn world_tool_pressed(&self) -> Option<WorldTool> {
        self.world.pressed.map(|p| p.tool)
    }

    /// The tool stays in hand, however long its key is still held.
    pub fn keep_world_tool(&mut self) {
        self.world.pressed = None;
    }

    /// That key came up at `now`. One held for long had only lent its tool.
    pub fn release_world_tool(&mut self, now: f64) {
        let Some(p) = self.world.pressed.take() else { return };
        if now - p.since >= LENT && self.world_tool() == p.tool {
            // What was in hand a moment ago can be taken again, unless the
            // level went: then Select is.
            if self.take_world_tool(p.before).is_err() {
                let _ = self.take_world_tool(WorldTool::Select);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::level_tab::LevelTab;
    use crate::app::shell_tests::{Temp, level_app};

    #[test]
    fn every_tool_has_its_own_id_and_the_strip_keeps_the_groups_together() {
        for (n, tool) in WorldTool::ALL.into_iter().enumerate() {
            assert_eq!(WorldTool::from_id(tool.id()), Some(tool));
            assert_eq!(tool as usize, n, "{tool:?} is out of the strip's order");
        }
        assert!(WorldTool::ALL.windows(2).all(|w| w[0].group() <= w[1].group()));
    }

    #[test]
    fn a_press_takes_the_tool_and_a_hold_only_lends_it() {
        let t = Temp::new("world-tool");
        let mut app = level_app(&t.0);
        assert_eq!(app.world_tool(), WorldTool::Select);
        app.press_world_tool(WorldTool::Move, 1.0);
        assert_eq!(app.world_tool(), WorldTool::Move);
        app.release_world_tool(1.1);
        assert_eq!(app.world_tool(), WorldTool::Move, "a tap keeps it");
        app.press_world_tool(WorldTool::Place, 2.0);
        assert!(std::mem::take(&mut app.world.pieces_asked));
        app.release_world_tool(3.0);
        assert_eq!(app.world_tool(), WorldTool::Move, "a hold gives the last one back");
        // Its own key again: nothing to give back.
        app.press_world_tool(WorldTool::Move, 4.0);
        app.release_world_tool(9.0);
        assert_eq!(app.world_tool(), WorldTool::Move);
        // One that began a run is kept past its key.
        app.press_world_tool(WorldTool::Rotate, 10.0);
        app.keep_world_tool();
        app.release_world_tool(12.0);
        assert_eq!(app.world_tool(), WorldTool::Rotate);
    }

    #[test]
    fn a_tool_another_caller_took_is_the_one_in_hand() {
        let t = Temp::new("world-tool-other");
        let mut app = level_app(&t.0);
        app.take_world_tool(WorldTool::Place).unwrap();
        app.dispatch(Action::PathTool(true));
        assert_eq!(app.world_tool(), WorldTool::Path);
        app.take_world_tool(WorldTool::Light).unwrap();
        assert!(!app.path_tool.on, "taking another puts it away");
        assert_eq!(app.world_tool(), WorldTool::Light);
        app.take_world_tool(WorldTool::Path).unwrap();
        app.dispatch(Action::PathTool(false));
        assert_eq!(app.world_tool(), WorldTool::Select, "put away elsewhere, Select is in hand");
    }

    /// The first read of a map's areas starts them afresh: Geometry is the
    /// tool all the same.
    #[test]
    fn geometry_is_in_hand_the_first_time_it_is_taken() {
        let t = Temp::new("world-tool-geometry");
        let mut app = level_app(&t.0);
        app.take_world_tool(WorldTool::Light).unwrap();
        app.take_world_tool(WorldTool::Geometry).unwrap();
        assert_eq!((app.world_tool(), app.level_tab()), (WorldTool::Geometry, Some(LevelTab::Geometry)));
        app.bsp_groups();
        assert_eq!(app.world_tool(), WorldTool::Geometry);
    }

    #[test]
    fn a_tool_taken_moves_the_levels_tab_off_the_last_ones() {
        let t = Temp::new("world-tool-tab");
        let mut app = level_app(&t.0);
        app.take_world_tool(WorldTool::Sky).unwrap();
        assert_eq!(app.level_tab(), Some(LevelTab::Environment));
        app.take_world_tool(WorldTool::Light).unwrap();
        assert_eq!(app.level_tab(), Some(LevelTab::Lighting));
        app.take_world_tool(WorldTool::Move).unwrap();
        assert_eq!(app.level_tab(), Some(LevelTab::Outliner));
        app.choose_level_tab(LevelTab::Playtest);
        app.take_world_tool(WorldTool::Place).unwrap();
        assert_eq!(app.level_tab(), Some(LevelTab::Playtest), "the old panel's own stay");
    }

    #[test]
    fn the_structure_is_worked_on_until_escape_or_another_kind_of_tool() {
        let t = Temp::new("world-structure");
        let mut app = level_app(&t.0);
        app.take_world_tool(WorldTool::Place).unwrap();
        app.work_on_structure(true).unwrap();
        assert_eq!((app.world_tool(), app.world.structure), (WorldTool::Select, true));
        app.take_world_tool(WorldTool::Move).unwrap();
        assert!(app.world.structure);
        app.dispatch(Action::StepOut);
        assert_eq!((app.world_tool(), app.world.structure), (WorldTool::Move, false), "Escape stops it first");
        app.work_on_structure(true).unwrap();
        app.take_world_tool(WorldTool::Light).unwrap();
        assert!(!app.world.structure);
        assert!(App::new().work_on_structure(true).is_err(), "there is no level");
    }

    #[test]
    fn a_piece_is_a_tag_or_a_new_entry_of_a_block() {
        let piece = block_piece(BlockKind::NetgameFlags);
        assert_eq!(piece, "kind:netgame_flags");
        assert_eq!(piece_block(&piece), Some(BlockKind::NetgameFlags));
        assert_eq!(piece_block("tag:scen:objects\\rock"), None);
        assert_eq!(piece_block("kind:nothing"), None);
    }

    #[test]
    fn with_no_level_only_the_arranging_tools_are_taken_and_the_rest_say_why() {
        let mut app = App::new();
        for tool in WorldTool::ALL {
            assert_eq!(app.take_world_tool(tool).is_ok(), tool.arranges(), "{tool:?}");
        }
        assert_eq!(app.world_tool_off(WorldTool::Place).as_deref(), Some("Open a level first"));
    }
}
