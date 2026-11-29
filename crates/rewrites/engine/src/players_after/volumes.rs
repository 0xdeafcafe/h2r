//! The BSP switch volumes `players_after` tests each unit against: the
//! trigger volume test `11c470` with its matrix `11c380` (`1420f0`,
//! `142a60`, `16da90`), and the switch request `12b850` with its HUD
//! clear `24cdaf`, read from `h2 disasm`.
//!
//! | Function | Rust | What it does |
//! |---|---|---|
//! | `11c470 (volume: eax, point: edi) -> al` | [`inside`] | the point in the volume's box: its matrix, the point into it, each axis in `(0, extent)` |
//! | `11c380 (volume: eax, out: ebx) -> al` | [`volume_matrix`] | the volume's matrix, on its object's node when it names one; false when the object or node is gone |
//! | `1420f0 (up: eax, forward: ecx, out: edx, at: esi)` | [`basis`] | a unit-scale matrix from forward, up (left their cross) and a position |
//! | `142a60 (a: ecx, b: edx, out)` | [`multiply`] | `a * b`, `mulps`/`addps` lane by lane; `out` may be `b` |
//! | `16da90 (model: ecx, name: edi) -> eax` | [`node_named`] | the model's node of that name, or -1 |
//! | `12b850 (bsp: ax)` | [`switch`] | the pending switch `[0x547f78]` and its flag `[0x547f73]`; in a campaign the HUD's switch message, from the string `1a0180` and the message `24cbee`, which stay guest calls |
//! | `24cdaf` | [`hud_clear`] | the HUD message bytes of all four users |
//!
//! A matrix is `0x34` bytes: scale, forward, left, up, position.

use crate::players_phases::object_of;
use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};

type M = dyn GuestMemory;
type R<T> = Result<T, MemFault>;

const NONE: u32 = u32::MAX;
/// The scenario: `+0x10c` trigger volumes (`0x44` bytes each), `+0x210`
/// the structure BSP count.
const SCENARIO: u32 = 0x004e_0350;
/// The object name table, a handle per name.
const OBJECT_NAMES: u32 = 0x004d_e2d0;
const TAGS: u32 = 0x004e_3b44;
const ONE: u32 = 0x0045_dbc0;
const ENGINE: u32 = 0x004e_6948;
const GLOBALS: u32 = crate::players_phases::GLOBALS;
const KIND: u32 = 0x0046_86c4;
/// The pending switch's BSP and its flag.
pub const PENDING_BSP: u32 = 0x0054_7f78;
pub const PENDING_FLAG: u32 = 0x0054_7f73;
/// The HUD globals and the user interface globals.
const HUD: u32 = 0x0050_23f4;
const UI_GLOBALS: u32 = 0x0051_0c94;
/// The string list lookup and the HUD message.
pub const STRING: u32 = 0x001a_0180;
pub const MESSAGE: u32 = 0x0024_cbee;
/// The two message ids.
const TO_KIND: u32 = 0x0f00_06a3;
const TO_OTHER: u32 = 0x1100_06a2;

fn at(p: u32, n: u32) -> u32 {
    p.wrapping_add(n)
}

fn v3(m: &M, p: u32) -> R<[f32; 3]> {
    Ok([m.f32(p)?, m.f32(at(p, 4))?, m.f32(at(p, 8))?])
}

