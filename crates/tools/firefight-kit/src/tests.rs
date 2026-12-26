//! End-to-end fixtures. No input files, borrowed payloads or known disc hashes.
use super::*;
use crate::testkit::{self, STARTS};
use content::Library;
use h1_campaign::ai::h2::ScenarioAi;
use std::fs;
use tags::pathfinding::{PathfindingData, Ref};

fn start_teams(map: &mut Map<Cursor<&[u8]>>) -> Vec<i16> {
    let id = map.scenario().unwrap().id;
    let root = map.read_tag_bytes(id).unwrap();
    scenario_edit::scene::metadata_block(map, &root, 0x100, 0x34)
        .unwrap()
        .iter()
        .map(|row| i16::from_le_bytes([row[0x10], row[0x11]]))
        .collect()
}

fn fixture() -> Vec<u8> {
    testkit::court()
}

/// [`KIT_VERSION`] and the digest of the fixture's kit at that version.
const VERSIONED_BUILD: (u32, &str) = (8, "55245e5eeb10457ddc86ec643205f2ad23a842bac824cbb74641fc00cea15f54");

/// Every cache of a built kit keys on [`KIT_VERSION`] (the built-in kits'
/// stamps, a map item's ground, a Forge ground), so the bytes a build
/// writes change only with it. An Elite that gained its property rows
/// under an unchanged version left kits built before it current, and
/// their Elites faulted at `0x1f911a` on their first update.
#[test]
fn the_kit_version_names_the_built_bytes() {
    let built = build(&fixture(), "court", Mode::Kit, &Config::default()).unwrap();
    let digest = Sha256::of(&built.bytes).to_string();
    assert_eq!(
        (KIT_VERSION, digest.as_str()),
        VERSIONED_BUILD,
        "the kit's output changed: raise firefight::KIT_VERSION so every cached kit is rebuilt, then record the version and this digest in VERSIONED_BUILD"
    );
}

