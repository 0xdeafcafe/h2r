//! A physics component's contact array (docs/engine/sim-havok/havok-convex.md, "Halo's
//! contact callback"): the array at `component+0x88` (count `+0x8c`,
//! capacity `+0x90`) of `0x48`-byte contacts, with the code that appends
//! to it, removes from it and answers for it.
//!
//! | Guest | Here | What |
//! |---|---|---|
//! | `0x001d0400` | [`add_contact`] | append (evicting the nearest contact at `0x1c`), fill, respond |
//! | `0x001cf400` | [`fill_entry`] | the entry's fields |
//! | `0x001d06c0` | [`remove_contact`] | release the hold, close the gap, respond |
//! | `0x001d87b0` | [`contact_response`] | the summed shape offsets, the response direction, the entry's `0x2003` property |
//! | `0x001cf300`, `0x001cf280` | [`property_2002`], [`property_2001`] | a props array's value for a key, or `0` |
//! | `0x003123a0`, `0x00312530`, `0x001cf3b0` | [`property_remove`], [`property_add`], [`property_set_2003`] | the props array's remove, add-if-absent and replace |
//! | `0x00181db0` | [`animated_offset`] | a shape's offset from its animation |
//! | `0x000355e0` | [`function_channel`] | the animation channel's two values |
//! | `0x0013b390` | [`function_value`] | one function's value at `(x, y)` |
//!
//! A props array is the object's `+0x30` data pointer, `+0x34` count and
//! `+0x38` capacity: eight-byte `(key, value)` pairs.
//!
//! Each function states the guest's calling convention and what a caller
//! may rely on; the stack is not modelled, so a stack slot the guest
//! fills for its caller (an out pointer) is a returned value here.
//!
//! [`function_value`] ports every function type: the ramp table
//! `0x0017ca10` ([`sine_ramp`]), the cycle table `0x0017c900` ([`cycle`])
//! and `_CIfmod` with them, the cubic, and the two that call `pow`
//! (`0x00372d48`, [`ci_pow`]). A `pow` step the port does not reproduce
//! (the CRT's error paths) is [`Fallback::Virtual`] with [`POW`], noted
//! once as a named gap.
use super::*;
use super::activity_hold::{Calls as HoldCalls, NoCalls};
use crate::fp::{Arith, Exact};
use crate::jacobian::Fx;
use crate::solver::{finite, load};
use x87::{Cmp, F80, Mode};

/// The component's contact array: data (`+0x88`), count (`+0x8c`), and
/// the capacity word (`+0x90`).
pub mod component {
    pub const ARRAY: u32 = 0x88;
    pub const COUNT: u32 = 0x8c;
    /// The component's handle (`+0x08`), whose object header gives the type.
    pub const OBJECT: u32 = 0x08;
    /// The flags word (`+0x04`); bit 18 halves the response's push.
    pub const FLAGS: u32 = 0x04;
    /// The response table (`+0x70`): `0x60`-byte records, one per index.
    pub const RESPONSES: u32 = 0x70;
}

/// A contact (`0x48` bytes).
pub mod contact {
    pub const BYTES: u32 = 0x48;
    pub const FIELD_0: u32 = 0x00;
    pub const HANDLE: u32 = 0x04;
    /// The activity entry's handle, `-1` for none.
    pub const HOLD: u32 = 0x08;
    pub const FIELD_C: u32 = 0x0c;
    pub const HALF_10: u32 = 0x10;
    pub const HALF_12: u32 = 0x12;
    pub const KEY_2001: u32 = 0x14;
    pub const BODY: u32 = 0x18;
    /// The entry's shape offset (`+0x28`, three floats) and the distance
    /// that makes eviction pick it (`+0x30` is read as a float).
    pub const OFFSET: u32 = 0x28;
    pub const DISTANCE: u32 = 0x30;
    pub const DIRECTION: u32 = 0x30;
    pub const PROPS: u32 = 0x40;
    pub const FLAGS: u32 = 0x44;
    pub const INDEX: u32 = 0x45;
    pub const BYTE_46: u32 = 0x46;
}

/// The props array's keys.
pub const KEY_2001: u32 = 0x2001;
pub const KEY_2002: u32 = 0x2002;
pub const KEY_2003: u32 = 0x2003;

/// Eviction starts at `[0x0044aed4]` and picks the contact below it.
const EVICT_START: u32 = 0x0044_aed4;
/// Contacts the array holds before an append evicts one.
pub const CAPACITY: i32 = 0x1c;
/// The `+0x20` flag: the contact answers through [`contact_response`].
pub const RESPOND: u8 = 0x20;
/// `[0x0051e9cc]`: the table `0x001cf400` maps a handle's low half through.
const BODY_TABLE: u32 = 0x0051_e9cc;
/// The pointers to the zero and the fallback `(x, y, z)` constants.
const ZERO_VECTOR: u32 = 0x0046_87a4;
const UNIT_VECTOR: u32 = 0x0046_87b0;
/// `[0x004e0340]`, `+0x2c`: the shape table, eight-byte records whose word at
/// `+6` identifies the shape.
const SHAPES: u32 = 0x004e_0340;
/// `[0x004e0348]`: the animated-shape table (`+0x10`: `0x14`-byte records,
/// `+0xb4` count, `+0xb8`: `0x18`-byte offset matrices).
const ANIMATED: u32 = 0x004e_0348;
/// `[0x004e3b44]`: the function table, `0x10`-byte records.
const FUNCTIONS: u32 = 0x004e_3b44;
const ONE: u32 = 0x0045_dbc0;
const TINY: u32 = 0x0045_dbdc;
const THRESHOLD: u32 = 0x0045_dc20;
const SCALE_OFF: u32 = 0x0045_dbf4;
const ZERO: u32 = 0;

fn fallback_grow(r: Option<u32>) -> Result<u32, Fallback> {
    r.ok_or(Fallback::Memory)
}

/// A float state: SSE under the MXCSR and the x87 under the control
/// word. Retail runs with every exception masked; anything else declines.
struct Flt {
    e: Exact,
    x: Fx,
}

impl Flt {
    fn new(fpu: Fpu) -> Result<Self, Fallback> {
        if !fpu.masked() {
            return Err(Fallback::Float);
        }
        Ok(Self { e: Exact::new(fpu.mxcsr), x: Fx { mode: Mode::from_cw(fpu.control) } })
    }

    fn add(&mut self, a: u32, b: u32) -> u32 {
        self.e.add(a, b)
    }
    fn sub(&mut self, a: u32, b: u32) -> u32 {
        self.e.sub(a, b)
    }
    fn mul(&mut self, a: u32, b: u32) -> u32 {
        self.e.mul(a, b)
    }
    fn div(&mut self, a: u32, b: u32) -> u32 {
        self.e.div(a, b)
    }

    /// `comiss a, b` then `ja`: `a` above `b`, neither a NaN.
    fn gt(&mut self, a: u32, b: u32) -> bool {
        match simd::comiss(&mut self.e.mxcsr, a, b) {
            Ok(flags) => flags & 0x41 == 0,
            Err(simd::Xm) => {
                self.e.trapped = true;
                false
            }
        }
    }

    /// `ucomiss a, b; lahf; test ah, 0x44; jnp`: taken when the compare
    /// leaves exactly one of ZF and PF set (equal).
    fn equal(&mut self, a: u32, b: u32) -> bool {
        match simd::ucomiss(&mut self.e.mxcsr, a, b) {
            Ok(flags) => (flags & 0x44).count_ones() & 1 == 1,
            Err(simd::Xm) => {
                self.e.trapped = true;
                false
            }
        }
    }

    /// `cvtsi2ss`: the int as a float.
    fn int(&mut self, n: u32) -> u32 {
        match simd::cvtsi2ss(&mut self.e.mxcsr, 0, n) {
            Ok(v) => v as u32,
            Err(simd::Xm) => {
                self.e.trapped = true;
                0
            }
        }
    }

    /// `[0, 1]` as the guest's `comiss`/`ja` ladders clamp: below zero is
    /// zero, above one is one, anything else (a NaN too) is kept.
    fn clamp(&mut self, v: u32, one: u32) -> u32 {
        if self.gt(ZERO, v) {
            ZERO
        } else if self.gt(v, one) {
            one
        } else {
            v
        }
    }

    fn done(&self) -> Result<(), Fallback> {
        if self.e.trapped { Err(Fallback::Float) } else { Ok(()) }
    }

    fn fmul(&self, a: F80, b: F80) -> F80 {
        self.x.mul(a, b)
    }
    fn fadd(&self, a: F80, b: F80) -> F80 {
        self.x.add(a, b)
    }
    fn fsqrt(&self, a: F80) -> F80 {
        x87::sqrt(a, self.x.mode).0
    }
    /// `fst dword`.
    fn fst(&self, a: F80) -> u32 {
        self.x.st(a)
    }
    /// `fld dword`: a finite float.
    fn fld(bits: u32) -> Result<F80, Fallback> {
        if finite(bits) { Ok(load(bits)) } else { Err(Fallback::Float) }
    }
    /// `fld [tiny]; fcomip st, st(1)` with `|len|` in `st(1)`; `ja`.
    fn tiny(&self, j: &Journal, len: F80) -> Result<bool, Fallback> {
        let c = Self::fld(word(j, TINY)?)?;
        Ok(x87::compare(c, len.abs(), false).0 == Cmp::Greater)
    }
}

fn vec3(j: &Journal, at: u32) -> Result<[u32; 3], Fallback> {
    Ok([word(j, at)?, word(j, at.wrapping_add(4))?, word(j, at.wrapping_add(8))?])
}

/// `0x001cf300`/`0x001cf280`'s loop: `ecx` is the object, the value of
/// the first pair with `key` or `0`. Eax is the value; ecx and edx are
/// clobbered, esi is kept.
fn property(j: &Journal, props: u32, key: u32) -> Result<u32, Fallback> {
    let count = word(j, props.wrapping_add(0x34))? as i32;
    if count <= 0 {
        return Ok(0);
    }
    let data = word(j, props.wrapping_add(0x30))?;
    let mut i: i32 = 0;
    loop {
        let at = data.wrapping_add((i as u32).wrapping_mul(8));
        if word(j, at)? == key {
            return word(j, at.wrapping_add(4));
        }
        i += 1;
        if i >= count {
            return Ok(0);
        }
    }
}

/// `0x001cf300`, thiscall: `ecx` the object whose props array (`+0x30`,
/// count `+0x34`) is searched for key `0x2002`. Returns the value, `0`
/// when there is none. Clobbers ecx and edx; esi is kept.
pub fn property_2002(j: &Journal, object: u32) -> Result<u32, Fallback> {
    property(j, object, KEY_2002)
}

