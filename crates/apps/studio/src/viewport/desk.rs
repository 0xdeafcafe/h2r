//! What the viewport reads and its tools change
//! (docs/apps/studio-web/viewport-desk.md, "Shape"): borrows of the level,
//! the layers, the tools' state and what the open tab shows, under the names
//! `App`'s fields have. A file that takes a [`Desk`] or a [`DeskMut`] names
//! no `App`, so any holder of these pieces can draw and edit with it.
use std::collections::BTreeSet;
#[cfg(feature = "native")]
use std::path::{Path, PathBuf};

use scenario_edit::{BlockKind, Session};
#[cfg(feature = "native")]
use scenario_edit::geometry::Ray;
use scenario_edit::layers::Layers;

use crate::app::log::Log;
#[cfg(feature = "native")]
use crate::app::{
    NavHistory, NavLocation, blockout::Blockout, blockout_plan::Plans, bsp_areas::BspAreas, bsp_edit::BspEdit, bsp_surgery::Surgery,
    building::BuildingTool, cinematics::CinematicsTool, creatures::CreaturesTool, encounters::EncountersTool, game_setup::GameSetup, level_tab::LevelTab,
    lighting::Editor, map_text::MapText, modeling::Modeling, path_tool::PathTool, physics_lab::PhysicsLab, place_tools::PlaceTools, playtest_shown::Shown,
    playtest_static::Readiness, standing::Standing, tag_doc::TagDoc, terrain::TerrainTool, training::Watching, textures::Textures, water::Water,
};
use scenario_edit::marker_view::game_markers::Palette;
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
    #[cfg(feature = "native")]
    pub(crate) playtest: &'a Shown,
    /// The level check.
    #[cfg(feature = "native")]
    pub(crate) readiness: &'a Readiness,
    /// The training round that is watched, of the open level.
    #[cfg(feature = "native")]
    pub(crate) round: Option<&'a Watching>,
    #[cfg(feature = "native")]
    pub(crate) tags: &'a TagDoc,
    #[cfg(feature = "native")]
    pub(crate) map_text: &'a MapText,
    /// The bitmaps open in the Textures tool.
    #[cfg(feature = "native")]
    pub(crate) textures: &'a Textures,
    #[cfg(feature = "native")]
    pub(crate) nav: &'a NavHistory,
    /// The map the Tags tool browses, when it is not the open one.
    #[cfg(feature = "native")]
    pub(crate) browsing: Option<&'a str>,
    /// The open level's tab, with a level open.
    #[cfg(feature = "native")]
    pub(crate) level_tab: Option<LevelTab>,
    /// Forge mode is on: its panel places, not the level's tools.
    #[cfg(feature = "native")]
    pub(crate) forge_mode: bool,
    #[cfg(feature = "native")]
    pub(crate) water: &'a Water,
    /// Ground and Paint.
    #[cfg(feature = "native")]
    pub(crate) terrain: &'a TerrainTool,
    #[cfg(feature = "native")]
    pub(crate) building: &'a BuildingTool,
    /// Scatter and the launcher.
    #[cfg(feature = "native")]
    pub(crate) place_tools: &'a PlaceTools,
    #[cfg(feature = "native")]
    pub(crate) blockout: &'a Blockout,
    /// Block-out's plan layer and its drafts.
    #[cfg(feature = "native")]
    pub(crate) plan: &'a Plans,
    #[cfg(feature = "native")]
    pub(crate) areas: &'a BspAreas,
    #[cfg(feature = "native")]
    pub(crate) bsp: &'a BspEdit,
    /// The geometry session.
    #[cfg(feature = "native")]
    pub(crate) modeling: &'a Modeling,
    /// BSP surgery's settings and its picked instance.
    #[cfg(feature = "native")]
    pub(crate) surgery: &'a Surgery,
    #[cfg(feature = "native")]
    pub(crate) encounters: &'a EncountersTool,
    #[cfg(feature = "native")]
    pub(crate) creatures: &'a CreaturesTool,
    #[cfg(feature = "native")]
    pub(crate) cinematics: &'a CinematicsTool,
    #[cfg(feature = "native")]
    pub(crate) game_setup: &'a GameSetup,
    /// The Lighting tool: its selection and the drag of a light.
    #[cfg(feature = "native")]
    pub(crate) lighting_tool: &'a Editor,
    /// How new entries land, and the footer's readout.
    pub(crate) tool_options: &'a ToolOptions,
    /// The recorded physics samples, for their trail.
    #[cfg(feature = "native")]
    pub(crate) physics_lab: &'a PhysicsLab,
    #[cfg(feature = "native")]
    pub(crate) path_tool: &'a PathTool,
    /// Where the ready-made structures stand.
    #[cfg(feature = "native")]
    pub(crate) standing: &'a Standing,
}

