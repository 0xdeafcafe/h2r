//! `cc460 (unit) -> al`, `ret 4`, the hold test `players_after` counts in
//! `P+0x3e`, read from `h2 disasm`: whether the unit's topmost parent's
//! rigid body is held against the world.
//!
//! | Step | Guest | Rust |
//! |---|---|---|
//! | the topmost parent `T` of the unit (`+0x14` up to -1) | the walk | the same |
//! | `T`'s header: `+4` not `0xffff`, `+2` bits 0 and 6; its object's `+0xc0` bit 6 and rigid body `+0xb4` | out with 0 | the same |
//! | the body `B = [[0x51e9b8]+0x44] + 0xa0 * index` and its shape `b67a0(B)` | `b67a0` | [`shape_index`] |
//! | the shape's phantom `[[B+0x70] + 0x60 * s + 0x40]`: `+0x40` not 0 out | | the same |
//! | `1d0c00(B, s)`: the shape's type is 6 (a virtual on the Havok shape) out | `1d0c00` | a guest call |
//! | the query `168f40(0x14800005, &v, T, unit)` with `v` the shape's `+0x70` | `168f40` | a guest call, the collision system's |
//!
//! `1d0c00` reads `eax` and `ecx`; `168f40` reads its stack only, and gets
//! retail's `eax`, `ecx` and `edx` too.

use crate::players_phases::OBJECTS;
use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};

type R<T> = Result<T, MemFault>;

pub const ENTRY: u32 = 0x000c_c460;
/// `1d0c00 (body: ecx, shape: eax) -> al`: the shape's type is 6.
pub const SHAPE_TYPE: u32 = 0x001d_0c00;
/// The collision query.
pub const QUERY: u32 = 0x0016_8f40;
const RIGID_BODIES: u32 = 0x0051_e9b8;
const QUERY_FLAGS: u32 = 0x1480_0005;
const NONE: u32 = u32::MAX;

fn at(p: u32, n: u32) -> u32 {
    p.wrapping_add(n)
}

/// `b67a0 (body: ecx) -> ax`: the body's shape `+0x18` when it is below
/// the count `+0x74`, else -1.
pub fn shape_index(m: &dyn GuestMemory, body: u32) -> R<i16> {
    let s = m.u8(at(body, 0x18))? as i8;
    if s < 0 || s as i32 >= m.u32(at(body, 0x74))? as i32 {
        return Ok(-1);
    }
    Ok(s as i16)
}

/// `cc460`. `v` is the 12 bytes of the guest frame the query reads.
pub async fn run(
    cx: &Cx,
    unit: u32,
    v: u32,
    call: impl Fn(u32) -> GuestCall,
) -> Result<bool, EntryError> {
    let found = cx.read(|m| -> R<Option<(u32, u32, u32)>> {
        let headers = m.u32(at(m.u32(OBJECTS)?, 0x44))?;
        let mut top = NONE;
        let mut h = unit;
        while h != NONE {
            top = h;
            h = m.u32(at(m.u32(at(headers, (h & 0xffff) * 12 + 8))?, 0x14))?;
        }
        let header = at(headers, (top & 0xffff).wrapping_mul(12));
        let object = m.u32(at(header, 8))?;
        if m.u16(at(header, 4))? == 0xffff {
            return Ok(None);
        }
        let bits = m.u8(at(header, 2))?;
        if bits & 1 == 0 || bits & 0x40 == 0 || (m.u8(at(object, 0xc0))? >> 6) & 1 == 0 {
            return Ok(None);
        }
        let rigid = m.u32(at(object, 0xb4))?;
        if rigid == NONE {
            return Ok(None);
        }
        let body = at(
            m.u32(at(m.u32(RIGID_BODIES)?, 0x44))?,
            (rigid & 0xffff).wrapping_mul(0xa0),
        );
        let s = shape_index(m, body)?;
        if s == -1 {
            return Ok(None);
        }
        let row = (s as i32 as u32).wrapping_mul(0x60);
        let phantom = m.u32(at(at(m.u32(at(body, 0x70))?, row), 0x40))?;
        if m.u8(at(phantom, 0x40))? != 0 {
            return Ok(None);
        }
        Ok(Some((top, body, s as i32 as u32)))
    })?;
    let Some((top, body, s)) = found else {
        return Ok(false);
    };
    let row = s.wrapping_mul(0x60);
    let regs = cx.call(call(SHAPE_TYPE).eax(s).ecx(body)).await?;
    if regs.eax & 0xff != 0 {
        return Ok(false);
    }
    let shape = cx.write(|m| -> R<u32> {
        let phantom = m.u32(at(at(m.u32(at(body, 0x70))?, row), 0x40))?;
        let shape = m.u32(at(phantom, 0x3c))?;
        for i in 0..3 {
            let x = m.u32(at(shape, 0x70 + 4 * i))?;
            m.set_u32(at(v, 4 * i), x)?;
        }
        Ok(shape)
    })?;
    let regs =
        cx.call(call(QUERY).eax(at(shape, 0x70)).ecx(unit).edx(v).args([
            QUERY_FLAGS,
            v,
            top,
            unit,
        ]))
        .await?;
    Ok(regs.eax & 0xff != 0)
}

#[cfg(test)]
mod tests;
