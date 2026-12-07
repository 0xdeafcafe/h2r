//! Halo 3's side of the launch rebuild's import seam
//! (docs/engine/native-render/lighting/gpu-lightmaps.md, "Rebuild at
//! launch"; docs/games/h3/lighting.md, "The bundle"): which converted levels
//! are installed, whether each one's import bundles are current, and the
//! `h2 import halo3 --lightmaps-only` command that writes them again. Our
//! bake of a converted level is fitted to the import, so the rebuild
//! imports first and bakes after.
use std::ffi::OsString;
use std::path::Path;
use std::sync::Arc;

use h1_store::LevelEntry;
use h1_store::key::{Game, split_map_name};
use level_light::auto_rebake::{ImportSource, ImportState};
use level_packs::lightmap_bundle::{self as lm, Basis, Bundle, BundleError};

/// Halo 3's converted levels, as the rebuild's import source ([`register`]).
pub struct Halo3Import;

/// Registers Halo 3's import source with the launch rebuild. The app calls
/// it at startup; a second call registers nothing more.
pub fn register() {
    level_light::auto_rebake::register_import_source(Arc::new(Halo3Import));
}

impl ImportSource for Halo3Import {
    fn name(&self) -> &'static str {
        "halo3"
    }

    fn label(&self) -> &'static str {
        "Halo 3 lighting"
    }

    /// The levels of the store's `halo3/levels/`, by the name the game
    /// serves them as (`halo3_guardian`).
    fn maps(&self, data: &Path) -> Vec<String> {
        let root = data.join("tags");
        LevelEntry::list_in(Game::Halo3, &root).iter().map(|e| Game::Halo3.map_name(&e.stem)).collect()
    }

    fn state(&self, data: &Path, map: &str) -> ImportState {
        match split_map_name(map) {
            Some((Game::Halo3, stem)) => import_state(data, stem),
            _ => ImportState::Current,
        }
    }

    fn import_args(&self, map: &str, disc: &Path, data: &Path) -> Vec<OsString> {
        let stem = split_map_name(map).map_or(map, |(_, s)| s);
        ["import", "halo3", "--map", stem, "--lightmaps-only", "--data"]
            .map(OsString::from)
            .into_iter()
            .chain([data.as_os_str().to_owned(), "--disc".into(), disc.as_os_str().to_owned()])
            .collect()
    }

    /// The newest import bundle of the structure, by its state hash.
    fn import_hash(&self, data: &Path, bsp: u16, structure_checksum: u32) -> Option<content_hash::Sha256> {
        lm::of_structure(data, bsp, structure_checksum, Basis::Halo3)
            .into_iter()
            .find(|(_, m)| m.is_import())
            .map(|(_, m)| m.state_hash)
    }
}

/// Whether level `stem`'s import bundles under `data` are current: it has
/// the directory of at least one BSP (`<stem>-bsp<N>`), each holds an
/// import of basis `halo3` that reads, and none is of an older layout
/// ([`BundleError::Outdated`]). The BSP count is not known without the
/// disc, so a level missing only its last BSP's directory stands.
pub fn import_state(data: &Path, stem: &str) -> ImportState {
    let Ok(dirs) = std::fs::read_dir(data.join(lm::DIRECTORY)) else { return ImportState::Missing };
    // `<stem>-bsp`, the stem reduced as the bundle's own path reduces it.
    let first = level_packs::relight::sun_directory(stem, 0);
    let prefix = &first[..first.len() - 1];
    let mut found = false;
    for dir in dirs.flatten() {
        let name = dir.file_name().to_string_lossy().into_owned();
        let Some(n) = name.strip_prefix(prefix) else { continue };
        if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let mut imported = false;
        for f in std::fs::read_dir(dir.path()).into_iter().flatten().flatten() {
            let path = f.path();
            if !path.extension().is_some_and(|e| e == lm::EXTENSION) {
                continue;
            }
            match Bundle::read_manifest(&path) {
                Ok(m) => imported |= m.basis == Basis::Halo3 && m.is_import(),
                Err(BundleError::Outdated { .. }) => return ImportState::Missing,
                Err(_) => {}
            }
        }
        if !imported {
            return ImportState::Missing;
        }
        found = true;
    }
    if found { ImportState::Current } else { ImportState::Missing }
}

#[cfg(test)]
#[path = "rebuild_tests.rs"]
mod tests;