/// `0x001cf280`: as [`property_2002`] for key `0x2001`.
pub fn property_2001(j: &Journal, object: u32) -> Result<u32, Fallback> {
    property(j, object, KEY_2001)
}

/// Whether the props array has `key` (the scan `0x001cf3b0` and
/// `0x001d87b0` make before their remove).
fn has_key(j: &Journal, props: u32, key: u32) -> Result<bool, Fallback> {
    let count = word(j, props.wrapping_add(0x34))? as i32;
    if count <= 0 {
        return Ok(false);
    }
    let data = word(j, props.wrapping_add(0x30))?;
    for i in 0..count {
        if word(j, data.wrapping_add((i as u32).wrapping_mul(8)))? == key {
            return Ok(true);
        }
    }
    Ok(false)
}

/// `0x003123a0`, thiscall on the props array (`ecx`), stdcall `(out,
/// key)`, `ret 8`: removes the first pair with `key`, the later pairs
/// moved down one, and returns its value (the guest stores it at `*out`;
/// `0` when there is no such pair). Esi, edi, ebx and ebp are kept; eax,
/// ecx and edx are clobbered.
pub fn property_remove(j: &mut Journal, props: u32, key: u32) -> Result<u32, Fallback> {
    let count = word(j, props.wrapping_add(0x34))? as i32;
    if count <= 0 {
        return Ok(0);
    }
    let data = word(j, props.wrapping_add(0x30))?;
    let mut found = None;
    for i in 0..count {
        if word(j, data.wrapping_add((i as u32).wrapping_mul(8)))? == key {
            found = Some(i);
            break;
        }
    }
    let Some(at) = found else { return Ok(0) };
    let count = word(j, props.wrapping_add(0x34))? as i32;
    let slot = data.wrapping_add((at as u32).wrapping_mul(8));
    let _key = word(j, slot)?;
    let value = word(j, slot.wrapping_add(4))?;
    let last = count.wrapping_sub(1);
    put_word(j, props.wrapping_add(0x34), last as u32)?;
    let mut i = at;
    if i < last {
        loop {
            let data = word(j, props.wrapping_add(0x30))?;
            let to = data.wrapping_add((i as u32).wrapping_mul(8));
            let key = word(j, to.wrapping_add(8))?;
            put_word(j, to, key)?;
            let value = word(j, to.wrapping_add(0xc))?;
            put_word(j, to.wrapping_add(4), value)?;
            let n = word(j, props.wrapping_add(0x34))? as i32;
            i += 1;
            if i >= n {
                break;
            }
        }
    }
    Ok(value)
}

/// `0x00312530`, thiscall on the props array (`ecx`), stdcall `(key,
/// value)`, `ret 8`: appends the pair unless the key is present, growing
/// the array (`0x002d91d0`, eight-byte pairs) when it is full. Esi, edi,
/// ebx and ebp are kept; eax, ecx and edx are clobbered.
pub fn property_add(j: &mut Journal, props: u32, key: u32, value: u32) -> Result<(), Fallback> {
    if has_key(j, props, key)? {
        return Ok(());
    }
    let array = props.wrapping_add(0x30);
    let capacity = word(j, props.wrapping_add(0x38))? & 0x7fff_ffff;
    let count = word(j, array.wrapping_add(4))?;
    if count == capacity {
        fallback_grow(crate::array::expand(j, array, 8))?;
    }
    let count = word(j, array.wrapping_add(4))?;
    let data = word(j, array)?;
    let at = data.wrapping_add(count.wrapping_mul(8));
    put_word(j, at, key)?;
    put_word(j, at.wrapping_add(4), value)?;
    let count = word(j, array.wrapping_add(4))?;
    put_word(j, array.wrapping_add(4), count.wrapping_add(1))
}

/// `0x001cf3b0`, `esi` the props array, stdcall `(value)`, `ret 4`: the
/// pair with key `0x2003` replaced by `(0x2003, value)` (removed if
/// present, then added). Esi is kept; eax, ecx and edx are clobbered.
pub fn property_set_2003(j: &mut Journal, props: u32, value: u32) -> Result<(), Fallback> {
    if has_key(j, props, KEY_2003)? {
        property_remove(j, props, KEY_2003)?;
    }
    property_add(j, props, KEY_2003, value)
}

/// The arguments of [`fill_entry`], as `0x001cf400` takes them: `eax`,
/// `ecx`, `edx` and nine words on the stack (the first is `handle`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FillArgs {
    /// eax: the contact to fill.
    pub entry: u32,
    /// ecx: its half at `+0x00` (the low sixteen bits).
    pub field_0: u32,
    /// edx: its word at `+0x0c`.
    pub field_c: u32,
    /// Stack word 1: the handle, `+0x04`. `-1` means no body: `alt_body`.
    /// A handle whose top three bits are `3` or `4` maps its low half
    /// through the table at `[0x0051e9cc]`; any other has no body (`-1`).
    pub handle: u32,
    /// Stack word 2: the props object whose `0x2002` value is the byte
    /// at `+0x45`.
    pub props_a: u32,
    /// Stack word 3: the props object whose `0x2001` value is the word at
    /// `+0x14` and whose `0x2002` value is the byte at `+0x46`.
    pub props_b: u32,
    /// Stack word 4: the body when `handle` is `-1`.
    pub alt_body: u32,
    /// Stack word 5: the byte at `+0x44`.
    pub flags: u32,
    /// Stack word 6: the float at `+0x3c`.
    pub f3c: u32,
    /// Stack word 7: the float at `+0x40`.
    pub f40: u32,
    /// Stack word 8: the half at `+0x10`.
    pub half_10: u32,
    /// Stack word 9: the half at `+0x12`.
    pub half_12: u32,
}

/// `0x001cf400`: custom convention, `eax` the entry, `ecx` and `edx`
/// two fields, nine stack words (see [`FillArgs`]), `ret 0x24`. Fills
/// the contact's fields in the guest's order; the float at `+0x38` is
/// zeroed and the props lookups use `0x2001` and `0x2002`. Returns eax,
/// the entry. Ebx, ebp, esi and edi are kept; ecx and edx are clobbered.
pub fn fill_entry(j: &mut Journal, a: &FillArgs) -> Result<u32, Fallback> {
    let e = a.entry;
    put_word(j, e.wrapping_add(contact::FIELD_C), a.field_c)?;
    put_half(j, e.wrapping_add(contact::FIELD_0), a.field_0 as u16)?;
    put_half(j, e.wrapping_add(contact::HALF_12), a.half_12 as u16)?;
    put_word(j, e.wrapping_add(contact::HANDLE), a.handle)?;
    put_word(j, e.wrapping_add(contact::HOLD), u32::MAX)?;
    put_half(j, e.wrapping_add(contact::HALF_10), a.half_10 as u16)?;
    let k2001 = property(j, a.props_b, KEY_2001)?;
    put_word(j, e.wrapping_add(contact::KEY_2001), k2001)?;
    let body = if a.handle == u32::MAX {
        a.alt_body
    } else {
        let kind = a.handle >> 29;
        let mut body = u32::MAX;
        if kind == 3 || kind == 4 {
            let table = word(j, BODY_TABLE)?;
            body = word(j, table.wrapping_add((a.handle & 0xffff).wrapping_mul(4)))?;
        }
        body
    };
    put_word(j, e.wrapping_add(contact::OFFSET + 0x10), 0)?;
    put_word(j, e.wrapping_add(contact::BODY), body)?;
    put_word(j, e.wrapping_add(0x3c), a.f3c)?;
    put_byte(j, e.wrapping_add(contact::FLAGS), a.flags as u8)?;
    put_word(j, e.wrapping_add(0x40), a.f40)?;
    let index = property(j, a.props_a, KEY_2002)?;
    put_byte(j, e.wrapping_add(contact::INDEX), index as u8)?;
    let tail = property(j, a.props_b, KEY_2002)?;
    put_byte(j, e.wrapping_add(contact::BYTE_46), tail as u8)?;
    Ok(e)
}

/// The arguments of [`add_contact`], as `0x001d0400` takes them: thirteen
/// stack words, `ret 0x34`. The third is unused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AddArgs {
    /// Word 1: the component.
    pub component: u32,
    /// Word 2 (the fill's `ecx`): the half at `+0x00`.
    pub field_0: u32,
    /// Word 4 ([`FillArgs::handle`]).
    pub handle: u32,
    /// Word 5 (the fill's `edx`): the word at `+0x0c`.
    pub field_c: u32,
    /// Word 6 ([`FillArgs::alt_body`]).
    pub alt_body: u32,
    /// Word 7 ([`FillArgs::flags`]).
    pub flags: u32,
    /// Word 8 ([`FillArgs::props_a`]); its `0x2002` value indexes the
    /// response table when the new contact carries [`RESPOND`].
    pub props_a: u32,
    /// Word 9 ([`FillArgs::props_b`]).
    pub props_b: u32,
    /// Word 10 ([`FillArgs::f3c`]).
    pub f3c: u32,
    /// Word 11 ([`FillArgs::f40`]).
    pub f40: u32,
    /// Word 12 ([`FillArgs::half_10`]).
    pub half_10: u32,
    /// Word 13 ([`FillArgs::half_12`]).
    pub half_12: u32,
}

/// `0x001d0400`, stdcall, thirteen words (see [`AddArgs`]), `ret 0x34`:
/// appends a contact to the component's array. With `0x1c` or more
/// contacts it first evicts the one with the smallest float at `+0x30`
/// (below `[0x0044aed4]`) through [`remove_contact`], which only a
/// component whose object type is `0` does; any other is refused. The
/// array grows (`0x002d9160`, to the larger of twice the capacity and
/// the count wanted) when full. The new entry is filled by
/// [`fill_entry`]; if it carries [`RESPOND`] the response runs at the
/// `0x2002` value of `props_a`. Returns eax, the new index, or `-1`
/// when refused. Ebx, ebp, esi and edi are kept; ecx and edx are
/// clobbered.
pub fn add_contact(j: &mut Journal, fpu: Fpu, a: &AddArgs) -> Result<u32, Fallback> {
    add_contact_in(j, fpu, &mut NoCalls, a, None)
}

/// [`add_contact`] entered at `esp` (its return address there), its hold
/// calls out through `calls` ([`super::activity_hold::Calls`]): the
/// eviction's [`remove_contact`] is entered at `esp - 0x1c`.
pub fn add_contact_at(j: &mut Journal, fpu: Fpu, calls: &mut dyn HoldCalls, a: &AddArgs, esp: u32) -> Result<u32, Fallback> {
    add_contact_in(j, fpu, calls, a, Some(esp))
}

