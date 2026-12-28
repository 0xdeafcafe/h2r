//! The encounter blocks on the invented fixture
//! ([`crate::fixture::fixture_with_encounters`]): read, edited through the
//! session's undo, written in place or grown, and read back after a save.
use crate::encounters::*;
use crate::fixture::{self, META, SCNR, encounters_at};
use crate::save::MapSource;
use crate::{GROWTH_OFF, Scenario, Session, TagRef};
use tags::bytes::{i16_at, u32_at};

#[test]
fn an_added_character_and_its_squad_survive_save() {
    let mut ed = open(fixture::fixture_with_spare_character(), "character");
    let path = r"objects\test\kit";
    ed.set_allow_growth(false);
    assert!(ed.add_encounter_character(path, None).unwrap_err().to_string().contains(GROWTH_OFF));
    ed.set_allow_growth(true);
    let original = now(&ed).characters.clone();
    assert_eq!(ed.add_encounter_character(path, None).unwrap(), 2);
    assert_eq!(ed.add_encounter_character(path, None).unwrap(), 2);
    assert!(ed.undo());
    assert_eq!(now(&ed).characters, original);
    assert!(ed.redo());
    ed.edit_encounters("new squad", None, |e, limits| {
        let squad = e.add_squad("reinforcements")?;
        e.set(Target::Squad(squad), "character", Val::Int(2), &limits)?;
        e.add_start(squad, [12., 0., 0.], 0.)
    }).unwrap();
    let reread = saved(&mut ed, "character");
    let e = &reread.encounters().now;
    assert_eq!(&e.characters[..2], original.as_slice());
    assert_eq!(e.characters[2], TagRef { group: map::FourCC(*b"char"), id: fixture::id(3) });
    assert_eq!(e.squads[2].character(), 2);
}

