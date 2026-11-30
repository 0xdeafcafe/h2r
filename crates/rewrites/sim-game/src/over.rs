//! The end of the game (tick phases 20 and 21, `0x138e40` and
//! `0x138eb0`; docs/rewrites/sim-world/sim-world.md, "The phase stores"): the game-over
//! flag follows the players' globals, its countdown starts and the save
//! gate steps ([`State::check`]); once the game is over its after-game
//! countdown falls, and when it is first at or under the fade's seconds the
//! sound classes fade for the end ([`State::fade`]).

use sim_core::fpu::fistp_f32;
use sim_world::{Reader, Record, RestoreError, Writer};

/// The phase 20 state and the phase 21 state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    /// Phase 20: the game is over (`E+0x1121`).
    pub over: u8,
    /// Phase 20: ticks left in the after-game countdown (`E+0x1124`).
    pub left: i32,
    /// Phase 20: the byte set when the countdown runs out (`0x547f6f`).
    pub ended: u8,
    /// The save gate (`0x123ed0`): on (`0x4e3b62`) and armed (`0x4e3b63`).
    pub gate_on: u8,
    pub gate_armed: u8,
    /// The gate's slot (`0x4e3b64`), signed.
    pub gate_slot: u16,
    /// The gate's counter (`0x4e607c`).
    pub gate_count: u16,
    /// Phase 21: the game is over (`E+0x1128`).
    pub finished: u8,
    /// Phase 21: the end fade ran (`E+0x1129`).
    pub faded: u8,
    /// Phase 21: ticks left after the game's end (`E+0x112c`).
    pub after: i32,
}

/// What phase 20 reads from other subsystems' memory.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CheckInputs {
    /// The engine's mode (`E+8`): 1 is a host or single machine.
    pub mode: u32,
    /// The engine's kind byte (`E+0xc`): 4 is a client.
    pub kind: u8,
    /// `E+0x134` is set.
    pub late_flag: bool,
    /// `[0x4f55e7]` is set.
    pub held: bool,
    /// `(i16) E+0x132`.
    pub round_state: i16,
    /// The players' globals' bytes `+4` and `+5`.
    pub over_byte: u8,
    pub late_over_byte: u8,
    /// `(i16) [T+2]`, the game time's rate.
    pub rate: i16,
    /// The countdown's length in seconds (`[0x45dbf0]`).
    pub countdown_seconds: f32,
    /// The game time's tick (`[T+8]`).
    pub time_ticks: i32,
    /// The tick length (`[T+4]`).
    pub tick_length: f32,
    /// `fild`'s unsigned correction, `2^32` (`[0x45dbb8]`).
    pub two_32: f32,
    /// The gate's seconds (`[0x45dc18]`).
    pub gate_seconds: f32,
    /// The tick the gate was armed at (`[0x4e6078]`).
    pub gate_since: i32,
}

/// What phase 21 reads from other subsystems' memory.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FadeInputs {
    /// The tick length (`[[0x510c54] + 4]`).
    pub tick_length: f32,
    /// Seconds left at which the end fade runs (`[0x45dc0c]`).
    pub fade_at: f32,
}

impl State {
    /// `0x1388a0` answered 0: the round is held. Only asked on a host.
    fn held(i: &CheckInputs) -> bool {
        i.held || i.round_state == 3
    }