fn add_contact_in(j: &mut Journal, fpu: Fpu, calls: &mut dyn HoldCalls, a: &AddArgs, esp: Option<u32>) -> Result<u32, Fallback> {
    let c = a.component;
    let array = c.wrapping_add(component::ARRAY);
    let count = word(j, c.wrapping_add(component::COUNT))? as i32;
    if count >= CAPACITY {
        let handle = word(j, c.wrapping_add(component::OBJECT))?;
        let header = datum(j, OBJECT_HEADERS, handle, 12)?;
        let kind = byte(j, header.wrapping_add(3))?;
        if (1u32 << (kind & 31)) & 1 == 0 {
            return Ok(u32::MAX);
        }
        let mut f = Flt::new(fpu)?;
        let mut least = word(j, EVICT_START)?;
        let mut pick = u32::MAX;
        let data = word(j, array)?;
        for i in 0..count as u32 {
            let d = word(j, data.wrapping_add(i.wrapping_mul(contact::BYTES)).wrapping_add(contact::DISTANCE))?;
            if f.gt(least, d) {
                least = d;
                pick = i;
            }
        }
        f.done()?;
        if pick == u32::MAX {
            return Ok(u32::MAX);
        }
        remove_contact_in(j, fpu, calls, c, pick, esp.map(|e| e.wrapping_sub(0x1c)))?;
    }
    let index = word(j, c.wrapping_add(component::COUNT))?;
    let count = word(j, c.wrapping_add(component::COUNT))?;
    let want = count.wrapping_add(1);
    let capacity = word(j, array.wrapping_add(8))? & 0x7fff_ffff;
    if (capacity as i32) < (want as i32) {
        let twice = capacity.wrapping_add(capacity);
        let to = if (want as i32) >= (twice as i32) { want } else { twice };
        fallback_grow(crate::array::reserve(j, array, to, contact::BYTES))?;
    }
    let data = word(j, array)?;
    let entry = data.wrapping_add(count.wrapping_mul(contact::BYTES));
    put_word(j, array.wrapping_add(4), want)?;
    if entry != 0 {
        fill_entry(
            j,
            &FillArgs {
                entry,
                field_0: a.field_0,
                field_c: a.field_c,
                handle: a.handle,
                props_a: a.props_a,
                props_b: a.props_b,
                alt_body: a.alt_body,
                flags: a.flags,
                f3c: a.f3c,
                f40: a.f40,
                half_10: a.half_10,
                half_12: a.half_12,
            },
        )?;
    }
    let data = word(j, array)?;
    let flags = byte(j, data.wrapping_add(index.wrapping_mul(contact::BYTES)).wrapping_add(contact::FLAGS))?;
    if flags & RESPOND == 0 {
        return Ok(index);
    }
    let n = property(j, a.props_a, KEY_2002)?;
    let table = word(j, c.wrapping_add(component::RESPONSES))?;
    contact_response(j, fpu, table.wrapping_add(n.wrapping_mul(0x60)), n, c)?;
    Ok(index)
}

/// `0x001d06c0`, stdcall `(component, index)`, `ret 8`: removes the
/// contact at `index`. A contact with a hold (`+0x08` not `-1`)
/// releases its activity entry first (`0x002277b0`,
/// [`super::activity_hold::release_hold`]) and clears the handle; the
/// last contact is copied over the gap (`rep movsd`, `0x12` words) and
/// the count drops. A contact carrying [`RESPOND`] then answers through
/// [`contact_response`] at its own index byte (`+0x45`). Ebx, ebp, esi
/// and edi are kept; eax, ecx and edx are clobbered.
pub fn remove_contact(j: &mut Journal, fpu: Fpu, component: u32, index: u32) -> Result<(), Fallback> {
    remove_contact_in(j, fpu, &mut NoCalls, component, index, None)
}

/// [`remove_contact`] entered at `esp` (its return address there), the
/// hold's release ([`super::activity_hold::release_hold_at`]) entered at
/// `esp - 0x14` and calling out through `calls`.
pub fn remove_contact_at(j: &mut Journal, fpu: Fpu, calls: &mut dyn HoldCalls, component: u32, index: u32, esp: u32) -> Result<(), Fallback> {
    remove_contact_in(j, fpu, calls, component, index, Some(esp))
}

fn remove_contact_in(j: &mut Journal, fpu: Fpu, calls: &mut dyn HoldCalls, component: u32, index: u32, esp: Option<u32>) -> Result<(), Fallback> {
    let data = word(j, component.wrapping_add(component::ARRAY))?;
    let off = index.wrapping_mul(contact::BYTES);
    let entry = data.wrapping_add(off);
    let flags = byte(j, entry.wrapping_add(contact::FLAGS))?;
    let slot = byte(j, entry.wrapping_add(contact::INDEX))? as i8 as i32 as u32;
    let hold = word(j, entry.wrapping_add(contact::HOLD))?;
    let responds = flags >> 5 & 1 != 0;
    if hold != u32::MAX {
        let at = datum(j, ACTIVITY, hold, 0xa0)?;
        match esp {
            Some(esp) => super::activity_hold::release_hold_at(j, fpu, calls, at, hold, esp.wrapping_sub(0x14))?,
            None => super::activity_hold::release_hold(j, fpu, calls, at, hold)?,
        }
        put_word(j, entry.wrapping_add(contact::HOLD), u32::MAX)?;
    }
    let count = word(j, component.wrapping_add(component::COUNT))?;
    let data = word(j, component.wrapping_add(component::ARRAY))?;
    let count = count.wrapping_sub(1);
    put_word(j, component.wrapping_add(component::COUNT), count)?;
    let from = data.wrapping_add(count.wrapping_mul(contact::BYTES));
    let to = data.wrapping_add(off);
    for i in 0..0x12u32 {
        let v = word(j, from.wrapping_add(4 * i))?;
        put_word(j, to.wrapping_add(4 * i), v)?;
    }
    if responds {
        let table = word(j, component.wrapping_add(component::RESPONSES))?;
        contact_response(j, fpu, table.wrapping_add(slot.wrapping_mul(0x60)), slot, component)?;
    }
    Ok(())
}

/// The sum loop's accumulated `(x, y, z)` and the shape ids it took.
struct Gathered {
    sum: [u32; 3],
    ids: [u32; 3],
    n: u32,
}

/// `0x001d87b0`, stdcall `(contact, index, component)`, `ret 0x0c`: the
/// response for the contacts of `component` whose index byte is `index`.
/// `contact` is the `0x60`-byte record at `[component+0x70] + index *
/// 0x60`: its `+0x30` takes a direction (four floats, `w` zero), its
/// `+0x44` the state (`0`: no contact, `1`: pushing, `2`: held) and its
/// `+0x40` props array the `0x2003` property.
///
/// The contacts with the `0x20` flag and this index give up to three
/// distinct shapes (`[0x004e0340]+0x2c`, the word at `+6`) and the sum of
/// their offsets (`+0x28`). The sum is normalised unless it is tiny
/// (the x87 length against `[0x0045dbdc]`, the constant `[0x004687b0]`
/// when it is), contacts of this index without the flag whose
/// `+0x28` offset dotted with it exceeds `[0x0045dc20]` are counted, and
/// each shape's [`animated_offset`] added to a second sum (and its length
/// to a total). The record gets the normalised second sum scaled by the
/// total over the shape count (`1` or `[0x0045dbf4]` by bit 18 of
/// `[component+4]`). With no shapes it gets the zero direction and
/// state `0`. The `0x2003` property is replaced (state `2` with a count:
/// `0`; state `1`: `0` for bit 18, else the address of the direction).
/// No meaningful eax; ebx, ebp, esi and edi are kept.
pub fn contact_response(j: &mut Journal, fpu: Fpu, record: u32, index: u32, component: u32) -> Result<(), Fallback> {
    let mut f = Flt::new(fpu)?;
    let zero = word(j, ZERO_VECTOR)?;
    let zero = vec3(j, zero)?;
    let n = word(j, component.wrapping_add(component::COUNT))? as i32;
    let mut g = Gathered { sum: zero, ids: [0; 3], n: 0 };
    if n > 0 {
        gather(j, &mut f, component, index, n as u32, &mut g)?;
    }
    if g.n == 0 {
        let props = word(j, record.wrapping_add(contact::PROPS))?;
        property_set_2003(j, props, 0)?;
        put_vec(j, record.wrapping_add(contact::DIRECTION), 0)?;
        return put_byte(j, record.wrapping_add(contact::FLAGS), 0);
    }
    let [x, y, z] = g.sum;
    // The length on the x87, stored as a float, tested at full width.
    let (fx, fy, fz) = (Flt::fld(x)?, Flt::fld(y)?, Flt::fld(z)?);
    let z2 = f.fmul(fz, fz);
    let y2 = f.fmul(fy, fy);
    let sum = f.fadd(z2, y2);
    let x2 = f.fmul(fx, fx);
    let sum = f.fadd(sum, x2);
    let len = f.fsqrt(sum);
    let len32 = f.fst(len);
    let dir = if f.tiny(j, len)? {
        let p = word(j, UNIT_VECTOR)?;
        vec3(j, p)?
    } else {
        let one = word(j, ONE)?;
        let inv = f.div(one, len32);
        let dy = f.mul(y, inv);
        let dz = f.mul(z, inv);
        let dx = f.mul(inv, x);
        [dx, dy, dz]
    };
    let [dx, dy, dz] = dir;
    let threshold = word(j, THRESHOLD)?;
    let data = word(j, component.wrapping_add(component::ARRAY))?;
    let n = n as u32;
    let groups = n / 4;
    let mut hits = 0u32;
    for i in 0..n {
        let e = data.wrapping_add(i.wrapping_mul(contact::BYTES));
        if byte(j, e.wrapping_add(contact::INDEX))? as i8 as i32 as u32 != index {
            continue;
        }
        if byte(j, e.wrapping_add(contact::FLAGS))? & RESPOND != 0 {
            continue;
        }
        let m28 = word(j, e.wrapping_add(0x28))?;
        let m2c = word(j, e.wrapping_add(0x2c))?;
        let m30 = word(j, e.wrapping_add(0x30))?;
        // The unrolled body does the second of each four in the other
        // order; the remainder loop does them all in it.
        let dot = if i < 4 * groups && i % 4 != 1 {
            let t5 = f.mul(m2c, dy);
            let t4 = f.mul(m30, dz);
            let t4 = f.add(t4, t5);
            let t5 = f.mul(m28, dx);
            f.add(t4, t5)
        } else {
            let t5 = f.mul(m28, dx);
            let t4 = f.mul(m30, dz);
            let t4 = f.add(t4, t5);
            let t5 = f.mul(m2c, dy);
            f.add(t4, t5)
        };
        if f.gt(dot, threshold) {
            hits += 1;
        }
    }
    let zero = word(j, ZERO_VECTOR)?;
    let mut acc = vec3(j, zero)?;
    let mut total = ZERO;
    for i in 0..g.n as usize {
        let tmp = match animated_offset(j, fpu, g.ids[i])? {
            Some(v) => v,
            None => {
                let zero = word(j, ZERO_VECTOR)?;
                vec3(j, zero)?
            }
        };
        let [tx, ty, tz] = tmp;
        let z2 = f.fmul(Flt::fld(tz)?, Flt::fld(tz)?);
        acc[0] = f.add(tx, acc[0]);
        let y2 = f.fmul(Flt::fld(ty)?, Flt::fld(ty)?);
        acc[1] = f.add(ty, acc[1]);
        let s = f.fadd(z2, y2);
        acc[2] = f.add(tz, acc[2]);
        let x2 = f.fmul(Flt::fld(tx)?, Flt::fld(tx)?);
        let s = f.fadd(s, x2);
        let s = f.fsqrt(s);
        let s = f.fadd(s, Flt::fld(total)?);
        total = f.fst(s);
    }
    let [ax, ay, az] = acc;
    let (fax, fay, faz) = (Flt::fld(ax)?, Flt::fld(ay)?, Flt::fld(az)?);
    let z2 = f.fmul(faz, faz);
    let y2 = f.fmul(fay, fay);
    let sum = f.fadd(z2, y2);
    let x2 = f.fmul(fax, fax);
    let sum = f.fadd(sum, x2);
    let len = f.fsqrt(sum);
    let len32 = f.fst(len);
    let [nx, ny, nz] = if f.tiny(j, len)? {
        [ax, ay, az]
    } else {
        let one = word(j, ONE)?;
        let inv = f.div(one, len32);
        let nx = f.mul(inv, ax);
        let ny = f.mul(ay, inv);
        let nz = f.mul(az, inv);
        [nx, ny, nz]
    };
    let flags = word(j, component.wrapping_add(component::FLAGS))?;
    let scale = if flags >> 18 & 1 != 0 { word(j, ONE)? } else { word(j, SCALE_OFF)? };
    let scaled = f.mul(scale, total);
    let count = f.int(g.n);
    let step = f.div(scaled, count);
    let out = record.wrapping_add(contact::DIRECTION);
    let ox = f.mul(step, nx);
    put_word(j, out, ox)?;
    let oy = f.mul(ny, step);
    let oz = f.mul(nz, step);
    put_word(j, out.wrapping_add(4), oy)?;
    put_word(j, out.wrapping_add(8), oz)?;
    put_word(j, out.wrapping_add(0xc), 0)?;
    f.done()?;
    let props = word(j, record.wrapping_add(contact::PROPS))?;
    if hits != 0 {
        put_byte(j, record.wrapping_add(contact::FLAGS), 2)?;
        return property_set_2003(j, props, 0);
    }
    put_byte(j, record.wrapping_add(contact::FLAGS), 1)?;
    if flags >> 18 & 1 != 0 {
        property_set_2003(j, props, 0)
    } else {
        // The pointer to the record's direction, as the pair's value.
        property_set_2003(j, props, out)
    }
}

