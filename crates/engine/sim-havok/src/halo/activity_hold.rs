//! The physics activity pool's holds: `0x002294a0` and what it calls,
//! `0x002277b0`, `0x00227990`, `0x00229430`, `0x002274f0`, `0x00227640`,
//! `0x002276d0`, `0x001d5460`. See [`super`].
//!
//! The pool's entries are `0xa0` bytes (`[0x0051ebfc]`). An entry holds a
//! pair of components (`[0x0051e9b8]`, `+0x24` and `+0x28`) and up to four
//! effect handles (`+0x30`, `+0x34`, `+0x38`, `+0x3c`); its byte `+0x0c`
//! is the hold kind and `+0x1d` the kind the effects were last made for.
//!
//! Float code is exact: scalar SSE under the MXCSR, `fld; fistp` under the
//! x87 control word. A float state that is not fully masked, or a
//! non-finite float the x87 code would load, is [`Fallback::Float`].
use super::*;
use crate::fp::{Arith, Exact};
use crate::solver::{finite, load};
use x87::Mode;

/// The effect list table (`[0x0051ec00]`): `0x40`-byte rows, the count a
/// half-word at `+2`, then sixteen handles from `+4`.
pub const LISTS: u32 = 0x0051_ec00;
/// The effect datum table (`[0x004ed28c]`, `0x18`-byte elements; the flags
/// byte is at `+4`).
pub const EFFECTS: u32 = 0x004e_d28c;

const ARMED: u32 = 0x0045_dc5c;
const BAND: u32 = 0x0045_dff0;
const COLOUR_LOW: u32 = 0x0045_dbcc;
const COLOUR_HIGH: u32 = 0x0045_dbc0;
const COLOUR_SCALE_B: u32 = 0x0045_de28;
const COLOUR_SCALE_RG: u32 = 0x0045_de2c;
const NEAR: u32 = 0x0045_dc20;
const FAR: u32 = 0x0044_541c;
const FACING: u32 = 0x0055_c2d0;
const ORIGIN: u32 = 0x0046_87a4;

fn sext8(v: u8) -> u32 {
    v as i8 as i32 as u32
}

fn sext16(v: u16) -> u32 {
    v as i16 as i32 as u32
}

/// `comiss a, b`: the EFLAGS bits it sets (`ja` is `flags & 0x41 == 0`,
/// `jbe` is `!= 0`, `jb` is `& 1 != 0`). An exception the MXCSR does not
/// mask sets `trapped`.
pub(crate) fn comiss(e: &mut Exact, a: u32, b: u32) -> u32 {
    match simd::comiss(&mut e.mxcsr, a, b) {
        Ok(f) => f,
        Err(simd::Xm) => {
            e.trapped = true;
            0x45
        }
    }
}

pub(crate) fn above(f: u32) -> bool {
    f & 0x41 == 0
}

/// The guest's clamp (`comiss`, `movaps`, `ja` pairs): `lo` when `lo > x`,
/// else `hi` when `x > hi`, else `x`.
pub(crate) fn clamp(e: &mut Exact, x: u32, lo: u32, hi: u32) -> u32 {
    if above(comiss(e, lo, x)) {
        lo
    } else if above(comiss(e, x, hi)) {
        hi
    } else {
        x
    }
}

fn checked(e: &Exact) -> Result<(), Fallback> {
    if e.trapped { Err(Fallback::Float) } else { Ok(()) }
}

fn masked(fpu: Fpu) -> Result<Exact, Fallback> {
    if fpu.masked() { Ok(Exact::new(fpu.mxcsr)) } else { Err(Fallback::Float) }
}

/// `fld dword; fistp dword` under the control word.
fn fistp(fpu: Fpu, v: u32) -> Result<u32, Fallback> {
    if !finite(v) {
        return Err(Fallback::Float);
    }
    Ok(load(v).to_i32(Mode::from_cw(fpu.control), false).0 as u32)
}

/// `0x000dc3a0`: `ecx` the component, `eax` a slot index of its `+0x7c`
/// table (twelve-byte rows, a pointer at `+8`), `ebx` the out pointer, one
/// stack argument the other out pointer, `ret 4`. Returns what it stores
/// to the stack argument and what it stores to `[ebx]`.
fn slot_values(j: &Journal, comp: u32, index: u32) -> Result<(u32, u32), Fallback> {
    let row = word(j, comp.wrapping_add(0x7c))?.wrapping_add(index.wrapping_mul(12));
    let p = word(j, row.wrapping_add(8))?;
    let q = word(j, p.wrapping_add(0x0c))?;
    let q_count = word(j, q.wrapping_add(0x34))? as i32;
    let r = word(j, p.wrapping_add(0x10))?;
    // The keyed pairs of a table: `[+0x30]` pointer, `[+0x34]` count.
    let find = |j: &Journal, table: u32, count: i32, key: u32| -> Result<Option<u32>, Fallback> {
        if count <= 0 {
            return Ok(None);
        }
        let base = word(j, table.wrapping_add(0x30))?;
        for i in 0..count as u32 {
            let at = base.wrapping_add(8 * i);
            if word(j, at)? == key {
                return Ok(Some(word(j, at.wrapping_add(4))?));
            }
        }
        Ok(None)
    };
    let first = find(j, q, q_count, 0x2002)?.unwrap_or(0);
    let r_count = word(j, r.wrapping_add(0x34))? as i32;
    if find(j, r, r_count, 0x2001)? == Some(u32::MAX) {
        return Ok((first, u32::MAX));
    }
    Ok((first, find(j, r, r_count, 0x2002)?.unwrap_or(0)))
}

/// `0x00227990`, stdcall, four stack arguments (`entry`, `handle`, and the
/// two out pointers), `ret 0x10`: the pair of slot numbers a hold covers.
/// Returns the value stored through the third argument and the value
/// stored through the fourth, in that order; in `0x002277b0` these are
/// stack locals handed to `0x002294a0` as its second and third arguments.
///
/// The entry's component (`+0x24`) is searched for a link whose half-words
/// match the entry's `+0x9c` and `+0x9e` (the last match wins), and the
/// slot numbers read from the link's tables by [`slot_values`]. An entry
/// whose `+0x9c` is `0xffff` and whose byte `+0x0d` is not `0xff` answers
/// the component's signed byte `+0x18` (when it is below the count at
/// `+0x74`) and -1; one whose `+0x0d` is `0xff` takes the least signed
/// bytes `+0x45` (and, for links whose `+0x14` is not -1, `+0x46`) of the
/// component's `0x48`-byte rows (`+0x88`, count `+0x8c`) whose `+8` is
/// `handle`, -1 where none is.
pub fn pair_slots(j: &Journal, entry: u32, handle: u32) -> Result<(u32, u32), Fallback> {
    let comp = datum(j, COMPONENTS, word(j, entry.wrapping_add(0x24))?, 0xa0)?;
    let key = half(j, entry.wrapping_add(0x9c))?;
    if key != 0xffff {
        let mut found = u32::MAX;
        let count = word(j, comp.wrapping_add(0x80))? as i32;
        if count > 0 {
            let mut row = word(j, comp.wrapping_add(0x7c))?;
            let mut i = 0i32;
            loop {
                let first = half(j, row)?;
                let second = half(j, row.wrapping_add(2))?;
                if first == key && second == half(j, entry.wrapping_add(0x9e))? {
                    found = i as u32;
                }
                i += 1;
                row = row.wrapping_add(12);
                if i >= count {
                    break;
                }
            }
        }
        return slot_values(j, comp, found);
    }
    if byte(j, entry.wrapping_add(0x0d))? != 0xff {
        let slot = byte(j, comp.wrapping_add(0x18))? as i8;
        if slot >= 0 && i32::from(slot) < word(j, comp.wrapping_add(0x74))? as i32 {
            return Ok((i32::from(slot) as u32, u32::MAX));
        }
        return Ok((u32::MAX, u32::MAX));
    }
    let (mut b, mut a) = (u32::MAX, u32::MAX);
    let mut i = 0i32;
    while i < word(j, comp.wrapping_add(0x8c))? as i32 {
        let at = word(j, comp.wrapping_add(0x88))?.wrapping_add((i as u32).wrapping_mul(0x48));
        if word(j, at.wrapping_add(8))? == handle {
            let v = sext8(byte(j, at.wrapping_add(0x45))?);
            if b == u32::MAX || (v as i32) < b as i32 {
                b = v;
            }
            if word(j, at.wrapping_add(0x14))? != u32::MAX {
                let v = sext8(byte(j, at.wrapping_add(0x46))?);
                if a == u32::MAX || (v as i32) < a as i32 {
                    a = v;
                }
            }
        }
        i += 1;
    }
    Ok((b, a))
}

