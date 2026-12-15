//! The physics activity pool's creation and release calls, each one guest
//! function on a [`Journal`] (docs/engine/sim-world/sim-world.md, "The phase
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
//! The entry's effect links (`0x00177260`, the effects' restart) go out
//! through [`super::activity_hold::Calls`]; the hold calls (`0x002277b0`
//! and the record path's `0x00227990`, `0x00229430`, `0x002294a0`) are
//! [`super::activity_hold`]'s. The `_at` entries take the guest's `esp` so
//! that those calls can run in the guest at retail's stack. The datum
//! array's new and delete are [`super::datum`]'s.
//!
//! The locals a guest function keeps on the stack are Rust values; the
//! stack words a function overwrites in its caller's frame are dead and
//! not modelled.
use super::*;
use super::activity_hold::{self as hold, Calls as HoldCalls, NoCalls};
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

/// `0x002264a0`: a new pool entry for the request at `request`; the new
/// entry's handle.
///
/// The request (a caller's local, read through the journal): `+4` the
/// component, `+8` and `+0x14` the two body indices, `+0xc` and `+0x18`
/// two halves copied to the entry, `+0x10` the second component (`-1`
/// for none), `+0x1c` the point, `+0x28` the direction (normalized, with
/// [`DEFAULT_DIRECTION`] for a vector too short), `+0x34` and `+0x38` two
/// bytes, `+0x3a` an unaligned word (the entry's `+0x9c`).
///
/// Calling convention: two stack arguments `request` (the pointer, pushed
/// second) and `kind` (the distance kind, a byte in the entry; `ret 8`);
/// the register arguments at entry are not read. `eax` is the result, the
/// entry's handle. `ebx`, `ebp`, `esi`, `edi` are kept; `ecx`, `edx` and
/// the `xmm` registers are scratch. A pool that cannot give a slot (the
/// datum new returns `-1`) is [`Fallback::Memory`]: the guest then writes
/// past the array.
pub fn create_entry(j: &mut Journal, fpu: Fpu, request: u32, kind: u32) -> Result<u32, Fallback> {
    create_entry_in(j, fpu, &mut NoCalls, request, kind, None)
}

/// [`create_entry`] entered at `esp` (its return address there), the
/// hold's release entered at `esp - 0x14` and calling out through `calls`.
pub fn create_entry_at(j: &mut Journal, fpu: Fpu, calls: &mut dyn HoldCalls, request: u32, kind: u32, esp: u32) -> Result<u32, Fallback> {
    create_entry_in(j, fpu, calls, request, kind, Some(esp))
}

/// `0x002277b0` entered at `esp` when it is known
/// ([`hold::release_hold_at`]), else on the model's own frame.
fn let_go(j: &mut Journal, fpu: Fpu, calls: &mut dyn HoldCalls, entry: u32, handle: u32, esp: Option<u32>) -> Result<(), Fallback> {
    match esp {
        Some(esp) => hold::release_hold_at(j, fpu, calls, entry, handle, esp),
        None => hold::release_hold(j, fpu, calls, entry, handle),
    }
}

