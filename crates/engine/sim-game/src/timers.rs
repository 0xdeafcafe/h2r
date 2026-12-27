//! The repeating timers (tick phase 19, `0x1df500`;
//! docs/engine/sim-world/sim-world.md, "The phase stores"): each live timer counts
//! down its ticks; at 0 it either restarts from its period or, on its last
//! repeat, fires: the pair's bits in both 16x16 pair tables are set and the
//! AI is told ([`Notice`]).
//!
//! The retail table (`[0x4f55ec]`) holds the timers, then the two pair
//! tables at `+0xa4` and `+0xc4`, so it holds [`MAX_TIMERS`] timers; a
//! table past that is refused at import (`engine::tick_phases`).

use sim_world::{Reader, Record, RestoreError, Writer, kind};

use crate::allegiance_flags::FlagBit;

/// Timers the retail table holds before its pair tables begin.
pub const MAX_TIMERS: usize = 8;
/// 32-bit words in one pair table: 16 x 16 bits.
pub const PAIR_WORDS: usize = 8;

/// One timer. The words the phase only reads (`a`, `b`, `period`) are
/// state too: another subsystem sets them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Timer {
    /// The pair's first side (`+0`), signed.
    pub a: i16,
    /// The pair's second side (`+2`), signed.
    pub b: i16,
    /// The repeat count the pair is raised to (`+4`), signed: none (-1) never raises it
    /// (`0x1df820`).
    pub target: i16,
    /// Ticks per repeat (`+6`).
    pub period: u16,
    /// Set: the pair listed as (`b`, `a`) takes `0x1df820`'s raise (`+8`).
    pub ba: u8,
    /// Set: the pair listed as (`a`, `b`) takes `0x1df820`'s raise (`+9`).
    pub ab: u8,
    /// The pair's value (`+0xa`).
    pub value: u8,
    /// The pair has fired (`+0xb`).
    pub fired: u8,
    /// Repeats left (`+0xc`).
    pub repeats: u16,
    /// Ticks left in this repeat (`+0xe`), signed: at or under 0 it is stopped.
    pub left: u16,
    /// The game tick of the last raise (`+0x10`).
    pub stamp: u32,
}

/// The AI's notice of a fired pair: the pair's raw words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Notice {
    /// The timer's index.
    pub timer: usize,
    pub a: u16,
    pub b: u16,
}

/// The phase's state: the timers in table order and the two pair tables.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub timers: Vec<Timer>,
    pub pairs_a: [u32; PAIR_WORDS],
    pub pairs_b: [u32; PAIR_WORDS],
}

/// `0x1dfaa0`: bit `bit` of `table` set (`on`) or cleared. A pair of two
/// words under 16 can be negative, which retail writes outside the table;
/// that is a named panic here.
fn mark(table: &mut [u32; PAIR_WORDS], bit: i32, on: bool) {
    assert!(
        (0..(PAIR_WORDS as i32 * 32)).contains(&bit),
        "timers: pair bit {bit} lies outside the 16x16 table (retail writes past it)"
    );
    let bit = FlagBit::from_index(bit);
    let word = &mut table[bit.word_index as usize];
    *word = bit.update(*word, on.into());
}

impl State {
    /// `0x1df9c0(timer, value, force)`: unless `force`, a timer already at
    /// `value` does nothing. Otherwise its value is set, its pair marked in
    /// both tables and `fired` set; the AI's notice follows.
    pub fn fire(&mut self, i: usize, value: u8, force: u8) -> Option<Notice> {
        let t = self.timers[i];
        if force == 0 && t.value == value {
            return None;
        }
        self.timers[i].value = value;
        if t.a < 16 && t.b < 16 {
            let (a, b) = (i32::from(t.a), i32::from(t.b));
            mark(&mut self.pairs_a, (a << 4).wrapping_add(b), force == 0);
            mark(&mut self.pairs_a, (b << 4).wrapping_add(a), force == 0);
            mark(&mut self.pairs_b, (a << 4).wrapping_add(b), value == 0);
            mark(&mut self.pairs_b, (b << 4).wrapping_add(a), value == 0);
        }
        self.timers[i].fired = 1;
        Some(Notice {
            timer: i,
            a: t.a as u16,
            b: t.b as u16,
        })
    }

    /// One timer's tick: a stopped timer (`left` at or under 0) does
    /// nothing; otherwise it counts down, and at 0 either repeats or, on
    /// its last repeat, fires with value 0.
    pub fn tick(&mut self, i: usize) -> Option<Notice> {
        let t = &mut self.timers[i];
        if (t.left as i16) <= 0 {
            return None;
        }
        t.left = t.left.wrapping_sub(1);
        if t.left != 0 {
            return None;
        }
        t.repeats = t.repeats.wrapping_sub(1);
        if t.repeats == 0 {
            return self.fire(i, 0, 0);
        }
        t.left = t.period;
        None
    }

    /// Every timer's tick in table order, and the notices in the order the
    /// AI hears them. The driver steps one timer at a time instead, since
    /// the AI's notice runs between timers.
    pub fn step_all(&mut self) -> Vec<Notice> {
        (0..self.timers.len())
            .filter_map(|i| self.tick(i))
            .collect()
    }
}

impl Record for Timer {
    fn write(&self, w: &mut Writer) {
        w.u16(self.a as u16);
        w.u16(self.b as u16);
        w.u16(self.target as u16);
        w.u16(self.period);
        w.u8(self.ba);
        w.u8(self.ab);
        w.u8(self.value);
        w.u8(self.fired);
        w.u16(self.repeats);
        w.u16(self.left);
        w.u32(self.stamp);
    }
    fn read(r: &mut Reader<'_>) -> Result<Self, RestoreError> {
        Ok(Self {
            a: r.u16()? as i16,
            b: r.u16()? as i16,
            target: r.u16()? as i16,
            period: r.u16()?,
            ba: r.u8()?,
            ab: r.u8()?,
            value: r.u8()?,
            fired: r.u8()?,
            repeats: r.u16()?,
            left: r.u16()?,
            stamp: r.u32()?,
        })
    }
}

impl Record for State {
    fn write(&self, w: &mut Writer) {
        w.u8(self.timers.len() as u8);
        for t in &self.timers {
            t.write(w);
        }
        for word in self.pairs_a.iter().chain(&self.pairs_b) {
            w.u32(*word);
        }
    }
    fn read(r: &mut Reader<'_>) -> Result<Self, RestoreError> {
        let n = usize::from(r.u8()?);
        if n > MAX_TIMERS {
            return Err(RestoreError::Corrupt {
                kind: kind::GAME,
                what: "timer count",
            });
        }
        let mut s = State::default();
        for _ in 0..n {
            s.timers.push(Timer::read(r)?);
        }
        for word in s.pairs_a.iter_mut().chain(s.pairs_b.iter_mut()) {
            *word = r.u32()?;
        }
        Ok(s)
    }
}

#[cfg(test)]
mod tests;
