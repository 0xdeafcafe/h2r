//! The view arithmetic of the guest's view setup `0x000132d0` and target
//! switch `0x00014bc0`, read from guest memory: the view's transform
//! ([`transform`]), its viewport ([`viewport`]), the screen target
//! ([`screen_target`]), the target cache's surfaces ([`cached`]) and the
//! clear colour's packing ([`pack`]). The ocean reflection
//! (`water_end::ocean::reflection`) and the target bind
//! (`crate::target_bind`) use them.
//!
//! The setup and the view end `0x00013c20` themselves are cut with the
//! frame that called them (docs/rewrites/engine/render-loop.md, "One frame"):
//! the frame graph binds and clears the frame's targets.

use guest_layout::memory::{GuestMemory, MemFault};

/// The render context the view is copied to, and the view's size.
pub const CONTEXT: u32 = 0x0048_5600;
pub const VIEW_SIZE: u32 = 0x298;
/// The view's target id (0, or `0x12` for view kind 1).
pub const TARGET: u32 = 0x0048_58b8;
/// The guest's shadow of the transform constants, written unless bit 4
/// of [`CONSTANT_FLAGS`] is set.
pub const TRANSFORM_SHADOW: u32 = 0x0040_7738;
pub const CONSTANT_FLAGS: u32 = 0x0040_4fe8;

/// The target-0 surfaces the target switch `0x00014bc0` binds; target
/// `0x12` binds the cache's surface for it ([`cached`]) on the same depth.
pub const VIEW_COLOUR: u32 = 0x0050_935c;
pub const VIEW_DEPTH: u32 = 0x0050_9364;
/// View kind 1's target.
pub const CACHED_TARGET: u32 = 0x12;
/// The render-target cache `0x0001dcf0` reads: records of `0x98` bytes.
pub const TARGET_CACHE: u32 = 0x004b_4b58;
pub const TARGET_RECORD: u32 = 0x98;
/// The screen-target pick `0x00025960` reads: two records' live word and
/// their off byte.
pub const SCREEN_A: (u32, u32) = (0x004b_57c0, 0x004b_57cd);
pub const SCREEN_B: (u32, u32) = (0x004b_5690, 0x004b_569d);

/// The constants the arithmetic reads.
const ONE: u32 = 0x0045_dbc0;
const HALF: u32 = 0x0045_dbbc;
const MINUS_HALF: u32 = 0x0045_dbc4;
const SCALE: u32 = 0x0046_70c8;
const SCALE_MIN: u32 = 0x0045_df78;
const SCALE_OFF: u32 = 0x0050_93fc;
const Z_OFFSET: u32 = 0x0045_de50;
const KIND2_EXTENT: u32 = 0x0045_dd60;
const ROW_SCALE: u32 = 0x0045_dd40;
const TRANSFORM_27: u32 = 0x0045_dc0c;
const TRANSFORM_31: u32 = 0x0045_e460;
const COLOUR_SCALE: u32 = 0x0045_dc38;

/// The words of guest stack below the call the cut stages the device's
/// arguments in, as the body's own frame would hold them.
pub const SCRATCH: u32 = 0x200;

type Cause = &'static str;

fn unread(_: MemFault) -> Cause {
    "unread"
}

fn word(mem: &dyn GuestMemory, at: u32) -> Result<u32, Cause> {
    mem.u32(at).map_err(unread)
}

fn float(mem: &dyn GuestMemory, at: u32) -> Result<f32, Cause> {
    mem.f32(at).map_err(unread)
}

fn short(mem: &dyn GuestMemory, at: u32) -> Result<i32, Cause> {
    mem.u16(at).map(|v| i32::from(v as i16)).map_err(unread)
}

fn byte(mem: &dyn GuestMemory, at: u32) -> Result<u8, Cause> {
    mem.u8(at).map_err(unread)
}

/// The scale `0x00012fa0` and `0x00014bc0` clamp: `[0x004670c8]` into
/// `[0x0045df78]..1.0` when the view's byte `+7` is set and `[0x005093fc]`
/// is not, else 1.0. As the guest compares, a NaN passes through.
fn view_scale(mem: &dyn GuestMemory, view: u32) -> Result<f32, Cause> {
    let one = float(mem, ONE)?;
    if byte(mem, view.wrapping_add(7))? == 0 || byte(mem, SCALE_OFF)? != 0 {
        return Ok(one);
    }
    let (lo, x) = (float(mem, SCALE_MIN)?, float(mem, SCALE)?);
    Ok(if lo > x {
        lo
    } else if x > one {
        one
    } else {
        x
    })
}

