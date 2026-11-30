//! The effect's stop, its attachment and its release, typed over the
//! effects store (docs/rewrites/sim-effects/effects-parts.md, "The lifecycle kernels"):
//! the stop `0x177310`, the release `0x1771a0`, and the leaves they call,
//! the location search `0x17ae50`, the attachment `0x18a750` and the
//! looping-sound gain `0x0c40f0`. The restart `0x177260` is
//! [`crate::bodies::restart`] (it asks the end `177610`).
//!
//! The effect's own fields are the [`Effect`] record's, so a kernel reads
//! and writes the store and no guest copy of the datum. Guest memory is
//! what no store holds: the tag table and definitions, the location array
//! `[0x4ea938]`, the attachment array `[0x4ed28c]`, the particle systems
//! `[0x510c74]`, the sound loops `[0x4e031c]` and the second word of the
//! shared stream.
//!
//! | Function | Reads | Writes |
//! |---|---|---|
//! | `17ae50` | the location `+2` flags, `+4` next | the chain head it is given |
//! | `18a750` | nothing | a new attachment record: `+2`, `+3`, `+4`, `+5`, `+6`, `+8`, `+c`, `+10` |
//! | `0c40f0` | the sound loop records `+8`, `+c` | `+10` of each record that matches |
//! | `1771a0` | the definition's flags, events and their parts | what `0c40f0` writes |
//! | `177310` | the definition's `+20`, `+24`, the event block | the effect's flags, event clock, attachment; the systems; the stream |

use guest_layout::datum::DatumArray;
use guest_layout::memory::{GuestMemory, MemFault};

use crate::event::{self, EVENT, LOCATION, LOCATIONS, TAGS};
use crate::random;
use crate::table::{ATTACHMENTS, Effect, NONE};

/// The sound loops' array pointer (`[0x4e031c]`): `0x110`-byte records, the
/// loop's tag `+8`, owner object `+c` and gain `+10`; byte `+0x29` of the
/// header is set while the array is live.
pub const SOUND_LOOPS: u32 = 0x004e_031c;
/// A sound loop record's size.
const LOOP_RECORD: u32 = 0x110;
/// The tag group of a loop part (`0x7464746c`, `'tdtl'` as the guest's
/// little-endian word).
pub const LOOP_GROUP: u32 = 0x7464_746c;
/// A part's size, and its group word and tag reference.
const PART: u32 = 0x38;

/// The effect locations' search mode `17ae50` takes for the first
/// location of the chain: any.
pub const ANY_LOCATION: i16 = 3;

/// `17ae50 (a: stack 0, head: stack 1, mode: stack 2) -> eax`: the first
/// location of the chain `head` names that `mode` accepts, or 0 when the
/// chain runs out. `head` is advanced past each location it visits (to its
/// link `+4`), so on a return it names the one after the answer.
///
/// A location is flagged when its word `+2` is not 0xffff and has bit 15
/// set. Mode 1 accepts a flagged location and mode 3 any; every other mode
/// accepts one not flagged. The guest's first argument, the effect datum,
/// is passed down and never read. The answer is the location's address in
/// the array `[0x4ea938]` (0x3c bytes each).
pub fn find_location(m: &dyn GuestMemory, head: &mut u32, mode: i16) -> Result<u32, MemFault> {
    loop {
        let at = *head;
        if at == NONE {
            return Ok(0);
        }
        let array = m.u32(LOCATIONS)?;
        let location = m
            .u32(array.wrapping_add(0x44))?
            .wrapping_add((at & 0xffff).wrapping_mul(LOCATION));
        *head = m.u32(location.wrapping_add(4))?;
        let word = m.u16(location.wrapping_add(2))?;
        let flagged = word != 0xffff && word & 0x8000 != 0;
        let wanted = match mode {
            1 => true,
            3 => return Ok(location),
            _ => false,
        };
        if flagged == wanted {
            return Ok(location);
        }
    }
}

