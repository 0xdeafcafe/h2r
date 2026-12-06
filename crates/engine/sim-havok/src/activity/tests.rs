use super::*;
use sim_world::World;

fn entry() -> Entry {
    Entry {
        links: [u32::MAX; 4],
        since: u32::MAX,
        ..Entry::default()
    }
}

fn f(v: f32) -> u32 {
    v.to_bits()
}

/// A 30 Hz clock at tick 1000 with two seconds of idle allowed.
fn env() -> Env {
    Env {
        clock: Clock {
            rate: 30,
            length: f(1.0 / 30.0),
            tick: 1000,
        },
        idle: f(2.0),
        far: f(1.0e9),
        linked_scale: f(0.25),
    }
}

fn activity(entries: &[(u16, Entry)]) -> Activity {
    // Slots keep their numbers: a free slot below a later one stays free.
    let high = entries.iter().map(|(i, _)| *i + 1).max().unwrap_or(0);
    let mut parts: Vec<(u16, Option<Entry>)> = (0..high).map(|_| (0, None)).collect();
    for (i, e) in entries {
        parts[*i as usize] = (0x8000 + *i, Some(e.clone()));
    }
    let scan = parts
        .iter()
        .position(|(s, _)| *s == 0)
        .unwrap_or(parts.len()) as u32;
    Activity {
        pool: Pool::from_parts(64, 0x9000, scan, parts).unwrap(),
        order: Vec::new(),
    }
}

#[test]
fn an_entry_round_trips_through_its_record() {
    let e = Entry {
        rank: 3,
        distance: f(2.5),
        held: 1,
        idle: -5,
        kind: 2,
        component: 0x1234_5678,
        links: [1, u32::MAX, 3, u32::MAX],
        point: [f(1.0), f(2.0), f(3.0)],
        since: 940,
    };
    let mut w = Writer::new();
    e.write(&mut w);
    let bytes = w.finish();
    let mut r = Reader::new(&bytes);
    assert_eq!(Entry::read(&mut r).unwrap(), e);
    r.end(kind::ACTIVITY).unwrap();
}

#[test]
fn the_sort_is_ascending_and_a_permutation() {
    for n in [0usize, 1, 2, 7, 8, 9, 30, 100] {
        let keys: Vec<u32> = (0..n as u32)
            .map(|k| k.wrapping_mul(2_654_435_761) % 17)
            .collect();
        let mut a: Vec<u32> = (0..n as u32).collect();
        sort(&mut a, &mut |x, y| keys[x as usize] > keys[y as usize]);
        let sorted: Vec<u32> = a.iter().map(|&i| keys[i as usize]).collect();
        assert!(sorted.windows(2).all(|w| w[0] <= w[1]), "{n}: {sorted:?}");
        let mut seen = a.clone();
        seen.sort();
        assert_eq!(seen, (0..n as u32).collect::<Vec<_>>());
    }
}

#[test]
fn nearest_is_the_least_squared_distance() {
    let point = [f(1.0), f(0.0), f(7.0)];
    let player = [f(1.0), f(2.0), f(3.0)];
    assert_eq!(
        f32::from_bits(nearest(point, 0, f(1.0e9), &[player])),
        0.0 + 4.0 + 16.0
    );
    assert_eq!(
        f32::from_bits(nearest(point, 3, f(1.0e9), &[])),
        1.0e9,
        "no player: the start"
    );
    let closer = [f(1.0), f(0.0), f(6.0)];
    assert_eq!(
        f32::from_bits(nearest(point, 1, f(1.0e9), &[player, closer])),
        1.0
    );
}

#[test]
#[should_panic(expected = "0x22a560 kind 0x4")]
fn a_kind_past_the_table_is_named() {
    nearest([0; 3], 4, 0, &[]);
}

#[test]
fn an_unlinked_entry_never_seen_is_released() {
    let mut a = activity(&[(0, entry())]);
    let h = Handle::new(0x8000, 0);
    assert_eq!(
        a.step(0, &env(), false),
        Step::Release {
            index: 0,
            handle: h
        }
    );
    assert_eq!(a.pool.get(h).unwrap().idle, 1, "the idle count still gains");
    assert_eq!(a.next_live(0), None);
}

#[test]
fn idle_time_releases_after_two_seconds() {
    let mut e = entry();
    e.links[0] = 5;
    e.idle = 58;
    let mut a = activity(&[(2, e)]);
    assert_eq!(
        a.step(2, &env(), false),
        Step::Distance { index: 2 },
        "59 ticks"
    );
    assert!(
        matches!(a.step(2, &env(), false), Step::Release { index: 2, .. }),
        "60 ticks"
    );
    let h = a.pool.handle_at(2).unwrap();
    a.pool.get_mut(h).unwrap().idle = 0x7e;
    a.step(2, &env(), false);
    assert_eq!(a.pool.get(h).unwrap().idle, 0x7e, "the count stops at 0x7e");
}

