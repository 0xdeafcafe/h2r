//! What the Geometry tool does its own way in the browser: how much of a
//! level it opens, and where its edits are kept
//! (docs/apps/studio-web/viewport-desk.md, "The tools").

use map::TagId;

use super::App;
use super::bsp_areas::{AreaAction, AreaMode};
use super::package_doc;
use crate::web::start::{Ask, Lay};

/// The most faces of a level that are opened together: some 650 bytes each
/// as an editable mesh, so 130 MB of the module's 512, beside the level and
/// what Undo keeps.
const WHOLE_FACES: usize = 200_000;

/// Why the whole of a structure of `faces` faces is not opened.
fn too_large(faces: usize) -> Option<String> {
    (faces > WHOLE_FACES).then(|| {
        format!(
            "The level has {faces} faces, and a page opens {WHOLE_FACES} together. Click the part to edit: \
             it opens alone. h2studio opens the whole level"
        )
    })
}

impl App {
    /// Why structure `tag` does not open whole in a page, by the triangles
    /// the picker read.
    pub(super) fn whole_refusal(&self, tag: TagId) -> Option<String> {
        let geoms = self.areas.cached_geoms()?;
        too_large(geoms.iter().filter(|g| g.target.tag == tag).map(|g| g.tris.len()).sum())
    }

    /// Forget what was open of the level's geometry, with its edits: another
    /// level is read, or none. The switch that lets a save write it stays.
    pub(super) fn forget_geometry(&mut self) {
        self.areas = Default::default();
        self.bsp = Default::default();
        self.surgery = Default::default();
        self.reads = Default::default();
        self.modeling.forget();
    }

    /// Done and Escape: back to Select. The open areas and their edits stay.
    pub fn leave_geometry(&mut self) {
        if self.areas.mode == AreaMode::Geometry {
            self.run_area(AreaAction::Mode(AreaMode::Objects));
        }
    }

    /// Save the geometry's edits. The disc's worker has the whole map and
    /// makes the patch; [`Self::geometry_patched`] puts it in Unsorted.
    pub(super) fn save_bsp(&mut self) -> Result<(), String> {
        self.bsp_save_ready()?;
        if let Some(what) = &self.start.reading {
            return Err(format!("{what} is being read: save again after it"));
        }
        let map = self.session.map_name().ok_or("no level is open")?.to_owned();
        let changes = self.session.carry_geometry(self.geometry_changes()).map_err(|e| e.to_string())?;
        let text = format!("{map} level geometry");
        self.info(format!("Making the patch of {map}'s geometry"));
        self.start.reading = Some(format!("the patch of {map}'s geometry"));
        self.start.ask(Ask::Patch { text, changes });
        Ok(())
    }

    /// The worker's answer for the map `file`: the SHA-256 of the map and
    /// the patch, or why there is none.
    pub(crate) fn geometry_patched(&mut self, file: &str, got: Result<(String, Vec<u8>), String>) {
        let map = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
        let put = got.and_then(|(sum, patch)| {
            let sum = sum.parse().map_err(|_| "the patch names no map".to_owned())?;
            let data = self.data_root();
            package_doc::ensure_unsorted(&data).map_err(|e| e.to_string())?;
            let put = package_doc::put_map_patch(&data, super::patch_store::SCRATCH, map, sum, &patch).map_err(|e| e.to_string())?;
            Ok((put.patch, patch.len()))
        });
        match put {
            Ok((file, bytes)) => self.info(format!(
                "Saved the level's geometry in {}: {file} ({bytes} bytes), kept by this browser. The level opens with it from now on, and File > Save patched copy makes a map with it",
                super::patch_store::SCRATCH_LABEL
            )),
            Err(why) => self.error(format!("The level's geometry was not saved: {why}")),
        }
    }

    /// The package whose saved geometry the open level is shown with.
    pub fn laid_geometry(&self) -> Option<&str> {
        self.start.laid.then_some(super::patch_store::SCRATCH)
    }

    /// The geometry that was saved of the map `file`, which the worker lays
    /// over the disc's own as it opens. One that does not read is said.
    pub(crate) fn saved_geometry(&mut self, file: &str) -> Option<Lay> {
        let map = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
        match package_doc::kept_map_patch(&self.data_root(), super::patch_store::SCRATCH, map) {
            Ok(kept) => kept.map(|(sum, patch)| Lay { sha256: sum.to_string(), patch }),
            Err(e) => {
                self.error(format!("The geometry you saved for {map} does not read, so the level opens as the disc has it: {e}"));
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_level_opens_whole_up_to_what_a_page_holds() {
        assert_eq!(too_large(WHOLE_FACES), None);
        assert!(too_large(WHOLE_FACES + 1).unwrap().contains("200001 faces"));
    }
}