/// `0x00229430`, thiscall on the entry in `ecx`, `xmm0` the level, plain
/// `ret`: the entry's level (`+0x18`) and its "raised" byte (`+0x11`).
///
/// With the byte already set the level is only taken when it is above the
/// one held. Otherwise, when the entry has a time stamp (`+0x94`) that is
/// still inside the window (the clock's tick rate half-word times the
/// scale `[0x0045dc5c]`, rounded by the x87), the level must also beat the
/// held peak (`+0x98` times `[0x0045dff0]`). Taking the level sets the byte
/// and stores it. Nothing is returned; `ecx` is kept.
pub fn raise_level(j: &mut Journal, fpu: Fpu, entry: u32, level: u32) -> Result<(), Fallback> {
    let mut e = masked(fpu)?;
    if byte(j, entry.wrapping_add(0x11))? != 0 && !above(comiss(&mut e, level, word(j, entry.wrapping_add(0x18))?)) {
        return checked(&e);
    }
    let stamp = word(j, entry.wrapping_add(0x94))?;
    let mut take = stamp == u32::MAX;
    if !take {
        let clock = word(j, CLOCK)?;
        let now = word(j, clock.wrapping_add(8))?;
        let rate = sext16(half(j, clock.wrapping_add(2))?) as i32;
        let scaled = e.mul((rate as f32).to_bits(), word(j, ARMED)?);
        let window = fistp(fpu, scaled)? as i32;
        take = now.wrapping_sub(stamp) as i32 > window;
        if !take {
            let peak = e.mul(word(j, entry.wrapping_add(0x98))?, word(j, BAND)?);
            take = above(comiss(&mut e, level, peak));
        }
    }
    checked(&e)?;
    if take {
        put_byte(j, entry.wrapping_add(0x11), 1)?;
        put_word(j, entry.wrapping_add(0x18), level)?;
    }
    Ok(())
}

/// `0x00188dd0`, `eax` a vector of three floats (the `x` at `+0`, `y` at
/// `+4`, `z` at `+8`), plain `ret`: returns in `eax` the colour packed as
/// `z << 22 | y << 11 | x`, each component clamped between
/// `[0x0045dbcc]` and `[0x0045dbc0]`, minus the low bound, scaled
/// (`[0x0045de28]` for `z`, `[0x0045de2c]` for `y` and `x`) and rounded by
/// the x87. `ecx` and `edx` are not read; `xmm0` to `xmm4` are clobbered.
pub fn pack_colour(j: &Journal, fpu: Fpu, at: u32) -> Result<u32, Fallback> {
    let mut e = masked(fpu)?;
    let low = word(j, COLOUR_LOW)?;
    let high = word(j, COLOUR_HIGH)?;
    let z = clamp(&mut e, word(j, at.wrapping_add(8))?, low, high);
    let y = clamp(&mut e, word(j, at.wrapping_add(4))?, low, high);
    let x = clamp(&mut e, word(j, at)?, low, high);
    let z = e.sub(z, low);
    let z = e.mul(z, word(j, COLOUR_SCALE_B)?);
    let z = fistp(fpu, z)?;
    let scale = word(j, COLOUR_SCALE_RG)?;
    let y = e.sub(y, low);
    let y = e.mul(y, scale);
    let y = fistp(fpu, y)?;
    let x = e.sub(x, low);
    let x = e.mul(x, scale);
    let x = fistp(fpu, x)?;
    checked(&e)?;
    Ok((z << 11 | y) << 11 | x)
}

/// `0x0022a0e0`, `eax` the entry, plain `ret`: `eax` is 1 when any of the
/// four effect handles (`+0x30`, `+0x34`, `+0x38`, `+0x3c`) is not -1, else
/// 0. `ecx` is clobbered (-1), `edx` is the first handle.
pub fn has_effects(j: &Journal, entry: u32) -> Result<bool, Fallback> {
    for at in [0x30, 0x34, 0x38, 0x3c] {
        if word(j, entry.wrapping_add(at))? != u32::MAX {
            return Ok(true);
        }
    }
    Ok(false)
}

/// `0x0018a720`, `eax` an effect handle, one stack argument (a byte), `ret
/// 4`: bit 4 of the effect element's flags byte (`+4` of the `0x18`-byte
/// element in [`EFFECTS`]) is set for a non-zero byte and cleared for zero.
/// `ecx` and `edx` are clobbered.
pub fn set_effect_flag(j: &mut Journal, handle: u32, on: u8) -> Result<(), Fallback> {
    let at = datum(j, EFFECTS, handle, 0x18)?.wrapping_add(4);
    let flags = byte(j, at)?;
    put_byte(j, at, if on != 0 { flags | 0x10 } else { flags & 0xef })
}

/// `0x001d09d0`, `edx` a component, `eax` a body index, `ecx` the out
/// pointer, plain `ret`: the three floats stored at the out pointer. The
/// component's `+0x70` table has `0x60`-byte rows whose `+0x40` pointer
/// leads to a body; a body with byte `+0x40` set answers the origin vector
/// at `[0x004687a4]`, any other the three words at the shape's `+0x40`
/// (its pointer at `+0x3c`).
pub fn body_point(j: &Journal, comp: u32, index: u32) -> Result<[u32; 3], Fallback> {
    let table = word(j, comp.wrapping_add(0x70))?;
    let body = word(j, table.wrapping_add(index.wrapping_mul(0x60)).wrapping_add(0x40))?;
    if byte(j, body.wrapping_add(0x40))? != 0 {
        let origin = word(j, ORIGIN)?;
        return Ok([word(j, origin)?, word(j, origin.wrapping_add(4))?, word(j, origin.wrapping_add(8))?]);
    }
    let shape = word(j, body.wrapping_add(0x3c))?;
    let (z, y) = (word(j, shape.wrapping_add(0x48))?, word(j, shape.wrapping_add(0x44))?);
    Ok([word(j, shape.wrapping_add(0x40))?, y, z])
}

/// The object type's byte, tested the way `0x002276d0` does: `shl` by `cl`
/// masks the count to five bits, so only type 0 (mod 32) keeps bit 0.
fn type_zero(j: &Journal, handle: u32) -> Result<bool, Fallback> {
    let comp = datum(j, COMPONENTS, handle, 0xa0)?;
    let object = datum(j, OBJECT_HEADERS, word(j, comp.wrapping_add(8))?, 12)?;
    Ok(byte(j, object.wrapping_add(3))? & 31 == 0)
}

/// Bit 11 of a component's flags word (`+4`).
fn flagged(j: &Journal, handle: u32) -> Result<bool, Fallback> {
    let comp = datum(j, COMPONENTS, handle, 0xa0)?;
    Ok(word(j, comp.wrapping_add(4))? >> 11 & 1 != 0)
}

/// `0x002276d0`, `eax` the first component handle, one stack argument the
/// second, `ret 4`: `eax` is 1 or 0. A component counts as flagged when its
/// handle is -1, or its object is not of type 0, or its flags word has bit
/// 11 set; the result is 1 when both count. `ebx`, `ebp`, `esi` and `edi`
/// are kept; `ecx`, `edx` are clobbered.
pub fn both_flagged(j: &Journal, a: u32, b: u32) -> Result<bool, Fallback> {
    let a_checked = a != u32::MAX && type_zero(j, a)?;
    let b_checked = b != u32::MAX && type_zero(j, b)?;
    let a_ok = !a_checked || flagged(j, a)?;
    let b_ok = !b_checked || flagged(j, b)?;
    Ok(a_ok && b_ok)
}

