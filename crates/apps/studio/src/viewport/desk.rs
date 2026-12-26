//! What the viewport reads and its tools change
//! (docs/apps/studio-web/viewport-desk.md, "Shape"): borrows of the level,
//! the layers, the tools' state and what the open tab shows, under the names
//! `App`'s fields have. A file that takes a [`Desk`] or a [`DeskMut`] names
//! no `App`, so any holder of these pieces can draw and edit with it.
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use scenario_edit::{BlockKind, Session};
use scenario_edit::geometry::Ray;
use scenario_edit::layers::Layers;

use crate::app::blockout::Blockout;
use crate::app::blockout_plan::Plans;
use crate::app::bsp_areas::BspAreas;
use crate::app::bsp_edit::BspEdit;
use crate::app::bsp_surgery::Surgery;
use crate::app::cinematics::CinematicsTool;
use crate::app::encounters::EncountersTool;
use crate::app::game_setup::GameSetup;
use crate::app::level_tab::LevelTab;
use crate::app::lighting::Editor;
use crate::app::log::Log;
use crate::app::map_text::MapText;
use crate::app::modeling::Modeling;
use crate::app::path_tool::PathTool;
use crate::app::physics_lab::PhysicsLab;
use crate::app::place_tools::PlaceTools;
use crate::app::playtest_shown::Shown;
use crate::app::playtest_static::Readiness;
use crate::app::tag_doc::TagDoc;
use crate::app::terrain::TerrainTool;
use crate::app::textures::Textures;
use crate::app::water::Water;
use crate::app::{NavHistory, NavLocation};
use super::placing::ToolOptions;

/// Shared borrows, so a copy costs nothing and any function that holds the
/// pieces only to read can make one.
#[derive(Clone, Copy)]
pub(crate) struct Desk<'a> {
    pub(crate) session: &'a Session,
    /// The placements a tag's uses name, squared on the ground.
    pub(crate) highlighted: &'a BTreeSet<(BlockKind, usize)>,
    pub(crate) layers: &'a Layers,
    /// The outliner's filter.
    pub(crate) filter: &'a str,
    /// The playtest result on show.
    pub(crate) playtest: &'a Shown,
    /// The level check.
    pub(crate) readiness: &'a Readiness,
    pub(crate) tags: &'a TagDoc,
    pub(crate) map_text: &'a MapText,
    /// The bitmaps open in the Textures tool.
    pub(crate) textures: &'a Textures,
    pub(crate) nav: &'a NavHistory,
    /// The map the Tags tool browses, when it is not the open one.
    pub(crate) browsing: Option<&'a str>,
    /// The open level's tab, with a level open.
    pub(crate) level_tab: Option<LevelTab>,
    /// Forge mode is on: its panel places, not the level's tools.
    pub(crate) forge_mode: bool,
    pub(crate) water: &'a Water,
    /// Ground and Paint.
    pub(crate) terrain: &'a TerrainTool,
    /// Scatter and the launcher.
    pub(crate) place_tools: &'a PlaceTools,
    pub(crate) blockout: &'a Blockout,
    /// Block-out's plan layer and its drafts.
    pub(crate) plan: &'a Plans,
    pub(crate) areas: &'a BspAreas,
    pub(crate) bsp: &'a BspEdit,
    /// The geometry session.
    pub(crate) modeling: &'a Modeling,
    /// BSP surgery's settings and its picked instance.
    pub(crate) surgery: &'a Surgery,
    pub(crate) encounters: &'a EncountersTool,
    pub(crate) cinematics: &'a CinematicsTool,
    pub(crate) game_setup: &'a GameSetup,
    /// The Lighting tool: its selection and the drag of a light.
    pub(crate) lighting_tool: &'a Editor,
    /// How new entries land, and the footer's readout.
    pub(crate) tool_options: &'a ToolOptions,
    /// The recorded physics samples, for their trail.
    pub(crate) physics_lab: &'a PhysicsLab,
    pub(crate) path_tool: &'a PathTool,
}

impl<'a> Desk<'a> {
    /// Where the inspector is, if that is still a place in the level as it
    /// stands. With none it shows the selected placements, and no tag.
    pub(crate) fn location(&self) -> Option<&'a NavLocation> {
        self.nav.at(self.session)
    }
}

