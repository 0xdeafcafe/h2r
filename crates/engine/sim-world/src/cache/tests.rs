use super::*;
use crate::World;

fn cache() -> Cache {
    Cache {
        on: true,
        live: true,
        accepting: true,
        starts: 9,
        frame: 41,
        ticks: 7,
        entries: Pool::new(32, 0x6563),
        placed: Pool::new(16, 0x706c),
        requests: Pool::new(16, 0x7271),
        ..Cache::default()
    }
}

/// Requests `(priority, target has an entry)`.
fn requests(c: &mut Cache, of: &[(u32, bool)]) -> Vec<u32> {
    let mut bound = Vec::new();
    for (i, &(priority, has)) in of.iter().enumerate() {
        let target = 0x1000 + 0x10 * i as u32;
        c.requests.alloc(Request { priority, target }).unwrap();
        if has {
            bound.push(target);
        }
    }
    bound
}

#[derive(Debug, PartialEq, Eq)]
enum Act {
    Place(u32, u32),
    Free(u32),
}

/// The two passes as the engine's glue drives them; `place_ok` answers
/// every place.
fn start(c: &mut Cache, bound: &[u32], place_ok: bool) -> Vec<Act> {
    let mut acts = Vec::new();
    if !c.can_start(0) {
        return acts;
    }
    let mut count = c.started();
    for first in [true, false] {
        let mut from = 0;
        loop {
            let (at, handle) = match c
                .next_request(first, from, count, |t| Ok::<_, ()>(bound.contains(&t)))
                .unwrap()
            {
                Next::Stop => break,
                Next::Skip { at } => {
                    from = at + 1;
                    continue;
                }
                Next::Free { at, handle } => {
                    acts.push(Act::Free(at));
                    (at, handle)
                }
                Next::Place {
                    at,
                    handle,
                    priority,
                    target,
                } => {
                    acts.push(Act::Place(priority, target));
                    from = at + 1;
                    if !place_ok {
                        continue;
                    }
                    (at, handle)
                }
            };
            from = at + 1;
            c.free_request(handle).unwrap();
            count += 1;
        }
    }
    acts
}

#[test]
fn off_changes_nothing() {
    for (on, live) in [(false, true), (true, false)] {
        let mut c = cache();
        c.on = on;
        c.live = live;
        assert!(!c.begin_frame());
        assert_eq!((c.starts, c.frame, c.bounds), (9, 41, [0; BOUNDS]));
    }
}

#[test]
fn the_frame_steps_and_the_bounds_reset() {
    let mut c = cache();
    assert!(c.begin_frame());
    assert_eq!((c.starts, c.frame, c.bounds), (0, 42, [AGE_MAX; BOUNDS]));
    c.end_frame();
    assert_eq!(c.ticks, 8);
}

#[test]
fn the_frame_wraps_by_renormalising_ages() {
    let mut c = cache();
    let a = c.entries.alloc(Entry { age: 0x7fff_fff0 }).unwrap();
    let skipped = c.entries.alloc(Entry { age: 1 }).unwrap();
    let b = c.entries.alloc(Entry { age: 5 }).unwrap();
    c.entries.free(skipped).unwrap();
    c.frame = AGE_MAX;
    assert!(c.begin_frame());
    assert_eq!(c.frame, 0x101);
    assert_eq!(c.entries.get(a).unwrap().age, 0x100 - 0xf);
    assert_eq!(c.entries.get(b).unwrap().age, 0);
}

#[test]
fn requests_free_or_place_in_two_passes() {
    let mut c = cache();
    let bound = requests(&mut c, &[(0, true), (1, false), (2, false)]);
    let acts = start(&mut c, &bound, true);
    assert_eq!(
        acts,
        [Act::Place(1, 0x1010), Act::Free(0), Act::Place(2, 0x1020)],
        "pass one places request 1 (priority 1); pass two frees 0 and places 2 at its own"
    );
    assert!(c.requests.is_empty());
}

#[test]
fn eight_started_stop_the_passes_and_a_refused_place_keeps_the_request() {
    let mut c = cache();
    for _ in 0..8 {
        c.placed.alloc(Placed { started: true }).unwrap();
    }
    let bound = requests(&mut c, &[(1, false)]);
    assert!(start(&mut c, &bound, true).is_empty());
    let mut c = cache();
    c.placed.alloc(Placed { started: false }).unwrap();
    let bound = requests(&mut c, &[(1, false)]);
    assert_eq!(c.started(), 0, "a finished read does not count");
    assert_eq!(
        start(&mut c, &bound, false),
        [Act::Place(1, 0x1000), Act::Place(1, 0x1000)]
    );
    assert_eq!(c.requests.len(), 1, "kept");
}

#[test]
fn a_target_is_asked_about_only_when_its_request_is_taken() {
    let mut c = cache();
    requests(&mut c, &[(0, false), (1, false)]);
    let mut asked = Vec::new();
    let next = c.next_request(true, 0, 0, |t| {
        asked.push(t);
        Ok::<_, ()>(false)
    });
    assert_eq!(next, Ok(Next::Skip { at: 0 }));
    assert!(asked.is_empty(), "priority 0 is skipped in the first pass");
    let next = c.next_request(true, 1, 0, |t| {
        asked.push(t);
        Err(())
    });
    assert_eq!(
        next,
        Err(()),
        "a fault in the target's memory is the caller's"
    );
    assert_eq!(asked, [0x1010]);
}

#[test]
fn a_full_queue_or_a_closed_array_starts_nothing() {
    let mut c = cache();
    assert!(c.can_start(0x19));
    assert!(!c.can_start(0x1a));
    c.accepting = false;
    assert!(!c.can_start(0));
}

#[test]
fn encode_round_trips() {
    let mut c = cache();
    requests(&mut c, &[(1, true), (3, false)]);
    c.placed.alloc(Placed { started: true }).unwrap();
    c.entries.alloc(Entry { age: 12 }).unwrap();
    let back = Cache::decode(VERSION, &c.encode()).unwrap();
    assert_eq!(back, c);
    assert_eq!(
        Cache::decode(VERSION + 1, &c.encode()),
        Err(RestoreError::SectionVersion {
            kind: kind::CACHE,
            version: VERSION + 1
        })
    );
    let mut long = c.encode();
    long.push(0);
    assert_eq!(
        Cache::decode(VERSION, &long),
        Err(RestoreError::Trailing { kind: kind::CACHE })
    );
}

#[test]
fn the_world_saves_the_cache_and_restores_it_in_place() {
    let shared = Shared::default();
    *lock(&shared) = cache();
    requests(&mut lock(&shared), &[(1, false)]);
    let mut world = World::new(1);
    world
        .attach(Box::new(CacheStore(Arc::clone(&shared))))
        .unwrap();
    let saved = world.save();
    let hash = world.sim_hash();
    lock(&shared).begin_frame();
    assert_ne!(world.sim_hash(), hash);
    world.restore_into(&saved).unwrap();
    assert_eq!(world.sim_hash(), hash);
    assert_eq!(lock(&shared).frame, 41);
}
