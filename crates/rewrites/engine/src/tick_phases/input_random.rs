//! Tick phase 2, `0x138db0` (`input_random`), in Rust: on a machine in
//! mode 1 with the game running, each of the update record's 16 action
//! slots whose bit is set steps the shared seed once per its stick code.
//!
//! The guest body, whole (`0x138db0..0x138e3d`, no calls). `E` is
//! `[0x4e6948]`, `R` the update record (`EBX`):
//!
//! | Step | Guest |
//! |---|---|
//! | 1 | `E` 0, `E+0x1120` clear, or `E+8` not 1: return |
//! | 2 | the seed word's place `[0x4e7408]`, read once |
//! | 3 | for slot `i` in `0..16` with bit `i` of `R+8` (read each slot) set: `y = R+0x14+0x5c*i`, `x = y-4` |
//! | 4 | the code: 1 when `y > 0`, else 2 when `0 > y`, else 0; then `\| 4` when `x > 0`, else `\| 8` (a NaN is neither) |
//! | 5 | the seed steps `x * 0x19660d + 0x3c6ef35f` that many times (always 4 to 10) and is stored |

use guest_layout::entry::{Cx, EntryError};
use guest_layout::memory::{GuestMemory, MemFault};

/// The phase's guest entry.
pub const ENTRY: u32 = 0x0013_8db0;
/// Nothing: the phase calls no function.
pub const GUEST_CALLS: &[u32] = &[];
/// The game engine globals pointer.
pub const ENGINE: u32 = crate::post_game::ENGINE;
/// `E+0x1120`: the game is running.
const RUNNING: u32 = 0x1120;
/// `E+8`: the machine's mode; 1 steps the seed.
const MODE: u32 = 8;
/// The shared seeds' pointer.
pub const SEEDS: u32 = guest_layout::points::RANDOM_SEEDS.base;
/// `R+8`: the record's slot mask.
const MASK: u32 = 8;
/// `R+0x14`: slot 0's `y`; `x` is the word before it.
const FIRST: u32 = 0x14;
/// A slot's stride in the record.
const SLOT: u32 = 0x5c;
const SLOTS: u32 = 16;

/// One step of the shared seed.
pub fn next(seed: u32) -> u32 {
    seed.wrapping_mul(0x0019_660d).wrapping_add(0x3c6e_f35f)
}

/// The draws a slot makes for its `y` and `x`.
pub fn draws(y: f32, x: f32) -> u32 {
    let code = if y > 0.0 {
        1
    } else if 0.0 > y {
        2
    } else {
        0
    };
    code | if x > 0.0 { 4 } else { 8 }
}

/// The phase on `m`, `record` the update record. A fault is the guest's own.
pub fn step(m: &mut dyn GuestMemory, record: u32) -> Result<(), MemFault> {
    let e = m.u32(ENGINE)?;
    if e == 0 || m.u8(e.wrapping_add(RUNNING))? == 0 || m.u32(e.wrapping_add(MODE))? != 1 {
        return Ok(());
    }
    let seeds = m.u32(SEEDS)?;
    for i in 0..SLOTS {
        if m.u32(record.wrapping_add(MASK))? & (1 << i) == 0 {
            continue;
        }
        let at = record.wrapping_add(FIRST + SLOT * i);
        let y = m.f32(at)?;
        let x = m.f32(at.wrapping_sub(4))?;
        let mut seed = m.u32(seeds)?;
        for _ in 0..draws(y, x) {
            seed = next(seed);
        }
        m.set_u32(seeds, seed)?;
    }
    Ok(())
}

/// The phase in the driver.
pub async fn run(cx: &Cx, _reserve: u32, record: u32) -> Result<(), EntryError> {
    cx.write(|m| step(m, record))?;
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const E: u32 = 0x0064_0000;
    const SEED: u32 = 0x0064_2000;
    const R: u32 = 0x0064_4000;

    /// No engine globals, or (another phase's idle) globals with the game
    /// not running: the pointer is left as it is.
    pub(crate) fn idle(g: &mut FakeGuest) {
        g.map(ENGINE & !0xfff, 0x1000);
    }

    fn guest(mode: u32, mask: u32) -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(R, 0x1000);
        g.put_u32(ENGINE, E)
            .put_u8(E + RUNNING, 1)
            .put_u32(E + MODE, mode);
        g.put_u32(SEEDS, SEED).put_u32(SEED, 7);
        g.put_u32(R + MASK, mask);
        g
    }

    fn slot(g: &mut FakeGuest, i: u32, x: f32, y: f32) {
        g.put_f32(R + FIRST + SLOT * i - 4, x)
            .put_f32(R + FIRST + SLOT * i, y);
    }

    fn stepped(n: u32) -> u32 {
        (0..n).fold(7, |s, _| next(s))
    }

    #[test]
    fn the_codes() {
        assert_eq!(draws(1.0, 1.0), 5);
        assert_eq!(draws(-1.0, 1.0), 6);
        assert_eq!(draws(0.0, 1.0), 4);
        assert_eq!(draws(1.0, 0.0), 9);
        assert_eq!(draws(-1.0, -1.0), 10);
        assert_eq!(draws(f32::NAN, f32::NAN), 8);
    }

    #[test]
    fn idle_does_nothing() {
        let mut g = FakeGuest::new();
        idle(&mut g);
        step(&mut g, R).unwrap();
    }

    #[test]
    fn only_mode_one_with_the_game_running_draws() {
        let mut g = guest(2, 1);
        step(&mut g, R).unwrap();
        assert_eq!(g.u32(SEED).unwrap(), 7);
        let mut g = guest(1, 1);
        g.put_u8(E + RUNNING, 0);
        step(&mut g, R).unwrap();
        assert_eq!(g.u32(SEED).unwrap(), 7);
    }

    #[test]
    fn each_set_slot_draws_its_code() {
        let mut g = guest(1, 1 << 0 | 1 << 3 | 1 << 15);
        slot(&mut g, 0, 1.0, 1.0);
        slot(&mut g, 1, 1.0, 1.0);
        slot(&mut g, 3, -1.0, -1.0);
        slot(&mut g, 15, 0.0, 0.0);
        step(&mut g, R).unwrap();
        assert_eq!(g.u32(SEED).unwrap(), stepped(5 + 10 + 8));
    }
}
