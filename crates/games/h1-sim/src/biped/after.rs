//! `0x4cba9` to `0x4cce8` (**E**): the stages `0x4c980` runs after the
//! physics for a biped with no parent, and the routines they call.
//!
//! | Part | Addresses | What |
//! |---|---|---|
//! | stage | `0x4cba9` to `0x4cbfa` | limp: `0x4a9f0`; else airborne (`+0x424` bit 0): `0x48e10`; else an action (`+0x460` not -1): `0x4b410`; else `+0x424` bit 1: `0x4b3a0` |
//! | limp | `0x4a9f0` | the ragdoll's node pass (`0x4dec0`, the host's) while `+0x424` bit 5 holds and `+0x47c < +0x47d`; else the limp request, falling (0x18, with the tumble `0x47f40`) after three airborne ticks unless `bipd` flag bit 10, else lying (0x19, forward and up again by `0x478d0`) |
//! | airborne | `0x48e10` | after a long fall (`0x47640`) a `bipd` with flag bit 8 tumbles: a kick to the angular velocity of 3 to 5 degrees (`0x11000`) about up x the world's up (or a random level axis), then `0x47f40`; the airborne request 0x14, or 0x28 kept |
//! | action | `0x4b410` | the action's tick count `+0x428` up to its length `+0x429`, where the action word ends; its effect (5) on the second tick; the request 0x15, or 0x16 for action 1 |
//! | settle | `0x4b3a0` | after three ticks of `+0x424` bit 1, the effect (2) while the biped moves |
//! | melee | `0x4cbff` to `0x4ccd3` | the melee timer `+0x45d` counting down, the strike (`0x43af0`, the host's) at `+0x45e`; a player's melee press starts it (the weapon's part is the host's) |
//! | footsteps | `0x4b000` | the effect (3) on standing, a footstep effect (0 or 1) at the animation's foot frames while moving, the settle counter `+0x45b` |
//! | actor fall | `0x49280` | an actor's biped long in the air probes the ground below (the host's AI from `0x49321`), at most every 15 ticks (`+0x450`) |
//! | out of the world | `0x493e0` | a biped outside the structure below z -2000 is removed (`0x8dc60`, the host's) |
//!
//! The routines that are the host's own systems (the effects `0x4af60`,
//! the ragdoll, the melee's weapon and damage, the AI's fall probe, object
//! removal) are [`Stages`] methods the host answers.

use sim_core::det::{St, X87};

use super::orient::{self, FORWARD, UP};
use super::vector::{cross, normalize};
use super::{Biped, Definition, Frame, Globals, Requests, Stages, definition_flag, flag};
use crate::physics::single::rotate;
use crate::physics::{cmp, ld, st};

/// The x87 control word of the tick ([`crate::physics`]).
const CONTROL: u16 = 0x027f;

/// The requests these stages write (`+0x00` of `0x4c980`'s two bytes; the
/// unit animation update `0x41b40` reads them; names **S**).
pub mod request {
    /// `0x48f31`: airborne.
    pub const AIRBORNE: u8 = 0x14;
    /// `0x4b48c`: an action in progress, and action 1 (`0x15 + 1`).
    pub const ACTION: u8 = 0x15;
    pub const ACTION_ONE: u8 = 0x16;
    /// `0x4aa63`: limp and falling.
    pub const LIMP_FALLING: u8 = 0x18;
    /// `0x4aa84`: limp and lying.
    pub const LIMP: u8 = 0x19;
    /// `0x48f3d`: the animation byte 0x27 or 0x28 keeps 0x28.
    pub const KEPT: u8 = 0x28;
}

/// The `0x4af60` effects these stages play at a contact point (**S**).
pub mod effect {
    /// `0x4b3ed`: settling while moving.
    pub const SETTLE: u16 = 2;
    /// `0x4b0b1`, `0x4b139`: standing.
    pub const STAND: u16 = 3;
    /// `0x4b46b`: an action's second tick.
    pub const ACTION: u16 = 5;
}

/// `+0x424` bit 5: the ragdoll's node pass runs (**S**).
pub const RAGDOLL: u32 = 1 << 5;
/// The `bipd +0x2f4` bits the stages read besides [`definition_flag`]
/// (**E**; names **S**).
pub mod tag_flag {
    /// Bit 7: no actor fall probe (`0x492c0`, with bit 2).
    pub const NO_FALL_PROBE: u32 = 1 << 7;
    /// Bit 8: tumbles in a long fall (`0x48e5c`).
    pub const TUMBLES: u32 = 1 << 8;
    /// Bit 10: a limp biped does not take the falling request (`0x4aa50`).
    pub const LIMP_NO_FALL: u32 = 1 << 10;
}
/// `+0x1b4` bit 12: no actor fall probe (`0x492d3`, **S**).
pub const UNIT_NO_FALL_PROBE: u32 = 1 << 12;
/// `+0x1b8` bit 7: the melee press (`0x4cc22`).
pub const MELEE_PRESS: u32 = 1 << 7;