/// The view-projection rows `0x00012d50` builds with BL 0 for the view's
/// matrices at `m` (its `+0x8c`): per row `i`, the projection column at
/// `+0x78 + 4i` through the 3x4 matrix at `+4`, times `[0x0045dd40]` over
/// the context's `+0x5c` (here the view's, which the context copies).
/// The operations in the body's order (`0x00012de2..0x00012edc`).
pub fn rows(mem: &dyn GuestMemory, view: u32) -> Result<[f32; 16], Cause> {
    let m = view.wrapping_add(0x8c);
    let s = float(mem, ROW_SCALE)? / float(mem, view.wrapping_add(0x5c))?;
    let v = |k: u32| float(mem, m.wrapping_add(4 * k));
    let (v1, v2, v3, v4, v5, v6) = (v(1)?, v(2)?, v(3)?, v(4)?, v(5)?, v(6)?);
    let (v7, v8, v9, v10, v11, v12) = (v(7)?, v(8)?, v(9)?, v(10)?, v(11)?, v(12)?);
    let mut out = [0.0; 16];
    for i in 0..4u32 {
        let a = |k: u32| float(mem, m.wrapping_add(0x78 + 4 * i + 0x10 * k));
        let (a0, a1, a2, a3) = (a(0)?, a(1)?, a(2)?, a(3)?);
        let row = [
            (a2 * v3 + v1 * a0 + a1 * v2) * s,
            (a2 * v6 + a0 * v4 + a1 * v5) * s,
            (a2 * v9 + v8 * a1 + a0 * v7) * s,
            a3 * s + (a2 * v12 + v11 * a1 + a0 * v10) * s,
        ];
        out[4 * i as usize..4 * i as usize + 4].copy_from_slice(&row);
    }
    Ok(out)
}

/// The 48 constant words `0x00012fa0` loads at `c[-96]` (**Code**
/// `0x00012fa0..0x000132c8`): the rows, the view's matrix words from
/// `+0xc4`, its point at `+0x18`, and the screen mapping from the window
/// at `+0x48` (top, left, bottom, right).
pub fn transform(mem: &dyn GuestMemory, view: u32) -> Result<[u32; 48], Cause> {
    let at = |off: u32| view.wrapping_add(off);
    let (top, left) = (short(mem, at(0x48))?, short(mem, at(0x4a))?);
    let (bottom, right) = (short(mem, at(0x4c))?, short(mem, at(0x4e))?);
    let (one, half) = (float(mem, ONE)?, float(mem, HALF)?);
    let (mut width, mut height) = (right.wrapping_sub(left) as f32, bottom.wrapping_sub(top) as f32);
    let (mut x0, mut y0) = (left as f32, top as f32);
    let mut z = view_scale(mem, view)?;
    let mut z_offset = float(mem, Z_OFFSET)?;
    if short(mem, at(2))? == 2 {
        width = float(mem, KIND2_EXTENT)?;
        height = width;
        (x0, y0, z, z_offset) = (0.0, 0.0, one, 0.0);
    }
    let r = rows(mem, view)?;
    let m = |off: u32| word(mem, at(0x8c + off));
    let point = |off: u32| word(mem, at(0x18 + off));
    let mut out = [0u32; 48];
    for (o, v) in out.iter_mut().zip(r) {
        *o = v.to_bits();
    }
    let view_words = [
        m(0x38)?, m(0x3c)?, m(0x40)?, one.to_bits(),
        m(0x44)?, m(0x48)?, m(0x4c)?, half.to_bits(),
        m(0x50)?, m(0x54)?, m(0x58)?, word(mem, TRANSFORM_27)?,
        point(0)?, point(4)?, point(8)?, word(mem, TRANSFORM_31)?,
    ];
    out[16..32].copy_from_slice(&view_words);
    let sx = width * half * z;
    let sy = height * float(mem, MINUS_HALF)? * z;
    let screen = [
        sx, 0.0, 0.0, ((width + one) * half + x0) * z + z_offset,
        0.0, sy, 0.0, ((height + one) * half + y0) * z + z_offset,
        sx, sy, float(mem, ROW_SCALE)?, 0.0,
        (width * half + x0) * z + half, (height * half + y0) * z + half, 0.0, 0.0,
    ];
    for (o, v) in out[32..].iter_mut().zip(screen) {
        *o = v.to_bits();
    }
    Ok(out)
}

/// The screen target `0x00025960` picks: `0x14` while the first screen
/// record is live and not off, else `0x12` for the second, else -1.
pub fn screen_target(mem: &dyn GuestMemory) -> Result<i32, Cause> {
    for ((live, off), target) in [(SCREEN_A, 0x14), (SCREEN_B, 0x12)] {
        if word(mem, live)? != 0 && byte(mem, off)? == 0 {
            return Ok(target);
        }
    }
    Ok(-1)
}

/// The cache's surface for `target` (`0x0001dcf0`): the record's `+0x18`
/// when it has a texture (`+0x88`), is not off (`+0x95`) and has a size
/// (`+0x78` above 0), else null.
pub fn cached(mem: &dyn GuestMemory, target: u32) -> Result<u32, Cause> {
    let r = TARGET_CACHE.wrapping_add(target.wrapping_mul(TARGET_RECORD));
    let live = word(mem, r.wrapping_add(0x88))? != 0 && byte(mem, r.wrapping_add(0x95))? == 0 && mem.i32(r.wrapping_add(0x78)).map_err(unread)? > 0;
    Ok(if live { r.wrapping_add(0x18) } else { 0 })
}

