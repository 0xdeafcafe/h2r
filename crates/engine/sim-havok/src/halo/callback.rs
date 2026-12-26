//! Halo's contact listener `0x00277a00` and the callback `0x00277b80`
//! it calls, with the shape and body reads under them (`0x00277ec0`,
//! `0x00182b90`, `0x001ee410`, `0x000ba1d0`, `0x001c55b0`, `0x00315340`,
//! `0x00183dc0`, `0x00181e90`, `0x00181ee0`). See [`super`].
//!
//! [`listener`] is the contact listener array's `vt[+0x00]`: thiscall, the
//! event on the stack, `ret 4`. A rejected event or an entity pair with a
//! missing entity does nothing. Otherwise, when both bodies are keyframed
//! or dynamic (`+0x48 == 1`), neither motion is class 6 or 7, and the
//! inverse-mass ratio is out of range, the constraint's solver sizes grow
//! (`0x00315340`). Then [`callback`] runs for the entity the walk is for.
//!
//! [`callback`] adds a contact to the other body's component, answers the
//! manager's ID for its property and point, and, for a contact the
//! component's flags and the activity pool allow, creates an activity
//! entry for it. It returns the contact's index, or `-1`.
//!
//! The stack frames the guest builds are the caller's `esp`: the contact
//! record the activity calls read (`+0x38` on `0x00277b80`'s frame) is
//! written there, and nothing else the guest keeps on its stack is.
use super::{
    COMPONENTS, Fallback, Fpu, OBJECT_HEADERS, byte, datum, half, put_byte, put_half, put_word, word,
};
use super::{activity_hold, activity_pool, contact_effects, contact_filter, object_contacts};
use crate::fp::{Arith, Exact};
use crate::jacobian::Fx;
use crate::mem::Journal;
use crate::solver::{finite, load};
use x87::Mode;

/// The event's fields (`commit::event`).
const EVENT_MANAGER: u32 = 0x04;
const EVENT_A: u32 = 0x08;
const EVENT_B: u32 = 0x0c;
const EVENT_OWNER: u32 = 0x10;
const EVENT_ID: u32 = 0x00;
const EVENT_REJECT: u32 = 0x20;

/// `1.0`.
const ONE: u32 = 0x0045_dbc0;
/// The smallest inverse mass the ratio test takes.
const MASS_FLOOR: u32 = 0x0045_dc70;
/// The ratio test's two limits.
const RATIO_LOW: u32 = 0x0054_e870;
const RATIO_HIGH: u32 = 0x0044_541c;
/// The `u16` the tables use for no index (`0xffff`).
const INVALID16: u32 = 0x0054_e898;
/// A zero vector the position reads copy.
const ZERO_VECTOR: u32 = 0x0046_87a4;
/// The tag instance table (`[0x004e3b44]`, `0x10`-byte elements, data at `+8`).
const TAGS: u32 = 0x004e_3b44;
/// The material table's header (`[0x004e034c]`: count `+0x150`, data `+0x154`).
const MATERIALS: u32 = 0x004e_034c;
/// The surface list's shape marker.
const SURFACE_MAGIC: u32 = 0xcabc_abb0;
/// `[0x00480990]` and `[0x00480770]`: the constraint's vtable before and
/// after the contact event grows it.
const CONSTRAINT_PLAIN: u32 = 0x0048_0990;
const CONSTRAINT_EVENT: u32 = 0x0048_0770;

/// A chain longer than this is not a hierarchy the game builds.
const CHAIN: usize = 64;

/// Flags of a `comiss` or `ucomiss`: ZF `0x40`, PF `0x04`, CF `0x01`.
fn ja(f: u32) -> bool {
    f & 0x41 == 0
}

fn comiss(e: &mut Exact, a: u32, b: u32) -> Result<u32, Fallback> {
    simd::comiss(&mut e.mxcsr, a, b).map_err(|_| Fallback::Float)
}

fn ucomiss(e: &mut Exact, a: u32, b: u32) -> Result<u32, Fallback> {
    simd::ucomiss(&mut e.mxcsr, a, b).map_err(|_| Fallback::Float)
}

/// `test ah, 44h; jnp`: taken when exactly one of ZF and PF is set, which
/// after a `ucomiss` is "equal" (unordered sets both).
fn equal(f: u32) -> bool {
    f & 0x44 == 0x40
}

fn done(e: &Exact) -> Result<(), Fallback> {
    if e.trapped { Err(Fallback::Float) } else { Ok(()) }
}

