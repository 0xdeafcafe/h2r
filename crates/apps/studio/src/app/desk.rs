//! [`App::desk`] and [`App::desk_mut`]: the pieces of the `App` the viewport
//! reads and its tools change (docs/apps/studio-web/viewport-desk.md).
use std::path::{Path, PathBuf};

use content::package::{Kind, Maps};

use super::{App, blockout, package_doc, patch_store, path_tool, sound_replace};
use crate::viewport::desk::{Desk, DeskMut, ToolStore};

/// The packages and files on this machine.
#[derive(Default)]
pub(crate) struct HostStore {
    data_root: PathBuf,
    package: String,
    /// The package that has the open level's document.
    level: Option<String>,
    /// The map package that is open, by its folder.
    opened: Option<String>,
}

/// What a home of ground in a map package starts with, before its folder: no
/// package of edits has a `/` in its name.
const MAPS: &str = "maps/";

impl ToolStore for HostStore {
    fn package(&self) -> String {
        self.package.clone()
    }

    fn read_water(&self, package: &str, file: &str) -> Result<Option<String>, String> {
        package_doc::item_file(&self.data_root, package, Kind::Water, file).map_err(|e| e.to_string())
    }

    fn write_water(&self, map: &str, text: &str) -> Result<String, String> {
        sound_replace::package_dir_in(&self.data_root, &self.package)?;
        let file = level_packs::water_authored::file_for(map);
        package_doc::put_item_file(&self.data_root, &self.package, Kind::Water, &file, Maps::Names(vec![map.to_owned()]), text)
            .map_err(|e| e.to_string())?;
        Ok(self.package.clone())
    }

    fn ground_home(&self) -> String {
        self.opened.as_ref().map_or_else(|| self.package.clone(), |name| format!("{MAPS}{name}"))
    }

