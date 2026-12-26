//! What the places the editor has been are called (docs/apps/studio/frame.md,
//! "The chain"), in Back's list and the tag's header.

use super::frame::{Link, NodeType, display_name};
use super::graph::Address;

/// What a level's own scenario or structure BSP is called in the chain: they
/// are named for the level, so the row says what they are (`ascension ›
/// Level geometry`) and adds no type word.
pub fn own_name(link: &Link, here: Option<&str>) -> Option<&'static str> {
    let Address::Tag { key, .. } = &link.address else {
        return None;
    };
    if here.is_none() || here != Some(display_name(&link.address, here).as_str()) {
        return None;
    }
    match &key.group.0 {
        b"sbsp" => Some("Level geometry"),
        b"scnr" => Some("Scenario"),
        _ => None,
    }
}

/// What kind of thing a place is (`Bitmap`).
pub fn kind_word(address: &Address) -> &'static str {
    NodeType::of(address).name
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::frame::Scope;

    fn link(address: &str, scope: Scope) -> Link {
        Link { address: Address::parse(address).unwrap(), lens: "primary".into(), selection: None, scope }
    }

    fn level(map: &str) -> Scope {
        Scope::Level(map.into())
    }

    #[test]
    fn a_levels_own_structure_and_scenario_are_named_for_what_they_are() {
        let links = [
            link("tag:scnr:levels\\a\\a", level("a")),
            link("tag:sbsp:levels\\a\\a", level("a")),
            link("tag:bitm:objects\\a", level("a")),
        ];
        assert_eq!(own_name(&links[1], Some("a")), Some("Level geometry"));
        assert_eq!(own_name(&links[2], Some("a")), None);
    }

    #[test]
    fn a_link_says_its_kind() {
        assert_eq!(kind_word(&link("tag:bitm:objects\\a", level("a")).address), "Bitmap");
    }
}
