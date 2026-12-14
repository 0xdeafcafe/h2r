use agent_proto::player_bot::{FlagWaypoint, TriggerWaypoint};
use guest_layout::testing::FakeGuest;
use hs::fixture::Tables;

use super::*;

/// Invented type ids: a trigger volume symbol and the other types the
/// calls return (the walk reads names, not types).
const VOLUME: u16 = 20;
const SCRIPT: u16 = 10;
const VOID: u16 = 4;
const BOOLEAN: u16 = 5;
const OBJECTS: u16 = 21;
/// Builtin indices, made up: nothing here checks them against a catalog.
const BEGIN: u16 = 2;
const SLEEP_UNTIL: u16 = 3;
const TEST: u16 = 4;
const PLAYERS: u16 = 5;
const WAKE: u16 = 6;
const SAVE: u16 = 7;
const AI_ACTORS: u16 = 8;
const LIST_GET: u16 = 9;
const IF: u16 = 11;

/// `(volume_test_objects <volume> <who>)`, `who` built by the caller.
fn tested(t: &mut Tables, volume: &str, index: u32, who: Datum) -> Datum {
    let v = t.literal(VOLUME, volume, index);
    t.call(TEST, "volume_test_objects", BOOLEAN, &[v, who])
}

fn players(t: &mut Tables) -> Datum {
    t.call(PLAYERS, "players", OBJECTS, &[])
}

fn wait(t: &mut Tables, cond: Datum) -> Datum {
    t.call(SLEEP_UNTIL, "sleep_until", VOID, &[cond])
}

/// Scripts, in table order:
///
/// 0. `early` (dormant, never woken): waits on `tv_z` against the players.
/// 1. `mission` (startup): waits on `tv_b`; wakes `part_two`; saves;
///    waits on `tv_save` against an AI's actors (beside the save); waits
///    on `tv_c` against `(hero)`.
/// 2. `part_two` (dormant): waits on `tv_a` and on `tv_b` again.
/// 3. `hero` (static): `(list_get (players) 0)`, the player by another name.
/// 4. `enemies` (dormant): tests `tv_e` against actors, beside no save.
fn tables() -> Tables {
    let mut t = Tables::new();
    // early
    let p = players(&mut t);
    let z = tested(&mut t, "tv_z", 6, p);
    let early = wait(&mut t, z);
    t.script("early", 1, VOID, early);
    // mission
    let p = players(&mut t);
    let b = tested(&mut t, "tv_b", 1, p);
    let wait_b = wait(&mut t, b);
    let part = t.literal(SCRIPT, "part_two", 2);
    let wake = t.call(WAKE, "wake", VOID, &[part]);
    let save = t.call(SAVE, "game_save", VOID, &[]);
    let ai = t.call(AI_ACTORS, "ai_actors", OBJECTS, &[]);
    let s = tested(&mut t, "tv_save", 4, ai);
    let wait_s = wait(&mut t, s);
    let hero = t.script_call(3, "hero", OBJECTS, &[]);
    let c = tested(&mut t, "tv_c", 2, hero);
    let wait_c = wait(&mut t, c);
    let body = t.call(BEGIN, "begin", VOID, &[wait_b, wake, save, wait_s, wait_c]);
    t.script("mission", STARTUP, VOID, body);
    // part_two
    let p = players(&mut t);
    let a = tested(&mut t, "tv_a", 0, p);
    let wait_a = wait(&mut t, a);
    let p = players(&mut t);
    let b_again = tested(&mut t, "tv_b", 1, p);
    let wait_b2 = wait(&mut t, b_again);
    let body = t.call(BEGIN, "begin", VOID, &[wait_a, wait_b2]);
    t.script("part_two", 1, VOID, body);
    // hero
    let p = players(&mut t);
    let zero = t.value(7, 0);
    let get = t.call(LIST_GET, "list_get", OBJECTS, &[p, zero]);
    t.script("hero", 3, OBJECTS, get);
    // enemies
    let ai = t.call(AI_ACTORS, "ai_actors", OBJECTS, &[]);
    let e = tested(&mut t, "tv_e", 5, ai);
    let nothing = t.value(VOID, 0);
    let branch = t.call(IF, "if", VOID, &[e, nothing]);
    t.script("enemies", 1, VOID, branch);
    t
}

fn names(found: &[Found]) -> Vec<(&str, &str, Why)> {
    found
        .iter()
        .map(|f| (f.name.as_str(), f.script.as_str(), f.why))
        .collect()
}

