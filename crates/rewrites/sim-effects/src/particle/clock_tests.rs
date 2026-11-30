//! The system clock's leaves (`clock.rs`): the fade's ramp, observers and
//! floor, and a location's creation and link. Against the lifted originals:
//! `engine/tests/particle_clock_differential.rs`.

use std::collections::BTreeMap;

use super::clock::{FLOOR, Lod, Observer, ORIGIN_PTR, START_AT_1C, START_AT_2C, fade, link_location, new_location};
use super::records::{NONE, System};
use super::shape::Retail;
use super::table::ParticleTable;

/// A retail space of seeded words.
struct Words(BTreeMap<u32, u32>);

impl Retail for Words {
    fn byte(&self, at: u32) -> u8 {
        self.0.get(&(at & !3)).map_or(0, |w| (w >> (8 * (at & 3))) as u8)
    }
}

const ENTRY: u32 = 0x1000;

/// An entry that ramps in over 10..20 and out over 80..100, at 0.1 and 0.05 a unit.
fn space() -> Words {
    let mut w = BTreeMap::new();
    for (off, v) in [(0x18, 10.0f32), (0x1c, 10.0), (0x20, 0.1), (0x24, 100.0), (0x28, 20.0), (0x2c, 0.05)] {
        w.insert(ENTRY + off, v.to_bits());
    }
    w.insert(ORIGIN_PTR, 0x2000);
    for (i, v) in [1.0f32, 2.0, 3.0].into_iter().enumerate() {
        w.insert(0x2000 + 4 * i as u32, v.to_bits());
    }
    w.insert(START_AT_1C, 1.0f32.to_bits());
    w.insert(START_AT_2C, 0);
    Words(w)
}

fn lod_at(d: f32) -> Lod {
    Lod { observers: Some(vec![Observer { position: [d, 0.0, 0.0], scale: 1.0 }]), ..Lod::default() }
}

#[test]
fn the_fade_ramps_in_holds_and_ramps_out() {
    let r = space();
    let at = |d: f32| fade(&r, ENTRY, 0, &lod_at(d), [0.0; 3]);
    assert_eq!(at(5.0), 0.0, "inside the near distance");
    assert_eq!(at(15.0), 0.5, "half way up the ramp");
    assert_eq!(at(50.0), 1.0, "between the ramps");
    assert_eq!(at(90.0), 0.5, "half way down: (100 - 90) * 0.05");
    assert_eq!(at(120.0), 0.0, "past the far distance");
}

#[test]
fn the_fade_takes_the_nearest_observer_and_the_floor() {
    let r = space();
    let two = Lod {
        observers: Some(vec![Observer { position: [5.0, 0.0, 0.0], scale: 1.0 }, Observer { position: [50.0, 0.0, 0.0], scale: 1.0 }]),
        ..Lod::default()
    };
    assert_eq!(fade(&r, ENTRY, 0, &two, [0.0; 3]), 1.0);
    assert_eq!(fade(&r, ENTRY, 0, &lod_at(500.0), [0.0; 3]), 0.0);
    assert_eq!(fade(&r, ENTRY, FLOOR, &lod_at(500.0), [0.0; 3]), 1.0, "bit 10 floors it at one");
    assert_eq!(fade(&r, ENTRY, FLOOR, &Lod::default(), [0.0; 3]), 0.0, "no observer: nothing is measured");
    let always = Lod { always: true, ..Lod::default() };
    assert_eq!(fade(&r, ENTRY, 0, &always, [0.0; 3]), 1.0);
    let no_lod = Lod { no_lod: true, ..lod_at(500.0) };
    assert_eq!(fade(&r, ENTRY, 0, &no_lod, [0.0; 3]), 1.0);
}

#[test]
fn locations_link_at_the_end_of_the_systems_list() {
    let r = space();
    let mut table = ParticleTable::with_capacity(4, 4, 4);
    let mut sys = System::default();
    sys.set_word(0x30, NONE);
    sys.set_word(0x34, NONE);
    let system = table.systems.alloc(sys).unwrap();
    let mut stream = 1u32;
    let a = new_location(&mut table, &r, &mut stream, 7).unwrap();
    link_location(&mut table, system, a);
    let b = new_location(&mut table, &r, &mut stream, 8).unwrap();
    link_location(&mut table, system, b);
    let s = table.systems.get(system).unwrap();
    assert_eq!((s.word(0x30), s.word(0x34)), (a.raw(), b.raw()));
    assert_eq!(table.locations.get(a).unwrap().next(), b.raw());
    assert_eq!(table.locations.get(b).unwrap().next(), NONE);
    let rec = table.locations.get(a).unwrap();
    assert_eq!(rec.position(), [1.0, 2.0, 3.0], "the origin vector");
    assert_eq!(rec.emission(), 1.0);
    assert_eq!(rec.word(0x30), 7, "the frame counter");
    let drawn = 1u32.wrapping_mul(0x0019_660d).wrapping_add(0x3c6e_f35f);
    assert_eq!(rec.byte3(), (((drawn >> 16) * 0xff) >> 16) as u8, "the colour byte is the first draw");
}

#[test]
fn a_full_pool_makes_no_location_and_draws_nothing() {
    let r = space();
    let mut table = ParticleTable::with_capacity(4, 4, 1);
    let mut stream = 5u32;
    assert!(new_location(&mut table, &r, &mut stream, 0).is_some());
    let after_one = stream;
    assert!(new_location(&mut table, &r, &mut stream, 0).is_none());
    assert_eq!(stream, after_one);
}
