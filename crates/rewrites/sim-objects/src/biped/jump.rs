//! Jump launch at `0xe4770`. The definition's jump velocity is a minimum
//! along the body's up axis in the moving support's frame of reference.

use super::{BipedHost, NONE, post};
use guest_layout::points;

#[allow(async_fn_in_trait)]
pub trait JumpHost: BipedHost {
    /// `109e00` fills a world-space velocity when the root has a moving support.
    async fn support_velocity(&mut self, object: u32, out: u32) -> bool;
    /// `1f5560` can replace the requested velocity for an AI jump.
    async fn actor_jump(&mut self, actor: u32, velocity: u32) -> bool;
}

fn vector(host: &impl BipedHost, at: u32) -> [f32; 3] {
    [0, 4, 8].map(|offset| f32::from_bits(host.read32(at.wrapping_add(offset))))
}

fn write_vector(host: &mut impl BipedHost, at: u32, v: [f32; 3]) {
    for (offset, value) in [0, 4, 8].into_iter().zip(v) {
        host.write32(at.wrapping_add(offset), value.to_bits());
    }
}

pub async fn launch(host: &mut impl JumpHost, object: u32) -> bool {
    let body = host.body(object);
    let definition = host.tag_data(host.read32(body));
    if post::landing_test(host, object) || host.read16(body.wrapping_add(0x34c)) == 1 {
        return false;
    }

    let mut speed = f32::from_bits(host.read32(definition.wrapping_add(0x1f8)));
    let support = host.frame(12);
    let moving = host.support_velocity(object, support).await;
    if host.read32(body.wrapping_add(0x13c)) != NONE {
        let globals = host.read32(points::GLOBALS_TAG.base);
        let player_control = host.read32(globals.wrapping_add(0x134));
        let scale = f32::from_bits(host.read32(player_control.wrapping_add(0x7c)));
        let fraction = f32::from_bits(host.read32(body.wrapping_add(0x2e4)));
        let one = f32::from_bits(host.read32(post::K_45DBC0));
        speed = (one - scale * fraction) * speed;
    }

    let linear = host.frame(12);
    host.velocity_at(object, linear).await;
    let current = vector(host, linear);
    let up = vector(host, body.wrapping_add(0x7c));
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

    let actor = host.read32(body.wrapping_add(0x12c));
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
    host.write8(body.wrapping_add(0x39c), 0);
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
