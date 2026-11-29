//! The physics activity pool's creation and release calls, each one guest
//! function on a [`Journal`] (docs/engine/sim-world.md, "The phase
//! stores"; the pool is the datum array at `[0x0051ebfc]`, `0xa0`-byte
//! entries, the lists at `[0x0051ec00]`).
//!
//! | Function | Code |
//! |---|---|
//! | [`create_entry`] | `0x002264a0`: a new entry for a component |
//! | [`release_entry`] | `0x002266a0`: an entry's links, holds and list slot, then the entry |
//! | [`make_room`] | `0x001d5500`: release the farthest entry a list holds, or the pool's tail, so one more fits |
//! | [`trim_rank_tail`] | `0x00227390`: the rank list's end, with the trailing unset slots dropped |
//! | [`nearest_player_distance`] | `0x0022a560`: the least squared distance from a point to a player |
//! | [`place_entry`] | `0x002281a0`: the entry's point in each component's frame |
//! | [`rigid_body_frame`] | `0x001d08e0`: a component's body transform, as the thirteen words `0x002281a0` reads |
//! | [`invert_frame`] | `0x00141590`: that frame inverted |
//! | [`normalize`] | `0x001201a0`: a vector scaled to length one |
//! | [`first_is_faster`] | `0x002283e0`: whether one component's object moves faster than another's |
//!
//! Calls out that are not ported here: the entry's effect links
//! (`0x00177260`, the effects' restart) and the hold calls `0x00227990`,
//! `0x00229430` and `0x002294a0` return [`Fallback::Virtual`] with the
//! callee's address, and the journal is discarded. The datum array's new
//! and delete are [`super::datum`]'s, the hold release [`super::activity_hold`]'s.
//!
//! The locals a guest function keeps on the stack are Rust values; the
//! stack words a function overwrites in its caller's frame are dead and
//! not modelled.
use super::*;
use crate::fp::{Arith, Exact};
use crate::jacobian::{Fx, Sse, lane, splat};
use crate::solver::{finite, load};
use x87::{Cmp, F80, Mode};

/// `1.0` (binary32).
const ONE: u32 = 0x0045_dbc0;
/// The length below which a vector is not scaled (binary32).
const EPSILON: u32 = 0x0045_dbdc;
/// The distance a search starts from (binary32).
const FAR: u32 = 0x0044_a36c;
/// The player table (`[0x004e8c24]`: bits at `+0x48`, count `+0x38`,
/// element size `+0x24`, data `+0x44`).
const PLAYERS: u32 = 0x004e_8c24;
/// The physics list table (`[0x0051ec00]`, `0x40`-byte elements: the count
/// at `+2`, fifteen handles from `+4`).
const LISTS: u32 = 0x0051_ec00;
/// The rank list's last index (`0x00502138`) and its slots (`0x0050213c`).
pub const RANK_LAST: u32 = 0x0050_2138;
pub const RANKS: u32 = 0x0050_213c;
/// The table whose `0x18`-byte elements an entry's first two links name.
const LINKS: u32 = 0x004e_d28c;
/// The tag table (`[0x004e3b44]`, `0x10`-byte elements from `+8`).
const TAGS: u32 = 0x004e_3b44;
/// The pointer to the vector `normalize` falls back on.
const DEFAULT_DIRECTION: u32 = 0x0046_87b0;
/// The word whose low half `0xffff` says no player view is current.
const VIEW: u32 = 0x0046_86c4;
/// The first player's view block, and the stride between them.
const VIEWS: u32 = 0x004e_9bd4;
const VIEW_BYTES: i32 = 0x358;
/// The most elements any loop here walks.
const WALK: u32 = 0x1_0000;

/// A 32-bit load at any alignment.
fn word_at(j: &Journal, at: u32) -> Result<u32, Fallback> {
    let lo = word(j, at & !3)?;
    let shift = 8 * (at & 3);
    if shift == 0 {
        return Ok(lo);
    }
    let hi = word(j, (at & !3).wrapping_add(4))?;
    Ok(lo >> shift | hi << (32 - shift))
}

/// An x87 `fld dword` of a word: a non-finite one is [`Fallback::Float`].
fn x87_word(j: &Journal, at: u32) -> Result<F80, Fallback> {
    let v = word(j, at)?;
    if finite(v) { Ok(load(v)) } else { Err(Fallback::Float) }
}

