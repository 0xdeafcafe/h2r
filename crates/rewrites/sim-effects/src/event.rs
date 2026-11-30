//! The effect event clock's four leaves, typed (docs/rewrites/sim-effects/effects-parts.md,
//! "The event clock"): the stream chooser `0x177c20`, the next event
//! `0x179190`, the event start `0x1782a0` and the particle systems' clock
//! `0x17add0`. The update `0x1792b0` (`engine::sim_effects::events`) calls
//! them; each runs here over guest memory, with no guest call.
//!
//! The effect datum is the guest's array element (`0x190` bytes, the pool
//! `[0x4ea93c]`); an event is `0x38` bytes of the definition's block
//! `+0x14`/`+0x18`; a particle system `0x54` bytes of the array at
//! `[0x510c74]`. The random draws are the shared stream's (`random`), run on
//! an x87 state with the game's control word ([`CONTROL`]): the leaves leave
//! the x87 stack as they found it.
//!
//! | Function | Reads | Writes |
//! |---|---|---|
//! | `177c20` | the definition flags `+0` bit 2, the stream `[0x4e7408]` | nothing |
//! | `179190` | flags `+2`, event `+5c`; the definition's loop event `+4`, count `+14`, events `+18`; each chance `+4` | the seed it draws from |
//! | `1782a0` | the effect's salt, the definition's events | flags bit 0, `+5c`, `+60`, `+64`, the seed |
//! | `17add0` | `+5c`, `+5e`, `+64`, the systems' event `+14` and next `+38` | each system's `+4`, `+8`, flag byte `+c` |

use guest_layout::DatumHandle;
use guest_layout::datum::DatumArray;
use guest_layout::memory::{GuestMemory, MemFault};
use x87::abi::X87Abi;

use crate::random;
use crate::table::{ARRAY, NONE};

/// The tag table's pointer (`[0x4e3b44]`): 16-byte records whose `+8` is
/// the tag's data.
pub const TAGS: u32 = 0x004e_3b44;
/// The particle systems' array pointer (`[0x510c74]`), `0x54` bytes each.
pub const SYSTEMS: u32 = 0x0051_0c74;
/// `1.0f32`, the clock's unit (`0x45dbc0`).
pub const ONE: u32 = 0x0045_dbc0;
/// The x87 control word the game runs with: 53-bit precision, round to
/// nearest, every exception masked.
pub const CONTROL: u16 = 0x027f;
/// A system's size.
pub const SYSTEM: u32 = 0x54;
/// An event's size.
pub const EVENT: u32 = 0x38;
/// An effect datum's flags bit 0 (`1782a0` clears it: the event is not
/// running its parts) and the two that keep a looping effect going.
const RUNNING: u8 = 1;
const LOOPS: u16 = (1 << 1) | (1 << 9);

pub(crate) fn state() -> X87Abi {
    X87Abi { control: CONTROL, ..X87Abi::default() }
}

pub(crate) fn drawn<T>(what: &str, r: Result<T, random::Refused>) -> T {
    r.unwrap_or_else(|_| panic!("effect event clock: the {what} draw refused on the x87 state"))
}

/// The definition's data for the tag datum `tag` (its index selects the
/// record): `[[tags] + (tag & 0xffff) * 16 + 8]`.
pub fn definition(m: &dyn GuestMemory, tag: u32) -> Result<u32, MemFault> {
    m.u32(m.u32(TAGS)?.wrapping_add((tag & 0xffff) << 4).wrapping_add(8))
}

/// `177c20 (eax: the definition's tag datum) -> eax`: the address of the
/// seed the effect draws from: word 0 of the shared stream `[0x4e7408]`
/// when the definition's flag bit 2 is set, else word `+4`.
pub fn stream(m: &dyn GuestMemory, tag: u32) -> Result<u32, MemFault> {
    let flags = m.u32(definition(m, tag)?)?;
    let base = m.u32(random::STREAM)?;
    Ok(if (flags >> 2) & 1 == 0 { base.wrapping_add(4) } else { base })
}

