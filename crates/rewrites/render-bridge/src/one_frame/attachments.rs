//! The main view's object attachment walk (`0x00041c80`, which
//! `0x00040e90` makes at `0x00040f04`; docs/graphics/d3d-visibility.md,
//! "Lens flares"). The native views do not run the visibility pass, and
//! the walk's guest bodies `0x00041c80` and `0x00041c20` are pruned, so
//! nothing submitted an object's `lens` attachments (or its light-volume
//! and `tdtl` ones) to the flare array: a model-less `mach` carrying only
//! a flare, like the tutorial's `looker_light_*_red`, never lit.
//!
//! For each visible root object `0x00041c20` calls the attachment submit
//! `0x00041980(kind, handle)` (the guest body, which registers the flares
//! through `0x0002dba0`), then walks the object's first child (body
//! `+0x10`) and its next sibling (`+0xc`). The kind is 0, the main view's.
//! The submit's other callee `0x000d4cf0`, the walk of the object's dynamic
//! attachments (`+0xdc`), is pruned and not made here.

use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};

/// The attachment submit `0x00041980`: stack `(kind, handle)`, `ret 8`.
pub const SUBMIT: u32 = 0x0004_1980;
/// The object table's holder (`0x004e0300`), the datum array at its
/// `+0x44`: 12-byte datums, the body at `+8`.
const OBJECTS: u32 = 0x004e_0300;
const DATUM: u32 = 12;
const NONE: u32 = u32::MAX;
const RESERVE: u32 = 0x80;
/// A bound on the walk, against a loop in the object tree.
const LIMIT: usize = 4096;

/// An object's body: the datum at `handle & 0xffff`, `+8`.
fn body(m: &dyn GuestMemory, handle: u32) -> Result<u32, MemFault> {
    let array = m.u32(m.u32(OBJECTS)?.wrapping_add(0x44))?;
    m.u32(array.wrapping_add((handle & 0xffff) * DATUM + 8))
}

/// The handles `0x00041c20` submits for the roots `roots`, in its order:
/// each handle, then its children's chain (`+0x10`), then its next sibling
/// (`+0xc`).
pub(super) fn order(m: &dyn GuestMemory, roots: &[u32]) -> Result<Vec<u32>, MemFault> {
    let mut out = Vec::new();
    for &root in roots {
        let mut pending = vec![root];
        while let Some(mut handle) = pending.pop() {
            loop {
                out.push(handle);
                if out.len() > LIMIT {
                    return Ok(out);
                }
                let b = body(m, handle)?;
                let (child, next) = (m.u32(b.wrapping_add(0x10))?, m.u32(b.wrapping_add(0xc))?);
                if child != NONE {
                    if next != NONE {
                        pending.push(next);
                    }
                    handle = child;
                } else if next != NONE {
                    handle = next;
                } else {
                    break;
                }
            }
        }
    }
    Ok(out)
}

/// Submits every visible object's attachments, as the main view's
/// `0x00041c80` does.
pub(super) async fn submit(cx: &Cx, roots: &[u32]) -> Result<(), EntryError> {
    let handles = cx.read(|m| order(m, roots))?;
    for handle in handles {
        cx.call(GuestCall::new(SUBMIT).args([0, handle]).reserve(RESERVE)).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const HOLDER: u32 = 0x0060_0000;
    const ARRAY: u32 = 0x0061_0000;
    const BODIES: u32 = 0x0062_0000;

    /// Objects `(index, child, next)`, body `BODIES + 0x40 * index`.
    fn world(objects: &[(u32, u32, u32)]) -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(OBJECTS, 4).map(HOLDER, 0x100).map(ARRAY, 0x1000).map(BODIES, 0x1000);
        g.put_u32(OBJECTS, HOLDER).put_u32(HOLDER + 0x44, ARRAY);
        for &(index, child, next) in objects {
            let b = BODIES + 0x40 * index;
            g.put_u32(ARRAY + index * DATUM + 8, b)
                .put_u32(b + 0x10, child)
                .put_u32(b + 0xc, next);
        }
        g
    }

    #[test]
    fn a_root_then_its_children_then_its_siblings() {
        let g = world(&[(1, 2, NONE), (2, 3, 4), (3, NONE, NONE), (4, NONE, NONE), (5, NONE, NONE)]);
        assert_eq!(order(&g, &[0x8001_0001, 0x8001_0005]).unwrap(), [0x8001_0001, 2, 3, 4, 0x8001_0005]);
    }
}
