//! A contact point's removal (docs/engine/sim-havok/havok-convex.md, "Halo's contact
//! callback"): the contact manager's `vt[+8]` and what it calls, down to
//! Halo's removal listener, which takes the contact out of the component's
//! contact array.
//!
//! | Guest | Here | What |
//! |---|---|---|
//! | `0x00318e60` | [`remove`], [`remove_with`] | the manager's remove: walks, the point, the island |
//! | `0x003183b0` | [`world_walk`] | the world's contact listeners, `vt[+4]` |
//! | `0x00315d90` | [`entity_walk`] | one entity's listeners, `vt[+4]` |
//! | `0x003182b0` | [`constraint_walk`] | the world's constraint listeners, `vt[+0xc]` |
//! | `0x0031bc90` | [`remove_point`] | a point out of the constraint, the island's sizes down |
//! | `0x0030ca30` | [`world_remove`] | the island's remove after the constraint listeners |
//! | `0x00316060` | [`island_remove`], [`island_remove_with`] | the constraint out of the island |
//! | `0x00315fb0` | [`island_unsize`] | the island's sizes taken back |
//! | `0x00278030` | [`contact_removal`] | Halo's removal listener |
//! | `0x001d05d0` | [`matching_contact`] | the component's contact for the pair |
//!
//! A listener in an array runs here only when its `vt[+4]` is `0x00278030`;
//! any other, and a constraint's destructor, is a call out
//! ([`Calls::object_call`]). [`remove`] makes none ([`NoCalls`]: the
//! slot's value as [`Fallback::Virtual`], which discards the journal);
//! [`remove_with`] names retail's stack for each call out, the contact
//! release's effect calls included, so a replaying caller
//! ([`super::resume::removal`]) runs them in the guest.

use super::activity_hold::{Calls, NoCalls};
use super::{Fallback, Fpu, byte, callback, half, object_contacts, put_byte, put_half, put_word, word};
use crate::mem::Journal;

/// The manager's `vt[+8]`, `0x00318e60`.
pub const MANAGER_REMOVE: u32 = 0x0031_8e60;
/// `0x00278030`.
pub const REMOVAL_LISTENER: u32 = 0x0027_8030;
/// The island's `vt[+4]`, `0x00316060`.
pub const ISLAND_REMOVE: u32 = 0x0031_6060;
/// The island's `vt[+0xc]`, `0x00315fb0`.
pub const ISLAND_UNSIZE: u32 = 0x0031_5fb0;
/// The manager's constraint's `vt[+0x28]`, `0x0031bd90`: the island sizes
/// for its point count ([`crate::commit::contact_sizes`]).
pub const CONSTRAINT_SIZES: u32 = 0x0031_bd90;

/// Entries one walk or loop may take before it is not the game's.
const BOUND: u32 = 1 << 16;

/// The removal event the manager builds at `0x00318e60`: the ID (half),
/// the manager, the two entities and the walk's entity.
pub mod event {
    pub const ID: u32 = 0x00;
    pub const MANAGER: u32 = 0x04;
    pub const ENTITY_A: u32 = 0x08;
    pub const ENTITY_B: u32 = 0x0c;
    pub const ENTITY: u32 = 0x10;
    /// From the frame's entry `esp` (the return address) back to the
    /// event: `0x14` bytes.
    pub const BELOW_ENTRY: u32 = 0x14;
}

/// Where retail makes the listener calls of a walk: the listener's entry
/// `esp` and its return address, when the calls out run in the guest.
type Site = Option<(u32, u32)>;

/// A listener's call: `vt[slot]` run with `arg`. Only [`REMOVAL_LISTENER`]
/// at `vt[+4]` is transcribed; any other is `calls`' object call
/// ([`Calls::object_call`]), named at `at` first.
fn dispatch(j: &mut Journal, fpu: Fpu, calls: &mut dyn Calls, listener: u32, slot: u32, arg: u32, at: Site) -> Result<(), Fallback> {
    let vt = word(j, listener)?;
    let target = word(j, vt.wrapping_add(slot))?;
    if slot == 4 && target == REMOVAL_LISTENER {
        return contact_removal_in(j, fpu, calls, arg, at.map(|(esp, _)| esp));
    }
    if let Some((esp, ret)) = at {
        calls.site(esp, ret);
    }
    calls.object_call(j, target, listener, arg).map(|_| ())
}

