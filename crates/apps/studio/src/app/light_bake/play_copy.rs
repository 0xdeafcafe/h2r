//! The baked light of a Play copy (docs/apps/studio/light-lens.md, "Light in
//! Play before a save").
//!
//! A bundle names the map file it was baked for by its checksum. The copy
//! Play and the level view run holds edits that are not saved, so its
//! checksum is of no bake. Its note (`tags::bake_lights::stand_for`) says
//! which level it is a copy of, and the game takes that level's last bake
//! wherever the BSP's structure is the same.
//!
//! ```text
//!  edits ─> the copy ─> stage ─> <data>/lightmaps/play-copies/<checksum>
//!                                      └─> the game: the level's last bake
//! ```
use std::collections::BTreeMap;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};

use tags::bake_lights::{self, PlayCopy};

use super::App;

/// The baked light a copy is drawn with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Light {
    /// None: the level was never baked as it is built.
    #[default]
    None,
    /// The level's last bake, and its lights are the copy's.
    Current,
    /// The level's last bake, older than the copy's edits.
    Older,
}

/// The last copy that was shown, in Play or in the level view.
#[derive(Clone, Debug, Default)]
pub struct Shown {
    /// The level it is of, as [`App::loaded_map`] names it.
    map: Option<String>,
    file: PathBuf,
    light: Light,
}

/// What a copy is made from: where the bakes and the recipes are, and the
/// checksum of the level's own file.
#[derive(Clone, Debug)]
pub struct Level {
    pub data: PathBuf,
    /// Studio's checkout, for the recipes. With none, a bake is not told
    /// to be older.
    pub checkout: Option<PathBuf>,
    pub own: u32,
}

/// Notes which bake lights the finished copy `file` of `level`. The copy's
/// bytes must not change after.
pub fn stage(level: &Level, file: &Path) -> Result<Light, String> {
    let mut copy = scenario_edit::MapSource::file(file).open().map_err(|e| format!("reading the play copy: {e}"))?;
    note(level, &mut copy, file)
}

fn note<R: Read + Seek>(level: &Level, copy: &mut map::Map<R>, file: &Path) -> Result<Light, String> {
    let data = &level.data;
    let (name, served) = (copy.header().name.clone(), copy.header().checksum);
    let pairs = tags::lighting::bsp_lightmaps(copy).map_err(|e| format!("the play copy's BSP list does not read ({e})"))?;
    let mut structures = BTreeMap::new();
    for (i, (tag, _)) in pairs.iter().enumerate() {
        let bsp = u16::try_from(i).map_err(|_| "BSP index past u16".to_owned())?;
        let checksum = tags::structure::StructureRender::read_checksum(copy, *tag).map_err(|e| format!("the play copy's BSP {bsp} does not read ({e})"))?;
        structures.insert(bsp, checksum);
    }
    let own = bake_lights::own_map_checksum(data, &name, level.own);
    let Some(of) = level_packs::lightmap_bundle::last_bake(data, &name, own, &structures) else {
        bake_lights::stand_alone(data, served);
        return Ok(Light::None);
    };
    if of == served {
        bake_lights::stand_alone(data, served);
    } else {
        let copy = PlayCopy { served, of, map: name.clone(), file: file.to_owned() };
        bake_lights::stand_for(data, &copy).map_err(|e| format!("noting the play copy's light: {e}"))?;
    }
    let Some(checkout) = &level.checkout else { return Ok(Light::Current) };
    for (bsp, structure) in structures {
        if level_packs::lightmap_bundle::last_bake(data, &name, of, &[(bsp, structure)].into()) != Some(of) {
            // This BSP has no bake to be older.
            continue;
        }
        let (state, _) = level_light::lightmap_state::expected_state(copy, &name, structure, served, checkout, Some(data));
        if !state.is_ok_and(|state| level_packs::lightmap_bundle::path_for(data, &name, bsp, &state).is_file()) {
            return Ok(Light::Older);
        }
    }
    Ok(Light::Current)
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The open level as a copy of it is lit; none for one that keeps the
    /// lighting it shipped with.
    pub fn light_level(&self, data: &Path) -> Option<Level> {
        if !self.session.is_custom() {
            return None;
        }
        Some(Level { data: data.to_owned(), checkout: self.light_bake.store.checkout(), own: self.session.source_checksum()? })
    }

    /// Lights the copy `file` Play is about to run with the level's last
    /// bake, and says so when the edits are newer.
    pub fn light_play_copy(&mut self, data: &Path, file: &Path) {
        let Some(level) = self.light_level(data) else { return };
        match stage(&level, file) {
            Ok(light) => {
                if light == Light::Older && !self.light_shown_older() {
                    self.info("Play: the baked light is older than your edits. Save the level and bake it again to light it as it is");
                }
                self.light_shown(file, light);
            }
            Err(why) => self.error(format!("Play: the copy has no baked light: {why}")),
        }
    }

    /// The copy `file` of the open level is shown, lit by `light`.
    pub fn light_shown(&mut self, file: &Path, light: Light) {
        let map = self.loaded_map().map(str::to_owned);
        self.light_bake.shown = Shown { map, file: file.to_owned(), light };
    }

    /// Whether the open level was last shown with edits its bake has not.
    pub fn light_shown_older(&self) -> bool {
        let shown = &self.light_bake.shown;
        shown.light == Light::Older && shown.map.as_deref() == self.loaded_map()
    }

    /// `map` was baked: its copies take the new bake.
    pub(super) fn light_copies_again(&mut self, map: &str) {
        let data = self.data_root();
        let open = self.light_level(&data).filter(|_| self.light_bake_map(None).is_some_and(|m| m.eq_ignore_ascii_case(map)));
        for copy in bake_lights::play_copies(&data, map) {
            let checkout = self.light_bake.store.checkout();
            let level = open.clone().unwrap_or(Level { data: data.clone(), checkout, own: copy.of });
            match stage(&level, &copy.file) {
                Ok(light) if self.light_bake.shown.file == copy.file => self.light_bake.shown.light = light,
                Ok(_) => {}
                Err(why) => self.error(format!("The bake of {map} does not show in a copy of it that runs: {why}")),
            }
        }
    }
}

#[cfg(test)]
#[path = "play_copy_tests.rs"]
mod tests;
