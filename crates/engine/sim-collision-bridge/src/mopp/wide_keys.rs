//! Havok's level keys on a wide map (docs/engine/wide-geometry.md,
//! "Physics keys").
//!
//! A wide structure's guest collision BSP is empty, so a retail key (type
//! 1 a structure surface, 2 a placement, 5 a placement's surface) names
//! nothing the guest holds, and the lifted filter `0x001ef3e0` and getter
//! `0x001ef950` would read past empty blocks. On a wide map, a level
//! installed with its collidables ([`active`]), the two entries and the
//! ray's level callbacks answer every key here and never run the lifted
//! bodies:
//!
//! | Key | Kept ([`keeps`]) | Child ([`write_child`]) |
//! |---|---|---|
//! | type 7 naming a collidable with a polygon, no pane or a whole one | yes | its polygon, as [`sim_havok::structure::build_live_bits`] writes it |
//! | type 7 naming a broken pane (its bit clear in the guest's mask) | no | its polygon, should a caller ask |
//! | type 7 naming a pane whose mask word does not read | no: a gap, logged once | its polygon, should a caller ask |
//! | type 6, a live face still published | yes | the live face's polygon ([`super::live_child::write_face`]) |
//! | type 6, stale | no | the empty shape |
//! | type 7 naming nothing, any other type | no: a gap, logged once | the empty shape, a gap logged once |
//!
//! The program the level shape walks (the structure's MOPP) keys the
//! collidables, so its keys are type 7 ([`sim_collision::wide_level::physics`]).
//! The polygon is a live face's: flag 1, owner -1, surface flags 0, the
//! key in the surface word, no tail (`structure::LIVE_TAIL`), the
//! collidable's material row, its ring in the builder's winding.

use super::ray::callbacks::empty_shape;
use crate::glue::{Memory, Words as GuestWords};
use crate::preflight::CollisionMemory;
use runtime::GuestFault;
use sim_collision::live_faces;
use sim_collision::wide_level::{self, StructureGeo, physics};
use sim_havok::mem::{Journal, Words};
use sim_havok::structure::build_live_bits;
use std::sync::Arc;

/// The installed level's collidables: some on a wide map, none on a
/// retail one (one load of an atomic flag).
pub fn active() -> Option<Arc<StructureGeo>> {
    wide_level::structure_geo()
}

/// What a level key is on a wide map: one definition, in `sim-collision`
/// beside the collidables and the live faces it reads, which the native
/// level agents in `engine` share.
pub use sim_collision::wide_level::KeyAnswer as Answer;

/// What `key` is on a wide map whose collidables are `geo`, a pane's
/// state read from the guest's mask in `g` ([`wide_level::GuestPanes`]).
pub fn answer(g: &impl Memory, geo: &StructureGeo, key: u32) -> Answer {
    Answer::of(geo, key, &wide_level::GuestPanes(&GuestWords(g)))
}

/// Whether the level's filter keeps `key` on a wide map: a type 7 key
/// that names a collidable with a polygon (no pane, or a pane whose bit in
/// the guest's mask in `g` is set), or a live face still published. A
/// broken pane and a stale live key are dropped as on any map; any other
/// key is dropped and logged once as a gap: the level's program was not
/// written over the collidables, or a pane's mask word does not read.
pub fn keeps(g: &impl Memory, geo: &StructureGeo, key: u32) -> bool {
    wide_level::keeps(geo, key, &wide_level::GuestPanes(&GuestWords(g))).unwrap_or_else(|reason| logging::gap!(false, "physics: {reason}"))
}

struct View<'a, M>(&'a M);

impl<M: Memory> Words for View<'_, M> {
    fn get(&self, addr: u32) -> Option<u32> {
        self.0.u32(addr).ok()
    }
}

