//! The object getters and node-mask leaves (docs/engine/sim-objects/object-update.md,
//! "The `bd090` leaves"): the node matrix address `b8bd0`, the animation
//! and attachment tests `bf5a0`, `bfc90` and `b6780`, the node-mask
//! operations `bff10`, `bfe80`, `bfed0` and `bfe20`, and the typed lookup
//! `badc0`. None calls guest code or makes a float instruction, so each is
//! a plain function over guest memory (`Mem`/`MemMut`).
//!
//! Each reads and writes what retail does, in retail's order and width,
//! including the stores below the entry `esp` of the registers it pushes
//! (`bfed0`'s `ebx` and `edi`, `badc0`'s `esi` and `edi`), and answers the
//! `eax` retail returns with, upper bytes included where retail sets only
//! `al`. What retail leaves in `ecx`, `edx` and the flags is not
//! answered: a typed entry returns `eax` only.
//!
//! | Kernel | Retail | In | `eax` out |
//! |---|---|---|---|
//! | [`node_matrix`] | `b8bd0` | object, `[esp+4]` node (i16) | body + body word `+116` + node * `0x34` |
//! | [`has_animation`] | `bf5a0` | object | the body with `al` 1 when body word `+12a` is not `ffff` |
//! | [`attached`] | `bfc90` | object, entry `eax` | entry `eax` with `al` 1 when not none and body byte `+b3` is not 0 |
//! | [`mask_empty`] | `bff10` | mask | word `+1c` with `al` 1 when all eight words are 0 |
//! | [`mask_invert`] | `bfe80` | mask | (entry `eax`) |
//! | [`mask_trim`] | `bfed0` | bit count, mask | the partial word's mask |
//! | [`mask_set`] | `bfe20` | word, `cl` bit, `dl` set | (entry `eax`) |
//! | [`animation_valid`] | `b6780` | record | 1 when `+68`, `+0` and word `+6` are all not none |
//! | [`get_typed`] | `badc0` | object, `[esp+4]` type bits | the body of a live handle whose type bit is set, else 0 |

use guest_layout::{DatumArray, Fault, Mem, MemMut, Off};

const NONE: u32 = u32::MAX;

fn r8<M: Mem + ?Sized>(m: &M, at: u32) -> Result<u8, Fault> {
    Off::<u8>::new(0).read(m, at)
}

fn r16<M: Mem + ?Sized>(m: &M, at: u32) -> Result<u16, Fault> {
    Off::<u16>::new(0).read(m, at)
}

fn r32<M: Mem + ?Sized>(m: &M, at: u32) -> Result<u32, Fault> {
    Off::<u32>::new(0).read(m, at)
}

fn w32<M: MemMut + ?Sized>(m: &mut M, at: u32, v: u32) -> Result<(), Fault> {
    Off::<u32>::new(0).write(m, at, v)
}

/// `[4e0300]`: the objects datum array's header.
fn array<M: Mem + ?Sized>(m: &M) -> Result<u32, Fault> {
    r32(m, guest_layout::global::OBJECTS.base)
}

/// `mov r,[4e0300]; mov r,[r+44]; and h,ffff; lea h,[h*3]; mov r,[r+h*4+8]`:
/// the body of a handle, the header stride hard-coded at `0xc`.
fn body<M: Mem + ?Sized>(m: &M, handle: u32) -> Result<u32, Fault> {
    let data = DatumArray::DATA.read(m, array(m)?)?;
    r32(m, data.wrapping_add((handle & 0xffff) * 12).wrapping_add(8))
}

/// `b8bd0 (object: eax, node: [esp+4]) -> eax`; `ret 4`. The node is read
/// as a signed word from the stack, after the body and before the body's
/// node block offset (word `+116`).
pub fn node_matrix<M: Mem + ?Sized>(m: &M, object: u32, esp: u32) -> Result<u32, Fault> {
    let body = body(m, object)?;
    let node = r16(m, esp.wrapping_add(4))? as i16 as i32 as u32;
    let block = r16(m, body.wrapping_add(0x116))? as i16 as i32 as u32;
    Ok(node.wrapping_mul(0x34).wrapping_add(block.wrapping_add(body)))
}

/// `bf5a0 (object: eax) -> al`; `ret`. `mov al,cl` keeps the body's upper
/// bytes in `eax`.
pub fn has_animation<M: Mem + ?Sized>(m: &M, object: u32) -> Result<u32, Fault> {
    let body = body(m, object)?;
    let set = u32::from(r16(m, body.wrapping_add(0x12a))? != 0xffff);
    Ok((body & !0xff) | set)
}

/// `bfc90 (object: ecx) -> al`; `ret`. Only `al` is written: `eax` is the
/// caller's above it.
pub fn attached<M: Mem + ?Sized>(m: &M, object: u32, eax: u32) -> Result<u32, Fault> {
    let eax = eax & !0xff;
    if object == NONE {
        return Ok(eax);
    }
    let body = body(m, object)?;
    Ok(eax | u32::from(r8(m, body.wrapping_add(0xb3))? != 0))
}

/// `bff10 (mask: ecx) -> al`; `ret`. The words are read from the last
/// (`+1c`) down; `al` replaces the low byte of the last word's load.
pub fn mask_empty<M: Mem + ?Sized>(m: &M, mask: u32) -> Result<u32, Fault> {
    let last = r32(m, mask.wrapping_add(0x1c))?;
    let mut all = last == 0;
    for off in [0x18, 0x14, 0x10, 0x0c, 0x08, 0x04, 0x00] {
        all &= r32(m, mask.wrapping_add(off))? == 0;
    }
    Ok((last & !0xff) | u32::from(all))
}