/// `179190 (effect: stack 0) -> eax`: the index of the event after the
/// effect's current one.
///
/// A looping effect (flag bit 1 or 9) at its last event goes to the
/// definition's loop event (`+4`, 0 when it is -1); any other effect to the
/// following one. An event whose chance (`+4`) is above 0 is skipped when a
/// draw from the effect's stream is below it, and the next is tried; the
/// answer is the first not skipped, at or past the event count when none
/// is.
pub fn next_event(m: &mut dyn GuestMemory, effect: u32) -> Result<u32, MemFault> {
    let tag = m.u32(effect.wrapping_add(4))?;
    let def = definition(m, tag)?;
    let mut loop_event = i32::from(m.u16(def.wrapping_add(4))? as i16);
    let flags = m.u16(effect.wrapping_add(2))?;
    let count = m.u32(def.wrapping_add(0x14))? as i32;
    let last = count.wrapping_sub(1);
    let mut at = i32::from(m.u16(effect.wrapping_add(0x5c))? as i16);
    let loops = flags & LOOPS != 0;
    if loops && loop_event == -1 {
        loop_event = 0;
    }
    loop {
        let flags = m.u16(effect.wrapping_add(2))?;
        at = if flags & LOOPS != 0 && at == last && loop_event != -1 { loop_event } else { at.wrapping_add(1) };
        if at >= count {
            return Ok(at as u32);
        }
        let events = m.u32(def.wrapping_add(0x18))?;
        let chance = m.u32(events.wrapping_add((at as u32).wrapping_mul(EVENT)).wrapping_add(4))?;
        // `comiss chance, 0`, `jbe`: no chance, a negative one or a NaN is
        // not drawn for.
        let drawn_for = f32::from_bits(chance) > 0.0;
        if !drawn_for {
            return Ok(at as u32);
        }
        let seed_at = stream(m, tag)?;
        let seed = m.u32(seed_at)?;
        let scale = m.u32(random::SCALE)?;
        let mut s = state();
        let seed = drawn("chance", random::unit(&mut s, seed, scale));
        m.set_u32(seed_at, seed)?;
        // `fld chance; fcomip st, st(1)`, `ja`: the chance above the draw
        // skips the event.
        if !drawn("chance", random::below(&mut s, chance)) {
            return Ok(at as u32);
        }
    }
}

/// `17add0 (edx: the effect's datum)`: each of the event's particle systems
/// follows the clock. The effect's systems are the list from `+0xfc`
/// (system `+0x38` the next, -1 ends it). A system of the current event
/// (`+5c`) is running (flag byte `+0xc` bit 0), its time `+4` is 0 and its
/// rate `+8` is `1 / duration` (`+0x64`), or 1.0 when the duration is not
/// above 0; a system of the previous event (`+5e`) stops.
pub fn beams(m: &mut dyn GuestMemory, effect: u32) -> Result<(), MemFault> {
    let head = m.u32(effect.wrapping_add(0xfc))?;
    if head == NONE {
        return Ok(());
    }
    let current = m.u16(effect.wrapping_add(0x5c))? as i16;
    let previous = m.u16(effect.wrapping_add(0x5e))? as i16;
    let duration = m.u32(effect.wrapping_add(0x64))?;
    beams_with(m, head, current, previous, duration)
}

/// [`beams`] over the effect's values: the system list head `+fc` (not
/// -1), the current event `+5c`, the previous one `+5e` and the duration
/// `+64` as the bits it holds. The typed kernels over the effects store
/// (`crate::lifecycle`) call it with the record's.
pub fn beams_with(m: &mut dyn GuestMemory, head: u32, current: i16, previous: i16, duration: u32) -> Result<(), MemFault> {
    let mut system = head;
    if system == NONE {
        return Ok(());
    }
    let one = m.u32(ONE)?;
    let systems = m.u32(SYSTEMS)?;
    let (current, previous) = (i32::from(current), i32::from(previous));
    let duration = f32::from_bits(duration);
    loop {
        let data = m.u32(systems.wrapping_add(0x44))?;
        let at = data.wrapping_add((system & 0xffff).wrapping_mul(SYSTEM));
        let owner = m.u32(at.wrapping_add(0x14))? as i32;
        if owner == current {
            let flags = m.u8(at.wrapping_add(0xc))?;
            m.set_u8(at.wrapping_add(0xc), flags | RUNNING)?;
            m.set_u32(at.wrapping_add(4), 0)?;
            let rate = if duration > 0.0 { (f32::from_bits(one) / duration).to_bits() } else { one };
            m.set_u32(at.wrapping_add(8), rate)?;
        } else if owner == previous {
            let flags = m.u8(at.wrapping_add(0xc))?;
            m.set_u8(at.wrapping_add(0xc), flags & !RUNNING)?;
        }
        system = m.u32(at.wrapping_add(0x38))?;
        if system == NONE {
            return Ok(());
        }
    }
}