/// `0x00227600`, four stack arguments, `ret 0x10`: true when the 16-bit
/// pairs `(a2, a3)` and `(a4, a5)` are the same pair in either order.
fn same_pair(a2: u32, a3: u32, a4: u32, a5: u32) -> bool {
    let (cx, dx, ax, si) = (a2 as u16, a3 as u16, a4 as u16, a5 as u16);
    if cx == ax && dx == si {
        return true;
    }
    dx == ax && cx == si
}

/// The registers and stack arguments of `0x00227640`, from `0x002274f0`
/// (`esi` the request, `ebx` the entry).
#[derive(Clone, Copy, Debug)]
pub struct Match {
    /// `ecx`: the request's `+0x10`.
    pub ecx: u32,
    /// `edx`: the entry's `+0x24`.
    pub edx: u32,
    /// `edi`: the entry's `+0x28`.
    pub edi: u32,
    /// The eleven stack arguments, first pushed last: the request's `+4`;
    /// the entry's `+0x2c` and `+0x2e` (16 bits each); the request's `+0x0c`
    /// and `+0x18` (16 bits each); the entry's `+0x0d` (signed byte) and
    /// request's `+0x34` (full word); the entry's `+0x0e` and request's
    /// `+0x38` (bytes); the entry's `+0x9c` and the request's `+0x3a`
    /// (signed 16 bits).
    pub args: [u32; 11],
}

/// `0x00227640`, `ret 0x2c`: `al` is 1 when the request names this hold.
/// When both flag bytes are set, only the unordered pair matters. When
/// both are clear, the components, key and sign-extended entry byte must
/// also match, the latter against the entire request word at `+0x34`.
pub fn matches(m: &Match) -> bool {
    let a = &m.args;
    let (al, bl) = (a[8] as u8, a[7] as u8);
    if bl != 0 {
        return al != 0 && same_pair(a[1], a[2], a[3], a[4]);
    }
    if al != 0 {
        return false;
    }
    let esi = a[0];
    if !(m.edx == esi && m.edi == m.ecx) && !(m.edx == m.ecx && m.edi == esi) {
        return false;
    }
    same_pair(a[1], a[2], a[3], a[4]) && a[9] == a[10] && a[5] == a[6]
}

/// `0x002274f0`, `esi` the request, `ebx` the entry, one stack argument (a
/// byte), `ret 4`: `al` is 1 when the request (a `0x3c`-byte block: handle
/// `+4`, component `+0x10`, position `+0x1c`, normal `+0x28`, ...) names
/// the entry. After [`matches`], a non-zero `flag` also asks the entry's
/// position (`+0x68`) to be within `[0x0045dc20]` of the request's (the
/// squared distance) or, between that and `[0x0044541c]`, the request's
/// normal (`+0x28`) to face the entry's (`+0x5c`) beyond `[0x0055c2d0]`.
/// Then [`both_flagged`] on the request's handle and component decides.
/// `ebx`, `esi`, `ebp` and `edi` are kept; `ecx`, `edx` and `xmm0` to `xmm3`
/// are clobbered.
pub fn hold_matches(j: &Journal, fpu: Fpu, req: u32, entry: u32, flag: u8) -> Result<bool, Fallback> {
    let at = |base: u32, off: u32| base.wrapping_add(off);
    let m = Match {
        ecx: word(j, at(req, 0x10))?,
        edx: word(j, at(entry, 0x24))?,
        edi: word(j, at(entry, 0x28))?,
        args: [
            word(j, at(req, 4))?,
            u32::from(half(j, at(entry, 0x2c))?),
            u32::from(half(j, at(entry, 0x2e))?),
            u32::from(half(j, at(req, 0x0c))?),
            u32::from(half(j, at(req, 0x18))?),
            sext8(byte(j, at(entry, 0x0d))?),
            word(j, at(req, 0x34))?,
            u32::from(byte(j, at(entry, 0x0e))?),
            u32::from(byte(j, at(req, 0x38))?),
            sext16(half(j, at(entry, 0x9c))?),
            sext16(half(j, at(req, 0x3a))?),
        ],
    };
    if !matches(&m) {
        return Ok(false);
    }
    if flag != 0 {
        let mut e = masked(fpu)?;
        let dy = e.sub(word(j, at(req, 0x20))?, word(j, at(entry, 0x6c))?);
        let dx = e.sub(word(j, at(req, 0x1c))?, word(j, at(entry, 0x68))?);
        let dz = e.sub(word(j, at(req, 0x24))?, word(j, at(entry, 0x70))?);
        let yy = e.mul(dy, dy);
        let xx = e.mul(dx, dx);
        let zz = e.mul(dz, dz);
        let sum = e.add(xx, yy);
        let dist = e.add(sum, zz);
        let near = above(comiss(&mut e, word(j, NEAR)?, dist));
        if !near {
            if !above(comiss(&mut e, word(j, FAR)?, dist)) {
                checked(&e)?;
                return Ok(false);
            }
            let a = e.mul(word(j, at(entry, 0x64))?, word(j, at(req, 0x30))?);
            let b = e.mul(word(j, at(entry, 0x60))?, word(j, at(req, 0x2c))?);
            let ab = e.add(a, b);
            let c = e.mul(word(j, at(req, 0x28))?, word(j, at(entry, 0x5c))?);
            let facing = e.add(ab, c);
            if !above(comiss(&mut e, facing, word(j, FACING)?)) {
                checked(&e)?;
                return Ok(false);
            }
        }
        checked(&e)?;
    }
    both_flagged(j, word(j, at(req, 4))?, m.ecx)
}

/// `0x001d5460`, `eax` an object (its `+0x20` the effect list handle in
/// [`LISTS`]), `ecx` the request block [`hold_matches`] takes (in `esi`),
/// one stack argument (the byte `flag`), `ret 4`: `eax` is the first
/// activity handle in the list whose entry [`hold_matches`], or -1 when
/// none does (or the object has no list). `ebx`, `ebp`, `esi`, `edi` and
/// `ecx` are kept; `edx` is clobbered.
pub fn first_hold(j: &Journal, fpu: Fpu, object: u32, req: u32, flag: u8) -> Result<u32, Fallback> {
    let list = word(j, object.wrapping_add(0x20))?;
    let mut i = 0u32;
    loop {
        let count = if list == u32::MAX {
            0
        } else {
            let data = word(j, word(j, LISTS)?.wrapping_add(0x44))?;
            sext16(half(j, data.wrapping_add((list & 0xffff) << 6).wrapping_add(2))?) as i32
        };
        if i as i32 >= count {
            return Ok(u32::MAX);
        }
        let data = word(j, word(j, LISTS)?.wrapping_add(0x44))?;
        let handle = word(j, data.wrapping_add(((list & 0xffff) << 4).wrapping_add(i).wrapping_mul(4)).wrapping_add(4))?;
        let entry = datum(j, ACTIVITY, handle, 0xa0)?;
        if hold_matches(j, fpu, req, entry, flag)? {
            return Ok(handle);
        }
        i += 1;
    }
}

/// The address of the first byte of the model's frame when no guest call
/// is made from it ([`Frame::new`]): the guest's `esp` after
/// `0x002294a0`'s prologue (`push ebp; mov ebp, esp; and esp, -8; sub
/// esp, 0xd0; push esi; push edi`), the base every `[esp+N]` of its body
/// is counted from. The frame is 0x100 bytes from its base; an address
/// outside it is the guest's.
pub const FRAME: u32 = 0x7ff0_0000;
const FRAME_WORDS: usize = 0x40;
/// The frame's locals, `[esp+0x08]` up to the aligned `ebp`: what a guest
/// call out of it may read through its pointers ([`Frame::flush`]).
const LOCALS: std::ops::Range<u32> = 0x08..0xd8;

/// `0x002294a0`'s stack frame, kept as words at its base `+N` so the
/// callees that take pointers into it see what the guest's callees see.
/// Words nothing has written are zero (the guest's are whatever the stack
/// held). The base is [`FRAME`] for a model with no guest calls, or
/// retail's own address ([`Frame::at`]) when the calls out run in the
/// guest.
#[derive(Clone, Debug)]
pub struct Frame {
    base: u32,
    words: [u32; FRAME_WORDS],
}

impl Default for Frame {
    fn default() -> Self {
        Self::new()
    }
}

