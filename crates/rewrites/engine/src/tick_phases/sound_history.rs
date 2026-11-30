//! Tick phase 5, `0x20b660` (`periodic_sound_walk` in the driver's
//! table): on a local game, every `round((i16) [T+2] * [0x45e028])` ticks,
//! each `snd!` tag whose class keeps a history counts its 5-bit history
//! counter down by one. The system is [`sim_sound::history`]
//! (docs/rewrites/sim-world/sim-world.md, "The phase stores"); this module is
//! its import and scatter. The phase calls nothing in the guest.
//!
//! The guest body (`0x20b660..0x20b925`). `T` is the game time
//! `[0x510c54]`, `E` `[0x4e6948]`, `S` `[0x4e034c]`, `X` the tag entries
//! `[0x4e3b44]` (16 bytes a tag, `+8` its data):
//!
//! | Step | Here |
//! |---|---|
//! | 1, 2 | the gate (`T+2`, `T+8`, `[0x45e028]`, `E+8`) read into [`Gate`]; [`history::due`] |
//! | 3 to 6 | the import: each `snd!` tag (`0x122c70`) whose class row `[g+4] + 0x5c * (i8) d[2]` has `+0xa` bit 5 set, with `d[0xa]` 1 and a last entry (`0x219430`), names its counter's bit position ([`history::position`]) |
//! | 7 | the 5 bits at each position are the store's cells; [`History::decay`]; the cells are written back to `[0x51e9ec]` |
//!
//! A period of 0 on a local game is the guest's divide fault: a named
//! panic in the system.

use guest_layout::entry::{Cx, EntryError};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::tags::{self, GroupTag};
use sim_sound::history::{self, Gate, HISTORY, History};

pub use sim_sound::history::bits_for;

pub use super::fpu::fistp_f32 as fistp;

/// The phase's guest entry.
pub const ENTRY: u32 = 0x0020_b660;
/// Nothing: the phase's callees are ported.
pub const GUEST_CALLS: &[u32] = &[];
/// `0x122c70`, the tag iterator.
pub const TAG_NEXT: u32 = 0x0012_2c70;
/// `0x219430`, a sound's last history entry.
pub const HISTORY_LAST: u32 = 0x0021_9430;
/// The game time; `+2` its rate (`i16`), `+8` its tick.
pub const TIME: u32 = guest_layout::points::GAME_TIME.base;
/// The game engine globals; `+8` the game's kind (1 local).
pub const ENGINE: u32 = crate::game_seam::engine::ENGINE;
/// Seconds between the walks.
pub const PERIOD: u32 = 0x0045_e028;
/// The scenario-side globals: `+0xc0` a count, `+0xc4` the block.
pub const GLOBALS: u32 = 0x004e_034c;
/// The tag entries pointer.
pub const ENTRIES: u32 = tags::TAG_ENTRIES_GLOBAL;
/// The tag index pointer.
pub const INDEX: u32 = tags::TAG_INDEX_GLOBAL;
/// The sound ranges' owner; `+0x24` their 12-byte rows.
pub const RANGES: u32 = 0x0051_ebd4;
/// The history bits.
pub const BITS: u32 = 0x0051_e9ec;
/// `snd!`.
pub const SOUND: u32 = 0x736e_6421;

/// The tag iterator `0x122c70`'s state on the guest's frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TagIter {
    /// `+8`: the last tag found.
    pub found: u32,
    /// `+0xc`: the next entry.
    pub next: u32,
    /// `+0x10`: the group, or -1 for every tag.
    pub group: u32,
}

