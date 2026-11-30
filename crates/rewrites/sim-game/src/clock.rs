//! The timed block (tick phase 23, `0x13c680`; docs/rewrites/sim-world/sim-world.md,
//! "The phase stores"): its countdown runs out to zero, its level ramps up
//! to 1 while it is rising and down to 0 otherwise, and each of its four
//! timed slots expires (back to -1) once its ticks reach the length its
//! table row names.
//!
//! The arithmetic is SSE single precision, so floats are held as bits and
//! go through `simd` under a masked MXCSR: a NaN comes out as the guest's.

use sim_world::{Reader, Record, RestoreError, Writer};

/// Timed slots in the block.
pub const SLOTS: usize = 4;

/// One timed slot: `slot` is a row of the table, -1 (`0xffff`) when free.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    /// The table row (`i16`).
    pub row: u16,
    /// Ticks since it started.
    pub ticks: u16,
}

impl Default for Slot {
    /// A free slot.
    fn default() -> Self {
        Self {
            row: 0xffff,
            ticks: 0xffff,
        }
    }
}

/// The timed block's state. Floats are bits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    /// The level (`+0`).
    pub level: u32,
    /// The level is rising (`+4`).
    pub rising: u8,
    pub slots: [Slot; SLOTS],
    /// The countdown is running (`+0x18`).
    pub counting: u32,
    /// The countdown's seconds (`+0x1c`).
    pub countdown: u32,
}

impl Default for State {
    fn default() -> Self {
        Self {
            level: 0,
            rising: 0,
            slots: [Slot::default(); SLOTS],
            counting: 0,
            countdown: 0,
        }
    }
}

/// What the phase reads from other subsystems' memory.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Inputs {
    /// The tick length (`[T+4]`), as bits.
    pub tick_length: u32,
    /// The level's top (`[0x45dbc0]`), as bits.
    pub one: u32,
    /// The table's row count (`[0x4e0350] + 0x1f0`).
    pub row_count: i32,
    /// For each slot in range of the rows (`0 <= row < row_count`), its
    /// row's `+0x1c` and `+0x20` words as bits; other slots' are unused.
    pub rows: [(u32, u32); SLOTS],
}

const MXCSR: u32 = 0x1f80;

fn sse(op: fn(&mut u32, u128, u32) -> Result<u128, simd::Xm>, a: u32, b: u32) -> u32 {
    let mut m = MXCSR;
    op(&mut m, u128::from(a), b).expect("clock: masked SSE") as u32
}

fn f(bits: u32) -> f32 {
    f32::from_bits(bits)
}

impl State {
    /// The phase.
    pub fn step(&mut self, i: &Inputs) {
        if self.counting != 0 {
            let left = sse(simd::subss, self.countdown, i.tick_length);
            self.countdown = left;
            // `comiss 0, left; jb`: kept while `0 < left` or unordered.
            if 0.0 >= f(left) {
                self.counting = 0;
                self.countdown = 0;
            }
        }
        if self.rising != 0 {
            let level = sse(simd::addss, i.tick_length, self.level);
            self.level = if f(level) > f(i.one) { i.one } else { level };
        } else if f(self.level) > 0.0 {
            let level = sse(simd::subss, self.level, i.tick_length);
            self.level = if f(level) > 0.0 { level } else { 0 };
        }
        for (k, slot) in self.slots.iter_mut().enumerate() {
            let row = slot.row as i16;
            if row < 0 || i32::from(row) > i.row_count.wrapping_sub(1) {
                continue;
            }
            slot.ticks = slot.ticks.wrapping_add(1);
            let (a, b) = i.rows[k];
            let length = sse(simd::addss, b, a);
            let mut mx = MXCSR;
            let ticks = simd::cvtsi2ss(&mut mx, 0, slot.ticks as i16 as i32 as u32)
                .expect("clock: masked SSE") as u32;
            let spent = sse(simd::mulss, ticks, i.tick_length);
            // `comiss spent, length; jb`: kept while under it or unordered.
            if f(spent) >= f(length) {
                *slot = Slot {
                    row: 0xffff,
                    ticks: 0xffff,
                };
            }
        }
    }
}

impl Record for State {
    fn write(&self, w: &mut Writer) {
        w.u32(self.level);
        w.u8(self.rising);
        for s in &self.slots {
            w.u16(s.row);
            w.u16(s.ticks);
        }
        w.u32(self.counting);
        w.u32(self.countdown);
    }
    fn read(r: &mut Reader<'_>) -> Result<Self, RestoreError> {
        let level = r.u32()?;
        let rising = r.u8()?;
        let mut slots = [Slot::default(); SLOTS];
        for s in &mut slots {
            *s = Slot {
                row: r.u16()?,
                ticks: r.u16()?,
            };
        }
        Ok(Self {
            level,
            rising,
            slots,
            counting: r.u32()?,
            countdown: r.u32()?,
        })
    }
}

#[cfg(test)]
mod tests;