impl Frame {
    pub fn new() -> Self {
        Self::at(FRAME)
    }

    /// The frame at `base`: retail's `esp` after the prologue.
    pub fn at(base: u32) -> Self {
        Self { base, words: [0; FRAME_WORDS] }
    }

    /// The frame of `0x002294a0` entered at `esp` (its return address
    /// there): `esp - 4` rounded down to eight, less `0xd8`.
    pub fn entered_at(esp: u32) -> Self {
        Self::at((esp.wrapping_sub(4) & !7).wrapping_sub(0xd8))
    }

    pub fn base(&self) -> u32 {
        self.base
    }

    /// The guest address of the frame's `+off`.
    pub fn addr(&self, off: u32) -> u32 {
        self.base.wrapping_add(off)
    }

    pub fn contains(&self, at: u32) -> bool {
        at.wrapping_sub(self.base) < 4 * FRAME_WORDS as u32
    }

    /// An aligned word of the frame.
    pub fn get(&self, at: u32) -> Result<u32, Fallback> {
        if at & 3 != 0 || !self.contains(at) {
            return Err(Fallback::Memory);
        }
        Ok(self.words[(at.wrapping_sub(self.base) / 4) as usize])
    }

    pub fn put(&mut self, at: u32, v: u32) -> Result<(), Fallback> {
        if at & 3 != 0 || !self.contains(at) {
            return Err(Fallback::Memory);
        }
        self.words[(at.wrapping_sub(self.base) / 4) as usize] = v;
        Ok(())
    }

    /// A word at a guest address: the frame's if it is in the frame, the
    /// journal's otherwise.
    pub fn read(&self, j: &Journal, at: u32) -> Result<u32, Fallback> {
        if self.contains(at) { self.get(at) } else { word(j, at) }
    }

    /// The store matching [`Frame::read`].
    pub fn write(&mut self, j: &mut Journal, at: u32, v: u32) -> Result<(), Fallback> {
        if self.contains(at) { self.put(at, v) } else { put_word(j, at, v) }
    }

    /// The locals stored at their guest addresses, as the guest's frame
    /// holds them when it makes a call out.
    pub fn flush(&self, j: &mut Journal) -> Result<(), Fallback> {
        for off in LOCALS.step_by(4) {
            put_word(j, self.addr(off), self.w(off))?;
        }
        Ok(())
    }

    /// The locals read back from the guest's memory after a call out,
    /// which may have written through the pointers it was given.
    pub fn reload(&mut self, j: &Journal) -> Result<(), Fallback> {
        for off in LOCALS.step_by(4) {
            let v = word(j, self.addr(off))?;
            self.set(off, v);
        }
        Ok(())
    }

    fn w(&self, off: u32) -> u32 {
        self.words[(off / 4) as usize]
    }

    fn set(&mut self, off: u32, v: u32) {
        self.words[(off / 4) as usize] = v;
    }

    /// A 16-bit store, the word's other half kept.
    fn set_half(&mut self, off: u32, v: u16) {
        let shift = 8 * (off & 2);
        let old = self.w(off & !3);
        self.set(off & !3, (old & !(0xffff << shift)) | u32::from(v) << shift);
    }
}

/// `FRAME + off`, a pointer to a slot of a model frame.
#[cfg(test)]
const fn p(off: u32) -> u32 {
    FRAME + off
}

/// The callees of `0x002294a0` and `0x0022a060` that are not in this
/// module: the effect, contact and geometry code. Each takes the guest's
/// registers and stack arguments by name; a pointer argument into the
/// frame is an address in the [`Frame`] (read and write it with
/// [`Frame::read`] and [`Frame::write`]), any other is the guest's. A
/// callee that is not ported answers [`Fallback::Virtual`] with its
/// address. Before each call the `_at` entries of this module and its
/// callers name where retail makes it ([`Calls::site`]).
pub trait Calls {
    /// The next call out is entered at `esp` (retail's, its return
    /// address `ret` stored there and its stack arguments above it). An
    /// implementation that runs the call in the guest needs it; the
    /// default ignores it.
    fn site(&mut self, _esp: u32, _ret: u32) {}

    /// `0x00177260`: `edi` the effect handle, one stack argument (always
    /// 1), `ret 4`.
    fn destroy_effect(&mut self, _: &mut Journal, _: Fpu, _handle: u32, _arg: u32) -> Result<(), Fallback> {
        Err(Fallback::Virtual(0x0017_7260))
    }

    /// `0x0018a6c0`: `eax` and `esi` the effect handle (never -1), one
    /// stack argument (the owner's handle), `ret 4`; `eax` is returned.
    fn adopt_effect(&mut self, _: &mut Journal, _: Fpu, _handle: u32, _owner: u32) -> Result<u32, Fallback> {
        Err(Fallback::Virtual(0x0018_a6c0))
    }

    /// `0x00175fa0`: one stack argument (a pointer to the `0x60`-byte
    /// request in the frame), `ret 4`; `eax` is returned. The request's
    /// `+4` is the effect type, `+0x1c` points to a seven-word block, `+0x40`
    /// and `+0x44` hold the age; see [`FRAME`] for the layout in
    /// `0x002294a0`.
    fn spawn_effect(&mut self, _: &mut Journal, _: &mut Frame, _: Fpu, _request: u32) -> Result<u32, Fallback> {
        Err(Fallback::Virtual(0x0017_5fa0))
    }

    /// `0x00189650`: `eax` a pointer to a nine-word block in the frame,
    /// one stack argument (a pointer to a four-word record in the frame:
    /// -1, the effect, the age, 0), `ret 4`.
    fn attach_effect(&mut self, _: &mut Journal, _: &mut Frame, _: Fpu, _block: u32, _record: u32) -> Result<(), Fallback> {
        Err(Fallback::Virtual(0x0018_9650))
    }

    /// `0x0017b030`: `ecx` the effect, `eax` a pointer to a three-float
    /// vector in the frame, `xmm0` the level, three stack arguments (a
    /// value, two frame pointers), `ret 0xc`; `al` is returned (non-zero
    /// when the effect is still alive). It keeps `xmm1` and `xmm2`.
    fn update_effect(&mut self, _: &mut Journal, _: &mut Frame, _: Fpu, _effect: u32, _vector: u32, _level: u32, _args: [u32; 3]) -> Result<bool, Fallback> {
        Err(Fallback::Virtual(0x0017_b030))
    }

    /// `0x002284c0`: `ecx` the entry, ten stack arguments (the entry's
    /// position pointer, two 16-bit values, a kind, and six out pointers
    /// into the frame, the last two possibly 0), `ret 0x28`.
    fn contact_effects(&mut self, _: &mut Journal, _: &mut Frame, _: Fpu, _entry: u32, _args: [u32; 10]) -> Result<(), Fallback> {
        Err(Fallback::Virtual(0x0022_84c0))
    }

    /// `0x00227af0`: `eax` and `edi` two out vectors in the frame, eight
    /// stack arguments (the entry, two handles, four out pointers into the
    /// frame, and 0), `ret 0x20`.
    fn contact_geometry(&mut self, _: &mut Journal, _: &mut Frame, _: Fpu, _out_a: u32, _out_b: u32, _args: [u32; 8]) -> Result<(), Fallback> {
        Err(Fallback::Virtual(0x0022_7af0))
    }

    /// `target`, a function no port transcribes, called on `this` (`ecx`)
    /// with one stack argument, `ret 4`; its eax. The contact manager's
    /// removal makes these ([`super::removal::remove_with`]): a listener
    /// its walks call other than Halo's removal listener (`vt[+4]`, or a
    /// constraint listener's `vt[+0xc]`, the event or the constraint as
    /// the argument) and a constraint's destructor on its last reference
    /// (`vt[0]`, `1`).
    fn object_call(&mut self, _: &mut Journal, target: u32, _this: u32, _arg: u32) -> Result<u32, Fallback> {
        Err(Fallback::Virtual(target))
    }
}

/// [`Calls`] with nothing ported: every call out is declined.
pub struct NoCalls;

impl Calls for NoCalls {}

