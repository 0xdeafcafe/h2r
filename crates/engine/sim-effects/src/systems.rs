//! The effect's particle systems torn down, typed (docs/engine/sim-effects/effects-parts.md,
//! "The particle system kernels"): the effect's clear `0x177460` and the
//! leaves it calls, the system delete `0x174180`, the list unlink
//! `0x175100`, the system's locations `0x1753f0` (with the location delete
//! `0x2486e0` and the emitter's particles `0x2483b0`) and the owner's
//! forget `0x178b80`; and the location stamp `0x175180` the emitters use.
//!
//! The particle arrays are guest memory, not stores: the systems
//! `[0x510c74]` (`0x54` bytes), the locations `[0x51ec8c]` (`0x34`), the
//! emitters `[0x51ec88]` (`0x4c`) and the particles `[0x51ec84]` (`0x40`).
//! An effect's own words are reached through [`Records`], so the row's
//! kernels write the effects store and a lifted caller's the guest datum.
//!
//! | Function | Reads | Writes |
//! |---|---|---|
//! | `177460` | the effect's `+100` and each system's `+3c` | the effect's `+fc`, `+100`, its 16 pairs `+110`; what `175100` and `174180` write |
//! | `174180` | the system's `+10`, `+18`, `+40` and each child's `+38` | the child lists; the owner's pairs; the system freed |
//! | `175100` | the system's `+0`, `+38`, `+3c` | the neighbours' links, the list's head and tail, the system's links |
//! | `1753f0` | the system's `+30`, each location's `+c` | the system's `+30`, `+34`; each location freed |
//! | `2486e0` | the location's `+4`, each emitter's `+8` | each emitter's particles and the emitter freed, then the location |
//! | `2483b0` | the emitter's `+4`, each particle's `+4` | each particle freed; the emitter's `+2`, `+4` |
//! | `178b80` | the owner's pairs `+114` | the pair naming the system: `+110` 0, `+114` -1 |
//! | `175180` | the pair given, each child's `+38` | the system's and its descendants' `+1c`, `+20` |

use guest_layout::DatumHandle;
use guest_layout::datum::DatumArray;
use guest_layout::memory::{GuestMemory, MemFault};

use crate::event::{SYSTEM, SYSTEMS, TAGS};
use crate::table::{ARRAY, EffectTable, NONE, STRIDE};

/// The particle locations' array pointer (`[0x51ec8c]`), `0x34` bytes each:
/// `+4` the first emitter, `+c` the next location.
pub const LOCATIONS: u32 = 0x0051_ec8c;
/// The particle emitters' array pointer (`[0x51ec88]`), `0x4c` bytes each:
/// `+2` a word, `+4` the first particle, `+8` the next emitter.
pub const EMITTERS: u32 = 0x0051_ec88;
/// The particles' array pointer (`[0x51ec84]`), `0x40` bytes each: `+4`
/// the next.
pub const PARTICLES: u32 = 0x0051_ec84;
const LOCATION: u32 = 0x34;
const EMITTER: u32 = 0x4c;
const PARTICLE_SHIFT: u32 = 6;
/// The tag group of a system whose owner is an effect: `'effe'` as the
/// guest's little-endian word.
pub const EFFECT_GROUP: u32 = 0x6566_6665;
/// The effect's pairs of (key, system): 16 of 8 bytes from `+110`.
pub const PAIRS: usize = 0x110;
pub const PAIR_COUNT: usize = 16;
/// The effect's system list: head `+fc`, tail `+100`.
pub const HEAD: usize = 0xfc;
pub const TAIL: usize = 0x100;

/// An effect's words by its slot and byte offset: the store's record for
/// the row, the guest's datum for a lifted caller.
pub trait Records {
    fn word(&mut self, m: &dyn GuestMemory, slot: u16, at: usize) -> Result<u32, MemFault>;
    fn set_word(&mut self, m: &mut dyn GuestMemory, slot: u16, at: usize, v: u32) -> Result<(), MemFault>;
}

/// The store's records. A slot the store does not hold is a gap: a system
/// naming a freed effect has retail read and write a dead datum, which
/// nothing live reads; the read answers 0 and the write is dropped.
impl Records for EffectTable {
    fn word(&mut self, _: &dyn GuestMemory, slot: u16, at: usize) -> Result<u32, MemFault> {
        match self.handle_at(slot).and_then(|h| self.get(h)) {
            Some(e) => Ok(e.raw_u32(at)),
            None => logging::gap!(Ok(0), "effects: particle systems read a word of an effect slot that is not live (retail reads the dead datum); it reads 0"),
        }
    }

