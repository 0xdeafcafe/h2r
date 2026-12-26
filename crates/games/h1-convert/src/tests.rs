//! Invented BSPs only; the real-map checks are in `tests/real_maps.rs`.

use h1_map::Space;
use h1_map::bsp::CollisionBsp;
use h1_map::testing::collision_room;

use crate::collision::convert;
use crate::query::{first_hit, leaf_at};
use crate::*;

pub(crate) fn room() -> CollisionBsp {
    let base = 0x8190_0000;
    let (bytes, at) = collision_room(base);
    CollisionBsp::read(&Space::new(&bytes, base), &bytes[at..at + 0x60]).unwrap()
}

#[test]
fn the_room_converts_and_reads_back_as_halo_2_blocks() {
    let src = room();
    let h2 = convert(&src).unwrap();
    let bytes = h2.encode_blocks(0x8010_0000);
    let back = tags::collision::Bsp::decode_blocks(&bytes, 0x8010_0000, 0).unwrap();
    assert_eq!(back, h2);
    assert_eq!(back.validate(1), Vec::<String>::new());
    assert_eq!(back.nodes[5].front, tags::collision::Child::Leaf(0));
    assert_eq!(back.nodes[0].back, tags::collision::Child::None);
    assert_eq!(back.refs[0].node, 0x8000);
    assert_eq!(back.surfaces[0].breakable_surface, 0xff);
    assert_eq!(back.edges[0].right_surface, 0xffff);
    assert_eq!(back.surface_ring(0), vec![0, 1, 2, 3]);
}

#[test]
fn points_and_segments_agree_between_the_source_and_the_conversion() {
    let src = room();
    let h2 = convert(&src).unwrap();
    for p in [
        [0.5, 0.5, 0.5],
        [-0.5, 0.5, 0.5],
        [0.5, 0.5, 1.5],
        [1.0, 1.0, 1.0],
    ] {
        assert_eq!(leaf_at(&src, p), leaf_at(&h2, p), "{p:?}");
        assert_eq!(leaf_at(&src, p), src.leaf_at(p).map(|l| l as usize));
    }
    // Straight down from the middle: the floor is half way.
    let down = first_hit(&src, [0.5, 0.5, 0.5], [0.5, 0.5, -0.5]).unwrap();
    assert!((down - 0.5).abs() < 1e-9, "{down}");
    assert_eq!(
        first_hit(&h2, [0.5, 0.5, 0.5], [0.5, 0.5, -0.5]),
        Some(down)
    );
    // Inside the room: no hit. Starting in solid: hit at 0.
    assert_eq!(first_hit(&h2, [0.2, 0.2, 0.2], [0.8, 0.8, 0.8]), None);
    assert_eq!(first_hit(&h2, [2.0, 0.5, 0.5], [0.5, 0.5, 0.5]), Some(0.0));
}

#[test]
fn a_floor_hit_keeps_its_normal_through_a_wall_partition() {
    use crate::query::{Kid, SolidTree, first_hit_normal};
    struct Floor;
    impl SolidTree for Floor {
        fn node_count(&self) -> usize {
            2
        }
        fn node(&self, i: usize) -> Option<([f32; 4], Kid, Kid)> {
            match i {
                0 => Some(([0., 0., 1., 0.], Kid::Node(1), Kid::Leaf(0))),
                1 => Some(([1., 0., 0., 0.], Kid::Solid, Kid::Leaf(1))),
                _ => None,
            }
        }
    }
    let from = [-1., 0., 1.];
    let to = [-1., 0., -1.];
    assert_eq!(first_hit_normal(&Floor, from, to), Some((0.5, [0., 0., 1.])));
    assert_eq!(first_hit_normal(&Floor, to, from), Some((0., [1., 0., 0.])));
}

#[test]
fn an_index_past_halo_2s_fields_is_refused() {
    let mut src = room();
    src.surfaces[0].plane = 0x8000;
    assert!(matches!(
        convert(&src),
        Err(Error::TooBig {
            what: "surface plane",
            ..
        })
    ));
    let mut src = room();
    src.leaves[0].ref_count = 300;
    assert!(matches!(convert(&src), Err(Error::TooBig { .. })));
    let mut src = room();
    src.nodes[0].front = h1_map::bsp::Child::Node(0x80_0000);
    assert!(matches!(
        convert(&src),
        Err(Error::TooBig {
            what: "3D node",
            ..
        })
    ));
}