/// `0x1f0adc`: 1/65535, the local random's scale.
pub const INV_65535: f32 = f32::from_bits(0x3780_0080);
/// `0x48e7c`: the tumble's kick, 3 to 5 degrees a tick (radians).
pub const TUMBLE: [f32; 2] = [f32::from_bits(0x3d56_7750), f32::from_bits(0x3db2_b8c2)];
/// `0x1f0bcc`: an up whose z is under this tumbles about up x the world's up.
pub const UPRIGHT: f32 = f32::from_bits(0x3f4c_cccd);
/// `0x48ec7`: two pi, the random level axis's angle.
pub const TAU: f32 = f32::from_bits(0x40c9_0fdb);
/// `0x1f0ac0`: the squared throttle above which footsteps play.
pub const MOVING: f32 = 0.25;
/// `0x1f0c18`: the squared velocity above which the settle effect plays.
pub const SETTLING: f32 = f32::from_bits(0x3a91_a2b4);
/// `0x1f0fa4`: the height below which a biped outside the structure is removed.
pub const FLOOR: f32 = -2000.0;
/// `0x49305`: the airborne ticks after which an actor's biped probes.
pub const ACTOR_FALL_TICKS: u8 = 0x1e;
/// `0x49316`: ticks between two probes (`+0x450`).
pub const PROBE_TICKS: u32 = 0xf;
/// The animation turn byte that keeps a limp biped tumbling (`0x4aa55`).
pub const TUMBLING: i8 = 0x18;

/// `0x11000` (**E**, stack: `lo`, `hi`; `ret 8`): the local random, `lo +
/// (hi - lo) r`, `r` the seed's high half over 65535; the seed (the cell
/// `0x2e3648`) steps by `seed 0x19660d + 0x3c6ef35f` first. The answer
/// stays in a register.
pub fn local_random(x: &X87, seed: &mut u32, lo: f32, hi: f32) -> St {
    *seed = seed.wrapping_mul(0x0019_660d).wrapping_add(0x3c6e_f35f);
    let r = x.mul(x.int(i64::from(*seed >> 16)), x.load32(INV_65535.to_bits()));
    let span = x.sub(x.load32(hi.to_bits()), x.load32(lo.to_bits()));
    x.add(x.mul(r, span), x.load32(lo.to_bits()))
}

fn st32(x: &X87, v: St) -> f32 {
    f32::from_bits(x.store32(v))
}

/// `0x47f40` (**E**, the handle in `eax`): forward and up turned by a tick
/// of the angular velocity: the axis is the angular velocity normalised
/// (`0x11120`, the length a register), the sine and cosine of the length
/// stored; forward turned (`0xb11a0`) and normalised, up turned, made
/// square to forward through `(up x forward) x forward`, and normalised;
/// a zero up takes the world's forward and up.
pub fn tumble(f: &mut Frame) {
    let x = X87::new(CONTROL);
    let mut axis = f.angular;
    let len = normalize(&mut axis);
    // `0x11120` answers 0 (the `fld 0x1f0a68`) for a tiny length; else its
    // register: `sqrt((x x + y y) + z z)` of the unnormalised vector.
    let angle = if len == 0.0 {
        x.load32(0)
    } else {
        let [a, b, c] = f.angular.map(|v| x.load32(v.to_bits()));
        x.sqrt(x.add(x.add(x.mul(a, a), x.mul(b, b)), x.mul(c, c)))
    };
    let cos = st32(&x, x.cos(angle));
    let sin = st32(&x, x.sin(angle));
    f.forward = rotate(f.forward, axis, sin, cos);
    normalize(&mut f.forward);
    let u = rotate(f.up, axis, sin, cos).map(ld);
    let fw = f.forward.map(ld);
    // `0x47fd3`: the side, up x forward, stored.
    let s = [st(u[2] * fw[1] - u[1] * fw[2]), st(u[0] * fw[2] - u[2] * fw[0]), st(u[1] * fw[0] - u[0] * fw[1])].map(ld);
    f.up = [st(s[1] * fw[2] - s[2] * fw[1]), st(s[2] * fw[0] - s[0] * fw[2]), st(s[0] * fw[1] - s[1] * fw[0])];
    if normalize(&mut f.up) == 0.0 {
        f.forward = FORWARD;
        f.up = UP;
    }
}