fn create_entry_in(j: &mut Journal, fpu: Fpu, calls: &mut dyn HoldCalls, request: u32, kind: u32, esp: Option<u32>) -> Result<u32, Fallback> {
    masked(fpu)?;
    let header = word(j, ACTIVITY)?;
    let handle = super::datum::new(j, header)?;
    if handle == u32::MAX {
        return Err(Fallback::Memory);
    }
    let pool = word(j, header.wrapping_add(0x44))?;
    let entry = (handle & 0xffff).wrapping_mul(0xa0).wrapping_add(pool);
    let objects = word(j, word(j, OBJECT_HEADERS)?.wrapping_add(0x44))?;
    let components = word(j, word(j, COMPONENTS)?.wrapping_add(0x44))?;
    let tags = word(j, TAGS)?;
    let request_component = word(j, request.wrapping_add(4))?;
    let tag_of = |j: &Journal, component: u32| -> Result<u32, Fallback> {
        let at = (component & 0xffff).wrapping_mul(0xa0).wrapping_add(components);
        let object = word(j, at.wrapping_add(8))? & 0xffff;
        let body = word(j, objects.wrapping_add(object.wrapping_mul(12)).wrapping_add(8))?;
        let tag = word(j, body)? & 0xffff;
        word(j, tags.wrapping_add(tag << 4).wrapping_add(8))
    };
    let first_tag = tag_of(j, request_component)?;
    let second = word(j, request.wrapping_add(0x10))?;
    let ours = byte(j, first_tag.wrapping_add(0x1a))?;
    let limit = if second == u32::MAX {
        ours
    } else {
        let theirs = byte(j, tag_of(j, second)?.wrapping_add(0x1a))?;
        ours.min(theirs)
    };
    put_byte(j, entry.wrapping_add(0xb), limit)?;
    put_byte(j, entry.wrapping_add(2), 0)?;
    let distance = nearest_player_distance(j, fpu, request.wrapping_add(0x1c), kind)?;
    put_byte(j, entry.wrapping_add(0xc), kind as u8)?;
    put_word(j, entry.wrapping_add(4), distance)?;
    put_half(j, entry.wrapping_add(8), 0)?;
    put_byte(j, entry.wrapping_add(0xa), 0)?;
    put_word(j, entry.wrapping_add(0x24), request_component)?;
    put_word(j, entry.wrapping_add(0x28), second)?;
    put_byte(j, entry.wrapping_add(0xd), byte(j, request.wrapping_add(0x34))?)?;
    put_byte(j, entry.wrapping_add(0xe), byte(j, request.wrapping_add(0x38))?)?;
    put_byte(j, entry.wrapping_add(0xf), 0)?;
    put_half(j, entry.wrapping_add(0x2c), half(j, request.wrapping_add(0x0c))?)?;
    put_half(j, entry.wrapping_add(0x2e), half(j, request.wrapping_add(0x18))?)?;
    for at in [0x1c, 0x1e, 0x20] {
        put_byte(j, entry.wrapping_add(at), 0x7f)?;
    }
    for at in [0x30, 0x34, 0x38, 0x3c] {
        put_word(j, entry.wrapping_add(at), u32::MAX)?;
    }
    put_byte(j, entry.wrapping_add(0x1d), 0xff)?;
    put_byte(j, entry.wrapping_add(0x10), 0)?;
    put_byte(j, entry.wrapping_add(0x11), 0)?;
    put_word(j, entry.wrapping_add(0x14), 0)?;
    put_word(j, entry.wrapping_add(0x18), 0)?;
    put_byte(j, entry.wrapping_add(0x1f), 0xff)?;
    for k in 0..3 {
        let v = word(j, request.wrapping_add(0x28 + 4 * k))?;
        put_word(j, entry.wrapping_add(0x5c + 4 * k), v)?;
    }
    normalize(j, fpu, entry.wrapping_add(0x5c), word(j, DEFAULT_DIRECTION)?)?;
    for k in 0..3 {
        let v = word(j, request.wrapping_add(0x1c + 4 * k))?;
        put_word(j, entry.wrapping_add(0x68 + 4 * k), v)?;
    }
    put_word(j, entry.wrapping_add(0x48), 0)?;
    put_word(j, entry.wrapping_add(0x4c), 0)?;
    put_byte(j, entry.wrapping_add(3), 0xff)?;
    put_word(j, entry.wrapping_add(0x8c), 0)?;
    put_byte(j, entry.wrapping_add(0x90), 0)?;
    put_byte(j, entry.wrapping_add(0x91), 0)?;
    put_word(j, entry.wrapping_add(0x9c), word_at(j, request.wrapping_add(0x3a))?)?;
    put_word(j, entry.wrapping_add(0x94), u32::MAX)?;
    put_word(j, entry.wrapping_add(0x98), 0)?;
    let faster = first_is_faster(j, fpu, request_component, second)?;
    let flags = byte(j, entry.wrapping_add(2))?;
    put_byte(j, entry.wrapping_add(2), if faster { flags | 2 } else { flags & 0xfd })?;
    if word(j, request.wrapping_add(0x34))? == u32::MAX {
        let held = half(j, entry.wrapping_add(8))?;
        put_half(j, entry.wrapping_add(8), held.wrapping_add(1))?;
        let first_index = word(j, request.wrapping_add(8))?;
        let second_index = word(j, request.wrapping_add(0x14))?;
        place_entry(j, fpu, entry, first_index, second_index)?;
        let_go(j, fpu, calls, entry, handle, esp.map(|e| e.wrapping_sub(0x14)))?;
    }
    Ok(handle)
}

