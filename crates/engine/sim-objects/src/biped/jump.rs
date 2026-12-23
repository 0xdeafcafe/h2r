//! Jump launch at `0xe4770`. The definition's jump velocity is a minimum
//! along the body's up axis in the moving support's frame of reference.
//! With the classic super jump cheat on ([`BipedHost::super_jump`]), a
//! player's jump velocity is [`SUPER_JUMP`] times as fast, as the original
//! debug build's `cheat_super_jump` made it, after the stun penalty and
//! before the velocity is read.

use super::{BipedHost, NONE, core, object_definition, post, set_part, unit};
use crate::{BipedPart, ObjectCore, UnitPart};
use guest_layout::points;
use sim_tags::generated::layout::{Bipd, Matg, MatgPlayerInformation};

/// The super jump cheat's factor on a player's jump velocity (the debug
/// build's `4.0`).
pub const SUPER_JUMP: f32 = 4.0;

/// The jump velocity `speed` under the super jump cheat (`on`): a
/// player's (`player`) is [`SUPER_JUMP`] times it, anyone else's is
/// unchanged, as is every jump with the cheat off.
pub fn super_jump(speed: f32, on: bool, player: bool) -> f32 {
    if on && player { speed * SUPER_JUMP } else { speed }
}

#[allow(async_fn_in_trait)]
pub trait JumpHost: BipedHost {
    /// `109e00` fills a world-space velocity when the root has a moving support.
    async fn support_velocity(&mut self, object: u32, out: u32) -> bool;
    /// `1f5560` can replace the requested velocity for an AI jump.
    async fn actor_jump(&mut self, actor: u32, velocity: u32) -> bool;
}

/// Three floats of a guest frame.
fn vector(host: &impl BipedHost, at: u32) -> [f32; 3] {
    [0, 4, 8].map(|offset| f32::from_bits(host.read32(at.wrapping_add(offset))))
}

fn write_vector(host: &mut impl BipedHost, at: u32, v: [f32; 3]) {
    for (offset, value) in [0, 4, 8].into_iter().zip(v) {
        host.write32(at.wrapping_add(offset), value.to_bits());
    }
}

pub async fn launch(host: &mut impl JumpHost, object: u32) -> bool {
    let definition = object_definition::<Bipd>(host, object);
    if post::landing_test(host, object) || host.rec(object).part_field(BipedPart::LANDING_KIND) == 1 {
        return false;
    }

    let mut speed = f32::from_bits(host.read32(definition.addr_of(Bipd::JUMP_VELOCITY)));
    let support = host.frame(12);
    let moving = host.support_velocity(object, support).await;
    if unit(host, object, UnitPart::PLAYER).raw() != NONE {
        let globals = Matg::at(host.read32(points::GLOBALS_TAG.base));
        let player = MatgPlayerInformation::at(host.read32(globals.addr_of(Matg::PLAYER_INFORMATION)));
        // Jump uses the turning penalty at +0x7c (0xe47fe), even though
        // the next field is named stun_jumping_penalty.
        let scale = f32::from_bits(host.read32(player.addr_of(MatgPlayerInformation::STUN_TURNING_PENALTY)));
        let fraction = f32::from_bits(unit(host, object, UnitPart::TIMED_VALUE));
        let one = f32::from_bits(host.read32(post::K_45DBC0));
        speed *= one - scale * fraction;
    }
    speed = super_jump(speed, host.super_jump(), unit(host, object, UnitPart::PLAYER).raw() != NONE);

    let linear = host.frame(12);
    host.velocity_at(object, linear).await;
    let current = vector(host, linear);
    let up = core(host, object, ObjectCore::UP);
    let platform = if moving { vector(host, support) } else { [0.0; 3] };
    let relative = if moving {
        std::array::from_fn(|i| current[i] - platform[i])
    } else {
        current
    };
    let along_up = up[2] * relative[2] + up[1] * relative[1] + up[0] * relative[0];
    if speed > along_up {
        let impulse = speed - along_up;
        write_vector(host, linear, std::array::from_fn(|i| up[i] * impulse + current[i]));
    }

    let actor = unit(host, object, UnitPart::ACTOR).raw();
    if actor != NONE {
        if !host.actor_jump(actor, linear).await {
            return false;
        }
        if moving {
            let directed = vector(host, linear);
            write_vector(host, linear, std::array::from_fn(|i| directed[i] + platform[i]));
        }
    }

    host.fall_impact(object, 4, 1.0f32.to_bits()).await;
    post::mark_airborne(host, object).await;
    set_part(host, object, BipedPart::JUMP_TICKS, 0);
    host.set_velocity(object, linear).await;
    host.clamp_velocity(object, linear).await;
    let [x, y, z] = vector(host, linear);
    if z * z + y * y + x * x > f32::from_bits(host.read32(0x0045_dbdc)) {
        host.settle(object).await;
        host.wake(object).await;
        host.wake_for_post(object).await;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn super_jump_quadruples_only_a_players_jump_and_only_when_on() {
        assert_eq!(super_jump(2.5, true, true), 10.0);
        assert_eq!(super_jump(2.5, true, false).to_bits(), 2.5f32.to_bits(), "an AI's jump is retail's");
        assert_eq!(super_jump(2.5, false, true).to_bits(), 2.5f32.to_bits(), "off, a player's is too");
    }
}