/// A virtual that is a getter, `mov eax, imm32; ret`: the number it
/// returns.
fn getter(j: &Journal, function: u32) -> Result<u32, Fallback> {
    let b = |k: u32| byte(j, function.wrapping_add(k));
    if b(0)? == 0xb8 && b(5)? == 0xc3 {
        Ok(u32::from(b(1)?) | u32::from(b(2)?) << 8 | u32::from(b(3)?) << 16 | u32::from(b(4)?) << 24)
    } else {
        Err(Fallback::Virtual(function))
    }
}

/// `call [[object] + slot]` where the virtual is a getter.
fn call_getter(j: &Journal, object: u32, slot: u32) -> Result<u32, Fallback> {
    let vt = word(j, object)?;
    getter(j, word(j, vt.wrapping_add(slot))?)
}

/// The value of property `key` in an object's property list (`+0x30` the
/// array of `(key, value)` pairs, `+0x34` its count), or `0`
/// (`0x001cf280` for `0x2001`, `0x001cf300` for `0x2002`).
pub fn property(j: &Journal, object: u32, key: u32) -> Result<u32, Fallback> {
    Ok(find_property(j, object, key)?.unwrap_or(0))
}

/// A list of `(key, value)` properties, walked from its first.
pub trait PropertyList {
    type Error;

    fn count(&mut self) -> Result<i32, Self::Error>;
    /// Selects the first pair of a list that has any.
    fn open(&mut self) -> Result<(), Self::Error>;
    fn key_is(&mut self, index: u32, key: u32) -> Result<bool, Self::Error>;
    fn value(&mut self, index: u32) -> Result<u32, Self::Error>;
    /// Moves on to pair `next`, which is the end of the list at `count`.
    fn advance(&mut self, next: u32, count: i32) -> Result<(), Self::Error>;
}

/// The value of the first property `key`, `None` for a list without one.
pub fn search_properties<L: PropertyList>(list: &mut L, key: u32) -> Result<Option<u32>, L::Error> {
    let count = list.count()?;
    if count <= 0 {
        return Ok(None);
    }
    list.open()?;
    for index in 0..count as u32 {
        if list.key_is(index, key)? {
            return list.value(index).map(Some);
        }
        list.advance(index + 1, count)?;
    }
    Ok(None)
}

struct ObjectProperties<'a, 'j> {
    j: &'a Journal<'j>,
    object: u32,
    pairs: u32,
}

impl PropertyList for ObjectProperties<'_, '_> {
    type Error = Fallback;

    fn count(&mut self) -> Result<i32, Fallback> {
        Ok(word(self.j, self.object.wrapping_add(0x34))? as i32)
    }

    fn open(&mut self) -> Result<(), Fallback> {
        self.pairs = word(self.j, self.object.wrapping_add(0x30))?;
        Ok(())
    }

    fn key_is(&mut self, index: u32, key: u32) -> Result<bool, Fallback> {
        Ok(word(self.j, self.pairs.wrapping_add(8 * index))? == key)
    }

    fn value(&mut self, index: u32) -> Result<u32, Fallback> {
        word(self.j, self.pairs.wrapping_add(8 * index).wrapping_add(4))
    }

    fn advance(&mut self, next: u32, _: i32) -> Result<(), Fallback> {
        // A longer list is not one the game builds.
        if next > 1 << 16 { Err(Fallback::Memory) } else { Ok(()) }
    }
}

/// [`property`], `None` for an object with no such key (so a value of `0`
/// is told from no property).
pub fn find_property(j: &Journal, object: u32, key: u32) -> Result<Option<u32>, Fallback> {
    search_properties(&mut ObjectProperties { j, object, pairs: 0 }, key)
}

/// The root of a collidable: `+0x0c` followed to null.
pub(super) fn root(j: &Journal, mut c: u32) -> Result<u32, Fallback> {
    for _ in 0..CHAIN {
        let parent = word(j, c.wrapping_add(0x0c))?;
        if parent == 0 {
            return Ok(c);
        }
        c = parent;
    }
    Err(Fallback::Memory)
}

/// A root collidable's entity: `+0x20` when its `+0x18` is `1`, else null.
pub(super) fn entity(j: &Journal, root: u32) -> Result<u32, Fallback> {
    if word(j, root.wrapping_add(0x18))? == 1 { word(j, root.wrapping_add(0x20)) } else { Ok(0) }
}

