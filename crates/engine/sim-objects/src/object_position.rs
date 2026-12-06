//! The position of an object's root, `b9ef0` (docs/engine/
//! sim-world-design.md, slice K4): the first words of the root's model node
//! as the model-instance array holds them, read from guest memory.

use guest_layout::{Fault, Mem};

/// The pointer `[4e0300]` to the objects array (`+44` its data, twelve
/// bytes a slot, the body's address at `+8`).
pub const OBJECTS: u32 = 0x004e_0300;
/// The pointer `[51e9b8]` to the model instances (`+44` their data, `0xa0`
/// bytes each).
pub const MODELS: u32 = 0x0051_e9b8;
/// A body's `+14`: its parent, none for a root.
pub const PARENT: u32 = 0x14;
/// A root body's `+b4`: its model instance, none when it has none.
pub const MODEL: u32 = 0xb4;

fn word<M: Mem + ?Sized>(m: &M, at: u32) -> Result<u32, Fault> {
    let mut b = [0u8; 4];
    m.read_bytes(at, &mut b)?;
    Ok(u32::from_le_bytes(b))
}

fn body<M: Mem + ?Sized>(m: &M, object: u32) -> Result<u32, Fault> {
    let array = word(m, OBJECTS)?;
    let data = word(m, array.wrapping_add(0x44))?;
    word(m, data.wrapping_add((object & 0xffff) * 12).wrapping_add(8))
}

/// `b9ef0 (object: eax, out: ecx)`: the object's root is found by following
/// the parents (`+14`) up, and its model instance (`+b4`) names a node (the
/// instance's signed byte `+18` when it is not negative and below the
/// count at `+74`; the array at `+70` has `0x60` bytes a node). The answer
/// is the words `+70`, `+74` and `+78` of the record the node's `+40`
/// pointer's `+3c` points to, in that order; `None` when the root has no
/// model instance or the instance names no node, which `b9dd0` answers.
/// An object that is none is a named stop: retail would read slot `0xffff`.
pub fn root_position<M: Mem + ?Sized>(m: &M, object: u32) -> Result<Option<[u32; 3]>, Fault> {
    assert!(object != u32::MAX, "object position: no object (retail would read slot 0xffff)");
    let mut root = object;
    loop {
        let parent = word(m, body(m, root)?.wrapping_add(PARENT))?;
        if parent == u32::MAX {
            break;
        }
        root = parent;
    }
    let model = word(m, body(m, root)?.wrapping_add(MODEL))?;
    if model == u32::MAX {
        return Ok(None);
    }
    let models = word(m, MODELS)?;
    let data = word(m, models.wrapping_add(0x44))?;
    let instance = data.wrapping_add((model & 0xffff).wrapping_mul(160));
    let mut index = [0u8; 1];
    m.read_bytes(instance.wrapping_add(0x18), &mut index)?;
    let index = index[0] as i8;
    if index < 0 || i32::from(index) >= word(m, instance.wrapping_add(0x74))? as i32 {
        return Ok(None);
    }
    let nodes = word(m, instance.wrapping_add(0x70))?;
    let node = word(m, nodes.wrapping_add(u32::from(index as u8) * 0x60).wrapping_add(0x40))?;
    let record = word(m, node.wrapping_add(0x3c))?;
    Ok(Some([word(m, record.wrapping_add(0x70))?, word(m, record.wrapping_add(0x74))?, word(m, record.wrapping_add(0x78))?]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::{FlatRam, MemMut};

    /// Where the fixture lives: inside the RAM that holds the two pointers.
    const B: u32 = 0x4f_0000;

    fn w(m: &mut FlatRam, at: u32, v: u32) {
        m.write_bytes(at, &v.to_le_bytes()).unwrap();
    }

    /// Objects 1 (a child) and 2 (its root); the root's model instance 0
    /// has the node `index` of `count`, node 2 holding the position.
    fn world(index: u8, count: u32, model: u32) -> FlatRam {
        let mut m = FlatRam::new(0x4e_0000, 0x4_0000);
        w(&mut m, OBJECTS, B + 0x1000);
        w(&mut m, B + 0x1044, B + 0x2000);
        for (slot, body) in [(1u32, B + 0x3000), (2, B + 0x3100)] {
            w(&mut m, B + 0x2000 + slot * 12 + 8, body);
        }
        w(&mut m, B + 0x3000 + PARENT, 2);
        w(&mut m, B + 0x3100 + PARENT, u32::MAX);
        w(&mut m, B + 0x3100 + MODEL, model);
        w(&mut m, MODELS, B + 0x4000);
        w(&mut m, B + 0x4044, B + 0x5000);
        m.write_bytes(B + 0x5018, &[index]).unwrap();
        w(&mut m, B + 0x5074, count);
        w(&mut m, B + 0x5070, B + 0x6000);
        w(&mut m, B + 0x6000 + 2 * 0x60 + 0x40, B + 0x7000);
        w(&mut m, B + 0x703c, B + 0x7100);
        for (i, v) in [1u32, 2, 3].into_iter().enumerate() {
            w(&mut m, B + 0x7170 + 4 * i as u32, v);
        }
        m
    }

    #[test]
    fn a_child_answers_its_roots_node() {
        assert_eq!(root_position(&world(2, 3, 0), 1).unwrap(), Some([1, 2, 3]));
        assert_eq!(root_position(&world(2, 3, 0), 2).unwrap(), Some([1, 2, 3]));
    }

    #[test]
    fn no_model_or_no_node_is_the_fallback() {
        assert_eq!(root_position(&world(2, 3, u32::MAX), 1).unwrap(), None);
        assert_eq!(root_position(&world(3, 3, 0), 1).unwrap(), None, "the index is at the count");
        assert_eq!(root_position(&world(0xff, 3, 0), 1).unwrap(), None, "negative");
    }
}
