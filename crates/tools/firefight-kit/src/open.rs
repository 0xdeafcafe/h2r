//! A point-only kit on a locally assembled multiplayer scenario. The
//! scenario already owns the configured unit and all of its dependencies.
use super::{Config, Dropship, EliteRows, Labels, Mode, ai, build_with_elite};
use anyhow::{Context, Result, ensure};
use h1_campaign::ai::h2::{Character, ScenarioAi};
use map::{CacheType, FourCC, Map, TagQuery};
use std::io::Cursor;
use tags::geometry::TagView;

pub use super::ai::ELITE_UNIT;

const SLOTS: usize = firefight::director::SQUAD_SLOTS;

/// No donor packages, carriers, waves or map-library registration. Use the
/// same installed class properties and fit checks as the built-in kit.
pub fn build(base: &[u8], name: &str, unit_path: &str, rows: &EliteRows) -> Result<Vec<u8>> {
    let config = Config {
        dropship: Dropship::None,
        no_pods: true,
        ..Config::default()
    };
    let built = build_with_elite(
        base,
        name,
        Mode::Open,
        &config,
        &Labels::default(),
        None,
        ai::Elite { rows, unit_path },
    )?;
    ensure!(
        built.cut.is_empty() && built.problems.is_empty(),
        "open kit failed to fit the scenario"
    );
    Ok(built.bytes)
}

/// Check the actual served file after all map packing, including on cache
/// hits. A recognized slot alone suffices to activate multiplayer AI.
pub fn validate(bytes: &[u8], name: &str, unit_path: &str) -> Result<()> {
    let mut map = Map::from_reader(Cursor::new(bytes))?;
    ensure!(
        map.header().cache_type == CacheType::Multiplayer
            && map.header().name.eq_ignore_ascii_case(name),
        "wrong Open kit map, expected {name}"
    );
    let unit = map
        .tag(TagQuery::NameInGroup(unit_path, FourCC(*b"bipd")))?
        .id;
    map.validate_checksum()?;
    let tag = map.tag(TagQuery::NameInGroup(ai::ELITE_PATH, FourCC(*b"char")))?;
    let (class, address) = (
        tag.id,
        tag.location.context("Open class has no data")?.address,
    );
    let payload = map.read_tag_bytes(class)?;
    let view = TagView::new(&payload, address);
    let character = Character::read(&view)?;
    ensure!(character.unit == unit, "Open class unit mismatch");
    // The local class has no parent to inherit missing properties from.
    let def = tags::defs::Defs::builtin()
        .group(FourCC(*b"char"))
        .context("missing class definition")?;
    let root = view.at(0, def.size as usize)?;
    for &property in ai::character::PROPERTY_ROWS {
        let field = def.field(property).context("missing class field")?;
        let row = def
            .child(property)
            .context("missing class row definition")?;
        ensure!(
            view.block(root, field.offset as usize, row.size as usize)?
                .len()
                == 1,
            "Open class has no unique {property} row"
        );
    }
    let records = ScenarioAi::read_map(&mut map)?;
    ensure!(
        records.zones.is_empty()
            && records.orders.is_empty()
            && records.character_palette == [class]
            && records.squads.len() == SLOTS + 1,
        "expected the Open slot bank and one installed class"
    );
    let park = records.squads[0]
        .starting_locations
        .first()
        .context("missing Open park")?
        .position;
    for (i, squad) in records.squads.iter().enumerate() {
        let expected = if i < SLOTS {
            format!("ff_slot_{i:02}")
        } else {
            format!("{}elite", ai::CLASS_PREFIX)
        };
        ensure!(
            squad.name == expected
                && squad.character == if i < SLOTS { -1 } else { 0 }
                && squad.team == u16::from(firefight::Faction::Covenant.team())
                && squad.normal_count == 0
                && squad.insane_count == 0
                && squad.initial_zone == -1
                && squad.initial_order == -1
                && squad.starting_locations.len() == ai::OPEN_STARTS
                && squad
                    .starting_locations
                    .iter()
                    .all(|p| p.reference_frame == -1
                        && p.position == park
                        && p.facing == [0.0; 2]
                        && p.position.iter().all(|x| x.is_finite())),
            "invalid Open record {expected}"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit;

    #[test]
    fn only_a_complete_matching_point_kit_is_accepted() {
        let base = testkit::court();
        let rows = testkit::elite_rows();
        let unit = ai::Elite::from(&rows).unit_path;
        let built = build(&base, testkit::NAME, unit, &rows).unwrap();
        validate(&built, testkit::NAME, unit).unwrap();
        assert!(validate(&base, testkit::NAME, unit).is_err());
        assert!(validate(&built, "another", unit).is_err());
        assert!(validate(&built, testkit::NAME, "missing").is_err());
        let mut damaged = built;
        let slot = damaged
            .windows(10)
            .position(|s| s == b"ff_slot_07")
            .unwrap();
        damaged[slot + 9] = b'6';
        assert!(validate(&damaged, testkit::NAME, unit).is_err());
    }
}