/// `0x00183dc0`, thiscall on a body: its motion's `+0x2c` inverted, `0`
/// for an equal-to-zero mass; the `fld; fstp` round trip through the x87.
fn inverse_mass(j: &Journal, fpu: Fpu, body: u32) -> Result<u32, Fallback> {
    let mut e = Exact::new(fpu.mxcsr);
    let motion = word(j, body.wrapping_add(0x3c))?;
    let mass = word(j, motion.wrapping_add(0x2c))?;
    let f = ucomiss(&mut e, mass, 0)?;
    let inverse = if equal(f) { 0 } else { e.div(word(j, ONE)?, mass) };
    done(&e)?;
    let x = Fx { mode: Mode::from_cw(fpu.control) };
    Ok(x.st(load(inverse)))
}

/// `0x00181e90`, `(xmm0 = a, xmm1 = b)`: whether the ratio `a / b` of two
/// inverse masses at or above the floor is anything but inside the
/// limits.
fn ratio_out_of_range(j: &Journal, fpu: Fpu, a: u32, b: u32) -> Result<bool, Fallback> {
    let mut e = Exact::new(fpu.mxcsr);
    let floor = word(j, MASS_FLOOR)?;
    if ja(comiss(&mut e, floor, a)?) || ja(comiss(&mut e, floor, b)?) {
        return Ok(false);
    }
    let r = e.div(a, b);
    let mut limit = word(j, RATIO_LOW)?;
    if !ja(comiss(&mut e, limit, r)?) {
        limit = word(j, RATIO_HIGH)?;
        if !ja(comiss(&mut e, r, limit)?) {
            limit = r;
        }
    }
    let f = ucomiss(&mut e, limit, r)?;
    done(&e)?;
    Ok(!equal(f))
}

/// `0x00181ee0`, `(eax = A, stack = B, ecx -> out 1, edx -> out 2)`: `out 1`
/// is always `1.0`; `out 2` is `1.0` unless both inverse masses clear the
/// floor and their ratio `r = A / B` is past a limit: `r / low` below the
/// low limit, `high / r` above the high one. Returns `(out 1, out 2)`.
fn ratio_scales(j: &Journal, fpu: Fpu, a: u32, b: u32) -> Result<(u32, u32), Fallback> {
    let mut e = Exact::new(fpu.mxcsr);
    let one = word(j, ONE)?;
    // `jp` and `jnp` after `test ah, 44h` both come to: equal gives `0`.
    let inverse = |e: &mut Exact, body: u32| -> Result<u32, Fallback> {
        let mass = word(j, word(j, body.wrapping_add(0x3c))?.wrapping_add(0x2c))?;
        let f = ucomiss(e, mass, 0)?;
        Ok(if equal(f) { 0 } else { e.div(one, mass) })
    };
    let inverse_a = inverse(&mut e, a)?;
    let inverse_b = inverse(&mut e, b)?;
    let floor = word(j, MASS_FLOOR)?;
    let out_1 = one;
    let mut out_2 = one;
    if !ja(comiss(&mut e, floor, inverse_a)?) && !ja(comiss(&mut e, floor, inverse_b)?) {
        let r = e.div(inverse_a, inverse_b);
        // `comiss r, floor; jbe`: only a ratio above the floor.
        if ja(comiss(&mut e, r, floor)?) {
            let low = word(j, RATIO_LOW)?;
            // `comiss low, r; jbe`: `low <= r` goes on to the high limit.
            if ja(comiss(&mut e, low, r)?) {
                out_2 = e.div(r, low);
            } else {
                let high = word(j, RATIO_HIGH)?;
                if ja(comiss(&mut e, r, high)?) {
                    out_2 = e.div(high, r);
                }
            }
        }
    }
    done(&e)?;
    Ok((out_1, out_2))
}

/// `0x00315340`, cdecl `(manager, A, B, a3, a4)`: when the manager's
/// constraint (`+0x10`) still has its plain vtable, `a3` and `a4` go to its
/// `+0x40` and `+0x44` (in that order when `A` is the constraint's first
/// body, `+0x0c`, else swapped), the island's sizes `(0, 0, 0x88, 0)` are
/// added (`vt[+0x08]`, `0x00315f60`) and the constraint's vtable becomes
/// the event one.
fn grow_constraint(j: &mut Journal, manager: u32, a: u32, a3: u32, a4: u32) -> Result<(), Fallback> {
    let k = manager.wrapping_add(0x10);
    if word(j, k)? != word(j, CONSTRAINT_PLAIN)? {
        return Ok(());
    }
    let (first, second) = if a == word(j, k.wrapping_add(0x0c))? { (a3, a4) } else { (a4, a3) };
    put_word(j, k.wrapping_add(0x40), first)?;
    put_word(j, k.wrapping_add(0x44), second)?;
    let island = word(j, k.wrapping_add(0x14))?;
    crate::commit::island_sizes(j, island, [0, 0, 0x88, 0]).map_err(|_| Fallback::Virtual(island))?;
    let event = word(j, CONSTRAINT_EVENT)?;
    put_word(j, k, event)
}

