//! The breadcrumb's view model (docs/apps/studio/frame.md, "The chain"):
//! which links the chain row draws after the chip, and which carry a kind
//! word. The row only draws what [`shown`] answers.

use super::frame::{Link, NodeType, Scope, display_name};
use super::graph::Address;

/// One thing the row draws after the chip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Crumb {
    /// The `…` menu: the links it holds, oldest first, by chain index.
    Hidden(Vec<usize>),
    /// A link; `kind_word` when its name equals the one before it.
    Link { index: usize, kind_word: bool },
}

/// The open level's scenario as the chain's first link: it is the chip.
pub fn is_level_scenario(link: &Link) -> bool {
    matches!(&link.address, Address::Tag { key, .. } if key.group.0 == *b"scnr") && matches!(link.scope, Scope::Level(_))
}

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

/// The word a crumb carries after an equal name (`Bitmap`).
pub fn kind_word(address: &Address) -> &'static str {
    NodeType::of(address).name
}

/// What the row draws: the links from the first to the cursor (links past
/// it are not drawn), without the level's scenario (the chip). More than
/// `max` collapse: the oldest into one `Hidden`, then the last `max - 1`
/// links, so the parent and the current one stay. `here` is the open
/// level's name.
pub fn shown(links: &[Link], cursor: Option<usize>, here: Option<&str>, max: usize) -> Vec<Crumb> {
    let Some(cursor) = cursor.filter(|c| *c < links.len()) else {
        return Vec::new();
    };
    let max = max.max(2);
    let skip = usize::from(here.is_some() && links.first().is_some_and(is_level_scenario));
    let names: Vec<String> = links.iter().map(|l| display_name(&l.address, here)).collect();
    let word = |i: usize| {
        let before = if i > skip { Some(names[i - 1].as_str()) } else { here };
        own_name(&links[i], here).is_none() && before == Some(names[i].as_str())
    };
    let visible: Vec<usize> = (skip..=cursor).collect();
    let tail = |from: usize| visible[from..].iter().map(|&index| Crumb::Link { index, kind_word: word(index) });
    if visible.len() <= max {
        return tail(0).collect();
    }
    let hidden = visible.len() - (max - 1);
    let mut out = vec![Crumb::Hidden(visible[..hidden].to_vec())];
    out.extend(tail(hidden));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(address: &str, scope: Scope) -> Link {
        Link { address: Address::parse(address).unwrap(), lens: "primary".into(), selection: None, scope }
    }

    fn level(map: &str) -> Scope {
        Scope::Level(map.into())
    }

    fn at(index: usize, kind_word: bool) -> Crumb {
        Crumb::Link { index, kind_word }
    }

    #[test]
    fn the_ascension_chain_collapses_to_hidden_parent_current() {
        let links = [
            link("tag:scnr:levels\\ascension\\ascension", level("ascension")),
            link("tag:hlmt:objects\\africa_explosion", level("ascension")),
            link("tag:bitm:objects\\ascension", level("ascension")),
            link("tag:mode:objects\\ascension", level("ascension")),
            link("tag:hlmt:objects\\masterchief", level("ascension")),
            link("tag:unic:ui\\extras_enabled_dialog", level("ascension")),
        ];
        let row = shown(&links, Some(5), Some("ascension"), 3);
        assert_eq!(row, [Crumb::Hidden(vec![1, 2, 3]), at(4, false), at(5, false)]);
        // Walked back: the links past the cursor are not drawn.
        assert_eq!(shown(&links, Some(2), Some("ascension"), 3), [at(1, false), at(2, false)]);
        // At Here nothing follows the chip.
        assert!(shown(&links, None, Some("ascension"), 3).is_empty());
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
        assert_eq!(shown(&links, Some(1), Some("a"), 3), [at(1, false)]);
    }

    #[test]
    fn equal_names_carry_a_kind_word() {
        let links = [
            link("tag:weap:objects\\weapons\\battle_rifle\\battle_rifle", Scope::Everywhere),
            link("tag:hlmt:objects\\weapons\\battle_rifle\\battle_rifle", Scope::Everywhere),
            link("tag:bitm:objects\\weapons\\battle_rifle\\battle_rifle_ejection_port", Scope::Everywhere),
            link("tag:bitm:objects\\weapons\\battle_rifle\\bitmaps\\battle_rifle", Scope::Everywhere),
        ];
        assert_eq!(shown(&links, Some(1), None, 3), [at(0, false), at(1, true)]);
        assert_eq!(shown(&links, Some(3), None, 3), [Crumb::Hidden(vec![0, 1]), at(2, false), at(3, false)]);
    }

    #[test]
    fn the_first_link_after_the_chip_repeats_its_name_with_a_kind_word() {
        let links = [
            link("tag:scnr:levels\\a\\a", level("a")),
            link("tag:bitm:objects\\a", level("a")),
        ];
        assert_eq!(shown(&links, Some(1), Some("a"), 3), [at(1, true)]);
        assert_eq!(kind_word(&links[1].address), "Bitmap");
    }
}