/// `0x0022a060`, `al` the first flag, `esi` the entry, one stack argument
/// (a byte), `ret 4`. With `al` set, the entry's first two effect handles
/// (`+0x30`, `+0x34`) are marked dead (bit 1 of their flags byte, `+4` of
/// the element in [`EFFECTS`]) and cleared to -1. With the stack byte set,
/// its other two (`+0x38`, `+0x3c`) are destroyed by `0x00177260` and
/// cleared. `ebx` is clobbered (-1); `esi` is kept.
pub fn release_effects(j: &mut Journal, fpu: Fpu, calls: &mut dyn Calls, entry: u32, clear: bool, destroy: u8) -> Result<(), Fallback> {
    release_effects_in(j, fpu, calls, entry, clear, destroy, None)
}

/// [`release_effects`] entered at `esp` (its return address there): two
/// pushes and the argument, so each `0x00177260` is entered at `esp -
/// 0x10`, returning to `0x0022a0c1` and `0x0022a0d2`.
pub fn release_effects_at(j: &mut Journal, fpu: Fpu, calls: &mut dyn Calls, entry: u32, clear: bool, destroy: u8, esp: u32) -> Result<(), Fallback> {
    release_effects_in(j, fpu, calls, entry, clear, destroy, Some(esp))
}

fn release_effects_in(j: &mut Journal, fpu: Fpu, calls: &mut dyn Calls, entry: u32, clear: bool, destroy: u8, esp: Option<u32>) -> Result<(), Fallback> {
    if clear {
        for off in [0x30, 0x34] {
            let h = word(j, entry.wrapping_add(off))?;
            word(j, EFFECTS)?;
            if h != u32::MAX {
                let at = datum(j, EFFECTS, h, 0x18)?.wrapping_add(4);
                let flags = byte(j, at)?;
                put_byte(j, at, flags | 2)?;
                put_word(j, entry.wrapping_add(off), u32::MAX)?;
            }
        }
    }
    if destroy != 0 {
        for (off, ret) in [(0x38, 0x0022_a0c1), (0x3c, 0x0022_a0d2)] {
            let h = word(j, entry.wrapping_add(off))?;
            if h != u32::MAX {
                if let Some(esp) = esp {
                    calls.site(esp.wrapping_sub(0x10), ret);
                }
                calls.destroy_effect(j, fpu, h, 1)?;
                put_word(j, entry.wrapping_add(off), u32::MAX)?;
            }
        }
    }
    Ok(())
}

/// The effect request `0x002294a0` builds at its frame's `+0x30` for
/// `0x00175fa0`: `0x60` zero bytes, then the type at `+4`, -1 at `+8`,
/// `+0xc` and `+0x10`, `0xffff` in the half-words at `+0x14` and `+0x18`,
/// a pointer to the frame's `+0xbc` block at `+0x1c`, 1 at `+0x20`, the
/// age at `+0x40` and `+0x44`, and `0xff808080` at `+0x54` and `+0x58`.
fn build_request(f: &mut Frame, effect: u32, age: u32) {
    for i in 0..0x18 {
        f.set(0x30 + 4 * i, 0);
    }
    f.set(0x34, effect);
    f.set(0x38, u32::MAX);
    f.set(0x3c, u32::MAX);
    f.set(0x40, u32::MAX);
    f.set_half(0x44, 0xffff);
    f.set_half(0x48, 0xffff);
    f.set(0x4c, f.addr(0xbc));
    f.set(0x50, 1);
    f.set(0x70, age);
    f.set(0x74, age);
    f.set(0x84, 0xff80_8080);
    f.set(0x88, 0xff80_8080);
}

/// The signed byte is within the two the clamp keeps (2 and 3).
fn is_hold_kind(b: u8) -> bool {
    (2..=3).contains(&(b as i8))
}

struct Hold<'a, 'w> {
    j: &'a mut Journal<'w>,
    fpu: Fpu,
    e: Exact,
    calls: &'a mut dyn Calls,
    f: Frame,
    entry: u32,
    obj: u32,
    handle: u32,
    b: u32,
    a: u32,
}

impl Hold<'_, '_> {
    fn ent(&self, off: u32) -> u32 {
        self.entry.wrapping_add(off)
    }

    fn word(&self, off: u32) -> Result<u32, Fallback> {
        word(self.j, self.ent(off))
    }

    fn byte(&self, off: u32) -> Result<u8, Fallback> {
        byte(self.j, self.ent(off))
    }

    fn half(&self, off: u32) -> Result<u16, Fallback> {
        half(self.j, self.ent(off))
    }

    fn put_word(&mut self, off: u32, v: u32) -> Result<(), Fallback> {
        put_word(self.j, self.ent(off), v)
    }

    fn put_byte(&mut self, off: u32, v: u8) -> Result<(), Fallback> {
        put_byte(self.j, self.ent(off), v)
    }

    /// The age: `x` clamped between 0 and `[0x0045dbc0]`.
    fn clamp_age(&mut self, x: u32) -> Result<u32, Fallback> {
        let hi = word(self.j, COLOUR_HIGH)?;
        Ok(clamp(&mut self.e, x, 0, hi))
    }

    /// The guest address of the frame's `+off`.
    fn p(&self, off: u32) -> u32 {
        self.f.addr(off)
    }

    /// The next call out at `below` bytes under the frame's base,
    /// returning to `ret` ([`Calls::site`]).
    fn site(&mut self, below: u32, ret: u32) {
        let esp = self.f.base().wrapping_sub(below);
        self.calls.site(esp, ret);
    }

    /// `0x00175fa0` (one argument: entered 8 under the base), returning to
    /// `ret`.
    fn spawn(&mut self, effect: u32, age: u32, ret: u32) -> Result<u32, Fallback> {
        build_request(&mut self.f, effect, age);
        self.site(8, ret);
        let request = self.p(0x30);
        self.calls.spawn_effect(self.j, &mut self.f, self.fpu, request)
    }

    /// `0x002284c0` with the entry's position (`+0x68`), the entry's two
    /// 16-bit words at `+0x2c` and `+0x2e`, the kind and the six out
    /// pointers (ten arguments: entered `0x2c` under the base), returning
    /// to `ret`.
    fn contact_effects(&mut self, h2c: u32, h2e: u32, kind: u32, outs: [u32; 6], ret: u32) -> Result<(), Fallback> {
        let args = [self.ent(0x68), h2c, h2e, kind, outs[0], outs[1], outs[2], outs[3], outs[4], outs[5]];
        self.site(0x2c, ret);
        self.calls.contact_effects(self.j, &mut self.f, self.fpu, self.entry, args)
    }

    /// `0x002295b4`: a hold that creates its effects (the entry's byte
    /// `+0x1c` above 2 and its level above the near distance, or a kind
    /// that is not 2 or 3).
    fn create(&mut self) -> Result<(), Fallback> {
        let x = self.word(0x18)?;
        let mut age = self.clamp_age(x)?;
        self.f.set(8, age);
        for i in 0..3 {
            let v = self.word(0x68 + 4 * i)?;
            self.f.set(0x30 + 4 * i, v);
        }
        for off in [0xb8, 0x1c, 0xb4, 0x18, 0x10, 0x14] {
            self.f.set(off, u32::MAX);
        }
        let colour = pack_colour(self.j, self.fpu, self.ent(0x50))?;
        self.f.set(0x3c, colour);
        let origin = word(self.j, ORIGIN)?;
        for i in 0..3 {
            let v = word(self.j, origin.wrapping_add(4 * i))?;
            self.f.set(0x40 + 4 * i, v);
        }
        let (high, low) = (word(self.j, self.obj.wrapping_add(0x2c))?, word(self.j, self.obj.wrapping_add(0x28))?);
        self.f.set(0x50, high);
        self.f.set(0x4c, low);
        let h2e = self.half(0x2e)?;
        let h2c = self.half(0x2c)?;
        self.f.set_half(0x94, h2e);
        self.f.set_half(0x20, h2c);
        let outs = [self.p(0xb8), self.p(0x1c), self.p(0xb4), self.p(0x18), self.p(0x10), self.p(0x14)];
        self.contact_effects(u32::from(h2c), u32::from(h2e), 0, outs, 0x0022_969e)?;
        for (slot, ret) in [(0xb8, 0x0022_96da), (0xb4, 0x0022_971a), (0x10, 0x0022_9757)] {
            let effect = self.f.w(slot);
            if effect != u32::MAX {
                self.f.set(0xa4, effect);
                self.f.set(0xa0, u32::MAX);
                self.f.set(0xa8, age);
                self.f.set(0xac, 0);
                self.site(8, ret);
                let (block, record) = (self.p(0x30), self.p(0xa0));
                self.calls.attach_effect(self.j, &mut self.f, self.fpu, block, record)?;
                age = self.f.w(8);
            }
        }
        if self.half(0x9c)? == 0xffff {
            for (slot, dest, ret) in [(0x1c, 0xb0, 0x0022_97f5), (0x18, 0x9c, 0x0022_988d), (0x14, 0x9c, 0x0022_9925)] {
                let effect = self.f.w(slot);
                if effect != u32::MAX {
                    let made = self.spawn(effect, age, ret)?;
                    self.f.set(dest, made);
                    age = self.f.w(8);
                }
            }
        }
        let clock = word(self.j, CLOCK)?;
        let tick = word(self.j, clock.wrapping_add(8))?;
        self.put_word(0x94, tick)?;
        self.put_word(0x98, age)?;
        self.put_byte(0x1c, 0)?;
        self.put_byte(0x10, 0)
    }