/// The two rigid bodies of a contact event, as the listener finds them
/// (each collidable's root, then its entity), or `None` when the event is
/// already rejected or either side has no entity.
pub fn event_bodies(j: &Journal, event: u32) -> Result<Option<(u32, u32)>, Fallback> {
    if word(j, event.wrapping_add(EVENT_REJECT))? == 1 {
        return Ok(None);
    }
    let a = entity(j, root(j, word(j, event.wrapping_add(EVENT_A))?)?)?;
    let b = entity(j, root(j, word(j, event.wrapping_add(EVENT_B))?)?)?;
    Ok((a != 0 && b != 0).then_some((a, b)))
}

/// Halo's contact listener `0x00277a00`: thiscall on the listener object
/// (`this`; the callback's object is `this - 4`), the event on the stack,
/// `ret 4`. `esp` is the stack pointer at the entry.
pub fn listener(j: &mut Journal, fpu: Fpu, this: u32, event: u32, esp: u32) -> Result<(), Fallback> {
    listener_with(j, fpu, &mut activity_hold::NoCalls, this, event, esp)
}

/// [`listener`] with the activity holds' calls out (the effect code,
/// [`activity_hold::Calls`]) made through `calls`, each announced at
/// retail's stack ([`activity_hold::Calls::site`]).
pub fn listener_with(j: &mut Journal, fpu: Fpu, calls: &mut dyn activity_hold::Calls, this: u32, event: u32, esp: u32) -> Result<(), Fallback> {
    if word(j, event.wrapping_add(EVENT_REJECT))? == 1 {
        return Ok(());
    }
    let ent_a = entity(j, root(j, word(j, event.wrapping_add(EVENT_A))?)?)?;
    let ent_b = entity(j, root(j, word(j, event.wrapping_add(EVENT_B))?)?)?;
    if ent_a == 0 || ent_b == 0 {
        return Ok(());
    }
    // A game's contact filter ([`contact_filter`]): a refused contact is
    // rejected, and the commit takes it out of its manager. The guest
    // listener gets the same test from a hook at its entry
    // (`HAVOK_CONTACT_LISTENER`, [`event_bodies`]).
    if contact_filter::rejects(j, ent_a, ent_b)? {
        return put_word(j, event.wrapping_add(EVENT_REJECT), 1);
    }
    let one = word(j, ONE)?;
    let (mut out_1, mut out_2) = (one, one);
    // Both bodies' `+0x48` is `1`, and neither motion is class 6 or 7: A's
    // `== 6`, A's `== 7`, B's `== 6`, B's `== 7`, each a getter.
    let mut ordinary = byte(j, ent_a.wrapping_add(0x48))? == 1 && byte(j, ent_b.wrapping_add(0x48))? == 1;
    if ordinary {
        for e in [ent_a, ent_b] {
            let class = call_getter(j, word(j, e.wrapping_add(0x3c))?, 0x18)?;
            ordinary &= class != 6 && class != 7;
            if !ordinary {
                break;
            }
        }
    }
    if ordinary {
        let inverse_b = inverse_mass(j, fpu, ent_b)?;
        let inverse_a = inverse_mass(j, fpu, ent_a)?;
        if ratio_out_of_range(j, fpu, inverse_a, inverse_b)? {
            (out_1, out_2) = ratio_scales(j, fpu, ent_a, ent_b)?;
            let manager = word(j, event.wrapping_add(EVENT_MANAGER))?;
            grow_constraint(j, manager, ent_a, out_2, out_1)?;
        }
    }
    let id = u32::from(half(j, event.wrapping_add(EVENT_ID))?);
    let manager = word(j, event.wrapping_add(EVENT_MANAGER))?;
    let a = word(j, event.wrapping_add(EVENT_A))?;
    let b = word(j, event.wrapping_add(EVENT_B))?;
    let object = this.wrapping_sub(4);
    // The callback's entry: three registers saved, `0xc` reserved, then
    // ten arguments and the return address.
    let entry = esp.wrapping_sub(0x1c).wrapping_sub(0x28).wrapping_sub(4);
    let args = if word(j, event.wrapping_add(EVENT_OWNER))? == ent_a {
        Args { object, side: 0, scale: out_2, manager, id, self_coll: a, other_coll: b, self_entity: ent_a, other_entity: ent_b, other_shape_coll: b }
    } else {
        Args { object, side: 1, scale: out_1, manager, id, self_coll: b, other_coll: a, self_entity: ent_b, other_entity: ent_a, other_shape_coll: a }
    };
    callback_with(j, fpu, calls, &args, entry).map(|_| ())
}

