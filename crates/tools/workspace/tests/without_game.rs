//! A program built without the feature `game` refuses an item only the
//! game's code can build, by name, and never builds a map without it:
//! `cargo xtask test -p workspace --no-default-features --test without_game`.
#![cfg(not(feature = "game"))]

use std::collections::{BTreeMap, BTreeSet};

use content::package::MapScope;
use workspace::{Loaded, Target, build_map_settled, check_package};

const WHY: &str = "built without the game's own code, so it cannot build a `skin` item";

fn skin() -> Loaded {
    let manifest = "[package]\nformat = 1\nid = \"arrows\"\nname = \"Arrows\"\nfeatures = [\"menus\"]\n\n\
                    [[item]]\nkind = \"skin\"\nsource = \"skins/wide.yaml\"\nmaps = [\"mainmenu\"]\n";
    let files: BTreeMap<String, Vec<u8>> = [
        ("package.toml".to_owned(), manifest.as_bytes().to_vec()),
        ("skins/wide.yaml".to_owned(), b"from: ui\\a\n".to_vec()),
    ]
    .into();
    Loaded::from_files("arrows", &files).unwrap()
}

#[test]
fn a_check_names_the_item_and_what_is_missing() {
    let found = check_package(&skin());
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].what.contains(WHY), "{found:?}");
}

/// The package may be left off for a map it conflicts with. Not here: the
/// build stops before it reads the map.
#[test]
fn a_build_that_may_leave_a_package_off_stops_on_it() {
    let target = |name| Target { name, scope: MapScope::Mainmenu };
    let build = |name| build_map_settled(&b"no map"[..], &[skin()], &target(name), &BTreeSet::new(), None).unwrap_err();
    let why = build("mainmenu");
    assert!(why.contains("arrows: skins/wide.yaml") && why.contains(WHY), "{why}");
    let other = build("lockout");
    assert!(!other.contains(WHY), "{other}");
}
