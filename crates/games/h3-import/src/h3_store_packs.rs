//! The texture packs one import writes (docs/games/h3/import.md, "Texture
//! packs share their pixels").
//!
//! A composed campaign writes one texture pack per collision slot of a
//! zone, and one per source BSP; neighbouring slots and a source pack and
//! its slot pack hold mostly the same maps. A pack is an index, and each
//! map's pixels are a raw file of the store named by their hash
//! (`level_packs::texture_pack`), so a map is on disk once however many
//! packs name it. [`PackFiles::write`] writes one pack through
//! `Pack::write` and adds what it wrote to the import's totals: every
//! map's bytes, and the bytes stored new.
//!
//! A write that fails names the pack's path and the error, and leaves no
//! temporary file. [`upgrade_all`] rewrites a store's packs of the layout
//! before the index (version 1) in place, with no map converted again.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use level_packs::texture_pack::{Pack, Wrote};

/// The texture packs one import wrote, totalled. Shared by the level
/// step's slot packs and the deferred source packs
/// ([`crate::h3_store_import`]).
#[derive(Default)]
pub struct PackFiles {
    bytes: AtomicU64,
    new: AtomicU64,
}

impl PackFiles {
    /// Writes `pack` to `path`: its new pixels to the store's raw files,
    /// then its index, making its directory. `Err` names `path` and the
    /// error.
    pub fn write(&self, pack: &Pack, path: &Path) -> Result<Wrote, String> {
        let wrote = pack.write(path).map_err(|e| format!("{}: {e}", path.display()))?;
        self.bytes.fetch_add(wrote.bytes, Ordering::Relaxed);
        self.new.fetch_add(wrote.new, Ordering::Relaxed);
        Ok(wrote)
    }

    /// The totals so far: every pack's map bytes, and the bytes stored new.
    pub fn totals(&self) -> Wrote {
        Wrote { bytes: self.bytes.load(Ordering::Relaxed), new: self.new.load(Ordering::Relaxed) }
    }
}

/// Rewrites each pack under `<data>/materials` still of version 1, which
/// held its maps' pixels itself, as an index (`texture_pack::upgrade`):
/// the maps and checksum it has, the pixels moved to the store's raw files.
/// A store imported before packs were indexes upgrades here with no map
/// converted again. Returns how many upgraded and a line per pack that
/// does not (its path and why); what the upgrades wrote adds to `files`'
/// totals.
pub fn upgrade_all(data: &Path, files: &PackFiles) -> (usize, Vec<String>) {
    use level_packs::texture_pack::{DIRECTORY, FILE, upgrade};
    let mut paths: Vec<_> = hostfs::read_dir(data.join(DIRECTORY))
        .into_iter()
        .flatten()
        .flatten()
        .map(|d| d.path().join(FILE))
        .filter(|p| hostfs::PathExt::fs_is_file(p.as_path()))
        .collect();
    paths.sort();
    let (mut upgraded, mut failed) = (0, Vec::new());
    for path in paths {
        match upgrade(&path) {
            Ok(Some(wrote)) => {
                upgraded += 1;
                files.bytes.fetch_add(wrote.bytes, Ordering::Relaxed);
                files.new.fetch_add(wrote.new, Ordering::Relaxed);
            }
            Ok(None) => {}
            Err(e) => failed.push(format!("{}: {e}", path.display())),
        }
    }
    (upgraded, failed)
}
