//! `0x48090` (**E**, stack: the handle, the requests): a biped's forward
//! turned toward its desired facing `+0x1d4`. `0x4c980` calls it for a
//! biped that is not limp.
//!
//! The animation state byte `+0x257` at 0 turns nothing. Otherwise the
//! wanted direction is the desired facing flattened (square to up for a
//! biped that climbs), and the sine and cosine of the angle from it to
//! forward pick what happens:
//!
//! | Case | What `0x48090` does |
//! |---|---|
//! | turn mode `+0x42a` 1, or `bipd` flag bit 0 | forward turns by the moving turning speed `bipd +0x2f0` (a tick's share), and snaps to the wanted direction when it passes it |
//! | turn mode 0, the cosine under the stationary threshold `bipd +0x4c8` (0.99 with control flag bit 5) | the request byte is 3 (the wanted direction is clockwise) or 2, for the animation; forward does not move |
//! | otherwise | nothing |
//!
//! The request is held back by animation state 5, unit flag bit 14,
//! control flag bit 8 and the `bipd`'s unit flag bit 20; the turn by
//! control flag bit 8. A wanted direction almost behind forward (cosine
//! under -0.9) takes its side from the animation turn byte (3 one way, 2
//! the other).
//!
//! A flying biped that is not limp takes the head of the routine
//! (`0x480e0` to `0x483cf`, with `0x3d320` and `0x478d0`): the named gap
//! [`super::FLYING`].

use sim_core::det::X87;

use super::vector::{cross, normalize, normalize2};
use super::{Biped, Definition, Requests, definition_flag};
use crate::physics::single::rotate;
use crate::physics::{cmp, ld, st};

const CONTROL: u16 = 0x027f;
/// `0x1f0aac`: a tick's seconds.
const TICK: f32 = f32::from_bits(0x3d08_8889);
/// `0x1f0d70`: the cosine below which the wanted direction is behind.
const BEHIND: f32 = -0.9;
/// `0x1f0d74`: the stationary threshold's cosine under control flag bit 5.
const PRECISE: f32 = 0.99;

/// `0x48090` on `b`, writing the turn request to `requests[0]`.
pub fn facing(b: &mut Biped, def: &Definition, requests: &mut Requests) -> Result<(), &'static str> {
    if def.flags & definition_flag::FLYING != 0 && !b.frame.limp {
        return Err(super::FLYING);
    }
    ground(b, def, requests);
    Ok(())
}

/// `0x483d2` to `0x487b7`.
fn ground(b: &mut Biped, def: &Definition, requests: &mut Requests) {
    let state = b.frame.animation_state;
    if state == 0 {
        return;
    }
    let held = state == 5;
    let climbs = def.flags & definition_flag::CLIMBS != 0;
    let (f, u) = (b.frame.forward.map(ld), b.frame.up.map(ld));
    // The wanted direction `r`, and the sine (in a register) and cosine
    // (stored) of the angle from it to forward.
    let (r, sin, cos) = if climbs {
        // `0x483fd`: the desired facing made square to up, `(up x d) x up`.
        let d = b.frame.desired_facing.map(ld);
        let a = u[1] * d[2] - d[1] * u[2];
        let bb = u[2] * d[0] - u[0] * d[2];
        let c = d[1] * u[0] - u[1] * d[0];
        let mut r = [st(bb * u[2] - c * u[1]), st(c * u[0] - a * u[2]), st(a * u[1] - bb * u[0])];
        if normalize(&mut r) == 0.0 {
            r = b.frame.forward;
        }
        let rr = r.map(ld);
        let p = rr[1] * f[2] - rr[2] * f[1];
        let q = rr[2] * f[0] - rr[0] * f[2];
        let w = rr[0] * f[1] - rr[1] * f[0];
        let sin = (w * u[2] + q * u[1]) + p * u[0];
        let cos = st((rr[1] * f[1] + rr[2] * f[2]) + rr[0] * f[0]);
        (r, sin, cos)
    } else {
        // `0x484e8`: the desired facing's x and y.
        let d = b.frame.desired_facing;
        let mut r = [d[0], d[1], 0.0];
        if normalize2(&mut r) == 0.0 {
            r = b.frame.forward;
        }
        let rr = r.map(ld);
        let sin = rr[0] * f[1] - rr[1] * f[0];
        let cos = st(rr[1] * f[1] + rr[0] * f[0]);
        (r, sin, cos)
    };
    // `0x48554`: clockwise when the sine is positive; behind, the
    // animation turn byte says.
    let mut clockwise = cmp::gt(sin, 0.0);
    if cmp::lt(ld(cos), ld(BEHIND)) {
        match b.frame.animation_turn {
            3 => clockwise = true,
            2 => clockwise = false,
            _ => {}
        }
    }
    if b.state.turn_mode == 1 || def.flags & definition_flag::TURNS_FREELY != 0 {
        turn(b, def, r, clockwise, climbs);
        return;
    }
    // `0x485b5`: the turn request.
    if b.state.turn_mode != 0
        || held
        || b.frame.unit_flags & (1 << 14) != 0
        || b.frame.control_flags & (1 << 8) != 0
    {
        return;
    }
    let threshold = if b.frame.control_flags & (1 << 5) != 0 { PRECISE } else { def.stationary_turning };
    if !cmp::lt(ld(cos), ld(threshold)) || def.unit_flags & (1 << 20) != 0 {
        return;
    }
    requests[0] = if clockwise { 3 } else { 2 };
}

/// `0x48638` to `0x487b0`: forward turned by a tick of the moving turning
/// speed toward `r`, snapped onto it when the turn passes it.
fn turn(b: &mut Biped, def: &Definition, r: [f32; 3], clockwise: bool, climbs: bool) {
    if b.frame.control_flags & (1 << 8) != 0 {
        return;
    }
    let x = X87::new(CONTROL);
    let angle = x.mul(x.load32(def.moving_turning_speed.to_bits()), x.load32(TICK.to_bits()));
    let cos = f32::from_bits(x.store32(x.cos(angle)));
    let mut sin = f32::from_bits(x.store32(x.sin(angle)));
    if clockwise {
        sin = -sin;
    }
    let rr = r.map(ld);
    let after = if climbs {
        b.frame.forward = rotate(b.frame.forward, b.frame.up, sin, cos);
        let (f, u) = (b.frame.forward.map(ld), b.frame.up.map(ld));
        let p = rr[1] * f[2] - rr[2] * f[1];
        let q = rr[2] * f[0] - rr[0] * f[2];
        let w = rr[0] * f[1] - rr[1] * f[0];
        (w * u[2] + q * u[1]) + p * u[0]
    } else {
        let f = b.frame.forward.map(ld);
        let (c, s) = (ld(cos), ld(sin));
        let y = st(s * f[0] + c * f[1]);
        let fx = st(c * f[0] - s * f[1]);
        b.frame.forward[0] = fx;
        b.frame.forward[1] = y;
        rr[0] * ld(y) - rr[1] * ld(fx)
    };
    // `0x48703`: the turn passed `r` when the sine changed sign.
    let passed = if clockwise { cmp::lt(after, 0.0) } else { cmp::gt(after, 0.0) };
    if !passed {
        return;
    }
    if climbs {
        // `0x48738`: forward square to up, toward `r`.
        let mut side = cross(b.frame.up, r);
        if cmp::gt(normalize(&mut side), 0.0) {
            b.frame.forward = cross(side, b.frame.up);
        }
    } else {
        b.frame.forward = [r[0], r[1], 0.0];
        b.frame.up = super::orient::UP;
    }
    normalize(&mut b.frame.forward);
}