    /// `ticks * dt`: the signed byte at the entry's `off`, as a float,
    /// times the clock's `+4` (`cvtsi2ss`, `mulss`).
    fn aged(&mut self, off: u32) -> Result<u32, Fallback> {
        let ticks = sext8(self.byte(off)?) as i32;
        let clock = word(self.j, CLOCK)?;
        let dt = word(self.j, clock.wrapping_add(4))?;
        Ok(self.e.mul((ticks as f32).to_bits(), dt))
    }

    /// `0x00229955`: a hold that follows its entry's kind (byte `+0x0c`).
    fn follow(&mut self) -> Result<(), Fallback> {
        let low = word(self.j, 0x0045_dbbc)?;
        let kind = self.byte(0x0c)?;
        if kind as i8 == 1 {
            let t = self.aged(0x1e)?;
            if above(comiss(&mut self.e, t, low)) && has_effects(self.j, self.entry)? {
                // 0x0022998e: one argument, entered 8 under the base.
                let esp = self.f.base().wrapping_sub(8);
                release_effects_at(self.j, self.fpu, self.calls, self.entry, true, 1, esp)?;
                return self.put_byte(0x1d, 0xff);
            }
        }
        // 0x0022999f: only the kinds 2 and 3, only a hold whose byte +0x91
        // is above 2 and whose kind is not the one the effects follow.
        if !is_hold_kind(kind) || self.byte(0x91)? as i8 <= 2 {
            return Ok(());
        }
        let old = self.byte(0x1d)?;
        if kind == old {
            return Ok(());
        }
        let t = self.aged(0x1e)?;
        if !above(comiss(&mut self.e, t, low)) {
            return Ok(());
        }
        let mut both = false;
        if self.byte(0x1f)? != kind {
            self.put_byte(0x20, 0)?;
            self.put_byte(0x1f, kind)?;
        }
        let t = self.aged(0x20)?;
        let settled = above(comiss(&mut self.e, t, word(self.j, 0x0044_ae90)?));
        if settled || !has_effects(self.j, self.entry)? {
            if has_effects(self.j, self.entry)? {
                both = is_hold_kind(old) && is_hold_kind(self.byte(0x1f)?);
                // 0x00229a98, likewise.
                let esp = self.f.base().wrapping_sub(8);
                release_effects_at(self.j, self.fpu, self.calls, self.entry, !both, 1, esp)?;
            }
            self.put_byte(0x1d, 0xff)?;
        }
        // 0x00229aa4
        if byte(self.j, 0x0047_f07a)? == 0 || (has_effects(self.j, self.entry)? && !both) {
            return Ok(());
        }
        let d = self.byte(0x0d)?;
        let unset = d == 0xff;
        let adopt = unset || self.byte(0x0e)? != 0;
        let create = (unset || self.byte(0x0e)? == 0) && self.half(0x9c)? == 0xffff;
        let kind = self.byte(0x0c)?;
        let x = if kind == 3 { self.word(0x48)? } else { self.word(0x4c)? };
        let age = self.clamp_age(x)?;
        let h2c = u32::from(self.half(0x2c)?);
        let h2e = u32::from(self.half(0x2e)?);
        self.f.set(0x20, h2e);
        self.f.set(0x94, h2c);
        for off in [0x14, 0x18, 0x1c, 0x10] {
            self.f.set(off, u32::MAX);
        }
        self.f.set(8, age);
        let outs = [self.p(0x14), self.p(0x1c), self.p(0x18), self.p(0x10), 0, 0];
        self.contact_effects(h2c, h2e, sext8(kind), outs, 0x0022_9b9f)?;
        if adopt {
            if both {
                for off in [0x30, 0x34] {
                    let h = self.word(off)?;
                    if h != u32::MAX {
                        let on = u8::from(self.byte(0x0c)? != 2);
                        set_effect_flag(self.j, h, on)?;
                    }
                }
            } else {
                for (slot, off, ret) in [(0x14, 0x30, 0x0022_9bec), (0x18, 0x34, 0x0022_9c12)] {
                    let h = self.f.w(slot);
                    if h != u32::MAX {
                        self.site(8, ret);
                        let adopted = self.calls.adopt_effect(self.j, self.fpu, h, self.handle)?;
                        let on = u8::from(self.byte(0x0c)? != 2);
                        self.put_word(off, adopted)?;
                        set_effect_flag(self.j, adopted, on)?;
                    }
                }
            }
        }
        if create {
            for (slot, off, ret) in [(0x1c, 0x38, 0x0022_9cc2), (0x10, 0x3c, 0x0022_9d56)] {
                let effect = self.f.w(slot);
                if effect != u32::MAX {
                    let age = self.f.w(8);
                    let made = self.spawn(effect, age, ret)?;
                    self.put_word(off, made)?;
                }
            }
        }
        if has_effects(self.j, self.entry)? {
            let kind = self.byte(0x0c)?;
            self.put_byte(0x1e, 0)?;
            self.put_byte(0x1d, kind)?;
        }
        Ok(())
    }

