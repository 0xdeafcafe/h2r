//! Open kits on locally assembled multiplayer scenarios. Incursion adds
//! campaign characters and ramp orders to the generic point-placement kit.
use super::{ClassSpec, Classes, Config, Dropship, EliteRows, Labels, Mode, ai, build_with_elite};
use anyhow::{Context, Result, ensure};
use h1_campaign::ai::h2::{Character, ScenarioAi};
use map::{CacheType, FourCC, Map, TagQuery};
use std::io::Cursor;
use tags::geometry::TagView;

pub use super::ai::ELITE_UNIT;
pub(crate) mod equipment;
pub use equipment::{EQUIPMENT, Equipment, inventory};
pub use pathfind::incursion::KIT_SLOTS as CAMPAIGN_SLOTS;

/// All three classes share one campaign map, including its resource and sound tables.
/// Row zero remains reserved for the stage-one kit class and is never deployed.
pub const CAMPAIGN_DONOR: &str = ai::character::ELITE_MAP;
/// The reward is a falling physics crate, separate from a Firefight vehicle pod.
pub const SUPPLY_DONOR: &str = "05a_deltaapproach";
pub const SUPPLY_CRATE: &str = r"scenarios\objects\human\military\resupply_capsule\resupply_capsule_crate\resupply_capsule_crate";
pub const CAMPAIGN: [(&str, &str, &str, firefight::Faction); 3] = [
    (
        "marine",
        super::retail::donors::MARINE,
        r"objects\characters\marine\marine",
        firefight::Faction::Human,
    ),
    (
        "campaign_elite",
        ai::character::ELITE_TAG,
        r"objects\characters\elite\elite",
        firefight::Faction::Covenant,
    ),
    (
        "grunt",
        r"objects\characters\grunt\ai\grunt",
        r"objects\characters\grunt\grunt",
        firefight::Faction::Covenant,
    ),
];

/// Add all three campaign classes or surface the exact fit or donor failure.
pub fn build_campaign(
    base: &[u8],
    name: &str,
    rows: &EliteRows,
    tree: &std::path::Path,
) -> Result<Vec<u8>> {
    let classes = Classes {
        tree,
        donors: vec![CAMPAIGN_DONOR],
        cut_to_fit: false,
        specs: CAMPAIGN
            .iter()
            .map(|&(name, path, _, faction)| ClassSpec {
                name: name.into(),
                path: path.into(),
                donor: 0,
                faction,
            })
            .collect(),
    };
    build_open(base, name, ELITE_UNIT, rows, Some(&classes))
}

/// No donor packages, carriers, waves or map-library registration. Use the
/// same installed class properties and fit checks as the built-in kit.
pub fn build(base: &[u8], name: &str, unit_path: &str, rows: &EliteRows) -> Result<Vec<u8>> {
    build_open(base, name, unit_path, rows, None)
}

fn build_open(
    base: &[u8],
    name: &str,
    unit_path: &str,
    rows: &EliteRows,
    classes: Option<&Classes<'_>>,
) -> Result<Vec<u8>> {
    let config = Config {
        // The campaign donor can supply optional traffic. Fit drops
        // transports before touching any required campaign class.
        dropship: if classes.is_some() {
            Dropship::Auto
        } else {
            Dropship::None
        },
        no_pods: true,
        ..Config::default()
    };
    let built = build_with_elite(
        base,
        name,
        Mode::Open,
        &config,
        &Labels::default(),
        classes,
        ai::Elite {
            rows,
            unit_path,
            incursion: classes.is_some(),
        },
    )?;
    ensure!(
        built.cut.is_empty() && built.problems.is_empty(),
        "open kit failed to fit the scenario"
    );
    if classes.is_some() {
        for ship in [built.ship, built.pelican].into_iter().flatten() {
            if let Some(reason) = ship.why {
                eprintln!("Incursion omitted {:?} traffic: {reason}", ship.kind);
            }
        }
    }
    Ok(built.bytes)
}

/// Check the actual served file after all map packing, including on cache
/// hits. A recognized slot alone suffices to activate multiplayer AI.
pub fn validate(bytes: &[u8], name: &str, unit_path: &str) -> Result<()> {
    validate_open(bytes, name, unit_path, &[])
}

/// Verify campaign character and biped identities as well as parked slot records.
pub fn validate_campaign(bytes: &[u8], name: &str) -> Result<()> {
    let mut classes = CAMPAIGN.to_vec();
    if inventory(bytes)?.contains(&equipment::SNIPER.0) {
        classes.push(equipment::SNIPER);
    }
    validate_open(bytes, name, ELITE_UNIT, &classes)
}

fn validate_open(
    bytes: &[u8],
    name: &str,
    unit_path: &str,
    extra: &[(&str, &str, &str, firefight::Faction)],
) -> Result<()> {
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
    let mut palette = vec![class];
    for &(label, path, body, _) in extra {
        let expected = map.tag(TagQuery::NameInGroup(body, FourCC(*b"bipd")))?.id;
        let tag = map.tag(TagQuery::NameInGroup(path, FourCC(*b"char")))?;
        let id = tag.id;
        let address = tag.location.context("campaign class has no data")?.address;
        let data = map.read_tag_bytes(id)?;
        let actor = Character::read(&TagView::new(&data, address))?;
        ensure!(
            actor.unit == expected && expected != unit,
            "wrong campaign biped for {label}"
        );
        palette.push(id);
    }
    let records = ScenarioAi::read_map(&mut map)?;
    let slots = if extra.is_empty() {
        ensure!(
            records.zones.is_empty() && records.orders.is_empty(),
            "unexpected Open orders"
        );
        firefight::director::SQUAD_SLOTS
    } else {
        ai::verify_flights(&mut map, &records)?;
        CAMPAIGN_SLOTS
    };
    ensure!(
        records.character_palette == palette && records.squads.len() == slots + palette.len(),
        "expected the Open slot bank and the installed class palette"
    );
    let park = records.squads[0]
        .starting_locations
        .first()
        .context("missing Open park")?
        .position;
    for (i, squad) in records.squads.iter().enumerate() {
        if i < slots && !extra.is_empty() {
            ensure!(
                squad.major_upgrade == ai::NO_MAJOR_UPGRADE,
                "Incursion slot {i} permits a character upgrade"
            );
        }
        let (expected, faction, row) = if i < slots {
            (format!("ff_slot_{i:02}"), firefight::Faction::Covenant, -1)
        } else if i == slots {
            (
                format!("{}elite", ai::CLASS_PREFIX),
                firefight::Faction::Covenant,
                0,
            )
        } else {
            let (label, _, _, faction) = extra[i - slots - 1];
            let primary = ai::CAMPAIGN_PRIMARIES.into_iter()
                .chain([(equipment::SNIPER.0, equipment::BEAM)])
                .find(|(class, _)| *class == label);
            if let Some((_, path)) = primary {
                equipment::check_weapon(&mut map, squad.initial_weapon, path)?;
                ensure!(
                    squad
                        .starting_locations
                        .iter()
                        .all(|p| p.initial_weapon == -1),
                    "{label} starts must inherit the class weapon"
                );
            }
            (
                format!("{}{label}", ai::CLASS_PREFIX),
                faction,
                (i - slots) as i16,
            )
        };
        ensure!(
            squad.name == expected
                && squad.character == row
                && squad.team == u16::from(faction.team())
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
        assert!(validate_campaign(&built, testkit::NAME).is_err());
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
