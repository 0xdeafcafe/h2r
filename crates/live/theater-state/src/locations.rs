//! The effect locations' array, `[0x4ea938]`: where an effect with no
//! object is. Each effect holds chain heads (`Effect::location_head`, one
//! per part location index); a head is a handle into this array and each
//! element's `+4` names the next of its chain.
//!
//! The element is `0x3c` bytes. As the location update `0x179fb0` reads it:
//!
//! | offset | meaning |
//! |---|---|
//! | `+2` | node word: `0xffff` for none (bit 15 of the high byte flags the location for the search `0x17ae50`) |
//! | `+4` | the next location's handle, -1 for the end |
//! | `+0xc` | direction (3 floats), local to the node |
//! | `+0x30` | position (3 floats), local to the node |
//!
//! With no node (`0xffff`) the update uses `+0x30` and `+0xc` as they are,
//! in world space. With a node it carries them through the object's node
//! matrix; an effect with an object is placed from that object's frame by
//! the capture, so only the world-space locations are read here.

use guest_layout::{Fault, Mem};
use sim_effects::event::{LOCATION, LOCATIONS};
use sim_effects::table::{Effect, NONE};

/// The node word of a location on no node.
pub const NO_NODE: u16 = 0xffff;

/// One location as the array holds it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Location {
    pub node: u16,
    pub next: u32,
    pub direction: [f32; 3],
    pub position: [f32; 3],
}

fn u32_at<M: Mem + ?Sized>(m: &M, at: u32) -> Result<u32, Fault> {
    let mut b = [0u8; 4];
    m.read_bytes(at, &mut b)?;
    Ok(u32::from_le_bytes(b))
}

fn vec3<M: Mem + ?Sized>(m: &M, at: u32) -> Result<[f32; 3], Fault> {
    let w = |i: u32| u32_at(m, at.wrapping_add(4 * i)).map(f32::from_bits);
    Ok([w(0)?, w(1)?, w(2)?])
}

/// The location `handle` names, `None` for -1 or while no map has made the
/// array. The slot is the handle's low half, as the update indexes it.
pub fn read<M: Mem + ?Sized>(m: &M, handle: u32) -> Result<Option<Location>, Fault> {
    if handle == NONE {
        return Ok(None);
    }
    let array = u32_at(m, LOCATIONS)?;
    if array == 0 {
        return Ok(None);
    }
    let data = u32_at(m, array.wrapping_add(0x44))?;
    let at = data.wrapping_add((handle & 0xffff).wrapping_mul(LOCATION));
    let mut node = [0u8; 2];
    m.read_bytes(at.wrapping_add(2), &mut node)?;
    Ok(Some(Location {
        node: u16::from_le_bytes(node),
        next: u32_at(m, at.wrapping_add(4))?,
        direction: vec3(m, at.wrapping_add(0xc))?,
        position: vec3(m, at.wrapping_add(0x30))?,
    }))
}

/// Locations a chain is read to: a chain that loops is a writer's bug, and
/// the read stops there (the guest's own walks have no such cap).
pub const CHAIN_LIMIT: usize = 0x200;

/// Where an effect with no object is: the first world-space location of
/// its first chain, as `(position, direction)`. `None` when the effect
/// holds no chain, or its locations ride nodes (an effect with nodes has an
/// object, which places it).
pub fn place<M: Mem + ?Sized>(m: &M, effect: &Effect) -> Result<Option<([f32; 3], [f32; 3])>, Fault> {
    for slot in 0..Effect::LOCATION_SLOTS {
        let mut head = effect.location_head(slot);
        let mut walked = 0;
        while let Some(l) = read(m, head)? {
            if l.node == NO_NODE {
                return Ok(Some((l.position, l.direction)));
            }
            head = l.next;
            walked += 1;
            if walked >= CHAIN_LIMIT {
                break;
            }
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::{FlatRam, MemMut};

    fn put(m: &mut FlatRam, at: u32, v: &[u8]) {
        m.write_bytes(at, v).unwrap();
    }

    #[test]
    fn a_location_reads_by_the_handles_low_half() {
        let base = LOCATIONS & !0xfff;
        let mut m = FlatRam::new(base, 0x4000);
        let (array, data) = (base + 0x1000, base + 0x1100);
        put(&mut m, LOCATIONS, &array.to_le_bytes());
        put(&mut m, array + 0x44, &data.to_le_bytes());
        let at = data + LOCATION;
        put(&mut m, at + 2, &NO_NODE.to_le_bytes());
        put(&mut m, at + 4, &NONE.to_le_bytes());
        for i in 0..3u32 {
            put(&mut m, at + 0x30 + 4 * i, &(i as f32 + 1.0).to_le_bytes());
            put(&mut m, at + 0xc + 4 * i, &[0.0f32, 0.0, 1.0][i as usize].to_le_bytes());
        }
        let l = read(&m, 1).unwrap().unwrap();
        assert_eq!((l.node, l.next), (NO_NODE, NONE));
        assert_eq!((l.position, l.direction), ([1.0, 2.0, 3.0], [0.0, 0.0, 1.0]));
        assert_eq!(read(&m, NONE).unwrap(), None);
        assert_eq!(read(&m, 0xabcd_0001).unwrap(), Some(l));
    }
}
