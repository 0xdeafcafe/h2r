//! How far a dead biped is through its transition into the ragdoll
//! (`c_character_physics_mode_dead_datum::get_ragdoll_transition_fraction`,
//! `1ec5f0`): the seconds since the biped's state 3 stamp at a fixed rate,
//! clamped to `[0, 1]`.

use guest_layout::GameTime;

use crate::damage::guest::{GuestMem, IMAGE_ONE, TICK_RECORD};
use crate::fields::Fields;
use crate::kinds::biped::tail;
use crate::sse::Sse;

use super::seat_aim::curve::clamp_unit;

/// The image's transitions per second.
pub const TRANSITION_RATE: u32 = 0x0044_ae88;

/// The fraction for the biped at `body`: 1 with no stamp, and an unordered
/// product as it is.
pub fn ragdoll_transition_fraction<H: GuestMem>(h: &H, body: u32) -> f32 {
    let start = h.field(body, tail::STATE3_STAMP);
    if start == u32::MAX {
        return h.f32_at(IMAGE_ONE);
    }
    let time = h.read_u32(TICK_RECORD);
    let ticks = h.field(time, GameTime::TICK).wrapping_sub(start) as i32;
    let mut s = Sse::new();
    let seconds = s.mul(ticks as f32, h.field(time, GameTime::SECONDS_PER_TICK));
    clamp_unit(h, s.mul(seconds, h.f32_at(TRANSITION_RATE)))
}
