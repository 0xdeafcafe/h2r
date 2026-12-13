//! A unit's control, captured tick by tick, encoded as a recorded
//! animation's stream (docs/apps/studio/cinematics.md, "Possess and
//! record"; the stream's layout is [`crate::recording`]'s).
//!
//! The angle events are read from Halo 2's handlers (`default.xbe`):
//!
//! | Piece | Reading | Source |
//! |---|---|---|
//! | Types 7 to 14 (byte deltas), 15 to 22 (short deltas) | `type - 7` (or `- 15`) is a mask: bit 0 facing, bit 1 aiming, bit 2 looking | `0x29edc0`, `0x29ef20`: `and eax,1`, `and eax,2`, `test bl,4` |
//! | The payload | a yaw and a pitch delta, added to the first masked vector's accumulator; a later masked vector copies the earlier one's accumulator and vector | `0x29ed00` (bytes), `0x29ed40` (shorts) |
//! | The accumulators | three `(yaw, pitch)` pairs of `i16` (facing, aiming, looking): the twelve trailer bytes after the initial state, which the init copies as they are | `0x29f080` (`mov [edx],..` of 12 bytes) |
//! | The unit | `π/1000` radians (`[0x45dfa4]` = 0.0031415927) | `fild`, `fmul [0x45dfa4]` at `0x29ee05` |
//! | The vector | `(cos y cos p, sin y cos p, sin p)` | `fcos`, `fsin` at `0x29ee1d..0x29ee37` |
//! | Yaw wrap | past ±1000 the handler adds ∓1000 (π, not 2π) | `0x29ed0c`: `cmp cx,1000`, `add ecx,-1000` |
//!
//! The encoder keeps every yaw within ±1000, so the wrap never runs: a
//! turn across ±π is one delta from one end to the other, which gives the
//! same vector. Pitch is held to ±500 (±π/2).
//!
//! Throttle (type 6, forward and left), the control flags word (type 4)
//! and the two weapon slots (types 5 and 23) are written when they change.
//! The animation state is the initial state's "combat" mode and is not
//! sampled. **S**: the throttle, control flags and weapon slots a capture
//! reads are the unit's own fields (`agent::sim::possess::field`); that a
//! stream of them plays back to the same motion is checked only by playing
//! it in a deterministic run.

use crate::recording::{self, END, Field, Game, initial_fields};

/// One tick of a unit's control (`agent_proto::possess::Sample`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample {
    pub throttle: [f32; 2],
    pub flags: u32,
    pub facing: [f32; 3],
    pub aiming: [f32; 3],
    pub looking: [f32; 3],
    pub weapon: i8,
    pub second_weapon: i8,
}

/// Radians per accumulator unit (`[0x45dfa4]`).
pub const ANGLE_UNIT: f32 = std::f32::consts::PI / 1000.0;
/// The yaw the encoder keeps within (the handler wraps past it).
pub const YAW_MAX: i16 = 1000;
pub const PITCH_MAX: i16 = 500;

/// Event types.
const CONTROL_FLAGS: u8 = 4;
const WEAPON: u8 = 5;
const THROTTLE: u8 = 6;
const BYTE_DELTA: u8 = 7;
const SHORT_DELTA: u8 = 15;
const SECOND_WEAPON: u8 = 23;

/// A direction as the handler's `(yaw, pitch)` accumulator.
pub fn quantize(v: [f32; 3]) -> [i16; 2] {
    let [x, y, z] = v;
    let len = (x * x + y * y + z * z).sqrt();
    if !len.is_finite() || len < 1e-6 {
        return [0, 0];
    }
    let yaw = y.atan2(x) / ANGLE_UNIT;
    let pitch = (z / len).clamp(-1.0, 1.0).asin() / ANGLE_UNIT;
    [
        (yaw.round() as i32).clamp(-i32::from(YAW_MAX), i32::from(YAW_MAX)) as i16,
        (pitch.round() as i32).clamp(-i32::from(PITCH_MAX), i32::from(PITCH_MAX)) as i16,
    ]
}

/// The vector the handler makes from an accumulator.
pub fn direction(q: [i16; 2]) -> [f32; 3] {
    let (y, p) = (f32::from(q[0]) * ANGLE_UNIT, f32::from(q[1]) * ANGLE_UNIT);
    [y.cos() * p.cos(), y.sin() * p.cos(), p.sin()]
}

/// Append one event with `delay` ticks before it: a delay over 65535 goes
/// first as delay-only events.
fn push(out: &mut Vec<u8>, kind: u8, mut delay: u32, payload: &[u8]) {
    while delay > u32::from(u16::MAX) {
        out.extend_from_slice(&[(recording::DELAY << 2) | 3, 0xff, 0xff]);
        delay -= u32::from(u16::MAX);
    }
    match delay {
        0 | 1 => out.push(kind << 2 | delay as u8),
        2..=255 => out.extend_from_slice(&[kind << 2 | 2, delay as u8]),
        _ => {
            out.push(kind << 2 | 3);
            out.extend_from_slice(&(delay as u16).to_le_bytes());
        }
    }
    out.extend_from_slice(payload);
}

fn reals(out: &mut Vec<u8>, v: &[f32]) {
    for f in v {
        out.extend_from_slice(&f.to_le_bytes());
    }
}