/// `0x122c70`: the next tag of `it.group` (its own group or a parent's or
/// grandparent's), or -1.
pub fn tag_next(m: &dyn GuestMemory, it: &mut TagIter) -> Result<u32, MemFault> {
    let index = m.u32(INDEX)?;
    if it.next as i32 >= m.i32(index.wrapping_add(0x18))? {
        return Ok(u32::MAX);
    }
    loop {
        let i = it.next;
        let entry = (i << 4).wrapping_add(m.u32(ENTRIES)?);
        it.next = i.wrapping_add(1);
        if entry != 0 && m.u32(entry)? != u32::MAX && m.u32(entry.wrapping_add(4))? != u32::MAX {
            let mut hit = it.group == u32::MAX;
            if !hit {
                // A group the index lacks is record 0: the guest reads there.
                let record = tags::tag_group_find(m, GroupTag(m.u32(entry)?))?.unwrap_or(0);
                for k in 0..3 {
                    if m.u32(record.wrapping_add(4 * k))? == it.group {
                        hit = true;
                        break;
                    }
                }
            }
            if hit {
                let tag = m.u32(entry.wrapping_add(4))?;
                it.found = tag;
                return Ok(tag);
            }
        }
        let index = m.u32(INDEX)?;
        if it.next as i32 >= m.i32(index.wrapping_add(0x18))? {
            return Ok(u32::MAX);
        }
    }
}

/// The globals tag's class row for a sound's data `d`, as `0x20b660` and
/// `0x219430` both read it: whether its `+0xa` bit 5 is set.
fn class_keeps_history(m: &dyn GuestMemory, entries: u32, d: u32) -> Result<bool, MemFault> {
    let s = m.u32(GLOBALS)?;
    let block = if m.u32(s.wrapping_add(0xc0))? != 0 {
        m.u32(s.wrapping_add(0xc4))?
    } else {
        0
    };
    let tag = m.u32(block.wrapping_add(4))?;
    let g = m.u32(entries.wrapping_add((tag & 0xffff) << 4).wrapping_add(8))?;
    let class = i32::from(m.u8(d.wrapping_add(2))? as i8).wrapping_mul(0x5c) as u32;
    let rows = m.u32(g.wrapping_add(4))?;
    Ok((m.u8(rows.wrapping_add(class).wrapping_add(0xa))? >> 5) & 1 != 0)
}

/// `0x219430(range, d)`: the range's last history entry, or -1.
pub fn history_last(m: &dyn GuestMemory, range: u32, d: u32) -> Result<u32, MemFault> {
    let entries = m.u32(ENTRIES)?;
    if !class_keeps_history(m, entries, d)? {
        return Ok(u32::MAX);
    }
    let last = m.u16(range.wrapping_add(6))?;
    Ok(if last == 0xffff {
        u32::MAX
    } else {
        u32::from(last)
    })
}

fn bit(m: &dyn GuestMemory, base: u32, b: i32) -> Result<bool, MemFault> {
    let word = base.wrapping_add(((b >> 5) as u32).wrapping_mul(4));
    Ok(m.u32(word)? & (1u32 << (b & 31)) != 0)
}

fn set_bit(m: &mut dyn GuestMemory, base: u32, b: i32, on: bool) -> Result<(), MemFault> {
    let word = base.wrapping_add(((b >> 5) as u32).wrapping_mul(4));
    let w = m.u32(word)?;
    let mask = 1u32 << (b & 31);
    m.set_u32(word, if on { w | mask } else { w & !mask })
}

/// Steps 1 and 2's inputs.
pub fn read_gate(m: &dyn GuestMemory) -> Result<Gate, MemFault> {
    let t = m.u32(TIME)?;
    let rate = m.u16(t.wrapping_add(2))? as i16;
    let scale = m.f32(PERIOD)?;
    let e = m.u32(ENGINE)?;
    let local = m.u32(e.wrapping_add(8))? == 1;
    let tick = m.i32(t.wrapping_add(8))?;
    Ok(Gate {
        rate,
        scale,
        tick,
        local,
    })
}

/// Steps 3 to 6 for one sound tag: its counter's bit position, or `None`
/// when its class keeps no history, `d[0xa]` is not 1, or it has no last
/// entry.
fn target(m: &dyn GuestMemory, tag: u32) -> Result<Option<i32>, MemFault> {
    let entries = m.u32(ENTRIES)?;
    let d = m.u32(entries.wrapping_add((tag & 0xffff) << 4).wrapping_add(8))?;
    if !class_keeps_history(m, entries, d)? || m.u8(d.wrapping_add(0xa))? != 1 {
        return Ok(None);
    }
    let row = i32::from(m.u16(d.wrapping_add(8))? as i16).wrapping_mul(3);
    let range = m
        .u32(m.u32(RANGES)?.wrapping_add(0x24))?
        .wrapping_add((row as u32).wrapping_mul(4));
    let r = history_last(m, range, d)?;
    if r == u32::MAX {
        return Ok(None);
    }
    let n = m.u16(range.wrapping_add(0xa))? as i16;
    Ok(Some(history::position(n, r)))
}