/// The null entries of the pointer array whose data pointer is the word at
/// `array` and count the word after it, taken out from the top down, each
/// later entry moving down one.
pub(super) fn compact(j: &mut Journal, array: u32) -> Result<(), Fallback> {
    let count_at = array.wrapping_add(4);
    let mut i = (word(j, count_at)? as i32).wrapping_sub(1);
    let mut steps = 0u32;
    while i >= 0 {
        steps += 1;
        if steps > BOUND {
            return Err(Fallback::Memory);
        }
        let data = word(j, array)?;
        if word(j, data.wrapping_add((i as u32) << 2))? == 0 {
            let new = word(j, count_at)?.wrapping_sub(1);
            put_word(j, count_at, new)?;
            if i < new as i32 {
                let mut at = i as u32;
                loop {
                    let data = word(j, array)?;
                    let next = word(j, data.wrapping_add((at << 2).wrapping_add(4)))?;
                    put_word(j, data.wrapping_add(at << 2), next)?;
                    at = at.wrapping_add(1);
                    if (at as i32) >= word(j, count_at)? as i32 {
                        break;
                    }
                    if at > BOUND {
                        return Err(Fallback::Memory);
                    }
                }
            }
        }
        i -= 1;
    }
    Ok(())
}

/// A listener array walked from the last entry down, each non-null one
/// called through `vt[slot]`, then compacted.
fn walk(j: &mut Journal, fpu: Fpu, calls: &mut dyn Calls, array: u32, slot: u32, arg: u32, at: Site) -> Result<(), Fallback> {
    let mut i = (word(j, array.wrapping_add(4))? as i32).wrapping_sub(1);
    let mut steps = 0u32;
    while i >= 0 {
        steps += 1;
        if steps > BOUND {
            return Err(Fallback::Memory);
        }
        let data = word(j, array)?;
        let listener = word(j, data.wrapping_add((i as u32) << 2))?;
        if listener != 0 {
            dispatch(j, fpu, calls, listener, slot, arg, at)?;
        }
        i -= 1;
    }
    compact(j, array)
}

/// `0x003183b0`, cdecl `(world, event)`: the event's entity is cleared,
/// then the world's contact listeners (`+0xb4`, count `+0xb8`) are walked.
/// `esp` is its entry's when the calls out run in the guest: each listener
/// is entered at `esp - 0x14`, returning to `0x003183e3`.
pub fn world_walk(j: &mut Journal, fpu: Fpu, calls: &mut dyn Calls, world: u32, event: u32, esp: Option<u32>) -> Result<(), Fallback> {
    put_word(j, event.wrapping_add(event::ENTITY), 0)?;
    walk(j, fpu, calls, world.wrapping_add(0xb4), 4, event, esp.map(|e| (e.wrapping_sub(0x14), 0x0031_83e3)))
}

/// `0x00315d90`, cdecl `(entity, event)`: the event's entity is set, then
/// the entity's listeners (`+0x60`, count `+0x64`) are walked, each
/// entered at `esp - 0x14` returning to `0x00315db4`.
pub fn entity_walk(j: &mut Journal, fpu: Fpu, calls: &mut dyn Calls, entity: u32, event: u32, esp: Option<u32>) -> Result<(), Fallback> {
    put_word(j, event.wrapping_add(event::ENTITY), entity)?;
    walk(j, fpu, calls, entity.wrapping_add(0x60), 4, event, esp.map(|e| (e.wrapping_sub(0x14), 0x0031_5db4)))
}

/// `0x003182b0`, cdecl `(world, constraint)`: the world's constraint
/// listeners (`+0x60`, count `+0x64`) walked through `vt[+0xc]`, each
/// entered at `esp - 0x14` returning to `0x003182d1`.
pub fn constraint_walk(j: &mut Journal, fpu: Fpu, calls: &mut dyn Calls, world: u32, constraint: u32, esp: Option<u32>) -> Result<(), Fallback> {
    walk(j, fpu, calls, world.wrapping_add(0x60), 0x0c, constraint, esp.map(|e| (e.wrapping_sub(0x14), 0x0031_82d1)))
}

/// `0x00315fb0`, thiscall on the island, `(constraint, sizes)`, `ret 8`:
/// `s1`, `s2` and `s3` taken from its `+0x0c`, `+0x10` and `+0x18`.
pub fn island_unsize(j: &mut Journal, island: u32, s: [u32; 4]) -> Result<(), Fallback> {
    let vt = word(j, island)?;
    let target = word(j, vt.wrapping_add(0x0c))?;
    if target != ISLAND_UNSIZE {
        return Err(Fallback::Virtual(target));
    }
    for (offset, size) in [(0x0c, s[1]), (0x10, s[2]), (0x18, s[3])] {
        let at = island.wrapping_add(offset);
        let held = word(j, at)?;
        put_word(j, at, held.wrapping_sub(size))?;
    }
    Ok(())
}