fn open(bytes: Vec<u8>, name: &str) -> Session {
    let dir = std::env::temp_dir().join(format!("scenario-edit-encounters-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("encounters.map");
    std::fs::write(&path, &bytes).unwrap();
    let mut ed = Session::new();
    ed.build_scenes = false;
    ed.open(MapSource::file(&path)).unwrap();
    ed
}

/// Save `ed` and read the scenario back.
fn saved(ed: &mut Session, name: &str) -> Scenario {
    let dir = std::env::temp_dir().join(format!("scenario-edit-encounters-out-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("saved.map");
    ed.save_as(&out).unwrap();
    let bytes = std::fs::read(&out).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let mut map = map::Map::from_reader(std::io::Cursor::new(bytes)).unwrap();
    Scenario::read(&mut map).unwrap()
}

fn now(ed: &Session) -> &Encounters {
    &ed.encounters().unwrap().now
}

fn address(at: usize) -> u32 {
    META + (SCNR + at) as u32
}

#[test]
fn the_fixture_reads_every_block_and_what_it_holds() {
    let ed = open(fixture::fixture_with_encounters(), "read");
    let state = ed.encounters().unwrap();
    assert_eq!(state.error, None);
    assert!(!state.is_empty() && !state.is_modified());
    let e = &state.now;
    assert_eq!(e.groups.len(), 2);
    assert_eq!(e.get(Target::Group(1), "parent").unwrap(), Val::Int(0));
    let names: Vec<String> = e.squads.iter().map(Squad::name).collect();
    assert_eq!(names, ["grunts", "elites"]);
    assert_eq!(e.squads[0].starts.len(), 2);
    assert_eq!(e.squads[1].starts.len(), 1);
    assert_eq!(start_position(&e.squads[0].starts[1]), [12.0, 0.0, 0.0]);
    assert_eq!(start_character(&e.squads[0].starts[1]), 1);
    assert_eq!(e.squads[1].group(), 1);
    assert_eq!(e.get(Target::Squad(0), "team").unwrap(), Val::Int(3));
    assert_eq!(e.squads[0].centre(), Some([11.0, 0.0, 0.0]));
    let z = &e.zones[0];
    assert_eq!(z.name(), "zone_a");
    assert_eq!(z.area_name(1).as_deref(), Some("back"));
    assert_eq!(z.area_positions(0), [0, 1]);
    assert_eq!(e.orders[0].name(), "advance");
    assert_eq!(e.orders[0].primary, [AreaRef { kind: 2, zone: 0, area: 1 }]);
    assert_eq!(state.now.characters.len(), 2);
    assert_eq!(state.triggers, ["t_seen"]);
    // A multiplayer map has none, and says nothing is wrong.
    let mp = open(fixture::fixture(), "read-mp");
    let state = mp.encounters().unwrap();
    assert!(state.is_empty() && state.error.is_none());
}

#[test]
fn a_field_edit_is_one_undo_step_and_patches_only_its_bytes() {
    let mut ed = open(fixture::fixture_with_encounters(), "set");
    ed.edit_encounters("set character", None, |e, l| e.set(Target::Squad(1), "character", Val::Int(0), &l))
        .unwrap();
    assert_eq!(now(&ed).squads[1].character(), 0);
    let c = ed.scenario().unwrap().changes();
    assert_eq!(c.patches, [(address(encounters_at::SQUADS + 0x74 + 0x36), vec![0])]);
    assert!(c.tag_grown.is_empty() && c.tree_grown.is_empty());
    // Indices are checked against what they index.
    let err = ed
        .edit_encounters("bad", None, |e, l| e.set(Target::Squad(1), "character", Val::Int(2), &l))
        .unwrap_err();
    assert!(err.to_string().contains("not an index"), "{err}");
    assert!(ed.edit_encounters("bad", None, |e, l| e.set(Target::Area(0, 0), "mean", Val::Vec3([0.0; 3]), &l)).is_err());
    assert!(ed.undo());
    assert!(!ed.is_dirty());
    assert!(ed.redo());
    let reread = saved(&mut ed, "set");
    assert_eq!(reread.encounters().now.squads[1].character(), 0);
}

#[test]
fn a_drag_of_a_spawn_merges_into_one_step() {
    let mut ed = open(fixture::fixture_with_encounters(), "drag");
    let key = ed.new_key();
    for x in [1.0, 2.0, 3.0] {
        ed.edit_encounters("move spawn", Some(key), |e, l| {
            e.set(Target::Start(0, 0), "position", Val::Vec3([x, 0.0, 0.0]), &l)
        })
        .unwrap();
    }
    ed.seal();
    assert_eq!(start_position(&now(&ed).squads[0].starts[0]), [3.0, 0.0, 0.0]);
    assert!(ed.undo());
    assert_eq!(start_position(&now(&ed).squads[0].starts[0]), [10.0, 0.0, 0.0]);
    assert!(!ed.can_undo());
}

#[test]
fn moving_a_firing_position_moves_its_area_mean_and_drops_its_sector() {
    let mut ed = open(fixture::fixture_with_encounters(), "move-position");
    ed.edit_encounters("move", None, |e, l| e.set(Target::Position(0, 1), "position", Val::Vec3([13.0, 5.0, 0.0]), &l))
        .unwrap();
    let z = &now(&ed).zones[0];
    assert_eq!(z.area_mean(0), Some([11.5, 5.0, 0.0]));
    assert_eq!(z.area_mean(1), Some([20.0, 8.0, 0.0]), "the other area keeps its bytes");
    assert_eq!(u32_at(&z.positions[1], layout::POSITION_SECTOR), u32::MAX);
    // Changing area moves it into that area's run.
    ed.edit_encounters("area", None, |e, l| e.set(Target::Position(0, 0), "area", Val::Int(1), &l)).unwrap();
    let z = &now(&ed).zones[0];
    assert_eq!(z.area_positions(0), [0]);
    assert_eq!(z.area_positions(1), [1, 2]);
    assert_eq!(i16_at(&z.areas[1], layout::AREA_FIRST), 1);
    assert_eq!(i16_at(&z.areas[1], layout::AREA_COUNT), 2);
    assert_eq!(z.area_mean(1), Some([15.0, 6.5, 0.0]));
}

#[test]
fn growing_is_refused_until_it_is_allowed_then_saves_and_reads_back() {
    let mut ed = open(fixture::fixture_with_encounters_at_end(), "grow");
    let add = |ed: &mut Session| {
        ed.edit_encounters("add position", None, |e, _| e.add_position(0, 0, [9.0, 5.0, 0.0]))
    };
    ed.set_allow_growth(false);
    assert_eq!(add(&mut ed).unwrap_err().to_string(), format!("refused: {GROWTH_OFF}"));
    ed.set_allow_growth(true);
    assert_eq!(add(&mut ed).unwrap(), 2, "the new position ends area 0's run");
    let z = &now(&ed).zones[0];
    assert_eq!(z.area_positions(0), [0, 1, 2]);
    assert_eq!(i16_at(&z.areas[1], layout::AREA_FIRST), 3);
    assert_eq!(z.area_mean(0), Some([10.0, 5.0, 0.0]));
    let c = ed.scenario().unwrap().changes();
    assert_eq!(c.tag_grown.len(), 1, "the zone's positions outgrew their block");
    assert_eq!(c.tag_grown[0].root, address(encounters_at::ZONES + layout::POSITIONS.0));
    // A spawn for each squad, and a new squad with one of its own.
    ed.edit_encounters("add spawn", None, |e, _| e.add_start(1, [21.0, 5.0, 0.0], 0.5)).unwrap();
    let s = ed
        .edit_encounters("add squad", None, |e, _| {
            let s = e.add_squad("jackals")?;
            e.add_start(s, [30.0, 1.0, 2.0], 1.0)?;
            e.add_start(s, [31.0, 1.0, 2.0], 1.0)?;
            Ok(s)
        })
        .unwrap();
    assert_eq!(s, 2);
    let c = ed.scenario().unwrap().changes();
    assert_eq!(c.tree_grown.len(), 1, "the squads are written whole");
    let reread = saved(&mut ed, "grow");
    let e = &reread.encounters().now;
    assert_eq!(reread.encounters().error, None);
    assert_eq!(e.zones[0].positions.len(), 4);
    assert_eq!(position_at(&e.zones[0].positions[2]), [9.0, 5.0, 0.0]);
    assert_eq!(e.squads.len(), 3);
    assert_eq!(e.squads[0].starts.len(), 2);
    assert_eq!(start_position(&e.squads[0].starts[1]), [12.0, 0.0, 0.0]);
    assert_eq!(e.squads[1].starts.len(), 2);
    assert_eq!(start_position(&e.squads[1].starts[1]), [21.0, 5.0, 0.0]);
    assert_eq!(e.squads[2].name(), "jackals");
    assert_eq!(e.squads[2].starts.len(), 2);
    assert_eq!(start_position(&e.squads[2].starts[1]), [31.0, 1.0, 2.0]);
    assert_eq!(start_facing(&e.squads[2].starts[0]), [1.0, 0.0]);
    assert_eq!(e.groups, now(&ed).groups);
    assert_eq!(e.orders, now(&ed).orders);
}

#[test]
fn the_maps_own_squads_and_areas_stay_and_added_ones_go() {
    let mut ed = open(fixture::fixture_with_encounters_at_end(), "keep");
    ed.set_allow_growth(true);
    let err = ed.edit_encounters("remove", None, |e, _| e.remove_squad(0)).unwrap_err();
    assert_eq!(err.to_string(), format!("refused: {KEEP_SOURCE}"));
    ed.edit_encounters("add squad", None, |e, _| e.add_squad("new")).unwrap();
    ed.edit_encounters("remove squad", None, |e, _| e.remove_squad(2)).unwrap();
    assert_eq!(now(&ed).squads.len(), 2);
    assert!(!ed.is_dirty(), "added and taken off again: nothing to write");
    // A map without scripts may lose a spawn of its own; positions may go.
    ed.edit_encounters("remove spawn", None, |e, _| e.remove_start(0, 0)).unwrap();
    assert_eq!(start_position(&now(&ed).squads[0].starts[0]), [12.0, 0.0, 0.0]);
    ed.edit_encounters("remove position", None, |e, _| e.remove_position(0, 0)).unwrap();
    let z = &now(&ed).zones[0];
    assert_eq!(z.area_positions(0), [0]);
    assert_eq!(z.area_mean(0), Some([11.0, 5.0, 0.0]));
    let c = ed.scenario().unwrap().changes();
    assert!(c.tag_grown.is_empty() && c.tree_grown.is_empty(), "shrinking stays in place");
    let reread = saved(&mut ed, "keep");
    let e = &reread.encounters().now;
    assert_eq!(e.squads[0].starts.len(), 1);
    assert_eq!(e.zones[0].positions.len(), 2);
    assert_eq!(e.zones[0].area_positions(1), [1]);
    // On a scripted map, the map's own spawns stay.
    let mut state = ed.encounters().unwrap().clone();
    state.scripted = true;
    let mut next = state.now.clone();
    next.remove_start(1, 0).unwrap();
    assert_eq!(state.check(&next).unwrap_err().to_string(), format!("refused: {KEEP_SCRIPTED_START}"));
}

#[test]
fn a_new_zone_with_positions_is_written_whole() {
    let mut ed = open(fixture::fixture_with_encounters_at_end(), "zone");
    ed.set_allow_growth(true);
    let z = ed
        .edit_encounters("add zone", None, |e, _| {
            let z = e.add_zone("zone_b")?;
            e.add_positions(z, 0, &[[1.0, 1.0, 1.0], [2.0, 1.0, 1.0]])?;
            Ok(z)
        })
        .unwrap();
    assert_eq!(z, 1);
    let reread = saved(&mut ed, "zone");
    let e = &reread.encounters().now;
    assert_eq!(e.zones.len(), 2);
    assert_eq!(e.zones[1].name(), "zone_b");
    assert_eq!(e.zones[1].area_positions(0), [0, 1]);
    assert_eq!(e.zones[1].area_mean(0), Some([1.5, 1.0, 1.0]));
    assert_eq!(e.zones[0].positions.len(), 3, "the map's zone read from its new copy");
}

#[test]
fn an_orders_areas_change_in_place_and_grow_then_read_back() {
    let mut ed = open(fixture::fixture_with_encounters_at_end(), "orders");
    // Taking the one primary area off patches the count only.
    ed.edit_encounters("remove", None, |e, _| e.remove_order_area(0, AreaSet::Primary, 0)).unwrap();
    assert!(now(&ed).orders[0].primary.is_empty());
    let c = ed.scenario().unwrap().changes();
    assert_eq!(c.patches, [(address(encounters_at::ORDERS + layout::ORDER_PRIMARY.0), vec![0])]);
    assert!(ed.undo());
    // Bad areas and repeats are refused; a second primary area grows the set.
    let add = |ed: &mut Session, zone, area| {
        ed.edit_encounters("add", None, move |e, _| e.add_order_area(0, AreaSet::Primary, zone, area, 0))
    };
    assert!(add(&mut ed, 0, 9).is_err());
    assert!(add(&mut ed, 0, 1).is_err(), "already named");
    ed.set_allow_growth(false);
    assert_eq!(add(&mut ed, 0, 0).unwrap_err().to_string(), format!("refused: {GROWTH_OFF}"));
    ed.set_allow_growth(true);
    assert_eq!(add(&mut ed, 0, 0).unwrap(), 1);
    ed.edit_encounters("secondary", None, |e, _| e.add_order_area(0, AreaSet::Secondary, 0, 1, 1)).unwrap();
    let c = ed.scenario().unwrap().changes();
    assert_eq!(c.tag_grown.len(), 2, "both sets outgrew their source");
    let reread = saved(&mut ed, "orders");
    let o = &reread.encounters().now.orders[0];
    assert_eq!(o.primary, [AreaRef { kind: 2, zone: 0, area: 1 }, AreaRef { kind: 0, zone: 0, area: 0 }]);
    assert_eq!(o.secondary, [AreaRef { kind: 1, zone: 0, area: 1 }]);
    assert_eq!(o.name(), "advance");
}

#[test]
fn a_script_takes_another_name_in_place_where_the_level_names_it() {
    let mut ed = open(fixture::fixture_with_encounters(), "script");
    ed.set_allow_growth(false);
    ed.edit_encounters("script", None, |e, l| e.set(Target::Squad(1), "placement_script", Val::Text("hold_line".into()), &l)).unwrap();
    let was = now(&ed).clone();
    let uses = ed.edit_encounters("name", None, |e, _| e.rename_script("hold_line", "fall_back")).unwrap();
    assert_eq!(uses, ScriptUses { squads: 1, orders: 1, triggers: 1 });
    let c = ed.scenario().unwrap().changes();
    assert!(c.tag_grown.is_empty() && c.tree_grown.is_empty(), "it fits where it was");
    let reread = saved(&mut ed, "script");
    assert_eq!(reread.encounters().now.script_uses("fall_back"), uses);
    assert_eq!(reread.encounters().now, *now(&ed));
    assert!(ed.undo());
    assert_eq!(*now(&ed), was);
}