/// `0x00277b80`'s ten arguments by what they are: `arg0` the listener's
/// object, `arg1` which side the owner is, `arg2` its scale, `arg3` the
/// contact manager, `arg4` the event's ID, `arg5` its collidable, `arg6`
/// the other's, `arg7` its entity, `arg8` the other's, `arg9` the other's
/// collidable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Args {
    pub object: u32,
    pub side: u32,
    pub scale: u32,
    pub manager: u32,
    pub id: u32,
    pub self_coll: u32,
    pub other_coll: u32,
    pub self_entity: u32,
    pub other_entity: u32,
    pub other_shape_coll: u32,
}

/// `0x001c55b0`, `(edx = collidable)`: walking up from the collidable, the
/// key (`+4`) of the one below the first parent whose shape is the
/// surface list's, or `-1`.
fn surface_key(j: &Journal, coll: u32) -> Result<u32, Fallback> {
    let mut edx = coll;
    let mut ecx = word(j, edx.wrapping_add(0x0c))?;
    if ecx == 0 {
        return Ok(u32::MAX);
    }
    for _ in 0..CHAIN {
        let shape = word(j, ecx)?;
        if word(j, shape.wrapping_add(8))? == SURFACE_MAGIC {
            break;
        }
        edx = ecx;
        ecx = word(j, edx.wrapping_add(0x0c))?;
        if ecx == 0 {
            break;
        }
    }
    if word(j, edx.wrapping_add(0x0c))? == 0 {
        return Ok(u32::MAX);
    }
    word(j, edx.wrapping_add(4))
}

/// `0x001ee410`, `(edx = polygon shape)`: the shape's material index, the
/// `u16` the call stores.
fn polygon_material(j: &Journal, shape: u32) -> Result<u16, Fallback> {
    let invalid = half(j, INVALID16)?;
    let tag = word(j, shape.wrapping_add(0x1c))?;
    if tag != u32::MAX {
        let tags = word(j, TAGS)?;
        let instance = word(j, tags.wrapping_add((tag & 0xffff) << 4).wrapping_add(8))?;
        let row = i32::from(half(j, shape.wrapping_add(0x18))? as i16);
        let table = word(j, instance.wrapping_add(0x5c))?;
        return half(j, table.wrapping_add((row as u32).wrapping_mul(20)).wrapping_add(0x10));
    }
    let row = half(j, shape.wrapping_add(0x18))?;
    if row == 0xffff {
        return Ok(invalid);
    }
    let table = word(j, word(j, 0x004e_0348)?.wrapping_add(0x10))?;
    half(j, table.wrapping_add((i32::from(row as i16) as u32).wrapping_mul(20)).wrapping_add(8))
}

/// A shape's surface numbers: the `u16` id and the two floats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Surface {
    id: u16,
    first: u32,
    second: u32,
}