/// Where a tool keeps its document: the edited package and the files beside
/// the open map. A build with neither answers that there is nothing, and
/// the document stays in memory.
pub(crate) trait ToolStore {
    /// The package an edit goes to.
    fn package(&self) -> String;
    /// The text of `package`'s water file `file`; `None` when it has none.
    fn read_water(&self, package: &str, file: &str) -> Result<Option<String>, String>;
    /// Writes `map`'s water to the package an edit goes to, and answers it.
    fn write_water(&self, map: &str, text: &str) -> Result<String, String>;
    /// The ground of `map` in `package`; `None` when it has none.
    fn read_terrain(&self, package: &str, map: &str) -> Result<Option<String>, String>;
    /// Writes `map`'s ground to the package an edit goes to, and answers it.
    fn write_terrain(&self, map: &str, text: &str) -> Result<String, String>;
    /// The recipe file of `map`'s paths beside its level document; `None`
    /// when no package has one.
    fn level_paths_file(&self, map: &str) -> Option<PathBuf>;
    /// The text of the recipe file `file`; `None` when there is none.
    fn read_paths(&self, file: &Path) -> std::io::Result<Option<String>>;
    /// Writes the block-out document `file`, whose folder is there.
    fn write_blockout(&self, file: &Path, text: &str) -> Result<(), String>;
    /// The bytes of a package file a block-out step writes; `None` when
    /// there is none.
    fn read_file(&self, file: &Path) -> Result<Option<Vec<u8>>, String>;
    /// Makes it hold `bytes`, or removes it for `None`.
    fn put_file(&self, file: &Path, bytes: Option<&[u8]>) -> Result<(), String>;
}

/// The same pieces with those the tools change borrowed mutably. The fields
/// are separate borrows, so `&mut desk.path_tool` and `&desk.session` hold
/// at once. What only reads takes [`Self::read`].
pub(crate) struct DeskMut<'a> {
    pub(crate) session: &'a mut Session,
    /// The placements a tag's uses name, squared on the ground.
    pub(crate) highlighted: &'a BTreeSet<(BlockKind, usize)>,
    pub(crate) layers: &'a Layers,
    pub(crate) filter: &'a str,
    pub(crate) playtest: &'a Shown,
    pub(crate) readiness: &'a Readiness,
    pub(crate) tags: &'a TagDoc,
    pub(crate) map_text: &'a MapText,
    pub(crate) textures: &'a Textures,
    pub(crate) nav: &'a NavHistory,
    pub(crate) browsing: Option<&'a str>,
    pub(crate) level_tab: Option<LevelTab>,
    pub(crate) forge_mode: bool,
    /// The map open in the scenario tool, by the name it was loaded under.
    pub(crate) loaded_map: Option<&'a str>,
    pub(crate) water: &'a mut Water,
    /// Ground and Paint.
    pub(crate) terrain: &'a mut TerrainTool,
    /// Scatter and the launcher.
    pub(crate) place_tools: &'a mut PlaceTools,
    pub(crate) blockout: &'a mut Blockout,
    /// Block-out's plan layer and its drafts.
    pub(crate) plan: &'a mut Plans,
    pub(crate) areas: &'a mut BspAreas,
    pub(crate) bsp: &'a mut BspEdit,
    /// The geometry session.
    pub(crate) modeling: &'a Modeling,
    /// BSP surgery's settings and its picked instance.
    pub(crate) surgery: &'a Surgery,
    pub(crate) encounters: &'a EncountersTool,
    pub(crate) cinematics: &'a CinematicsTool,
    pub(crate) game_setup: &'a GameSetup,
    /// The Lighting tool: its selection and the drag of a light.
    pub(crate) lighting_tool: &'a mut Editor,
    /// How new entries land, and the footer's readout.
    pub(crate) tool_options: &'a mut ToolOptions,
    /// The recorded physics samples, for their trail.
    pub(crate) physics_lab: &'a PhysicsLab,
    pub(crate) path_tool: &'a mut PathTool,
    pub(crate) store: Box<dyn ToolStore>,
    pub(crate) log: &'a mut Log,
}

impl DeskMut<'_> {
    pub(crate) fn read(&self) -> Desk<'_> {
        Desk {
            session: self.session,
            highlighted: self.highlighted,
            layers: self.layers,
            filter: self.filter,
            playtest: self.playtest,
            readiness: self.readiness,
            tags: self.tags,
            map_text: self.map_text,
            textures: self.textures,
            nav: self.nav,
            browsing: self.browsing,
            level_tab: self.level_tab,
            forge_mode: self.forge_mode,
            water: self.water,
            terrain: self.terrain,
            place_tools: self.place_tools,
            blockout: self.blockout,
            plan: self.plan,
            areas: self.areas,
            bsp: self.bsp,
            modeling: self.modeling,
            surgery: self.surgery,
            encounters: self.encounters,
            cinematics: self.cinematics,
            game_setup: self.game_setup,
            lighting_tool: self.lighting_tool,
            tool_options: self.tool_options,
            physics_lab: self.physics_lab,
            path_tool: self.path_tool,
        }
    }

    /// The BSP area the ray meets first.
    pub(crate) fn area_at(&mut self, ray: &Ray) -> Option<geometry_edit::Target> {
        self.areas.hover_at(self.session, ray.origin, ray.dir).map(|(target, _)| target)
    }

    pub(crate) fn info(&mut self, msg: impl Into<String>) {
        self.log.info(msg);
    }

    pub(crate) fn error(&mut self, msg: impl Into<String>) {
        self.log.error(msg);
    }
}