/// `18a750 (esi: the source word, owner: stack 0) -> eax`: allocates an
/// attachment record in `[0x4ed28c]` for `owner` (an effect's handle) and
/// returns its handle, or -1 when the source is -1 or the array is full.
///
/// The record is set up as retail sets it: bytes `+2` and `+3` are 3,
/// `+4` is 0 with bit 0 set after `+5` has bit 0 set (so the word `+4` is
/// 0x0101), `+6` 0xffff, `+8` 0.0, `+c` the source and `+0x10` the owner.
pub fn attach(m: &mut dyn GuestMemory, source: u32, owner: u32) -> Result<u32, MemFault> {
    if source == NONE {
        return Ok(NONE);
    }
    let array = DatumArray::at(m.u32(ATTACHMENTS)?);
    let Some(handle) = array.new_datum(m)? else {
        return Ok(NONE);
    };
    let data = m.u32(array.addr.wrapping_add(0x44))?;
    let record = data.wrapping_add((handle.raw() & 0xffff).wrapping_mul(24));
    m.set_u8(record.wrapping_add(3), 3)?;
    m.set_u8(record.wrapping_add(2), 3)?;
    m.set_u32(record.wrapping_add(0x10), owner)?;
    m.set_u16(record.wrapping_add(4), 0)?;
    let flags = m.u8(record.wrapping_add(5))?;
    m.set_u8(record.wrapping_add(5), flags | 1)?;
    m.set_u32(record.wrapping_add(8), 0)?;
    m.set_u32(record.wrapping_add(0xc), source)?;
    m.set_u16(record.wrapping_add(6), 0xffff)?;
    let flags = m.u8(record.wrapping_add(4))?;
    m.set_u8(record.wrapping_add(4), flags | 1)?;
    Ok(handle.raw())
}

/// `0c40f0 (tag: stack 0, object: stack 1, xmm1: gain)`: sets the gain
/// (`+10`) of every sound loop record of `object` whose tag is `tag`, to
/// `gain` clamped to 0..1.
///
/// Nothing happens with no array, an array that is not live (header byte
/// `+0x29`), a tag of -1 or an object of -1. A record needs both tags'
/// data to have a zero word at `+2`. The clamp is retail's two compares:
/// a gain below 0 is 0, one above 1.0 is 1.0, and anything else (a NaN
/// included) is stored as it is.
pub fn set_loop_gain(m: &mut dyn GuestMemory, tag: u32, object: u32, gain: u32) -> Result<(), MemFault> {
    let array_at = m.u32(SOUND_LOOPS)?;
    if array_at == 0 || m.u8(array_at.wrapping_add(0x29))? == 0 || tag == NONE || object == NONE {
        return Ok(());
    }
    let tags = m.u32(TAGS)?;
    let wanted = m.u32(tags.wrapping_add((tag & 0xffff) << 4).wrapping_add(8))?;
    let array = DatumArray::at(array_at);
    let mut at = array.next_datum(m, None)?;
    while let Some(handle) = at {
        let data = m.u32(array_at.wrapping_add(0x44))?;
        let record = data.wrapping_add((handle.raw() & 0xffff).wrapping_mul(LOOP_RECORD));
        if m.u32(record.wrapping_add(0xc))? == object && m.u32(record.wrapping_add(8))? == tag {
            let theirs = m.u32(tags.wrapping_add((tag & 0xffff) << 4).wrapping_add(8))?;
            if m.u16(theirs.wrapping_add(2))? == 0 && m.u16(wanted.wrapping_add(2))? == 0 {
                let g = f32::from_bits(gain);
                let one = m.u32(event::ONE)?;
                let value = if 0.0 > g {
                    0
                } else if g > f32::from_bits(one) {
                    one
                } else {
                    gain
                };
                m.set_u32(record.wrapping_add(0x10), value)?;
            }
        }
        at = array.next_datum(m, Some(handle))?;
    }
    Ok(())
}

