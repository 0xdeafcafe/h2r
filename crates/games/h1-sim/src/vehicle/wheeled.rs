//! Type 1, the wheeled control (the jeep: the warthog): `0x391c0` (**E**),
//! the case `0x399c5` of the jump table at `0x39cf8`. Called with the
//! handle and the mass point records on the stack and the powered inputs
//! in `edi`; `ret 8`.
//!
//! | Halo 1 | What |
//! |---|---|
//! | `0x391e1..0x39252` | the wheels' travel `+0x438`: the speed added, kept within the wheel circumference (`vehi +0x310`) by `fmod` (`0x180ada`), raised by one circumference when negative |
//! | `0x39256` | a `phys` with two powered mass points (`phys +0x68`) gets powered inputs; any other count calls the physics entry with none (`0x392c1`) |
//! | `0x3925c..0x392b5` | both inputs: the ground friction scale (`+0x00`, `+0x60`) is the speed; the orientation (`+0x1c..+0x28`, `+0x7c..+0x88`) is the turn about up, the second the other way (`0, 0, ±sin(turn / 2), cos(turn / 2)`) |
//! | `0x392b5` | the physics entry `0x84d40` (handle, inputs, records, no force, no torque) |
//!
//! The speed and turn are the ones the head (`0x394be..0x39976`) left this
//! tick ([`super::head`]): the throttle ramps the speed toward the
//! definition's top speed by its acceleration, the brake (jump, or the
//! throttle against the speed) ramps it to 0 by the deceleration, and the
//! facing ramps the turn within the turn limits at the turn rate. Top
//! speed, acceleration, braking and the turning circle are those words
//! through the ground friction of the two powered points; slope, flip and
//! land are the physics entry's and the head's righting.
//!
//! The routine writes only the ground friction scale of each input; the
//! other six scales (`+0x04..+0x18`) are the caller's stack, unset. The
//! physics reads a scale only when its powered point's flag bit is set,
//! and every disc wheeled `phys` (the warthog's) has the flags `0x1`, the
//! ground friction alone (census note), so the port sets the others to 0.

use sim_core::det::X87;

use super::{CONTROL, Pieces};
use crate::physics::entry::{self, Inputs};
use crate::physics::{Powered, cmp, ld, st};

/// `0x1f0aa0`: a half, the turn to the quaternion's half angle.
const HALF: f32 = 0.5;
/// The powered mass point count the routine gives inputs to (`0x39256`).
const POWERED: usize = 2;

/// `0x391e1..0x39252` (**E**): `travel` moved on by `speed`, kept within
/// `circumference`. The sum is stored, then `fmod` of the stored sum by the
/// circumference (`fprem`, exact) is stored, and when it is below 0
/// (`fcom` against `0x1f0a68`, 0.0; `test ah,5; jp`) one circumference is
/// added and stored.
pub fn travel(travel: &mut f32, speed: f32, circumference: f32) {
    let sum = st(ld(speed) + ld(*travel));
    let r = ld(sum) % ld(circumference);
    *travel = st(r);
    if cmp::lt(r, 0.0) {
        *travel = st(r + ld(circumference));
    }
}

/// `0x3925c..0x392b3` (**E**): the two powered inputs for `speed` and
/// `turn`. The half turn is stored to the stack; `fcos` runs on the
/// register, `fsin` on the stored dword, each rounded from 64 bits
/// ([`X87`]).
pub fn inputs(speed: f32, turn: f32) -> [Powered; POWERED] {
    let x = X87::new(CONTROL);
    let half = x.mul(x.load32(turn.to_bits()), x.load32(HALF.to_bits()));
    let stored = x.store32(half);
    let cos = x.cos(half);
    let sin = x.sin(x.load32(stored));
    let (s, c) = (f32::from_bits(x.store32(sin)), f32::from_bits(x.store32(cos)));
    let less = f32::from_bits(x.store32(x.neg(sin)));
    let input = |z: f32| {
        let mut p = Powered::NONE;
        p.scales[0] = speed;
        p.orientation = [0.0, 0.0, z, c];
        p
    };
    [input(s), input(less)]
}

/// `0x391c0` (**E**): the wheels' travel, then the physics entry with the
/// two powered inputs, or with none for a `phys` with another powered
/// point count.
pub fn wheeled(p: &mut Pieces<'_>) -> Result<u32, entry::Error> {
    travel(&mut p.state.travel[0], p.state.speed, p.words.wheel_circumference);
    let mut powered;
    let args = if p.phys.powered.len() == POWERED {
        powered = inputs(p.state.speed, p.state.turn);
        Inputs { powered: Some(&mut powered[..]), ..Inputs::default() }
    } else {
        Inputs::default()
    };
    let motion = entry::entry(
        p.handle,
        &mut *p.pose,
        &mut *p.queued,
        p.phys,
        p.materials,
        args,
        &mut *p.records,
        &mut *p.world,
    )?;
    Ok(motion.flags)
}