/// The data pointer of the datum table whose header pointer is the word at
/// `table`.
fn data_of(j: &Journal, table: u32) -> Result<u32, Fallback> {
    word(j, word(j, table)?.wrapping_add(0x44))
}

/// `0x002266a0`: release the pool entry `handle`: its rank slot unset,
/// its links released, its holds let go, its place in the component's
/// list taken out (the list deleted when that leaves it empty), then the
/// entry deleted.
///
/// Calling convention: one stack argument `handle` (`ret 4`); no result.
/// `ebx`, `ebp`, `esi`, `edi` are kept; `eax`, `ecx`, `edx` and `xmm0` are
/// scratch. An entry's effect links (`+0x38`, `+0x3c`) are destroyed by
/// `0x00177260` ([`hold::Calls::destroy_effect`]) and cleared; a hold the
/// component's record list keeps is run once more when it is the last
/// reference ([`hold::run_hold`]: `0x00227990`, `0x00229430`,
/// `0x002294a0`). Without a [`hold::Calls`] that answers it, an effect
/// link is [`Fallback::Virtual`] `0x00177260`.
pub fn release_entry(j: &mut Journal, fpu: Fpu, handle: u32) -> Result<(), Fallback> {
    release_entry_in(j, fpu, &mut NoCalls, handle, None)
}

/// [`release_entry`] entered at `esp` (its return address there): each
/// `0x00177260` is entered at `esp - 0x24` (returning to `0x00226744` and
/// `0x0022675a`), `0x002277b0` at `esp - 0x20` and the record path's
/// `0x002294a0` at `esp - 0x2c`.
pub fn release_entry_at(j: &mut Journal, fpu: Fpu, calls: &mut dyn HoldCalls, handle: u32, esp: u32) -> Result<(), Fallback> {
    release_entry_in(j, fpu, calls, handle, Some(esp))
}