/// Collidable `key`'s polygon into `buffer` (not null). `false` when it
/// cannot be written: the builder refuses the ring (past
/// `structure::MAX_RING`), the radius word or the buffer is not plain
/// memory.
fn write_polygon(
    g: &mut impl CollisionMemory,
    key: u32,
    ring: &[[u32; 3]],
    material: u16,
    buffer: u32,
) -> Result<bool, GuestFault> {
    let writes = {
        let view = View(&*g);
        let mut j = Journal::new(&view);
        if build_live_bits(&mut j, buffer, key, ring.iter().copied(), material).is_err() {
            return Ok(false);
        }
        j.finish()
    };
    if writes.keys().any(|&at| !g.writable(at, 4)) {
        return Ok(false);
    }
    for (at, v) in writes {
        g.write_bytes(at, &v.to_le_bytes(), 1)?;
    }
    Ok(true)
}

/// The empty shape in `buffer`, as a rejected key gets it.
fn empty(g: &mut impl CollisionMemory, buffer: u32) {
    if empty_shape(g, buffer).is_err() {
        logging::gap!((), "physics: the empty shape cannot be written to {buffer:#010x} on a wide map");
    }
}

/// The child the level getter gives `key` in `buffer` (not null) on a wide
/// map: the collidable's polygon for a type 7 key, the live face's for a
/// type 6 key, and the empty shape for a stale live key, a type 7 key that
/// names nothing and every other type (a gap, logged once). A polygon that
/// cannot be written is a gap, and the empty shape is written instead.
pub fn write_child(g: &mut impl CollisionMemory, geo: &StructureGeo, key: u32, buffer: u32) -> Result<(), GuestFault> {
    match physics::key_type(key) {
        physics::KEY_TYPE => match geo.polygon(key) {
            Some((ring, material)) => {
                if !write_polygon(g, key, ring, material, buffer)? {
                    logging::gap!(
                        (),
                        "physics: wide key {key:#010x}: its polygon of {} points cannot be written to {buffer:#010x}; the empty shape instead",
                        ring.len()
                    );
                    empty(g, buffer);
                }
            }
            None => {
                logging::gap!(
                    (),
                    "physics: the level child of wide key {key:#010x}, which names no collidable with a polygon: the empty shape"
                );
                empty(g, buffer);
            }
        },
        live_faces::KEY_TYPE => {
            if !super::live_child::write_face(g, key, buffer)? {
                logging::gap!(
                    (),
                    "physics: live key {key:#010x}'s polygon cannot be written to {buffer:#010x} on a wide map; the empty shape instead"
                );
                empty(g, buffer);
            }
        }
        kind => {
            logging::gap!(
                (),
                "physics: the level child of key {key:#010x}, type {kind}, on a wide map: the empty shape"
            );
            empty(g, buffer);
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::mopp::ray::callbacks::data;
    use runtime::Guest;
    use runtime::guest::Permissions;
    use sim_havok::structure::{FEATURE_BITS, LIVE_TAIL, POLYGON_RADIUS, POLYGON_VTABLE};

    pub(crate) const ARENA: u32 = 0x0001_0000;
    pub(crate) const SHAPE: u32 = ARENA + 0x1000;
    pub(crate) const RADIUS: u32 = 0x3c23_d70a;
    pub(crate) const SENTINEL: u32 = 0x5a5a_5a5a;

    /// An arena, the radius word, and a buffer of sentinels.
    pub(crate) fn guest() -> Guest {
        let mut g = Guest::new();
        g.map(ARENA, 0x1_0000, 0, Permissions::RW).unwrap();
        g.map(0x0040_0000, 0x12_0000, 0x1_0000, Permissions::RW).unwrap();
        g.set_u32(POLYGON_RADIUS, RADIUS).unwrap();
        for at in (0..0x100).step_by(4) {
            g.set_u32(SHAPE + at, SENTINEL).unwrap();
        }
        g
    }

    pub(crate) fn bits(p: [f32; 3]) -> [u32; 3] {
        p.map(f32::to_bits)
    }

    /// Invented: a square, a surface with no ring, a triangle, then a
    /// placement of a definition with 65,536 surfaces, its last past the
    /// 16-bit edge of the collidable index.
    pub(crate) fn level() -> StructureGeo {
        let mut geo = StructureGeo::new();
        let square = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]].map(bits);
        let triangle = [[0.0, 0.0, 2.0], [0.0, 1.0, 2.0], [1.0, 0.0, 2.0]].map(bits);
        let mut order = physics::order(3, &[(1, 0x1_0000)]);
        let mut next = || order.next().unwrap();
        geo.push(next(), &square, 4).unwrap();
        geo.push(next(), &[], 5).unwrap();
        geo.push(next(), &triangle, 6).unwrap();
        for c in order {
            geo.push(c, &triangle, 7).unwrap();
        }
        geo
    }

    fn words(g: &Guest, at: u32, n: u32) -> Vec<u32> {
        (0..n).map(|i| g.u32(at + 4 * i).unwrap()).collect()
    }

    #[test]
    fn every_key_type_has_its_answer_on_a_wide_map() {
        let geo = level();
        let g = guest();
        assert_eq!(geo.len(), 3 + 0x1_0000);
        let last = physics::pack(0x1_0002).unwrap();
        let c = geo.collidable(0x1_0002).unwrap();
        assert_eq!((c.bsp, c.placement.get(), c.surface.get()), (1, 0, 0xffff));
        for (key, want) in [
            (0xe000_0000, Answer::Polygon),
            (0xe000_0001, Answer::Unknown), // no ring
            (0xe000_0002, Answer::Polygon),
            (last, Answer::Polygon),
            (physics::pack(3 + 0x1_0000).unwrap(), Answer::Unknown), // past the last
            (u32::MAX, Answer::Unknown),
            (0, Answer::Foreign(0)),
            (0x2000_0000, Answer::Foreign(1)), // surface 0 of the guest's empty BSP
            (0x4000_0000, Answer::Foreign(2)),
            (0x6000_0000, Answer::Foreign(3)),
            (0x8000_0000, Answer::Foreign(4)),
            (0xa001_0000, Answer::Foreign(5)),
        ] {
            assert_eq!(answer(&g, &geo, key), want, "{key:#010x}");
        }
        // A type 6 key no face holds is stale, on a wide map as on any.
        assert_eq!(answer(&g, &geo, live_faces::key(0xfff0, 3)), Answer::Stale);
        assert!(keeps(&g, &geo, 0xe000_0000) && keeps(&g, &geo, last));
        assert!(!keeps(&g, &geo, live_faces::key(0xfff0, 3)));
    }

    /// Invented: a structure pane (breakable 3, key 0), a placement's pane
    /// (placement 0, breakable 40, key 1) and a plain surface (key 2), with
    /// the guest's mask at `ARENA + 0x2000` for structure 0, every pane
    /// whole.
    fn panes() -> (Guest, StructureGeo) {
        let mut g = guest();
        let table = ARENA + 0x2000;
        g.set_u32(data::BREAKABLE_BITS, table).unwrap();
        g.set_u16(data::BREAKABLE_INDEX, 0).unwrap();
        // The structure's word for panes 0..32 (`table + 1`, unaligned as
        // `0x00184000` reads it) and placement 0's second word (40 >> 5).
        g.set_u32(table + 1, 1 << 3).unwrap();
        g.set_u32(table + 0x201 + 4, 1 << 8).unwrap();
        let mut geo = StructureGeo::new();
        let triangle = [[0.0, 0.0, 2.0], [0.0, 1.0, 2.0], [1.0, 0.0, 2.0]].map(bits);
        let mut order = physics::order(2, &[(1, 1)]);
        let (own, plain, placed) = (order.next().unwrap(), order.next().unwrap(), order.next().unwrap());
        geo.push_pane(own, &triangle, 4, Some(3)).unwrap();
        geo.push_pane(placed, &triangle, 4, Some(40)).unwrap();
        geo.push(plain, &triangle, 4).unwrap();
        (g, geo)
    }

    #[test]
    fn a_broken_pane_is_dropped_by_the_guests_mask_and_a_whole_one_kept() {
        let (mut g, geo) = panes();
        let keys = [0xe000_0000, 0xe000_0001, 0xe000_0002];
        assert_eq!(keys.map(|k| answer(&g, &geo, k)), [Answer::Polygon; 3]);
        // Break the structure's pane: its bit clears, the others stand.
        g.set_u32(ARENA + 0x2000 + 1, 0).unwrap();
        assert_eq!(keys.map(|k| answer(&g, &geo, k)), [Answer::Broken, Answer::Polygon, Answer::Polygon]);
        assert_eq!(keys.map(|k| keeps(&g, &geo, k)), [false, true, true]);
        // Break the placement's: its word is the instance's, not the structure's.
        g.set_u32(ARENA + 0x2000 + 0x201 + 4, 0).unwrap();
        assert_eq!(keys.map(|k| keeps(&g, &geo, k)), [false, false, true]);
    }

    /// Map reset (`0x00183ec0`, `rep stosd` of `0x1080` words and one byte
    /// of ones from `[0x4ed280]`) reads no surface: on a wide map it makes
    /// every pane whole for the key filter as on any map.
    #[test]
    fn map_reset_s_fill_of_the_mask_makes_every_wide_pane_whole() {
        let (mut g, geo) = panes();
        let table = ARENA + 0x2000;
        g.set_u32(table + 1, 0).unwrap();
        g.set_u32(table + 0x201 + 4, 0).unwrap();
        let keys = [0xe000_0000, 0xe000_0001, 0xe000_0002];
        assert_eq!(keys.map(|k| keeps(&g, &geo, k)), [false, false, true]);
        for at in 0..0x1080 * 4 + 1 {
            g.set_u8(table + at, 0xff).unwrap();
        }
        assert_eq!(keys.map(|k| keeps(&g, &geo, k)), [true; 3]);
    }

    #[test]
    #[should_panic(expected = "names a pane whose mask word")]
    fn a_pane_whose_mask_does_not_read_is_a_gap() {
        let (mut g, geo) = panes();
        g.set_u32(data::BREAKABLE_BITS, 0x8000_0000).unwrap();
        keeps(&g, &geo, 0xe000_0000);
    }

    #[test]
    #[should_panic(expected = "of type 1 on a wide map")]
    fn a_retail_key_on_a_wide_map_is_a_gap() {
        keeps(&guest(), &level(), 0x2000_0003);
    }

    #[test]
    #[should_panic(expected = "names no collidable with a polygon")]
    fn a_wide_key_past_the_collidables_is_a_gap() {
        keeps(&guest(), &level(), physics::pack(3 + 0x1_0000).unwrap());
    }

    #[test]
    fn a_type_7_child_is_the_polygon_build_live_writes() {
        let geo = level();
        let mut g = guest();
        write_child(&mut g, &geo, 0xe000_0000, SHAPE).unwrap();
        // The half-word at `+4` the builders leave: the sentinel's low half.
        let mut want = vec![
            POLYGON_VTABLE,
            1 << 16 | (SENTINEL & 0xffff),
            LIVE_TAIL,
            RADIUS,
            0xe000_0000,
            4,
            1 << 24 | 4,
            u32::MAX,
        ];
        for (i, p) in geo.ring(0).unwrap().iter().enumerate() {
            want.extend(p);
            want.push(FEATURE_BITS | i as u32);
        }
        assert_eq!(words(&g, SHAPE, 8 + 16), want);
        assert_eq!(g.u32(SHAPE + 0x60).unwrap(), SENTINEL, "nothing past the ring");

        // Past the 16-bit edge: the key in the surface word, whole.
        let key = physics::pack(0x1_0002).unwrap();
        write_child(&mut g, &geo, key, SHAPE).unwrap();
        assert_eq!((g.u32(SHAPE + 0x10).unwrap(), g.u32(SHAPE + 0x14).unwrap()), (key, 3));
        assert_eq!(g.u32(SHAPE + 0x18).unwrap(), 1 << 24 | 7);
        assert_eq!(g.u32(SHAPE + 0x08).unwrap(), LIVE_TAIL, "no tail for the cast collector to decode");
    }

    #[test]
    fn a_stale_live_key_gets_the_empty_shape() {
        let geo = level();
        let mut g = guest();
        write_child(&mut g, &geo, live_faces::key(0xfff0, 3), SHAPE).unwrap();
        assert_eq!(g.u32(SHAPE).unwrap(), data::EMPTY_SHAPE);
        assert_eq!(g.u16(SHAPE + 6).unwrap(), 1);
        assert_eq!(g.u32(SHAPE + 8).unwrap(), 0);
        assert_eq!(g.u32(SHAPE + 0x10).unwrap(), SENTINEL, "no polygon");
    }

    #[test]
    #[should_panic(expected = "type 1, on a wide map: the empty shape")]
    fn a_retail_key_s_child_on_a_wide_map_is_a_gap() {
        write_child(&mut guest(), &level(), 0x2000_0003, SHAPE).unwrap();
    }

    #[test]
    #[should_panic(expected = "which names no collidable with a polygon")]
    fn a_wide_key_with_no_ring_has_no_child() {
        write_child(&mut guest(), &level(), 0xe000_0001, SHAPE).unwrap();
    }

    #[test]
    fn the_ray_s_level_callbacks_answer_from_the_collidables() {
        use crate::mopp::ray::callbacks::{level_child_in, level_key_in};
        use sim_core::det::Fp;
        let geo = level();
        // The guest names no structure BSP at all: on a wide map nothing of
        // it is read.
        let mut g = guest();
        assert_eq!(level_key_in(&g, Some(&geo), 0xe000_0002), Ok(true));
        assert_eq!(level_key_in(&g, Some(&geo), live_faces::key(0xfff0, 3)), Ok(false));
        let key = physics::pack(0x1_0002).unwrap();
        assert_eq!(level_child_in(&mut g, &mut Fp::guest(0x1f80), Some(&geo), key, SHAPE), Ok(SHAPE));
        assert_eq!((g.u32(SHAPE).unwrap(), g.u32(SHAPE + 0x10).unwrap()), (POLYGON_VTABLE, key));
        assert_eq!(level_child_in(&mut g, &mut Fp::guest(0x1f80), Some(&geo), key, 0), Ok(0));
        // A stale live key: the empty shape, as on a retail map.
        let mut g = guest();
        let stale = live_faces::key(0xfff0, 3);
        assert_eq!(level_child_in(&mut g, &mut Fp::guest(0x1f80), Some(&geo), stale, SHAPE), Ok(SHAPE));
        assert_eq!(g.u32(SHAPE).unwrap(), data::EMPTY_SHAPE);
        // On a retail map a type 7 key is refused, as retail's jump table
        // has no entry for it.
        assert!(level_key_in(&g, None, 0xe000_0000).is_err());
    }

    #[test]
    #[should_panic(expected = "of type 5 on a wide map")]
    fn the_ray_s_level_key_on_a_wide_map_drops_a_retail_key_as_a_gap() {
        let _ = crate::mopp::ray::callbacks::level_key_in(&guest(), Some(&level()), 0xa001_0002);
    }

    #[test]
    #[should_panic(expected = "cannot be written to")]
    fn a_polygon_off_the_end_of_memory_is_a_gap() {
        // The header lands, the ring runs off the arena's end.
        write_child(&mut guest(), &level(), 0xe000_0000, ARENA + 0x1_0000 - 0x30).unwrap();
    }
}