/// `0x00182b90`, thiscall on the shape with the entity in eax.
fn surface(j: &Journal, shape: u32, entity: u32) -> Result<Surface, Fallback> {
    let mut esi = shape;
    if call_getter(j, esi, 0x14)? == 0x17 {
        esi = word(j, esi.wrapping_add(0x30))?;
    }
    let default = |j: &Journal| -> Result<Surface, Fallback> {
        Ok(Surface { id: half(j, INVALID16)?, first: word(j, ONE)?, second: 0 })
    };
    if call_getter(j, esi, 0x14)? == 0x18 {
        let index = polygon_material(j, esi)?;
        let mut record = 0;
        if index != 0xffff && (index as i16) >= 0 {
            let table = word(j, MATERIALS)?;
            let count = word(j, table.wrapping_add(0x150))?;
            if (i32::from(index as i16)) < count as i32 {
                let data = word(j, table.wrapping_add(0x154))?;
                record = data.wrapping_add(u32::from(index).wrapping_mul(0xb4));
            }
        }
        let id = polygon_material(j, esi)?;
        return Ok(Surface { id, first: word(j, record.wrapping_add(0x1c))?, second: word(j, record.wrapping_add(0x20))? });
    }
    let v8 = word(j, esi.wrapping_add(8))?;
    if v8 != 0 {
        let clamped = if (v8 as i32) < 1 { 1 } else if (v8 as i32) > 0x10 { 0x10 } else { v8 };
        if clamped != v8 {
            return Ok(Surface { id: half(j, v8.wrapping_add(6))?, first: word(j, v8.wrapping_add(0x0c))?, second: word(j, v8.wrapping_add(0x10))? });
        }
    }
    if entity == 0 {
        return default(j);
    }
    let handle = property(j, entity, 0x2001)?;
    if handle == u32::MAX {
        return default(j);
    }
    let component = datum(j, COMPONENTS, handle, 0xa0)?;
    let object_handle = word(j, component.wrapping_add(8))?;
    let header = datum(j, OBJECT_HEADERS, object_handle, 12)?;
    let kind = byte(j, header.wrapping_add(3))?;
    let (low, flag_at) = match kind {
        0 => (0x280, 0x10a),
        0x0c => (0xf0, 0x10a),
        _ => return default(j),
    };
    let object = word(j, header.wrapping_add(8))?;
    let tag_handle = word(j, object)?;
    let flags = byte(j, object.wrapping_add(flag_at))?;
    let tags = word(j, TAGS)?;
    let tag = word(j, tags.wrapping_add((tag_handle & 0xffff) << 4).wrapping_add(8))?;
    let at = if (flags >> 2) & 1 != 0 { tag.wrapping_add(low + 2) } else { tag.wrapping_add(low) };
    Ok(Surface { id: half(j, at)?, first: word(j, entity.wrapping_add(0x4c))?, second: word(j, entity.wrapping_add(0x50))? })
}

/// `0x000ba1d0`'s linear velocity read, `(eax = object handle)`: the
/// root's body's motion `+0x40` (a zero vector for a flagged root), or
/// the root's own `+0x88` when it has no body.
fn velocity(j: &Journal, handle: u32) -> Result<[u32; 3], Fallback> {
    let headers = word(j, OBJECT_HEADERS)?;
    let table = word(j, headers.wrapping_add(0x44))?;
    let object_of = |j: &Journal, h: u32| word(j, table.wrapping_add((h & 0xffff).wrapping_mul(12)).wrapping_add(8));
    let mut edx = handle;
    if handle != u32::MAX {
        let mut eax = handle;
        for _ in 0..CHAIN {
            edx = eax;
            eax = word(j, object_of(j, eax)?.wrapping_add(0x14))?;
            if eax == u32::MAX {
                break;
            }
        }
    }
    let root_object = object_of(j, edx)?;
    let vec3 = |j: &Journal, at: u32| -> Result<[u32; 3], Fallback> {
        Ok([word(j, at)?, word(j, at.wrapping_add(4))?, word(j, at.wrapping_add(8))?])
    };
    let component_handle = word(j, root_object.wrapping_add(0xb4))?;
    if component_handle != u32::MAX {
        let component = datum(j, COMPONENTS, component_handle, 0xa0)?;
        let index = byte(j, component.wrapping_add(0x18))? as i8;
        let count = word(j, component.wrapping_add(0x74))? as i32;
        if index >= 0 && i32::from(index) < count {
            if byte(j, root_object.wrapping_add(0xc1))? & 1 != 0 {
                return vec3(j, word(j, ZERO_VECTOR)?);
            }
            let bodies = word(j, component.wrapping_add(0x70))?;
            let body = word(j, bodies.wrapping_add((index as u32).wrapping_mul(0x60)).wrapping_add(0x40))?;
            if byte(j, body.wrapping_add(0x40))? != 0 {
                return vec3(j, word(j, ZERO_VECTOR)?);
            }
            let motion = word(j, body.wrapping_add(0x3c))?;
            return vec3(j, motion.wrapping_add(0x40));
        }
    }
    vec3(j, root_object.wrapping_add(0x88))
}

/// `0x00277ec0`: the two surface scales and ids of a pair. Returns the ids
/// `[self, other]`, `*arg0` and `*arg1` (the guest's `P2` and `P1`).
struct Scales {
    ids: [u16; 2],
    first: u32,
    second: u32,
}