#[test]
fn flags_move_from_bit_31_to_bit_15() {
    let mut src = room();
    src.refs[0].plane = 0x8000_0004;
    src.surfaces[0].plane = 0x8000_0004;
    let h2 = convert(&src).unwrap();
    assert_eq!(h2.refs[0].plane, 0x8004);
    assert_eq!(h2.surfaces[0].plane, 0x8004);
}

fn mp() -> h1_map::scenario::Multiplayer {
    use h1_map::scenario::*;
    use h1_map::{Group, TagId, TagRef};
    let null = TagRef {
        group: Group::new(b"itmc"),
        name_address: 0,
        name_len: 0,
        id: TagId::NONE,
    };
    let flag = |kind, team| NetgameFlag {
        position: [1.0, 2.0, 3.0],
        facing: 0.5,
        kind,
        team,
        weapon_group: null,
    };
    let equipment = |respawn| NetgameEquipment {
        flags: 0,
        game_types: [GameType::ALL; 4],
        team: 0,
        spawn_time: respawn,
        position: [4.0, 5.0, 6.0],
        facing: 1.0,
        item: null,
    };
    Multiplayer {
        skies: vec![],
        starting_locations: vec![StartingLocation {
            position: [7.0, 8.0, 9.0],
            facing: 0.25,
            team: 1,
            bsp: 0,
            game_types: [GameType::ALL; 4],
        }],
        flags: vec![
            flag(FlagKind::CtfFlag, 1),
            flag(FlagKind::TeleportFrom, 3),
            flag(FlagKind::RaceTrack, 0),
            flag(FlagKind::RaceVehicle, 0),
        ],
        equipment: vec![equipment(30), equipment(0)],
        vehicle_palette: vec![],
        vehicles: vec![],
    }
}

#[test]
fn the_spawn_points_and_flags_map_and_say_what_they_drop() {
    use crate::placements::*;
    let p = spawn_points_and_flags(&mp());
    assert_eq!(
        p.spawns,
        vec![Spawn {
            position: [7.0, 8.0, 9.0],
            facing: 0.25,
            team: 1
        }]
    );
    let kinds: Vec<_> = p.flags.iter().map(|f| (f.kind, f.team)).collect();
    assert_eq!(
        kinds,
        vec![
            (H2Flag::CtfFlagSpawn, 1),
            (H2Flag::CtfFlagReturn, 1),
            (H2Flag::TeleporterSource, 3),
            (H2Flag::RaceCheckpoint, 0),
        ]
    );
    assert_eq!(p.dropped.len(), 1, "{:?}", p.dropped);
    assert!(p.dropped[0].contains("RaceVehicle"));
}

/// A race track flag is a race checkpoint (Halo 2's flag type 6) whose
/// team field keeps Halo 1's index, its number on the track; an index
/// past Halo 1's 32 is no checkpoint.
#[test]
fn race_track_flags_are_race_checkpoints_numbered_by_their_index() {
    use crate::placements::*;
    use h1_map::scenario::{FlagKind, NetgameFlag};
    let mut m = mp();
    let null = m.flags[0].weapon_group;
    m.flags = [0u16, 7, 31, 32]
        .iter()
        .map(|&i| NetgameFlag {
            position: [f32::from(i), 0.0, 0.0],
            facing: 0.0,
            kind: FlagKind::RaceTrack,
            team: i,
            weapon_group: null,
        })
        .collect();
    let p = spawn_points_and_flags(&m);
    let raced: Vec<_> = p.flags.iter().map(|f| (f.kind.raw(), f.team, f.position[0])).collect();
    assert_eq!(raced, vec![(6, 0, 0.0), (6, 7, 7.0), (6, 31, 31.0)]);
    assert_eq!(p.dropped.len(), 1, "{:?}", p.dropped);
    assert!(p.dropped[0].contains("32"), "{:?}", p.dropped);
    assert_eq!(H2Flag::RaceCheckpoint.raw(), 6);
}