/// `0x0031bc90`, thiscall on the constraint, `(id)`, `ret 4`: the ID's
/// point (`+0x20` the ID map) leaves the properties array (`+0x90`,
/// `0x1c` bytes each, count `+0x94`), later ones move down, the map's
/// later indices drop by one, and the island gives back the sizes.
pub fn remove_point(j: &mut Journal, constraint: u32, id: u32) -> Result<(), Fallback> {
    let k = constraint;
    let map = word(j, k.wrapping_add(0x20))?;
    let slot = map.wrapping_add(id & 0xffff);
    let index = byte(j, slot)? as u32;
    put_byte(j, slot, 0xff)?;
    let count = word(j, k.wrapping_add(0x94))?;
    let mut sizes = [0u32; 4];
    if count == 2 {
        sizes[2] = 4;
        sizes[1] = 0x20;
        sizes[3] = 1;
    }
    let last = count.wrapping_sub(1);
    if (index as i32) < (last as i32) {
        let n = last.wrapping_sub(index);
        if n > BOUND {
            return Err(Fallback::Memory);
        }
        for i in 0..n {
            let base = word(j, k.wrapping_add(0x90))?;
            let to = base.wrapping_add(index.wrapping_add(i).wrapping_mul(0x1c));
            for w in 0..7 {
                let v = word(j, to.wrapping_add(0x1c + 4 * w))?;
                put_word(j, to.wrapping_add(4 * w), v)?;
            }
        }
    }
    let base = word(j, k.wrapping_add(0x90))?;
    put_half(j, base.wrapping_add(index.wrapping_mul(0x1c)).wrapping_add(0x18), 0)?;
    put_word(j, k.wrapping_add(0x94), last)?;
    let held = word(j, k.wrapping_add(0x38))?;
    put_word(j, k.wrapping_add(0x38), held.wrapping_sub(1))?;
    let mut i = (word(j, k.wrapping_add(0x24))? as i32).wrapping_sub(1);
    let mut steps = 0u32;
    while i >= 0 {
        steps += 1;
        if steps > BOUND {
            return Err(Fallback::Memory);
        }
        let at = word(j, k.wrapping_add(0x20))?.wrapping_add(i as u32);
        let v = byte(j, at)?;
        if v != 0xff && (v as u32 as i32) > index as i32 {
            put_byte(j, at, v.wrapping_sub(1))?;
        }
        i -= 1;
    }
    sizes[1] = sizes[1].wrapping_add(0x30);
    sizes[2] = sizes[2].wrapping_add(4);
    sizes[3] = sizes[3].wrapping_add(1);
    let island = word(j, k.wrapping_add(0x14))?;
    island_unsize(j, island, sizes)?;
    let flags = word(j, k.wrapping_add(0x50))?;
    put_word(j, k.wrapping_add(0x50), flags | 5)
}

/// `0x00279740`, cdecl `(object)`: whether the pointer lies in the
/// reserved range from `0x80061000` up by the length `[0x54771c]` when the
/// byte `[0x5476f8]` is set.
pub(super) fn reserved(j: &Journal, p: u32) -> Result<bool, Fallback> {
    const BASE: u32 = 0x8006_1000;
    if (p as i32) < BASE as i32 {
        return Ok(false);
    }
    let length = if byte(j, 0x0054_76f8)? != 0 { word(j, 0x0054_771c)? } else { 0 };
    Ok((p as i32) <= BASE.wrapping_add(length) as i32)
}

/// The rows a constraint class's `vt[+0x28]` adds to the contact
/// constraint's sizes (`commit::CLASS_SIZES`): `0x0031bd90` none, the
/// event constraint's `0x00315720` `+0x88` and the scaled one's
/// `0x003155f0` `+0x28` to the third size, each after calling
/// `0x0031bd90`. Those are the classes the image builds a contact
/// constraint of; any other is [`Fallback::Virtual`] with its sizes
/// function, a named gap ([`super::gap`]).
pub fn class_rows(sizes_fn: u32) -> Result<u32, Fallback> {
    crate::commit::CLASS_SIZES.iter().find(|c| c.0 == sizes_fn).map(|c| c.1).ok_or_else(|| {
        super::gap("removal: a constraint class the image never builds a contact constraint of");
        Fallback::Virtual(sizes_fn)
    })
}