    fn set_word(&mut self, _: &mut dyn GuestMemory, slot: u16, at: usize, v: u32) -> Result<(), MemFault> {
        match self.handle_at(slot) {
            Some(h) => {
                self.get_mut(h).expect("a live handle").set_raw_u32(at, v);
                Ok(())
            }
            None => logging::gap!(Ok(()), "effects: particle systems write a word of an effect slot that is not live (retail writes the dead datum); the write is dropped"),
        }
    }
}

/// The guest's effects array (`[0x4ea93c]`), read through the header at
/// each access as retail does.
pub struct InGuest;

impl InGuest {
    fn at(m: &dyn GuestMemory, slot: u16, at: usize) -> Result<u32, MemFault> {
        let data = m.u32(m.u32(ARRAY)?.wrapping_add(0x44))?;
        Ok(data.wrapping_add(u32::from(slot).wrapping_mul(STRIDE)).wrapping_add(at as u32))
    }
}

impl Records for InGuest {
    fn word(&mut self, m: &dyn GuestMemory, slot: u16, at: usize) -> Result<u32, MemFault> {
        m.u32(Self::at(m, slot, at)?)
    }

    fn set_word(&mut self, m: &mut dyn GuestMemory, slot: u16, at: usize, v: u32) -> Result<(), MemFault> {
        let a = Self::at(m, slot, at)?;
        m.set_u32(a, v)
    }
}

/// System `handle`'s address: `[[0x510c74] + 0x44] + (handle & 0xffff) * 0x54`.
pub fn system_at(m: &dyn GuestMemory, handle: u32) -> Result<u32, MemFault> {
    Ok(m.u32(m.u32(SYSTEMS)?.wrapping_add(0x44))?.wrapping_add((handle & 0xffff).wrapping_mul(SYSTEM)))
}

/// `175100`'s handle from the system's address: its index, `(at - data) /
/// 0x54` by retail's multiply (`imul 0x30c30c31`, `sar 4`, plus the sign
/// bit), or'd with the salt word `+0` sign-extended and shifted up.
fn handle_of(m: &dyn GuestMemory, system: u32, data: u32) -> Result<u32, MemFault> {
    let diff = system.wrapping_sub(data) as i32;
    let high = ((i64::from(diff) * 0x30c3_0c31) >> 32) as i32;
    let quotient = (high >> 4).wrapping_add(((high >> 4) as u32 >> 31) as i32);
    let salt = i32::from(m.u16(system)? as i16) << 16;
    Ok((quotient | salt) as u32)
}

/// Where a list of systems keeps its head and tail.
#[derive(Clone, Copy, Debug)]
pub enum List {
    /// An effect's: its `+fc` and `+100`.
    Effect(u16),
    /// A system's children: the parent's `+40` and `+44`.
    Children(u32),
}

impl List {
    fn get(self, r: &mut dyn Records, m: &dyn GuestMemory, tail: bool) -> Result<u32, MemFault> {
        match self {
            List::Effect(slot) => r.word(m, slot, if tail { TAIL } else { HEAD }),
            List::Children(parent) => m.u32(parent.wrapping_add(if tail { 0x44 } else { 0x40 })),
        }
    }

    fn set(self, r: &mut dyn Records, m: &mut dyn GuestMemory, tail: bool, v: u32) -> Result<(), MemFault> {
        match self {
            List::Effect(slot) => r.set_word(m, slot, if tail { TAIL } else { HEAD }, v),
            List::Children(parent) => m.set_u32(parent.wrapping_add(if tail { 0x44 } else { 0x40 }), v),
        }
    }
}

/// `175100 (ecx: the system, ebx: &head, stack: &tail)`: takes the system
/// at `system` out of `list`. The next system (`+38`) takes its previous
/// (`+3c`) and the previous its next; a head naming it takes its next and
/// a tail naming it its previous; then its two links are -1.
pub fn unlink(r: &mut dyn Records, m: &mut dyn GuestMemory, system: u32, list: List) -> Result<(), MemFault> {
    let header = m.u32(SYSTEMS)?;
    let data = m.u32(header.wrapping_add(0x44))?;
    let handle = handle_of(m, system, data)?;
    let next = m.u32(system.wrapping_add(0x38))?;
    if next != NONE {
        let previous = m.u32(system.wrapping_add(0x3c))?;
        m.set_u32(data.wrapping_add((next & 0xffff).wrapping_mul(SYSTEM)).wrapping_add(0x3c), previous)?;
    }
    let previous = m.u32(system.wrapping_add(0x3c))?;
    if previous != NONE {
        let data = m.u32(header.wrapping_add(0x44))?;
        let next = m.u32(system.wrapping_add(0x38))?;
        m.set_u32(data.wrapping_add((previous & 0xffff).wrapping_mul(SYSTEM)).wrapping_add(0x38), next)?;
    }
    if list.get(r, m, false)? == handle {
        let next = m.u32(system.wrapping_add(0x38))?;
        list.set(r, m, false, next)?;
    }
    if list.get(r, m, true)? == handle {
        let previous = m.u32(system.wrapping_add(0x3c))?;
        list.set(r, m, true, previous)?;
    }
    m.set_u32(system.wrapping_add(0x38), NONE)?;
    m.set_u32(system.wrapping_add(0x3c), NONE)
}