#[test]
fn an_unlinked_entry_waits_from_its_last_tick() {
    let mut e = entry();
    e.since = 940;
    let mut a = activity(&[(0, e)]);
    assert_eq!(
        a.step(0, &env(), false),
        Step::Distance { index: 0 },
        "60 ticks is not over 60"
    );
    let h = a.pool.handle_at(0).unwrap();
    {
        let e = a.pool.get_mut(h).unwrap();
        e.since = 939;
        e.idle = 0;
    }
    assert!(matches!(a.step(0, &env(), false), Step::Release { .. }));
}

#[test]
fn a_held_awake_entry_updates_and_an_asleep_one_idles() {
    let mut e = entry();
    e.held = 1;
    e.idle = 30;
    e.component = 3;
    let mut a = activity(&[(1, e)]);
    let h = a.pool.handle_at(1).unwrap();
    assert_eq!(
        a.step(1, &env(), true),
        Step::Update {
            index: 1,
            handle: h
        }
    );
    assert_eq!(a.pool.get(h).unwrap().idle, 0);
    assert_eq!(a.pool.get(h).unwrap().component_index(), 3);
    a.step(1, &env(), false);
    assert_eq!(
        a.pool.get(h).unwrap().idle,
        1,
        "held but asleep counts idle"
    );
}

#[test]
fn a_linked_distance_is_scaled() {
    let mut e = entry();
    e.point = [f(1.0), f(2.0), f(5.0)];
    let mut a = activity(&[(0, e)]);
    let h = a.pool.handle_at(0).unwrap();
    let player = [f(1.0), f(2.0), f(3.0)];
    a.distance(0, &env(), &[player]);
    assert_eq!(f32::from_bits(a.pool.get(h).unwrap().distance), 4.0);
    a.pool.get_mut(h).unwrap().links[3] = 0;
    a.distance(0, &env(), &[player]);
    assert_eq!(f32::from_bits(a.pool.get(h).unwrap().distance), 1.0);
}

#[test]
fn the_ranks_are_nearest_first() {
    let mut es = Vec::new();
    for (i, d) in [(0u16, 1.0f32), (1, 9.0), (3, 4.0)] {
        let mut e = entry();
        e.distance = f(d);
        es.push((i, e));
    }
    let mut a = activity(&es);
    a.rank();
    let slots: Vec<u32> = a.order.iter().map(|h| h & 0xffff).collect();
    assert_eq!(slots, [0, 3, 1]);
    let ranks: Vec<u8> = [0u16, 1, 3]
        .iter()
        .map(|i| a.pool.get(a.pool.handle_at(*i).unwrap()).unwrap().rank)
        .collect();
    assert_eq!(ranks, [0, 2, 1]);
    assert_eq!(a.last(), 2);
}

#[test]
fn an_empty_pool_ranks_nothing() {
    let mut a = Activity::default();
    a.rank();
    assert_eq!(a.last(), u32::MAX);
}

#[test]
fn the_world_saves_the_activity_pool_and_restores_it_into_the_shared_copy() {
    let mut e = entry();
    e.distance = f(3.0);
    let mut a = activity(&[(0, e.clone()), (2, e)]);
    a.rank();
    let shared = Shared::new(Mutex::new(a));
    let mut world = World::new(1);
    world
        .attach(Box::new(ActivityStore(Arc::clone(&shared))))
        .expect("a world without one takes the store");
    let saved = world.save();
    let hash = world.sim_hash();
    let other = Shared::default();
    let mut w2 = World::new(1);
    w2.attach(Box::new(ActivityStore(Arc::clone(&other))))
        .unwrap();
    w2.restore_into(&saved).unwrap();
    assert_eq!(*lock(&other), *lock(&shared));
    assert_eq!(w2.sim_hash(), hash);
    assert_eq!(w2.save(), saved);
}

#[test]
fn another_version_and_trailing_bytes_are_refused_by_name() {
    let bytes = Activity::default().encode();
    assert_eq!(
        Activity::decode(VERSION + 1, &bytes),
        Err(RestoreError::SectionVersion {
            kind: kind::ACTIVITY,
            version: VERSION + 1
        })
    );
    let mut long = bytes;
    long.push(0);
    assert_eq!(
        Activity::decode(VERSION, &long),
        Err(RestoreError::Trailing {
            kind: kind::ACTIVITY
        })
    );
}