/// `comiss a, b`: the flags it sets (CF `1`, PF `4`, ZF `0x40`).
fn comiss(e: &mut Exact, a: u32, b: u32) -> u32 {
    simd::comiss(&mut e.mxcsr, a, b).unwrap_or_else(|simd::Xm| {
        e.trapped = true;
        0x45
    })
}

/// `ucomiss a, b`.
fn ucomiss(e: &mut Exact, a: u32, b: u32) -> u32 {
    simd::ucomiss(&mut e.mxcsr, a, b).unwrap_or_else(|simd::Xm| {
        e.trapped = true;
        0x45
    })
}

/// `ja` after a compare: neither CF nor ZF.
fn ja(flags: u32) -> bool {
    flags & 0x41 == 0
}

/// `lahf; test ah, 0x44; jnp`: taken for exactly one of ZF and PF, which
/// `ucomiss` sets for an ordered equal alone.
fn equal(flags: u32) -> bool {
    (flags & 0x40 != 0) != (flags & 0x04 != 0)
}

fn floats(e: &Exact) -> Result<(), Fallback> {
    if e.trapped { Err(Fallback::Float) } else { Ok(()) }
}

fn masked(fpu: Fpu) -> Result<(), Fallback> {
    if fpu.masked() { Ok(()) } else { Err(Fallback::Float) }
}

/// `0x001201a0`: the vector at `vector` scaled to length one.
///
/// Calling convention: `eax` = `vector` (three binary32), `ecx` =
/// `default`, a pointer to the three words copied in when the length is
/// below [`EPSILON`] (the guest's caller passes `[0x004687b0]`); no
/// stack arguments, plain `ret`. A caller reads nothing back; `xmm0..2`,
/// `ecx`, `edx` are scratch.
pub fn normalize(j: &mut Journal, fpu: Fpu, vector: u32, default: u32) -> Result<(), Fallback> {
    masked(fpu)?;
    let fx = Fx { mode: Mode::from_cw(fpu.control) };
    let mut e = Exact::new(fpu.mxcsr);
    // fld +8, +4, +0; x*x + y*y + z*z; fsqrt; fst dword; fabs.
    let z = x87_word(j, vector.wrapping_add(8))?;
    let y = x87_word(j, vector.wrapping_add(4))?;
    let x = x87_word(j, vector)?;
    let xx = fx.mul(x, x);
    let yy = fx.mul(y, y);
    let zz = fx.mul(z, z);
    let sum = fx.add(fx.add(xx, yy), zz);
    let root = x87::sqrt(sum, fx.mode).0;
    let length = fx.st(root);
    let epsilon = x87_word(j, EPSILON)?;
    if x87::compare(epsilon, root.abs(), false).0 == Cmp::Greater {
        for k in 0..3 {
            let v = word(j, default.wrapping_add(4 * k))?;
            put_word(j, vector.wrapping_add(4 * k), v)?;
        }
        return Ok(());
    }
    let one = word(j, ONE)?;
    let x0 = word(j, vector)?;
    let inverse = e.div(one, length);
    let nx = e.mul(x0, inverse);
    put_word(j, vector, nx)?;
    let ny = e.mul(inverse, word(j, vector.wrapping_add(4))?);
    let nz = e.mul(inverse, word(j, vector.wrapping_add(8))?);
    put_word(j, vector.wrapping_add(4), ny)?;
    put_word(j, vector.wrapping_add(8), nz)?;
    floats(&e)
}

/// `0x00227390`: the rank list's end, trailing unset slots dropped.
///
/// Calling convention: no arguments, plain `ret`; `eax` is the result, the
/// first slot read (`u32::MAX` when the list is empty or that slot is
/// unset; the guest does not reload `eax` while it drops slots). `ecx` and
/// `edx` are scratch.
pub fn trim_rank_tail(j: &mut Journal) -> Result<u32, Fallback> {
    let slot = |last: u32| RANKS.wrapping_add(last.wrapping_mul(4));
    let mut last = word(j, RANK_LAST)?;
    if last == u32::MAX {
        return Ok(u32::MAX);
    }
    let first = word(j, slot(last))?;
    if (last as i32) < 0 {
        return Ok(first);
    }
    for _ in 0..WALK {
        if word(j, slot(last))? != u32::MAX {
            return Ok(first);
        }
        last = last.wrapping_sub(1);
        put_word(j, RANK_LAST, last)?;
        if (last as i32) < 0 {
            return Ok(first);
        }
    }
    Err(Fallback::Memory)
}