/// `1782a0 (edx: the effect's handle, di: the event)`: starts event `event`
/// of the effect, or does nothing when the handle is none, its slot is past
/// the array's count, its salt is 0 or not the handle's, or the event is
/// outside the definition's block.
///
/// The effect's flag bit 0 is cleared, its current event (`+5c`) is the
/// event and its time (`+60`) 0. The duration (`+64`) is the event's lower
/// bound (`+8`) when it is equal to the upper (`+0xc`); otherwise a draw from
/// the effect's stream between them, stored as an `f32`. It ends in
/// [`beams`].
pub fn start_event(m: &mut dyn GuestMemory, handle: u32, event: i16) -> Result<(), MemFault> {
    if handle == NONE {
        return Ok(());
    }
    let header = m.u32(ARRAY)?;
    let slot = handle & 0xffff;
    if slot as i32 >= m.u32(header.wrapping_add(0x38))? as i32 {
        return Ok(());
    }
    let datum = m
        .u32(header.wrapping_add(0x44))?
        .wrapping_add(m.u32(header.wrapping_add(0x24))?.wrapping_mul(slot));
    let salt = m.u16(datum)? as i16;
    if salt == 0 || i32::from(salt) != (handle as i32) >> 16 {
        return Ok(());
    }
    let tag = m.u32(datum.wrapping_add(4))?;
    let def = definition(m, tag)?;
    if event < 0 || i32::from(event) >= m.u32(def.wrapping_add(0x14))? as i32 {
        return Ok(());
    }
    let events = m.u32(def.wrapping_add(0x18))?;
    let at = events.wrapping_add((i32::from(event) as u32).wrapping_mul(EVENT));
    let flags = m.u8(datum.wrapping_add(2))?;
    m.set_u8(datum.wrapping_add(2), flags & !RUNNING)?;
    m.set_u16(datum.wrapping_add(0x5c), event as u16)?;
    m.set_u32(datum.wrapping_add(0x60), 0)?;
    let (lo, hi) = (m.u32(at.wrapping_add(8))?, m.u32(at.wrapping_add(0xc))?);
    // `ucomiss lo, hi`, `test ah, 44h`, `jp`: only an ordered, equal pair
    // takes the value as it is; less, greater and unordered all draw.
    if f32::from_bits(lo) == f32::from_bits(hi) {
        m.set_u32(datum.wrapping_add(0x64), lo)?;
    } else {
        let seed_at = stream(m, m.u32(datum.wrapping_add(4))?)?;
        let seed = m.u32(seed_at)?;
        let scale = m.u32(random::SCALE)?;
        let mut s = state();
        let seed = drawn("duration", random::range(&mut s, seed, scale, lo, hi));
        m.set_u32(seed_at, seed)?;
        let value = drawn("duration", random::store_f32(&mut s));
        m.set_u32(datum.wrapping_add(0x64), value)?;
    }
    beams(m, datum)
}

/// The effect locations' array pointer (`[0x4ea938]`): `0x3c`-byte
/// elements whose `+4` names the next location of the chain.
pub const LOCATIONS: u32 = 0x004e_a938;
/// A location's size.
pub const LOCATION: u32 = 0x3c;

/// The chain free of `1773a0` (the effect's unlink): frees the location
/// `head` names and each one its `+4` names after it (read before the
/// element is freed), until a link of -1, as `datum_delete` `0x16ba40`
/// frees each (`DatumArray::delete`, the port of it).
pub fn free_locations(m: &mut dyn GuestMemory, head: u32) -> Result<(), MemFault> {
    let pool = m.u32(LOCATIONS)?;
    let array = DatumArray::at(pool);
    let mut at = head;
    loop {
        let data = m.u32(pool.wrapping_add(0x44))?;
        let next = m.u32(data.wrapping_add((at & 0xffff).wrapping_mul(LOCATION)).wrapping_add(4))?;
        array.delete(m, DatumHandle(at))?;
        if next == NONE {
            return Ok(());
        }
        at = next;
    }
}

