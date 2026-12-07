//! The biped move block (`0x49600`'s argument) on the rig, and the two
//! collision routines its collide part calls, answered from a port world.
//!
//! `0x49600` reaches the structure only through the feature gather
//! `0x171f10` and the sweep `0x864c0` (from `0x172bf0` and `0x170c10`); both
//! are answered here from a [`World`] so Halo 1's slide and the port's
//! ([`h1_sim::biped::collide`]) see the same surfaces.

use h1_sim::biped::walk::Move;
use h1_sim::world::World;
use ir::interp::Cpu;

use super::rig::{Hook, Mem};

/// `0x49600` (stack: the block; `ret 4`).
pub const MOVE: u32 = 0x0004_9600;
/// The collide part's call (`0x49d8e`).
pub const COLLIDE: u32 = 0x0017_2bf0;
/// `0x171f10` (stack: flags, the centre, the query radius, the height, the
/// feature radius, the object to skip, the features; `ret 0x1c`).
pub const GATHER: u32 = 0x0017_1f10;
/// `0x864c0` (stack: the features, the origin, the displacement, the
/// `0x2c`-byte result; `ret 0x10`).
pub const SWEEP: u32 = 0x0008_64c0;
/// The move block, in free RAM above the rig's other buffers.
pub const BLOCK: u32 = 0x0200_a000;
pub const BLOCK_LEN: usize = 0xd0;

/// `m` as `0x4b9d0` lays it out from its `+0x34`.
pub fn block(m: &Move) -> Vec<u8> {
    let mut b = vec![0u8; BLOCK_LEN];
    let mut put = |at: usize, v: f32| b[at..at + 4].copy_from_slice(&v.to_le_bytes());
    for (at, v) in [(0x08, m.position), (0x14, m.forward), (0x20, m.up), (0x2c, m.velocity), (0x3c, m.desired), (0x80, m.normal)] {
        for (i, c) in v.iter().enumerate() {
            put(at + 4 * i, *c);
        }
    }
    for (at, v) in [
        (0x38, m.rise),
        (0x48, m.blend),
        (0x4c, m.acceleration),
        (0x50, m.air_acceleration),
        (0x54, m.height),
        (0x58, m.radius),
        (0x5c, m.ledge[0]),
        (0x60, m.ledge[1]),
    ] {
        put(at, v);
    }
    for (i, s) in m.slope.iter().enumerate() {
        put(0x64 + 4 * i, *s);
    }
    b[0x04..0x06].copy_from_slice(&m.flags.to_le_bytes());
    b[0x90..0x94].copy_from_slice(&m.ground.to_le_bytes());
    b
}

fn vec3(mem: &mut Mem, at: u32) -> [f32; 3] {
    [mem.f32(at), mem.f32(at + 4), mem.f32(at + 8)]
}

/// The gather and the sweep at `pc` answered from `world`; [`Hook::Run`]
/// for any other address.
pub fn answer(world: &mut dyn World, pc: u32, cpu: &mut Cpu, mem: &mut Mem) -> Hook {
    let esp = cpu.gpr[4];
    match pc {
        GATHER => {
            let flags = mem.u32(esp + 4);
            let at = mem.u32(esp + 8);
            let center = vec3(mem, at);
            let query = mem.f32(esp + 12);
            let height = mem.f32(esp + 16);
            let radius = mem.f32(esp + 20);
            let hit = world.gather_move(flags, center, query, radius, height);
            Hook::Answer { eax: hit as u32, pop: 0x1c, st0: None }
        }
        SWEEP => {
            let at = mem.u32(esp + 8);
            let origin = vec3(mem, at);
            let at = mem.u32(esp + 12);
            let delta = vec3(mem, at);
            let out = mem.u32(esp + 16);
            let hit = world.sweep_feature(origin, delta);
            match hit {
                Some((h, f)) => {
                    mem.put_f32(out, h.t);
                    for i in 0..3 {
                        mem.put_f32(out + 4 + 4 * i as u32, h.point[i]);
                        mem.put_f32(out + 0x10 + 4 * i as u32, h.surface.normal[i]);
                    }
                    mem.put_f32(out + 0x1c, h.surface.d);
                    mem.put_u32(out + 0x20, f.owner);
                    mem.put_u32(out + 0x24, f.surface);
                    mem.put(out + 0x28, &[f.flags, f.breakable]);
                    mem.put(out + 0x2a, &f.material.to_le_bytes());
                }
                None => {
                    // No hit: `t` 1 at the end of the displacement.
                    mem.put_f32(out, 1.0);
                    for i in 0..3 {
                        mem.put_f32(out + 4 + 4 * i as u32, origin[i] + delta[i]);
                    }
                }
            }
            Hook::Answer { eax: hit.is_some() as u32, pop: 0x10, st0: None }
        }
        _ => Hook::Run,
    }
}