/// `bfe80 (mask: eax)`; `ret`. Inverts the eight words; the last is stored
/// twice, inverted and then masked to its low byte. Retail loads one word
/// ahead of each store.
pub fn mask_invert<M: MemMut + ?Sized>(m: &mut M, mask: u32) -> Result<(), Fault> {
    let at = |off: u32| mask.wrapping_add(off);
    let mut ahead = r32(m, at(0))?;
    for off in (0..0x1c).step_by(4) {
        let next = r32(m, at(off + 4))?;
        w32(m, at(off), !ahead)?;
        ahead = next;
    }
    let last = !ahead;
    w32(m, at(0x1c), last)?;
    w32(m, at(0x1c), last & 0xff)
}

/// What `bfed0` pushes: its entry `esp` and the caller's `ebx` and `edi`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrimStack {
    pub esp: u32,
    pub ebx: u32,
    pub edi: u32,
}

/// `bfed0 (count: eax, mask: esi) -> eax`; `ret`. With `last` the index of
/// the word holding bit `count - 1` (`(count + 1f) sar 5 - 1`), clears the
/// words after it (`rep stosd`, `edi` pushed around it) when there are any
/// (a signed `last + 1 < 8`), then ands word `last` with the partial word's
/// mask (all ones when `count` is a multiple of 32; for 0 that is word -1,
/// written back unchanged, as retail does). `eax` is the mask.
pub fn mask_trim<M: MemMut + ?Sized>(m: &mut M, count: u32, mask: u32, s: TrimStack) -> Result<u32, Fault> {
    w32(m, s.esp.wrapping_sub(4), s.ebx)?;
    let last = ((count.wrapping_add(0x1f) as i32) >> 5).wrapping_sub(1) as u32;
    let next = last.wrapping_add(1);
    if (next as i32) < 8 {
        if (next as i32) < 0 {
            // A negative bit count: retail's `rep stosd` runs on past the
            // mask until it faults.
            logging::gap!((), "node mask trim bfed0: bit count {count:#x} is negative");
        }
        w32(m, s.esp.wrapping_sub(8), s.edi)?;
        let mut at = mask.wrapping_add(next.wrapping_mul(4));
        for _ in 0..8u32.wrapping_sub(next) {
            w32(m, at, 0)?;
            at = at.wrapping_add(4);
        }
    }
    let low = count & 0x1f;
    let keep = if low != 0 { NONE >> (0x20 - low) } else { NONE };
    let at = mask.wrapping_add(last.wrapping_mul(4));
    let v = r32(m, at)? & keep;
    w32(m, at, v)?;
    Ok(keep)
}

/// `bfe20 (word: eax, bit: cl, set: dl)`; `ret`. `shl` takes the bit mod 32.
pub fn mask_set<M: MemMut + ?Sized>(m: &mut M, word: u32, bit: u8, set: bool) -> Result<(), Fault> {
    let b = 1u32 << (bit & 31);
    let v = r32(m, word)?;
    w32(m, word, if set { v | b } else { v & !b })
}

/// `b6780 (record: eax) -> eax`; `ret`. Dword `+68`, dword `+0` and word
/// `+6` are read in that order, each only when the one before is not none.
pub fn animation_valid<M: Mem + ?Sized>(m: &M, record: u32) -> Result<bool, Fault> {
    if r32(m, record.wrapping_add(0x68))? == NONE || r32(m, record)? == NONE {
        return Ok(false);
    }
    Ok(r16(m, record.wrapping_add(6))? != 0xffff)
}

/// What `badc0` pushes: its entry `esp` and the caller's `esi` and `edi`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TypedStack {
    pub esp: u32,
    pub esi: u32,
    pub edi: u32,
}

/// `badc0 (object: eax, types: [esp+4]) -> eax`; `ret 4`. The datum is
/// found when the handle is not none, its index is below the high-water
/// mark `+38` (a signed compare), and its salt word (at the pool's element
/// size `+24` times the index past `+44`) is not 0 and equals the handle's
/// high half. Its body (`+8`) is answered when bit `[datum+3]` of the type
/// bits is set; the type bits are read only for a found datum.
pub fn get_typed<M: MemMut + ?Sized>(m: &mut M, handle: u32, s: TypedStack) -> Result<u32, Fault> {
    w32(m, s.esp.wrapping_sub(4), s.esi)?;
    w32(m, s.esp.wrapping_sub(8), s.edi)?;
    let datum = find(m, handle)?;
    if datum == 0 {
        return Ok(0);
    }
    let kind = r8(m, datum.wrapping_add(3))?;
    if r32(m, s.esp.wrapping_add(4))? & (1u32 << (kind & 31)) == 0 {
        return Ok(0);
    }
    r32(m, datum.wrapping_add(8))
}

/// `badc0`'s datum, 0 when not found (retail's `edi`).
fn find<M: Mem + ?Sized>(m: &M, handle: u32) -> Result<u32, Fault> {
    if handle == NONE {
        return Ok(0);
    }
    let array = array(m)?;
    let index = handle & 0xffff;
    if (index as i32) >= (r32(m, array.wrapping_add(DatumArray::HIGH_WATER.offset))? as i32) {
        return Ok(0);
    }
    let size = r32(m, array.wrapping_add(DatumArray::ELEMENT_SIZE.offset))?;
    let datum = size.wrapping_mul(index).wrapping_add(r32(m, array.wrapping_add(DatumArray::DATA.offset))?);
    let salt = r16(m, datum)?;
    if salt == 0 || i32::from(salt as i16) != (handle as i32) >> 16 {
        return Ok(0);
    }
    Ok(datum)
}

#[cfg(test)]
mod tests;