#[test]
fn two_builds_of_one_map_are_byte_equal() {
    let base = fixture();
    let dir = std::env::temp_dir().join(format!(
        "ff-kit-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let config = Config::default();
    let first = build_package(&base, "court", Mode::Kit, &config, &ai::character::invented_rows(), &dir, "one", false).unwrap();
    let second = build_package(&base, "court", Mode::Kit, &config, &ai::character::invented_rows(), &dir, "two", false).unwrap();
    assert_eq!(first.id, second.id);
    assert_eq!(first.costs, second.costs);
    assert_eq!(first.bases, second.bases);
    assert_eq!(first.bases.source, Source::FlagStands);
    assert_eq!(first.bases.points, [[2., 14., 0.], [26., 14., 0.]]);
    let lib = Library::open(&dir);
    assert_eq!(lib.packages().len(), 2);
    let manifest = &lib.packages()[0].manifest;
    assert_eq!(manifest.base.sha256, Some(Sha256::of(&base)));
    assert_eq!(manifest.patches.len(), 1);
    for file in ["manifest.toml", &manifest.patches[0].file] {
        assert_eq!(
            fs::read(dir.join("one").join(file)).unwrap(),
            fs::read(dir.join("two").join(file)).unwrap()
        );
    }
    let result = lib
        .resolve_package(&lib.packages()[0], &mut &base[..])
        .unwrap();
    let bytes = result.read_all(&mut &base[..]).unwrap();
    let mut map = Map::from_reader(Cursor::new(&bytes[..])).unwrap();
    map.validate_checksum().unwrap();
    assert!(
        map.strings()
            .iter()
            .flatten()
            .any(|s| s == &format!("firefight_kit_v{KIT_VERSION}"))
    );
    let ai = ScenarioAi::read_map(&mut map).unwrap();
    assert_eq!(ai.squads.len(), first.squads);
    // Sixteen slots and the Elite's class record.
    assert_eq!(ai.squads.len(), 17);
    assert_eq!(ai.squads[16].name, "ff_class_elite");
    // The drop zones, then one zone per base.
    assert_eq!(ai.zones.len(), first.zones + 2);
    assert!((6..=12).contains(&first.zones));
    for (i, zone) in ai.zones.iter().enumerate() {
        let want = match i.checked_sub(first.zones) {
            None => format!("ff_drop_{i:02}"),
            Some(b) => format!("ff_base_{b:02}"),
        };
        assert_eq!(zone.name, want);
    }
    let orders: Vec<_> = ai.orders.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(
        orders,
        ["ff_hunt_00", "ff_hunt_01", "ff_hold_00", "ff_hold_01"]
    );
    assert_eq!(start_teams(&mut map), [0, 1, 0]);
    assert!(
        ai.squads
            .iter()
            .all(|s| s.normal_count == 0 && s.insane_count == 0)
    );
    assert_eq!(ai.character_palette, [map.tag(ai::ELITE_PATH).unwrap().id]);
    // Each floor has 51 walkable surfaces: the arena's 49, an island off
    // its east edge and a floor no start reaches.
    assert_eq!(first.costs.sectors_generated, 2 * 51);
    assert!(first.costs.padding < 0x1100, "{}", first.costs);
    let mut kept = 0;
    for index in 0..2 {
        let name = format!("court_{index}");
        let bsp = map.tag(name.as_str()).unwrap().id;
        let sectors = PathfindingData::read(&mut map, bsp).unwrap().unwrap();
        assert_eq!(sectors.checksum, 100 + index);
        assert!(sectors.validate(Some(51)).is_empty());
        // The far floor has no sector on either BSP. The arena's BSP keeps
        // the arena alone; the other keeps what the starts reach.
        assert_eq!(sectors.refs[50], Ref::NONE);
        if index == 0 {
            assert_eq!(sectors.sectors.len(), 49);
        } else {
            assert!((49..=50).contains(&sectors.sectors.len()));
        }
        kept += sectors.sectors.len();
    }
    assert_eq!(first.costs.sectors_kept, kept);
    // Every firing position names a kept sector.
    for zone in &ai.zones {
        for p in &zone.firing_positions {
            assert!(p.sector < 49, "{}: sector {}", zone.name, p.sector);
        }
    }
    let probe = build_package(&base, "court", Mode::Probe, &config, &ai::character::invented_rows(), &dir, "probe", false).unwrap();
    assert_ne!(probe.id, first.id);
    let lib = Library::open(&dir);
    let p = lib.packages().iter().find(|p| p.id == probe.id).unwrap();
    let bytes = lib
        .resolve_package(p, &mut &base[..])
        .unwrap()
        .read_all(&mut &base[..])
        .unwrap();
    let mut map = Map::from_reader(Cursor::new(&bytes[..])).unwrap();
    let ai = ScenarioAi::read_map(&mut map).unwrap();
    assert_eq!(ai.squads.len(), 1);
    assert_eq!(ai.squads[0].normal_count, 2);
    assert_eq!(
        hs::Scenario::read(&mut map)
            .unwrap()
            .script("ff_probe_place")
            .unwrap()
            .kind(),
        0
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_map_without_headroom_is_refused_with_the_cost() {
    let base = fixture();
    let mut map = Map::from_reader(Cursor::new(&base)).unwrap();
    let mut set = TagSet::from_map(&mut map).unwrap();
    let max = max_metadata_size(crate::KIT_METADATA_BUDGET).unwrap();
    let pin = set.pinned.as_mut().unwrap();
    pin.metadata_size += max - map.header().meta_size;
    let (full, layout) = set.build().unwrap();
    assert_eq!(layout.memory_size, max);
    let error = build(&full, "court", Mode::Kit, &Config::default())
        .err()
        .expect("must refuse")
        .to_string();
    for part in [
        "exceeds tag headroom by ",
        "the biggest part is ",
        "of 102 generated",
        "tag index ",
        "padding ",
        "sectors ",
        "zones ",
        "squads ",
        "characters and palettes ",
        "available 0 B",
    ] {
        assert!(error.contains(part), "{error}");
    }
    assert!(!error.contains("tag growth 0 B"), "{error}");
}

#[test]
fn a_base_without_its_own_elite_is_refused() {
    let base = fixture();
    let mut map = Map::from_reader(Cursor::new(base)).unwrap();
    let mut set = TagSet::from_map(&mut map).unwrap();
    let id = map.tag(r"objects\characters\elite\elite_mp").unwrap().id;
    set.slots[id.index()].name = Some(r"invented\other_unit".into());
    let base = set.build().unwrap().0;
    let error = build(&base, "court", Mode::Probe, &Config::default())
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("required Elite biped"), "{error}");
}

/// A record with every tag reference null: the kit's own references (its
/// weapon) and the donor's (nulled in the kit) compare equal.
fn without_refs(mut row: tags::defs::Record) -> tags::defs::Record {
    for (_, value) in &mut row.fields {
        if matches!(value, tags::defs::Val::Ref { .. }) {
            *value = tags::defs::Val::tag(map::FourCC(*b"weap"), TagId::NULL);
        }
    }
    row
}

/// The Elite's rows of `bytes`, a map, read through the tag source it
/// serves (`tag_repo_build::MapSource`), as the tree gives them
/// ([`ai::character::EliteRows::at`]).
fn rows_in(bytes: &[u8], path: &str) -> Result<ai::character::EliteRows, String> {
    let map = Map::from_reader(Cursor::new(bytes)).unwrap();
    let mut shared = tag_repo_build::SharedFiles::default();
    shared.unread_ok = true;
    let mut source = tag_repo_build::MapSource::new(tags::schema::Schema::builtin(), map, &mut shared).unwrap();
    ai::character::EliteRows::at(&mut source, path, "the fixture")
}

/// The campaign Elite read by tag path from a tag source is the one the
/// fixture's tags hold: each row, the movement row from its parent, as the
/// invented rows the fixture was built from (tag references null).
#[test]
fn the_elite_rows_are_read_by_tag_path_through_the_parents() {
    let read = rows_in(&fixture(), ai::character::ELITE_TAG).unwrap();
    let invented = ai::character::invented_rows();
    assert_eq!(read.rows.len(), invented.rows.len());
    for ((name, got), (want_name, want)) in read.rows.iter().zip(&invented.rows) {
        assert_eq!(name, want_name);
        let got = ai::character::donor_record(name, got).unwrap();
        let want = ai::character::donor_record(name, want).unwrap();
        assert_eq!(without_refs(got).fields, without_refs(want).fields, "{name}");
    }
}

/// The kit's Elite takes each behaviour row from the campaign Elite, and
/// differs from it only in the fields the kit authors and in the
/// campaign Elite's tag references.
#[test]
fn the_kits_elite_rows_are_the_campaign_elites_but_the_authored_fields() {
    let base = fixture();
    let donor = ai::character::invented_rows();
    let built = build(&base, "court", Mode::Kit, &Config::default()).unwrap();
    let kit = Map::from_reader(Cursor::new(&built.bytes[..])).unwrap();
    let weapon = kit
        .tag(map::TagQuery::NameInGroup(testkit::SHARED_WEAPON, map::FourCC(*b"weap")))
        .unwrap()
        .id;
    let elite = rows_in(&built.bytes, ai::ELITE_PATH).unwrap();
    let authored = ai::character::authored(weapon);
    let mut touched = 0;
    for ((name, want), (kit_name, got)) in donor.rows.iter().zip(&elite.rows) {
        assert_eq!(name, kit_name);
        let mut want = ai::character::donor_record(name, want).unwrap();
        let got = ai::character::donor_record(name, got).unwrap();
        if let Some((_, fields)) = authored.iter().find(|(n, _)| n == name) {
            touched += 1;
            for (key, value) in fields {
                want.set(key, value.clone()).unwrap();
            }
        }
        assert_eq!(without_refs(got).fields, without_refs(want).fields, "{name}");
    }
    assert_eq!(touched, authored.len());
    // The movement row the engine read unchecked is the parent's.
    let movement = |rows: &ai::character::EliteRows| {
        rows.rows.iter().find(|(n, _)| *n == "movement").unwrap().1.clone()
    };
    assert_eq!(movement(&elite), movement(&donor));
}

/// A kit built over the rows a tag source gives is the kit built over the
/// invented rows they were made from: the same bytes.
#[test]
fn a_kit_built_over_rows_read_from_a_tag_source_has_the_same_bytes() {
    let base = fixture();
    let read = rows_in(&base, ai::character::ELITE_TAG).unwrap();
    let invented = ai::character::invented_rows();
    let by_rows = |rows: &ai::character::EliteRows| {
        build_with_elite(&base, "court", Mode::Kit, &Config::default(), &Labels::default(), None, rows)
            .unwrap()
            .bytes
    };
    assert_eq!(by_rows(&read), by_rows(&invented));
}

/// The kit built over a tag repository on disk (the loose tags a disc's
/// extraction writes) is the kit built over the rows it was invented from,
/// byte for byte; a built package carries the same map either way.
#[test]
fn a_kit_built_from_a_tag_repository_has_the_bytes_of_the_invented_rows() {
    let tree = std::env::temp_dir().join(format!("ff-kit-tree-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tree);
    testkit::write_elite_tree(&tree);
    let read = ai::character::EliteRows::from_tree(&tree).unwrap();
    let invented = testkit::elite_rows();
    let base = fixture();
    let by_rows = |rows: &ai::character::EliteRows| {
        build_with_elite(&base, "court", Mode::Kit, &Config::default(), &Labels::default(), None, rows)
            .unwrap()
            .bytes
    };
    assert_eq!(by_rows(&read), by_rows(&invented));
    let dir = std::env::temp_dir().join(format!("ff-kit-tree-pkg-{}", std::process::id()));
    let a = build_package(&base, "court", Mode::Kit, &Config::default(), &read, &dir, "tree", false).unwrap();
    let b = build_package(&base, "court", Mode::Kit, &Config::default(), &invented, &dir, "rows", false).unwrap();
    assert_eq!(a.id, b.id);
    let _ = std::fs::remove_dir_all(&tree);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A fresh multiplayer build can hold separate player and AI bipeds.
/// The native and selected kits share every character field except unit.
#[test]
fn builtin_cast_changes_only_the_authored_unit_on_a_fresh_map() {
    use h1_campaign::ai::h2::Character;
    use tags::geometry::TagView;

    const PLAYER: &str = r"objects\characters\elite\elite_mp";
    const CAST: &str = r"invented\cast\elite";
    let mut set = testkit::court_set(false);
    set.name = "lockout".into();
    let player = set.find(FourCC(*b"bipd"), PLAYER).unwrap();
    let cast = set
        .add_tag(FourCC(*b"bipd"), CAST, TagPayload::Built(Block::zeroed(32)))
        .unwrap();
    let base = set.build().unwrap().0;
    let tree = testkit::Tree::new();
    testkit::write_elite_tree(tree.path());

    let inspect = |path: &str, expected: TagId| {
        let bytes = build_builtin_with_unit(&base, "lockout", tree.path(), path).unwrap();
        let mut map = Map::from_reader(Cursor::new(&bytes[..])).unwrap();
        map.validate_checksum().unwrap();
        assert_eq!(map.tag(PLAYER).unwrap().id, player);
        assert_eq!(map.tag(CAST).unwrap().id, cast);
        let scenario = ScenarioAi::read_map(&mut map).unwrap();
        let tag = map.tag(ai::ELITE_PATH).unwrap();
        let (id, address) = (tag.id, tag.location.unwrap().address);
        assert_eq!(scenario.character_palette, [id]);
        let mut payload = map.read_tag_bytes(id).unwrap();
        let character = Character::read(&TagView::new(&payload, address)).unwrap();
        assert_eq!(character.unit, expected);
        // Mask the datum in the unit reference at +0x0c.
        payload[0x10..0x14].fill(0);
        (payload, scenario.squads, scenario.zones)
    };
    assert_eq!(inspect(PLAYER, player), inspect(CAST, cast));
}

#[test]
fn builtin_cast_refuses_a_missing_biped_even_with_a_player_elite() {
    let mut set = testkit::court_set(false);
    set.name = "lockout".into();
    let base = set.build().unwrap().0;
    let tree = testkit::Tree::new();
    testkit::write_elite_tree(tree.path());
    let missing = r"invented\cast\missing";
    let error = build_builtin_with_unit(&base, "lockout", tree.path(), missing).unwrap_err();
    assert!(error.to_string().contains(missing), "{error:#}");
}

/// A source with no campaign Elite is refused, naming the Elite and the
/// source; a missing row is refused by its property.
#[test]
fn a_source_with_no_campaign_elite_is_refused_by_name() {
    let base = fixture();
    let mut map = Map::from_reader(Cursor::new(base)).unwrap();
    let mut set = TagSet::from_map(&mut map).unwrap();
    let id = map
        .tag(map::TagQuery::NameInGroup(ai::character::ELITE_TAG, map::FourCC(*b"char")))
        .unwrap()
        .id;
    set.slots[id.index()].name = Some(r"invented\other_elite".into());
    let base = set.build().unwrap().0;
    let error = rows_in(&base, ai::character::ELITE_TAG).unwrap_err();
    assert!(error.contains(ai::character::ELITE_TAG), "{error}");
    assert!(error.contains("the fixture"), "{error}");
    let error = ai::character::EliteRows::from_tree(std::path::Path::new("/no/such/tag/tree")).unwrap_err();
    assert!(error.contains("/no/such/tag/tree"), "{error}");
}

#[test]
fn the_kit_writes_each_start_its_base_team() {
    let base = fixture();
    let mut map = Map::from_reader(Cursor::new(&base[..])).unwrap();
    assert_eq!(start_teams(&mut map), [0, 1, 8]);
    for (home, teams) in [(Team::Red, [0, 1, 0]), (Team::Blue, [1, 0, 0])] {
        let built = build(&base, "court", Mode::Kit, &Config { home, ..Config::default() }).unwrap();
        let mut map = Map::from_reader(Cursor::new(&built.bytes[..])).unwrap();
        // The middle start is as near one base as the other: it takes
        // the home base.
        assert_eq!(start_teams(&mut map), teams, "{home:?}");
        assert_eq!(built.bases.home, home);
        // The other start fields are the base's.
        let id = map.scenario().unwrap().id;
        let root = map.read_tag_bytes(id).unwrap();
        let rows = scenario_edit::scene::metadata_block(&mut map, &root, 0x100, 0x34).unwrap();
        for (row, (x, y, _)) in rows.iter().zip(STARTS) {
            assert_eq!(row[..4], x.to_le_bytes());
            assert_eq!(row[4..8], y.to_le_bytes());
        }
    }
    let red = build(&base, "court", Mode::Kit, &Config::default()).unwrap();
    let blue = build(&base, "court", Mode::Kit, &Config { home: Team::Blue, ..Config::default() }).unwrap();
    assert_eq!(
        blue.bases.points,
        [red.bases.points[1], red.bases.points[0]]
    );
    assert_ne!(red.bytes, blue.bytes);
}

#[test]
fn a_live_index_tail_moves_only_the_group_table() {
    // Retail maps have data right after their tag entries: the new
    // character's entry cannot grow the table in place.
    let base = fixture();
    let mut map = Map::from_reader(Cursor::new(&base)).unwrap();
    let mut set = TagSet::from_map(&mut map).unwrap();
    let pin = set.pinned.as_mut().unwrap();
    let end = pin.index_entries_end as usize;
    pin.index[end] = 0x5a;
    let base = set.build().unwrap().0;
    let built = build(&base, "court", Mode::Kit, &Config::default()).unwrap();
    // Five groups with `char`, 12 bytes each, instead of 16 bytes a tag.
    assert_eq!(built.costs.index, 5 * 12);
    let mut map = Map::from_reader(Cursor::new(&built.bytes[..])).unwrap();
    map.validate_checksum().unwrap();
    assert_eq!(map.groups().len(), 5);
    let ai = ScenarioAi::read_map(&mut map).unwrap();
    assert_eq!(ai.character_palette, [map.tag(ai::ELITE_PATH).unwrap().id]);
    assert_eq!(ai.squads.len(), 17);
}

/// One build of the court with the `fit` steps and room to spare.
fn roomy(base: &[u8], fit: &[Fit]) -> Built {
    assemble(
        base,
        "court",
        Mode::Kit,
        &Config::default(),
        &Labels::default(),
        None,
        (&ai::character::invented_rows()).into(),
        0,
        0,
        false,
        false,
        fit,
        u32::MAX,
        &[],
    )
    .unwrap()
}

#[test]
fn merging_keeps_the_ground_in_fewer_sector_bytes() {
    let base = fixture();
    let full = roomy(&base, &[]);
    let merged = roomy(&base, &[Fit::MergeSectors]);
    // The same sectors are kept; merged, they are fewer and cost less.
    assert_eq!(full.costs.sectors_merged, full.costs.sectors_kept);
    assert_eq!(merged.costs.sectors_kept, full.costs.sectors_kept);
    assert!(merged.costs.sectors_merged < merged.costs.sectors_kept, "{}", merged.costs);
    assert!(merged.costs.sectors < full.costs.sectors, "{} against {}", merged.costs, full.costs);
    assert!(merged.costs.tag_growth <= full.costs.tag_growth);
    assert!(merged.costs.to_string().contains(", merged into "));
    assert!(!full.costs.to_string().contains("merged into"));
    // Nothing else changes: the zones, their positions and the squads.
    assert_eq!(merged.zones, full.zones);
    assert_eq!(
        (merged.costs.zones, merged.costs.squads, merged.costs.characters),
        (full.costs.zones, full.costs.squads, full.costs.characters)
    );
    // The map reads back: each BSP's sectors are sound, and every firing
    // position names one of the merged sectors.
    let mut map = Map::from_reader(Cursor::new(&merged.bytes[..])).unwrap();
    map.validate_checksum().unwrap();
    let mut sectors = 0;
    for index in 0..2 {
        let bsp = map.tag(format!("court_{index}").as_str()).unwrap().id;
        let pf = PathfindingData::read(&mut map, bsp).unwrap().unwrap();
        assert!(pf.validate(Some(51)).is_empty(), "{:?}", pf.validate(Some(51)));
        assert_eq!(pf.refs[50], Ref::NONE);
        if index == 0 {
            sectors = pf.sectors.len();
        }
    }
    assert!(sectors > 0 && sectors < 49);
    let ai = ScenarioAi::read_map(&mut map).unwrap();
    for zone in &ai.zones {
        for p in &zone.firing_positions {
            assert!((p.sector as usize) < sectors, "{}: sector {}", zone.name, p.sector);
        }
    }
}

#[test]
fn a_map_short_of_headroom_takes_the_fit_steps_in_order() {
    let base = fixture();
    let config = Config::default();
    let labels = Labels::default();
    let elite = ai::character::invented_rows();
    let within = |available: u32| {
        fit_within(&base, "court", Mode::Kit, &config, &labels, None, (&elite).into(), available)
    };
    let full = roomy(&base, &[]);
    let merged = roomy(&base, &[Fit::MergeSectors]);
    let lean = roomy(&base, &Fit::ALL);
    // The fewer drops are the first six chosen.
    assert_eq!(lean.zones, 6);
    assert!(lean.costs.zones <= merged.costs.zones);
    if full.zones > 6 {
        assert!(lean.costs.zones < merged.costs.zones);
    }
    let growth = |b: &Built| b.costs.tag_growth;
    // With room for the whole kit, no step is taken.
    let fits = within(growth(&full)).unwrap();
    assert!(fits.fitted.is_empty());
    assert_eq!(fits.bytes, full.bytes);
    // Each step is taken only when the build before it is over; the build
    // is the one that step makes. Page rounding can hide a step's saving,
    // so each is checked where it shows.
    if growth(&merged) < growth(&full) {
        let fits = within(growth(&merged)).unwrap();
        assert_eq!(fits.fitted, [Fit::MergeSectors]);
        assert_eq!(fits.bytes, merged.bytes);
    }
    if growth(&lean) < growth(&merged) {
        let fits = within(growth(&lean)).unwrap();
        assert_eq!(fits.fitted, Fit::ALL);
        assert_eq!(fits.bytes, lean.bytes);
    }
    // Short of the leanest build, the refusal names every step it took.
    let error = within(growth(&lean) - 1).err().expect("must refuse").to_string();
    for part in [
        "exceeds tag headroom by 1 B",
        "taking every step to fit",
        Fit::MergeSectors.reason(),
        Fit::FewerDrops.reason(),
        ", merged into ",
    ] {
        assert!(error.contains(part), "{error}");
    }
}

fn zones_of(bytes: &[u8]) -> Vec<h1_campaign::ai::h2::Zone> {
    let mut map = Map::from_reader(Cursor::new(bytes)).unwrap();
    ScenarioAi::read_map(&mut map).unwrap().zones
}

#[test]
fn auto_kits_tag_every_role() {
    let built = build(&fixture(), "court", Mode::Kit, &Config::default()).unwrap();
    let zones = zones_of(&built.bytes);
    assert_eq!(zones.len(), built.zones + 2);
    for zone in &zones[..built.zones] {
        assert!(zone.name.starts_with("ff_drop_"), "{}", zone.name);
        assert_eq!(
            firefight::roles::unpack(zone.flags),
            firefight::roles::ALL,
            "{}",
            zone.name
        );
        // The engine's own bit is untouched.
        assert_eq!(zone.flags & 0xff, 1, "{}", zone.name);
    }
    // A base zone is nobody's drop.
    for zone in &zones[built.zones..] {
        assert_eq!(firefight::roles::unpack(zone.flags), 0, "{}", zone.name);
    }
}

const RED_STAND: builtin::Anchor = builtin::Anchor::Flag {
    kind: builtin::FlagKind::CtfStand,
    team: Some(Team::Red),
    nth: 0,
};
const BLUE_STAND: builtin::Anchor = builtin::Anchor::Flag {
    kind: builtin::FlagKind::CtfStand,
    team: Some(Team::Blue),
    nth: 0,
};

/// One drop in the middle of the court, named `name`, with `roles`.
macro_rules! court_layout {
    ($name:expr) => {
        court_layout!($name, builtin::Roles::HEAVY)
    };
    ($name:expr, $roles:expr) => {
    builtin::Layout {
        map: "court",
        home: Team::Red,
        two_teams: true,
        base: builtin::BaseSpec {
            anchor: RED_STAND,
            positions: 4,
        },
        drops: &[builtin::DropSpec {
            name: $name,
            anchor: builtin::Anchor::Between(&RED_STAND, &BLUE_STAND, 0.5),
            offset: [0.0; 3],
            radius: 5.0,
            roles: $roles,
            sides: builtin::Sides::Both,
        }],
        cover: &[],
    }
    };
}

static MIDDLE: builtin::Layout = court_layout!("middle");
static CENTRE: builtin::Layout = court_layout!("centre");
static LINE: builtin::Layout = court_layout!("middle", builtin::Roles::LINE);

#[test]
fn the_layout_hash_changes_the_package_id() {
    let base = fixture();
    let with = |layout| Config {
        layout,
        ..Config::default()
    };
    // A layout is built from: its one drop, with its roles, and the bases
    // still armed.
    let built = build(&base, "court", Mode::Kit, &with(Some(&MIDDLE))).unwrap();
    assert_eq!(built.zones, 1);
    let zones = zones_of(&built.bytes);
    assert_eq!(zones.len(), 3);
    assert_eq!(
        firefight::roles::unpack(zones[0].flags),
        firefight::roles::HEAVY
    );
    // Naming the drop differently builds the same map...
    let renamed = build(&base, "court", Mode::Kit, &with(Some(&CENTRE))).unwrap();
    assert_eq!(built.bytes, renamed.bytes);
    // ...and not the same package when the layout changes the map: the
    // package id is the patch's hash, so the roles a drop carries are in
    // it, as is a layout against none.
    let dir = std::env::temp_dir().join(format!(
        "ff-layout-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let id = |layout, name| {
        build_package(&base, "court", Mode::Kit, &with(layout), &ai::character::invented_rows(), &dir, name, false)
            .unwrap()
            .id
    };
    let (a, a_again) = (id(Some(&MIDDLE), "a"), id(Some(&MIDDLE), "a2"));
    let (b, none) = (id(Some(&LINE), "b"), id(None, "none"));
    assert_eq!(a, a_again);
    assert_ne!(a, b);
    assert_ne!(a, none);
    assert_ne!(b, none);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_layout_that_cannot_place_a_drop_fails_the_build_by_name() {
    static LOST: builtin::Layout = {
        let mut l = court_layout!("lost");
        l.drops = &[builtin::DropSpec {
            name: "west_cave",
            anchor: builtin::Anchor::Item {
                suffix: "rocket_launcher",
                nth: 0,
            },
            offset: [0.0; 3],
            radius: 4.0,
            roles: builtin::Roles::FLANK,
            sides: builtin::Sides::Both,
        }];
        l
    };
    let config = Config {
        layout: Some(&LOST),
        ..Config::default()
    };
    let err = build(&fixture(), "court", Mode::Kit, &config).err().unwrap();
    let text = format!("{err:#}");
    assert!(text.contains("drop 'west_cave'"), "{text}");
    assert!(text.contains("rocket_launcher"), "{text}");
}

/// The disc-tier check: Coagulation and Zanzibar keep every drop their
/// built-in layout names, and the dropship has a column. Reads the disc at
/// `H2_DISC` (`disc/halo2.iso`); run with
/// `cargo xtask test -p firefight-kit -- --ignored built_in_layouts`.
#[test]
#[ignore = "needs the Halo 2 disc (H2_DISC)"]
fn the_built_in_layouts_keep_their_drops_and_a_zone_has_a_column_for_the_ship() {
    use std::io::{Read, Seek, SeekFrom};
    let disc = std::env::var("H2_DISC").unwrap_or_else(|_| "disc/halo2.iso".into());
    let mut disc = vfs::open_disc(std::path::Path::new(&disc)).expect("the disc opens");
    for (name, drops) in [("coagulation", 7), ("zanzibar", 7)] {
        let file = vfs::Backend::host_file(&mut disc, &format!("maps\\{name}.map")).expect("the map");
        let mut reader = std::fs::File::open(&file.path).unwrap();
        reader.seek(SeekFrom::Start(file.offset)).unwrap();
        let mut bytes = vec![0; usize::try_from(file.len).unwrap()];
        reader.read_exact(&mut bytes).unwrap();
        let mut map = map::Map::from_reader(std::io::Cursor::new(bytes)).unwrap();
        let config = Config {
            layout: builtin::for_map(name),
            ..Config::default()
        };
        let nav = nav::prepare(&mut map, &config, &Labels::default(), nav::Lean::default())
            .unwrap_or_else(|e| panic!("{name}: {e:#}"));
        assert!(nav.refused.is_empty(), "{name}: {:?}", nav.refused);
        assert_eq!(nav.snapped.len(), drops, "{name}: every drop snapped");
        let walls = nav.ship_walls.as_ref().expect("the arena's walls");
        let phantom = crate::ship::Dims::default_for(firefight::ShipKind::Phantom);
        assert!(
            crate::ship::plan(walls, &nav.zones, phantom.radius, phantom.hover).iter().any(Option::is_some),
            "{name}: no zone has a clear column for the ship"
        );
    }
}

#[test]
fn an_open_build_starts_its_squads_at_the_park_with_no_zones_or_orders() {
    let base = fixture();
    let open = build(&base, "court", Mode::Open, &Config::default()).unwrap();
    // Two open builds are byte-equal.
    assert_eq!(open.bytes, build(&base, "court", Mode::Open, &Config::default()).unwrap().bytes);
    assert_eq!(open.zones, 0);
    // No bases: both points are the park, the starts' mean.
    let park = [14., 14., 0.];
    assert_eq!(open.bases.source, Source::Park);
    assert_eq!(open.bases.points, [park; 2]);
    let mut map = Map::from_reader(Cursor::new(&open.bytes[..])).unwrap();
    // The starting locations keep their teams.
    assert_eq!(start_teams(&mut map), STARTS.map(|(_, _, team)| team));
    let ai = ScenarioAi::read_map(&mut map).unwrap();
    assert!(ai.zones.is_empty());
    assert!(ai.orders.is_empty());
    assert_eq!(ai.squads.len(), 17);
    for (index, squad) in ai.squads[..16].iter().enumerate() {
        assert_eq!(squad.name, format!("ff_slot_{index:02}"));
        assert_eq!(squad.initial_zone, -1);
        assert_eq!(squad.starting_locations.len(), 8);
        assert!(squad.starting_locations.iter().all(|s| s.position == park && s.reference_frame == -1));
    }
    assert_eq!(ai.squads[16].name, "ff_class_elite");
    assert_eq!(ai.character_palette, [map.tag(ai::ELITE_PATH).unwrap().id]);
    assert!(
        ai.point_sets
            .iter()
            .all(|s| !s.name.starts_with("ff_path_") && !s.name.starts_with("ff_fall_"))
    );
    // Each BSP has its pathfinding: every in-map sector, the arena's
    // included.
    let mut kept = 0;
    for index in 0..2 {
        let bsp = map.tag(format!("court_{index}").as_str()).unwrap().id;
        let sectors = PathfindingData::read(&mut map, bsp).unwrap().unwrap();
        assert!(sectors.validate(Some(51)).is_empty());
        assert!(sectors.sectors.len() >= 49, "{}", sectors.sectors.len());
        kept += sectors.sectors.len();
    }
    assert_eq!(open.costs.sectors_kept, kept);
    // The kit's own build is not the open one.
    let kit = build(&base, "court", Mode::Kit, &Config::default()).unwrap();
    assert_ne!(kit.bytes, open.bytes);
}