/// `0x00316060`, thiscall on the island, `(constraint)`, `ret 4`: the
/// constraint leaves the island's constraint array (`+0x58`, count
/// `+0x5c`), its sizes are given back (the constraint's `vt[+0x28]`, one
/// of [`class_rows`]' classes, then the island's `vt[+0xc]`), the island
/// is marked changed (`+0x28`), and the
/// constraint's reference count (`+6`) drops: at zero a constraint not in
/// the reserved range is destroyed through `vt[0]` (thiscall, argument
/// `1`), which is not transcribed: a named gap ([`super::gap`]) here, a
/// call out in [`island_remove_with`].
pub fn island_remove(j: &mut Journal, island: u32, constraint: u32) -> Result<(), Fallback> {
    island_remove_in(j, &mut NoCalls, island, constraint, None)
}

/// [`island_remove`] entered at `esp`: the destructor is `calls`' object
/// call, entered at `esp - 0x24` and returning to `0x003160fb`, after
/// which `0x00316060` returns.
pub fn island_remove_with(j: &mut Journal, calls: &mut dyn Calls, island: u32, constraint: u32, esp: u32) -> Result<(), Fallback> {
    island_remove_in(j, calls, island, constraint, Some(esp))
}

fn island_remove_in(j: &mut Journal, calls: &mut dyn Calls, island: u32, constraint: u32, esp: Option<u32>) -> Result<(), Fallback> {
    let count = word(j, island.wrapping_add(0x5c))?;
    let mut index: i32 = -1;
    if (count as i32) > 0 {
        let data = word(j, island.wrapping_add(0x58))?;
        for i in 0..count {
            if word(j, data.wrapping_add(i << 2))? == constraint {
                index = i as i32;
                break;
            }
            if i > BOUND {
                return Err(Fallback::Memory);
            }
        }
    }
    let new = count.wrapping_sub(1);
    put_word(j, island.wrapping_add(0x5c), new)?;
    let mut at = index;
    if at < new as i32 {
        loop {
            let data = word(j, island.wrapping_add(0x58))?;
            let next = word(j, data.wrapping_add(((at as u32) << 2).wrapping_add(4)))?;
            put_word(j, data.wrapping_add((at as u32) << 2), next)?;
            at = at.wrapping_add(1);
            if at >= word(j, island.wrapping_add(0x5c))? as i32 {
                break;
            }
            if at as u32 > BOUND {
                return Err(Fallback::Memory);
            }
        }
    }
    let vt = word(j, constraint)?;
    let sizes_fn = word(j, vt.wrapping_add(0x28))?;
    let rows = class_rows(sizes_fn)?;
    let n = word(j, constraint.wrapping_add(0x94))?;
    let mut sizes = crate::commit::contact_sizes(n);
    sizes[2] = sizes[2].wrapping_add(rows);
    island_unsize(j, island, sizes)?;
    put_byte(j, island.wrapping_add(0x28), 1)?;
    let references = half(j, constraint.wrapping_add(6))?.wrapping_sub(1);
    put_half(j, constraint.wrapping_add(6), references)?;
    put_word(j, constraint.wrapping_add(0x14), 0)?;
    if references != 0 {
        return Ok(());
    }
    if reserved(j, constraint)? {
        put_half(j, constraint.wrapping_add(6), 1)?;
        return Ok(());
    }
    let destructor = word(j, vt)?;
    let Some(esp) = esp else {
        super::gap("removal: a constraint's last reference (its destructor vt[0])");
        return Err(Fallback::Virtual(destructor));
    };
    calls.site(esp.wrapping_sub(0x24), 0x0031_60fb);
    calls.object_call(j, destructor, constraint, 1).map(|_| ())
}

/// `0x0030ca30`, thiscall on the world, `(out, constraint)`, `ret 8`, with
/// the world's `+0x12c` byte `0` (the caller clears it): the world's
/// constraint listeners run, the island of the constraint's first body
/// (its second when the first has none, `+0x24 == -1`) removes it
/// (`vt[+4]`), and `out`'s byte is `1`.
pub fn world_remove(j: &mut Journal, fpu: Fpu, world: u32, out: u32, constraint: u32) -> Result<(), Fallback> {
    world_remove_in(j, fpu, &mut NoCalls, world, out, constraint, None)
}