/// `175070 (esi: the system, ebx: &tail, stack: &head)`: puts the system
/// at `system` at the end of `list`. Its next (`+38`) is -1 and an empty
/// list's head takes it; with no tail its previous (`+3c`) is -1, else the
/// tail system's next takes it and its previous is the tail system's
/// handle as its salt and address give it (not the tail word). Then the
/// tail is it.
pub fn append(r: &mut dyn Records, m: &mut dyn GuestMemory, system: u32, list: List) -> Result<(), MemFault> {
    let header = m.u32(SYSTEMS)?;
    let handle = handle_of(m, system, m.u32(header.wrapping_add(0x44))?)?;
    m.set_u32(system.wrapping_add(0x38), NONE)?;
    if list.get(r, m, false)? == NONE {
        list.set(r, m, false, handle)?;
    }
    let tail = list.get(r, m, true)?;
    if tail == NONE {
        list.set(r, m, true, handle)?;
        return m.set_u32(system.wrapping_add(0x3c), NONE);
    }
    let data = m.u32(header.wrapping_add(0x44))?;
    let last = data.wrapping_add((tail & 0xffff).wrapping_mul(SYSTEM));
    m.set_u32(last.wrapping_add(0x38), handle)?;
    let previous = handle_of(m, last, m.u32(header.wrapping_add(0x44))?)?;
    m.set_u32(system.wrapping_add(0x3c), previous)?;
    list.set(r, m, true, handle)
}

/// `2483b0 (edi: the emitter)`: frees the emitter's particles, from `+4`
/// along each one's `+4` (read before the free), then sets its word `+2`
/// to 0 and `+4` to -1.
pub fn free_particles(m: &mut dyn GuestMemory, emitter: u32) -> Result<(), MemFault> {
    let mut at = m.u32(emitter.wrapping_add(4))?;
    if at != NONE {
        let header = m.u32(PARTICLES)?;
        let array = DatumArray::at(header);
        loop {
            let data = m.u32(header.wrapping_add(0x44))?;
            let next = m.u32(data.wrapping_add((at & 0xffff) << PARTICLE_SHIFT).wrapping_add(4))?;
            array.delete(m, DatumHandle(at))?;
            if next == NONE {
                break;
            }
            at = next;
        }
    }
    m.set_u16(emitter.wrapping_add(2), 0)?;
    m.set_u32(emitter.wrapping_add(4), NONE)
}

/// `2486e0 (location: stack 0)`: frees each emitter of the location (from
/// its `+4` along each emitter's `+8`, read before the free) with its
/// particles ([`free_particles`]), then the location.
pub fn free_location(m: &mut dyn GuestMemory, location: u32) -> Result<(), MemFault> {
    let locations = m.u32(LOCATIONS)?;
    let data = m.u32(locations.wrapping_add(0x44))?;
    let mut at = m.u32(data.wrapping_add((location & 0xffff).wrapping_mul(LOCATION)).wrapping_add(4))?;
    if at != NONE {
        let header = m.u32(EMITTERS)?;
        let array = DatumArray::at(header);
        loop {
            let data = m.u32(header.wrapping_add(0x44))?;
            let emitter = data.wrapping_add((at & 0xffff).wrapping_mul(EMITTER));
            let next = m.u32(emitter.wrapping_add(8))?;
            free_particles(m, emitter)?;
            array.delete(m, DatumHandle(at))?;
            if next == NONE {
                break;
            }
            at = next;
        }
    }
    DatumArray::at(m.u32(LOCATIONS)?).delete(m, DatumHandle(location))?;
    Ok(())
}