/// `1771a0 (effect datum: stack 0)`: releases the effect's looping sounds.
/// With the definition's flag bit 5 set, every part of every event whose
/// group is [`LOOP_GROUP`] and whose tag reference (`+0x10`) is not -1
/// silences the loops of the effect's object (`0c40f0` with a gain of 0).
/// `tag` is the effect's definition datum and `object` its object `+48`.
pub fn release(m: &mut dyn GuestMemory, tag: u32, object: u32) -> Result<(), MemFault> {
    let definition = event::definition(m, tag)?;
    if (m.u32(definition)? >> 5) & 1 == 0 {
        return Ok(());
    }
    let mut event_at = 0u32;
    let mut index = 0i32;
    while index < m.u32(definition.wrapping_add(0x14))? as i32 {
        let events = m.u32(definition.wrapping_add(0x18))?;
        let this = events.wrapping_add(event_at);
        let mut part_at = 0u32;
        let mut part = 0i32;
        while part < m.u32(this.wrapping_add(0x18))? as i32 {
            let parts = m.u32(this.wrapping_add(0x1c))?;
            let record = parts.wrapping_add(part_at);
            if m.u32(record.wrapping_add(0xc))? == LOOP_GROUP {
                let reference = m.u32(record.wrapping_add(0x10))?;
                if reference != NONE {
                    set_loop_gain(m, reference, object, 0)?;
                }
            }
            part += 1;
            part_at = part_at.wrapping_add(PART);
        }
        index += 1;
        event_at = event_at.wrapping_add(EVENT);
    }
    Ok(())
}

/// The shared stream's seed words, as the effect draws from them: word 0
/// is the world's stream (`sim_world::Rng`), carried here by value; word
/// `+4` is the sound system's, in guest memory.
pub struct Seeds<'a> {
    /// Word 0, read and written back by the caller.
    pub word0: &'a mut u32,
}

impl Seeds<'_> {
    fn address(m: &dyn GuestMemory, word0: bool) -> Result<u32, MemFault> {
        let base = m.u32(random::STREAM)?;
        Ok(if word0 { base } else { base.wrapping_add(4) })
    }

    fn get(&self, m: &dyn GuestMemory, word0: bool) -> Result<u32, MemFault> {
        if word0 { Ok(*self.word0) } else { m.u32(Self::address(m, false)?) }
    }

    fn set(&mut self, m: &mut dyn GuestMemory, word0: bool, seed: u32) -> Result<(), MemFault> {
        if word0 {
            *self.word0 = seed;
            Ok(())
        } else {
            m.set_u32(Self::address(m, false)?, seed)
        }
    }
}

/// The body of `1782a0` for a live effect: starts event `event`, as
/// `event::start_event` does over the guest's datum, over the record. Does
/// nothing when `event` is outside the definition's block. The effect's
/// flag bit 0 is cleared, its event (`+5c`) is `event` and its time
/// (`+60`) 0; the duration (`+64`) is the event's lower bound (`+8`) when
/// it equals the upper (`+0xc`), else a draw from the effect's stream
/// (word 0 with the definition's flag bit 2, else word 4); then the
/// particle systems follow the clock ([`event::beams_with`]).
pub fn begin_event(e: &mut Effect, m: &mut dyn GuestMemory, seeds: &mut Seeds<'_>, event: i16) -> Result<(), MemFault> {
    let definition = event::definition(m, e.definition())?;
    if event < 0 || i32::from(event) >= m.u32(definition.wrapping_add(0x14))? as i32 {
        return Ok(());
    }
    let events = m.u32(definition.wrapping_add(0x18))?;
    let at = events.wrapping_add((i32::from(event) as u32).wrapping_mul(EVENT));
    e.set_flags(e.flags() & !1);
    e.set_raw_u16(0x5c, event as u16);
    e.set_raw_u32(0x60, 0);
    let (lo, hi) = (m.u32(at.wrapping_add(8))?, m.u32(at.wrapping_add(0xc))?);
    // `ucomiss lo, hi`, `test ah, 44h`, `jp`: only an ordered, equal pair
    // takes the value as it is; less, greater and unordered all draw.
    if f32::from_bits(lo) == f32::from_bits(hi) {
        e.set_raw_u32(0x64, lo);
    } else {
        let word0 = (m.u32(definition)? >> 2) & 1 != 0;
        let seed = seeds.get(m, word0)?;
        let scale = m.u32(random::SCALE)?;
        let mut state = event::state();
        let seed = event::drawn("duration", random::range(&mut state, seed, scale, lo, hi));
        seeds.set(m, word0, seed)?;
        e.set_raw_u32(0x64, event::drawn("duration", random::store_f32(&mut state)));
    }
    event::beams_with(m, e.lifetime(), e.raw_u16(0x5c) as i16, e.raw_u16(0x5e) as i16, e.raw_u32(0x64))
}

