use std::collections::BTreeMap;

use super::scenario::*;
use super::*;

#[test]
fn behaviours_name_their_task() {
    assert_eq!(task(5), Some(GUARD));
    for b in [27, 28, 34, 35, 36, 39, 40] {
        assert_eq!(task(b), Some(SEARCH), "{b}");
    }
    assert_eq!((task(37), task(38)), (Some(PURSUIT), Some(PURSUIT)));
    assert_eq!((task(15), task(0), task(41)), (None, None, None));
}

/// Sparse little-endian memory; an address never written faults.
#[derive(Default)]
struct Mem(BTreeMap<u32, u8>);

impl Mem {
    fn put(&mut self, at: u32, bytes: &[u8]) -> &mut Self {
        for (i, b) in bytes.iter().enumerate() {
            self.0.insert(at + i as u32, *b);
        }
        self
    }
    fn put16(&mut self, at: u32, v: u16) -> &mut Self {
        self.put(at, &v.to_le_bytes())
    }
    fn put32(&mut self, at: u32, v: u32) -> &mut Self {
        self.put(at, &v.to_le_bytes())
    }
}

impl Read for Mem {
    fn read(&mut self, at: u32, out: &mut [u8]) -> Option<()> {
        for (i, b) in out.iter_mut().enumerate() {
            *b = *self.0.get(&(at + i as u32))?;
        }
        Some(())
    }
}

const SCNR: u32 = 0x1000;
const ORD: u32 = 0x2000;
const REFS: u32 = 0x3000;
const ZONE: u32 = 0x4000;
const AREAS: u32 = 0x5000;
const SQUAD: u32 = 0x0001_0007;

/// Order 0 is marked with search and guard alternates at 1 and 2; each order lists one ordinary area of zone
/// 0: order `i` area `i`, whose positions are `10 * i .. 10 * i + 5`.
fn scenario() -> Mem {
    let mut m = Mem::default();
    m.put32(SCNR + ORDERS, 3).put32(SCNR + ORDERS + 4, ORD);
    m.put32(SCNR + ZONES, 1).put32(SCNR + ZONES + 4, ZONE);
    m.put32(ZONE + ZONE_AREAS, 3).put32(ZONE + ZONE_AREAS + 4, AREAS);
    for i in 0..3u32 {
        let order = ORD + i * ORDER_BYTES;
        m.put(order, &[0; ORDER_BYTES as usize]);
        m.put32(order + PRIMARY, 1).put32(order + PRIMARY + 4, REFS + 8 * i);
        m.put(REFS + 8 * i, &[0; 8]).put16(REFS + 8 * i + 6, i as u16);
        let area = AREAS + i * AREA_BYTES;
        m.put(area, &[0; AREA_BYTES as usize]);
        m.put16(area + AREA_FIRST, 10 * i as u16).put16(area + AREA_COUNT, 5);
    }
    m.put16(ORD + DESCRIPTOR as u32, MARKER | SEARCH | GUARD).put16(ORD + FIRST as u32, 1);
    m
}

fn actor(behavior: u16) -> Actor {
    Actor { squad: SQUAD, behavior: Some(behavior), command: NONE, has_target: false, wants_target: false }
}

const OWN: Squad = Squad { order: 0, secondary: false, held: NONE };

fn pick(m: &mut Mem, walked: u32, squad: &Squad, a: Actor) -> Option<Selection> {
    select(m, SCNR, walked, squad, |_| Some(a)).map(|(read, s)| {
        assert_eq!(read, a);
        s
    })
}

#[test]
fn a_task_selects_its_alternate_list_and_its_positions() {
    let mut m = scenario();
    let search = pick(&mut m, SQUAD, &OWN, actor(34)).unwrap();
    assert_eq!(search.order, ORD + ORDER_BYTES);
    assert_eq!(search.areas, [Area { kind: 0, zone: 0, index: 1, row: AREAS + AREA_BYTES, flag0: false }]);
    let guard = pick(&mut m, SQUAD, &OWN, actor(5)).unwrap();
    assert_eq!((guard.order, guard.areas[0].index), (ORD + 2 * ORDER_BYTES, 2));
    assert_eq!(search.contains(&mut m, &actor(34), 12, false), Some(true));
    assert_eq!(search.contains(&mut m, &actor(34), 15, false), Some(false));
    assert_eq!(search.contains(&mut m, &actor(34), 22, false), Some(false));
    assert_eq!(search.contains(&mut m, &actor(34), 0x0001_000c, false), Some(false));
    assert_eq!(guard.contains(&mut m, &actor(5), 22, false), Some(true));
    // A list with no goal area still takes ordinary ones for a goal query.
    assert_eq!((search.mask(&actor(34), true), search.mask(&actor(34), false)), (5, 5));
    assert_eq!(search.mask(&Actor { wants_target: true, ..actor(34) }, false), 7);
    // An area whose flag bit 0 is set takes only actors with a target reference (`+0x26c`), and the other way round.
    m.put(AREAS + AREA_BYTES + AREA_FLAGS, &[1]);
    let search = pick(&mut m, SQUAD, &OWN, actor(34)).unwrap();
    assert_eq!(search.contains(&mut m, &actor(34), 12, false), Some(false));
    assert_eq!(search.contains(&mut m, &Actor { has_target: true, ..actor(34) }, 12, false), Some(true));
}