/// `1753f0 (ebx: the system)`: frees the system's locations, from `+30`
/// along each one's `+c` (read before the free, [`free_location`]), then
/// sets `+30` and `+34` to -1.
pub fn free_locations(m: &mut dyn GuestMemory, system: u32) -> Result<(), MemFault> {
    let mut at = m.u32(system.wrapping_add(0x30))?;
    if at != NONE {
        let header = m.u32(LOCATIONS)?;
        loop {
            let data = m.u32(header.wrapping_add(0x44))?;
            let next = m.u32(data.wrapping_add((at & 0xffff).wrapping_mul(LOCATION)).wrapping_add(0xc))?;
            free_location(m, at)?;
            at = next;
            if next == NONE {
                break;
            }
        }
    }
    m.set_u32(system.wrapping_add(0x30), NONE)?;
    m.set_u32(system.wrapping_add(0x34), NONE)
}

/// `178b80 (eax: the effect, edx: the system)`: the first of the effect's
/// 16 pairs whose system (`+4`) is `system` becomes (0, -1); none matching
/// changes nothing. Only the effect handle's slot is used, as retail.
pub fn forget(r: &mut dyn Records, m: &mut dyn GuestMemory, effect: u32, system: u32) -> Result<(), MemFault> {
    let slot = effect as u16;
    for i in 0..PAIR_COUNT {
        let at = PAIRS + i * 8;
        if r.word(m, slot, at + 4)? == system {
            r.set_word(m, slot, at + 4, NONE)?;
            return r.set_word(m, slot, at, 0);
        }
    }
    Ok(())
}

/// `178af0 (eax: the effect) -> al`: whether one of the effect's 16 pairs
/// is free (system -1 and key 0).
pub fn has_free_pair(r: &mut dyn Records, m: &dyn GuestMemory, effect: u32) -> Result<bool, MemFault> {
    let slot = effect as u16;
    for i in 0..PAIR_COUNT {
        let at = PAIRS + i * 8;
        if r.word(m, slot, at + 4)? == NONE && r.word(m, slot, at)? == 0 {
            return Ok(true);
        }
    }
    Ok(false)
}

/// `178b30 (eax: the effect, stack: key, system)`: the first free pair
/// takes `(key, system)`, the system word first; none free changes
/// nothing.
pub fn add_pair(r: &mut dyn Records, m: &mut dyn GuestMemory, effect: u32, key: u32, system: u32) -> Result<(), MemFault> {
    let slot = effect as u16;
    for i in 0..PAIR_COUNT {
        let at = PAIRS + i * 8;
        if r.word(m, slot, at + 4)? == NONE && r.word(m, slot, at)? == 0 {
            r.set_word(m, slot, at + 4, system)?;
            return r.set_word(m, slot, at, key);
        }
    }
    Ok(())
}

/// The two particle definition interfaces `137bd0` answers: C++
/// singletons whose first word is the vtable, `+4` the tag and `+8` its
/// data once set.
pub const PARTICLE_INTERFACE: u32 = 0x0047_9868;
pub const MODEL_INTERFACE: u32 = 0x0047_9874;
/// Their groups: `'prt3'` and `'PRTM'` as the guest's words.
pub const PARTICLE_GROUP: u32 = 0x7072_7433;
pub const MODEL_GROUP: u32 = 0x5052_544d;
/// The interfaces' vtable slot `+50`, and the one method both hold there,
/// `0x2243a0` (`+4` the tag, `+8` its data).
const SET_TAG_SLOT: u32 = 0x50;
pub const SET_TAG: u32 = 0x0022_43a0;

/// `137bd0 (edx: a tag) -> eax`: the interface for the tag's group, set
/// to the tag (its `+4` the tag, `+8` the tag's data), or 0 for another
/// group. The set is a virtual call; a vtable whose slot `+50` is not
/// [`SET_TAG`] is a method the typed system has not seen, and panics by
/// name.
pub fn interface(m: &mut dyn GuestMemory, tag: u32) -> Result<u32, MemFault> {
    let tags = m.u32(TAGS)?;
    let index = i32::from(tag as u16 as i16) as u32;
    let object = match m.u32(tags.wrapping_add(index << 4))? {
        MODEL_GROUP => MODEL_INTERFACE,
        PARTICLE_GROUP => PARTICLE_INTERFACE,
        _ => return Ok(0),
    };
    let method = m.u32(m.u32(object)?.wrapping_add(SET_TAG_SLOT))?;
    if method != SET_TAG {
        return Ok(logging::gap!(0, "effects: particle interface {object:#x}: vtable +50 is {method:#x}, not the tag set {SET_TAG:#x} (0x137bd0): no interface"));
    }
    m.set_u32(object.wrapping_add(4), tag)?;
    let data = m.u32(m.u32(TAGS)?.wrapping_add((tag & 0xffff) << 4).wrapping_add(8))?;
    m.set_u32(object.wrapping_add(8), data)?;
    Ok(object)
}