    /// `0x00229d6e`: the counters, then the effects' placement.
    fn finish(&mut self) -> Result<(), Fallback> {
        for off in [0x20, 0x1c, 0x1e] {
            let v = (sext8(self.byte(off)?) as i32 + 1).min(0x7e);
            self.put_byte(off, v as u8)?;
        }
        if self.word(0x38)? == u32::MAX && self.word(0x3c)? == u32::MAX && self.f.w(0xb0) == u32::MAX && self.f.w(0x9c) == u32::MAX {
            return self.put_byte(0x11, 0);
        }
        let x = if self.byte(0x1d)? == 3 { self.word(0x48)? } else { self.word(0x4c)? };
        let age = self.clamp_age(x)?;
        let comp = datum(self.j, COMPONENTS, self.word(0x24)?, 0xa0)?;
        self.f.set(0x20, comp);
        self.f.set(8, age);
        let args = [self.entry, self.handle, self.b, self.p(0x4c), self.p(0x40), self.p(0x94), self.p(0x98), 0];
        // Eight arguments: entered `0x24` under the base.
        self.site(0x24, 0x0022_9e5a);
        let (out_a, out_b) = (self.p(0x34), self.p(0x58));
        self.calls.contact_geometry(self.j, &mut self.f, self.fpu, out_a, out_b, args)?;
        let scale = word(self.j, COLOUR_LOW)?;
        let comp = self.f.w(0x20);
        for off in [0x40, 0x44, 0x48] {
            let v = self.e.mul(self.f.w(off), scale);
            self.f.set(off, v);
        }
        let table = word(self.j, comp.wrapping_add(0x70))?;
        let row = table.wrapping_add(self.b.wrapping_mul(0x60));
        let body = word(self.j, row.wrapping_add(0x40))?;
        let vector = if byte(self.j, body.wrapping_add(0x40))? == 0 {
            let shape = word(self.j, body.wrapping_add(0x3c))?;
            [word(self.j, shape.wrapping_add(0x40))?, word(self.j, shape.wrapping_add(0x44))?, word(self.j, shape.wrapping_add(0x48))?]
        } else {
            let origin = word(self.j, ORIGIN)?;
            [word(self.j, origin)?, word(self.j, origin.wrapping_add(4))?, word(self.j, origin.wrapping_add(8))?]
        };
        let mut v = vector;
        if self.half(0x08)? != 0 {
            let second = self.word(0x28)?;
            if second != u32::MAX {
                let other = datum(self.j, COMPONENTS, second, 0xa0)?;
                let point = body_point(self.j, other, self.a)?;
                for (i, o) in point.into_iter().enumerate() {
                    self.f.set(0xa0 + 4 * i as u32, o);
                    v[i] = self.e.sub(v[i], o);
                }
            }
        }
        for (i, x) in v.into_iter().enumerate() {
            self.f.set(0x24 + 4 * i as u32, x);
        }
        // `0x0017b030`, three arguments: entered `0x10` under the base.
        for (off, ret) in [(0x38, 0x0022_9f86), (0x3c, 0x0022_9fb2)] {
            let effect = self.word(off)?;
            if effect != u32::MAX {
                let level = self.f.w(8);
                self.site(0x10, ret);
                let (vector, args) = (self.p(0x24), [0, self.p(0x30), self.p(0x94)]);
                let alive = self.calls.update_effect(self.j, &mut self.f, self.fpu, effect, vector, level, args)?;
                if !alive {
                    self.put_word(off, u32::MAX)?;
                }
            }
        }
        let age = self.f.w(8);
        for (slot, ret) in [(0xb0, 0x0022_a007), (0x9c, 0x0022_a046)] {
            let effect = self.f.w(slot);
            if effect != u32::MAX {
                let x = self.word(0x18)?;
                let level = self.clamp_age(x)?;
                self.site(0x10, ret);
                let (vector, args) = (self.p(0x24), [age, self.p(0x30), self.p(0x94)]);
                self.calls.update_effect(self.j, &mut self.f, self.fpu, effect, vector, level, args)?;
            }
        }
        self.put_byte(0x11, 0)
    }
}

/// `0x002294a0`, `ebx` the entry, three stack arguments (`handle`, the
/// two slot numbers `b` and `a` from [`pair_slots`]), `ret 0xc`: advances
/// one hold. `esi` and `edi` are kept, `ebp` is the frame's; `ebx` is
/// kept; `eax`, `ecx`, `edx` and the SSE registers are clobbered.
///
/// An entry whose raised byte `+0x11` is set, with the byte `+0x1c` above
/// 2 and `[0x0047f07a]` set, and a kind (`+0x1d`) that is not 3 and is not
/// 2 with the level (`+0x18`) near, creates its effects through
/// `0x002284c0`, `0x00189650` and `0x00175fa0`; every other entry follows
/// its kind (`+0x0c`). Both end with the counters (`+0x20`, `+0x1c`,
/// `+0x1e`, each a signed byte saturating at `0x7e`) and, for an entry with
/// effects, their placement by `0x00227af0` and `0x0017b030`.
pub fn update_hold(j: &mut Journal, fpu: Fpu, calls: &mut dyn Calls, entry: u32, handle: u32, b: u32, a: u32) -> Result<(), Fallback> {
    update_in(j, fpu, calls, entry, handle, b, a, Frame::new())
}

/// [`update_hold`] entered at `esp` (its return address there), its frame
/// at retail's address ([`Frame::entered_at`]) so that the calls out can
/// run in the guest ([`Calls::site`]).
#[allow(clippy::too_many_arguments)]
pub fn update_hold_at(j: &mut Journal, fpu: Fpu, calls: &mut dyn Calls, entry: u32, handle: u32, b: u32, a: u32, esp: u32) -> Result<(), Fallback> {
    update_in(j, fpu, calls, entry, handle, b, a, Frame::entered_at(esp))
}

#[allow(clippy::too_many_arguments)]
fn update_in(j: &mut Journal, fpu: Fpu, calls: &mut dyn Calls, entry: u32, handle: u32, b: u32, a: u32, mut f: Frame) -> Result<(), Fallback> {
    let mut e = masked(fpu)?;
    let comp = datum(j, COMPONENTS, word(j, entry.wrapping_add(0x24))?, 0xa0)?;
    let object = datum(j, OBJECT_HEADERS, word(j, comp.wrapping_add(8))?, 12)?;
    let obj = word(j, object.wrapping_add(8))?;
    let low = word(j, 0x0045_dbbc)?;
    for i in 0..3 {
        f.set(0xbc + 4 * i, word(j, entry.wrapping_add(0x68 + 4 * i))?);
    }
    for i in 0..3 {
        f.set(0xc8 + 4 * i, word(j, entry.wrapping_add(0x5c + 4 * i))?);
    }
    f.set(0xd4, 0x0600_022b);
    f.set(0xb0, u32::MAX);
    f.set(0x9c, u32::MAX);
    let mut create = false;
    if byte(j, entry.wrapping_add(0x11))? != 0 && byte(j, 0x0047_f07a)? != 0 && byte(j, entry.wrapping_add(0x1c))? as i8 > 2 {
        let kind = byte(j, entry.wrapping_add(0x1d))? as i8;
        create = true;
        if (2..=3).contains(&kind) {
            let x = word(j, entry.wrapping_add(if kind == 3 { 0x48 } else { 0x4c }))?;
            if kind != 2 {
                create = false;
            } else if !above(comiss(&mut e, low, x)) {
                let level = word(j, entry.wrapping_add(0x18))?;
                create = above(comiss(&mut e, level, word(j, NEAR)?));
            }
        }
    }
    let mut hold = Hold { j, fpu, e, calls, f, entry, obj, handle, b, a };
    if create {
        hold.create()?;
    } else {
        hold.follow()?;
    }
    hold.finish()?;
    checked(&hold.e)
}

/// `0x002277b0`, `eax` the entry (`ebx` in the body), `esi` the entry's
/// handle, no stack arguments, plain `ret`: releases one reference to a
/// hold. The entry's count (half-word `+8`) is decremented; if it was 1
/// and the entry's byte `+0x10` is 1 (a hold that is being let go), the hold
/// is first run once more: [`pair_slots`] for its two slot numbers,
/// [`raise_level`] with the level at `+0x14`, then [`update_hold`].
/// `ebx`, `esi` and `edi` are kept; `eax`, `ecx`, `edx` and the SSE registers are
/// clobbered.
pub fn release_hold(j: &mut Journal, fpu: Fpu, calls: &mut dyn Calls, entry: u32, handle: u32) -> Result<(), Fallback> {
    run_hold(j, fpu, calls, entry, handle, None)?;
    let count = half(j, entry.wrapping_add(8))?;
    put_half(j, entry.wrapping_add(8), count.wrapping_sub(1))
}

/// [`release_hold`] entered at `esp` (its return address there): three
/// pushes and the arguments put `0x002294a0`'s return address at `esp -
/// 0x1c` ([`update_hold_at`]).
pub fn release_hold_at(j: &mut Journal, fpu: Fpu, calls: &mut dyn Calls, entry: u32, handle: u32, esp: u32) -> Result<(), Fallback> {
    run_hold(j, fpu, calls, entry, handle, Some(esp.wrapping_sub(0x1c)))?;
    let count = half(j, entry.wrapping_add(8))?;
    put_half(j, entry.wrapping_add(8), count.wrapping_sub(1))
}

