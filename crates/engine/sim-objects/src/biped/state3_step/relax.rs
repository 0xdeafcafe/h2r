//! A dead body's waits over its timer block: whether it may relax into its
//! ragdoll, and the acceleration a fresh death still pushes it with.

use crate::biped_leaves::seconds_to_ticks;
use crate::callout::Callout;

use super::global::CLOCK;

const NONE: u32 = u32::MAX;
/// Seconds a relaxing body waits.
const RELAX_SECONDS: u32 = 0x0045_dc5c;
/// Seconds a death's acceleration lasts.
const ACCELERATION_SECONDS: u32 = 0x0045_dc68;

/// The death's acceleration and the node it acts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeathAcceleration {
    pub node: u32,
    /// The vector's float bits.
    pub vector: [u32; 3],
}

/// Whole ticks in the seconds at `seconds`.
fn ticks<H: Callout>(h: &H, clock: u32, seconds: u32) -> i32 {
    let rate = h.read_u16(clock.wrapping_add(2)) as i16;
    seconds_to_ticks(rate, h.f32_at(seconds))
}

/// Whether the body of timer block `timer` may relax: armed, not already
/// relaxed, and either forced or past its wait.
pub fn can_relax<H: Callout>(h: &H, timer: u32) -> bool {
    let byte = |at: u32| h.read_u8(timer.wrapping_add(at));
    if byte(0x11) == 0 || byte(0x12) != 0 {
        return false;
    }
    if byte(0x0c) != 0 && byte(0x0e) != 0 {
        return true;
    }
    let clock = h.read_u32(CLOCK);
    let wait = ticks(h, clock, RELAX_SECONDS);
    i32::from(byte(0x10)) > wait
}

/// The acceleration of the death recorded in timer block `timer`, while it
/// lasts.
pub fn death_acceleration<H: Callout>(h: &H, timer: u32) -> Option<DeathAcceleration> {
    let died = timer.wrapping_add(0x60);
    if h.read_u32(died) == NONE {
        return None;
    }
    let clock = h.read_u32(CLOCK);
    let now = h.read_u32(clock.wrapping_add(8));
    let window = ticks(h, clock, ACCELERATION_SECONDS);
    if now.wrapping_sub(h.read_u32(died)) as i32 > window {
        return None;
    }
    Some(DeathAcceleration {
        node: h.read_u32(timer.wrapping_add(0x64)),
        vector: std::array::from_fn(|k| h.read_u32(timer.wrapping_add(0x68 + 4 * k as u32))),
    })
}