#[test]
fn a_goal_area_narrows_a_goal_query() {
    let mut m = scenario();
    m.put16(REFS + 8, 2);
    let search = pick(&mut m, SQUAD, &OWN, actor(34)).unwrap();
    assert_eq!((search.mask(&actor(34), true), search.mask(&actor(34), false)), (4, 5));
    assert_eq!(search.contains(&mut m, &actor(34), 12, true), Some(true));
}

#[test]
fn an_unmarked_order_is_refused_before_the_actor_is_read() {
    let never = |_: &mut Mem| -> Option<Actor> { panic!("the actor was read") };
    let mut m = scenario();
    m.put16(ORD + DESCRIPTOR as u32, 0);
    assert!(select(&mut m, SCNR, SQUAD, &OWN, never).is_none());
    let mut m = scenario();
    m.put(ORD + ORDER_FLAGS, &[LINKED]);
    assert!(select(&mut m, SCNR, SQUAD, &OWN, never).is_none());
    let mut m = scenario();
    assert!(select(&mut m, SCNR, SQUAD, &Squad { held: 2, ..OWN }, never).is_none());
    assert!(select(&mut m, SCNR, SQUAD, &Squad { secondary: true, ..OWN }, never).is_none());
    assert!(select(&mut m, SCNR, SQUAD, &Squad { order: 0xffff, ..OWN }, never).is_none());
    assert!(select(&mut m, SCNR, SQUAD, &Squad { order: 3, ..OWN }, never).is_none());
}

#[test]
fn anything_unusual_keeps_the_ordinary_walk() {
    let mut m = scenario();
    assert!(pick(&mut m, SQUAD, &OWN, actor(34)).is_some());
    // Not the actor's own squad (a linked walk), or no squad.
    assert!(pick(&mut m, 3, &OWN, actor(34)).is_none());
    assert!(pick(&mut m, NONE, &OWN, Actor { squad: NONE, ..actor(34) }).is_none());
    // A behaviour with no task, none at all, a task the order has no list for, a command script, an actor
    // that cannot be read.
    assert!(pick(&mut m, SQUAD, &OWN, actor(15)).is_none());
    assert!(pick(&mut m, SQUAD, &OWN, Actor { behavior: None, ..actor(34) }).is_none());
    assert!(pick(&mut m, SQUAD, &OWN, actor(37)).is_none());
    assert!(pick(&mut m, SQUAD, &OWN, Actor { command: 3, ..actor(34) }).is_none());
    assert!(select(&mut m, SCNR, SQUAD, &OWN, |_| None).is_none());
    // Rows out of range: an alternate past the block, an empty list, a bad kind, zone or area.
    let mut m = scenario();
    m.put32(SCNR + ORDERS, 2);
    assert!(pick(&mut m, SQUAD, &OWN, actor(5)).is_none());
    let mut m = scenario();
    m.put32(ORD + ORDER_BYTES + PRIMARY, 0);
    assert!(pick(&mut m, SQUAD, &OWN, actor(34)).is_none());
    for (at, v) in [(REFS + 8, 3), (REFS + 8 + 4, 1), (REFS + 8 + 6, 3)] {
        let mut m = scenario();
        m.put16(at, v);
        assert!(pick(&mut m, SQUAD, &OWN, actor(34)).is_none(), "{at:#x}");
    }
    // A fault anywhere is no selection.
    let mut m = scenario();
    m.0.remove(&(ORD + ORDER_BYTES + PRIMARY + 4));
    assert!(pick(&mut m, SQUAD, &OWN, actor(34)).is_none());
}

#[test]
fn records_read_at_their_offsets() {
    let mut a = vec![0u8; 0x888];
    a[0x30..0x34].copy_from_slice(&SQUAD.to_le_bytes());
    a[0x190..0x192].copy_from_slice(&1u16.to_le_bytes());
    a[0xd0..0xd2].copy_from_slice(&38u16.to_le_bytes());
    a[0x26c..0x270].copy_from_slice(&NONE.to_le_bytes());
    a[0x3f2] = 1;
    a[0x858..0x85c].copy_from_slice(&NONE.to_le_bytes());
    let read = Actor::read(&mut Bytes(&a), 0).unwrap();
    assert_eq!(read, Actor { squad: SQUAD, behavior: Some(38), command: NONE, has_target: false, wants_target: true });
    a[0x190..0x192].copy_from_slice(&(-1i16).to_le_bytes());
    assert_eq!(Actor::read(&mut Bytes(&a), 0).unwrap().behavior, None);
    assert_eq!(Actor::read(&mut Bytes(&a[..0x800]), 0), None);
    let mut s = vec![0u8; 0x98];
    s[0x2a..0x2c].copy_from_slice(&4u16.to_le_bytes());
    s[0x60] = 1;
    s[0x80..0x84].copy_from_slice(&NONE.to_le_bytes());
    assert_eq!(Squad::read(&mut Bytes(&s), 0), Some(Squad { order: 4, secondary: true, held: NONE }));
}