#[test]
fn the_route_follows_the_order_the_scripts_wait_in() {
    let s = tables().scenario();
    let found = derive(&s, true);
    assert_eq!(
        names(&found),
        [
            ("tv_b", "mission", Why::Player),
            // Woken where `mission` wakes it, before the save after it.
            ("tv_a", "part_two", Why::Player),
            ("tv_save", "mission", Why::Save),
            // `(hero)` is the player: its body names `(players)`.
            ("tv_c", "mission", Why::Player),
            // Never woken: after everything reached from startup.
            ("tv_z", "early", Why::Player),
        ]
    );
    assert_eq!(
        found.iter().map(|f| f.volume).collect::<Vec<_>>(),
        [1, 0, 4, 2, 6],
        "the atoms' bits are the block indices"
    );
}

#[test]
fn without_saves_only_the_players_volumes_count() {
    let s = tables().scenario();
    let found = derive(&s, false);
    assert_eq!(
        found.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
        ["tv_b", "tv_a", "tv_c", "tv_z"]
    );
}

#[test]
fn every_volume_the_scripts_name_can_be_found_by_name() {
    let s = tables().scenario();
    let mut n = volume_names(&s);
    n.sort();
    let want: Vec<(u16, String)> = [
        (0, "tv_a"),
        (1, "tv_b"),
        (2, "tv_c"),
        (4, "tv_save"),
        (5, "tv_e"),
        (6, "tv_z"),
    ]
    .into_iter()
    .map(|(i, s)| (i, s.to_owned()))
    .collect();
    assert_eq!(n, want);
}

#[test]
fn a_box_has_its_centre_and_its_inside() {
    let b = VolumeBox::new([0.0; 3], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [2.0, 4.0, 6.0]).unwrap();
    assert_eq!(b.centre(), [1.0, 2.0, 3.0]);
    assert_eq!(b.floor(), [1.0, 2.0, 0.5], "half a unit up from the floor");
    assert!(b.contains([1.9, 3.9, 0.1]));
    assert!(!b.contains([2.1, 1.0, 1.0]));
    // Turned a quarter: forward +y, so left is -x.
    let b = VolumeBox::new([0.0; 3], [0.0, 2.0, 0.0], [0.0, 0.0, 1.0], [2.0, 4.0, 6.0]).unwrap();
    assert_eq!(b.centre(), [-2.0, 1.0, 3.0]);
    assert!(VolumeBox::new([0.0; 3], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 1.0]).is_none());
    assert!(VolumeBox::new([0.0; 3], [1.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0; 3]).is_none());
}

const SCENARIO: u32 = 0x0010_0000;
const VOLUMES: u32 = 0x0011_0000;
const FLAGS: u32 = 0x0012_0000;

/// A scenario with two volumes (0 a box 2x4x6 at the origin, 1 parented
/// to an object) and one cutscene flag `f_end` at (5, 6, 7).
fn guest() -> FakeGuest {
    let mut g = FakeGuest::new();
    g.put_u32(points::SCENARIO.base, SCENARIO)
        .put_u32(SCENARIO + TRIGGER_VOLUMES, 2)
        .put_u32(SCENARIO + TRIGGER_VOLUMES + 4, VOLUMES)
        .put_u32(SCENARIO + CUTSCENE_FLAGS, 1)
        .put_u32(SCENARIO + CUTSCENE_FLAGS + 4, FLAGS);
    let vec = |g: &mut FakeGuest, at: u32, v: [f32; 3]| {
        for (k, c) in v.iter().enumerate() {
            g.put_f32(at + 4 * k as u32, *c);
        }
    };
    g.put(VOLUMES, &[0; VOLUME_STRIDE as usize]);
    g.put_u16(VOLUMES + 4, 0xffff);
    vec(&mut g, VOLUMES + 0xc, [1.0, 0.0, 0.0]);
    vec(&mut g, VOLUMES + 0x18, [0.0, 0.0, 1.0]);
    vec(&mut g, VOLUMES + 0x24, [0.0, 0.0, 0.0]);
    vec(&mut g, VOLUMES + 0x30, [2.0, 4.0, 6.0]);
    let second = VOLUMES + VOLUME_STRIDE;
    g.put_u16(second + 4, 0);
    vec(&mut g, second + 0x30, [1.0, 1.0, 1.0]);
    g.put(FLAGS + 4, b"f_end\0");
    vec(&mut g, FLAGS + 0x24, [5.0, 6.0, 7.0]);
    g
}