/// The system chain walk of `177610` (the effect's end): clears bit 0 of the
/// flag word `+c` of the system `first` and of each system its link `+3c`
/// names, until a link of -1. A system's slot is its handle's low half, as
/// `beams` indexes it.
pub fn stop_systems(m: &mut dyn GuestMemory, first: u32) -> Result<(), MemFault> {
    let base = m.u32(m.u32(SYSTEMS)?.wrapping_add(0x44))?;
    let mut at = first;
    loop {
        let system = base.wrapping_add((at & 0xffff).wrapping_mul(SYSTEM));
        let flags = m.u16(system.wrapping_add(0xc))?;
        m.set_u16(system.wrapping_add(0xc), flags & !1)?;
        at = m.u32(system.wrapping_add(0x3c))?;
        if at == NONE {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const POOL_HEADER: u32 = 0x0060_0000;
    const DATA: u32 = 0x0060_1000;
    const TAG_TABLE: u32 = 0x0061_0000;
    const DEF: u32 = 0x0061_1000;
    const EVENTS: u32 = 0x0061_2000;
    const STREAM_WORDS: u32 = 0x0062_0000;
    const SYSTEM_ARRAY: u32 = 0x0063_0000;
    const SYSTEM_DATA: u32 = 0x0063_1000;
    /// Slot 2 of the pool, salt 0x8001.
    const HANDLE: u32 = 0x8001_0002;
    const EFFECT: u32 = DATA + 2 * 0x190;
    /// `2^-16`.
    const SCALE_BITS: u32 = 0x3780_0000;

    fn put_event(g: &mut FakeGuest, index: u32, chance: f32, lo: f32, hi: f32) {
        let at = EVENTS + index * EVENT;
        g.put_u32(at + 4, chance.to_bits()).put_u32(at + 8, lo.to_bits()).put_u32(at + 0xc, hi.to_bits());
    }

    /// An effect in slot 2 of tag 1, whose definition has `events` events,
    /// loop event `loop_event`, definition flags `def_flags`, and effect
    /// flags `flags`, current event `current`.
    fn world(events: u32, loop_event: i16, def_flags: u32, flags: u16, current: i16) -> FakeGuest {
        let mut g = FakeGuest::new();
        g.put_u32(ARRAY, POOL_HEADER).put_u32(POOL_HEADER + 0x24, 0x190).put_u32(POOL_HEADER + 0x38, 3);
        g.put_u32(POOL_HEADER + 0x44, DATA);
        g.put_u16(EFFECT, 0x8001).put_u16(EFFECT + 2, flags).put_u32(EFFECT + 4, 1);
        g.put_u16(EFFECT + 0x5c, current as u16).put_u16(EFFECT + 0x5e, 0xffff);
        g.put_u32(TAGS, TAG_TABLE).put_u32(TAG_TABLE + 16 + 8, DEF);
        g.put_u32(DEF, def_flags).put_u16(DEF + 4, loop_event as u16);
        g.put_u32(DEF + 0x14, events).put_u32(DEF + 0x18, EVENTS);
        g.put_u32(random::STREAM, STREAM_WORDS).put_u32(random::SCALE, SCALE_BITS);
        g.put_u32(STREAM_WORDS, 0).put_u32(STREAM_WORDS + 4, 0);
        for i in 0..events {
            put_event(&mut g, i, 0.0, 1.0, 1.0);
        }
        g
    }

    #[test]
    fn the_stream_is_word_0_with_bit_2_and_word_4_without() {
        let g = world(1, -1, 4, 0, 0);
        assert_eq!(stream(&g, 1), Ok(STREAM_WORDS));
        let g = world(1, -1, 0, 0, 0);
        assert_eq!(stream(&g, 1), Ok(STREAM_WORDS + 4));
        // Only the tag's index selects the definition.
        assert_eq!(stream(&g, 0xabcd_0001), Ok(STREAM_WORDS + 4));
    }

    #[test]
    fn the_next_event_is_the_following_one_when_no_chance_is_set() {
        let mut g = world(3, -1, 0, 0, 0);
        assert_eq!(next_event(&mut g, EFFECT), Ok(1));
        // No chance, no draw: the stream is untouched.
        assert_eq!(g.u32(STREAM_WORDS + 4), Ok(0));
    }

    #[test]
    fn the_end_of_the_block_is_the_count() {
        let mut g = world(3, -1, 0, 0, 2);
        assert_eq!(next_event(&mut g, EFFECT), Ok(3));
        let mut g = world(3, -1, 0, 0, 5);
        assert_eq!(next_event(&mut g, EFFECT), Ok(6), "past the end stays past it");
    }

    #[test]
    fn a_looping_effect_goes_back_from_its_last_event() {
        // Flag bit 1: the loop event 1.
        let mut g = world(3, 1, 0, 1 << 1, 2);
        assert_eq!(next_event(&mut g, EFFECT), Ok(1));
        // Bit 9; a loop event of -1 is event 0.
        let mut g = world(3, -1, 0, 1 << 9, 2);
        assert_eq!(next_event(&mut g, EFFECT), Ok(0));
        // Not at the last event: the following one.
        let mut g = world(3, 1, 0, 1 << 1, 0);
        assert_eq!(next_event(&mut g, EFFECT), Ok(1));
        // Not looping: the end.
        let mut g = world(3, 1, 0, 0, 2);
        assert_eq!(next_event(&mut g, EFFECT), Ok(3));
    }

    /// The first draw from seed 0 is 0x3c6e / 65536, about 0.236.
    #[test]
    fn a_chance_above_the_draw_skips_the_event_and_the_next_draws_again() {
        let mut g = world(4, -1, 0, 0, 0);
        put_event(&mut g, 1, 0.5, 1.0, 1.0);
        put_event(&mut g, 2, 0.5, 1.0, 1.0);
        // Event 1: the draw is 0.236, below 0.5: skipped. Event 2 draws
        // again; event 3 has no chance and is taken.
        let seed1 = random::next(0);
        let seed2 = random::next(seed1);
        let second = f64::from(seed2 >> 16) / 65536.0;
        let want = if 0.5 > second { 3 } else { 2 };
        assert_eq!(next_event(&mut g, EFFECT), Ok(want));
        assert_eq!(g.u32(STREAM_WORDS + 4), Ok(seed2), "two draws, in order");
    }

    #[test]
    fn a_chance_below_the_draw_keeps_the_event() {
        let mut g = world(3, -1, 0, 0, 0);
        put_event(&mut g, 1, 0.1, 1.0, 1.0);
        assert_eq!(next_event(&mut g, EFFECT), Ok(1));
        assert_eq!(g.u32(STREAM_WORDS + 4), Ok(random::next(0)), "one draw");
        // The stream chosen by the definition's bit 2 takes the draw.
        let mut g = world(3, -1, 4, 0, 0);
        put_event(&mut g, 1, 0.1, 1.0, 1.0);
        next_event(&mut g, EFFECT).unwrap();
        assert_eq!((g.u32(STREAM_WORDS), g.u32(STREAM_WORDS + 4)), (Ok(random::next(0)), Ok(0)));
    }

    #[test]
    fn a_nan_or_negative_chance_is_not_drawn_for() {
        for chance in [f32::NAN, -1.0, -0.0] {
            let mut g = world(3, -1, 0, 0, 0);
            put_event(&mut g, 1, chance, 1.0, 1.0);
            assert_eq!(next_event(&mut g, EFFECT), Ok(1), "{chance}");
            assert_eq!(g.u32(STREAM_WORDS + 4), Ok(0), "{chance}: no draw");
        }
    }

    #[test]
    fn an_event_that_does_not_read_faults() {
        let mut g = world(3, -1, 0, 0, 0);
        g.put_u32(DEF + 0x18, 0x0070_0000);
        assert!(next_event(&mut g, EFFECT).is_err());
    }

    fn systems(g: &mut FakeGuest, events: &[(i32, u8)]) {
        g.put_u32(SYSTEMS, SYSTEM_ARRAY).put_u32(SYSTEM_ARRAY + 0x44, SYSTEM_DATA);
        g.put_u32(ONE, 1.0f32.to_bits());
        for (i, &(event, flags)) in events.iter().enumerate() {
            let at = SYSTEM_DATA + i as u32 * SYSTEM;
            let next = if i + 1 < events.len() { 0x8000_0000 | (i as u32 + 1) } else { NONE };
            g.put_u32(at + 0x14, event as u32).put_u8(at + 0xc, flags).put_u32(at + 0x38, next);
            g.put_u32(at + 4, 0x1234).put_u32(at + 8, 0x5678);
        }
        g.put_u32(EFFECT + 0xfc, 0x8000_0000);
    }

    #[test]
    fn the_current_events_systems_run_and_the_previous_ones_stop() {
        let mut g = world(3, -1, 0, 0, 1);
        g.put_u16(EFFECT + 0x5e, 0).put_f32(EFFECT + 0x64, 4.0);
        // Systems of events 1 (current), 0 (previous, running), 2 (neither, running).
        systems(&mut g, &[(1, 0), (0, 0x1d), (2, 0x1d)]);
        beams(&mut g, EFFECT).unwrap();
        let at = |i: u32| SYSTEM_DATA + i * SYSTEM;
        assert_eq!((g.u8(at(0) + 0xc), g.u32(at(0) + 4), g.u32(at(0) + 8)), (Ok(1), Ok(0), Ok(0.25f32.to_bits())));
        assert_eq!(g.u8(at(1) + 0xc), Ok(0x1c), "the previous event's system stops");
        assert_eq!((g.u32(at(1) + 4), g.u32(at(1) + 8)), (Ok(0x1234), Ok(0x5678)), "its time is left");
        assert_eq!(g.u8(at(2) + 0xc), Ok(0x1d), "another event's is left");
    }

    #[test]
    fn a_duration_that_is_not_above_zero_runs_at_rate_one() {
        for duration in [0.0f32, -2.0, f32::NAN] {
            let mut g = world(3, -1, 0, 0, 1);
            g.put_f32(EFFECT + 0x64, duration);
            systems(&mut g, &[(1, 0)]);
            beams(&mut g, EFFECT).unwrap();
            assert_eq!(g.u32(SYSTEM_DATA + 8), Ok(1.0f32.to_bits()), "{duration}");
        }
    }

    #[test]
    fn no_systems_is_nothing() {
        let mut g = world(3, -1, 0, 0, 1);
        g.put_u32(EFFECT + 0xfc, NONE);
        // The systems array is not even mapped.
        assert_eq!(beams(&mut g, EFFECT), Ok(()));
    }

    #[test]
    fn an_equal_pair_is_the_duration_with_no_draw() {
        let mut g = world(3, -1, 0, 1, 0);
        put_event(&mut g, 2, 0.0, 3.0, 3.0);
        g.put_u32(EFFECT + 0xfc, NONE);
        start_event(&mut g, HANDLE, 2).unwrap();
        assert_eq!(g.u8(EFFECT + 2), Ok(0), "flag bit 0 clear");
        assert_eq!((g.u16(EFFECT + 0x5c), g.u32(EFFECT + 0x60), g.u32(EFFECT + 0x64)), (Ok(2), Ok(0), Ok(3.0f32.to_bits())));
        assert_eq!(g.u32(STREAM_WORDS + 4), Ok(0), "no draw");
    }

    #[test]
    fn a_range_draws_between_the_bounds_and_stores_an_f32() {
        let mut g = world(3, -1, 0, 0, 0);
        put_event(&mut g, 1, 0.0, 2.0, 4.0);
        g.put_u32(EFFECT + 0xfc, NONE);
        start_event(&mut g, HANDLE, 1).unwrap();
        let seed = random::next(0);
        assert_eq!(g.u32(STREAM_WORDS + 4), Ok(seed));
        let want = 2.0f32 + 2.0 * ((seed >> 16) as f32 / 65536.0);
        assert_eq!(g.u32(EFFECT + 0x64), Ok(want.to_bits()));
        // An unordered pair draws too.
        let mut g = world(3, -1, 0, 0, 0);
        put_event(&mut g, 1, 0.0, f32::NAN, 4.0);
        g.put_u32(EFFECT + 0xfc, NONE);
        start_event(&mut g, HANDLE, 1).unwrap();
        assert_eq!(g.u32(STREAM_WORDS + 4), Ok(seed));
    }

    #[test]
    fn a_start_that_fails_a_check_changes_nothing() {
        let before = |g: &FakeGuest| (g.u8(EFFECT + 2), g.u16(EFFECT + 0x5c), g.u32(EFFECT + 0x64));
        let cases: [(u32, i16); 5] = [
            (NONE, 1),            // no handle
            (0x8001_0003, 1),     // slot 3 is at the count
            (0x8002_0002, 1),     // another salt
            (HANDLE, -1),         // a negative event
            (HANDLE, 3),          // past the events
        ];
        for (handle, event) in cases {
            let mut g = world(3, -1, 0, 1, 0);
            put_event(&mut g, 1, 0.0, 2.0, 4.0);
            let was = before(&g);
            start_event(&mut g, handle, event).unwrap();
            assert_eq!(before(&g), was, "{handle:#x} {event}");
        }
        // A free slot (salt 0).
        let mut g = world(3, -1, 0, 1, 0);
        g.put_u16(EFFECT, 0);
        let was = before(&g);
        start_event(&mut g, HANDLE, 1).unwrap();
        assert_eq!(before(&g), was);
    }

    #[test]
    fn the_unlink_frees_each_location_of_the_chain_and_leaves_the_rest() {
        const POOL: u32 = 0x0064_0000;
        const DATA: u32 = 0x0064_1000;
        const BITS: u32 = 0x0064_2000;
        let mut g = FakeGuest::new();
        g.put_u32(LOCATIONS, POOL);
        g.put_u32(POOL + 0x20, 8).put_u32(POOL + 0x24, LOCATION).put_u32(POOL + 0x34, 4);
        g.put_u32(POOL + 0x38, 4).put_u32(POOL + 0x3c, 4).put_u32(POOL + 0x44, DATA).put_u32(POOL + 0x48, BITS);
        g.put_u32(BITS, 0b1111);
        let at = |i: u32| DATA + i * LOCATION;
        // Slots 0 -> 2 -> 1 chained by `+4`; slot 3 is another effect's.
        for (i, salt, next) in [(0, 0x8001u16, 0x8003_0002u32), (2, 0x8003, 0x8002_0001), (1, 0x8002, NONE), (3, 0x8004, NONE)] {
            g.put_u16(at(i), salt).put_u32(at(i) + 4, next);
        }
        free_locations(&mut g, 0x8001_0000).unwrap();
        assert_eq!((g.u16(at(0)), g.u16(at(1)), g.u16(at(2)), g.u16(at(3))), (Ok(0), Ok(0), Ok(0), Ok(0x8004)));
        assert_eq!(g.u32(BITS), Ok(0b1000));
        assert_eq!((g.u32(POOL + 0x3c), g.u32(POOL + 0x38)), (Ok(1), Ok(4)));
    }

    #[test]
    fn the_end_stops_each_system_of_the_chain_and_no_other() {
        let mut g = FakeGuest::new();
        g.put_u32(SYSTEMS, SYSTEM_ARRAY).put_u32(SYSTEM_ARRAY + 0x44, SYSTEM_DATA);
        let at = |i: u32| SYSTEM_DATA + i * SYSTEM;
        // Systems 2 -> 0 chained by `+3c`; system 1 is outside the chain.
        g.put_u16(at(2) + 0xc, 0x0103).put_u32(at(2) + 0x3c, 0x8000_0000);
        g.put_u16(at(0) + 0xc, 0x0001).put_u32(at(0) + 0x3c, NONE);
        g.put_u16(at(1) + 0xc, 0x0003);
        stop_systems(&mut g, 0x8000_0002).unwrap();
        assert_eq!((g.u16(at(2) + 0xc), g.u16(at(0) + 0xc), g.u16(at(1) + 0xc)), (Ok(0x0102), Ok(0), Ok(3)));
    }

    #[test]
    fn a_start_ends_in_the_systems_clock() {
        let mut g = world(3, -1, 0, 0, 0);
        put_event(&mut g, 1, 0.0, 2.0, 2.0);
        systems(&mut g, &[(1, 0)]);
        start_event(&mut g, HANDLE, 1).unwrap();
        assert_eq!((g.u8(SYSTEM_DATA + 0xc), g.u32(SYSTEM_DATA + 8)), (Ok(1), Ok(0.5f32.to_bits())));
    }
}
