//! The level geometry that packages keep of a map as a `map-patch` item
//! (docs/apps/studio/bsp-editing.md, "Saving"), and which of it is shown.
//! Both builds of the editor ask this one: `h2studio` as it reads a level
//! (`app/loading.rs`), the browser as it asks for a map
//! (`app/browser/geometry.rs`).

use super::App;
use super::package_doc;
use super::patch_store::package_label;

/// The geometry of a map that is shown, and the package it is from.
pub(super) struct SavedGeometry {
    pub(super) package: String,
    /// The map it was made for.
    pub(super) sum: content_hash::Sha256,
    pub(super) patch: Vec<u8>,
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The geometry that a package keeps of the map `name`: the package a
    /// save goes to before the others that are on. One that is not shown,
    /// or does not read, is said.
    pub(super) fn kept_geometry(&mut self, name: &str) -> Option<SavedGeometry> {
        let first = self.patch_package(None);
        let mut from = self.stack_packages();
        from.reverse();
        from.retain(|p| *p != first);
        from.insert(0, first);
        let mut out: Option<SavedGeometry> = None;
        for (package, kept) in package_doc::kept_map_patches(&self.data_root(), &from, name) {
            let label = package_label(&package).to_owned();
            let (sum, patch) = match kept {
                Ok(kept) => kept,
                Err(why) => {
                    self.notice(format!("{name}: the geometry saved in {label} does not read: {why}"));
                    continue;
                }
            };
            match &out {
                None => out = Some(SavedGeometry { package, sum, patch }),
                Some(shown) => {
                    let shown = package_label(&shown.package).to_owned();
                    self.notice(format!("{name}: {label} has geometry of it too, and only {shown}'s is shown"));
                }
            }
        }
        out
    }
}
