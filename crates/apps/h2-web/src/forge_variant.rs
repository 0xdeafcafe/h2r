//! A Forge variant built into the map it is of, for the game in Studio's page
//! (docs/apps/studio-web/web-play.md, "A Forge map").

use scenario_edit::MapSource;

/// The game type the game in the page starts with (`crates/apps/web-runtime`):
/// Slayer, by its place among the engines. A thing that is there in other
/// kinds of game alone is left out.
const SLAYER: i32 = 2;

/// The map `variant` is of, with the variant in it. `lookup` has the disc's
/// maps by name.
pub fn build(variant: &str, lookup: impl FnMut(&str) -> Option<MapSource>) -> Result<Vec<u8>, String> {
    let doc = forge_build::read_document(variant.as_bytes()).map_err(|e| e.to_string())?;
    let built = forge_build::build_for(&doc, Some(SLAYER), lookup).map_err(|e| e.to_string())?;
    Ok(built.map_bytes().to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_no_variant_is_refused() {
        assert!(build("{}", |_| None).is_err());
    }
}