/// The game time's pointer (`[0x510c54]`: `+2` the ticks per second, `+8`
/// the tick) and the tick of the last full-array note (`0x47ff88`).
pub const GAME_TIME: u32 = 0x0051_0c54;
pub const FULL_NOTED: u32 = 0x0047_ff88;

/// `173fd0 (edi: the event's system entry, stack: owner, tag, index,
/// event) -> eax`: a new particle system for `entry` (`0x38` bytes), or
/// -1.
///
/// None is made when the entry's flag byte `+16` has bit 3, its tag `+4`
/// is -1, the tag has no interface ([`interface`], which sets it), its
/// count `+30` is not above 0, the owner is not -1 and has no free pair
/// ([`has_free_pair`]), or the systems array is full (counted,
/// [`crate::drops`]; then, at most once a minute of ticks, the tick is
/// noted at `0x47ff88`). A new system's flags
/// `+c` are 9 with bit 4 from the entry's bit 0, bit 5 from bit 1 and bit
/// 6 from bit 2; `+28` and `+2c` are two draws from the stream's word 4
/// (`fild`, `fmul [45dc50]`, `fstp`: exact before the store's one
/// rounding, so the control word's precision does not matter); `+10` the
/// effect's tag, `+0e` the index, `+14` the event, `+18` the owner; the
/// links `+30` to `+44` and `+4c` -1, `+48` 0, `+50` `0xff808080`. An owner
/// whose effect's tag (the index word, sign-extended) is of the
/// [`EFFECT_GROUP`] pairs the system with the entry's address
/// ([`add_pair`]).
#[allow(clippy::too_many_arguments)]
pub fn create(r: &mut dyn Records, m: &mut dyn GuestMemory, entry: u32, owner: u32, tag: u32, index: u32, event: u32) -> Result<u32, MemFault> {
    let flags = m.u8(entry.wrapping_add(0x16))?;
    if (flags >> 3) & 1 != 0 {
        return Ok(NONE);
    }
    let definition = m.u32(entry.wrapping_add(4))?;
    if definition == NONE || interface(m, definition)? == 0 {
        return Ok(NONE);
    }
    if m.u32(entry.wrapping_add(0x30))? as i32 <= 0 {
        return Ok(NONE);
    }
    if owner != NONE && !has_free_pair(r, m, owner)? {
        return Ok(NONE);
    }
    let header = m.u32(SYSTEMS)?;
    let Some(handle) = DatumArray::at(header).new_datum(m)? else {
        crate::drops::note(crate::drops::Pool::ParticleSystem);
        let time = m.u32(GAME_TIME)?;
        let minute = i32::from(m.u16(time.wrapping_add(2))? as i16).wrapping_mul(0x3c);
        let tick = m.u32(time.wrapping_add(8))?;
        if (tick.wrapping_sub(m.u32(FULL_NOTED)?) as i32) > minute {
            m.set_u32(FULL_NOTED, tick)?;
        }
        return Ok(NONE);
    };
    let handle = handle.raw();
    let at = m.u32(header.wrapping_add(0x44))?.wrapping_add((handle & 0xffff).wrapping_mul(SYSTEM));
    m.set_u16(at.wrapping_add(0xc), 9)?;
    let flags = m.u8(entry.wrapping_add(0x16))?;
    m.set_u16(at.wrapping_add(0xc), (u16::from(flags & 1) << 4) | 9)?;
    for (bit, mask) in [(1u8, 0x20u8), (2, 0x40)] {
        let flags = m.u8(entry.wrapping_add(0x16))?;
        let b = m.u8(at.wrapping_add(0xc))?;
        m.set_u8(at.wrapping_add(0xc), if (flags >> bit) & 1 != 0 { b | mask } else { b & !mask })?;
    }
    let stream = m.u32(crate::random::STREAM)?;
    let scale = m.u32(crate::random::SCALE)?;
    for offset in [0x28u32, 0x2c] {
        let mut s = crate::event::state();
        let seed = crate::event::drawn("system phase", crate::random::unit(&mut s, m.u32(stream.wrapping_add(4))?, scale));
        m.set_u32(stream.wrapping_add(4), seed)?;
        let v = crate::event::drawn("system phase", crate::random::store_f32(&mut s));
        m.set_u32(at.wrapping_add(offset), v)?;
    }
    m.set_u32(at.wrapping_add(0x10), tag)?;
    m.set_u32(at.wrapping_add(0x18), owner)?;
    for link in [0x38u32, 0x3c, 0x30, 0x34] {
        m.set_u32(at.wrapping_add(link), NONE)?;
    }
    m.set_u16(at.wrapping_add(0xe), index as u16)?;
    m.set_u32(at.wrapping_add(0x14), event)?;
    m.set_u32(at.wrapping_add(0x40), NONE)?;
    m.set_u32(at.wrapping_add(0x44), NONE)?;
    m.set_u32(at.wrapping_add(0x48), 0)?;
    m.set_u32(at.wrapping_add(0x4c), NONE)?;
    m.set_u32(at.wrapping_add(0x50), 0xff80_8080)?;
    if owner != NONE {
        let group = i32::from(tag as u16 as i16) as u32;
        if m.u32(m.u32(TAGS)?.wrapping_add(group << 4))? == EFFECT_GROUP {
            add_pair(r, m, owner, entry, handle)?;
        }
    }
    Ok(handle)
}