/// `177310 (effect: stack 0)`: stops the effect. Clears its stopped bit
/// (flag bit 2), starts its event 0 ([`begin_event`]), and, when the
/// definition names a looping source (`+0x20` not -1) at a location chain
/// (`+0x24` not 0xffff) and the effect has no attachment, takes the first
/// location of that chain ([`find_location`], any) and attaches the source
/// ([`attach`]) to it. `handle` is the effect's handle.
///
/// A chain number outside the effect's heads panics by name
/// ([`Effect::location_head`]); retail would read other fields as heads.
pub fn stop(e: &mut Effect, handle: u32, m: &mut dyn GuestMemory, seeds: &mut Seeds<'_>) -> Result<(), MemFault> {
    e.set_flags(e.flags() & !(1 << 2));
    begin_event(e, m, seeds, 0)?;
    let definition = event::definition(m, e.definition())?;
    let source = m.u32(definition.wrapping_add(0x20))?;
    if source == NONE {
        return Ok(());
    }
    let chain = m.u16(definition.wrapping_add(0x24))?;
    if chain == 0xffff || e.attachment() != NONE {
        return Ok(());
    }
    let mut head = e.location_head(i32::from(chain as i16) as usize);
    if find_location(m, &mut head, ANY_LOCATION)? == 0 {
        return Ok(());
    }
    let source = m.u32(definition.wrapping_add(0x20))?;
    let attachment = attach(m, source, handle)?;
    e.set_attachment(attachment);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const TAG_TABLE: u32 = 0x0061_0000;
    const DEF: u32 = 0x0061_1000;
    const EVENTS: u32 = 0x0061_2000;
    const PARTS: u32 = 0x0061_3000;
    const LOOP_TAG_DATA: u32 = 0x0061_4000;
    const LOOP_ARRAY: u32 = 0x0062_0000;
    const LOOP_DATA: u32 = 0x0062_1000;
    const LOOP_BITS: u32 = 0x0062_2000;
    const OBJECT: u32 = 0x7001_0002;

    /// Tag 1 is the effect's definition (flags `flags`, one event of
    /// `parts` parts), tag 2 a loop's data.
    fn world(flags: u32, groups: &[(u32, u32)]) -> FakeGuest {
        let mut g = FakeGuest::new();
        g.put_u32(TAGS, TAG_TABLE).put_u32(TAG_TABLE + 16 + 8, DEF).put_u32(TAG_TABLE + 32 + 8, LOOP_TAG_DATA);
        g.put_u32(DEF, flags).put_u32(DEF + 0x14, 1).put_u32(DEF + 0x18, EVENTS);
        g.put_u32(EVENTS + 0x18, groups.len() as u32).put_u32(EVENTS + 0x1c, PARTS);
        for (i, &(group, reference)) in groups.iter().enumerate() {
            g.put_u32(PARTS + i as u32 * PART + 0xc, group).put_u32(PARTS + i as u32 * PART + 0x10, reference);
        }
        g.put_u32(event::ONE, 1.0f32.to_bits());
        // The loops' tag data: a zero word at `+2`.
        g.put_u32(LOOP_TAG_DATA, 0);
        g
    }

    /// Two live loop records at slots 0 and 1: slot 0 is `OBJECT`'s loop of
    /// tag 2, slot 1 another object's.
    fn loops(g: &mut FakeGuest) {
        g.put_u32(SOUND_LOOPS, LOOP_ARRAY).put_u8(LOOP_ARRAY + 0x29, 1);
        g.put_u32(LOOP_ARRAY + 0x20, 4).put_u32(LOOP_ARRAY + 0x24, LOOP_RECORD);
        g.put_u32(LOOP_ARRAY + 0x38, 2).put_u32(LOOP_ARRAY + 0x44, LOOP_DATA).put_u32(LOOP_ARRAY + 0x48, LOOP_BITS);
        g.put_u32(LOOP_BITS, 0b11);
        for (slot, object) in [(0u32, OBJECT), (1, 0x7001_0009)] {
            let at = LOOP_DATA + slot * LOOP_RECORD;
            g.put_u16(at, 0x8001).put_u32(at + 8, 2).put_u32(at + 0xc, object).put_u32(at + 0x10, 0.75f32.to_bits());
        }
    }

    #[test]
    fn a_loop_part_silences_the_objects_loops_of_its_tag() {
        let mut g = world(0x20, &[(0x1111_1111, 2), (LOOP_GROUP, 2)]);
        loops(&mut g);
        release(&mut g, 1, OBJECT).unwrap();
        assert_eq!(g.u32(LOOP_DATA + 0x10), Ok(0), "the object's loop of the tag is silenced");
        assert_eq!(g.u32(LOOP_DATA + LOOP_RECORD + 0x10), Ok(0.75f32.to_bits()), "another object's is left");
    }

    #[test]
    fn a_definition_without_bit_5_or_a_part_without_a_tag_changes_nothing() {
        let mut g = world(0, &[(LOOP_GROUP, 2)]);
        loops(&mut g);
        release(&mut g, 1, OBJECT).unwrap();
        assert_eq!(g.u32(LOOP_DATA + 0x10), Ok(0.75f32.to_bits()));
        let mut g = world(0x20, &[(LOOP_GROUP, NONE)]);
        loops(&mut g);
        release(&mut g, 1, OBJECT).unwrap();
        assert_eq!(g.u32(LOOP_DATA + 0x10), Ok(0.75f32.to_bits()));
    }

    #[test]
    fn the_gain_is_clamped_by_retails_two_compares() {
        for (gain, want) in [
            (-0.5f32, 0.0f32),
            (1.5, 1.0),
            (0.25, 0.25),
        ] {
            let mut g = world(0, &[]);
            loops(&mut g);
            set_loop_gain(&mut g, 2, OBJECT, gain.to_bits()).unwrap();
            assert_eq!(g.u32(LOOP_DATA + 0x10), Ok(want.to_bits()), "{gain}");
        }
        let mut g = world(0, &[]);
        loops(&mut g);
        set_loop_gain(&mut g, 2, OBJECT, f32::NAN.to_bits()).unwrap();
        assert_eq!(g.u32(LOOP_DATA + 0x10), Ok(f32::NAN.to_bits()), "a NaN is stored as it is");
    }

    #[test]
    fn a_dead_array_or_a_none_handle_does_nothing() {
        let mut g = world(0, &[]);
        loops(&mut g);
        g.put_u8(LOOP_ARRAY + 0x29, 0);
        set_loop_gain(&mut g, 2, OBJECT, 0).unwrap();
        assert_eq!(g.u32(LOOP_DATA + 0x10), Ok(0.75f32.to_bits()));
        let mut g = world(0, &[]);
        loops(&mut g);
        set_loop_gain(&mut g, NONE, OBJECT, 0).unwrap();
        set_loop_gain(&mut g, 2, NONE, 0).unwrap();
        assert_eq!(g.u32(LOOP_DATA + 0x10), Ok(0.75f32.to_bits()));
        let mut g = world(0, &[]);
        g.put_u32(SOUND_LOOPS, 0);
        assert_eq!(set_loop_gain(&mut g, 2, OBJECT, 0), Ok(()));
    }

    const LOCATION_ARRAY: u32 = 0x0064_0000;
    const LOCATION_DATA: u32 = 0x0064_1000;

    /// Locations 0 -> 1 -> 2 chained by `+4`, with the flag words `words`.
    fn chain(words: [u16; 3]) -> FakeGuest {
        let mut g = FakeGuest::new();
        g.put_u32(LOCATIONS, LOCATION_ARRAY).put_u32(LOCATION_ARRAY + 0x44, LOCATION_DATA);
        for (i, word) in words.into_iter().enumerate() {
            let at = LOCATION_DATA + i as u32 * LOCATION;
            let next = if i < 2 { 0x8000_0000 | (i as u32 + 1) } else { NONE };
            g.put_u32(at + 4, next).put_u16(at + 2, word);
        }
        g
    }

    #[test]
    fn mode_3_takes_the_first_location_and_advances_the_head() {
        let g = chain([0, 0, 0]);
        let mut head = 0x8000_0000;
        assert_eq!(find_location(&g, &mut head, 3), Ok(LOCATION_DATA));
        assert_eq!(head, 0x8000_0001);
        let mut head = NONE;
        assert_eq!(find_location(&g, &mut head, 3), Ok(0));
    }

    #[test]
    fn mode_1_wants_a_flagged_location_and_other_modes_an_unflagged_one() {
        let g = chain([0, 0x8000, 0xffff]);
        let mut head = 0x8000_0000;
        assert_eq!(find_location(&g, &mut head, 1), Ok(LOCATION_DATA + LOCATION), "the first flagged");
        assert_eq!(head, 0x8000_0002);
        let mut head = 0x8000_0001;
        assert_eq!(find_location(&g, &mut head, 0), Ok(LOCATION_DATA + 2 * LOCATION), "0xffff is not flagged");
        let g = chain([0x8000, 0x8000, 0x8000]);
        let mut head = 0x8000_0000;
        assert_eq!(find_location(&g, &mut head, 0), Ok(0), "none unflagged: the chain runs out");
        assert_eq!(head, NONE);
    }

    const ATTACH_ARRAY: u32 = 0x0065_0000;
    const ATTACH_DATA: u32 = 0x0065_1000;
    const ATTACH_BITS: u32 = 0x0065_2000;

    fn attachments() -> FakeGuest {
        let mut g = FakeGuest::new();
        put_attachments(&mut g);
        g
    }

    fn put_attachments(g: &mut FakeGuest) {
        g.put_u32(ATTACHMENTS, ATTACH_ARRAY);
        g.put_u32(ATTACH_ARRAY + 0x20, 4).put_u32(ATTACH_ARRAY + 0x24, 24).put_u32(ATTACH_ARRAY + 0x38, 0);
        g.put_u32(ATTACH_ARRAY + 0x44, ATTACH_DATA).put_u32(ATTACH_ARRAY + 0x48, ATTACH_BITS).put_u16(ATTACH_ARRAY + 0x40, 0x8000);
        g.put_u32(ATTACH_BITS, 0).put_u32(ATTACH_DATA, 0).put_u32(ATTACH_DATA + 4, 0);
        g.put(ATTACH_DATA, &[0u8; 96]);
    }

    /// An effect in tag 1 whose definition has one event of 3 seconds, a
    /// looping source `source` at chain 1, and a location chain of one.
    fn stoppable(source: u32) -> (FakeGuest, Effect) {
        let mut g = world(0, &[]);
        g.put_u32(EVENTS + 8, 3.0f32.to_bits()).put_u32(EVENTS + 0xc, 3.0f32.to_bits());
        g.put_u32(DEF + 0x20, source).put_u16(DEF + 0x24, 1);
        g.put_u32(LOCATIONS, LOCATION_ARRAY).put_u32(LOCATION_ARRAY + 0x44, LOCATION_DATA);
        g.put_u32(LOCATION_DATA + 4, NONE).put_u16(LOCATION_DATA + 2, 0);
        put_attachments(&mut g);
        let mut e = Effect::default();
        e.set_definition(1);
        e.set_attachment(NONE);
        e.set_lifetime(NONE);
        e.set_flags(0x14);
        e.set_location_head(1, 0x8000_0000);
        (g, e)
    }

    #[test]
    fn a_stop_clears_its_bit_starts_event_0_and_attaches_the_source() {
        let (mut g, mut e) = stoppable(0x55);
        let mut seed = 0x1234;
        stop(&mut e, 0x8001_0002, &mut g, &mut Seeds { word0: &mut seed }).unwrap();
        assert_eq!(e.flags(), 0x10, "bit 2 clear, bit 0 clear");
        assert_eq!((e.raw_u16(0x5c), e.raw_u32(0x60), e.raw_u32(0x64)), (0, 0, 3.0f32.to_bits()));
        assert_eq!(seed, 0x1234, "an equal pair draws nothing");
        assert_eq!(e.attachment() & 0xffff, 0, "the attachment is the first record");
        assert_eq!(g.u32(ATTACH_DATA + 0xc), Ok(0x55));
        assert_eq!(g.u32(ATTACH_DATA + 0x10), Ok(0x8001_0002));
    }

    #[test]
    fn a_stop_with_no_source_or_an_attachment_or_no_location_attaches_nothing() {
        let (mut g, mut e) = stoppable(NONE);
        stop(&mut e, 0x8001_0002, &mut g, &mut Seeds { word0: &mut 0 }).unwrap();
        assert_eq!(e.attachment(), NONE, "no source");
        let (mut g, mut e) = stoppable(0x55);
        e.set_attachment(0x8000_0007);
        stop(&mut e, 0x8001_0002, &mut g, &mut Seeds { word0: &mut 0 }).unwrap();
        assert_eq!(e.attachment(), 0x8000_0007, "an attachment is kept");
        let (mut g, mut e) = stoppable(0x55);
        e.set_location_head(1, NONE);
        stop(&mut e, 0x8001_0002, &mut g, &mut Seeds { word0: &mut 0 }).unwrap();
        assert_eq!(e.attachment(), NONE, "no location in the chain");
        let (mut g, mut e) = stoppable(0x55);
        g.put_u16(DEF + 0x24, 0xffff);
        stop(&mut e, 0x8001_0002, &mut g, &mut Seeds { word0: &mut 0 }).unwrap();
        assert_eq!(e.attachment(), NONE, "no chain number");
    }

    #[test]
    fn a_range_of_durations_draws_from_the_chosen_word() {
        let (mut g, mut e) = stoppable(NONE);
        g.put_u32(EVENTS + 0xc, 5.0f32.to_bits());
        g.put_u32(random::STREAM, 0x0062_0000).put_u32(random::SCALE, 0x3780_0000);
        g.put_u32(0x0062_0004, 9);
        // Definition flag bit 2 clear: word 4 of the stream, the guest's.
        stop(&mut e, 0x8001_0002, &mut g, &mut Seeds { word0: &mut 7 }).unwrap();
        assert_eq!(g.u32(0x0062_0004), Ok(random::next(9)));
        // Bit 2 set: word 0, the world's.
        let (mut g, mut e) = stoppable(NONE);
        g.put_u32(EVENTS + 0xc, 5.0f32.to_bits());
        g.put_u32(random::STREAM, 0x0062_0000).put_u32(random::SCALE, 0x3780_0000);
        g.put_u32(0x0062_0004, 9).put_u32(DEF, 4);
        let mut word0 = 7;
        stop(&mut e, 0x8001_0002, &mut g, &mut Seeds { word0: &mut word0 }).unwrap();
        assert_eq!((word0, g.u32(0x0062_0004)), (random::next(7), Ok(9)));
    }

    #[test]
    fn an_attachment_is_a_new_record_of_the_source_and_the_owner() {
        let mut g = attachments();
        let handle = attach(&mut g, 0x1234, 0x8001_0003).unwrap();
        assert_eq!(handle & 0xffff, 0);
        let at = ATTACH_DATA;
        assert_eq!((g.u8(at + 2), g.u8(at + 3)), (Ok(3), Ok(3)));
        assert_eq!((g.u16(at + 4), g.u16(at + 6)), (Ok(0x0101), Ok(0xffff)));
        assert_eq!((g.u32(at + 8), g.u32(at + 0xc), g.u32(at + 0x10)), (Ok(0), Ok(0x1234), Ok(0x8001_0003)));
        assert_eq!(attach(&mut g, NONE, 1), Ok(NONE), "no source, no record");
    }

    #[test]
    fn a_full_array_answers_none() {
        let mut g = attachments();
        g.put_u32(ATTACH_ARRAY + 0x20, 0);
        assert_eq!(attach(&mut g, 7, 1), Ok(NONE));
    }
}
