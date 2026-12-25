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