/// The first loop of [`contact_response`]: the contacts with this index
/// and the flag, up to three distinct shapes, summing their offsets.
fn gather(j: &Journal, f: &mut Flt, component: u32, index: u32, n: u32, g: &mut Gathered) -> Result<(), Fallback> {
    let data = word(j, component.wrapping_add(component::ARRAY))?;
    let [mut sx, mut sy, mut sz] = g.sum;
    let mut taken = 0u32;
    for i in 0..n {
        let e = data.wrapping_add(i.wrapping_mul(contact::BYTES));
        if byte(j, e.wrapping_add(contact::INDEX))? as i8 as i32 as u32 != index {
            continue;
        }
        if byte(j, e.wrapping_add(contact::FLAGS))? & RESPOND == 0 {
            continue;
        }
        if taken as i32 >= 3 {
            continue;
        }
        let table = word(j, SHAPES)?;
        let base = word(j, table.wrapping_add(0x2c))?;
        let shape = base.wrapping_add(word(j, e.wrapping_add(contact::FIELD_C))?.wrapping_mul(8));
        let mut seen = false;
        if taken > 0 {
            let mine = half(j, shape.wrapping_add(6))? as i16 as i32 as u32;
            for k in 0..taken as usize {
                if mine == g.ids[k] {
                    seen = true;
                    break;
                }
            }
        }
        if seen {
            continue;
        }
        let id = half(j, shape.wrapping_add(6))? as i16 as i32 as u32;
        sx = f.add(word(j, e.wrapping_add(0x28))?, sx);
        sy = f.add(word(j, e.wrapping_add(0x2c))?, sy);
        sz = f.add(word(j, e.wrapping_add(0x30))?, sz);
        g.ids[taken as usize] = id;
        taken += 1;
    }
    g.n = taken;
    g.sum = [sx, sy, sz];
    f.done()
}

/// `0x00181db0`: `eax` the shape's id, `ebx` a pointer to three floats it
/// fills; returns `al` (here `Some`) when it did. The shape's record
/// (`[0x004e0348]+0x10`, `0x14` bytes) names a matrix (`+0x0a`, a signed
/// half, `-1` for none) in `[0x004e0348]+0xb8` and a function (`+0x10`);
/// the function's two channels give two floats `(a, b)` and the offset is
/// `row1 * -b + row0 * -a` over the matrix's two rows of three floats.
/// Edi, esi, ebp and ebx are kept; ecx, edx and the upper bits of eax are
/// clobbered.
pub fn animated_offset(j: &Journal, fpu: Fpu, id: u32) -> Result<Option<[u32; 3]>, Fallback> {
    let table = word(j, ANIMATED)?;
    let records = word(j, table.wrapping_add(0x10))?;
    let record = records.wrapping_add(id.wrapping_mul(0x14));
    let cx = half(j, record.wrapping_add(0xa))?;
    if cx == 0xffff {
        return Ok(None);
    }
    let cx = cx as i16 as i32;
    if (word(j, table.wrapping_add(0xb4))? as i32) <= cx {
        return Ok(None);
    }
    let rows = word(j, table.wrapping_add(0xb8))?;
    let m = rows.wrapping_add((cx as u32).wrapping_mul(0x18));
    let handle = word(j, record.wrapping_add(0x10))?;
    let (mut ok, mut a, mut b) = function_channel(j, fpu, handle, 0)?;
    if !ok {
        (ok, a, b) = function_channel(j, fpu, handle, 1)?;
        if !ok {
            return Ok(None);
        }
    }
    let mut f = Flt::new(fpu)?;
    let neg_a = f.sub(ZERO, a);
    let neg_b = f.sub(ZERO, b);
    let m0 = word(j, m)?;
    let m1 = word(j, m.wrapping_add(4))?;
    let m2 = word(j, m.wrapping_add(8))?;
    let m5 = word(j, m.wrapping_add(0x14))?;
    let m4 = word(j, m.wrapping_add(0x10))?;
    let m1 = f.mul(m1, neg_a);
    let m2 = f.mul(m2, neg_a);
    let m0 = f.mul(m0, neg_a);
    let m3 = word(j, m.wrapping_add(0xc))?;
    let m3 = f.mul(m3, neg_b);
    let m4 = f.mul(m4, neg_b);
    let m5 = f.mul(m5, neg_b);
    let out = [f.add(m3, m0), f.add(m4, m1), f.add(m5, m2)];
    f.done()?;
    Ok(Some(out))
}

/// `0x000355e0`: `eax` a function handle (the low half indexes
/// `[0x004e3b44]`, `0x10`-byte records), stdcall `(channel, out_a, out_b)`,
/// `ret 0x0c`. Walks the channel's records and gives the two floats the
/// channel's type-4 and type-5 entries compute (the end value minus the
/// start, over the entry's span, one for each), and `al` (the first
/// element of the result) when there was any entry. Both start at `0`.
pub fn function_channel(j: &Journal, fpu: Fpu, handle: u32, channel: u32) -> Result<(bool, u32, u32), Fallback> {
    let mut f = Flt::new(fpu)?;
    let table = word(j, FUNCTIONS)?;
    let record = table.wrapping_add((handle & 0xffff) << 4);
    let owner = word(j, record.wrapping_add(8))?;
    let ebp = word(j, owner.wrapping_add(0x24))?;
    let (mut out_a, mut out_b) = (ZERO, ZERO);
    let channels = word(j, ebp.wrapping_add(0x60))?;
    let first = half(j, channels.wrapping_add(channel.wrapping_mul(4)).wrapping_add(2))? as i16 as i32;
    let mut count = 0i32;
    if first == -1 {
        return Ok((false, out_a, out_b));
    }
    let header = word(j, ebp.wrapping_add(0x50))?.wrapping_add((first as u32).wrapping_mul(2));
    let h = half(j, header)? as u32;
    let mut at = word(j, ebp.wrapping_add(0x48))?.wrapping_add((h & 0x1ff).wrapping_mul(4));
    if (h >> 9) as i32 <= 0 {
        return Ok((false, out_a, out_b));
    }
    let one = word(j, ONE)?;
    let mut i: u32 = 0;
    loop {
        let kind = half(j, at.wrapping_add(2))?;
        if kind == 4 || kind == 5 {
            let which = half(j, at)? as i16 as i32 as u32;
            let elements = word(j, ebp.wrapping_add(0x40))?;
            let el = elements.wrapping_add(which.wrapping_mul(0x14));
            // The span, one unless it is zero.
            let mut span = one;
            let w = word(j, el.wrapping_add(8))?;
            if !f.equal(w, ZERO) {
                span = w;
            }
            let function = el.wrapping_add(0xc);
            let start = function_value(j, fpu, function, ZERO, ZERO)?;
            let range = word(j, function.wrapping_add(4))?;
            let start = if byte(j, range.wrapping_add(1))? & 0xf0 != 0 { start } else { map_range(j, &mut f, range, start)? };
            let range = word(j, function.wrapping_add(4))?;
            let end = function_value(j, fpu, function, 0x3f80_0000, ZERO)?;
            let end = if byte(j, range.wrapping_add(1))? & 0xf0 != 0 { end } else { map_range(j, &mut f, range, end)? };
            let delta = f.sub(end, start);
            let delta = f.div(delta, span);
            if kind == 4 {
                out_a = delta;
            } else {
                out_b = delta;
            }
            count += 1;
        }
        at = at.wrapping_add(4);
        i += 1;
        if i >= half(j, header)? as u32 >> 9 {
            break;
        }
    }
    f.done()?;
    Ok((count > 0, out_a, out_b))
}

