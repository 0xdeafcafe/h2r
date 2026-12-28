//! What Paint lays that a map made here takes in only as it is built again
//! (docs/apps/studio-web/web-editor.md, "A map made here"): the rocks of other
//! levels, by the names of the native build's (`app/rocks.rs`), and its plants.
//! The worker that builds the map cuts the rocks out of the open disc.

use std::collections::BTreeSet;

use super::App;
use super::kept::Kept;
use super::made_maps::For;
use super::rocks::BUILDING;
use super::world_tool::WorldTool;

const PLANTS: &str = "plants-to-build.json";

/// The maps made here whose saved plants are not in them yet. This browser
/// keeps the list with their files.
pub(crate) struct PlantsWait(Kept<BTreeSet<String>>);

impl Default for PlantsWait {
    fn default() -> Self {
        Self(Kept::named(PLANTS))
    }
}

impl PlantsWait {
    pub(super) fn has(&self, map: &str) -> bool {
        self.0.now().contains(map)
    }

    pub(super) fn set(&mut self, map: &str, wait: bool) -> std::io::Result<()> {
        if self.0.now().contains(map) == wait {
            return Ok(());
        }
        self.0.change(|maps| {
            if wait { maps.insert(map.to_owned()) } else { maps.remove(map) };
        })
    }
}

impl App {
    /// Once a frame: the brush has what is picked, as the level has it now.
    pub(crate) fn brush_along(&mut self) {
        if self.session.is_open() && self.world_tool() == WorldTool::Paint && self.paints_things() {
            self.paint_pieces();
        }
    }

    /// Build the rocks that wait into the level: it is saved, built by the
    /// page's worker, and opens again as it is seen now.
    pub fn rocks_build(&mut self) -> Result<(), String> {
        if self.place_tools.rocks.waiting() == 0 {
            return Err("no rocks wait to be built in".into());
        }
        if let Some(why) = self.rocks_refusal() {
            return Err(why.into());
        }
        if self.place_tools.rocks.building() {
            return Err(BUILDING.into());
        }
        if self.new_map_running().is_some() {
            return Err("a map is being built already: ask again when it is done".into());
        }
        let name = self.saved_to_build("the rocks were not built in: they wait")?;
        let (add, recipes) = self.place_tools.rocks.asked_all();
        let add: Vec<_> = add.iter().map(|a| serde_json::json!({ "key": a.key, "at": a.at, "turn": a.turn })).collect();
        let ask = serde_json::json!({ "rocks": { "name": name, "add": add, "recipes": recipes } });
        self.start_build_asked(&name, For::Rocks, &ask).map_err(|e| e.to_string())?;
        self.place_tools.rocks.build_started();
        self.session.hold(Some(BUILDING));
        Ok(())
    }

    /// Whether the open map has saved plants that no build of it has taken in.
    pub(crate) fn plants_wait(&self) -> bool {
        self.opened_package().is_some_and(|name| self.plants_wait.0.now().contains(name))
    }

    /// Build the open map again with its plants.
    pub(crate) fn plants_build(&mut self) -> Result<(), String> {
        let name = self.saved_to_build("the plants were not built in: they wait")?;
        self.start_build_again(&name, For::Plants).map_err(|e| e.to_string())
    }

    /// The open map made here, with its edits saved: a build is of the map as
    /// it is saved.
    fn saved_to_build(&mut self, not: &str) -> Result<String, String> {
        let name = self.opened_package().ok_or("only a map you made can be built again")?.to_owned();
        if self.structures_unsaved() {
            self.save_open_map()?;
        }
        if self.structures_unsaved() {
            return Err(format!("the level is not all saved yet, so {not}"));
        }
        Ok(name)
    }
}