fn scales(j: &Journal, fpu: Fpu, colls: [u32; 2], keys: [u32; 2]) -> Result<Scales, Fallback> {
    let mut ids = [0u16; 2];
    let mut firsts = [0u32; 2];
    let mut seconds = [0u32; 2];
    for i in 0..2 {
        let shape = word(j, colls[i])?;
        let ent = entity(j, root(j, colls[i])?)?;
        let s = surface(j, shape, ent)?;
        ids[i] = s.id;
        firsts[i] = s.first;
        seconds[i] = s.second;
    }
    let x = Fx { mode: Mode::from_cw(fpu.control) };
    let mut e = Exact::new(fpu.mxcsr);
    let squares = |x: &Fx, a: u32, b: u32| -> Result<u32, Fallback> {
        if !finite(a) || !finite(b) {
            return Err(Fallback::Float);
        }
        let p = x.mul(load(a), load(b));
        Ok(x.st(x87::sqrt(p, x.mode).0))
    };
    let ordinary = |j: &Journal| -> Result<Option<u32>, Fallback> {
        let (ea, eb) = (keys[0], keys[1]);
        if ea == u32::MAX || eb == u32::MAX {
            return Ok(None);
        }
        let ca = datum(j, COMPONENTS, ea, 0xa0)?;
        let cb = datum(j, COMPONENTS, eb, 0xa0)?;
        let headers = word(j, OBJECT_HEADERS)?;
        let table = word(j, headers.wrapping_add(0x44))?;
        let kind = |j: &Journal, c: u32| -> Result<u8, Fallback> {
            let h = word(j, c.wrapping_add(8))?;
            byte(j, table.wrapping_add((h & 0xffff).wrapping_mul(12)).wrapping_add(3))
        };
        let (ta, tb) = (kind(j, ca)?, kind(j, cb)?);
        Ok(match (ta, tb) {
            (0, 1) => Some(word(j, cb.wrapping_add(8))?),
            (1, 0) => Some(word(j, ca.wrapping_add(8))?),
            _ => None,
        })
    };
    if let Some(handle) = ordinary(j)? {
        let v = velocity(j, handle)?;
        let zz = e.mul(v[2], v[2]);
        let yy = e.mul(v[1], v[1]);
        let zy = e.add(zz, yy);
        let xx = e.mul(v[0], v[0]);
        let sum = e.add(zy, xx);
        let one = word(j, ONE)?;
        let f = comiss(&mut e, sum, one)?;
        done(&e)?;
        if ja(f) {
            return Ok(Scales { ids, first: 0, second: one });
        }
    }
    Ok(Scales { ids, first: squares(&x, firsts[0], firsts[1])?, second: squares(&x, seconds[0], seconds[1])? })
}

/// `0x00277b80`, stdcall, ten arguments ([`Args`]), `ret 0x28`; `esp` is
/// the stack pointer at the entry (at the return address). Returns eax: the
/// contact's index in the component's array, or `-1`.
pub fn callback(j: &mut Journal, fpu: Fpu, a: &Args, esp: u32) -> Result<u32, Fallback> {
    callback_with(j, fpu, &mut activity_hold::NoCalls, a, esp)
}