/// The unit interval's value `v` clamped and mapped onto the range
/// record's `(+0x04, +0x08)` span.
fn map_range(j: &Journal, f: &mut Flt, range: u32, v: u32) -> Result<u32, Fallback> {
    let lo = word(j, range.wrapping_add(4))?;
    let hi = word(j, range.wrapping_add(8))?;
    let mut v = v;
    if f.gt(ZERO, v) {
        v = ZERO;
    } else {
        let top = word(j, ONE)?;
        if f.gt(v, top) {
            v = top;
        }
    }
    let span = f.sub(hi, lo);
    let span = f.mul(span, v);
    Ok(f.add(span, lo))
}

/// `pow` (`0x00372d48`), which types `9` and `10` call.
pub const POW: u32 = 0x0037_2d48;
/// `0x0013bec0`, type `10`'s control points ([`bend`]).
pub const NOISE_POINTS: u32 = 0x0013_bec0;
/// `1023.0`: [`sine_ramp`]'s table position scale.
const RAMP_SCALE: u32 = 0x0045_df04;
/// `0.1`: taken from the position before its `fistp`.
const RAMP_BIAS: u32 = 0x0045_dc68;
/// [`sine_ramp`]'s tables, `0x400` bytes each.
const RAMP_TABLES: u32 = 0x0046_bd48;
/// `256 / 7`: [`cycle`]'s table position scale.
const CYCLE_SCALE: u32 = 0x0045_e058;
/// [`cycle`]'s tables, `0x400` bytes each.
const CYCLE_TABLES: u32 = 0x0046_8d48;
/// `0.75`: a wrapping table's high first byte.
const CYCLE_HIGH: u32 = 0x0045_dc2c;
/// `1/255`: a table byte as a fraction.
const BYTE_SCALE: u32 = 0x0045_dbb4;

/// `_CIfmod` (`0x00373b6a`) of a float by the double `1.0` at
/// `0x0045dcc0`, stored back as a float: a zero dividend is `fldz`, `+0`;
/// otherwise `fprem`'s remainder, exact, with the dividend's sign, a zero
/// one included. A NaN or infinite dividend (a quieted NaN or the
/// indefinite in the guest) declines.
fn fmod_one(s: u32) -> Result<u32, Fallback> {
    let v = f32::from_bits(s);
    if !v.is_finite() {
        return Err(Fallback::Float);
    }
    if v == 0.0 {
        return Ok(0);
    }
    // Exact: the fraction of a float is a float.
    let r = v - v.trunc();
    Ok(if r == 0.0 { s & 0x8000_0000 } else { r.to_bits() })
}

/// `fld dword; fistp dword` under the control word's rounding.
fn fistp(f: &Flt, v: u32) -> Result<u32, Fallback> {
    if !finite(v) {
        return Err(Fallback::Float);
    }
    Ok(load(v).to_i32(f.x.mode, false).0 as u32)
}

/// 0x0013b5c9: `v1 * y + (1 - y) * v0`, in that order of operands.
fn blend(f: &mut Flt, one: u32, y: u32, v0: u32, v1: u32) -> u32 {
    let rest = f.sub(one, y);
    let rest = f.mul(rest, v0);
    let w = f.mul(v1, y);
    f.add(w, rest)
}

/// `0x0017ca10`: `ax` a table (the record's byte), xmm0 `x`, the value in
/// xmm0. `x` clamped to `[0, 1]`; with a table (`ax` not zero) its
/// `0x400` bytes at `0x0046bd48 + (ax << 10)` read at `x * 1023`: the
/// fraction from `_CIfmod`, the index `fistp(x * 1023 - 0.1)`, the last
/// byte alone at index `0x3ff`, else the two neighbours blended by the
/// fraction, each byte times `1/255`; clamped to `[0, 1]` again.
fn sine_ramp(j: &Journal, f: &mut Flt, table: u32, x: u32) -> Result<u32, Fallback> {
    let one = word(j, ONE)?;
    let x = f.clamp(x, one);
    if table & 0xffff == 0 {
        return Ok(x);
    }
    let s = f.mul(x, word(j, RAMP_SCALE)?);
    let row = ((table as u16 as i16 as i32 as u32) << 10).wrapping_add(RAMP_TABLES);
    let frac = fmod_one(s)?;
    let lowered = f.sub(s, word(j, RAMP_BIAS)?);
    let i = fistp(f, lowered)?;
    let k = word(j, BYTE_SCALE)?;
    let v = if i & 0xffff == 0x3ff {
        let last = f.int(u32::from(byte(j, row.wrapping_add(0x3ff))?));
        f.mul(last, k)
    } else {
        let at = row.wrapping_add(i as u16 as i16 as i32 as u32);
        let a = u32::from(byte(j, at)?);
        let b = u32::from(byte(j, at.wrapping_add(1))?);
        let v = f.int(a);
        let v = f.mul(v, k);
        let rest = f.sub(one, frac);
        let v = f.mul(v, rest);
        let w = f.int(b);
        let w = f.mul(w, k);
        let w = f.mul(w, frac);
        f.add(v, w)
    };
    Ok(f.clamp(v, one))
}

/// `0x0017c900`: `ax` a table (the record's byte), stdcall `(t)` float,
/// `ret 4`, the value in xmm0: `1` without a table; else its `0x400`
/// bytes at `0x00468d48 + (ax << 10)` read at `t * 256/7`, wrapping: the
/// fraction from `_CIfmod`, the index `fistp` of the whole part masked to
/// `0x3ff`, the byte there and the next (wrapping) blended by the
/// fraction, each times `1/255`. Tables `6` and `7` (the shift count is
/// the table, so also `38`, `39`, ...) wrap the value round: a first
/// byte above `0.75` and a second below `0.25` lift the second by one,
/// and a blend above one drops by one.
fn cycle(j: &Journal, f: &mut Flt, table: u32, t: u32) -> Result<u32, Fallback> {
    let one = word(j, ONE)?;
    if table & 0xffff == 0 {
        return Ok(one);
    }
    let s = f.mul(t, word(j, CYCLE_SCALE)?);
    let frac = fmod_one(s)?;
    let whole = f.sub(s, frac);
    let n = fistp(f, whole)? & 0x3ff;
    let k = word(j, BYTE_SCALE)?;
    let ecx = table as u16 as i16 as i32 as u32;
    let row = (ecx << 10).wrapping_add(CYCLE_TABLES);
    let a = u32::from(byte(j, row.wrapping_add(n))?);
    let b = u32::from(byte(j, row.wrapping_add((n + 1) & 0x3ff))?);
    let lo = f.int(a);
    let hi = f.int(b);
    let lo = f.mul(lo, k);
    let mut hi = f.mul(hi, k);
    let wraps = (1u32 << (ecx & 31)) & 0xc0 != 0;
    if wraps && f.gt(lo, word(j, CYCLE_HIGH)?) && f.gt(word(j, THRESHOLD)?, hi) {
        hi = f.add(hi, one);
    }
    let v = f.sub(one, frac);
    let v = f.mul(v, lo);
    let hi = f.mul(hi, frac);
    let v = f.add(v, hi);
    if wraps && f.gt(v, one) {
        return Ok(f.sub(v, one));
    }
    Ok(v)
}

/// `[0x00480cd4]`: the CRT's fast flag. Set, `pow` skips its range check
/// of the result.
const CRT_FAST: u32 = 0x0048_0cd4;
/// `0.5` (a double): `pow`'s test for an odd integer exponent.
const POW_HALF: u32 = 0x0046_6e00;
/// `[0x0044178c + type]`: the words between two segments' control points
/// (`0x0013bec0`).
const POINT_STRIDE: u32 = 0x0044_178c;
/// `0.0`: below it a mapped `x` is zero.
const POW_FLOOR: u32 = 0x0045_dbd8;

/// Note a step the curve code cannot reproduce: a named gap
/// ([`super::gap`]) and the refusal, [`Fallback::Virtual`] with [`POW`].
fn pow_gap(name: &'static str) -> Fallback {
    super::gap(name);
    Fallback::Virtual(POW)
}

/// The integer test `0x00372f31` makes of the exponent: `0` not an
/// integer, `1` odd, `2` even (`frndint` to nearest, `fcomp`; then times
/// the double at [`POW_HALF`] and the same again).
fn integer_kind(j: &Journal, mode: Mode, y: F80) -> Result<u8, Fallback> {
    let round = |v: F80| x87::rndint(v, mode.rc).0;
    if x87::compare(round(y), y, false).0 != Cmp::Equal {
        return Ok(0);
    }
    let half = u64::from(word(j, POW_HALF)?) | u64::from(word(j, POW_HALF.wrapping_add(4))?) << 32;
    let h = x87::mul(y, F80::from_f64_bits(half), mode).0;
    Ok(if x87::compare(round(h), h, false).0 == Cmp::Equal { 2 } else { 1 })
}

/// `pow` (`0x00372d48`, the CRT's `_CIpow`) as `0x0013b390` calls it:
/// `fld base; fld exponent; call`, both floats, the result left in `st0`.
/// Inside, the control word is the caller's precision with rounding to
/// nearest (`0x00327f99`), restored at the exit (`0x00328022`). The steps
/// it reproduces:
///
/// - base `±0`: an exponent `±0` is `1`; a positive one `+0`, `-0` for a
///   negative base and an odd integer exponent (`0x00372ea2`);
/// - base below zero with an integer exponent: the base's magnitude, the
///   result negated for an odd one (`0x00372f0c`);
/// - otherwise `fyl2x`, then `0x00327f84`: `n = frndint(t)`,
///   `f2xm1(t - n) + 1`, `fscale` by `n`.
///
/// Unless the fast flag ([`CRT_FAST`]) is set the result goes through the
/// range check `0x0032806d`: a result whose double is zero, denormal or
/// out of range takes the CRT's error path (`_87except`), as does a
/// negative base with a fractional exponent, a zero base with a negative
/// exponent, and a NaN or infinite operand. Those are refused, each a
/// named gap.
pub fn ci_pow(j: &Journal, control: u16, base: u32, exponent: u32) -> Result<F80, Fallback> {
    if !finite(base) || !finite(exponent) {
        return Err(pow_gap("pow: a NaN or infinite operand (the CRT's special cases)"));
    }
    let inner = if control == 0x027f { control } else { (control & 0x0300) | 0x007f };
    let mode = Mode::from_cw(inner);
    let x = load(base);
    let y = load(exponent);
    if base & 0x7fff_ffff == 0 {
        if exponent & 0x7fff_ffff == 0 {
            return Ok(F80::ONE);
        }
        let kind = integer_kind(j, mode, y)?;
        if exponent >> 31 != 0 {
            return Err(pow_gap("pow: a zero base with a negative exponent (the CRT's error path)"));
        }
        let odd_negative = base >> 31 != 0 && kind == 1;
        return Ok(if odd_negative { F80::ZERO.neg() } else { F80::ZERO });
    }
    let mut odd = false;
    let mut x = x;
    if base >> 31 != 0 {
        match integer_kind(j, mode, y)? {
            0 => return Err(pow_gap("pow: a negative base with a fractional exponent (the CRT's domain error)")),
            kind => odd = kind == 1,
        }
        x = x.neg();
    }
    let t = x87::yl2x(y, x).0;
    let n = x87::rndint(t, mode.rc).0;
    let fraction = x87::sub(n, t, mode).0.neg();
    let e = x87::x2m1(fraction).0;
    let e = x87::add(e, F80::ONE, mode).0;
    let mut r = x87::scale(e, n, mode.rc).0;
    if odd {
        r = r.neg();
    }
    if word(j, CRT_FAST)? == 0 {
        let (double, _) = r.to_f64_bits(mode);
        let exp = (double >> 52) & 0x7ff;
        if exp == 0 || exp == 0x7ff {
            return Err(pow_gap("pow: a result out of the double's normal range (the CRT's range check)"));
        }
    }
    Ok(r)
}