/// `_ftol` (`0x00322b0c`) of `n * scale` as the x87 makes it: the product
/// is exact in 53 bits; truncated toward zero, out of range the indefinite.
fn scaled(n: i32, scale: f32) -> u32 {
    let p = (f64::from(n) * f64::from(scale)).trunc();
    if p.is_finite() && p >= f64::from(i32::MIN) && p <= f64::from(i32::MAX) { p as i32 as u32 } else { 0x8000_0000 }
}

/// The viewport `0x00014bc0` sets for `target` (0 or `0x12`, **Code**
/// `0x00014d47..0x00014ebe`): 128 square for view kind 2; the 640 x 480
/// screen for the screen target ([`screen_target`]) with the view's `+7`;
/// else the context's window times the scale, which is
/// [`view_scale`]'s off the screen target and 1.0 on it.
pub fn viewport(mem: &dyn GuestMemory, view: u32, target: u32) -> Result<[u32; 6], Cause> {
    let one = float(mem, ONE)?;
    let at = |off: u32| view.wrapping_add(off);
    if short(mem, at(2))? == 2 {
        return Ok([0, 0, 0x80, 0x80, 0, one.to_bits()]);
    }
    let on_screen = screen_target(mem)? == target as i32;
    let wide = byte(mem, at(7))? != 0;
    if on_screen && wide {
        return Ok([0, 0, 0x280, 0x1e0, 0, one.to_bits()]);
    }
    let scale = if on_screen { one } else { view_scale(mem, view)? };
    let (top, left) = (short(mem, at(0x48))?, short(mem, at(0x4a))?);
    let (bottom, right) = (short(mem, at(0x4c))?, short(mem, at(0x4e))?);
    Ok([
        scaled(left, scale),
        scaled(top, scale),
        scaled(right.wrapping_sub(left), scale),
        scaled(bottom.wrapping_sub(top), scale),
        0,
        one.to_bits(),
    ])
}

/// `0x00131ed0`: the red, green and blue floats at `at` times
/// `[0x0045dc38]`, each rounded to nearest by `fistp` and masked to a byte,
/// as `0x00RRGGBB`. **S**: the FPU's precision is wide enough that the
/// product of two floats is exact (it is in 53 or 64 bits); an integer
/// `fistp` cannot hold gives its indefinite, whose low byte is 0.
pub fn pack(mem: &dyn GuestMemory, at: u32) -> Result<u32, Cause> {
    let k = f64::from(float(mem, COLOUR_SCALE)?);
    let channel = |off: u32| -> Result<u32, Cause> {
        let p = f64::from(float(mem, at.wrapping_add(off))?) * k;
        let r = p.round_ties_even();
        Ok(if r.is_finite() && r >= f64::from(i32::MIN) && r <= f64::from(i32::MAX) { (r as i32 as u32) & 0xff } else { 0 })
    };
    Ok(channel(0)? << 16 | channel(4)? << 8 | channel(8)?)
}

/// While set, the setup's clear (`0x00013345`) clears to black: colour
/// only, with no [`pack`].
pub const CLEAR_BLACK: u32 = 0x0046_70cd;

/// The colour the setup `0x000132d0` clears a view to
/// (`0x0001333a..0x00013385`), from the colour at `at`: black while
/// [`CLEAR_BLACK`] is set, else [`pack`] of it. RGBA, 0 to 1, with the
/// packed word's alpha byte (0), as `D3DDevice_Clear` takes it.
pub fn clear_rgba(mem: &dyn GuestMemory, at: u32) -> Result<[f32; 4], Cause> {
    let packed = if byte(mem, CLEAR_BLACK)? == 0 {
        pack(mem, at)?
    } else {
        0
    };
    Ok([16u32, 8, 0, 24].map(|shift| ((packed >> shift) & 0xff) as f32 / 255.0))
}

/// The game view's clear: the setup clears when the context's word `+8`
/// is set (`0x0001333a`), to the context's colour `+0xc`
/// ([`clear_rgba`]). The view's environment step
/// (`one_frame::game::environment`, `0x0002b865..0x0002b8a4`) writes that
/// colour: the fog's (`0x0012e5e0`), or the selected sky's clear colour
/// (`sky +0xa0`) when its flag bit 5 is set (`0x0014b360`). `None` when
/// the word is clear: the view draws over what is there.
pub fn game_clear(mem: &dyn GuestMemory) -> Result<Option<[f32; 4]>, Cause> {
    if short(mem, CONTEXT + 8)? == 0 {
        return Ok(None);
    }
    clear_rgba(mem, CONTEXT + 0xc).map(Some)
}

#[cfg(test)]
mod tests;