/// The initial state and trailer for `first` in control version
/// `control_version`, with the accumulators it starts from.
fn prologue(first: &Sample, control_version: u8, acc: &[[i16; 2]; 3]) -> Vec<u8> {
    let mut out = Vec::new();
    for (field, len) in initial_fields(Game::Halo2, control_version) {
        let at = out.len();
        match field {
            Field::AnimationState => out.extend_from_slice(&map::recording::COMBAT.to_le_bytes()),
            Field::ControlFlags => out.extend_from_slice(&first.flags.to_le_bytes()),
            // None: the unit's own weapon set is not compared (S).
            Field::WeaponSet => out.extend_from_slice(&u16::MAX.to_le_bytes()),
            Field::WeaponIndex => out.push(first.weapon as u8),
            Field::SecondWeaponIndex => out.push(first.second_weapon as u8),
            Field::Throttle => reals(&mut out, &first.throttle),
            Field::Facing => reals(&mut out, &direction(acc[0])),
            Field::Aiming => reals(&mut out, &direction(acc[1])),
            Field::Looking => reals(&mut out, &direction(acc[2])),
            Field::GrenadeIndex => out.extend_from_slice(&(-1i16).to_le_bytes()),
            Field::AimingSpeed | Field::Pad | Field::PrimaryTrigger | Field::ZoomLevel => {
                out.resize(at + len, 0)
            }
        }
        debug_assert_eq!(out.len(), at + len, "{field:?}");
    }
    for q in acc {
        out.extend_from_slice(&q[0].to_le_bytes());
        out.extend_from_slice(&q[1].to_le_bytes());
    }
    debug_assert_eq!(out.len(), recording::prologue_len(Game::Halo2, control_version));
    out
}

/// The delta events that take the accumulators `acc` to `want`, each
/// vector once: a vector whose target is the same as an earlier masked
/// one's rides on that event (the handler copies it).
fn deltas(acc: &mut [[i16; 2]; 3], want: &[[i16; 2]; 3]) -> Vec<(u8, [i16; 2])> {
    let mut out = Vec::new();
    let mut done = [false; 3];
    for i in 0..3 {
        if done[i] || acc[i] == want[i] {
            continue;
        }
        let mut mask = 1u8 << i;
        for (j, d) in done.iter_mut().enumerate().skip(i + 1) {
            if want[j] == want[i] {
                mask |= 1 << j;
                *d = true;
            }
        }
        let d = [want[i][0] - acc[i][0], want[i][1] - acc[i][1]];
        for (j, a) in acc.iter_mut().enumerate() {
            if mask & (1 << j) != 0 {
                *a = want[i];
            }
        }
        out.push((mask, d));
    }
    out
}

/// Halo 2's streams only: the initial state is Halo 2's layout (Halo 1's
/// control flags are two bytes), and [`crate::recording_curves`] refuses
/// another game before it reads or writes one.
///
/// The stream of `samples` (one a tick, from the first), version 4 with
/// unit control version `control_version` (1 to 4), and its length in
/// ticks. Refused without a sample or for a control version the player
/// does not read.
pub fn encode(samples: &[Sample], control_version: u8) -> Result<(Vec<u8>, u32), String> {
    let first = samples.first().ok_or("a take needs at least one tick")?;
    if !(1..=4).contains(&control_version) {
        return Err(format!("unit control version {control_version}: 1 to 4"));
    }
    let target = |s: &Sample| [quantize(s.facing), quantize(s.aiming), quantize(s.looking)];
    let mut acc = target(first);
    let mut out = prologue(first, control_version, &acc);
    let mut last = *first;
    let mut since = 0u32;
    for s in &samples[1..] {
        since += 1;
        let mut wrote = |out: &mut Vec<u8>, kind: u8, payload: &[u8]| {
            push(out, kind, std::mem::take(&mut since), payload);
        };
        if s.throttle != last.throttle {
            let mut p = Vec::with_capacity(8);
            reals(&mut p, &s.throttle);
            wrote(&mut out, THROTTLE, &p);
        }
        if s.flags != last.flags {
            wrote(&mut out, CONTROL_FLAGS, &s.flags.to_le_bytes());
        }
        if s.weapon != last.weapon {
            wrote(&mut out, WEAPON, &i16::from(s.weapon).to_le_bytes());
        }
        if s.second_weapon != last.second_weapon {
            wrote(&mut out, SECOND_WEAPON, &i16::from(s.second_weapon).to_le_bytes());
        }
        for (mask, d) in deltas(&mut acc, &target(s)) {
            match (i8::try_from(d[0]), i8::try_from(d[1])) {
                (Ok(a), Ok(b)) => wrote(&mut out, BYTE_DELTA + mask, &[a as u8, b as u8]),
                _ => {
                    let mut p = d[0].to_le_bytes().to_vec();
                    p.extend_from_slice(&d[1].to_le_bytes());
                    wrote(&mut out, SHORT_DELTA + mask, &p);
                }
            }
        }
        last = *s;
    }
    // The end comes one tick after the last sample, so the take lasts as
    // many ticks as it has samples.
    push(&mut out, END, since + 1, &[]);
    let ticks = samples.len() as u32;
    Ok((out, ticks))
}

#[cfg(test)]
#[path = "recording_capture_tests.rs"]
mod tests;