/// One part of type `9` (0x0013b45f): `x` to the power at `part+0x08`,
/// on the line from `part+0x00` to `part+0x04` (`fld; fsub; fmulp; fadd`
/// under the caller's control word, stored as a float). An exponent
/// within `[0x0045dbdc]` of zero, or a negative one with `x` within it,
/// is `1` instead.
fn power_part(j: &Journal, f: &mut Flt, control: u16, part: u32, x: u32) -> Result<u32, Fallback> {
    let e = word(j, part.wrapping_add(8))?;
    let one = word(j, ONE)?;
    if f.tiny(j, load(e))? {
        return Ok(one);
    }
    if f.gt(ZERO, e) && f.tiny(j, load(x))? {
        return Ok(one);
    }
    let p = ci_pow(j, control, x, e)?;
    let lo = load(word(j, part)?);
    let span = f.x.sub(load(word(j, part.wrapping_add(4))?), lo);
    let v = f.fmul(p, span);
    Ok(f.fst(f.fadd(v, lo)))
}

/// Type `10`'s map of `x` through segment `segment`'s four control points
/// (0x0013b7d0 and 0x0013b95e, the points from `0x0013bec0`: the record's
/// `+0x14` plus four bytes times `stride * segment + 2 i`). With `d01` and
/// `d23` the squared distances between points 0 and 1 and points 2 and
/// 3: `fallback` when `d23` is not above `[0x0045dbdc]` or `d01` is
/// within it of `d23`, `1` when `d01` is within it of zero, else `x` to
/// the power `sqrt(d01) / sqrt(d23)` (the half-exponent trick on `d01`'s
/// bits times `rsqrtss` of `d23`, rounded to a float), zero below
/// [`POW_FLOOR`] and at most `1`.
fn bend(j: &Journal, f: &mut Flt, control: u16, record: u32, segment: u32, x: u32, fallback: u32) -> Result<u32, Fallback> {
    let stride = u32::from(byte(j, POINT_STRIDE.wrapping_add(u32::from(byte(j, record)?)))?);
    let point = |i: u32| record.wrapping_add(0x14).wrapping_add(4u32.wrapping_mul(stride.wrapping_mul(segment).wrapping_add(2 * i)));
    let (p0, p1, p2, p3) = (point(0), point(1), point(2), point(3));
    let dy = f.sub(word(j, p2.wrapping_add(4))?, word(j, p3.wrapping_add(4))?);
    let dx = f.sub(word(j, p2)?, word(j, p3)?);
    let dx = f.mul(dx, dx);
    let dy = f.mul(dy, dy);
    let d23 = f.add(dx, dy);
    if !f.gt(d23, word(j, TINY)?) {
        return Ok(fallback);
    }
    let dy = f.sub(word(j, p0.wrapping_add(4))?, word(j, p1.wrapping_add(4))?);
    let dx = f.sub(word(j, p0)?, word(j, p1)?);
    let dx = f.mul(dx, dx);
    let dy = f.mul(dy, dy);
    let d01 = f.add(dx, dy);
    let near = load(d01);
    if f.tiny(j, near)? {
        return Ok(word(j, ONE)?);
    }
    if f.tiny(j, f.x.sub(near, load(d23)))? {
        return Ok(fallback);
    }
    let half = ((d01 as i32) >> 1).wrapping_add(0x1fc0_0000) as u32;
    let r = f.e.rsqrt(d23);
    let e = f.fst(f.fmul(load(r), load(half)));
    let p = ci_pow(j, control, x, e)?;
    let stored = f.fst(p);
    if x87::compare(load(word(j, POW_FLOOR)?), p, false).0 == Cmp::Greater {
        return Ok(ZERO);
    }
    let one = word(j, ONE)?;
    Ok(if f.gt(stored, one) { one } else { stored })
}

