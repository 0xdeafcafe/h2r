//! The eye test of `objects_can_see_object` and `objects_can_see_flag`:
//! `0x000cc2b0(observer: ecx, point: edi, angle: stack)`, with the marker
//! lookup `0x000b8d30` its eye position comes from
//! (`sim_native::marker::world_position`, docs/rewrites/engine/markers.md)
//! and the vector normalise `0x00030bf0` it calls.
//!
//! The eye is the world position of the observer's marker `0x04000095`
//! (its root frame when it has none). The vector from the eye to the point
//! is taken on the x87 stack and stored as singles, normalised (a vector
//! shorter than `[0x0045dbdc]` is left as it is), and dotted with the
//! forward vector at body `+0x18c`; the point is seen when the dot product
//! is above the cosine of the angle (`fcos`, then `ja`).
use super::leaves::object_body;
use crate::sim_native::Memory;
use guest_layout::memory::{GuestMemory, MemFault};
use runtime::GuestFault;
use runtime::guest::{Access, FaultReason};
use sim_core::det::{Fp, X87};
use std::cmp::Ordering;

/// The eye marker's name.
const EYE_MARKER: u32 = 0x0400_0095;
/// The degrees-to-radians constant `0x0029f7a0` and `0x0029f970` scale the
/// angle by (`mulss`), the length floor and the numerator `0x00030bf0`
/// reads.
const RADIANS: u32 = 0x0045_dc54;
const LENGTH_FLOOR: u32 = 0x0045_dbdc;
const NUMERATOR: u32 = 0x0045_dbc0;
/// The MXCSR and x87 control word the guest runs under.
const MXCSR: u32 = 0x1f80;
const CONTROL: u16 = 0x027f;

/// A `GuestMemory` as the marker kernel reads it. Nothing here writes.
struct Reader<'a>(&'a dyn GuestMemory);

fn guest_fault(f: MemFault, access: Access) -> GuestFault {
    GuestFault { addr: f.addr, len: f.len as usize, access, reason: FaultReason::Unmapped }
}

impl Memory for Reader<'_> {
    fn read_bytes(&self, addr: u32, dst: &mut [u8], _alignment: u32) -> Result<(), GuestFault> {
        self.0.read(addr, dst).map_err(|f| guest_fault(f, Access::Read))
    }
    fn write_bytes(&mut self, addr: u32, src: &[u8], _alignment: u32) -> Result<(), GuestFault> {
        Err(GuestFault { addr, len: src.len(), access: Access::Write, reason: FaultReason::Protection })
    }
}

fn mem_fault(f: GuestFault) -> MemFault {
    MemFault { addr: f.addr, len: f.len as u32, write: f.access == Access::Write }
}

/// The world position of `object`'s marker `name` (`0x000b8d30`, `cl`
/// clear, capacity 1). A decline of the kernel panics by name, as the
/// port does.
pub fn marker_position(m: &dyn GuestMemory, object: u32, name: u32) -> Result<[u32; 3], MemFault> {
    match crate::sim_native::marker::world_position(&Reader(m), MXCSR, object, name).map_err(mem_fault)? {
        Ok(position) => Ok(position),
        Err(why) => unimplemented!("anim marker: {}", why.name()),
    }
}

/// The angle in radians the callers pass: `angle * [0x0045dc54]` (`mulss`).
pub fn radians(m: &mut dyn GuestMemory, angle: u32) -> Result<u32, MemFault> {
    Ok(Fp::guest(MXCSR).mul(angle, m.u32(RADIANS)?))
}

/// `0x000cc2b0`: whether `point` (three singles) is within `angle`
/// (radians, a single) of the forward vector of `observer`'s eye.
pub fn sees(m: &mut dyn GuestMemory, observer: u32, point: [u32; 3], angle: u32) -> Result<bool, MemFault> {
    let body = object_body(m, observer)?;
    let eye = marker_position(m, observer, EYE_MARKER)?;
    let x = X87::new(CONTROL);
    let mut delta = [0u32; 3];
    for i in 0..3 {
        delta[i] = x.store32(x.sub(x.load32(point[i]), x.load32(eye[i])));
    }
    normalise(m, &x, &mut delta)?;
    let forward = |i: u32| m.u32(body.wrapping_add(0x18c + 4 * i));
    let mut dot = x.mul(x.load32(delta[2]), x.load32(forward(2)?));
    dot = x.add(dot, x.mul(x.load32(delta[1]), x.load32(forward(1)?)));
    dot = x.add(dot, x.mul(x.load32(delta[0]), x.load32(forward(0)?)));
    let cosine = x.cos(x.load32(angle));
    Ok(x.compare(dot, cosine, false) == Some(Ordering::Greater))
}

/// `0x00030bf0`: scale the vector to unit length with `1 / length`, the
/// length a single from the x87 square root; a length under the floor
/// leaves the vector as it is.
fn normalise(m: &mut dyn GuestMemory, x: &X87, v: &mut [u32; 3]) -> Result<(), MemFault> {
    let [a, b, c] = v.map(|bits| x.load32(bits));
    let sum = x.add(x.add(x.mul(a, a), x.mul(b, b)), x.mul(c, c));
    let length = x.sqrt(sum);
    let stored = x.store32(length);
    if x.compare(x.load32(m.u32(LENGTH_FLOOR)?), x.abs(length), false) == Some(Ordering::Greater) {
        return Ok(());
    }
    let mut fp = Fp::guest(MXCSR);
    let scale = fp.div(m.u32(NUMERATOR)?, stored);
    for bits in v.iter_mut() {
        *bits = fp.mul(scale, *bits);
    }
    Ok(())
}