fn release_entry_in(j: &mut Journal, fpu: Fpu, calls: &mut dyn HoldCalls, handle: u32, esp: Option<u32>) -> Result<(), Fallback> {
    let entry = datum(j, ACTIVITY, handle, 0xa0)?;
    let component = datum(j, COMPONENTS, word(j, entry.wrapping_add(0x24))?, 0xa0)?;
    let rank = byte(j, entry.wrapping_add(3))?;
    if rank != 0xff {
        put_word(j, RANKS.wrapping_add((rank as i8 as i32 as u32).wrapping_mul(4)), u32::MAX)?;
    }
    let links = word(j, LINKS)?;
    for at in [0x30u32, 0x34] {
        let link = word(j, entry.wrapping_add(at))?;
        if link != u32::MAX {
            let data = word(j, links.wrapping_add(0x44))?;
            let flag = data.wrapping_add((link & 0xffff).wrapping_mul(24)).wrapping_add(4);
            let old = byte(j, flag)?;
            put_byte(j, flag, old | 2)?;
            put_word(j, entry.wrapping_add(at), u32::MAX)?;
        }
    }
    for (at, ret) in [(0x38u32, 0x0022_6744), (0x3c, 0x0022_675a)] {
        let effect = word(j, entry.wrapping_add(at))?;
        if effect != u32::MAX {
            if let Some(esp) = esp {
                calls.site(esp.wrapping_sub(0x24), ret);
            }
            calls.destroy_effect(j, fpu, effect, 1)?;
            put_word(j, entry.wrapping_add(at), u32::MAX)?;
        }
    }
    let release = esp.map(|e| e.wrapping_sub(0x20));
    if half(j, entry.wrapping_add(8))? != 0 {
        if byte(j, entry.wrapping_add(0x0d))? != 0xff {
            let_go(j, fpu, calls, entry, handle, release)?;
        } else {
            let mut i = 0u32;
            while (i as i32) < word(j, component.wrapping_add(0x8c))? as i32 {
                if i > WALK {
                    return Err(Fallback::Memory);
                }
                let item = word(j, component.wrapping_add(0x88))?.wrapping_add(i.wrapping_mul(0x48));
                if word(j, item.wrapping_add(8))? == handle {
                    let_go(j, fpu, calls, entry, handle, release)?;
                    put_word(j, item.wrapping_add(8), u32::MAX)?;
                }
                i += 1;
            }
            let mut i = 0u32;
            while (i as i32) < word(j, component.wrapping_add(0x80))? as i32 {
                if i > WALK {
                    return Err(Fallback::Memory);
                }
                let record = word(j, component.wrapping_add(0x7c))?.wrapping_add(i.wrapping_mul(0xc));
                if word(j, record.wrapping_add(4))? == handle {
                    hold::run_hold(j, fpu, calls, entry, handle, esp.map(|e| e.wrapping_sub(0x2c)))?;
                    let held = half(j, entry.wrapping_add(8))?;
                    put_half(j, entry.wrapping_add(8), held.wrapping_sub(1))?;
                    let record = word(j, component.wrapping_add(0x7c))?.wrapping_add(i.wrapping_mul(0xc));
                    put_word(j, record.wrapping_add(4), u32::MAX)?;
                }
                i += 1;
            }
        }
    }
    // 0x0022685d: out of the component's list.
    let list = datum(j, LISTS, word(j, component.wrapping_add(0x20))?, 0x40)?;
    let count = half(j, list.wrapping_add(2))? as i16 as i32;
    if count > 0 {
        let mut k = 0u32;
        loop {
            if word(j, list.wrapping_add(4).wrapping_add(4 * k))? == handle {
                let last = word(j, list.wrapping_add((count as u32).wrapping_mul(4)))?;
                put_word(j, list.wrapping_add(4 * k).wrapping_add(4), last)?;
                let n = half(j, list.wrapping_add(2))?;
                put_half(j, list.wrapping_add(2), n.wrapping_sub(1))?;
                break;
            }
            k += 1;
            if k as i32 >= half(j, list.wrapping_add(2))? as i16 as i32 {
                break;
            }
        }
    }
    let list_handle = word(j, component.wrapping_add(0x20))?;
    let list = datum(j, LISTS, list_handle, 0x40)?;
    if half(j, list.wrapping_add(2))? == 0 {
        super::datum::delete(j, word(j, LISTS)?, list_handle)?;
        put_word(j, component.wrapping_add(0x20), u32::MAX)?;
    }
    super::datum::delete(j, word(j, ACTIVITY)?, handle)
}

/// `0x001d5500`: make room for one more entry of `owner`'s. When its list
/// holds fifteen, release the last list entry whose distance is greater
/// than `threshold`; otherwise, with the pool full (`0x20` used), release
/// the rank list's tail when its distance is greater. True when the pool
/// has room and the list has fewer than fifteen.
///
/// Calling convention: `ecx` = `handle` (a body index, or `u32::MAX` for
/// none; a body whose flag bit 0 at `+0x45`, in `owner`'s bodies at
/// `+0x70`, is clear answers false at once), one stack argument `owner`
/// (a pointer: bodies at `+0x70`, list handle at `+0x20`; `ret 4`), `xmm0`
/// = `threshold`; `al` is the result. `eax` (preset to `-1` by the
/// callers, not read), `ecx`, `edx` and `xmm0..1` are scratch.
pub fn make_room(j: &mut Journal, fpu: Fpu, handle: u32, owner: u32, threshold: u32) -> Result<bool, Fallback> {
    make_room_in(j, fpu, &mut NoCalls, handle, owner, threshold, None)
}

/// [`make_room`] entered at `esp` (its return address there): its
/// [`release_entry_at`] is entered at `esp - 0x18`.
#[allow(clippy::too_many_arguments)]
pub fn make_room_at(j: &mut Journal, fpu: Fpu, calls: &mut dyn HoldCalls, handle: u32, owner: u32, threshold: u32, esp: u32) -> Result<bool, Fallback> {
    make_room_in(j, fpu, calls, handle, owner, threshold, Some(esp))
}