/// `11c470 (volume: eax, point: edi) -> al`. `scratch` holds the `0x34`
/// byte matrix the guest keeps in its frame.
pub fn inside(m: &mut M, volume: u32, point: u32, scratch: u32) -> R<bool> {
    if !volume_matrix(m, volume, scratch)? {
        return Ok(false);
    }
    let v = at(
        m.u32(at(m.u32(SCENARIO)?, 0x10c))?,
        volume.wrapping_mul(0x44),
    );
    let mx: Vec<f32> = (0..13)
        .map(|i| m.f32(at(scratch, 4 * i)))
        .collect::<R<_>>()?;
    let scale = mx[0];
    // `ucomiss; lahf; test ah, 44h; jnp`: taken on equal only.
    if scale == 0.0 {
        return Ok(false);
    }
    let p = v3(m, point)?;
    let (mut d0, mut d1, mut d2) = (p[0] - mx[10], p[1] - mx[11], p[2] - mx[12]);
    let one = m.f32(ONE)?;
    if scale != one {
        let inv = one / scale;
        d0 = inv * d0;
        d1 = inv * d1;
        d2 = inv * d2;
    }
    let a = mx[3] * d2 + mx[2] * d1 + mx[1] * d0;
    let b = mx[6] * d2 + mx[5] * d1 + mx[4] * d0;
    let c = mx[9] * d2 + mx[8] * d1 + mx[7] * d0;
    let ext = v3(m, at(v, 0x30))?;
    Ok(a > 0.0 && b > 0.0 && c > 0.0 && ext[0] > a && ext[1] > b && ext[2] > c)
}

/// `11c380 (volume: eax, out: ebx) -> al`.
pub fn volume_matrix(m: &mut M, volume: u32, out: u32) -> R<bool> {
    let v = at(
        m.u32(at(m.u32(SCENARIO)?, 0x10c))?,
        volume.wrapping_mul(0x44),
    );
    let name = m.u16(at(v, 4))?;
    if name == 0xffff {
        basis(m, at(v, 0x18), at(v, 0xc), out, at(v, 0x24))?;
        return Ok(true);
    }
    if (name as i16) < 0 || name >= 0x280 {
        return Ok(false);
    }
    let handle = m.u32(at(m.u32(OBJECT_NAMES)?, name as u32 * 4))?;
    if handle == NONE {
        return Ok(false);
    }
    let o = object_of(m, handle)?;
    let tag = m.u32(o)? & 0xffff;
    let def = m.u32(at(m.u32(TAGS)?, (tag << 4) + 8))?;
    let model = m.u32(at(def, 0x38))?;
    let node = node_named(m, model, m.u32(at(v, 8))?)?;
    if node == NONE {
        return Ok(false);
    }
    basis(m, at(v, 0x18), at(v, 0xc), out, at(v, 0x24))?;
    let o = object_of(m, handle)?;
    let nodes = at(o, m.u16(at(o, 0x116))? as i16 as i32 as u32);
    let a = at(nodes, (node as u16 as i16 as i32 as u32).wrapping_mul(0x34));
    multiply(m, a, out, out)?;
    Ok(true)
}

/// `1420f0 (up: eax, forward: ecx, out: edx, at: esi)`.
pub fn basis(m: &mut M, up: u32, forward: u32, out: u32, pos: u32) -> R<()> {
    let one = m.u32(ONE)?;
    m.set_u32(out, one)?;
    let f = v3(m, forward)?;
    let u = v3(m, up)?;
    for i in 0..3 {
        m.set_f32(at(out, 4 + 4 * i), f[i as usize])?;
    }
    m.set_f32(at(out, 0x18), f[1] * u[0] - f[0] * u[1])?;
    m.set_f32(at(out, 0x14), u[2] * f[0] - f[2] * u[0])?;
    m.set_f32(at(out, 0x10), f[2] * u[1] - u[2] * f[1])?;
    for i in 0..3 {
        m.set_f32(at(out, 0x1c + 4 * i), u[i as usize])?;
    }
    let p = v3(m, pos)?;
    for i in 0..3 {
        m.set_f32(at(out, 0x28 + 4 * i), p[i as usize])?;
    }
    Ok(())
}

