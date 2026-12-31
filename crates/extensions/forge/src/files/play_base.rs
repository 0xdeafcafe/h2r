//! Which map an edited play copy stands for. ick starts the game on a copy
//! with the open level's edits in it, whose bytes hash to no installed map.
//! Beside the copy it writes the map and hash the copy was made from, and a
//! Forge session over the copy takes them as its base: the variant ick hands
//! over opens, and one saved there opens on the map without the edits
//! (docs/extensions/forge/forge-map-variants.md).

use std::path::Path;

use forge_doc::{MapRef, Sha256};

const FILE: &str = "studio-forge-base.json";

pub fn write(dir: &Path, base: &MapRef) -> std::io::Result<()> {
    std::fs::write(dir.join(FILE), serde_json::to_vec(base)?)
}

/// The hash `map` had before ick's edits, or `None` when `dir` holds no copy
/// of it.
pub fn read(dir: &Path, map: &str) -> Option<Sha256> {
    let base: MapRef = serde_json::from_slice(&std::fs::read(dir.join(FILE)).ok()?).ok()?;
    base.map.eq_ignore_ascii_case(map).then_some(base.sha256)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copys_base_is_read_for_its_own_map_alone() {
        let dir = std::env::temp_dir().join(format!("h2-play-base-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(read(&dir, "castle"), None, "an unmarked folder");
        let base = MapRef { map: "Castle".into(), sha256: Sha256::of(b"castle as installed") };
        write(&dir, &base).unwrap();
        assert_eq!(read(&dir, "castle"), Some(base.sha256));
        assert_eq!(read(&dir, "keep"), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
