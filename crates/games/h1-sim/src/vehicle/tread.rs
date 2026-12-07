//! Type 0, the tread control (the tank: the scorpion): `0x392e0` (**E**),
//! the case `0x399aa` of the jump table at `0x39cf8`. Called as the
//! wheeled control is: the handle and the mass point records on the
//! stack, the powered inputs in `edi`; `ret 8`.
//!
//! | Halo 1 | What |
//! |---|---|
//! | `0x39301..0x39344` | the two treads' speeds: the left the speed less the turn (`+0x42c - +0x434`), the right the turn plus the speed, each stored |
//! | `0x3934c..0x39390` | the left tread's travel `+0x43c`: its speed added, kept within the wheel circumference (`vehi +0x310`) by `fmod` (`0x180ada`), raised by one circumference when negative |
//! | `0x39392..0x393d6` | the right tread's travel `+0x440`, the same way |
//! | `0x393dc` | a `phys` with two powered mass points (`phys +0x68`) gets powered inputs; any other count calls the physics entry with none (`0x3942e`) |
//! | `0x393e2..0x3941a` | both inputs: the ground friction scale (`+0x00`, `+0x60`) is the left and the right tread's speed; the orientation (`+0x1c..+0x28`, `+0x7c..+0x88`) is the identity (`0, 0, 0, 1`) |
//! | `0x39420` | the physics entry `0x84d40` (handle, inputs, records, no force, no torque) |
//!
//! The speed and turn are the ones the head (`0x394be..0x39976`) left this
//! tick ([`super::head`]): the throttle ramps the speed toward the
//! definition's top speed by its acceleration, the brake (jump, or the
//! throttle against the speed) ramps it to 0 by the deceleration, and for
//! a tank the turn ramps by the same speed words, at twice the rate,
//! toward the facing angle's share of a right angle (at most 1) times the
//! top forward speed, or toward 0 while the speed is exactly 0
//! (`0x3987d..0x398d6`). Turning in place is a small speed under a large
//! turn: the treads run opposite ways. Top speed, braking and the turn are
//! those words through the ground friction of the two powered points;
//! slope is the physics entry's.
//!
//! The routine writes only the ground friction scale and the orientation
//! of each input; the other six scales (`+0x04..+0x18`) are the caller's
//! stack, unset. Every disc tread `phys` (the scorpion's three) has two
//! powered points with the flags `0x1`, the ground friction alone (census
//! note), so the port sets the others to 0, as the wheeled control does.

use super::{Pieces, wheeled};
use crate::physics::entry::{self, Inputs};
use crate::physics::{Powered, ld, st};

/// The powered mass point count the routine gives inputs to (`0x393dc`).
const POWERED: usize = 2;
/// `0x393f8`: the inputs' orientation, the identity quaternion.
const IDENTITY: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

/// `0x39301..0x39344` (**E**): the left and the right tread's speeds,
/// `speed - turn` and `turn + speed`, each one chain stored to a dword.
pub fn treads(speed: f32, turn: f32) -> [f32; 2] {
    [st(ld(speed) - ld(turn)), st(ld(turn) + ld(speed))]
}

/// `0x393e2..0x3941a` (**E**): the two powered inputs, the left tread's
/// speed first.
pub fn inputs(treads: [f32; 2]) -> [Powered; POWERED] {
    treads.map(|speed| {
        let mut p = Powered::NONE;
        p.scales[0] = speed;
        p.orientation = IDENTITY;
        p
    })
}

/// `0x392e0` (**E**): each tread's travel, then the physics entry with the
/// two powered inputs, or with none for a `phys` with another powered
/// point count.
pub fn tread(p: &mut Pieces<'_>) -> Result<u32, entry::Error> {
    let speeds = treads(p.state.speed, p.state.turn);
    let circumference = p.words.wheel_circumference;
    wheeled::travel(&mut p.state.travel[1], speeds[0], circumference);
    wheeled::travel(&mut p.state.travel[2], speeds[1], circumference);
    let mut powered;
    let args = if p.phys.powered.len() == POWERED {
        powered = inputs(speeds);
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

#[cfg(test)]
mod tests;