/// `142a60 (a: ecx, b: edx, out)`, `ret 4`: every read of `b` comes before
/// the write that covers it, so `out` may be `b`.
pub fn multiply(m: &mut M, a: u32, b: u32, out: u32) -> R<()> {
    let a: Vec<f32> = (0..13).map(|i| m.f32(at(a, 4 * i))).collect::<R<_>>()?;
    let b: Vec<f32> = (0..13).map(|i| m.f32(at(b, 4 * i))).collect::<R<_>>()?;
    let (s, f, l, u, p) = (a[0], &a[1..4], &a[4..7], &a[7..10], &a[10..13]);
    let mut r = [0f32; 13];
    r[0] = b[0] * s;
    for k in 0..3 {
        r[10 + k] = ((b[10] * f[k] + b[11] * l[k]) + b[12] * u[k]) * s + p[k];
        for row in 0..3 {
            let x = &b[1 + 3 * row..4 + 3 * row];
            r[1 + 3 * row + k] = x[0] * f[k] + (x[1] * l[k] + x[2] * u[k]);
        }
    }
    for (i, v) in r.iter().enumerate() {
        m.set_f32(at(out, 4 * i as u32), *v)?;
    }
    Ok(())
}

/// `16da90 (model: ecx, name: edi) -> eax`.
pub fn node_named(m: &M, model: u32, name: u32) -> R<u32> {
    if model == NONE {
        return Ok(NONE);
    }
    let def = m.u32(at(m.u32(TAGS)?, ((model & 0xffff) << 4) + 8))?;
    let count = m.u32(at(def, 0x78))? as i32;
    let rows = m.u32(at(def, 0x7c))?;
    for i in 0..count.max(0) as u32 {
        if m.u32(at(rows, i * 0x5c))? == name {
            return Ok(i);
        }
    }
    Ok(NONE)
}

/// `24cdaf`.
pub fn hud_clear(m: &mut M) -> R<()> {
    let base = at(m.u32(HUD)?, 0x82);
    for user in 0..4 {
        for j in 0..4 {
            m.set_u8(at(base, user * 0x4e0 + j * 0x88), 0)?;
        }
    }
    Ok(())
}

/// `12b850 (bsp: ax)`. `text` is the guest frame's `0x200`-byte string
/// buffer; `call` builds a guest call that keeps the caller's frame.
pub async fn switch(
    cx: &Cx,
    bsp: u16,
    text: u32,
    call: impl Fn(u32) -> GuestCall,
) -> Result<(), EntryError> {
    let count = cx.read(|m| -> R<i32> { Ok(m.u32(at(m.u32(SCENARIO)?, 0x210))? as i32) })?;
    if (bsp as i16) < 0 || bsp as i16 as i32 >= count {
        return Ok(());
    }
    let kind = cx.read(|m| m.u16(KIND))?;
    let id = if bsp == kind {
        let go = cx.write(|m| -> R<bool> {
            if m.u8(PENDING_FLAG)? == 0 {
                return Ok(false);
            }
            m.set_u16(PENDING_BSP, bsp)?;
            m.set_u8(PENDING_FLAG, 0)?;
            Ok(true)
        })?;
        if !go {
            return Ok(());
        }
        TO_KIND
    } else {
        cx.write(|m| -> R<()> {
            m.set_u16(PENDING_BSP, bsp)?;
            m.set_u8(PENDING_FLAG, 1)
        })?;
        TO_OTHER
    };
    // Only a campaign shows the message.
    if cx.read(|m| -> R<u32> { m.u32(at(m.u32(ENGINE)?, 8)) })? != 1 {
        return Ok(());
    }
    let (user, string) = cx.write(|m| -> R<(u32, u32)> {
        hud_clear(m)?;
        let g = m.u32(GLOBALS)?;
        let mut user = NONE;
        for k in 0..4 {
            if m.u32(at(g, 0xc + 4 * k))? != NONE {
                user = k;
                break;
            }
        }
        m.set_u16(text, 0)?;
        let ui = m.u32(UI_GLOBALS)?;
        let list = if ui == 0 { NONE } else { m.u32(at(ui, 0x3fc))? };
        Ok((user, list))
    })?;
    if string != NONE {
        cx.call(call(STRING).eax(string).edi(id).args([text]))
            .await?;
    }
    cx.call(call(MESSAGE).eax(user).args([text])).await?;
    Ok(())
}

#[cfg(test)]
mod tests;