/// `0x0022a560`: the least squared distance from `position` to a player's
/// view position, from [`FAR`], over the players in the table's bit set
/// whose view slot is set.
///
/// Calling convention: `ebx` = `position` (three binary32), one stack
/// argument `kind` (`ret 4`); `xmm0` is the result (its bits). `eax`,
/// `ecx`, `edx`, `xmm1..4` are scratch. Only kinds `0..=3` have a jump
/// table entry, all the same distance; a later one is
/// [`Fallback::Memory`] when a player is reached.
pub fn nearest_player_distance(j: &Journal, fpu: Fpu, position: u32, kind: u32) -> Result<u32, Fallback> {
    masked(fpu)?;
    let mut e = Exact::new(fpu.mxcsr);
    let mut least = word(j, FAR)?;
    let players = word(j, PLAYERS)?;
    let mut i: i32 = 0;
    let mut steps = 0;
    'next: loop {
        steps += 1;
        if steps > WALK {
            return Err(Fallback::Memory);
        }
        if i < 0 {
            break;
        }
        let count = word(j, players.wrapping_add(0x38))? as i32;
        if i >= count {
            break;
        }
        let bits = word(j, players.wrapping_add(0x48))?;
        loop {
            let w = word(j, bits.wrapping_add(((i >> 5) as u32).wrapping_mul(4)))?;
            if w & (1 << (i & 31)) != 0 {
                break;
            }
            i += 1;
            steps += 1;
            if i >= count || steps > WALK {
                break 'next;
            }
        }
        let size = word(j, players.wrapping_add(0x24))?;
        let data = word(j, players.wrapping_add(0x44))?;
        let player = size.wrapping_mul(i as u32).wrapping_add(data);
        if player == 0 {
            break;
        }
        let slot = half(j, player.wrapping_add(0x28))?;
        if slot == 0xffff {
            i += 1;
            continue;
        }
        let at = if half(j, VIEW)? == 0xffff {
            0
        } else {
            VIEWS.wrapping_add((slot as i16 as i32).wrapping_mul(VIEW_BYTES) as u32).wrapping_add(0xb8)
        };
        let px = word(j, at)?;
        let py = word(j, at.wrapping_add(4))?;
        let pz = word(j, at.wrapping_add(8))?;
        let dx = e.sub(px, word(j, position)?);
        let dy = e.sub(py, word(j, position.wrapping_add(4))?);
        let dz = e.sub(pz, word(j, position.wrapping_add(8))?);
        if kind > 3 {
            return Err(Fallback::Memory);
        }
        let xx = e.mul(dx, dx);
        let zz = e.mul(dz, dz);
        let yy = e.mul(dy, dy);
        let sum = e.add(zz, xx);
        let sum = e.add(sum, yy);
        if !ja(comiss(&mut e, sum, least)) {
            least = sum;
        }
        i += 1;
    }
    floats(&e)?;
    Ok(least)
}

/// `0x002283e0`: whether the object of component `first` moves faster than
/// the object of component `second`: its squared speed (the velocity at
/// the object's `+0x88`) is greater, a NaN not.
///
/// Calling convention: `ecx` = `first` (a component handle, or `u32::MAX`
/// for false), `eax` = `second`; no stack arguments, plain `ret`; `al` is
/// the result. `ecx`, `edx`, `xmm0..6` are scratch.
pub fn first_is_faster(j: &Journal, fpu: Fpu, second: u32, first: u32) -> Result<bool, Fallback> {
    masked(fpu)?;
    if first == u32::MAX {
        return Ok(false);
    }
    let mut e = Exact::new(fpu.mxcsr);
    let object_of = |handle: u32| -> Result<u32, Fallback> {
        let component = datum(j, COMPONENTS, handle, 0xa0)?;
        let object = word(j, component.wrapping_add(8))? & 0xffff;
        let objects = word(j, word(j, OBJECT_HEADERS)?.wrapping_add(0x44))?;
        word(j, objects.wrapping_add(object.wrapping_mul(12)).wrapping_add(8))
    };
    let a = object_of(first)?;
    let b = object_of(second)?;
    let (x, y, z) = (word(j, a.wrapping_add(0x88))?, word(j, a.wrapping_add(0x8c))?, word(j, a.wrapping_add(0x90))?);
    let xx = e.mul(x, x);
    let yy = e.mul(y, y);
    let zz = e.mul(z, z);
    let (y2, x2, z2) = (word(j, b.wrapping_add(0x8c))?, word(j, b.wrapping_add(0x88))?, word(j, b.wrapping_add(0x90))?);
    let sum = e.add(xx, yy);
    let ours = e.add(sum, zz);
    let x2x2 = e.mul(x2, x2);
    let y2y2 = e.mul(y2, y2);
    let sum = e.add(x2x2, y2y2);
    let z2z2 = e.mul(z2, z2);
    let theirs = e.add(sum, z2z2);
    let flags = comiss(&mut e, ours, theirs);
    floats(&e)?;
    Ok(ja(flags))
}

