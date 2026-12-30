//! Sidecar packs for an imported BSP. A cache slot can serve a renamed map,
//! so the structure checksum and BSP index pick the packs, not the map name.

use std::{
    collections::BTreeSet,
    fmt::Display,
    path::{Path, PathBuf},
};

use hostfs::PathExt as _;

use crate::{texture_pack, water_pack};

fn candidates(root: &Path, bsp: u16, file: &str) -> Vec<PathBuf> {
    let suffix = format!("-bsp{bsp}");
    let mut paths: Vec<_> = hostfs::read_dir(root.join(texture_pack::DIRECTORY))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().ends_with(&suffix))
        .map(|entry| entry.path().join(file))
        .filter(|path| path.fs_is_file())
        .collect();
    paths.sort();
    paths
}

/// The first readable water pack for this exact structure.
pub fn water(
    root: &Path,
    bsp: u16,
    checksum: u32,
    mut rejected: impl FnMut(&Path, &dyn Display),
) -> Option<(PathBuf, water_pack::Pack)> {
    candidates(root, bsp, water_pack::FILE)
        .into_iter()
        .find_map(|path| match water_pack::Pack::read(&path) {
            Ok(pack) if pack.structure_checksum == checksum => Some((path, pack)),
            Ok(_) => None,
            Err(error) => {
                rejected(&path, &error);
                None
            }
        })
}

/// Whether an import wrote the packs of this exact structure. It always
/// writes a texture pack, and a water pack only where there is water.
pub fn is_written(root: &Path, bsp: u16, checksum: u32) -> bool {
    candidates(root, bsp, texture_pack::FILE)
        .iter()
        .any(|path| texture_pack::Index::open(path).is_ok_and(|index| index.structure_checksum() == checksum))
}

/// The first readable texture pack for this exact structure. A CPU reader
/// can select only the pixel data it uses while keeping the same pack order
/// and checking the other entries' raw files.
pub fn textures(
    root: &Path,
    bsp: u16,
    checksum: u32,
    keys: Option<&BTreeSet<u64>>,
    mut rejected: impl FnMut(&Path, &dyn Display),
) -> Option<(PathBuf, texture_pack::Pack)> {
    candidates(root, bsp, texture_pack::FILE)
        .into_iter()
        .find_map(
            |path| match texture_pack::Pack::read_structure(&path, checksum, keys) {
                Ok(Some(pack)) => Some((path, pack)),
                Ok(None) => None,
                Err(error) => {
                    rejected(&path, &error);
                    None
                }
            },
        )
}

/// The textures of all of a level's structures in one pack, each once: the
/// first readable pack of each (its index, its checksum). None when no
/// structure has one.
pub fn textures_of_all(
    root: &Path,
    structures: &[(u16, u32)],
    mut rejected: impl FnMut(&Path, &dyn Display),
) -> Option<texture_pack::Pack> {
    let (_, first) = *structures.first()?;
    let mut all = texture_pack::Pack { structure_checksum: first, textures: Vec::new() };
    let mut found = false;
    for &(bsp, checksum) in structures {
        found |= candidates(root, bsp, texture_pack::FILE).into_iter().any(|path| {
            all.join_structure(&path, checksum).unwrap_or_else(|error| {
                rejected(&path, &error);
                false
            })
        });
    }
    found.then_some(all)
}