#[test]
fn a_plan_replaces_the_base_scenarios_spawns_and_flags_and_empties_its_items() {
    use crate::apply::apply;
    use crate::placements::*;
    use scenario_edit::{BlockKind, Scenario, Value};
    use std::io::Cursor;
    let mut base =
        map::Map::from_reader(Cursor::new(scenario_edit::fixture::fixture_at_end())).unwrap();
    let mut s = Scenario::read(&mut base).unwrap();
    let plan = Plan {
        spawns: (0..5)
            .map(|i| Spawn {
                position: [i as f32, 1.0, 2.0],
                facing: 0.5,
                team: (i % 2) as u16,
            })
            .collect(),
        flags: vec![Flag {
            position: [9.0, 9.0, 9.0],
            facing: 1.0,
            kind: H2Flag::TeleporterSource,
            team: 3,
        }],
        ..Default::default()
    };
    let done = apply(&mut s, &plan).unwrap();
    assert_eq!(done.counts, [5, 1, 0]);
    assert!(done.unresolved.is_empty());
    assert_eq!(done.removed, 3, "two weapons and a scenery");
    // Saved through the editor's writer, read back from the bytes.
    let mut out = Cursor::new(Vec::new());
    scenario_edit::save::write_patched(&mut base, &s, &mut out).unwrap();
    let mut m = map::Map::from_reader(Cursor::new(out.into_inner())).unwrap();
    let back = Scenario::read(&mut m).unwrap();
    let k = BlockKind::StartingLocations;
    assert_eq!(back.block(k).len(), 5);
    assert_eq!(
        back.get(k, 4, "position").unwrap(),
        Value::Vec3([4.0, 1.0, 2.0])
    );
    assert_eq!(back.get(k, 3, "team").unwrap(), Value::Int(1));
    let f = BlockKind::NetgameFlags;
    assert_eq!(back.get(f, 0, "type").unwrap(), Value::Int(7));
    assert_eq!(back.get(f, 0, "team").unwrap(), Value::Int(3));
    assert_eq!(
        back.get(f, 0, "identifier").unwrap(),
        Value::Int(3),
        "the channel Halo 2 pairs by"
    );
    // A teleporter is in play whatever the flag count; it has no flags.
    assert_eq!(back.get(f, 0, "flags").unwrap(), Value::Int(0));
    let e = BlockKind::NetgameEquipment;
    assert!(back.block(e).is_empty());
    assert!(back.block(BlockKind::Weapons).is_empty());
}

/// Every flag of a Halo 1 map is one the game takes: Halo 1 has no flags on
/// its netgame flags, and Halo 2 skips a stand without them.
#[test]
fn a_written_flag_is_in_play() {
    use crate::apply::apply;
    use crate::placements::{Flag, H2Flag, Plan};
    use scenario_edit::layout::flag_rules::{in_play, needed};
    use scenario_edit::{BlockKind, Scenario};
    let bytes = scenario_edit::fixture::fixture_at_end();
    let mut base = map::Map::from_reader(std::io::Cursor::new(bytes)).unwrap();
    let mut s = Scenario::read(&mut base).unwrap();
    let kinds = [H2Flag::CtfFlagSpawn, H2Flag::CtfFlagReturn, H2Flag::OddballSpawn];
    let plan = Plan {
        flags: kinds
            .map(|kind| Flag { position: [1.0; 3], facing: 0.0, kind, team: 1 })
            .to_vec(),
        ..Default::default()
    };
    apply(&mut s, &plan).unwrap();
    let flags = |i| s.get(BlockKind::NetgameFlags, i, "flags").unwrap().as_int().unwrap() as u16;
    for (i, kind) in kinds.into_iter().enumerate() {
        assert_eq!(flags(i), needed(kind.raw(), 1), "{kind:?}");
    }
    assert!(in_play(flags(0), 0) && in_play(flags(0), 1), "a team's stand");
    assert!((0..3).all(|n| in_play(flags(1), n)), "a goal");
}