/// `0x002da5d0` over `0x002da450`: the four rows of `a` composed with the
/// matrix at `b`: each row of `b` through `a`'s first three rows
/// (`x * a0 + y * a1 + z * a2`), the last row plus `a`'s.
fn compose(j: &Journal, fpu: Fpu, a: [u128; 4], b: u32) -> Result<[u128; 4], Fallback> {
    let mut s = Sse { e: Exact::new(fpu.mxcsr) };
    let mut out = [0u128; 4];
    for (i, row) in out.iter_mut().enumerate() {
        let v = vec(j, b.wrapping_add(16 * i as u32))?;
        let z = s.mul(a[2], splat(lane(v, 2)));
        let y = s.mul(a[1], splat(lane(v, 1)));
        let x = s.mul(a[0], splat(lane(v, 0)));
        let xy = s.add(x, y);
        *row = s.add(xy, z);
    }
    out[3] = s.add(out[3], a[3]);
    floats(&s.e)?;
    Ok(out)
}

/// `0x001d08e0`: the transform of the rigid body `index` of `component`
/// (the body's shape's `+0x80` matrix, composed with the component's own
/// `+0x30` matrix when bit 6 of its `+4` is set), as the thirteen words
/// the guest writes to the caller's buffer: `1.0`, the first row's three
/// words, the second's, the third's, the translation's.
///
/// Calling convention: `ecx` = `component` (a pointer), `eax` = `index`,
/// `esi` = the buffer; no stack arguments, plain `ret`. The buffer is a
/// caller's local: the result is what the guest stores there. `eax`,
/// `ecx`, `edx`, `xmm0` are scratch.
pub fn rigid_body_frame(j: &Journal, fpu: Fpu, component: u32, index: u32) -> Result<[u32; 13], Fallback> {
    masked(fpu)?;
    let bodies = word(j, component.wrapping_add(0x70))?;
    let body = word(j, index.wrapping_mul(0x60).wrapping_add(bodies).wrapping_add(0x40))?;
    let src = word(j, body.wrapping_add(0x3c))?.wrapping_add(0x80);
    let mut m = [vec(j, src)?, vec(j, src.wrapping_add(0x10))?, vec(j, src.wrapping_add(0x20))?, vec(j, src.wrapping_add(0x30))?];
    if word(j, component.wrapping_add(4))? >> 6 & 1 != 0 {
        m = compose(j, fpu, m, component.wrapping_add(0x30))?;
    }
    let mut frame = [0u32; 13];
    frame[0] = word(j, ONE)?;
    for (k, w) in frame.iter_mut().skip(1).enumerate() {
        *w = lane(m[k / 3], k % 3);
    }
    Ok(frame)
}

/// `0x00141590`: the thirteen-word frame `l` (a scale, three rows, a
/// translation; see [`rigid_body_frame`]) inverted into a frame of the
/// same layout: the scale's reciprocal (a scale of zero gives all zeros),
/// the rows transposed, the translation negated, scaled and carried
/// through the transpose.
///
/// Calling convention: `ecx` = `l`, `eax` = the output buffer; no stack
/// arguments, plain `ret`. Both are the caller's locals: the result is
/// what the guest stores. `eax`, `ecx`, `edx`, `xmm0..5` are scratch.
pub fn invert_frame(j: &Journal, fpu: Fpu, l: &[u32; 13]) -> Result<[u32; 13], Fallback> {
    masked(fpu)?;
    let mut e = Exact::new(fpu.mxcsr);
    let one = word(j, ONE)?;
    let mut o = [0u32; 13];
    if equal(ucomiss(&mut e, l[0], 0)) {
        floats(&e)?;
        return Ok(o);
    }
    let unit = equal(ucomiss(&mut e, l[0], one));
    let mut x0 = e.sub(0, l[10]);
    let mut x1 = e.sub(0, l[11]);
    let mut x3 = e.sub(0, l[12]);
    if unit {
        o[0] = one;
    } else {
        let inverse = e.div(one, l[0]);
        x0 = e.mul(inverse, x0);
        o[0] = inverse;
        x1 = e.mul(inverse, x1);
        x3 = e.mul(inverse, x3);
    }
    o[1] = l[1];
    o[5] = l[5];
    o[9] = l[9];
    o[2] = l[4];
    o[4] = l[2];
    o[7] = l[3];
    o[3] = l[7];
    o[8] = l[6];
    o[6] = l[8];
    let a = e.mul(o[1], x0);
    let b = e.mul(o[7], x3);
    let s = e.add(b, a);
    let c = e.mul(o[4], x1);
    o[10] = e.add(s, c);
    let a = e.mul(o[2], x0);
    let b = e.mul(o[8], x3);
    let s = e.add(b, a);
    let c = e.mul(x1, o[5]);
    o[11] = e.add(s, c);
    let a = e.mul(o[3], x0);
    let b = e.mul(o[9], x3);
    let s = e.add(a, b);
    let c = e.mul(o[6], x1);
    o[12] = e.add(s, c);
    floats(&e)?;
    Ok(o)
}

