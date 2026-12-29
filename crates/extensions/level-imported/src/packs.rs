//! What an import wrote beside a level's map, found by the BSP it was
//! written for.

use std::path::Path;

use level_packs::imported_structure;
use level_packs::lightmap_bundle::{self as lightmap, Basis, Bundle};
use level_packs::{texture_pack, water_pack};

/// The BSP an import's files are looked up for. A cache slot can serve a
/// renamed map, so the index and the checksum pick the files; the name is for
/// the log.
#[derive(Clone, Copy, Debug)]
pub struct Structure<'a> {
    pub map: &'a str,
    pub bsp: u16,
    pub checksum: u32,
}

impl Structure<'_> {
    /// The level's own lightmaps, written by the importer. A bake of ours is
    /// never taken for them.
    pub fn light(&self, data: &Path) -> Option<Bundle> {
        let found = lightmap::of_structure(data, self.bsp, self.checksum, Basis::Halo3);
        if found.is_empty() {
            return None;
        }
        let read = |path: &Path| match Bundle::read(path) {
            Ok(b) => Some(b),
            Err(e) => {
                logging::info!(target: "native_world", "{}: {e}", path.display());
                None
            }
        };
        let own = found.iter().filter(|(_, m)| m.is_import()).find_map(|(path, _)| read(path.as_path()));
        let Some(bundle) = &own else {
            logging::info!(target: "native_world", "{} BSP {}: no halo 3 import bundle for structure {:#010x}; Retail draws halo 3 materials in white light", self.map, self.bsp, self.checksum);
            return None;
        };
        logging::info!(target: "native_world", "{} BSP {}: halo 3 lighting from the import (tier {})", self.map, self.bsp, bundle.manifest.tier);
        match &bundle.manifest.exposure {
            Some(e) => logging::info!(target: "native_world", "{} BSP {}: camera exposure {e:?}, {:?}", self.map, self.bsp, h3_render::world::Camera::of(Some(bundle))),
            None => logging::info!(target: "native_world", "{} BSP {}: the bundle carries no camera exposure (the scenario's passes on, or an import before it was read); halo 3 materials draw at exposure {}", self.map, self.bsp, h3_render::world::EXPOSURE),
        }
        own
    }

    /// The BSP's texture pack: the first `<data>/materials/*-bsp<index>/textures.h2tp`
    /// that names its structure, as the import writes them, its pixels read
    /// from the store's raw files (docs/games/h3/materials.md, "The texture
    /// pack"). Only the index of a pack for another structure is read. `None`,
    /// logged, when there is none: the materials draw their family's default
    /// maps.
    pub fn textures(&self, data: &Path) -> Option<texture_pack::Pack> {
        let found = imported_structure::textures(data, self.bsp, self.checksum, None, |path, error| {
            logging::info!(target: "native_world", "{}: {error}", path.display());
        });
        let Some((path, pack)) = found else {
            logging::info!(target: "native_world", "{} BSP {}: no halo 3 texture pack for structure {:#010x} under {}; halo 3 materials draw their default maps", self.map, self.bsp, self.checksum, data.join(texture_pack::DIRECTORY).display());
            return None;
        };
        logging::info!(target: "native_world", "{} BSP {}: halo 3 maps from {} ({} maps)", self.map, self.bsp, path.display(), pack.textures.len());
        Some(pack)
    }

    /// The BSP's water pack: the first `<data>/materials/*-bsp<index>/water.h2wp`
    /// that names its structure (docs/engine/native-render/water.md, "The
    /// water pack"). `None` when there is none (a BSP with no water); one that
    /// does not read is logged.
    pub fn water(&self, data: &Path) -> Option<water_pack::Pack> {
        let (path, pack) = imported_structure::water(data, self.bsp, self.checksum, |path, error| {
            logging::info!(target: "native_world", "{}: {error}", path.display());
        })?;
        logging::info!(target: "native_world", "{} BSP {}: water from {} ({} looks, {} surfaces)", self.map, self.bsp, path.display(), pack.looks.len(), pack.surfaces.len());
        Some(pack)
    }
}