/// [`world_remove`] entered at `esp` when it is `Some`, its calls out
/// through `calls`: the constraint walk entered at `esp - 0x14`, the
/// island's remove at `esp - 0x10`.
fn world_remove_in(
    j: &mut Journal,
    fpu: Fpu,
    calls: &mut dyn Calls,
    world: u32,
    out: u32,
    constraint: u32,
    esp: Option<u32>,
) -> Result<(), Fallback> {
    if byte(j, world.wrapping_add(0x12c))? == 1 {
        return Err(Fallback::Virtual(0x0030_ca30));
    }
    let first = word(j, constraint.wrapping_add(0x0c))?;
    let mut island = word(j, first.wrapping_add(0x44))?;
    if word(j, island.wrapping_add(0x24))? == u32::MAX {
        let second = word(j, constraint.wrapping_add(0x10))?;
        island = word(j, second.wrapping_add(0x44))?;
    }
    constraint_walk(j, fpu, calls, world, constraint, esp.map(|e| e.wrapping_sub(0x14)))?;
    let vt = word(j, island)?;
    let target = word(j, vt.wrapping_add(4))?;
    if target != ISLAND_REMOVE {
        return Err(Fallback::Virtual(target));
    }
    island_remove_in(j, calls, island, constraint, esp.map(|e| e.wrapping_sub(0x10)))?;
    put_byte(j, out, 1)
}

/// `0x001d05d0`, `eax = object`, `ecx = other`, `(component, event)`,
/// `ret 8`: the component's contact for the event's ID whose object is
/// `object`'s `0x2001` and whose two key bytes are `other`'s and
/// `object`'s `0x2002` goes out of the contact array
/// ([`object_contacts::remove_contact`]).
pub fn matching_contact(
    j: &mut Journal,
    fpu: Fpu,
    object: u32,
    other: u32,
    component: u32,
    event: u32,
) -> Result<(), Fallback> {
    matching_contact_in(j, fpu, &mut NoCalls, object, other, component, event, None)
}

/// [`matching_contact`] entered at `esp` when it is `Some`: on a match it
/// tail-jumps to `0x001d06c0` with the same entry `esp`, so the contact
/// goes through [`object_contacts::remove_contact_at`] there and its
/// hold's release calls out through `calls`.
#[allow(clippy::too_many_arguments)]
fn matching_contact_in(
    j: &mut Journal,
    fpu: Fpu,
    calls: &mut dyn Calls,
    object: u32,
    other: u32,
    component: u32,
    event: u32,
    esp: Option<u32>,
) -> Result<(), Fallback> {
    let object_2001 = callback::property(j, object, 0x2001)?;
    let other_2002 = callback::property(j, other, 0x2002)?;
    let object_2002 = callback::property(j, object, 0x2002)?;
    let count = word(j, component.wrapping_add(0x8c))?;
    if (count as i32) <= 0 {
        return Ok(());
    }
    let id = half(j, event.wrapping_add(event::ID))?;
    let mut at = word(j, component.wrapping_add(0x88))?;
    for index in 0..count {
        if half(j, at)? == id
            && word(j, at.wrapping_add(0x14))? == object_2001
            && byte(j, at.wrapping_add(0x45))? as i8 as i32 as u32 == other_2002
            && byte(j, at.wrapping_add(0x46))? as i8 as i32 as u32 == object_2002
        {
            return match esp {
                Some(esp) => object_contacts::remove_contact_at(j, fpu, calls, component, index, esp),
                None => object_contacts::remove_contact(j, fpu, component, index),
            };
        }
        at = at.wrapping_add(0x48);
        if index > BOUND {
            return Err(Fallback::Memory);
        }
    }
    Ok(())
}

/// `0x00278030`, stdcall `(event)`, `ret 4`: Halo's removal listener. The
/// entity the walk is at (`event+0x10`) takes its own component's contact
/// array when the component adds contacts (`+4` bit 0).
pub fn contact_removal(j: &mut Journal, fpu: Fpu, event: u32) -> Result<(), Fallback> {
    contact_removal_in(j, fpu, &mut NoCalls, event, None)
}

/// [`contact_removal`] entered at `esp` when it is `Some`: it calls
/// `0x001d05d0` at `esp - 0x1c`.
fn contact_removal_in(j: &mut Journal, fpu: Fpu, calls: &mut dyn Calls, event: u32, esp: Option<u32>) -> Result<(), Fallback> {
    let a = word(j, event.wrapping_add(event::ENTITY_A))?;
    let b = word(j, event.wrapping_add(event::ENTITY_B))?;
    let at = word(j, event.wrapping_add(event::ENTITY))?;
    let (object, other, own) = if at == a { (b, a, a) } else { (a, b, b) };
    let handle = callback::property(j, own, 0x2001)?;
    let component = super::datum(j, super::COMPONENTS, handle, 0xa0)?;
    if byte(j, component.wrapping_add(4))? & 1 == 0 {
        return Ok(());
    }
    matching_contact_in(j, fpu, calls, object, other, component, event, esp.map(|e| e.wrapping_sub(0x1c)))
}

