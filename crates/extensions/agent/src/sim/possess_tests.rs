//! `unit.*`'s reads over invented guest memory: a unit found by its
//! scenario object name, a sample of its control, and a capture's ticks.
use super::*;
use guest_layout::testing::FakeGuest;

const SCENARIO: u32 = 0x1000;
const NAME_BLOCK: u32 = 0x2000;
const TABLE: u32 = 0x3000;

fn named(names: &[&str], handles: &[u32]) -> FakeGuest {
    let mut g = FakeGuest::new();
    g.put_u32(guest_layout::points::SCENARIO.base, SCENARIO);
    g.put_u32(SCENARIO + NAMES, names.len() as u32);
    g.put_u32(SCENARIO + NAMES + 4, NAME_BLOCK);
    g.map(NAME_BLOCK, 0x400);
    for (i, n) in names.iter().enumerate() {
        g.put(NAME_BLOCK + i as u32 * NAME_STRIDE, n.as_bytes());
    }
    g.put_u32(NAME_TABLE, TABLE);
    g.map(TABLE, object_names::limit() * 4);
    for (i, h) in handles.iter().enumerate() {
        g.put_u32(TABLE + 4 * i as u32, *h);
    }
    g
}

#[test]
fn a_unit_is_named_as_the_script_names_it() {
    let g = named(&["chief", "Elite_A"], &[0xe001_0004, 0xe002_0005]);
    assert_eq!(name_index(&g, "elite_a").unwrap(), 1);
    assert_eq!(named_handle(&g, 1).unwrap(), 0xe002_0005);
    // Past the table: no object, not a fault.
    assert_eq!(named_handle(&g, object_names::limit()).unwrap(), u32::MAX);
    let e = name_index(&g, "grunt").unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
    assert!(e.message.contains("chief, Elite_A"), "{}", e.message);
}

#[test]
fn without_a_scenario_or_a_table_there_is_nothing_to_name() {
    let mut g = FakeGuest::new();
    g.put_u32(guest_layout::points::SCENARIO.base, 0);
    assert_eq!(name_index(&g, "chief").unwrap_err().code, code::UNAVAILABLE);
    g.put_u32(NAME_TABLE, 0);
    assert_eq!(named_handle(&g, 0).unwrap(), u32::MAX);
}

#[test]
fn a_sample_reads_the_units_control_fields() {
    const BODY: u32 = 0x8000;
    let mut g = FakeGuest::new();
    g.map(BODY, 0x400);
    g.put_f32(BODY + field::THROTTLE, 1.0).put_f32(BODY + field::THROTTLE + 4, -0.5);
    g.put_f32(BODY + field::THROTTLE + 8, 9.0);
    g.put_u32(BODY + field::CONTROL_FLAGS, 0x0001_0002);
    for (at, v) in [(field::FACING, [1.0, 0.0, 0.0]), (field::AIMING, [0.0, 1.0, 0.0]), (field::LOOKING, [0.0, 0.0, 1.0])] {
        for (k, c) in v.into_iter().enumerate() {
            g.put_f32(BODY + at + 4 * k as u32, c);
        }
    }
    g.put_u8(BODY + field::WEAPON, 1).put_u8(BODY + field::SECOND_WEAPON, 0xff);
    let s = sample(&g, BODY).unwrap();
    assert_eq!(s.throttle, [1.0, -0.5], "the up throttle is not recorded");
    assert_eq!(s.flags, 0x0001_0002);
    assert_eq!((s.facing, s.aiming, s.looking), ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]));
    assert_eq!((s.weapon, s.second_weapon), (1, -1));
    assert!(sample(&FakeGuest::new(), BODY).is_err());
}

#[test]
fn a_capture_whose_unit_is_gone_stops_and_says_why() {
    let mut s = State {
        busy: false,
        possessed: None,
        capture: Some(Running {
            map_epoch: 2,
            unit: 0xe001_0004,
            first_tick: 10,
            samples: Vec::new(),
            stopped: None,
        }),
    };
    // No objects array: the unit does not resolve.
    tick(&mut s, &FakeGuest::new(), 2);
    let run = s.capture.as_ref().unwrap();
    assert!(run.samples.is_empty());
    assert!(run.stopped.as_deref().is_some_and(|w| w.contains("gone")));
    // A stopped capture takes no more ticks, and status says nothing runs.
    tick(&mut s, &FakeGuest::new(), 2);
    assert_eq!(status(&s)["capturing"], Value::Null);
}

#[test]
fn a_full_capture_stops_at_the_most_it_keeps() {
    let mut s = State {
        busy: false,
        possessed: None,
        capture: Some(Running {
            map_epoch: 2,
            unit: 1,
            first_tick: 0,
            samples: vec![Sample::default(); MAX_SAMPLES],
            stopped: None,
        }),
    };
    tick(&mut s, &FakeGuest::new(), 2);
    assert!(s.capture.unwrap().stopped.unwrap().contains("most"));
}

#[test]
fn players_are_named_player_n() {
    assert_eq!(player_index(None).unwrap(), 0);
    assert_eq!(player_index(Some("player.3")).unwrap(), 3);
    assert!(player_index(Some("sim.1")).is_err());
    assert!(player_index(Some("player.99")).is_err());
}

#[test]
fn a_capture_never_follows_a_reused_handle_into_another_map() {
    let mut s = State {
        capture: Some(Running {
            map_epoch: 2,
            unit: 1,
            first_tick: 0,
            samples: Vec::new(),
            stopped: None,
        }),
        ..State::default()
    };
    tick(&mut s, &FakeGuest::new(), 3);
    assert_eq!(s.capture.unwrap().stopped.as_deref(), Some("the map changed"));
}
