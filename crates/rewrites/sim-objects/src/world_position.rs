//! `b9dd0 (object: eax, out: esi) -> eax`: an object's world position
//! (`OBJECT_WORLD_POSITION`), as typed arithmetic over words of guest
//! memory (read at `b9dd0..b9eab` with `h2 disasm`).
//!
//! Without a parent (body `+14` none) it is the three words at body
//! `+64`. With one, the local position (`+64`, `+68`, `+6c`) goes through
//! the parent's node matrix: the matrix is at the parent's body plus the
//! signed word at its `+116` plus the object's node (the signed byte at
//! `+18`) times `0x34`. A scale (`+0`) other than 1.0 (an exact compare;
//! NaN scales) first multiplies each component by it, then each output is
//! `(m_z * z + m_y * y) + m_x * x + t` in `f32`, scalar SSE in that order
//! (`+1c`, `+10`, `+04`, `+28`; `+20`, `+14`, `+08`, `+2c`; `+24`, `+18`,
//! `+0c`, `+30`). The engine's register-level port
//! (`engine::sim_objects::transform`) is the guest entry; this is what
//! typed callers (the item and creature hosts) run without a guest call.

use guest_layout::datum::layout::DATA;
use guest_layout::points;

const NONE: u32 = u32::MAX;
/// The image's 1.0 the scale is compared with.
pub const ONE: u32 = 0x0045_dbc0;

/// Guest memory as word reads: `read(address, bytes)` for 1, 2 or 4 bytes.
pub type Read<'a> = &'a dyn Fn(u32, u32) -> u32;

/// The body of `object` (`[[objects] + 0x44] + (object & ffff) * 12 + 8`).
fn body(read: Read, object: u32) -> u32 {
    let array = read(points::OBJECTS.base, 4);
    let data = read(array.wrapping_add(DATA), 4);
    read(data.wrapping_add((object & 0xffff).wrapping_mul(12)).wrapping_add(8), 4)
}

/// The three words `b9dd0` writes at `out`, as `f32` bit patterns.
pub fn world_position(read: Read, object: u32) -> [u32; 3] {
    let at = |base: u32, off: u32| base.wrapping_add(off);
    let float = |addr: u32| f32::from_bits(read(addr, 4));
    let body = body(read, object);
    let parent = read(at(body, 0x14), 4);
    if parent == NONE {
        return [0x64, 0x68, 0x6c].map(|o| read(at(body, o), 4));
    }
    let (mut x, mut y, mut z) = (float(at(body, 0x64)), float(at(body, 0x68)), float(at(body, 0x6c)));
    let node = i32::from(read(at(body, 0x18), 1) as u8 as i8).wrapping_mul(0x34) as u32;
    let parent_body = self::body(read, parent);
    let offset = i32::from(read(at(parent_body, 0x116), 2) as u16 as i16) as u32;
    let m = at(at(parent_body, node), offset);
    let scale = float(m);
    if scale != f32::from_bits(read(ONE, 4)) {
        // `mulss xmm3, xmmN` with `xmm3` the scale, then the scale again.
        x = scale * x;
        y = float(m) * y;
        z = float(m) * z;
    }
    let row = |tz: u32, ty: u32, tx: u32, tt: u32| (float(at(m, tz)) * z + float(at(m, ty)) * y) + float(at(m, tx)) * x + float(at(m, tt));
    [row(0x1c, 0x10, 0x04, 0x28), row(0x20, 0x14, 0x08, 0x2c), row(0x24, 0x18, 0x0c, 0x30)].map(f32::to_bits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    const ARRAY: u32 = 0x1000;
    const TABLE: u32 = 0x2000;
    const CHILD: u32 = 0x3000;
    const PARENT: u32 = 0x4000;

    fn memory(words: &[(u32, u32)]) -> HashMap<u32, u8> {
        let mut m = HashMap::new();
        for (a, w) in words {
            for (i, b) in w.to_le_bytes().iter().enumerate() {
                m.insert(a + i as u32, *b);
            }
        }
        m
    }

    fn reader(m: &HashMap<u32, u8>) -> impl Fn(u32, u32) -> u32 + '_ {
        move |a, n| (0..n).fold(0u32, |v, i| v | u32::from(*m.get(&(a + i)).unwrap_or(&0)) << (8 * i))
    }

    fn scene(parent: u32, scale: f32) -> HashMap<u32, u8> {
        let mut w = vec![
            (points::OBJECTS.base, ARRAY),
            (ARRAY + DATA, TABLE),
            (TABLE + 8, CHILD),
            (TABLE + 12 + 8, PARENT),
            (CHILD + 0x14, parent),
            (CHILD + 0x64, 1.0f32.to_bits()),
            (CHILD + 0x68, 2.0f32.to_bits()),
            (CHILD + 0x6c, 3.0f32.to_bits()),
            (ONE, 1.0f32.to_bits()),
            (PARENT + 0x116, 0x200),
            (PARENT + 0x200, scale.to_bits()),
        ];
        for (i, t) in [0x04u32, 0x08, 0x0c, 0x10, 0x14, 0x18, 0x1c, 0x20, 0x24, 0x28, 0x2c, 0x30].iter().enumerate() {
            w.push((PARENT + 0x200 + t, (i as f32 + 1.0).to_bits()));
        }
        memory(&w)
    }

    #[test]
    fn a_parentless_object_copies_its_local_position() {
        let m = scene(NONE, 1.0);
        assert_eq!(world_position(&reader(&m), 0), [1.0f32, 2.0, 3.0].map(f32::to_bits));
    }

    #[test]
    fn a_parented_position_goes_through_the_matrix() {
        let m = scene(1, 1.0);
        // x: (7*3 + 4*2) + 1*1 + 10, y: (8*3 + 5*2) + 2*1 + 11, z: (9*3 + 6*2) + 3*1 + 12.
        assert_eq!(world_position(&reader(&m), 0), [40.0f32, 47.0, 54.0].map(f32::to_bits));
    }

    #[test]
    fn a_scale_multiplies_the_local_position_first() {
        let m = scene(1, 2.0);
        // The local position is (2, 4, 6).
        assert_eq!(world_position(&reader(&m), 0), [(7.0f32 * 6.0 + 4.0 * 4.0) + 1.0 * 2.0 + 10.0, (8.0 * 6.0 + 5.0 * 4.0) + 2.0 * 2.0 + 11.0, (9.0 * 6.0 + 6.0 * 4.0) + 3.0 * 2.0 + 12.0].map(f32::to_bits));
    }
}