/// `0x00318e60`, thiscall on the manager, `(id)`, `ret 4`; `esp` at the
/// entry. The walks of the world's contact listeners and each entity's,
/// the point out of the constraint, and, when no properties remain, the
/// world's remove (with its `+0x12c` byte held at `0`). eax is
/// the properties count when any remain, else the address of the ID's
/// stack slot (the guest's `out`); edx is the island's `+0x18` after the
/// point's sizes are taken back when properties remain, else the world.
/// It makes no call out ([`NoCalls`]).
pub fn remove(j: &mut Journal, fpu: Fpu, manager: u32, id: u32, esp: u32) -> Result<(u32, u32), Fallback> {
    remove_in(j, fpu, &mut NoCalls, manager, id, esp, false)
}

/// [`remove`] with its calls out through `calls`, each named at retail's
/// stack first ([`Calls::site`]): the walks and the world's remove are
/// entered at `esp - 0x30`, so a listener runs at `esp - 0x44` (Halo's
/// removal listener's `0x001d05d0` at `esp - 0x60`, a contact's release
/// at `esp - 0x74`), a constraint listener at `esp - 0x58` and a
/// constraint's destructor at `esp - 0x64`.
pub fn remove_with(j: &mut Journal, fpu: Fpu, calls: &mut dyn Calls, manager: u32, id: u32, esp: u32) -> Result<(u32, u32), Fallback> {
    remove_in(j, fpu, calls, manager, id, esp, true)
}

fn remove_in(j: &mut Journal, fpu: Fpu, calls: &mut dyn Calls, manager: u32, id: u32, esp: u32, sited: bool) -> Result<(u32, u32), Fallback> {
    let below = sited.then(|| esp.wrapping_sub(0x30));
    let world = word(j, manager.wrapping_add(8))?;
    let entity_b = word(j, manager.wrapping_add(0x20))?;
    let entity_a = word(j, manager.wrapping_add(0x1c))?;
    let ev = esp.wrapping_sub(event::BELOW_ENTRY);
    put_half(j, ev.wrapping_add(event::ID), id as u16)?;
    put_word(j, ev.wrapping_add(event::MANAGER), manager)?;
    put_word(j, ev.wrapping_add(event::ENTITY_A), entity_a)?;
    put_word(j, ev.wrapping_add(event::ENTITY_B), entity_b)?;
    world_walk(j, fpu, calls, world, ev, below)?;
    if word(j, entity_a.wrapping_add(0x64))? != 0 {
        entity_walk(j, fpu, calls, entity_a, ev, below)?;
    }
    if word(j, entity_b.wrapping_add(0x64))? != 0 {
        entity_walk(j, fpu, calls, entity_b, ev, below)?;
    }
    let k = manager.wrapping_add(0x10);
    remove_point(j, k, id)?;
    let properties = word(j, manager.wrapping_add(0xa4))?;
    if properties != 0 {
        let island = word(j, k.wrapping_add(0x14))?;
        return Ok((properties, word(j, island.wrapping_add(0x18))?));
    }
    let world = word(j, manager.wrapping_add(8))?;
    let held = byte(j, world.wrapping_add(0x12c))?;
    put_byte(j, world.wrapping_add(0x12c), 0)?;
    let out = esp.wrapping_add(4);
    world_remove_in(j, fpu, calls, world, out, k, below)?;
    let world = word(j, manager.wrapping_add(8))?;
    put_byte(j, world.wrapping_add(0x12c), held)?;
    Ok((out, world))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The three classes the image builds a contact constraint of give
    /// back their own rows; any other is a named gap with its function.
    #[test]
    fn each_constraint_class_gives_back_its_rows() {
        assert_eq!(class_rows(CONSTRAINT_SIZES), Ok(0));
        assert_eq!(class_rows(0x0031_5720), Ok(0x88));
        assert_eq!(class_rows(0x0031_55f0), Ok(0x28));
        assert_eq!(class_rows(0x1234), Err(Fallback::Virtual(0x1234)));
    }
}
