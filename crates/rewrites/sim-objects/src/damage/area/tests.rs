//! The kernel by hand. The differential against the lifted `d6c80` is
//! `sim_bridge::sim_damage_area`'s.

use super::*;
use crate::lights::block_on;

fn h(n: u32) -> Datum {
    Datum(0xe200_0000 | n)
}

#[derive(Default)]
struct Fake {
    def: AreaDef,
    point: [f32; 3],
    listed: Vec<Datum>,
    slots: Vec<(bool, Option<Datum>)>,
    parents: Vec<(Datum, Datum)>,
    spheres: Vec<(Datum, [f32; 3], f32)>,
    dead: Vec<Datum>,
    no_slot: Vec<Datum>,
    silent: bool,
    log: Vec<String>,
    queried: Option<(u32, f32, usize)>,
}

impl AreaHost for Fake {
    fn def(&self) -> AreaDef {
        self.def
    }
    fn point(&self) -> [f32; 3] {
        self.point
    }
    fn mark_used(&mut self) {
        self.log.push("used".into());
    }
    fn set_cursor(&mut self, _: i32) {}
    async fn query(&mut self, mode: u32, radius: f32, limit: usize) -> i32 {
        self.queried = Some((mode, radius, limit));
        self.listed.len() as i32
    }
    fn list_get(&self, i: usize) -> Datum {
        self.listed[i]
    }
    fn list_set(&mut self, i: usize, v: Datum) {
        assert_eq!(i, self.listed.len());
        self.listed.push(v);
    }
    fn slot_count(&self) -> i32 {
        self.slots.len() as i32
    }
    fn slot_live(&self, s: i32) -> bool {
        self.slots[s as usize].0
    }
    fn slot_object(&self, s: i32) -> Option<Datum> {
        self.slots[s as usize].1.or(Some(Datum::NONE))
    }
    fn parent(&self, x: Datum) -> Datum {
        self.parents.iter().find(|p| p.0 == x).map_or(Datum::NONE, |p| p.1)
    }
    fn sphere(&self, x: Datum) -> ([f32; 3], f32) {
        let s = self.spheres.iter().find(|s| s.0 == x).unwrap();
        (s.1, s.2)
    }
    async fn lookup(&mut self, x: Datum, mask: u32) -> u32 {
        assert_eq!(mask, 3);
        if self.dead.contains(&x) { 0 } else { x.0 }
    }
    fn has_slot(&self, found: u32) -> bool {
        !self.no_slot.contains(&Datum(found))
    }
    fn snapshot(&mut self) {}
    async fn apply(&mut self, x: Datum) {
        self.log.push(format!("apply {:#x}", x.0));
    }
    fn mode_is_silent(&self) -> bool {
        self.silent
    }
    async fn after(&mut self) {
        self.log.push("after".into());
    }
}

fn def() -> AreaDef {
    AreaDef { r04: 1.0, r58: 2.0, r68: 3.0, r64: 3.0, flags: 0 }
}

#[test]
fn the_radius_is_the_largest_and_the_query_gets_the_mode() {
    let mut f = Fake { def: AreaDef { r04: 9.0, flags: 2, ..def() }, ..Default::default() };
    block_on(area(&mut f, &AreaLimits::RETAIL, Datum::NONE));
    assert_eq!(f.queried, Some((3, 9.0, 0x40)));
    let mut f = Fake { def: AreaDef { r04: 0.5, r58: 7.0, ..def() }, ..Default::default() };
    block_on(area(&mut f, &AreaLimits::RETAIL, Datum::NONE));
    assert_eq!(f.queried, Some((0, 7.0, 0x40)));
}

#[test]
fn the_answer_is_the_first_live_else_the_last_applied() {
    let mut f = Fake { def: def(), listed: vec![h(1), h(2), h(3)], dead: vec![h(1)], ..Default::default() };
    // h(1) is dead (no lookup), then h(2) becomes the first answer, and h(3)
    // replaces it: a live lookup with a slot.
    let got = block_on(area(&mut f, &AreaLimits::RETAIL, h(9)));
    assert_eq!(got, h(3));
    assert_eq!(f.log, ["used", "apply 0xe2000001", "apply 0xe2000002", "apply 0xe2000003", "after"]);

    let mut f = Fake { def: def(), listed: vec![h(1), h(2)], dead: vec![h(1), h(2)], silent: true, ..Default::default() };
    assert_eq!(block_on(area(&mut f, &AreaLimits::RETAIL, h(9))), h(2));
    assert!(!f.log.contains(&"after".to_string()));
}

#[test]
fn the_skipped_object_is_not_applied_and_the_live_flag_filters() {
    let mut f = Fake { def: AreaDef { flags: 2, ..def() }, listed: vec![h(1), h(2), h(3)], no_slot: vec![h(3)], ..Default::default() };
    let got = block_on(area(&mut f, &AreaLimits::RETAIL, h(1)));
    assert_eq!(got, h(2));
    assert_eq!(f.log, ["used", "apply 0xe2000002", "after"]);
}

#[test]
fn the_table_adds_objects_between_the_two_radii_while_there_is_room() {
    let near = h(10);
    let ring = h(11);
    let far = h(12);
    let child = h(13);
    let mut f = Fake {
        def: AreaDef { r64: 10.0, ..def() },
        slots: vec![(true, Some(near)), (false, Some(h(99))), (true, Some(ring)), (true, Some(far)), (true, Some(child))],
        parents: vec![(child, ring)],
        spheres: vec![
            (near, [1.0, 0.0, 0.0], 0.5),
            (ring, [6.0, 0.0, 0.0], 0.5),
            (far, [30.0, 0.0, 0.0], 0.5),
        ],
        ..Default::default()
    };
    block_on(area(&mut f, &AreaLimits::RETAIL, Datum::NONE));
    // near is within (0.5 + 3); ring is between; far is outside 10.5; the
    // child's topmost parent is the ring, so it is listed too.
    assert_eq!(f.listed, [ring, child]);

    // A list limit of one stops it after the ring.
    f.listed.clear();
    block_on(area(&mut f, &AreaLimits { list: 1 }, Datum::NONE));
    assert_eq!(f.listed, [ring]);
}

#[test]
fn a_radius_not_above_the_query_skips_the_table() {
    let mut f = Fake {
        def: AreaDef { r64: 3.0, ..def() },
        slots: vec![(true, Some(h(1)))],
        spheres: vec![(h(1), [6.0, 0.0, 0.0], 0.5)],
        ..Default::default()
    };
    block_on(area(&mut f, &AreaLimits::RETAIL, Datum::NONE));
    assert!(f.listed.is_empty());
}
