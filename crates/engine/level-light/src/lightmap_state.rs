//! The loaded BSP's state hash, the half of the lightmap record that needs
//! no game: [`expected_state`] takes the recipe of every `lightmap` item that
//! takes the map, over `content/lighting` and the user's packages, and the
//! scenario's skies and light fixtures as the loaded map holds them
//! (docs/engine/native-render/lighting/gpu-lightmaps.md, "Install"). The
//! game's record of what each BSP took is `game-render`'s `lightmap_state`.
use std::io::{Read, Seek};
use std::path::Path;

use content_hash::Sha256;
use level_packs::lightmap_recipe::{self as recipe, Recipe};

/// The BSP's state hash as the loaded map holds it, and the recipe it was
/// taken over: the recipe of `map` over `content/lighting` (under
/// `checkout`) and the packages under `data_root`, the scenario's skies and light fixtures, the checksums and the
/// bake's version. Recipe problems are logged once and skipped.
pub fn expected_state<R: Read + Seek>(
    map: &mut map::Map<R>,
    name: &str,
    structure_checksum: u32,
    map_checksum: u32,
    checkout: &Path,
    data_root: Option<&Path>,
) -> (Result<Sha256, String>, Option<Recipe>) {
    let stack = match data_root {
        Some(root) => recipe::stack(checkout, root),
        None => vec![checkout.join(recipe::BUILT_IN)],
    };
    let resolved = recipe::resolve(&stack, name);
    for problem in &resolved.problems {
        logging::gap!((), "lightmap recipe: {problem}; the item is skipped");
    }
    let lights = match tags::bake_lights::read(map) {
        Ok(l) => l,
        Err(e) => return (Err(format!("the skies and light fixtures do not read ({e})")), Some(resolved.recipe)),
    };
    let map_checksum = native_checksum(data_root, name, map_checksum);
    let hash = state_of(&resolved.recipe, map_checksum, structure_checksum, &lights);
    (Ok(hash), Some(resolved.recipe))
}

/// The map checksum a bundle is named by (`tags::bake_lights::native_map_checksum`):
/// the native map's, not the served image's, when the data root has it.
pub fn native_checksum(data_root: Option<&Path>, name: &str, served: u32) -> u32 {
    data_root.map_or(served, |root| tags::bake_lights::native_map_checksum(root, name, served))
}

/// The state hash of a BSP, over `map_checksum` as [`native_checksum`] gave it.
fn state_of(recipe: &Recipe, map_checksum: u32, structure_checksum: u32, lights: &[(String, Vec<u8>)]) -> Sha256 {
    recipe::state_hash(&recipe::StateInputs { recipe, map_checksum, structure_checksum, lights, version: recipe::BAKE_VERSION })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A level served under a mix sandbox (its image restamped) has the state
    /// hash the bake takes of it under native.
    #[test]
    fn a_mixed_image_has_the_native_state_hash() {
        let root = std::env::temp_dir().join(format!("h2-level-light-state-{}", std::process::id()));
        let dir = root.join("tags").join("maps");
        std::fs::create_dir_all(&dir).unwrap();
        let mut header = vec![0u8; 0x800];
        header[0x2d0..0x2d4].copy_from_slice(&0xfeed_beef_u32.to_le_bytes());
        std::fs::write(dir.join("coagulation.header"), header).unwrap();
        let (recipe, lights) = (Recipe::default(), vec![("sky".to_owned(), vec![1, 2, 3])]);
        let hash = |served| state_of(&recipe, native_checksum(Some(&root), "coagulation", served), 7, &lights);
        let (native, mixed) = (hash(0xfeed_beef), hash(0x0bad_f00d));
        assert_eq!(native, mixed);
        // Without the store the image's own checksum is the identity.
        assert_ne!(state_of(&recipe, native_checksum(None, "coagulation", 0x0bad_f00d), 7, &lights), native);
        let _ = std::fs::remove_dir_all(&root);
    }
}