impl<'a> Desk<'a> {
    /// Where the inspector is, if that is still a place in the level as it
    /// stands. With none it shows the selected placements, and no tag.
    #[cfg(feature = "native")]
    pub(crate) fn location(&self) -> Option<&'a NavLocation> {
        self.nav.at(self.session)
    }

    /// What the outliner finds rows by; empty finds none.
    pub(crate) fn filter(&self) -> &'a str {
        self.filter
    }

    /// Rises when the open map's tags change.
    pub(crate) fn tags_rev(&self) -> u64 {
        #[cfg(feature = "native")]
        return self.tags.rev();
        #[cfg(not(feature = "native"))]
        0
    }

    /// Rises when the map text does.
    pub(crate) fn text_rev(&self) -> u64 {
        #[cfg(feature = "native")]
        return self.map_text.rev;
        #[cfg(not(feature = "native"))]
        0
    }

    /// The camera looks through a cinematic's shot, and shows no handles.
    pub(crate) fn in_shot(&self) -> bool {
        #[cfg(feature = "native")]
        return self.cinematics.in_shot;
        #[cfg(not(feature = "native"))]
        false
    }

    /// The open map's marker colours.
    pub(crate) fn palette(&self) -> Palette {
        #[cfg(feature = "native")]
        return super::gameplay::map_palette(self.tags);
        #[cfg(not(feature = "native"))]
        Palette::default()
    }

    /// The open map has a shader for its boundaries, or none is known to be
    /// missing.
    pub(crate) fn has_hill_shader(&self) -> bool {
        #[cfg(feature = "native")]
        return super::gameplay::hill_shader(self.tags).is_some();
        #[cfg(not(feature = "native"))]
        true
    }
}

