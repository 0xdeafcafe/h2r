//! `176780`, an effect on an object (`ret 10h`), read from `h2 disasm`:
//! the effect's creation record, built in the guest frame, with the
//! object's world position (`b9dd0`) and the record's two location rows
//! (`176330`) in Rust. The record goes to the effect system's creation
//! `175fa0`, which stays a guest call (the effects lane owns it).
//!
//! The record, `0xa4` bytes from the frame's `esp` once `esi` and `edi`
//! are popped:
//!
//! | Offset | Value |
//! |---|---|
//! | `+0` | 5 |
//! | `+4` | the effect tag |
//! | `+8` | the object |
//! | `+0xc`, `+0x10`, `+0x14` | -1, -1, the word -1 (`+0x14`); the caller's three dwords when `ebx` is not 0 |
//! | `+0x18` | the word -1 |
//! | `+0x20` | `176330`'s result (`+0x6c`), `+0x24` 2 |
//! | `+0x40`, `+0x44` | `xmm0`, the second argument |
//! | `+0x48`, `+0x4c` | the third and fourth arguments |
//! | `+0x54`, `+0x58` | `0xff808080` |
//! | `+0x60` | the object's world position (`b9dd0`) |
//! | `+0x6c` | `176330`'s rows |
//!
//! Everything else up to `+0x60` is 0, and the rows fill the record to
//! its end.

use crate::players_phases::object_of;
use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};

type M = dyn GuestMemory;
type R<T> = Result<T, MemFault>;

pub const ENTRY: u32 = 0x0017_6780;
/// The effect system's creation from a record.
pub const CREATE: u32 = 0x0017_5fa0;
/// The record's size.
pub const RECORD: u32 = 0xa4;
const ONE: u32 = 0x0045_dbc0;
/// `176330`'s two vectors.
const FORWARD: u32 = 0x0046_87bc;
const UP: u32 = 0x0046_87b0;

fn at(p: u32, n: u32) -> u32 {
    p.wrapping_add(n)
}

/// The arguments of one `176780` call.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Effect {
    /// `edx`.
    pub object: u32,
    /// `ebx`: three dwords copied into the record, or 0.
    pub at: u32,
    /// `xmm0`'s low lane.
    pub scale: u32,
    /// The four stack arguments.
    pub args: [u32; 4],
}

/// Writes the record `176780` builds at `record`.
pub fn build(m: &mut M, e: Effect, record: u32) -> R<()> {
    let s = record;
    for i in 0..0x18 {
        m.set_u32(at(s, 4 * i), 0)?;
    }
    m.set_u16(at(s, 0x18), 0xffff)?;
    m.set_u32(at(s, 0x10), u32::MAX)?;
    m.set_u32(at(s, 0xc), u32::MAX)?;
    m.set_u16(at(s, 0x14), 0xffff)?;
    m.set_u32(at(s, 0x54), 0xff80_8080)?;
    m.set_u32(at(s, 0x58), 0xff80_8080)?;
    m.set_u32(at(s, 4), e.args[0])?;
    m.set_u32(s, 5)?;
    m.set_u32(at(s, 0x40), e.scale)?;
    m.set_u32(at(s, 0x4c), e.args[3])?;
    m.set_u32(at(s, 0x34), 0)?;
    m.set_u32(at(s, 0x38), 0)?;
    m.set_u16(at(s, 0x3c), 0)?;
    m.set_u32(at(s, 0x30), 0)?;
    m.set_u32(at(s, 0x5c), 0)?;
    m.set_u32(at(s, 8), e.object)?;
    m.set_u32(at(s, 0x44), e.args[1])?;
    m.set_u32(at(s, 0x48), e.args[2])?;
    world_position(m, e.object, at(s, 0x60))?;
    let rows = locations(m, at(s, 0x6c), at(s, 0x60))?;
    m.set_u32(at(s, 0x20), rows)?;
    m.set_u32(at(s, 0x24), 2)?;
    if e.at != 0 {
        for i in 0..3 {
            let v = m.u32(at(e.at, 4 * i))?;
            m.set_u32(at(s, 0xc + 4 * i), v)?;
        }
    }
    Ok(())
}

/// `176780`: the record at `record`, then the creation. `call` builds a
/// guest call that keeps the caller's frame.
pub async fn run(
    cx: &Cx,
    e: Effect,
    record: u32,
    call: impl Fn(u32) -> GuestCall,
) -> Result<(), EntryError> {
    cx.write(|m| build(m, e, record))?;
    cx.call(call(CREATE).args([record])).await?;
    Ok(())
}

/// `b9dd0 (object: eax, out: esi) -> eax`: `+0x64` as it is with no
/// parent, else through the parent's node `+0x18` (scaled unless the
/// node's scale is 1.0).
pub fn world_position(m: &mut M, object: u32, out: u32) -> R<u32> {
    let o = object_of(m, object)?;
    let parent = m.u32(at(o, 0x14))?;
    if parent == u32::MAX {
        for i in 0..3 {
            let v = m.u32(at(o, 0x64 + 4 * i))?;
            m.set_u32(at(out, 4 * i), v)?;
        }
        return Ok(out);
    }
    let (mut x, mut y, mut z) = (
        m.f32(at(o, 0x64))?,
        m.f32(at(o, 0x68))?,
        m.f32(at(o, 0x6c))?,
    );
    let node = (m.u8(at(o, 0x18))? as i8 as i32 as u32).wrapping_mul(0x34);
    let p = object_of(m, parent)?;
    let n = at(at(p, node), m.u16(at(p, 0x116))? as i16 as i32 as u32);
    let s = m.f32(n)?;
    if s != m.f32(ONE)? {
        x = s * x;
        y = s * y;
        z = s * z;
    }
    // The node: scale, forward, left, up, position.
    let k: Vec<f32> = (0..13).map(|i| m.f32(at(n, 4 * i))).collect::<R<_>>()?;
    let ox = k[7] * z + k[4] * y + k[1] * x + k[10];
    let oy = k[8] * z + k[5] * y + k[2] * x + k[11];
    let oz = k[9] * z + k[6] * y + k[3] * x + k[12];
    m.set_f32(out, ox)?;
    m.set_f32(at(out, 4), oy)?;
    m.set_f32(at(out, 8), oz)?;
    Ok(out)
}

/// `176330 (out: eax, position: ecx) -> eax`: two location rows on the
/// position, each with its own vector and kind.
pub fn locations(m: &mut M, out: u32, position: u32) -> R<u32> {
    let pos = [
        m.u32(position)?,
        m.u32(at(position, 4))?,
        m.u32(at(position, 8))?,
    ];
    let fwd = m.u32(FORWARD)?;
    for i in 0..3 {
        let v = m.u32(at(fwd, 4 * i))?;
        m.set_u32(at(out, 0xc + 4 * i), v)?;
        m.set_u32(at(out, 4 * i), pos[i as usize])?;
    }
    m.set_u32(at(out, 0x18), 0x0700_00c0)?;
    let up = m.u32(UP)?;
    for i in 0..3 {
        let v = m.u32(at(up, 4 * i))?;
        m.set_u32(at(out, 0x28 + 4 * i), v)?;
        m.set_u32(at(out, 0x1c + 4 * i), pos[i as usize])?;
    }
    m.set_u32(at(out, 0x34), 0x0200_00ca)?;
    Ok(out)
}

#[cfg(test)]
mod tests;
