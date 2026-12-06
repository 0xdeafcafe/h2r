//! The shared engine random stream (`[0x4e7408]`): retail's LCG
//! `seed * 0x19660d + 0x3c6ef35f` mod 2^32, one stream for the whole
//! simulation. Callers draw in slot order, so the stream a tick consumes is
//! the same on every run.

use crate::save::{Reader, RestoreError, Writer};

const MUL: u32 = 0x0019_660d;
const ADD: u32 = 0x3c6e_f35f;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rng(u32);

impl Rng {
    /// Section version of the saved state.
    pub const VERSION: u16 = 1;

    pub fn new(seed: u32) -> Self {
        Self(seed)
    }

    pub fn state(&self) -> u32 {
        self.0
    }

    /// Step the seed and return the new seed, as retail's draw does.
    pub fn next_u32(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(MUL).wrapping_add(ADD);
        self.0
    }

    /// Step the seed `n` times.
    pub fn step(&mut self, n: u32) {
        for _ in 0..n {
            self.next_u32();
        }
    }

    /// Phase 2 (`0x138db0`, `input_random`): each stick `(x, y)` steps the
    /// stream [`stick_draws`] times, in order. The stream is word 0 of the
    /// two seed words `[[0x4e7408]]` points at (retail's shared seed; word 1,
    /// at `+4`, is the sound system's own and this never touches it), so the
    /// glue loads an `Rng` from that word, draws, and stores the state back.
    pub fn draw_sticks(&mut self, sticks: impl IntoIterator<Item = (f32, f32)>) {
        for (x, y) in sticks {
            self.step(stick_draws(y, x));
        }
    }

    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.u32(self.0);
        w.finish()
    }

    pub(crate) fn decode(version: u16, body: &[u8]) -> Result<Self, RestoreError> {
        if version != Self::VERSION {
            return Err(RestoreError::SectionVersion {
                kind: crate::kind::RNG,
                version,
            });
        }
        let mut r = Reader::new(body);
        let seed = r.u32()?;
        r.end(crate::kind::RNG)?;
        Ok(Self(seed))
    }
}

/// The draws one action slot makes for its stick `y` and `x`: 1 when `y`
/// is above 0, else 2 when below, else 0 (a NaN is neither); plus 4 when
/// `x` is above 0, else 8.
pub fn stick_draws(y: f32, x: f32) -> u32 {
    let code = if y > 0.0 {
        1
    } else if 0.0 > y {
        2
    } else {
        0
    };
    code | if x > 0.0 { 4 } else { 8 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_codes() {
        assert_eq!(stick_draws(1.0, 1.0), 5);
        assert_eq!(stick_draws(-1.0, 1.0), 6);
        assert_eq!(stick_draws(0.0, 1.0), 4);
        assert_eq!(stick_draws(1.0, 0.0), 9);
        assert_eq!(stick_draws(-1.0, -1.0), 10);
        assert_eq!(stick_draws(f32::NAN, f32::NAN), 8);
    }

    #[test]
    fn each_stick_steps_the_stream_by_its_code() {
        let mut a = Rng::new(7);
        a.draw_sticks([(1.0, 1.0), (-1.0, -1.0), (0.0, 0.0)]);
        let mut b = Rng::new(7);
        b.step(5 + 10 + 8);
        assert_eq!(a, b);
    }

    #[test]
    fn no_sticks_leave_the_stream() {
        let mut a = Rng::new(7);
        a.draw_sticks([]);
        assert_eq!(a.state(), 7);
    }

    #[test]
    fn step_is_next_u32_repeated() {
        let mut a = Rng::new(7);
        let mut last = 0;
        for _ in 0..4 {
            last = a.next_u32();
        }
        let mut b = Rng::new(7);
        b.step(4);
        assert_eq!(b.state(), last);
    }
}