    /// `0x123ed0`: the gate counts ticks while it is on and armed and under
    /// its seconds since it was armed; at 5 it flips its slot and disarms.
    /// The x87 sum and product are at 53 bits, which `f64` is.
    pub fn gate_step(&mut self, i: &CheckInputs) {
        if self.gate_on == 0 || self.gate_armed == 0 {
            self.gate_count = 0;
            return;
        }
        let since = i.time_ticks.wrapping_sub(i.gate_since);
        let mut x = f64::from(since);
        if since < 0 {
            x += f64::from(i.two_32);
        }
        x *= f64::from(i.tick_length);
        // `fld limit; fcomip; jbe`: on only when `limit > x`, ordered.
        #[allow(clippy::neg_cmp_op_on_partial_ord)]
        let off = !(f64::from(i.gate_seconds) > x);
        if off {
            self.gate_count = 0;
            return;
        }
        self.gate_count = self.gate_count.wrapping_add(1);
        if (self.gate_count as i16) < 5 {
            return;
        }
        let slot = (i32::from(self.gate_slot as i16) + 1) % 2;
        self.gate_slot = slot as u16;
        self.gate_on = 1;
        self.gate_armed = 0;
    }

    /// `0x138960(over)`: the flag follows `over`; when it is first set the
    /// countdown starts at `fistp(rate * seconds)` and the gate steps.
    fn set_over(&mut self, over: bool, i: &CheckInputs) {
        if !over {
            self.over = 0;
            return;
        }
        if self.over != 0 {
            return;
        }
        self.over = 1;
        self.left = fistp_f32(f32::from(i.rate) * i.countdown_seconds);
        self.gate_step(i);
    }

    /// Phase 20 (`0x138e40`). A client, or a machine that is not a host or
    /// single machine, does nothing.
    pub fn check(&mut self, i: &CheckInputs) {
        if i.mode != 1 || i.kind == 4 {
            return;
        }
        let late = i.late_flag && Self::held(i);
        self.set_over(if late { i.late_over_byte } else { i.over_byte } != 0, i);
        if self.over == 0 {
            return;
        }
        if self.left > 0 {
            self.left -= 1;
        }
        if self.left == 0 {
            self.ended = 1;
        }
    }

    /// Phase 21 (`0x138eb0`): the after-game countdown falls. `true` when
    /// the end fade is due: the caller runs it (the sound classes' targets
    /// are the sound store's) and then calls [`State::fade_done`].
    pub fn fade(&mut self, i: &FadeInputs) -> bool {
        if self.finished == 0 || self.after <= 0 {
            return false;
        }
        self.after -= 1;
        if self.faded != 0 {
            return false;
        }
        let seconds = self.after as f32 * i.tick_length;
        // `comiss at, seconds; jb`: on unless `at >= seconds`, ordered.
        i.fade_at >= seconds
    }

    /// `0x1389c0`, which the last round's end (`0x15ba00`) reaches on a
    /// machine that is not a client: the game is over, once, and its
    /// after-game countdown is `fistp(rate * scale)` ticks (`cvtsi2ss`,
    /// `mulss`, then the x87 store at its rounding). The end fade has not
    /// run. A game that is already over is left as it is.
    pub fn finish_last(&mut self, rate: i16, scale: f32) {
        if self.finished != 0 {
            return;
        }
        self.finished = 1;
        self.after = fistp_f32(f32::from(rate) * scale);
        self.faded = 0;
    }

    /// The end fade ran.
    pub fn fade_done(&mut self) {
        self.faded = 1;
    }
}

impl Record for State {
    fn write(&self, w: &mut Writer) {
        w.u8(self.over);
        w.u32(self.left as u32);
        w.u8(self.ended);
        w.u8(self.gate_on);
        w.u8(self.gate_armed);
        w.u16(self.gate_slot);
        w.u16(self.gate_count);
        w.u8(self.finished);
        w.u8(self.faded);
        w.u32(self.after as u32);
    }
    fn read(r: &mut Reader<'_>) -> Result<Self, RestoreError> {
        Ok(Self {
            over: r.u8()?,
            left: r.u32()? as i32,
            ended: r.u8()?,
            gate_on: r.u8()?,
            gate_armed: r.u8()?,
            gate_slot: r.u16()?,
            gate_count: r.u16()?,
            finished: r.u8()?,
            faded: r.u8()?,
            after: r.u32()? as i32,
        })
    }
}

#[cfg(test)]
mod tests;
