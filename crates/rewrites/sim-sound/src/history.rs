//! The sound history counters (tick phase 5, `0x20b660`;
//! docs/rewrites/sim-world/sim-world.md, "The phase stores"): a sound class
//! that keeps a history remembers which permutation a sound played last,
//! and a 5-bit counter per remembered permutation falls by one every
//! `round(rate * [0x45e028])` ticks on a local game, down to zero.
//!
//! The counters sit in a bit array (`[0x51e9ec]`) at positions the sound
//! tags name ([`position`]): a sound's permutation count `n` and its last
//! entry `r` give `bits(n) + n + r`. Windows of different sounds may share
//! bits, so the state is the bit cells the walk reads, keyed by position,
//! and the decay is exact on them in the guest's order. The engine's
//! `tick_phases::sound_history` walks the tags for the positions
//! ([`History::decay`]'s `targets`), imports their cells and scatters them
//! back.

use std::any::Any;
use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

use sim_core::fpu::fistp_f32;
use sim_world::{Reader, RestoreError, Store, Writer, kind};

/// The section's layout version.
pub const VERSION: u16 = 1;
/// Bits in one counter.
pub const COUNTER_BITS: i32 = 5;

/// What gates the walk: the clock and the kind of game.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gate {
    /// Ticks a second (`i16`, game time `+2`).
    pub rate: i16,
    /// Seconds between the walks (`[0x45e028]`).
    pub scale: f32,
    /// The tick count (game time `+8`).
    pub tick: i32,
    /// The game's kind is 1, a local game (engine `+8`).
    pub local: bool,
}

/// The walk's period in ticks: the low 16 bits of `fistp(rate * scale)`.
pub fn period(rate: i16, scale: f32) -> i16 {
    fistp_f32(f32::from(rate) * scale) as i16
}

/// Step 2: whether this tick walks. A period of 0 on a local game is the
/// guest's divide fault, a named panic.
pub fn due(g: &Gate) -> bool {
    let p = period(g.rate, g.scale);
    if !g.local {
        return false;
    }
    let Some(left) = g.tick.checked_rem(i32::from(p)) else {
        panic!(
            "periodic_sound_walk 0x20b660: idiv of tick {} by period {p} faults",
            g.tick
        );
    };
    left == 0
}

/// Step 6's bit count for `n` permutations.
pub fn bits_for(n: i32) -> i32 {
    if n as u32 <= 1 {
        return 1;
    }
    let mut d = (n as u32).wrapping_sub(1);
    let mut c = 0;
    while d != 1 {
        d >>= 1;
        c += 1;
    }
    c + 1
}

/// Step 6: the bit position of the counter for a sound with `n`
/// permutations whose last history entry is `last`.
pub fn position(n: i16, last: u32) -> i32 {
    i32::from(bits_for(i32::from(n)) as i16)
        .wrapping_add(i32::from(n))
        .wrapping_add(last as i32)
}

/// The history bit cells the last walk read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct History {
    /// Bit position to its value.
    pub cells: BTreeMap<i32, bool>,
}

impl History {
    pub const VERSION: u16 = VERSION;

    /// Puts the cell at `pos`.
    pub fn set(&mut self, pos: i32, on: bool) {
        self.cells.insert(pos, on);
    }

    /// The 5-bit counter at `pos`.
    pub fn counter(&self, pos: i32) -> u32 {
        (0..COUNTER_BITS)
            .map(|k| {
                u32::from(
                    self.cells
                        .get(&pos.wrapping_add(k))
                        .copied()
                        .unwrap_or(false),
                ) << k
            })
            .sum()
    }

    /// Writes the counter at `pos`, bit by bit.
    pub fn set_counter(&mut self, pos: i32, v: u32) {
        for k in 0..COUNTER_BITS {
            self.set(pos.wrapping_add(k), v & (1 << k) != 0);
        }
    }

    /// Step 7 for each counter in `targets`, in the guest's order: it falls
    /// by one unless it is 0.
    pub fn decay(&mut self, targets: &[i32]) {
        for &pos in targets {
            let v = self.counter(pos);
            self.set_counter(pos, v.saturating_sub(1));
        }
    }

    /// The section's canonical bytes.
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.u32(self.cells.len() as u32);
        for (pos, on) in &self.cells {
            w.u32(*pos as u32);
            w.u8(u8::from(*on));
        }
        w.finish()
    }

    /// A saved section, checked.
    pub fn decode(version: u16, body: &[u8]) -> Result<Self, RestoreError> {
        let bad = |what| RestoreError::Corrupt {
            kind: kind::SOUND_HISTORY,
            what,
        };
        if version != VERSION {
            return Err(RestoreError::SectionVersion {
                kind: kind::SOUND_HISTORY,
                version,
            });
        }
        let mut r = Reader::new(body);
        let n = r.u32()?;
        let mut cells = BTreeMap::new();
        let mut last = None;
        for _ in 0..n {
            let pos = r.u32()? as i32;
            let on = match r.u8()? {
                0 => false,
                1 => true,
                _ => return Err(bad("a cell is not 0 or 1")),
            };
            if last.is_some_and(|l| l >= pos) {
                return Err(bad("cells are not in ascending order"));
            }
            last = Some(pos);
            cells.insert(pos, on);
        }
        r.end(kind::SOUND_HISTORY)?;
        Ok(Self { cells })
    }
}

/// The history shared between the world (which saves it) and the tick
/// (which steps it).
pub type Shared = Arc<Mutex<History>>;

/// The process's sound history.
pub static HISTORY: LazyLock<Shared> = LazyLock::new(Shared::default);

/// The history, whatever a panicked holder left.
pub fn lock(h: &Mutex<History>) -> MutexGuard<'_, History> {
    h.lock().unwrap_or_else(|e| e.into_inner())
}

/// The world's sound history store (`World::attach`).
pub struct HistoryStore(pub Shared);

impl Store for HistoryStore {
    fn kind(&self) -> u16 {
        kind::SOUND_HISTORY
    }
    fn version(&self) -> u16 {
        VERSION
    }
    fn encode(&self) -> Vec<u8> {
        lock(&self.0).encode()
    }
    fn decode(&self, version: u16, body: &[u8]) -> Result<Box<dyn Any + Send>, RestoreError> {
        Ok(Box::new(History::decode(version, body)?))
    }
    fn install(&mut self, state: Box<dyn Any + Send>) {
        if let Ok(s) = state.downcast::<History>() {
            *lock(&self.0) = *s;
        }
    }
}

#[cfg(test)]
mod tests;