#[test]
fn automatic_switches_keep_volume_indices_and_exclude_non_spatial_targets() {
    let mut g = guest();
    let links = 0x88000;
    g.put_u32(SCENARIO + 0x130, 3)
        .put_u32(SCENARIO + 0x134, links);
    for (i, volume) in [0, 1, u16::MAX].into_iter().enumerate() {
        let at = links + i as u32 * 14;
        g.put_u16(at, volume).put_u16(at + 2, i as u16).put_u16(at + 4, 1);
    }
    let mut record = [0; map::scenario_layout::cluster_switch::SIZE];
    assert!(map::scenario_layout::cluster_switch::mark(&mut record, 4..9));
    g.put(VOLUMES + VOLUME_STRIDE, &record);
    let boxes = trigger_volumes(&g).unwrap();
    let rows = automatic_switches(&g, &boxes).unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].centre, Some([1., 2., 3.]));
    assert_eq!(rows[1].clusters, Some([4, 9]));
    assert_eq!(rows[1].centre, None);
    assert_eq!((rows[2].from, rows[2].to, rows[2].centre), (2, 1, None));

    // An authored transfer still requires its original box as well as
    // the retained source clusters.
    let mut row = [0; map::scenario_layout::cluster_switch::SIZE];
    row[4..6].fill(0xff);
    row[0x40..0x42].fill(0xff);
    assert!(map::scenario_layout::cluster_switch::mark_transfer(
        &mut row,
        2..8
    ));
    g.put(VOLUMES + 6, &row[6..8])
        .put(VOLUMES + 0x40, &row[0x40..]);
    let transfers = automatic_switches(&g, &boxes).unwrap();
    assert_eq!(transfers[0].centre, Some([1., 2., 3.]));
    assert_eq!(transfers[0].clusters, Some([2, 8]));
}

#[test]
fn the_guest_gives_the_boxes_and_the_flags() {
    let g = guest();
    let boxes = trigger_volumes(&g).unwrap();
    assert_eq!(boxes.len(), 2);
    assert_eq!(boxes[0].unwrap().centre(), [1.0, 2.0, 3.0]);
    assert_eq!(boxes[1], None, "a parented volume has no world box");
    assert_eq!(
        cutscene_flags(&g).unwrap(),
        [("f_end".to_owned(), [5.0, 6.0, 7.0])]
    );
    assert!(trigger_volumes(&FakeGuest::new()).is_err(), "no scenario");
}

#[test]
fn a_volume_without_a_box_is_left_out_of_the_route() {
    let boxes = trigger_volumes(&guest()).unwrap();
    let mut t = Tables::new();
    let p = players(&mut t);
    let a = tested(&mut t, "tv_room", 0, p);
    let p = players(&mut t);
    let b = tested(&mut t, "tv_lift", 1, p);
    let body = t.call(BEGIN, "begin", VOID, &[a, b]);
    t.script("mission", STARTUP, VOID, body);
    let r = route_reply(&t.scenario(), &boxes, true);
    assert_eq!(r.route.len(), 1);
    assert_eq!(
        (
            r.route[0].trigger.as_str(),
            r.route[0].index,
            r.route[0].centre,
            r.route[0].why.as_str()
        ),
        ("tv_room", 0, [1.0, 2.0, 3.0], "player")
    );
    assert_eq!(r.left_out, ["tv_lift"]);
    assert_eq!((r.volumes, r.scripts), (2, 1));
}

#[test]
fn waypoints_are_found_by_point_trigger_and_flag() {
    let g = guest();
    let boxes = trigger_volumes(&g).unwrap();
    let flags = cutscene_flags(&g).unwrap();
    let names = vec![(0u16, "tv_room".to_owned()), (1, "tv_lift".to_owned())];
    let places = Places {
        boxes: &boxes,
        names: &names,
        flags: &flags,
    };
    let trigger = |t: NameOrIndex| Waypoint::Trigger(TriggerWaypoint { trigger: t });
    let got = resolve_in(
        &places,
        &[
            Waypoint::Point([9.0, 8.0, 7.0]),
            trigger(NameOrIndex::Name("TV_ROOM".into())),
            trigger(NameOrIndex::Index(0)),
            Waypoint::Flag(FlagWaypoint {
                flag: "f_end".into(),
            }),
        ],
    )
    .unwrap();
    let rows: Vec<(&str, [f32; 3], bool)> = got
        .iter()
        .map(|r| (r.label.as_str(), r.at, r.volume.is_some()))
        .collect();
    assert_eq!(
        rows,
        [
            ("point", [9.0, 8.0, 7.0], false),
            ("trigger tv_room", [1.0, 2.0, 3.0], true),
            ("trigger tv_room", [1.0, 2.0, 3.0], true),
            ("flag f_end", [5.0, 6.0, 7.0], false),
        ]
    );
    // What isn't there says so.
    for (bad, says) in [
        (
            trigger(NameOrIndex::Name("tv_gone".into())),
            "no trigger volume \"tv_gone\"",
        ),
        (trigger(NameOrIndex::Index(1)), "no box in world space"),
        (trigger(NameOrIndex::Index(9)), "past the 2"),
        (
            Waypoint::Flag(FlagWaypoint { flag: "x".into() }),
            "no cutscene flag",
        ),
        (Waypoint::Point([f32::NAN, 0.0, 0.0]), "not finite"),
    ] {
        let e = resolve_in(&places, &[bad]).unwrap_err();
        assert!(e.contains(says), "{e}");
    }
}