/// `0x0013b390`: `edi` the function (`+0x00` a count, `+0x04` its
/// record), stdcall `(x, y)` floats, `ret 8`; the value in xmm0. The
/// record's type byte selects the formula: `0` is `x`, `1` is `y` (zero
/// without the record's `+0x01` bit 0), `2` a line through a ramp table
/// of `x` ([`sine_ramp`], the table in byte `+0x02`), `3` a line through
/// a cycle table of a line in `x` ([`cycle`]), `4` a line in `x`, `5`
/// three clamped ramps summed, `7` a cubic in `x`, `9` a line through
/// `x` to a power ([`power_part`]), `10` the cubic of `x` mapped through
/// control points ([`bend`]); under that bit each of `2`, `3`, `4`, `5`,
/// `7`, `9` and `10` blends with a second segment (the table
/// in byte `+0x03`) by `y`. `6` and `8` and anything above `10` are zero;
/// the result is clamped to `[0, 1]` (types `6` and `8` are not). A
/// `pow` step [`ci_pow`] refuses is [`Fallback::Virtual`] with [`POW`].
/// Ebx, ebp and esi are kept.
pub fn function_value(j: &Journal, fpu: Fpu, function: u32, x: u32, y: u32) -> Result<u32, Fallback> {
    let mut f = Flt::new(fpu)?;
    let record = word(j, function.wrapping_add(4))?;
    if record == 0 || (word(j, function)? as i32) <= 0 {
        return Ok(ZERO);
    }
    let kind = byte(j, record)?;
    if kind > 10 {
        return Ok(ZERO);
    }
    let body = record.wrapping_add(0x14);
    let flag = |j: &Journal| -> Result<bool, Fallback> { Ok(byte(j, record.wrapping_add(1))? & 1 != 0) };
    let one = word(j, ONE)?;
    let value = match kind {
        0 => x,
        1 => {
            if !flag(j)? {
                return Ok(ZERO);
            }
            y
        }
        4 => {
            let m10 = word(j, body.wrapping_add(0x10))?;
            let m14 = word(j, body.wrapping_add(0x14))?;
            let v = f.mul(m10, x);
            let v = f.add(v, m14);
            if flag(j)? {
                let m28 = word(j, body.wrapping_add(0x28))?;
                let m2c = word(j, body.wrapping_add(0x2c))?;
                let v2 = f.mul(m28, x);
                let v2 = f.add(v2, m2c);
                let rest = f.sub(one, y);
                let rest = f.mul(rest, v);
                let v2 = f.mul(v2, y);
                f.add(v2, rest)
            } else {
                v
            }
        }
        5 => {
            // The first segment: three ramps at `+0x24`, `+0x28`, `+0x2c`.
            let mut c = [ZERO; 3];
            for (k, off) in [(0, 0x24u32), (1, 0x28), (2, 0x2c)] {
                let lo = word(j, body.wrapping_add(off))?;
                let scale = word(j, body.wrapping_add(off + 0x10))?;
                let d = f.sub(x, lo);
                let d = f.mul(d, scale);
                c[k] = f.clamp(d, one);
            }
            let m4c = word(j, body.wrapping_add(0x4c))?;
            let m48 = word(j, body.wrapping_add(0x48))?;
            let m44 = word(j, body.wrapping_add(0x44))?;
            let m40 = word(j, body.wrapping_add(0x40))?;
            let v = f.mul(m4c, c[2]);
            let t = f.mul(m48, c[1]);
            let v = f.add(v, t);
            let t = f.mul(m44, c[0]);
            let v = f.add(v, t);
            let v = f.add(v, m40);
            if flag(j)? {
                // The second segment, `0x50` further on.
                let at = body.wrapping_add(0x50);
                let mut c = [ZERO; 3];
                for (k, off) in [(0, 0x24u32), (1, 0x28), (2, 0x2c)] {
                    let lo = word(j, at.wrapping_add(off))?;
                    let scale = word(j, at.wrapping_add(off + 0x10))?;
                    let d = f.sub(x, lo);
                    let d = f.mul(d, scale);
                    c[k] = f.clamp(d, one);
                }
                let m4c = word(j, at.wrapping_add(0x4c))?;
                let m48 = word(j, at.wrapping_add(0x48))?;
                let m44 = word(j, at.wrapping_add(0x44))?;
                let m40 = word(j, at.wrapping_add(0x40))?;
                let w = f.mul(m4c, c[2]);
                let t = f.mul(m48, c[1]);
                let w = f.add(w, t);
                let t = f.mul(m44, c[0]);
                let w = f.add(w, t);
                let w = f.add(w, m40);
                let rest = f.sub(one, y);
                let rest = f.mul(rest, v);
                let w = f.mul(w, y);
                f.add(w, rest)
            } else {
                v
            }
        }
        6 | 8 => return Ok(ZERO),
        2 => {
            let t = sine_ramp(j, &mut f, u32::from(byte(j, record.wrapping_add(2))?), x)?;
            let b0 = word(j, body)?;
            let b4 = word(j, body.wrapping_add(4))?;
            let v = f.sub(b4, b0);
            let v = f.mul(v, t);
            let v = f.add(v, b0);
            if flag(j)? {
                let t = sine_ramp(j, &mut f, u32::from(byte(j, record.wrapping_add(3))?), x)?;
                let b8 = word(j, body.wrapping_add(8))?;
                let bc = word(j, body.wrapping_add(0x0c))?;
                let w = f.sub(bc, b8);
                let w = f.mul(w, t);
                let w = f.add(w, b8);
                blend(&mut f, one, y, v, w)
            } else {
                v
            }
        }
        3 => {
            let b = |j: &Journal, o: u32| word(j, body.wrapping_add(o));
            let arg = f.mul(b(j, 0)?, x);
            let arg = f.add(arg, b(j, 4)?);
            let t = cycle(j, &mut f, u32::from(byte(j, record.wrapping_add(2))?), arg)?;
            let lo = b(j, 8)?;
            let v = f.sub(b(j, 0x0c)?, lo);
            let v = f.mul(v, t);
            let v = f.add(v, lo);
            if flag(j)? {
                let arg = f.mul(b(j, 0x10)?, x);
                let arg = f.add(arg, b(j, 0x14)?);
                let t = cycle(j, &mut f, u32::from(byte(j, record.wrapping_add(3))?), arg)?;
                let lo = b(j, 0x18)?;
                let w = f.sub(b(j, 0x1c)?, lo);
                let w = f.mul(w, t);
                let w = f.add(w, lo);
                blend(&mut f, one, y, v, w)
            } else {
                v
            }
        }
        9 => {
            // 0x0013b45f: the first part's exponent at `+0x08`, its line
            // `+0x00` to `+0x04`; the second's `0x0c` further on.
            let v = power_part(j, &mut f, fpu.control, body, x)?;
            if flag(j)? {
                let w = power_part(j, &mut f, fpu.control, body.wrapping_add(0x0c), x)?;
                // 0x0013b52a: `(1 - y) v + w y`, the first product first.
                let rest = f.sub(one, y);
                let rest = f.mul(rest, v);
                let w = f.mul(w, y);
                f.add(rest, w)
            } else {
                v
            }
        }
        7 | 10 => {
            // 0x0013b908: a cubic in `x`, coefficients at `+0x34` (cube),
            // `+0x38` (square), `+0x3c` (line) and `+0x40`; the second
            // segment's `0x30` further on. Type `10` first maps `x` through
            // each segment's control points (0x0013b7d0, 0x0013b95e).
            let c = |j: &Journal, o: u32| word(j, record.wrapping_add(o));
            let arg = x;
            let x0 = if kind == 10 { bend(j, &mut f, fpu.control, record, 0, arg, arg)? } else { arg };
            let x = x0;
            let square = f.mul(x, x);
            let v = f.mul(c(j, 0x38)?, square);
            let line = f.mul(c(j, 0x3c)?, x);
            let v = f.add(v, line);
            let cube = f.mul(square, x);
            let t = f.mul(c(j, 0x34)?, cube);
            let v = f.add(v, t);
            let v = f.add(v, c(j, 0x40)?);
            if flag(j)? {
                // 0x0013baa2: the same powers of `x`; type `10`'s second
                // map (0x0013ba94) starts from `arg` and falls back to the
                // first map's `x`.
                let (x, square, cube) = if kind == 10 {
                    let x = bend(j, &mut f, fpu.control, record, 1, arg, x0)?;
                    let square = f.mul(x, x);
                    let cube = f.mul(square, x);
                    (x, square, cube)
                } else {
                    (x, square, cube)
                };
                let w = f.mul(c(j, 0x68)?, square);
                let line = f.mul(c(j, 0x6c)?, x);
                let w = f.add(w, line);
                let t = f.mul(c(j, 0x64)?, cube);
                let w = f.add(w, t);
                let w = f.add(w, c(j, 0x70)?);
                let rest = f.sub(one, y);
                let rest = f.mul(rest, v);
                let w = f.mul(w, y);
                f.add(w, rest)
            } else {
                v
            }
        }
        _ => return Ok(ZERO),
    };
    f.done()?;
    // The tail: clamp to [0, 1], a NaN passing through.
    Ok(f.clamp(value, one))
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
    const PROPS: u32 = 0x1000;
    const DATA: u32 = 0x2000;
    const COMPONENT: u32 = 0x4000;
    const ARRAY: u32 = 0x5000;
    const CONTACTS: u32 = 0x8000;

    fn mem(words: &[(u32, u32)]) -> Mem {
        Mem(words.iter().copied().collect())
    }

    /// A props array at `at` holding `pairs`, room for four more.
    fn props(m: &mut Mem, at: u32, data: u32, pairs: &[(u32, u32)]) {
        m.0.insert(at + 0x30, data);
        m.0.insert(at + 0x34, pairs.len() as u32);
        m.0.insert(at + 0x38, pairs.len() as u32 + 4);
        for i in 0..pairs.len() as u32 + 4 {
            let (k, v) = pairs.get(i as usize).copied().unwrap_or((0, 0));
            m.0.insert(data + 8 * i, k);
            m.0.insert(data + 8 * i + 4, v);
        }
    }

    fn pairs(j: &Journal, at: u32) -> Vec<(u32, u32)> {
        let data = j.get(at + 0x30).unwrap();
        (0..j.get(at + 0x34).unwrap()).map(|i| (j.get(data + 8 * i).unwrap(), j.get(data + 8 * i + 4).unwrap())).collect()
    }

    #[test]
    fn a_property_is_its_value_or_zero() {
        let mut m = mem(&[]);
        props(&mut m, PROPS, DATA, &[(0x2001, 7), (0x2002, 9), (0x2003, 11)]);
        props(&mut m, 0x1100, 0x2100, &[(0x2003, 1)]);
        props(&mut m, 0x1200, 0x2200, &[]);
        let j = Journal::new(&m);
        assert_eq!(property_2001(&j, PROPS), Ok(7));
        assert_eq!(property_2002(&j, PROPS), Ok(9));
        assert_eq!(property_2002(&j, 0x1100), Ok(0));
        assert_eq!(property_2001(&j, 0x1200), Ok(0));
        assert_eq!(property_2001(&j, 0x7000), Err(Fallback::Memory));
    }

    #[test]
    fn removing_closes_the_gap_and_returns_the_value() {
        let mut m = mem(&[]);
        props(&mut m, PROPS, DATA, &[(0x2001, 7), (0x2003, 8), (0x2002, 9)]);
        let mut j = Journal::new(&m);
        assert_eq!(property_remove(&mut j, PROPS, 0x2003), Ok(8));
        assert_eq!(pairs(&j, PROPS), [(0x2001, 7), (0x2002, 9)]);
        assert_eq!(property_remove(&mut j, PROPS, 0x2003), Ok(0));
        assert_eq!(property_remove(&mut j, PROPS, 0x2002), Ok(9));
        assert_eq!(pairs(&j, PROPS), [(0x2001, 7)]);
    }

    #[test]
    fn adding_is_append_if_absent_and_setting_replaces() {
        let mut m = mem(&[]);
        props(&mut m, PROPS, DATA, &[(0x2003, 8), (0x2001, 7)]);
        let mut j = Journal::new(&m);
        property_add(&mut j, PROPS, 0x2001, 99).unwrap();
        assert_eq!(pairs(&j, PROPS), [(0x2003, 8), (0x2001, 7)]);
        property_add(&mut j, PROPS, 0x2002, 5).unwrap();
        assert_eq!(pairs(&j, PROPS), [(0x2003, 8), (0x2001, 7), (0x2002, 5)]);
        property_set_2003(&mut j, PROPS, 3).unwrap();
        assert_eq!(pairs(&j, PROPS), [(0x2001, 7), (0x2002, 5), (0x2003, 3)]);
        property_set_2003(&mut j, PROPS, 4).unwrap();
        assert_eq!(pairs(&j, PROPS), [(0x2001, 7), (0x2002, 5), (0x2003, 4)]);
    }

    fn fill_args(entry: u32, handle: u32) -> FillArgs {
        FillArgs {
            entry,
            field_0: 0x1234_5678,
            field_c: 0xc0c0,
            handle,
            props_a: 0x1000,
            props_b: 0x1100,
            alt_body: 0xa1a1,
            flags: 0x1234_0020,
            f3c: 0x3c3c,
            f40: 0x4040,
            half_10: 0xaaaa_1010,
            half_12: 0xbbbb_1212,
        }
    }

    /// The body table, and two props arrays: `0x1000` (`0x2002` is
    /// `0x1f2`) and `0x1100` (`0x2001` is `0x77`, `0x2002` is `0x3a5`).
    fn filled_world() -> Mem {
        let mut m = mem(&[(BODY_TABLE, 0x6000), (0x6000 + 4 * 5, 0xb0d1)]);
        props(&mut m, 0x1000, 0x2000, &[(0x2002, 0x1f2)]);
        props(&mut m, 0x1100, 0x2100, &[(0x2001, 0x77), (0x2002, 0x3a5)]);
        for i in 0..0x12 {
            m.0.insert(ARRAY + 4 * i, 0xdead_0000 + i);
        }
        m
    }

    #[test]
    fn the_fill_writes_every_field() {
        let m = filled_world();
        let mut j = Journal::new(&m);
        assert_eq!(fill_entry(&mut j, &fill_args(ARRAY, u32::MAX)), Ok(ARRAY));
        let w = |at: u32| j.get(ARRAY + at).unwrap();
        assert_eq!(w(0x00), 0xdead_5678);
        assert_eq!(w(0x04), u32::MAX);
        assert_eq!(w(0x08), u32::MAX);
        assert_eq!(w(0x0c), 0xc0c0);
        assert_eq!(w(0x10), 0x1212_1010);
        assert_eq!(w(0x14), 0x77);
        assert_eq!(w(0x18), 0xa1a1);
        assert_eq!(w(0x38), 0);
        assert_eq!(w(0x3c), 0x3c3c);
        assert_eq!(w(0x40), 0x4040);
        // The flags byte, then the two `0x2002` values' low bytes; the
        // byte at `+0x47` is not written (the world's `0xdead_0011`).
        assert_eq!(w(0x44), 0xdea5_f220);
    }

    #[test]
    fn a_handle_maps_through_the_body_table_only_for_kinds_three_and_four() {
        let m = filled_world();
        let mut j = Journal::new(&m);
        fill_entry(&mut j, &fill_args(ARRAY, 3 << 29 | 5)).unwrap();
        assert_eq!(j.get(ARRAY + 0x18), Some(0xb0d1));
        fill_entry(&mut j, &fill_args(ARRAY, 4 << 29 | 5)).unwrap();
        assert_eq!(j.get(ARRAY + 0x18), Some(0xb0d1));
        fill_entry(&mut j, &fill_args(ARRAY, 2 << 29 | 5)).unwrap();
        assert_eq!(j.get(ARRAY + 0x18), Some(u32::MAX));
    }

    /// A component holding `count` contacts in room for `capacity`, no
    /// holds, the response flag clear, the float at `+0x30` of contact
    /// `i` `distance(i)`, its first word `0x100 + i`.
    fn component_world(count: u32, capacity: u32, distance: impl Fn(u32) -> f32) -> Mem {
        let mut m = filled_world();
        m.0.insert(COMPONENT + 0x88, CONTACTS);
        m.0.insert(COMPONENT + 0x8c, count);
        m.0.insert(COMPONENT + 0x90, capacity);
        m.0.insert(COMPONENT + 0x08, 0x0001_0002);
        m.0.insert(COMPONENT + 0x04, 0);
        for i in 0..capacity {
            for k in 0..0x12 {
                m.0.insert(CONTACTS + 0x48 * i + 4 * k, 0);
            }
            m.0.insert(CONTACTS + 0x48 * i + 0x30, distance(i).to_bits());
            m.0.insert(CONTACTS + 0x48 * i + 0x08, u32::MAX);
            m.0.insert(CONTACTS + 0x48 * i, 0x100 + i);
        }
        m
    }

    fn add_args() -> AddArgs {
        AddArgs {
            component: COMPONENT,
            field_0: 0x77,
            handle: u32::MAX,
            field_c: 0xc0c0,
            alt_body: 0xa1a1,
            flags: 0,
            props_a: 0x1000,
            props_b: 0x1100,
            f3c: 0x3c3c,
            f40: 0x4040,
            half_10: 0x10,
            half_12: 0x12,
        }
    }

    #[test]
    fn an_append_with_room_fills_the_next_slot() {
        let m = component_world(3, 8, |_| 1.0);
        let mut j = Journal::new(&m);
        assert_eq!(add_contact(&mut j, FPU, &add_args()), Ok(3));
        assert_eq!(j.get(COMPONENT + 0x8c), Some(4));
        assert_eq!(j.get(CONTACTS + 3 * 0x48 + 0x0c), Some(0xc0c0));
        assert_eq!(j.get(CONTACTS + 3 * 0x48), Some(0x77));
        assert_eq!(j.get(CONTACTS + 2 * 0x48), Some(0x102));
    }

    /// The object header table: the component's handle `0x0001_0002`
    /// is element 2, whose type byte is `kind`.
    fn headers(m: &mut Mem, kind: u8) {
        m.0.insert(OBJECT_HEADERS, 0x3000);
        m.0.insert(0x3000 + 0x44, 0x3100);
        m.0.insert(0x3100 + 12 * 2, u32::from(kind) << 24);
    }

    #[test]
    fn a_full_array_refuses_other_than_type_zero() {
        let mut m = component_world(0x1c, 0x20, |i| i as f32 + 2.0);
        headers(&mut m, 5);
        let mut j = Journal::new(&m);
        assert_eq!(add_contact(&mut j, FPU, &add_args()), Ok(u32::MAX));
        assert_eq!(j.get(COMPONENT + 0x8c), Some(0x1c));
    }

    #[test]
    fn a_full_array_evicts_the_nearest_contact() {
        let mut m = component_world(0x1c, 0x20, |i| if i == 9 { 0.5 } else { i as f32 + 2.0 });
        headers(&mut m, 0);
        m.0.insert(EVICT_START, 1000.0f32.to_bits());
        let mut j = Journal::new(&m);
        // Contact 9 goes: the last, 27, is copied over it, the new one is 27.
        assert_eq!(add_contact(&mut j, FPU, &add_args()), Ok(0x1b));
        assert_eq!(j.get(COMPONENT + 0x8c), Some(0x1c));
        assert_eq!(j.get(CONTACTS + 9 * 0x48), Some(0x100 + 27));
        assert_eq!(j.get(CONTACTS + 27 * 0x48), Some(0x77));
    }

    #[test]
    fn a_removal_copies_the_last_contact_over_the_gap() {
        let m = component_world(4, 8, |_| 1.0);
        let mut j = Journal::new(&m);
        remove_contact(&mut j, FPU, COMPONENT, 1).unwrap();
        assert_eq!(j.get(COMPONENT + 0x8c), Some(3));
        assert_eq!(j.get(CONTACTS + 0x48), Some(0x103));
        assert_eq!(j.get(CONTACTS), Some(0x100));
    }

    /// The CRT words `pow` reads: the fast flag clear, the double `0.5`.
    fn pow_words() -> Vec<(u32, u32)> {
        vec![(CRT_FAST, 0), (POW_HALF, 0), (POW_HALF + 4, 0x3fe0_0000), (TINY, 1.0e-6f32.to_bits()), (ONE, 1.0f32.to_bits())]
    }

    /// Powers of two come out exact; the sign follows an odd exponent of
    /// a negative base; a zero base gives `1`, `+0` or `-0`; the CRT's
    /// error paths are refused as `pow`, never answered.
    #[test]
    fn pow_answers_the_steps_it_reproduces_and_refuses_the_rest() {
        let m = mem(&pow_words());
        let j = Journal::new(&m);
        let pow = |b: f32, e: f32| ci_pow(&j, 0x027f, b.to_bits(), e.to_bits()).map(|r| r.to_f32_bits(Mode::from_cw(0x027f)).0);
        assert_eq!(pow(2.0, 3.0), Ok(8.0f32.to_bits()));
        assert_eq!(pow(0.5, 2.0), Ok(0.25f32.to_bits()));
        assert_eq!(pow(-2.0, 3.0), Ok((-8.0f32).to_bits()));
        assert_eq!(pow(-2.0, 2.0), Ok(4.0f32.to_bits()));
        assert_eq!(pow(0.0, 0.0), Ok(1.0f32.to_bits()));
        assert_eq!(pow(0.0, 2.0), Ok(0));
        assert_eq!(pow(-0.0, 3.0), Ok(0x8000_0000));
        assert_eq!(pow(-0.0, 2.0), Ok(0));
        assert_eq!(pow(-2.0, 0.5), Err(Fallback::Virtual(POW)));
        assert_eq!(pow(0.0, -1.0), Err(Fallback::Virtual(POW)));
        assert_eq!(pow(f32::NAN, 1.0), Err(Fallback::Virtual(POW)));
        assert_eq!(pow(2.0, 200.0), Ok(f32::INFINITY.to_bits()), "a double still in range, a float past it");
        assert_eq!(pow(2.0, 2000.0), Err(Fallback::Virtual(POW)), "past the double's range");
        assert!(super::super::gaps().iter().any(|g| g.starts_with("pow:")));
    }

    /// Type `9`: `x` to the exponent on the line, `1` for an exponent
    /// near zero; type `10` with coincident control points is the cubic
    /// of `x` itself.
    #[test]
    fn the_power_types_follow_the_guest() {
        let f = 0x9000;
        let mut words = pow_words();
        words.extend([(f, 1), (f + 4, 0x9100), (0x9100, 9), (0x9114, 0), (0x9118, 1.0f32.to_bits()), (0x911c, 2.0f32.to_bits())]);
        let mut m = mem(&words);
        let j = Journal::new(&m);
        assert_eq!(function_value(&j, FPU, f, 0.5f32.to_bits(), 0), Ok(0.25f32.to_bits()));
        assert_eq!(function_value(&j, FPU, f, (-0.5f32).to_bits(), 0), Ok(0.25f32.to_bits()), "an even exponent");
        m.0.insert(0x911c, 0);
        let j = Journal::new(&m);
        assert_eq!(function_value(&j, FPU, f, 0.5f32.to_bits(), 0), Ok(1.0f32.to_bits()), "an exponent near zero is one");
        m.0.insert(0x911c, 0.5f32.to_bits());
        let j = Journal::new(&m);
        assert_eq!(function_value(&j, FPU, f, (-0.5f32).to_bits(), 0), Err(Fallback::Virtual(POW)));
        // Type 10: every control point at zero, so `d23` is not above the
        // tiny and `x` goes to the cubic as it is: `x` squared here.
        m.0.insert(0x9100, 10);
        m.0.insert(POINT_STRIDE + 8, 0x000a_0000);
        for k in 0..8 {
            m.0.insert(0x9114 + 4 * k, 0);
        }
        for (o, v) in [(0x34, 0), (0x38, 1.0f32.to_bits()), (0x3c, 0), (0x40, 0)] {
            m.0.insert(0x9100 + o, v);
        }
        let j = Journal::new(&m);
        assert_eq!(function_value(&j, FPU, f, 0.5f32.to_bits(), 0), Ok(0.25f32.to_bits()));
    }

    #[test]
    fn the_types_six_and_eight_are_zero_and_zero_is_x() {
        let f = 0x9000;
        let mut m = mem(&[(f, 1), (f + 4, 0x9100), (ONE, 1.0f32.to_bits())]);
        m.0.insert(0x9100, 6);
        let j = Journal::new(&m);
        assert_eq!(function_value(&j, FPU, f, 0, 0), Ok(0));
        // A constant function is `x`, clamped.
        m.0.insert(0x9100, 0);
        let j = Journal::new(&m);
        assert_eq!(function_value(&j, FPU, f, 0.25f32.to_bits(), 0), Ok(0.25f32.to_bits()));
        assert_eq!(function_value(&j, FPU, f, 3.0f32.to_bits(), 0), Ok(1.0f32.to_bits()));
        assert_eq!(function_value(&j, FPU, f, (-3.0f32).to_bits(), 0), Ok(0));
    }

    /// Types `2`, `3` and `7` without a table or a second segment: the
    /// ramp is `x` clamped, the cycle is one, the cubic its constant.
    #[test]
    fn the_curve_types_without_a_table_are_their_lines() {
        let f = 0x9000;
        let half = 0.5f32.to_bits();
        let mut m = mem(&[
            (f, 1),
            (f + 4, 0x9100),
            (ONE, 1.0f32.to_bits()),
            (0x9114, 0.25f32.to_bits()),
            (0x9118, 0.75f32.to_bits()),
            (0x911c, 0.125f32.to_bits()),
            (0x9120, 0.625f32.to_bits()),
            (0x9134, 0),
            (0x9138, 0),
            (0x913c, 0),
            (0x9140, half),
        ]);
        m.0.insert(0x9100, 2);
        let j = Journal::new(&m);
        assert_eq!(function_value(&j, FPU, f, half, 0), Ok(half));
        m.0.insert(0x9100, 3);
        let j = Journal::new(&m);
        assert_eq!(function_value(&j, FPU, f, half, 0), Ok(0.625f32.to_bits()));
        m.0.insert(0x9100, 7);
        let j = Journal::new(&m);
        assert_eq!(function_value(&j, FPU, f, 0.25f32.to_bits(), 0), Ok(half));
    }

    #[test]
    fn the_fraction_keeps_the_dividend_sign() {
        assert_eq!(fmod_one(2.75f32.to_bits()), Ok(0.75f32.to_bits()));
        assert_eq!(fmod_one((-2.75f32).to_bits()), Ok((-0.75f32).to_bits()));
        assert_eq!(fmod_one((-3.0f32).to_bits()), Ok(0x8000_0000));
        assert_eq!(fmod_one(0x8000_0000), Ok(0), "a zero is fldz");
        assert_eq!(fmod_one(f32::INFINITY.to_bits()), Err(Fallback::Float));
    }
}