/// `174180 (system: stack 0)`: deletes the system and its descendants.
/// Its locations are freed ([`free_locations`]); each child, from `+40`
/// along `+38` (read before it is unlinked), is unlinked from it
/// ([`unlink`]) and deleted; a system whose owner (`+18`) is not -1 and
/// whose tag (`+10`, the word sign-extended) is of the [`EFFECT_GROUP`] is
/// forgotten by its owner ([`forget`]); then the system is freed.
pub fn delete_system(r: &mut dyn Records, m: &mut dyn GuestMemory, handle: u32) -> Result<(), MemFault> {
    let system = system_at(m, handle)?;
    free_locations(m, system)?;
    let mut child = m.u32(system.wrapping_add(0x40))?;
    while child != NONE {
        let at = system_at(m, child)?;
        let next = m.u32(at.wrapping_add(0x38))?;
        unlink(r, m, at, List::Children(system))?;
        delete_system(r, m, child)?;
        child = next;
    }
    let owner = m.u32(system.wrapping_add(0x18))?;
    if owner != NONE {
        let tag = i32::from(m.u16(system.wrapping_add(0x10))? as i16) as u32;
        if m.u32(m.u32(TAGS)?.wrapping_add(tag << 4))? == EFFECT_GROUP {
            forget(r, m, owner, handle)?;
        }
    }
    DatumArray::at(m.u32(SYSTEMS)?).delete(m, DatumHandle(handle))?;
    Ok(())
}

/// `177460 (effect datum: stack 0)`: deletes every system of the effect in
/// slot `slot`, from the tail `+100` along each system's previous `+3c`
/// (read before it is unlinked): each is unlinked from the effect's list
/// ([`unlink`]) and deleted ([`delete_system`]). Then the list's head and
/// tail are -1 and the 16 pairs (0, -1).
pub fn clear(r: &mut dyn Records, m: &mut dyn GuestMemory, slot: u16) -> Result<(), MemFault> {
    let mut at = r.word(m, slot, TAIL)?;
    while at != NONE {
        let system = system_at(m, at)?;
        let previous = m.u32(system.wrapping_add(0x3c))?;
        unlink(r, m, system, List::Effect(slot))?;
        delete_system(r, m, at)?;
        at = previous;
    }
    r.set_word(m, slot, HEAD, NONE)?;
    r.set_word(m, slot, TAIL, NONE)?;
    for i in 0..PAIR_COUNT {
        r.set_word(m, slot, PAIRS + i * 8, 0)?;
        r.set_word(m, slot, PAIRS + i * 8 + 4, NONE)?;
    }
    Ok(())
}

