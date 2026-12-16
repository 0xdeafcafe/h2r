//! `b9dd0 (object: eax, out: esi) -> eax`, an object's world position
//! (`OBJECT_WORLD_POSITION`), for a caller that reads guest memory through
//! a closure of words: [`crate::transforms::world_position_of`] over that
//! closure. The item and creature hosts run it without a guest call.

use crate::transforms::{self, ObjectMemory};

/// The image's 1.0 the scale is compared with.
pub const ONE: u32 = transforms::addr::ONE;

/// Guest memory as word reads: `read(address, bytes)` for 1, 2 or 4 bytes.
pub type Read<'a> = &'a dyn Fn(u32, u32) -> u32;

/// The kernel's memory over a [`Read`]: words where four bytes are asked,
/// then half-words, then bytes. `b9dd0` writes only its answer, which
/// [`world_position`] returns.
struct Words<'a>(Read<'a>);

impl ObjectMemory for Words<'_> {
    fn read_bytes(&self, addr: u32, out: &mut [u8]) {
        let mut at = 0;
        while at < out.len() {
            let n = match out.len() - at {
                r if r >= 4 => 4,
                r if r >= 2 => 2,
                _ => 1,
            };
            let v = (self.0)(addr.wrapping_add(at as u32), n as u32);
            out[at..at + n].copy_from_slice(&v.to_le_bytes()[..n]);
            at += n;
        }
    }

    fn write_bytes(&mut self, addr: u32, _: &[u8]) {
        panic!("world position: the reads-only memory was asked to write {addr:#x}")
    }
}

/// The three words `b9dd0` writes at `out`, as `f32` bit patterns.
pub fn world_position(read: Read, object: u32) -> [u32; 3] {
    transforms::world_position_of(&Words(read), object)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::datum::layout::DATA;
    use guest_layout::points;
    use std::collections::HashMap;

    const NONE: u32 = u32::MAX;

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
