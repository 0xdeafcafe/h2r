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
    /// `+0x0e` (byte); the request's `+0x34` (only its low byte is tested)
    /// and `+0x38` (byte); the entry's `+0x9c` and the request's `+0x3a`
    /// (signed 16 bits).
    pub args: [u32; 11],
}

/// `0x00227640`, `ret 0x2c`: `al` is 1 when the request names this hold.
/// Pure on its arguments.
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
            u32::from(byte(j, at(entry, 0x0e))?),
            word(j, at(req, 0x34))?,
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
        let m = mem(&[(0x100 + 0x11, 0), (0x100 + 0x94, u32::MAX), (0x100 + 0x18, 0)]);
        let mut j = Journal::new(&m);
        raise_level(&mut j, MASKED, 0x100, 1.5f32.to_bits()).unwrap();
        assert_eq!(j.get(0x118), Some(1.5f32.to_bits()));
        assert_eq!(j.byte(0x111), Some(1));
    }

    #[test]
    fn an_unmasked_float_state_is_declined() {
        let m = mem(&[(0x100 + 0x11, 0)]);
        let mut j = Journal::new(&m);
        assert_eq!(raise_level(&mut j, Fpu { mxcsr: 0x1f00, control: 0x027f }, 0x100, 0), Err(Fallback::Float));
    }
}
