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

    /// Whether a mesh of the level or of a model has edits that no package
    /// has.
    pub(crate) fn meshes_unsaved(&self) -> bool {
        self.session.is_geometry_dirty() || self.own_shapes_unsaved()
    }

    /// Done and Escape: back to Select. The open areas and their edits stay.
    pub fn leave_geometry(&mut self) {
        if self.areas.mode == AreaMode::Geometry {
            self.run_area(AreaAction::Mode(AreaMode::Objects));
        }
    }

    /// Save the geometry's edits. The disc's worker has the whole map and
    /// makes the patch; [`Self::geometry_patched`] puts it in the package
    /// saves go to.
    pub(super) fn save_bsp(&mut self) -> Result<(), String> {
        self.bsp_save_ready()?;
        if let Some(what) = &self.start.reading {
            return Err(format!("{what} is being read: save again after it"));
        }
        let map = self.session.map_name().ok_or("no level is open")?.to_owned();
        let sent = self.geometry_changes();
        let changes = self.session.carry_geometry(sent.clone()).map_err(|e| e.to_string())?;
        self.geometry_sent = Some((self.level, sent));
        let text = format!("{map} level geometry");
        self.info(format!("Making the patch of {map}'s geometry"));
        self.start.reading = Some(format!("the patch of {map}'s geometry"));
        self.start.ask(Ask::Patch { text, changes });
        Ok(())
    }

    /// Whether the level's geometry is another than the package's. One that
    /// only a patched copy has counts too.
    pub(crate) fn geometry_unsaved(&self) -> bool {
        self.session.is_geometry_dirty()
            || self.session.scenario().is_some_and(|s| {
                let now = s.geometry_changes();
                *now != Default::default() && !self.geometry_in.as_ref().is_some_and(|(level, has)| *level == self.level && has == now)
            })
    }

    /// The worker's answer for the map `file`: the SHA-256 of the map and
    /// the patch, or why there is none.
    pub(crate) fn geometry_patched(&mut self, file: &str, got: Result<(String, Vec<u8>), String>) {
        let map = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
        let sent = self.geometry_sent.take();
        let put = got.and_then(|(sum, patch)| {
            let sum = sum.parse().map_err(|_| "the patch names no map".to_owned())?;
            let package = self.save_package(None)?;
            let put = package_doc::put_map_patch(&self.data_root(), &package, map, sum, &patch).map_err(|e| e.to_string())?;
            self.packages_changed();
            Ok((package, put.patch, patch.len()))
        });
        match put {
            Ok((package, file, bytes)) => {
                if let Some((level, sent)) = sent.filter(|(level, _)| *level == self.level) {
                    self.geometry_in = Some((level, sent.clone()));
                    self.session.mark_geometry_saved(sent);
                }
                let package = self.package_name(&package);
                self.info(format!(
                    "Saved the level's geometry in {package}: {file} ({bytes} bytes), kept by this browser. The level opens with it from now on, and File > Save patched copy makes a map with it"
                ));
            }
            Err(why) => self.error(format!("The level's geometry was not saved: {why}")),
        }
    }

    /// The package whose saved geometry the open level is shown with.
    pub fn laid_geometry(&self) -> Option<&str> {
        self.laid_from.as_deref().filter(|_| self.start.laid)
    }

    /// The download reads the newest kept walls without changing the open view.
    pub(crate) fn geometry_for_export(&mut self, file: &str) -> Option<Lay> {
        let map = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
        let kept = self.kept_geometry(map)?;
        Some(Lay { sha256: kept.sum.to_string(), patch: kept.patch })
    }

    /// The geometry that was saved of the map `file`, which the worker lays
    /// over the disc's own as it opens.
    pub(crate) fn saved_geometry(&mut self, file: &str) -> Option<Lay> {
        let map = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
        let kept = self.kept_geometry(map)?;
        self.laid_from = Some(kept.package);
        Some(Lay { sha256: kept.sum.to_string(), patch: kept.patch })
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
