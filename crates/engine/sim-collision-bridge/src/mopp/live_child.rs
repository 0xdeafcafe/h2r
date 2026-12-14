//! The level collection's child for a live face key (`0x001ef950`, the
//! level's `vt[+0x34]`, thiscall, key and buffer on the stack, `ret 8`).
//!
//! A key of type 6 (`key >> 29`, [`sim_collision::live_faces::KEY_TYPE`])
//! names a face of a live hull. A live one is written as the polygon
//! `0x001edd00` writes for a level surface ([`sim_havok::structure::build_live`],
//! flag 1, owner -1, tail the key), with the default material; a stale one
//! as the empty shape [`super::ray::callbacks::level_child`] gives a rejected
//! key. Any other key is declined, and the lifted `0x001ef950` runs.
//!
//! Registers, from the getter's exits (`pop edi; pop esi; pop ecx; ret 8`):
//! ECX, ESI, EDI and EBX come back as they entered, EBP is untouched, EAX is
//! the buffer, and EDX and the flags are scratch (left as they were).
//!
//! Not retail: the level never has a type 6 key (its filter `0x001ef3e0`
//! refuses them). See `docs/engine/sim-havok/havok-structure.md`.

use crate::glue::Memory;
use crate::preflight::CollisionMemory;
use runtime::{CpuAbi, GuestFault, TransferAbi};
use sim_collision::live_faces::{self, KEY_TYPE, Lookup};
use sim_havok::mem::{Journal, Words};
use sim_havok::structure::build_live;

use super::ray::callbacks::empty_shape;

/// The word `hulls_hit` takes a live hull's material from: a half-word.
const DEFAULT_MATERIAL: u32 = 0x0047_d8e0;

struct View<'a, M>(&'a M);

impl<M: Memory> Words for View<'_, M> {
    fn get(&self, addr: u32) -> Option<u32> {
        self.0.u32(addr).ok()
    }
}

