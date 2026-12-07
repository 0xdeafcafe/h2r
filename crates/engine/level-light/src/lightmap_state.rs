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
    let hash = recipe::state_hash(&recipe::StateInputs {
        recipe: &resolved.recipe,
        map_checksum,
        structure_checksum,
        lights: &lights,
        version: recipe::BAKE_VERSION,
    });
    (Ok(hash), Some(resolved.recipe))
}
