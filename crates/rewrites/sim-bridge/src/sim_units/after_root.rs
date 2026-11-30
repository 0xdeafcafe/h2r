//! The unit's after-root slot `112dc0` as a typed entry
//! (docs/rewrites/sim-objects/object-update-bodies-units.md): the matrix the pose
//! dispatcher `1090d0` hands the slot is composed in place with the unit's
//! parent's root node matrix, through `sim_anim::skeleton::compose` (the
//! typed `142a60`).
//!
//! `112dc0 (object: stack 0, matrix: stack 1)`; `ret 8`. The parent is the
//! handle at the unit's body `+ [body+33e] + 28`; the lookup `badc0(handle,
//! -1)` finds it when the handle names a live slot of the objects array (the
//! slot's salt is the handle's high half) and answers the slot's body
//! pointer. The parent's root node matrix is at its body `+ [body+116]`.
//! `eax` and the flags are dead to the dispatcher, which reloads `eax` after
//! every slot call.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `112dc0` | stack: unit, `&matrix`; `ret 8` | the matrix rewritten when the unit has a live parent |

use guest_layout::datum::layout::{DATA, ELEMENT_SIZE, HIGH_WATER};
use guest_layout::entry::{Cx, EntryFuture, EntryResult, Ret};
use guest_layout::points;
use hooks::Builder;
use sim_anim::skeleton::compose;
use sim_core::det::Fp;
use sim_core::math::NodeMatrix;

/// The label of the entry.
pub const LABEL: &str = "unit after root: typed";

/// The point whose lifted body this replaces.
pub const REPLACED: [&points::Point; 1] = [&points::UNIT_AFTER_ROOT];

const NONE: u32 = u32::MAX;
/// The unit's body: the offset of the block holding the parent handle, and
/// the handle's offset in it.
const PARENT_BLOCK: u32 = 0x33e;
const PARENT_HANDLE: u32 = 0x28;
/// The parent's body: the offset of its root node matrix.
const ROOT_MATRIX: u32 = 0x116;
/// The slot's body pointer (`[slot + 8]`) and salt (`[slot]`).
const SLOT_BODY: u32 = 8;
/// The guest's MXCSR (default rounding, exceptions masked).
const MXCSR: u32 = 0x1f80;

fn read<T>(cx: &Cx, f: impl FnOnce(&dyn guest_layout::GuestMemory) -> Result<T, guest_layout::MemFault>, what: &str) -> T {
    cx.read(f).unwrap_or_else(|e| panic!("unit after root: {what}: {e:?}"))
}

/// `badc0(handle, -1)`: the body of the object `handle` names, or none. The
/// slot is live when its index is under the array's high-water mark and its
/// salt (a signed half-word, zero for a free slot) equals the handle's high
/// half (a signed shift).
fn lookup(cx: &Cx, handle: u32) -> Option<u32> {
    if handle == NONE {
        return None;
    }
    let array = read(cx, |m| m.u32(points::OBJECTS.base), "the objects array");
    let index = handle & 0xffff;
    if (index as i32) >= read(cx, |m| m.u32(array.wrapping_add(HIGH_WATER)), "the high-water mark") as i32 {
        return None;
    }
    let size = read(cx, |m| m.u32(array.wrapping_add(ELEMENT_SIZE)), "the element size");
    let data = read(cx, |m| m.u32(array.wrapping_add(DATA)), "the data");
    let slot = data.wrapping_add(size.wrapping_mul(index));
    let salt = read(cx, |m| m.u16(slot), "the salt") as i16;
    if salt == 0 || i32::from(salt) != (handle as i32) >> 16 {
        return None;
    }
    // The type mask is all ones: every live object passes, but a body
    // pointer of zero reads as none.
    let body = read(cx, |m| m.u32(slot.wrapping_add(SLOT_BODY)), "the slot's body");
    (body != 0).then_some(body)
}

/// The unit `unit`'s matrix at `matrix`, composed after its parent's root
/// node matrix.
pub(super) fn after_root(cx: &Cx, unit: u32, matrix: u32) {
    let array = read(cx, |m| m.u32(points::OBJECTS.base), "the objects array");
    let data = read(cx, |m| m.u32(array.wrapping_add(DATA)), "the data");
    let slot = read(cx, |m| m.u32(data.wrapping_add(3 * 4 * (unit & 0xffff)).wrapping_add(SLOT_BODY)), "the unit's body");
    let block = read(cx, |m| m.u16(slot.wrapping_add(PARENT_BLOCK)), "the parent block") as i16 as i32 as u32;
    let parent = read(cx, |m| m.u32(slot.wrapping_add(block).wrapping_add(PARENT_HANDLE)), "the parent handle");
    let Some(body) = lookup(cx, parent) else { return };
    let node = read(cx, |m| m.u16(body.wrapping_add(ROOT_MATRIX)), "the root node") as i16 as i32 as u32;
    let a = matrix_at(cx, body.wrapping_add(node));
    let b = matrix_at(cx, matrix);
    let (out, _) = compose(&mut Fp::guest(MXCSR), &a, &b);
    cx.write(|m| m.write(matrix, &out.to_bytes())).unwrap_or_else(|e| panic!("unit after root: the matrix at {matrix:#x}: {e:?}"));
}

fn matrix_at(cx: &Cx, at: u32) -> NodeMatrix {
    let mut bytes = [0u8; 0x34];
    cx.read(|m| m.read(at, &mut bytes)).unwrap_or_else(|e| panic!("unit after root: the matrix at {at:#x}: {e:?}"));
    NodeMatrix::from_bytes(&bytes)
}

/// `112dc0 (unit: stack 0, matrix: stack 1)`; `ret 8`.
pub async fn after_root_entry(cx: Cx) -> EntryResult {
    let (unit, matrix) = (cx.arg(0)?, cx.arg(1)?);
    after_root(&cx, unit, matrix);
    Ok(Ret::new(unit, 8))
}

pub(crate) fn install(b: &mut Builder) {
    b.raw()
        .implement_async(&points::UNIT_AFTER_ROOT, LABEL, |cx| -> EntryFuture { Box::pin(after_root_entry(cx)) })
        .replaces_guest();
}