/// `0x47640` (**E**): a long fall: more than three airborne ticks, and the
/// biped does not fly or is limp.
pub fn falls_long(b: &Biped, def: &Definition) -> bool {
    (b.state.airborne_ticks as i8) > 3 && (def.flags & definition_flag::FLYING == 0 || b.frame.limp)
}

/// `0x4a9f0` (**E**, the handle in `eax`, the requests in `edi`): a limp
/// biped's stage.
pub fn limp(b: &mut Biped, def: &Definition, requests: &mut Requests, stages: &mut dyn Stages) {
    if b.state.flags & RAGDOLL != 0 && b.frame.ragdoll[0] < b.frame.ragdoll[1] {
        stages.ragdoll(b);
        requests[1] = 0;
        return;
    }
    if (b.state.airborne_ticks as i8) >= 3 && def.flags & tag_flag::LIMP_NO_FALL == 0 {
        if b.frame.animation_turn == TUMBLING {
            tumble(&mut b.frame);
        }
        requests[0] = request::LIMP_FALLING;
    } else {
        if b.frame.animation_turn == TUMBLING {
            b.state.bank = 0.0;
            orient::orient(b, def);
        }
        requests[0] = request::LIMP;
    }
    requests[1] = 0;
}

/// `0x48e10` (**E**, the handle in `edi`, stack: the requests; `ret 4`):
/// an airborne biped's stage.
pub fn airborne(b: &mut Biped, def: &Definition, requests: &mut Requests) {
    // `0x48e5c`: the long fall sets the flag whatever the tumble bit.
    let falls = falls_long(b, def);
    if falls && def.flags & tag_flag::TUMBLES != 0 {
        if !matches!(b.frame.animation_turn, 0x1f | 0x29) {
            kick(&mut b.frame);
        }
        tumble(&mut b.frame);
    }
    match b.frame.animation_turn {
        0x27 | 0x28 => requests[0] = request::KEPT,
        0x14 => requests[0] = request::AIRBORNE,
        _ if falls => requests[0] = request::AIRBORNE,
        _ => {}
    }
}

/// `0x48e7c` to `0x48f10`: the tumble's kick to the angular velocity.
fn kick(f: &mut Frame) {
    let x = X87::new(CONTROL);
    let r = st32(&x, local_random(&x, &mut f.local_seed, TUMBLE[0], TUMBLE[1]));
    let mut axis = [0.0f32; 3];
    let mut level = true;
    if cmp::lt(ld(f.up[2]), ld(UPRIGHT)) {
        axis = cross(f.up, UP);
        level = !cmp::gt(normalize(&mut axis), 0.0);
    }
    let z = if level {
        // `0x48ec7`: a level axis at a random angle.
        let angle = local_random(&x, &mut f.local_seed, 0.0, TAU);
        axis[0] = st32(&x, x.cos(angle));
        axis[1] = st32(&x, x.sin(angle));
        0.0
    } else {
        ld(axis[2])
    };
    let w = &mut f.angular;
    w[0] = st(ld(axis[0]) * ld(r) + ld(w[0]));
    w[1] = st(ld(axis[1]) * ld(r) + ld(w[1]));
    w[2] = st(z * ld(r) + ld(w[2]));
}

/// `0x4b410` (**E**, the handle in `eax`, stack: the requests; `ret 4`):
/// an action's stage.
pub fn action(b: &mut Biped, globals: &Globals, requests: &mut Requests, stages: &mut dyn Stages) {
    let [ticks, length] = &mut b.frame.action_ticks;
    *ticks = ticks.wrapping_add(1);
    let (t, n) = (*ticks as i8, *length as i8);
    if t >= n {
        b.state.action = u16::MAX;
    }
    if !globals.no_action_effects && (t == 2 || (b.state.action == u16::MAX && n < 2)) {
        stages.contact_effect(effect::ACTION, 0);
        stages.contact_effect(effect::ACTION, 1);
    }
    requests[0] = if b.state.action == 1 { request::ACTION_ONE } else { request::ACTION };
}

/// `0x4b3a0` (**E**, the handle in `eax`, stack: the requests; `ret 4`):
/// after three ticks of `+0x424` bit 1, the settle effect while the
/// squared velocity is above [`SETTLING`].
pub fn settle(b: &Biped, stages: &mut dyn Stages) {
    if (b.state.state_ticks as i8) <= 3 {
        return;
    }
    let v = b.frame.velocity.map(ld);
    if cmp::gt((v[0] * v[0] + v[1] * v[1]) + v[2] * v[2], ld(SETTLING)) {
        stages.contact_effect(effect::SETTLE, 0);
        stages.contact_effect(effect::SETTLE, 1);
    }
}

