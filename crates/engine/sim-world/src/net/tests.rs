use super::*;
use crate::World;

fn net(level: f32, count: i32) -> Net {
    Net {
        level,
        level_at: 9_000,
        count,
        count_at: 9_800,
        ..Net::default()
    }
}

fn inputs() -> LevelInputs {
    LevelInputs {
        now: 10_000,
        every: 500,
        low: 2.0,
        one: 1.0,
    }
}

#[test]
fn both_levels_fall_on_the_clock() {
    let mut n = net(4.0, 3);
    assert_eq!(n.step_level(inputs()), Some(false), "3 is not under 2");
    n.step_count(10_000, 100);
    assert_eq!((n.level, n.level_at), (3.0, 10_000));
    assert_eq!((n.count, n.count_at), (2, 10_000));
    assert_eq!((n.changed, n.last), (true, 10_000));
}

#[test]
fn under_the_low_mark_the_net_update_is_asked_for() {
    let mut n = net(1.5, 1);
    assert_eq!(n.step_level(inputs()), Some(true));
    n.step_count(10_000, 100);
    assert_eq!(n.level.to_bits(), 0x3f00_0000);
    assert_eq!(n.count, 0);
}

#[test]
fn the_level_floors_at_zero() {
    let mut n = net(0.5, 0);
    assert_eq!(n.step_level(inputs()), Some(true));
    assert_eq!(n.level.to_bits(), 0);
}

#[test]
fn too_soon_only_stamps_the_last() {
    let mut n = Net {
        level_at: 9_600,
        count_at: 9_950,
        ..net(4.0, 3)
    };
    assert_eq!(n.step_level(inputs()), None);
    assert!(!n.step_count(10_000, 100));
    assert_eq!((n.level, n.count), (4.0, 3));
    assert_eq!((n.changed, n.last), (false, 10_000));
}

#[test]
fn an_empty_level_and_count_do_not_fall() {
    let mut n = net(0.0, 0);
    assert_eq!(n.step_level(inputs()), None);
    assert!(!n.step_count(10_000, 100));
    assert_eq!((n.level_at, n.count_at, n.changed), (9_000, 9_800, false));
}

#[test]
fn the_clock_wraps_as_unsigned() {
    let mut n = Net {
        level_at: u32::MAX - 100,
        ..net(4.0, 0)
    };
    n.step_level(LevelInputs {
        now: 600,
        ..inputs()
    });
    assert_eq!(n.level, 3.0, "700 ms have passed");
}

#[test]
fn encode_round_trips_and_refuses_another_version() {
    let n = net(2.5, 7);
    assert_eq!(Net::decode(VERSION, &n.encode()), Ok(n));
    assert_eq!(
        Net::decode(VERSION + 1, &n.encode()),
        Err(RestoreError::SectionVersion {
            kind: kind::NET,
            version: VERSION + 1
        })
    );
    assert_eq!(
        Net::decode(VERSION, &n.encode()[1..]),
        Err(RestoreError::Truncated)
    );
}

#[test]
fn the_world_saves_the_net_levels_and_restores_them_in_place() {
    let shared = Shared::default();
    *lock(&shared) = net(4.0, 3);
    let mut world = World::new(1);
    world
        .attach(Box::new(NetStore(Arc::clone(&shared))))
        .unwrap();
    let saved = world.save();
    let hash = world.sim_hash();
    lock(&shared).step_count(10_000, 100);
    assert_ne!(world.sim_hash(), hash);
    world.restore_into(&saved).unwrap();
    assert_eq!(world.sim_hash(), hash);
    assert_eq!(lock(&shared).count, 3);
}
