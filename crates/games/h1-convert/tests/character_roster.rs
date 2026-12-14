//! The campaign cast in the shipped Halo 1 sandbox and the source of its units.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::BufReader;

use h1_map::disc::{CAMPAIGN_LEVELS, Disc};
use map::FourCC;
use serde::Deserialize;
use serde_yaml_ng::Value;

#[derive(Deserialize)]
struct Roster {
    characters: BTreeMap<String, Value>,
}

fn halo1() -> Roster {
    serde_yaml_ng::from_str(include_str!(
        "../../../../content/halo1/sandboxes/halo1.sandbox.yaml"
    ))
    .unwrap()
}

#[test]
fn every_campaign_role_has_a_distinct_unit() {
    let source: Roster = serde_yaml_ng::from_str(include_str!(
        "../../../../content/core/sandboxes/halo2.sandbox.yaml"
    ))
    .unwrap();
    let target = halo1();
    let mut units = BTreeSet::new();
    for role in source.characters.keys() {
        let row = &target.characters[role];
        let path = row["biped"]
            .as_str()
            .unwrap_or_else(|| panic!("{role}: {row:?}"));
        assert!(path.starts_with(h1_store::key::PREFIX), "{role}: {path}");
        assert!(units.insert(path), "{role} reuses {path}");
        if matches!(role.as_str(), "brute" | "bugger") {
            assert_eq!(path, format!(r"halo1\characters\{role}\{role}"));
            assert_eq!(row["keep_if_missing"].as_bool(), Some(true));
        } else {
            assert!(row.get("keep_if_missing").is_none());
        }
    }
}

#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO)"]
fn native_units_use_import_keys_from_the_campaign_disc() {
    let path = std::env::var("H1_ISO").expect("set H1_ISO");
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(path).unwrap())).unwrap();
    let disc = Disc::open(&mut iso).unwrap();
    let mut units = BTreeSet::new();
    for level in CAMPAIGN_LEVELS {
        let map = disc.read_map(&mut iso, level).unwrap();
        for tag in map
            .tags()
            .iter()
            .filter(|t| t.group == h1_map::Group::new(b"bipd"))
        {
            units.insert(
                h1_store::key::key(FourCC(*b"bipd"), &tag.name)
                    .unwrap()
                    .path,
            );
        }
    }
    for (role, row) in halo1().characters {
        if matches!(role.as_str(), "brute" | "bugger") {
            continue;
        }
        let path = row["biped"].as_str().unwrap();
        assert!(units.contains(path), "{role}: no campaign biped {path}");
    }
}