/// `0x4cbff` to `0x4ccd3`: the melee timer.
pub fn melee(b: &mut Biped, stages: &mut dyn Stages) {
    let [ticks, strike] = b.frame.melee;
    if ticks != 0 {
        if ticks == strike {
            stages.melee_strike(b);
        }
        b.frame.melee[0] = ticks.wrapping_sub(1);
    } else if b.frame.player != u32::MAX && b.frame.control_flags & MELEE_PRESS != 0 {
        if let Some(m) = stages.melee_start(b) {
            b.frame.melee = m;
        }
    }
}

/// `0x4b000` (**E**, the handle in `eax`): the footstep effects and the
/// settle counter `+0x45b`.
pub fn footsteps(b: &mut Biped, stages: &mut dyn Stages) {
    let turn = b.frame.animation_turn;
    // `0x4b027`: the byte table at `0x4b158` over the turn byte less 2.
    let standing = matches!(turn, 2 | 3);
    let moving = matches!(turn, 4..=7) && {
        let t = b.frame.throttle.map(ld);
        cmp::gt((t[0] * t[0] + t[1] * t[1]) + t[2] * t[2], ld(MOVING))
    };
    if let Some(feet) = b.frame.feet {
        if standing {
            if feet.frame == 0 {
                stages.contact_effect(effect::STAND, 0);
                stages.contact_effect(effect::STAND, 1);
            }
        } else if moving && (feet.left != 0 || feet.right != 0) {
            let contact = if i32::from(feet.frame) == i32::from(feet.left) {
                Some(0)
            } else if i32::from(feet.frame) == i32::from(feet.right) {
                Some(1)
            } else {
                None
            };
            if let Some(contact) = contact {
                let effect = u16::from(b.frame.animation_state == 2);
                stages.contact_effect(effect, contact);
            }
        }
    }
    match b.state.turn_mode {
        0 => {
            let n = b.frame.settle_ticks;
            if (n as i8) > 0 {
                let n = n.wrapping_add(1);
                b.frame.settle_ticks = n;
                if (n as i8) > 3 {
                    stages.contact_effect(effect::STAND, 0);
                    stages.contact_effect(effect::STAND, 1);
                    b.frame.settle_ticks = 0;
                }
            }
        }
        1 => b.frame.settle_ticks = 1,
        _ => b.frame.settle_ticks = 0,
    }
}

/// `0x49280` (**E**, stack: the handle; `ret 4`): an actor's biped long in
/// the air asks its AI to probe the ground below, at most every
/// [`PROBE_TICKS`]; the probe (`0x49170`) and the AI's answer (`0x46c00`)
/// are the host's from `0x49321`.
pub fn actor_fall(b: &mut Biped, def: &Definition, stages: &mut dyn Stages) {
    let actor = b.frame.actors[0];
    if b.frame.limp
        || def.flags & (definition_flag::FLYING | tag_flag::NO_FALL_PROBE) != 0
        || b.frame.unit_flags & UNIT_NO_FALL_PROBE != 0
        || actor == u32::MAX
        || b.frame.animation_turn == 0x1d
        || (b.state.airborne_ticks as i8) <= ACTOR_FALL_TICKS as i8
    {
        return;
    }
    let now = b.frame.game_time;
    if b.frame.probe_time != u32::MAX && (b.frame.probe_time.wrapping_add(PROBE_TICKS) as i32) >= now as i32 {
        return;
    }
    b.frame.probe_time = now;
    stages.actor_fall(b, actor);
}

/// `0x493e0` (**E**, the handle in `ecx`): a biped outside the structure
/// below [`FLOOR`] is removed (`0x8dc60`), unless the cell `0x2f9110` is set.
pub fn out_of_world(b: &mut Biped, globals: &Globals, stages: &mut dyn Stages) {
    if !globals.no_kill_below && b.frame.outside && cmp::lt(ld(b.frame.position[2]), ld(FLOOR)) {
        stages.remove(b);
    }
}

/// `0x4cba9` to `0x4cce8`: the after stages of a biped with no parent.
pub fn after(b: &mut Biped, def: &Definition, globals: &Globals, requests: &mut Requests, stages: &mut dyn Stages) {
    if b.frame.limp {
        limp(b, def, requests, stages);
    } else if b.state.flags & flag::AIRBORNE != 0 {
        airborne(b, def, requests);
    } else if b.state.action != u16::MAX {
        action(b, globals, requests, stages);
    } else if b.state.flags & flag::SECOND != 0 {
        settle(b, stages);
    }
    melee(b, stages);
    footsteps(b, stages);
    actor_fall(b, def, stages);
    out_of_world(b, globals, stages);
}

#[cfg(test)]
mod tests;