/// `0x001ef950` at its entry. `Ok(None)` for a key that is not type 6, or
/// one this cannot write (an unwritable buffer, a ring the builder refuses):
/// the guest runs and answers as it does. Otherwise the shape is written,
/// EAX is the buffer (0 for a null buffer, which gets nothing), and the call
/// returns, popping its two stack words. Only EAX and ESP change.
pub fn level_child_live(
    c: &mut CpuAbi,
    g: &mut impl CollisionMemory,
) -> Result<Option<TransferAbi>, GuestFault> {
    let key = g.u32(c.esp.wrapping_add(4))?;
    if key >> 29 != KEY_TYPE {
        return Ok(None);
    }
    let buffer = g.u32(c.esp.wrapping_add(8))?;
    if buffer != 0 {
        match live_faces::face(key) {
            Lookup::Live(face) => {
                let material = g.u16(DEFAULT_MATERIAL)?;
                let writes = {
                    let view = View(&*g);
                    let mut j = Journal::new(&view);
                    if build_live(&mut j, buffer, key, &face.ring, material).is_err() {
                        return Ok(None);
                    }
                    j.finish()
                };
                if writes.keys().any(|&at| !g.writable(at, 4)) {
                    return Ok(None);
                }
                for (at, v) in writes {
                    g.write_bytes(at, &v.to_le_bytes(), 1)?;
                }
            }
            Lookup::Stale => {
                if empty_shape(g, buffer).is_err() {
                    return Ok(None);
                }
            }
        }
    }
    c.eax = buffer;
    Ok(Some(g.ret(c, 8)?))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::mopp::ray::callbacks::data;
    use runtime::Guest;
    use runtime::guest::Permissions;
    use sim_collision::hulls::Hull;
    use sim_havok::structure::{self, Args, FEATURE_BITS, POLYGON_RADIUS, POLYGON_VTABLE};
    use std::sync::Mutex;

    /// The faces are one process-wide set; these tests publish to it.
    pub(crate) static FACES: Mutex<()> = Mutex::new(());

    const ARENA: u32 = 0x0001_0000;
    const GLOBALS: u32 = 0x0040_0000;
    const BSP: u32 = ARENA + 0x100;
    const SURFACES: u32 = ARENA + 0x200;
    const EDGES: u32 = ARENA + 0x300;
    const VERTICES: u32 = ARENA + 0x400;
    const SHAPE: u32 = ARENA + 0x1000;
    const OTHER: u32 = ARENA + 0x2000;
    const SP: u32 = ARENA + 0xf000;
    const RETURN: u32 = 0xabcd_ef00;
    const SENTINEL: u32 = 0x5a5a_5a5a;
    const RADIUS: u32 = 0x3c23_d70a;
    const DEFAULT: u16 = 0xffff;

    fn guest() -> Guest {
        let mut g = Guest::new();
        g.map(ARENA, 0x1_0000, 0, Permissions::RW).unwrap();
        g.map(GLOBALS, 0x12_0000, 0x1_0000, Permissions::RW)
            .unwrap();
        g.set_u32(POLYGON_RADIUS, RADIUS).unwrap();
        g.set_u16(DEFAULT_MATERIAL, DEFAULT).unwrap();
        for at in (0..0x80).step_by(4) {
            g.set_u32(SHAPE + at, SENTINEL).unwrap();
        }
        g
    }

    fn call(g: &mut Guest, key: u32, buffer: u32) -> (CpuAbi, Option<TransferAbi>) {
        for (k, w) in [RETURN, key, buffer].into_iter().enumerate() {
            g.set_u32(SP + 4 * k as u32, w).unwrap();
        }
        let mut c = CpuAbi {
            esp: SP,
            eax: 0x1111,
            ecx: 0x2222,
            ..CpuAbi::default()
        };
        let t = level_child_live(&mut c, g).unwrap();
        (c, t)
    }

    /// The faces of the box `-1..=1`, their keys.
    fn box_keys() -> Vec<u32> {
        let planes = vec![
            [1., 0., 0., 1.],
            [-1., 0., 0., 1.],
            [0., 1., 0., 1.],
            [0., -1., 0., 1.],
            [0., 0., 1., 1.],
            [0., 0., -1., 1.],
        ];
        sim_collision::hulls::publish(vec![Hull { planes }]);
        let mut keys = Vec::new();
        live_faces::overlapping([-2.; 3], [2.; 3], &mut keys);
        keys
    }

    fn up_key(keys: &[u32]) -> u32 {
        *keys
            .iter()
            .find(|&&k| matches!(live_faces::face(k), Lookup::Live(f) if f.plane[2] > 0.99))
            .unwrap()
    }

    fn words(g: &Guest, at: u32, n: u32) -> Vec<u32> {
        (0..n).map(|i| g.u32(at + 4 * i).unwrap()).collect()
    }

    #[test]
    fn a_type_1_key_is_declined_and_nothing_is_written() {
        let mut g = guest();
        let (c, t) = call(&mut g, 1 << 29 | 3, SHAPE);
        assert!(t.is_none());
        assert_eq!((c.esp, c.eax), (SP, 0x1111));
        assert_eq!(words(&g, SHAPE, 4), [SENTINEL; 4]);
    }

    #[test]
    fn a_live_key_writes_the_polygon_and_pops_its_two_words() {
        let _lock = FACES.lock().unwrap_or_else(|e| e.into_inner());
        let mut g = guest();
        let key = up_key(&box_keys());
        let (c, t) = call(&mut g, key, SHAPE);
        assert_eq!(t.unwrap().target_pc, RETURN);
        assert_eq!((c.eax, c.esp, c.ecx), (SHAPE, SP + 12, 0x2222));
        assert_eq!(g.u32(SHAPE).unwrap(), POLYGON_VTABLE);
        assert_eq!(g.u32(SHAPE + 0x10).unwrap(), key);
        assert_eq!(g.u32(SHAPE + 0x08).unwrap(), key, "the tail is the key");
        assert_eq!(g.u32(SHAPE + 0x14).unwrap(), 4);
        assert_eq!(g.u32(SHAPE + 0x18).unwrap(), 1 << 24 | u32::from(DEFAULT));
        assert_eq!(g.u32(SHAPE + 0x1c).unwrap(), u32::MAX);
        assert_eq!(g.u32(SHAPE + 0x2c).unwrap(), FEATURE_BITS);
    }

    #[test]
    fn a_stale_key_writes_the_empty_shape() {
        let _lock = FACES.lock().unwrap_or_else(|e| e.into_inner());
        let mut g = guest();
        let key = up_key(&box_keys());
        sim_collision::hulls::publish(Vec::new());
        let (c, t) = call(&mut g, key, SHAPE);
        assert_eq!(t.unwrap().target_pc, RETURN);
        assert_eq!((c.eax, c.esp), (SHAPE, SP + 12));
        assert_eq!(g.u32(SHAPE).unwrap(), data::EMPTY_SHAPE);
        assert_eq!(g.u16(SHAPE + 6).unwrap(), 1);
        assert_eq!(g.u32(SHAPE + 8).unwrap(), 0);
        assert_eq!(g.u32(SHAPE + 0x20).unwrap(), SENTINEL);
        // A type 6 key that never named a face is as stale.
        let (_, t) = call(&mut g, live_faces::key(0xfff0, 3), SHAPE);
        assert!(t.is_some());
    }

    #[test]
    fn a_null_buffer_writes_nothing() {
        let _lock = FACES.lock().unwrap_or_else(|e| e.into_inner());
        let mut g = guest();
        let key = up_key(&box_keys());
        let (c, t) = call(&mut g, key, 0);
        assert_eq!(t.unwrap().target_pc, RETURN);
        assert_eq!((c.eax, c.esp), (0, SP + 12));
        assert_eq!(words(&g, SHAPE, 4), [SENTINEL; 4]);
    }

    /// The square `ring` as a structure surface (surface 1 on the left of
    /// every edge, no material, no flags) the retail builder walks.
    fn surface_of(g: &mut Guest, ring: &[[f32; 3]]) {
        let n = ring.len() as u32;
        for (at, v) in [
            (BSP + structure::BSP_SURFACES, SURFACES),
            (BSP + structure::BSP_EDGES, EDGES),
            (BSP + structure::BSP_VERTICES, VERTICES),
        ] {
            g.set_u32(at, v).unwrap();
        }
        // Surface 1: first edge 0; flags byte 0, material half 0xffff.
        g.set_u32(SURFACES + 8, 0).unwrap();
        g.set_u32(SURFACES + 12, 0xffff_0000).unwrap();
        for i in 0..n {
            let at = EDGES + 12 * i;
            let next = (i + 1) % n;
            g.set_u32(at, i | next << 16).unwrap();
            g.set_u32(at + 4, next | 0x9 << 16).unwrap();
            g.set_u32(at + 8, 1 | 7 << 16).unwrap();
        }
        for (i, p) in ring.iter().enumerate() {
            for (k, x) in p.iter().enumerate() {
                g.set_u32(VERTICES + 16 * i as u32 + 4 * k as u32, x.to_bits())
                    .unwrap();
            }
        }
    }

    #[test]
    fn a_live_polygon_has_the_vertices_the_builder_gives_the_same_corners() {
        let _lock = FACES.lock().unwrap_or_else(|e| e.into_inner());
        let mut g = guest();
        let key = up_key(&box_keys());
        let Lookup::Live(face) = live_faces::face(key) else {
            panic!("live")
        };
        surface_of(&mut g, &face.ring);
        {
            let view = View(&g);
            let mut j = Journal::new(&view);
            let a = Args {
                shape: OTHER,
                transform: 0,
                bsp: BSP,
                flag: 1,
                owner: u32::MAX,
                surface: 1,
                tail: key,
            };
            assert_eq!(structure::build(&mut j, &a, simd::MXCSR_DEFAULT), Ok(4));
            for (at, v) in j.finish() {
                g.set_u32(at, v).unwrap();
            }
        }
        // The builders keep the shape's half-word at `+4`; start both alike.
        g.set_u32(SHAPE + 4, 0).unwrap();
        call(&mut g, key, SHAPE);
        let (live, level) = (words(&g, SHAPE, 0x18), words(&g, OTHER, 0x18));
        // Every word but the surface word (`+0x10`), which holds the surface
        // number there and the key here.
        for i in (0..0x18).filter(|&i| i != 4) {
            assert_eq!(live[i], level[i], "word {i:#x}");
        }
        // Counter-clockwise seen from outside: the first corners' normal is
        // the face's.
        let v = |i: u32| {
            [0, 1, 2].map(|k| f32::from_bits(g.u32(SHAPE + 0x20 + 16 * i + 4 * k).unwrap()))
        };
        let (a, b, d) = (v(0), v(1), v(2));
        let (e1, e2) = (
            [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
            [d[0] - a[0], d[1] - a[1], d[2] - a[2]],
        );
        let n = [
            e1[1] * e2[2] - e1[2] * e2[1],
            e1[2] * e2[0] - e1[0] * e2[2],
            e1[0] * e2[1] - e1[1] * e2[0],
        ];
        let p = face.plane;
        assert!(
            n[0] * p[0] + n[1] * p[1] + n[2] * p[2] > 0.0,
            "{n:?} against {p:?}"
        );
    }
}