/// The import: the counters' positions, in the tags' order.
pub fn targets(m: &dyn GuestMemory) -> Result<Vec<i32>, MemFault> {
    let mut it = TagIter {
        found: 0,
        next: 0,
        group: SOUND,
    };
    let mut out = Vec::new();
    let mut tag = tag_next(m, &mut it)?;
    while tag != u32::MAX {
        out.extend(target(m, tag)?);
        tag = tag_next(m, &mut it)?;
    }
    Ok(out)
}

/// The phase on `m` and the store `history`. A fault is the guest's own.
pub fn step(m: &mut dyn GuestMemory, h: &mut History) -> Result<(), MemFault> {
    if !history::due(&read_gate(m)?) {
        return Ok(());
    }
    let targets = targets(m)?;
    let base = m.u32(BITS)?;
    h.cells.clear();
    for &pos in &targets {
        for k in 0..history::COUNTER_BITS {
            let b = pos.wrapping_add(k);
            h.set(b, bit(m, base, b)?);
        }
    }
    h.decay(&targets);
    for (&b, &on) in &h.cells {
        set_bit(m, base, b, on)?;
    }
    Ok(())
}

/// The phase in the driver.
pub async fn run(cx: &Cx, _reserve: u32, _record: u32) -> Result<(), EntryError> {
    let mut h = std::mem::take(&mut *history::lock(&HISTORY));
    let r = cx.write(|m| step(m, &mut h));
    *history::lock(&HISTORY) = h;
    r?;
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const T: u32 = 0x0064_0000;
    const E: u32 = 0x0064_1000;
    const IDX: u32 = 0x0064_2000;
    const ENT: u32 = 0x0064_3000;
    const GROUPS: u32 = 0x0064_4000;
    const S: u32 = 0x0064_5000;
    const GLOB: u32 = 0x0064_6000;
    const ROWS: u32 = 0x0064_7000;
    const SND: u32 = 0x0064_8000;
    const OWNER: u32 = 0x0064_9000;
    const RANGE: u32 = 0x0064_a000;
    const HIST: u32 = 0x0064_b000;

    /// A game not local: the phase reads the clock and its kind only.
    /// The clock and engine pointers another phase's layout already set
    /// are kept (their kind word is 0).
    pub(crate) fn idle(g: &mut FakeGuest) {
        g.put_f32(PERIOD, 1.0);
        if g.u32(TIME).unwrap_or(0) == 0 {
            g.put_u32(TIME, T).put_u16(T + 2, 30);
        }
        if g.u32(ENGINE).unwrap_or(0) == 0 {
            g.put_u32(ENGINE, E).put_u32(E + 8, 0);
        }
    }

    /// A local game at tick `tick`, every 30 ticks; one `snd!` tag (entry
    /// 1) with `n` permutations, last entry `last`, its counter at bit
    /// `bits_for(n) + n + last` holding `counter`; entry 0 is the globals.
    fn guest(tick: u32, n: i16, last: u16, counter: u32) -> (FakeGuest, i32) {
        let mut g = FakeGuest::new();
        idle(&mut g);
        g.put_u16(T + 2, 30).put_u32(E + 8, 1).put_u32(T + 8, tick);
        // A group the index lacks is record 0, which the iterator reads.
        g.map(0, 0x10);
        g.put_u32(INDEX, IDX)
            .put_u32(ENTRIES, ENT)
            .put_u32(IDX + 0x18, 2);
        g.put_u32(IDX, GROUPS).put_u32(IDX + 4, 1);
        g.put_u32(GROUPS, SOUND)
            .put_u32(GROUPS + 4, u32::MAX)
            .put_u32(GROUPS + 8, u32::MAX);
        // Entry 0: the globals tag (group `matg`), entry 1: the sound.
        g.put_u32(ENT, 0x6d61_7467)
            .put_u32(ENT + 4, 0xe000_0000)
            .put_u32(ENT + 8, GLOB);
        g.put_u32(ENT + 0x10, SOUND)
            .put_u32(ENT + 0x14, 0xe001_0001)
            .put_u32(ENT + 0x18, SND);
        g.put_u32(GLOBALS, S)
            .put_u32(S + 0xc0, 1)
            .put_u32(S + 0xc4, S + 0x100)
            .put_u32(S + 0x104, 0xe000_0000);
        g.put_u32(GLOB + 4, ROWS)
            .put_u8(ROWS + 0x5c * 2 + 0xa, 0x20);
        g.put_u8(SND + 2, 2)
            .put_u8(SND + 0xa, 1)
            .put_u16(SND + 8, 1);
        g.put_u32(RANGES, OWNER).put_u32(OWNER + 0x24, RANGE);
        g.put_u16(RANGE + 12 + 6, last)
            .put_u16(RANGE + 12 + 0xa, n as u16);
        // The history bits are read before any is set: map their page.
        // Up to bit 0xffff + n + its width: three pages.
        g.map(HIST, 0x3000);
        g.put_u32(BITS, HIST);
        let b = bits_for(i32::from(n)) + i32::from(n) + i32::from(last);
        for k in 0..5 {
            if counter & (1 << k) != 0 {
                set_bit(&mut g, HIST, b + k, true).unwrap();
            }
        }
        (g, b)
    }

    fn counter(g: &FakeGuest, b: i32) -> u32 {
        (0..5)
            .map(|k| u32::from(bit(g, HIST, b + k).unwrap()) << k)
            .sum()
    }

    fn run_step(g: &mut FakeGuest) -> History {
        let mut h = History::default();
        step(g, &mut h).unwrap();
        h
    }

    #[test]
    fn the_counter_is_imported_decayed_and_scattered() {
        let (mut g, b) = guest(60, 3, 2, 0b10110);
        let h = run_step(&mut g);
        assert_eq!(counter(&g, b), 0b10101);
        assert_eq!(h.counter(b), 0b10101, "the store holds what the walk left");
        assert_eq!(
            bit(&g, HIST, b - 1).unwrap(),
            false,
            "the bits around are untouched"
        );
    }

    #[test]
    fn zero_stays_and_off_period_waits() {
        let (mut g, b) = guest(60, 9, 0, 0);
        run_step(&mut g);
        assert_eq!(counter(&g, b), 0);
        let (mut g, b) = guest(61, 3, 2, 7);
        let h = run_step(&mut g);
        assert_eq!(counter(&g, b), 7);
        assert!(h.cells.is_empty(), "an off-period tick imports nothing");
    }

    #[test]
    fn a_class_without_history_or_no_last_entry_is_skipped() {
        let (mut g, b) = guest(30, 3, 2, 7);
        g.put_u8(ROWS + 0x5c * 2 + 0xa, 0);
        run_step(&mut g);
        assert_eq!(counter(&g, b), 7);
        let (mut g, b) = guest(30, 3, 0xffff, 7);
        run_step(&mut g);
        assert_eq!(counter(&g, b), 7);
    }

    #[test]
    fn not_local_does_nothing() {
        let (mut g, b) = guest(30, 3, 2, 7);
        g.put_u32(E + 8, 2);
        run_step(&mut g);
        assert_eq!(counter(&g, b), 7);
    }

    #[test]
    #[should_panic(expected = "0x20b660")]
    fn a_zero_period_is_the_divide_fault() {
        let (mut g, _) = guest(30, 3, 2, 7);
        g.put_f32(PERIOD, 0.0);
        run_step(&mut g);
    }

    #[test]
    fn the_iterator_matches_a_parent_group() {
        let (mut g, _) = guest(0, 3, 2, 0);
        // The sound's group record names `snd!` as a parent of `xxxx`.
        g.put_u32(ENT + 0x10, 0x7878_7878)
            .put_u32(GROUPS, 0x7878_7878)
            .put_u32(GROUPS + 4, SOUND);
        let mut it = TagIter {
            found: 0,
            next: 0,
            group: SOUND,
        };
        assert_eq!(tag_next(&g, &mut it).unwrap(), 0xe001_0001);
        assert_eq!((it.found, it.next), (0xe001_0001, 2));
        assert_eq!(tag_next(&g, &mut it).unwrap(), u32::MAX);
    }
}
