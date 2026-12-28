//! A Forge variant built into the map it is of, for a round in the game in
//! Studio's page (docs/apps/studio-web/web-play.md, "A Forge map").

use scenario_edit::MapSource;

/// The engine a game type plays as, by its place among the original's
/// (`forge_doc::games::ENGINES`). The names are the game's own
/// (`page_play::GameType::name`).
fn engine(game_type: &str) -> Option<i32> {
    Some(match game_type {
        "ctf" => 1,
        "slayer" => 2,
        "oddball" => 3,
        "king" => 4,
        "juggernaut" => 7,
        "territories" => 8,
        "assault" => 9,
        _ => return None,
    })
}

/// The map `variant` is of, with the variant in it as a round of `game_type`
/// has it: a thing that is there in other kinds of game alone is left out.
/// `lookup` has the disc's maps by name.
pub fn build(variant: &str, game_type: &str, lookup: impl FnMut(&str) -> Option<MapSource>) -> Result<Vec<u8>, String> {
    let engine = engine(game_type).ok_or_else(|| format!("{game_type:?} is not a game type"))?;
    let doc = forge_build::read_document(variant.as_bytes()).map_err(|e| e.to_string())?;
    let built = forge_build::build_for(&doc, Some(engine), lookup).map_err(|e| e.to_string())?;
    Ok(built.map_bytes().to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_no_variant_or_no_game_type_is_refused() {
        assert!(build("{}", "slayer", |_| None).is_err());
        assert_eq!(build("{}", "forge", |_| None).unwrap_err(), "\"forge\" is not a game type");
    }

    #[test]
    fn every_engine_has_its_name() {
        let names = ["king", "ctf", "slayer", "oddball", "juggernaut", "territories", "assault"];
        let of: Vec<_> = names.iter().filter_map(|name| engine(name)).collect();
        assert_eq!(of, forge_doc::games::ENGINES.map(|(index, _)| index));
    }
}