/// `175180 (ecx: the system, stack: the pair)`: the system's `+1c` and
/// `+20` take the two words at `pair`, and so do its descendants' (from
/// `+40` along each child's `+38`, read after the child is stamped).
pub fn stamp_location(m: &mut dyn GuestMemory, system: u32, pair: u32) -> Result<(), MemFault> {
    let mut child = m.u32(system.wrapping_add(0x40))?;
    let a = m.u32(pair)?;
    m.set_u32(system.wrapping_add(0x1c), a)?;
    let b = m.u32(pair.wrapping_add(4))?;
    m.set_u32(system.wrapping_add(0x20), b)?;
    while child != NONE {
        let at = system_at(m, child)?;
        stamp_location(m, at, pair)?;
        child = m.u32(at.wrapping_add(0x38))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const SYS_ARRAY: u32 = 0x0063_0000;
    const SYS_DATA: u32 = 0x0063_1000;
    const SYS_BITS: u32 = 0x0063_8000;
    const LOC_ARRAY: u32 = 0x0064_0000;
    const LOC_DATA: u32 = 0x0064_1000;
    const LOC_BITS: u32 = 0x0064_8000;
    const EMIT_ARRAY: u32 = 0x0065_0000;
    const EMIT_DATA: u32 = 0x0065_1000;
    const EMIT_BITS: u32 = 0x0065_8000;
    const PART_ARRAY: u32 = 0x0066_0000;
    const PART_DATA: u32 = 0x0066_1000;
    const PART_BITS: u32 = 0x0066_8000;
    const TAG_TABLE: u32 = 0x0067_0000;
    const FX_ARRAY: u32 = 0x0068_0000;
    const FX_DATA: u32 = 0x0068_1000;

    fn array(g: &mut FakeGuest, ptr: u32, header: u32, data: u32, bits: u32, size: u32, live: u32) {
        g.put_u32(ptr, header);
        g.put_u32(header + 0x20, 32).put_u32(header + 0x24, size).put_u32(header + 0x34, 0);
        g.put_u32(header + 0x38, live).put_u32(header + 0x3c, live);
        g.put_u32(header + 0x44, data).put_u32(header + 0x48, bits);
        g.put_u32(bits, (1u32 << live) - 1);
        for i in 0..live {
            g.put_u16(data + i * size, 0x8000);
        }
    }

    fn sys(i: u32) -> u32 {
        SYS_DATA + i * SYSTEM
    }

    /// Systems 0..4 live; 0 and 1 the effect's list (0 head, 1 tail), 2 a
    /// child of 1; the effect in slot 1 owns them in pairs 3 and 5.
    fn world() -> FakeGuest {
        let mut g = FakeGuest::new();
        array(&mut g, SYSTEMS, SYS_ARRAY, SYS_DATA, SYS_BITS, SYSTEM, 4);
        array(&mut g, LOCATIONS, LOC_ARRAY, LOC_DATA, LOC_BITS, LOCATION, 0);
        array(&mut g, EMITTERS, EMIT_ARRAY, EMIT_DATA, EMIT_BITS, EMITTER, 0);
        array(&mut g, PARTICLES, PART_ARRAY, PART_DATA, PART_BITS, 0x40, 0);
        g.put_u32(TAGS, TAG_TABLE).put_u32(TAG_TABLE, EFFECT_GROUP).put_u32(TAG_TABLE + 16, 0x1234_5678);
        g.put_u32(ARRAY, FX_ARRAY).put_u32(FX_ARRAY + 0x44, FX_DATA);
        for i in 0..4 {
            let at = sys(i);
            g.put_u32(at + 0x30, NONE).put_u32(at + 0x40, NONE).put_u32(at + 0x44, NONE);
            g.put_u32(at + 0x38, NONE).put_u32(at + 0x3c, NONE).put_u32(at + 0x18, NONE);
        }
        let fx = FX_DATA + STRIDE;
        g.put_u32(fx + HEAD as u32, 0x8000_0000).put_u32(fx + TAIL as u32, 0x8000_0001);
        for i in 0..16u32 {
            g.put_u32(fx + 0x110 + i * 8, 7).put_u32(fx + 0x114 + i * 8, 0x1234);
        }
        g.put_u32(sys(0) + 0x38, 0x8000_0001).put_u32(sys(1) + 0x3c, 0x8000_0000);
        g.put_u32(sys(1) + 0x40, 0x8000_0002).put_u32(sys(1) + 0x44, 0x8000_0002);
        // Systems 0 and 2 are owned by effect 1, in the effect group.
        for (i, pair) in [(0u32, 3u32), (2, 5)] {
            g.put_u32(sys(i) + 0x18, 0x8000_0001).put_u16(sys(i) + 0x10, 0);
            g.put_u32(fx + 0x114 + pair * 8, 0x8000_0000 | i);
        }
        g
    }

    #[test]
    fn a_word_of_a_free_effect_slot_reads_0_and_drops_the_write() {
        let mut g = world();
        let mut t = EffectTable::new(4, 0x6566);
        let read = logging::gap::probe(|| Records::word(&mut t, &g, 3, 0x10).unwrap());
        if let Some(v) = read {
            assert_eq!(v, 0);
        }
        let wrote = logging::gap::probe(|| Records::set_word(&mut t, &mut g, 3, 0x10, 7).unwrap());
        if wrote.is_some() {
            assert!(t.handle_at(3).is_none());
        }
    }

    #[test]
    fn a_handle_is_the_index_and_the_salt() {
        let mut g = world();
        g.put_u16(sys(3), 0x8123);
        assert_eq!(handle_of(&g, sys(3), SYS_DATA), Ok(0x8123_0003));
    }

    #[test]
    fn unlinking_the_head_moves_it_to_the_next() {
        let mut g = world();
        unlink(&mut InGuest, &mut g, sys(0), List::Effect(1)).unwrap();
        let fx = FX_DATA + STRIDE;
        assert_eq!(g.u32(fx + HEAD as u32), Ok(0x8000_0001));
        assert_eq!(g.u32(fx + TAIL as u32), Ok(0x8000_0001), "the tail is not the system");
        assert_eq!(g.u32(sys(1) + 0x3c), Ok(NONE), "the next takes the previous");
        assert_eq!((g.u32(sys(0) + 0x38), g.u32(sys(0) + 0x3c)), (Ok(NONE), Ok(NONE)));
    }

    #[test]
    fn a_clear_deletes_every_system_and_resets_the_pairs() {
        let mut g = world();
        clear(&mut InGuest, &mut g, 1).unwrap();
        let fx = FX_DATA + STRIDE;
        assert_eq!((g.u32(fx + HEAD as u32), g.u32(fx + TAIL as u32)), (Ok(NONE), Ok(NONE)));
        for i in 0..16u32 {
            assert_eq!((g.u32(fx + 0x110 + i * 8), g.u32(fx + 0x114 + i * 8)), (Ok(0), Ok(NONE)));
        }
        assert_eq!(g.u32(SYS_BITS), Ok(0b1000), "systems 0, 1 and 2 are freed; 3 is not the effect's");
        assert_eq!((g.u16(sys(0)), g.u16(sys(2))), (Ok(0), Ok(0)));
        assert_eq!(g.u32(sys(1) + 0x40), Ok(NONE), "the child left its parent's list");
    }

    #[test]
    fn an_owner_forgets_only_a_system_of_the_effect_group() {
        let mut g = world();
        g.put_u16(sys(0) + 0x10, 1);
        delete_system(&mut InGuest, &mut g, 0x8000_0000).unwrap();
        let fx = FX_DATA + STRIDE;
        assert_eq!(g.u32(fx + 0x114 + 3 * 8), Ok(0x8000_0000), "tag 1 is not an effect");
        delete_system(&mut InGuest, &mut g, 0x8000_0002).unwrap();
        assert_eq!((g.u32(fx + 0x110 + 5 * 8), g.u32(fx + 0x114 + 5 * 8)), (Ok(0), Ok(NONE)));
    }

    #[test]
    fn a_location_frees_its_emitters_and_their_particles() {
        let mut g = world();
        array(&mut g, LOCATIONS, LOC_ARRAY, LOC_DATA, LOC_BITS, LOCATION, 2);
        array(&mut g, EMITTERS, EMIT_ARRAY, EMIT_DATA, EMIT_BITS, EMITTER, 2);
        array(&mut g, PARTICLES, PART_ARRAY, PART_DATA, PART_BITS, 0x40, 3);
        // Location 0 then 1 on system 3; location 0 has emitters 0, 1; emitter 1 particles 0, 2.
        g.put_u32(sys(3) + 0x30, 0x8000_0000).put_u32(sys(3) + 0x34, 0x8000_0001);
        g.put_u32(LOC_DATA + 0xc, 0x8000_0001).put_u32(LOC_DATA + LOCATION + 0xc, NONE);
        g.put_u32(LOC_DATA + 4, 0x8000_0000).put_u32(LOC_DATA + LOCATION + 4, NONE);
        g.put_u32(EMIT_DATA + 8, 0x8000_0001).put_u32(EMIT_DATA + EMITTER + 8, NONE);
        g.put_u32(EMIT_DATA + 4, NONE).put_u32(EMIT_DATA + EMITTER + 4, 0x8000_0000);
        g.put_u32(PART_DATA + 4, 0x8000_0002).put_u32(PART_DATA + 0x80 + 4, NONE);
        free_locations(&mut g, sys(3)).unwrap();
        assert_eq!((g.u32(sys(3) + 0x30), g.u32(sys(3) + 0x34)), (Ok(NONE), Ok(NONE)));
        assert_eq!((g.u32(LOC_BITS), g.u32(EMIT_BITS), g.u32(PART_BITS)), (Ok(0), Ok(0), Ok(0b10)));
        assert_eq!(g.u32(EMIT_DATA + EMITTER + 4), Ok(NONE));
    }

    #[test]
    fn a_stamp_reaches_the_descendants() {
        let mut g = world();
        g.put_u32(0x0069_0000, 11).put_u32(0x0069_0004, 22);
        stamp_location(&mut g, sys(1), 0x0069_0000).unwrap();
        assert_eq!((g.u32(sys(1) + 0x1c), g.u32(sys(1) + 0x20)), (Ok(11), Ok(22)));
        assert_eq!((g.u32(sys(2) + 0x1c), g.u32(sys(2) + 0x20)), (Ok(11), Ok(22)));
        assert_eq!(g.u32(sys(0) + 0x1c), Ok(0), "not a descendant");
    }
}