    fn read_terrain(&self, home: &str, map: &str) -> Result<Option<String>, String> {
        let file = if let Some(name) = home.strip_prefix(MAPS) {
            terrain_file(&content::store::maps_dir(&self.data_root).join(name), name)
        } else {
            match package_doc::loaded_local(&self.data_root, home) {
                Ok((_, dir)) => terrain_file(&dir, map),
                // The scratch package is made by the first edit.
                Err(_) if home == patch_store::SCRATCH => return Ok(None),
                Err(e) => return Err(e.to_string()),
            }
        };
        match std::fs::read_to_string(&file) {
            Ok(text) => Ok(Some(text)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{}: {e}", file.display())),
        }
    }

    fn built_ground(&self) -> Option<ground_edit::Recipe> {
        let name = self.opened.as_ref()?;
        starter_map::ground::read_built(&content::store::maps_dir(&self.data_root).join(name).join("sources").join(name))
    }

    fn write_terrain(&self, map: &str, text: &str) -> Result<String, String> {
        let file = match &self.opened {
            Some(name) => terrain_file(&content::store::maps_dir(&self.data_root).join(name), name),
            None => terrain_file(&sound_replace::package_dir_in(&self.data_root, &self.package)?, map),
        };
        let said = |e: std::io::Error| format!("{}: {e}", file.display());
        // Written beside it and moved over it: a write that stops halfway
        // leaves the last one.
        let beside = file.with_extension("json.new");
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder).map_err(said)?;
        }
        std::fs::write(&beside, text).map_err(said)?;
        std::fs::rename(&beside, &file).map_err(said)?;
        Ok(self.ground_home())
    }

    fn level_paths_file(&self, map: &str) -> Option<PathBuf> {
        let (_, dir) = package_doc::loaded_local(&self.data_root, self.level.as_deref()?).ok()?;
        Some(path_tool::paths_file_beside(&dir.join("levels").join(map.to_ascii_lowercase())))
    }

    fn read_paths(&self, file: &Path) -> std::io::Result<Option<String>> {
        match std::fs::read_to_string(file) {
            Ok(text) => Ok(Some(text)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn write_blockout(&self, file: &Path, text: &str) -> Result<(), String> {
        std::fs::write(file, text).map_err(|e| format!("{}: {e}", file.display()))
    }

    fn read_file(&self, file: &Path) -> Result<Option<Vec<u8>>, String> {
        blockout::read_bytes(file)
    }

    fn put_file(&self, file: &Path, bytes: Option<&[u8]>) -> Result<(), String> {
        blockout::put_file(file, bytes)
    }
}

/// Where a package keeps the ground of `map` (docs/apps/studio/ground.md, "In
/// the editor").
fn terrain_file(package: &Path, map: &str) -> PathBuf {
    package.join("sources").join(map).join(ground_edit::recipe::FILE)
}

impl App {
    /// The packages and files the tools keep their documents in.
    pub(crate) fn tool_store(&self) -> HostStore {
        HostStore {
            data_root: self.data_root(),
            package: self.patch_package(None),
            level: self.level_file.package.clone(),
            opened: self.opened_package().map(str::to_owned),
        }
    }

    pub(crate) fn desk(&self) -> Desk<'_> {
        Desk {
            session: &self.session,
            highlighted: &self.highlighted,
            layers: &self.layers,
            filter: &self.filter,
            playtest: &self.playtest,
            readiness: &self.readiness,
            round: self.training.round(self.loaded.as_deref()),
            tags: &self.tags,
            map_text: &self.map_text,
            textures: &self.textures,
            nav: &self.nav,
            browsing: self.browsing(),
            level_tab: self.level_tab(),
            forge_mode: self.forge_mode_on(),
            water: &self.water,
            terrain: &self.terrain,
            building: &self.building,
            place_tools: &self.place_tools,
            blockout: &self.blockout,
            plan: &self.plan,
            areas: &self.areas,
            bsp: &self.bsp,
            modeling: &self.modeling,
            surgery: &self.surgery,
            encounters: &self.encounters,
            creatures: &self.creatures,
            cinematics: &self.cinematics,
            game_setup: &self.game_setup,
            lighting_tool: &self.lighting_tool,
            tool_options: &self.tool_options,
            physics_lab: &self.physics_lab,
            path_tool: &self.path_tool,
            standing: &self.standing,
        }
    }

    /// Made for one call or one frame: the lines it logs are the tab's in
    /// front when it is made.
    pub(crate) fn desk_mut(&mut self) -> DeskMut<'_> {
        let level_tab = self.level_tab();
        let forge_mode = self.forge_mode_on();
        let store = self.tool_store();
        self.log.front = self.tabs.front();
        DeskMut {
            session: &mut self.session,
            highlighted: &self.highlighted,
            layers: &self.layers,
            filter: &self.filter,
            playtest: &self.playtest,
            readiness: &self.readiness,
            round: self.training.round(self.loaded.as_deref()),
            tags: &self.tags,
            map_text: &self.map_text,
            textures: &self.textures,
            nav: &self.nav,
            browsing: self.tag_browse.as_ref().map(|b| b.map.as_str()),
            level_tab,
            forge_mode,
            loaded_map: self.loaded.as_deref(),
            water: &mut self.water,
            terrain: &mut self.terrain,
            building: &mut self.building,
            place_tools: &mut self.place_tools,
            blockout: &mut self.blockout,
            plan: &mut self.plan,
            areas: &mut self.areas,
            bsp: &mut self.bsp,
            modeling: &self.modeling,
            surgery: &self.surgery,
            encounters: &self.encounters,
            creatures: &self.creatures,
            cinematics: &self.cinematics,
            game_setup: &self.game_setup,
            lighting_tool: &mut self.lighting_tool,
            tool_options: &mut self.tool_options,
            physics_lab: &self.physics_lab,
            path_tool: &mut self.path_tool,
            standing: &self.standing,
            store: Box::new(store),
            log: &mut self.log,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::NavLocation;
    use crate::app::level_tab::LevelTab;

    #[test]
    fn a_desk_answers_as_the_app_does() {
        let mut app = App::new();
        assert!(app.desk().level_tab.is_none(), "no level is open");
        app.set_loaded_map("desk");
        app.filter = "flag".into();
        assert!(app.choose_level_tab(LevelTab::Playtest));
        let desk = app.desk();
        assert_eq!(desk.level_tab, Some(LevelTab::Playtest));
        assert_eq!(desk.filter, "flag");
        assert_eq!(desk.browsing, app.browsing());
        // No tag is shown, by either.
        assert_eq!(desk.location().and_then(NavLocation::tag), app.nav_location().tag());
    }
}