/// The last run of a hold whose count is 1 and whose byte `+0x10` is 1:
/// [`pair_slots`], [`raise_level`] with `+0x14`, then `0x002294a0`,
/// entered at `update` when it is known ([`update_hold_at`]). Shared by
/// `0x002277b0` and the record path of `0x002266a0`.
pub fn run_hold(j: &mut Journal, fpu: Fpu, calls: &mut dyn Calls, entry: u32, handle: u32, update: Option<u32>) -> Result<(), Fallback> {
    if half(j, entry.wrapping_add(8))? == 1 && byte(j, entry.wrapping_add(0x10))? == 1 {
        let (b, a) = pair_slots(j, entry, handle)?;
        let level = word(j, entry.wrapping_add(0x14))?;
        raise_level(j, fpu, entry, level)?;
        match update {
            Some(esp) => update_hold_at(j, fpu, calls, entry, handle, b, a, esp)?,
            None => update_hold(j, fpu, calls, entry, handle, b, a)?,
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mem::Words;
    use std::collections::BTreeMap;

    struct Mem(BTreeMap<u32, u32>);

    impl Words for Mem {
        fn get(&self, addr: u32) -> Option<u32> {
            self.0.get(&addr).copied()
        }
    }

    const MASKED: Fpu = Fpu { mxcsr: 0x1f80, control: 0x027f };

    fn mem(words: &[(u32, u32)]) -> Mem {
        Mem(words.iter().copied().collect())
    }

    #[test]
    fn the_pair_test_is_order_free() {
        assert!(same_pair(1, 2, 1, 2));
        assert!(same_pair(1, 2, 2, 1));
        assert!(!same_pair(1, 2, 1, 3));
        assert!(same_pair(0x1_0001, 2, 1, 0x3_0002));
    }

    #[test]
    fn the_match_needs_the_same_components_and_numbers() {
        let mut m = Match { ecx: 7, edx: 7, edi: 9, args: [9, 1, 2, 2, 1, 5, 5, 0, 0, 3, 3] };
        assert!(matches(&m));
        m.args[10] = 4;
        assert!(!matches(&m), "the last pair differs");
        m.args[10] = 3;
        m.args[8] = 1;
        assert!(!matches(&m), "a request that wants the other kind");
        m.args[8] = 0;
        m.args[7] = 1;
        assert!(!matches(&m), "the kind the entry lacks");
        m.args[8] = 1;
        assert!(matches(&m), "both kinds: the pair test alone");
    }

    #[test]
    fn hold_match_compares_the_signed_byte_to_the_full_word_only_with_both_flags_clear() {
        let (req, entry) = (0x1000, 0x2000);
        let m = mem(&[
            (req + 4, u32::MAX),
            (req + 0x0c, 1),
            (req + 0x10, u32::MAX),
            (req + 0x18, 2),
            (req + 0x34, u32::MAX),
            (req + 0x38, 0),
            (entry + 0x0c, 0x0000_ff00),
            (entry + 0x24, u32::MAX),
            (entry + 0x28, u32::MAX),
            (entry + 0x2c, 0x0002_0001),
            (entry + 0x9c, 0),
        ]);
        let mut j = Journal::new(&m);
        assert_eq!(hold_matches(&j, MASKED, req, entry, 0), Ok(true));
        put_word(&mut j, req + 0x34, 0xff).unwrap();
        assert_eq!(hold_matches(&j, MASKED, req, entry, 0), Ok(false));
        put_byte(&mut j, req + 0x38, 1).unwrap();
        assert_eq!(hold_matches(&j, MASKED, req, entry, 0), Ok(false));
        put_byte(&mut j, entry + 0x0e, 1).unwrap();
        assert_eq!(hold_matches(&j, MASKED, req, entry, 0), Ok(true));
    }

    #[test]
    fn only_type_zero_components_are_checked_for_the_flag() {
        // The object header table at 0x1000 (data 0x1100), components at
        // 0x2000 (data 0x2100); component 0 is on object 0 (type 0), its
        // flags with bit 11; component 1 on object 1 (type 3), no flag.
        let m = mem(&[
            (OBJECT_HEADERS, 0x1000),
            (0x1044, 0x1100),
            (0x1100, 0),
            (0x1100 + 12, 0x0300_0000),
            (COMPONENTS, 0x2000),
            (0x2044, 0x2100),
            (0x2100 + 4, 0x800),
            (0x2100 + 8, 0),
            (0x2100 + 0xa0 + 4, 0),
            (0x2100 + 0xa0 + 8, 1),
        ]);
        let j = Journal::new(&m);
        assert_eq!(both_flagged(&j, 0, u32::MAX), Ok(true));
        assert_eq!(both_flagged(&j, 1, u32::MAX), Ok(true), "type 3 is not checked");
        assert_eq!(both_flagged(&j, 0, 1), Ok(true));
        assert_eq!(both_flagged(&j, 5, 1), Err(Fallback::Memory));
    }

    #[test]
    fn a_level_is_raised_when_nothing_holds_it() {
        // The byte at `+0x11` is read from its aligned word, `+0x10`.
        let m = mem(&[(0x100 + 0x10, 0), (0x100 + 0x94, u32::MAX), (0x100 + 0x18, 0)]);
        let mut j = Journal::new(&m);
        raise_level(&mut j, MASKED, 0x100, 1.5f32.to_bits()).unwrap();
        assert_eq!(j.get(0x118), Some(1.5f32.to_bits()));
        assert_eq!(j.byte(0x111), Some(1));
    }

    #[test]
    fn a_release_that_is_not_the_last_only_counts_down() {
        let m = mem(&[(0x108, 0x0007_0002)]);
        let mut j = Journal::new(&m);
        release_hold(&mut j, MASKED, &mut NoCalls, 0x100, 7).unwrap();
        assert_eq!(j.get(0x108), Some(0x0007_0001), "the other half is kept");
    }

    #[test]
    fn the_frame_answers_its_own_addresses_and_the_journals_otherwise() {
        let m = mem(&[(0x100, 5)]);
        let mut j = Journal::new(&m);
        let mut f = Frame::new();
        f.write(&mut j, p(0x30), 9).unwrap();
        f.write(&mut j, 0x104, 6).unwrap();
        assert_eq!((f.read(&j, p(0x30)), f.read(&j, 0x100), f.read(&j, 0x104)), (Ok(9), Ok(5), Ok(6)));
        assert_eq!(j.get(p(0x30)), None, "the frame is not the journal");
        assert_eq!(f.get(FRAME + 0x100), Err(Fallback::Memory));
        assert_eq!(f.get(p(2)), Err(Fallback::Memory));
    }

    #[test]
    fn the_effect_request_has_the_layout_the_guest_builds() {
        let mut f = Frame::new();
        f.set(0x30, 0x1234);
        build_request(&mut f, 0x00ab_0001, 0x3f00_0000);
        let w = |off: u32| f.w(0x30 + off);
        assert_eq!((w(0), w(4), w(8), w(0xc), w(0x10)), (0, 0x00ab_0001, u32::MAX, u32::MAX, u32::MAX));
        assert_eq!((w(0x14), w(0x18), w(0x1c), w(0x20)), (0xffff, 0xffff, p(0xbc), 1));
        assert_eq!((w(0x40), w(0x44), w(0x54), w(0x58), w(0x5c)), (0x3f00_0000, 0x3f00_0000, 0xff80_8080, 0xff80_8080, 0));
    }

    #[test]
    fn a_call_out_that_is_not_ported_names_its_address() {
        let m = mem(&[(0x100 + 0x38, 5)]);
        let mut j = Journal::new(&m);
        assert_eq!(release_effects(&mut j, MASKED, &mut NoCalls, 0x100, false, 1), Err(Fallback::Virtual(0x0017_7260)));
    }

    #[test]
    fn effects_are_marked_dead_and_cleared() {
        // The effect table at 0x3000 (data 0x3100, 0x18-byte elements).
        let m = mem(&[(EFFECTS, 0x3000), (0x3044, 0x3100), (0x3100 + 0x18 + 4, 0x0000_0100), (0x100 + 0x30, 1), (0x100 + 0x34, u32::MAX)]);
        let mut j = Journal::new(&m);
        release_effects(&mut j, MASKED, &mut NoCalls, 0x100, true, 0).unwrap();
        assert_eq!(j.get(0x130), Some(u32::MAX));
        assert_eq!(j.get(0x3100 + 0x18 + 4), Some(0x0000_0102));
    }

    #[test]
    fn an_unmasked_float_state_is_declined() {
        let m = mem(&[(0x100 + 0x11, 0)]);
        let mut j = Journal::new(&m);
        assert_eq!(raise_level(&mut j, Fpu { mxcsr: 0x1f00, control: 0x027f }, 0x100, 0), Err(Fallback::Float));
    }
}