/// [`callback`] with the holds' calls out made through `calls`: retail
/// enters `0x001d0400` at `esp - 0xb0`, `0x001d5500` at `esp - 0x80` and
/// `0x002264a0` at `esp - 0x84`, and the entries below pass the stack on
/// ([`object_contacts::add_contact_at`], [`activity_pool::make_room_at`],
/// [`activity_pool::create_entry_at`]).
pub fn callback_with(j: &mut Journal, fpu: Fpu, calls: &mut dyn activity_hold::Calls, a: &Args, esp: u32) -> Result<u32, Fallback> {
    // The frame after `sub esp, 0x68` and four pushes.
    let frame = esp.wrapping_sub(0x78);
    // The other collidable's properties `0x2001` and `0x2002`, then the
    // other entity's.
    let l10 = property(j, a.other_coll, 0x2001)?;
    let l34 = property(j, a.other_coll, 0x2002)?;
    let handle = property(j, a.other_entity, 0x2001)?;
    let l30 = property(j, a.other_entity, 0x2002)?;
    let components = word(j, word(j, COMPONENTS)?.wrapping_add(0x44))?;
    let component = components.wrapping_add((l10 & 0xffff).wrapping_mul(0xa0));
    // Bit 12 of the component's flags: no contact.
    if (word(j, component.wrapping_add(4))? >> 12) & 1 != 0 {
        return Ok(u32::MAX);
    }
    // The other entity's component, and its object handle.
    let (second, second_object) = if handle != u32::MAX {
        let p = components.wrapping_add((handle & 0xffff).wrapping_mul(0xa0));
        if p == 0 { (0, u32::MAX) } else { (p, word(j, p.wrapping_add(8))?) }
    } else {
        (0, u32::MAX)
    };
    let s = scales(j, fpu, [a.self_coll, a.other_coll], [l10, handle])?;
    // A polygon shape on the other collidable: its flag byte and `+0x10`.
    let mut ear = u32::MAX;
    let mut flag_byte = 0u32;
    let shape = word(j, a.other_shape_coll)?;
    if call_getter(j, shape, 0x14)? == 0x18 {
        let shape = word(j, a.other_shape_coll)?;
        flag_byte = u32::from(byte(j, shape.wrapping_add(0x1a))?);
        ear = word(j, shape.wrapping_add(0x10))?;
    }
    let key = surface_key(j, a.other_coll)?;
    let mut index = u32::MAX;
    if word(j, component.wrapping_add(4))? & 1 != 0 {
        // `0x001d0400`: thirteen arguments, `a0` the component.
        let args = object_contacts::AddArgs {
            component,
            field_0: a.id,
            handle: key,
            field_c: ear,
            alt_body: second_object,
            flags: flag_byte,
            props_a: a.self_entity,
            props_b: a.other_entity,
            f3c: s.first,
            f40: s.second,
            half_10: u32::from(s.ids[0]),
            half_12: u32::from(s.ids[1]),
        };
        index = object_contacts::add_contact_at(j, fpu, calls, &args, esp.wrapping_sub(0xb0))?;
    }
    if index == u32::MAX {
        return Ok(index);
    }
    let entry = word(j, component.wrapping_add(0x88))?.wrapping_add(index.wrapping_mul(0x48));
    let response = property(j, a.self_entity, 0x2002)?;
    contact_effects::contact_response(j, fpu, &mut super::calls::Manager, entry, a.manager, 1, a.side as u8, l10, response)?;
    // The activity record on the frame (`0x002055f0`), then its holders.
    let record = frame.wrapping_add(0x38);
    fill_record(j, record, entry, [l10, l34, u32::from(s.ids[0]), handle, l30, u32::from(s.ids[1])])?;
    let mut activity = activity_hold::first_hold(j, fpu, component, record, 1)?;
    if activity == u32::MAX {
        if second != 0 && activity_hold::first_hold(j, fpu, second, record, 0)? != activity {
            return Ok(index);
        }
        if !activity_hold::both_flagged(j, l10, handle)? {
            return Ok(index);
        }
        let distance = activity_pool::nearest_player_distance(j, fpu, record.wrapping_add(0x1c), 1)?;
        if !activity_pool::make_room_at(j, fpu, calls, l34, component, distance, esp.wrapping_sub(0x80))? {
            return Ok(index);
        }
        activity = activity_pool::create_entry_at(j, fpu, calls, record, 1, esp.wrapping_sub(0x84))?;
        contact_effects::append_handle(j, component, activity)?;
        if activity == u32::MAX {
            return Ok(index);
        }
    }
    let held = datum(j, super::ACTIVITY, activity, 0xa0)?;
    put_word(j, entry.wrapping_add(8), activity)?;
    let count = half(j, held.wrapping_add(8))?.wrapping_add(1);
    put_half(j, held.wrapping_add(8), count)?;
    Ok(index)
}

/// `0x002055f0` as `0x00277b80` calls it: the activity record on its frame
/// from the contact's entry (`+0x1c` and `+0x28` vectors) and six words: the
/// first two properties of the other collidable, the entry's surface id,
/// the other entity's two properties and the other surface's id; a byte
/// `1` first, `-1` at `+0x34`, `0` at `+0x38` and `-1` halves at `+0x3a`
/// and `+0x3c`.
fn fill_record(j: &mut Journal, record: u32, entry: u32, words: [u32; 6]) -> Result<(), Fallback> {
    put_byte(j, record, 1)?;
    put_word(j, record.wrapping_add(4), words[0])?;
    put_word(j, record.wrapping_add(8), words[1])?;
    put_half(j, record.wrapping_add(0x0c), words[2] as u16)?;
    put_word(j, record.wrapping_add(0x10), words[3])?;
    put_word(j, record.wrapping_add(0x14), words[4])?;
    put_half(j, record.wrapping_add(0x18), words[5] as u16)?;
    for k in 0..3 {
        let v = word(j, entry.wrapping_add(0x1c + 4 * k))?;
        put_word(j, record.wrapping_add(0x1c + 4 * k), v)?;
    }
    for k in 0..3 {
        let v = word(j, entry.wrapping_add(0x28 + 4 * k))?;
        put_word(j, record.wrapping_add(0x28 + 4 * k), v)?;
    }
    put_word(j, record.wrapping_add(0x34), u32::MAX)?;
    put_byte(j, record.wrapping_add(0x38), 0)?;
    put_half(j, record.wrapping_add(0x3a), 0xffff)?;
    put_half(j, record.wrapping_add(0x3c), 0xffff)
}