/// `point` through the inverse frame `o`: rows `o[1..4]`, `o[4..7]`,
/// `o[7..10]` against the point, the translation added.
fn project(e: &mut Exact, o: &[u32; 13], p: [u32; 3]) -> [u32; 3] {
    let mut r = [0u32; 3];
    for (k, out) in r.iter_mut().enumerate() {
        let a = e.mul(o[7 + k], p[2]);
        let b = e.mul(o[4 + k], p[1]);
        let s = e.add(a, b);
        let c = e.mul(o[1 + k], p[0]);
        let s = e.add(s, c);
        *out = e.add(s, o[10 + k]);
    }
    r
}

/// `0x002281a0`: the entry's point (`+0x68`) in the frame of each of its
/// components, the first's at `+0x74` and the second's (when the entry has
/// one, `+0x28`) at `+0x80`. An entry with a view slot (the word at
/// `+0x9c` not `0xffff`) only has its point set to the frame's translation.
///
/// Calling convention: `eax` = `entry` (a pointer), two stack arguments
/// `first_index` (pushed second) and `second_index` (`ret 8`); no result.
/// The registers a caller keeps are kept.
pub fn place_entry(j: &mut Journal, fpu: Fpu, entry: u32, first_index: u32, second_index: u32) -> Result<(), Fallback> {
    masked(fpu)?;
    let first = datum(j, COMPONENTS, word(j, entry.wrapping_add(0x24))?, 0xa0)?;
    let l = rigid_body_frame(j, fpu, first, first_index)?;
    if half(j, entry.wrapping_add(0x9c))? != 0xffff {
        for k in 0..3 {
            put_word(j, entry.wrapping_add(0x68 + 4 * k as u32), l[10 + k])?;
        }
        return Ok(());
    }
    let mut e = Exact::new(fpu.mxcsr);
    let one = word(j, ONE)?;
    let point = |j: &Journal| -> Result<[u32; 3], Fallback> {
        Ok([word(j, entry.wrapping_add(0x68))?, word(j, entry.wrapping_add(0x6c))?, word(j, entry.wrapping_add(0x70))?])
    };
    let o = invert_frame(j, fpu, &l)?;
    let flags = ucomiss(&mut e, o[0], one);
    let mut p = point(j)?;
    if !equal(flags) {
        p = p.map(|v| e.mul(o[0], v));
    }
    let r = project(&mut e, &o, p);
    for (k, v) in r.into_iter().enumerate() {
        put_word(j, entry.wrapping_add(0x74 + 4 * k as u32), v)?;
    }
    let second = word(j, entry.wrapping_add(0x28))?;
    if second == u32::MAX {
        return floats(&e);
    }
    let second = datum(j, COMPONENTS, second, 0xa0)?;
    let l = rigid_body_frame(j, fpu, second, second_index)?;
    let o = invert_frame(j, fpu, &l)?;
    let flags = ucomiss(&mut e, o[0], one);
    let mut p = point(j)?;
    if !equal(flags) {
        p = p.map(|v| e.mul(v, o[0]));
    }
    let r = project(&mut e, &o, p);
    for (k, v) in r.into_iter().enumerate() {
        put_word(j, entry.wrapping_add(0x80 + 4 * k as u32), v)?;
    }
    floats(&e)
}