#[allow(clippy::too_many_arguments)]
fn make_room_in(j: &mut Journal, fpu: Fpu, calls: &mut dyn HoldCalls, handle: u32, owner: u32, threshold: u32, esp: Option<u32>) -> Result<bool, Fallback> {
    let release = esp.map(|e| e.wrapping_sub(0x18));
    masked(fpu)?;
    let mut e = Exact::new(fpu.mxcsr);
    let mut best = u32::MAX;
    if handle != u32::MAX {
        let bodies = word(j, owner.wrapping_add(0x70))?;
        let at = handle.wrapping_mul(0x60).wrapping_add(bodies);
        if byte(j, at.wrapping_add(0x45))? & 1 == 0 {
            return Ok(false);
        }
    }
    let list = word(j, owner.wrapping_add(0x20))?;
    let count_of = |j: &Journal, list: u32| -> Result<i32, Fallback> {
        let at = data_of(j, LISTS)?.wrapping_add((list & 0xffff) << 6);
        Ok(half(j, at.wrapping_add(2))? as i16 as i32)
    };
    if list != u32::MAX && count_of(j, list)? == 15 {
        let data = data_of(j, LISTS)?;
        let s = list & 0xffff;
        for i in 0..15u32 {
            let h = word(j, data.wrapping_add(((s << 4) + i) * 4).wrapping_add(4))?;
            let distance = word(j, data_of(j, ACTIVITY)?.wrapping_add((h & 0xffff).wrapping_mul(0xa0)).wrapping_add(4))?;
            if ja(comiss(&mut e, distance, threshold)) {
                best = i;
            }
        }
    }
    let by_list = if list != u32::MAX && count_of(j, list)? >= 15 {
        if best == u32::MAX {
            floats(&e)?;
            return Ok(false);
        }
        true
    } else {
        best != u32::MAX
    };
    if by_list {
        let data = data_of(j, LISTS)?;
        let victim = word(j, data.wrapping_add((((list & 0xffff) << 4).wrapping_add(best)).wrapping_mul(4)).wrapping_add(4))?;
        release_entry_in(j, fpu, calls, victim, release)?;
    } else {
        let header = word(j, ACTIVITY)?;
        if word(j, header.wrapping_add(0x3c))? == 0x20 {
            let tail = trim_rank_tail(j)?;
            if tail != u32::MAX {
                let pool = word(j, header.wrapping_add(0x44))?;
                let distance = word(j, pool.wrapping_add((tail & 0xffff).wrapping_mul(0xa0)).wrapping_add(4))?;
                if ja(comiss(&mut e, distance, threshold)) {
                    release_entry_in(j, fpu, calls, tail, release)?;
                    let last = word(j, RANK_LAST)? as i32;
                    put_word(j, RANK_LAST, if last > 0 { (last - 1) as u32 } else { u32::MAX })?;
                }
            }
        }
    }
    floats(&e)?;
    if word(j, word(j, ACTIVITY)?.wrapping_add(0x3c))? as i32 >= 0x20 {
        return Ok(false);
    }
    if list != u32::MAX && count_of(j, list)? >= 15 {
        return Ok(false);
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mem::Words;
    use std::collections::HashMap;

    struct Mem(HashMap<u32, u32>);

    impl Words for Mem {
        fn get(&self, addr: u32) -> Option<u32> {
            self.0.get(&addr).copied()
        }
    }

    const FPU: Fpu = Fpu { mxcsr: 0x1f80, control: 0x027f };

    fn mem(words: &[(u32, u32)]) -> Mem {
        Mem(words.iter().copied().collect())
    }

    #[test]
    fn flags_follow_the_guest_branches() {
        // `ja`: neither CF nor ZF; `jnp` after the `lahf; test`: ordered equal only.
        assert!(ja(0) && !ja(1) && !ja(0x40) && !ja(0x45));
        assert!(equal(0x40) && !equal(0x45) && !equal(0) && !equal(1));
    }

    #[test]
    fn an_unaligned_word_joins_two() {
        let m = mem(&[(0x100, 0x4433_2211), (0x104, 0x8877_6655)]);
        assert_eq!(word_at(&Journal::new(&m), 0x102), Ok(0x6655_4433));
        assert_eq!(word_at(&Journal::new(&m), 0x100), Ok(0x4433_2211));
        assert_eq!(word_at(&Journal::new(&m), 0x106), Err(Fallback::Memory));
    }

    #[test]
    fn the_rank_tail_drops_unset_slots() {
        let one = 0x8001_0003u32;
        let m = mem(&[(RANK_LAST, 2), (RANKS + 8, u32::MAX), (RANKS + 4, u32::MAX), (RANKS, one)]);
        let mut j = Journal::new(&m);
        // The first slot read is unset: the guest keeps its `-1` while it walks down.
        assert_eq!(trim_rank_tail(&mut j), Ok(u32::MAX));
        assert_eq!(j.get(RANK_LAST), Some(0));
        let m = mem(&[(RANK_LAST, 0), (RANKS, one)]);
        let mut j = Journal::new(&m);
        assert_eq!(trim_rank_tail(&mut j), Ok(one));
        assert_eq!(j.get(RANK_LAST), Some(0));
        let m = mem(&[(RANK_LAST, u32::MAX)]);
        assert_eq!(trim_rank_tail(&mut Journal::new(&m)), Ok(u32::MAX));
    }

    #[test]
    fn a_vector_is_scaled_to_length_one() {
        let m = mem(&[
            (ONE, 1.0f32.to_bits()),
            (EPSILON, 1e-4f32.to_bits()),
            (0x200, 3.0f32.to_bits()),
            (0x204, 0),
            (0x208, 4.0f32.to_bits()),
        ]);
        let mut j = Journal::new(&m);
        normalize(&mut j, FPU, 0x200, 0x300).unwrap();
        assert_eq!(f32::from_bits(j.get(0x200).unwrap()), 0.6);
        assert_eq!(f32::from_bits(j.get(0x208).unwrap()), 0.8);
    }

    #[test]
    fn a_short_vector_takes_the_default() {
        let m = mem(&[
            (ONE, 1.0f32.to_bits()),
            (EPSILON, 1e-4f32.to_bits()),
            (0x200, 0),
            (0x204, 0),
            (0x208, 0),
            (0x300, 7),
            (0x304, 8),
            (0x308, 9),
        ]);
        let mut j = Journal::new(&m);
        normalize(&mut j, FPU, 0x200, 0x300).unwrap();
        assert_eq!((j.get(0x200), j.get(0x204), j.get(0x208)), (Some(7), Some(8), Some(9)));
    }

    #[test]
    fn no_players_leaves_the_far_distance() {
        let far = 1.0e6f32.to_bits();
        let m = mem(&[(FAR, far), (PLAYERS, 0x400), (0x438, 0), (0x448, 0x500)]);
        assert_eq!(nearest_player_distance(&Journal::new(&m), FPU, 0x600, 0), Ok(far));
    }

    #[test]
    fn a_kind_past_the_jump_table_is_a_memory_fallback() {
        let far = 1.0e6f32.to_bits();
        // One player, slot 0, a view at the first view block.
        let mut words = vec![
            (FAR, far),
            (PLAYERS, 0x400),
            (0x438, 1),
            (0x448, 0x500),
            (0x424, 0x40),
            (0x444, 0x600),
            (0x500, 1),
            (0x628, 0),
            (VIEW, 0),
        ];
        for k in 0..3 {
            words.push((VIEWS + 0xb8 + 4 * k, 2.0f32.to_bits()));
            words.push((0x700 + 4 * k, 1.0f32.to_bits()));
        }
        let m = mem(&words);
        assert_eq!(nearest_player_distance(&Journal::new(&m), FPU, 0x700, 3), Ok(3.0f32.to_bits()));
        assert_eq!(nearest_player_distance(&Journal::new(&m), FPU, 0x700, 4), Err(Fallback::Memory));
    }

    #[test]
    fn an_unmasked_float_state_declines() {
        let m = mem(&[]);
        let bad = Fpu { mxcsr: 0x1f00, control: 0x027f };
        assert_eq!(nearest_player_distance(&Journal::new(&m), bad, 0, 0), Err(Fallback::Float));
        assert_eq!(first_is_faster(&Journal::new(&m), bad, 0, 0), Err(Fallback::Float));
    }
}