/// Where a tool keeps its document: the edited package and the files beside
/// the open map. A build with neither answers that there is nothing, and
/// the document stays in memory.
#[cfg(feature = "native")]
pub(crate) trait ToolStore {
    /// The package an edit goes to.
    fn package(&self) -> String;
    /// The text of `package`'s water file `file`; `None` when it has none.
    fn read_water(&self, package: &str, file: &str) -> Result<Option<String>, String>;
    /// Writes `map`'s water to the package an edit goes to, and answers it.
    fn write_water(&self, map: &str, text: &str) -> Result<String, String>;
    /// Where the open level's ground is kept: a map made here has it in its
    /// own package, where a build looks for it, and any other level in the
    /// package an edit goes to.
    fn ground_home(&self) -> String;
    /// The ground of `map` in `home`; `None` when it has none.
    fn read_terrain(&self, home: &str, map: &str) -> Result<Option<String>, String>;
    /// The ground that is in the built map; `None` when it has none.
    fn built_ground(&self) -> Option<ground_edit::Recipe>;
    /// Writes `map`'s ground to [`Self::ground_home`], and answers it.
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
    #[cfg(feature = "native")]
    pub(crate) playtest: &'a Shown,
    #[cfg(feature = "native")]
    pub(crate) readiness: &'a Readiness,
    /// The training round that is watched, of the open level.
    #[cfg(feature = "native")]
    pub(crate) round: Option<&'a Watching>,
    #[cfg(feature = "native")]
    pub(crate) tags: &'a TagDoc,
    #[cfg(feature = "native")]
    pub(crate) map_text: &'a MapText,
    #[cfg(feature = "native")]
    pub(crate) textures: &'a Textures,
    #[cfg(feature = "native")]
    pub(crate) nav: &'a NavHistory,
    #[cfg(feature = "native")]
    pub(crate) browsing: Option<&'a str>,
    #[cfg(feature = "native")]
    pub(crate) level_tab: Option<LevelTab>,
    #[cfg(feature = "native")]
    pub(crate) forge_mode: bool,
    /// The map open in the scenario tool, by the name it was loaded under.
    #[cfg(feature = "native")]
    pub(crate) loaded_map: Option<&'a str>,
    #[cfg(feature = "native")]
    pub(crate) water: &'a mut Water,
    /// Ground and Paint.
    #[cfg(feature = "native")]
    pub(crate) terrain: &'a mut TerrainTool,
    #[cfg(feature = "native")]
    pub(crate) building: &'a mut BuildingTool,
    /// Scatter and the launcher.
    #[cfg(feature = "native")]
    pub(crate) place_tools: &'a mut PlaceTools,
    #[cfg(feature = "native")]
    pub(crate) blockout: &'a mut Blockout,
    /// Block-out's plan layer and its drafts.
    #[cfg(feature = "native")]
    pub(crate) plan: &'a mut Plans,
    #[cfg(feature = "native")]
    pub(crate) areas: &'a mut BspAreas,
    #[cfg(feature = "native")]
    pub(crate) bsp: &'a mut BspEdit,
    /// The geometry session.
    #[cfg(feature = "native")]
    pub(crate) modeling: &'a Modeling,
    /// BSP surgery's settings and its picked instance.
    #[cfg(feature = "native")]
    pub(crate) surgery: &'a Surgery,
    #[cfg(feature = "native")]
    pub(crate) encounters: &'a EncountersTool,
    #[cfg(feature = "native")]
    pub(crate) creatures: &'a CreaturesTool,
    #[cfg(feature = "native")]
    pub(crate) cinematics: &'a CinematicsTool,
    #[cfg(feature = "native")]
    pub(crate) game_setup: &'a GameSetup,
    /// The Lighting tool: its selection and the drag of a light.
    #[cfg(feature = "native")]
    pub(crate) lighting_tool: &'a mut Editor,
    /// How new entries land, and the footer's readout.
    pub(crate) tool_options: &'a mut ToolOptions,
    /// The recorded physics samples, for their trail.
    #[cfg(feature = "native")]
    pub(crate) physics_lab: &'a PhysicsLab,
    #[cfg(feature = "native")]
    pub(crate) path_tool: &'a mut PathTool,
    #[cfg(feature = "native")]
    pub(crate) standing: &'a Standing,
    #[cfg(feature = "native")]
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
            #[cfg(feature = "native")]
            playtest: self.playtest,
            #[cfg(feature = "native")]
            readiness: self.readiness,
            #[cfg(feature = "native")]
            round: self.round,
            #[cfg(feature = "native")]
            tags: self.tags,
            #[cfg(feature = "native")]
            map_text: self.map_text,
            #[cfg(feature = "native")]
            textures: self.textures,
            #[cfg(feature = "native")]
            nav: self.nav,
            #[cfg(feature = "native")]
            browsing: self.browsing,
            #[cfg(feature = "native")]
            level_tab: self.level_tab,
            #[cfg(feature = "native")]
            forge_mode: self.forge_mode,
            #[cfg(feature = "native")]
            water: self.water,
            #[cfg(feature = "native")]
            terrain: self.terrain,
            #[cfg(feature = "native")]
            building: self.building,
            #[cfg(feature = "native")]
            place_tools: self.place_tools,
            #[cfg(feature = "native")]
            blockout: self.blockout,
            #[cfg(feature = "native")]
            plan: self.plan,
            #[cfg(feature = "native")]
            areas: self.areas,
            #[cfg(feature = "native")]
            bsp: self.bsp,
            #[cfg(feature = "native")]
            modeling: self.modeling,
            #[cfg(feature = "native")]
            surgery: self.surgery,
            #[cfg(feature = "native")]
            encounters: self.encounters,
            #[cfg(feature = "native")]
            creatures: self.creatures,
            #[cfg(feature = "native")]
            cinematics: self.cinematics,
            #[cfg(feature = "native")]
            game_setup: self.game_setup,
            #[cfg(feature = "native")]
            lighting_tool: self.lighting_tool,
            tool_options: self.tool_options,
            #[cfg(feature = "native")]
            physics_lab: self.physics_lab,
            #[cfg(feature = "native")]
            path_tool: self.path_tool,
            #[cfg(feature = "native")]
            standing: self.standing,
        }
    }

    /// The BSP area the ray meets first.
    #[cfg(feature = "native")]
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
