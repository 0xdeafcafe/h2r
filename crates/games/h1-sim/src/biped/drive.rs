//! `0x4b9d0` (**E**, stack: the handle, the requests; `ret 8`): the biped
//! physics `0x4c980` calls after the facing. It fills the move block
//! ([`Move`]) from the biped, the `bipd` and the throttle, calls the move
//! `0x49600` ([`super::walk`]) and writes back what the move left.
//!
//! | Part | Addresses | What |
//! |---|---|---|
//! | held | `0x4b9f9` | a limp biped at rest with `+0x248` bit 2 set: nothing runs |
//! | block | `0x4ba1b` to `0x4bbbd` | position (`0x487e0`), forward, `+0x20`, velocity, the pill, the slope words, the ground plane; the word `+0x460` at 1 wants no velocity |
//! | request | `0x4bbc2` to `0x4bd41` | the speed variance of `bipd` flag bit 11; the animation's move request from the throttle (4 to 11) |
//! | root | `0x4bd4a` to `0x4bf9a` | the animation frame's root motion as the desired velocity, its yaw turning forward (`0xb11a0`, then `0x478d0`) |
//! | flying | `0x4bfac` to `0x4c126` | the throttle times the maximum and sidestep velocities, the acceleration and deceleration blended by the throttle |
//! | player | `0x4c133` to `0x4c2e4` | `bipd` flag bit 1: the throttle times the globals' run and sneak speeds blended by the crouch, the stun penalty, the walking speed in animation state 1, the double speed cheat |
//! | still | `0x4c2e6` | otherwise, on the ground: the root motion is the velocity |
//! | crouch | `0x4c34c` to `0x4c4a1` | the crouch moved by the transition velocity, the rise it makes in the air, the block's flags |
//! | move | `0x4c4ab` | `0x49600` |
//! | after | `0x4c4b0` to `0x4c96d` | position, velocity, ground surface and plane, flags written back; landing `0x47520`, `0x4b330`, the riding object (`0x40ef0`), `0x4b720`, `0x4b820`, the rest flag |
//!
//! [`block`] ports the head to the move, [`writeback`] the after part.

use sim_core::det::X87;

use super::walk::{self, Move};
use super::{Biped, Definition, Globals, Requests, Stages, definition_flag, flag, land, orient};
use crate::physics::single::rotate;
use crate::physics::{cmp, ld, st};

/// The x87 control word of the tick ([`crate::physics`]).
const CONTROL: u16 = 0x027f;
/// `0x1f0aac`: a tick, in seconds.
pub const TICK: f32 = f32::from_bits(0x3d08_8889);
/// `0x1f0a9c`: the stun above which the move request is a hurt one.
pub const STUNNED: f32 = f32::from_bits(0x3e4c_cccd);
/// `0x1f11ac`: 1/137, the speed variance's step.
pub const VARIANCE: f32 = f32::from_bits(0x3bef_2eb7);
/// `0x4bacd`: the block's ground acceleration before the throttle sets it.
pub const START_ACCELERATION: f32 = f32::from_bits(0x3bae_c33e);
/// `0x1f0bf8`, a double: the crouch move under which an airborne biped
/// does not rise. Its low 29 bits are zero, so it is this `f32` widened.
pub const CROUCH_STEP: f32 = f32::from_bits(0x3c23_d70a);
/// `0x4c32e`: the block's `+0x5c` and `+0x60` for an actor's biped early
/// in a fall.
pub const LEDGE: [f32; 2] = [f32::from_bits(0x3dcc_cccd), 0.5];
/// `0x4c311`: the airborne ticks under which that holds.
pub const LEDGE_TICKS: i8 = 0x16;

/// An entry whose `biped` or `unit` part lacks a word the move reads.
pub const NO_TAG: &str = "the h1mv entry's biped and unit parts lack the move's words (docs/games/h1/physics.md, slice 14)";
/// `0x4b9d0` met the actor test `0x14ae40`.
pub const ACTOR: &str = "the Halo 1 actor test 0x14ae40 of an airborne biped is the host's (docs/games/h1/physics.md, slice 14)";

/// The `bipd` flag bits `0x4b9d0` and `0x487e0` read, besides
/// [`definition_flag`].
pub mod tag_flag {
    /// Bit 1: player physics.
    pub const PLAYER_PHYSICS: u32 = 1 << 1;
    /// Bit 3: the pill's centre is the origin (no radius added).
    pub const CENTRED: u32 = 1 << 3;
    /// Bit 4: spherical (no height).
    pub const SPHERICAL: u32 = 1 << 4;
    /// Bit 5: passes through other bipeds.
    pub const PASSES: u32 = 1 << 5;
    /// Bit 11: random speed increase.
    pub const RANDOM_SPEED: u32 = 1 << 11;
}

/// The unit flag bit (`+0x17c` bit 11) that makes the block's `+0x20`
/// forward.
pub const UNIT_FORWARD: u32 = 1 << 11;

/// The `bipd` and unit words the move reads, by tag offset.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tag {
    /// `+0x334`, `+0x338`: maximum and sidestep velocity (a flying
    /// biped's).
    pub maximum_velocity: f32,
    pub sidestep_velocity: f32,
    /// `+0x33c`, `+0x340`.
    pub acceleration: f32,
    pub deceleration: f32,
    /// `+0x34c`: crouch velocity modifier.
    pub crouch_velocity: f32,
    /// The block's `+0x64` to `+0x7c` ([`Move::slope`]).
    pub slope: [f32; 7],
    /// `+0x424`, `+0x428`, `+0x42c`: standing and crouching height, radius.
    pub collision: [f32; 3],
    /// `+0x4cc`: the crouch's change a tick (cached).
    pub crouch_transition: f32,
    /// The unit's `+0x240` (**S**): above 0, a biped whose `+0xa8` is above
    /// it makes the hurt move request.
    pub hurt: f32,
    /// `+0x3d4`, `+0x3d8`: the soft and hard landing times (seconds);
    /// `+0x3dc`, `+0x3e0`, `+0x3e4`: the soft, hard and hardest landing
    /// speeds (a second's) ([`land::landing`]).
    pub landing: [f32; 5],
}

impl Tag {
    /// The words from an entry's `biped` and `unit` parts.
    pub fn from_parts(b: &h1_contract::physics::biped::Biped, unit: &h1_contract::physics::unit::Unit) -> Option<Tag> {
        let w = |tag: usize| b.word(tag - h1_contract::physics::biped::START);
        Some(Tag {
            maximum_velocity: b.maximum_velocity,
            sidestep_velocity: b.maximum_sidestep_velocity,
            acceleration: b.acceleration,
            deceleration: b.deceleration,
            crouch_velocity: w(0x34c)?,
            slope: [w(0x4d0)?, w(0x4d4)?, w(0x4d8)?, w(0x364)?, w(0x4dc)?, w(0x4e0)?, w(0x370)?],
            collision: b.collision,
            crouch_transition: w(0x4cc)?,
            hurt: unit.word(0x240 - h1_contract::physics::unit::START)?,
            landing: [w(0x3d4)?, w(0x3d8)?, w(0x3dc)?, w(0x3e0)?, w(0x3e4)?],
        })
    }

    /// The words of an entry; `None` for a vehicle's.
    pub fn of(read: &h1_contract::physics::entry::Read) -> Option<Tag> {
        Tag::from_parts(read.biped.as_ref()?, &read.unit)
    }
}

/// `0x487e0` (**E**, `ecx` the handle, `eax` the centre, `ebx` the
/// radius, stack: the height): the pill. The centre is the origin
/// (`0x8ba10`; the position, **S**), raised by the radius unless the
/// `bipd` centres it; the height between the spheres is 0 for a spherical
/// biped and for one with no player and object flag bit 22 clear.
fn pill(b: &Biped, def: &Definition, tag: &Tag) -> ([f32; 3], f32) {
    let [standing, crouching, radius] = tag.collision;
    let mut centre = b.frame.position;
    if def.flags & tag_flag::CENTRED == 0 {
        centre[2] = st(ld(radius) + ld(centre[2]));
    }
    let tall = def.flags & tag_flag::SPHERICAL == 0 && (b.frame.player != u32::MAX || b.frame.full_height);
    let height = if tall {
        let h = (ld(crouching) - ld(standing)) * ld(b.frame.crouch) + ld(standing);
        st(h - (ld(radius) + ld(radius)))
    } else {
        0.0
    };
    (centre, height)
}

/// The animation's move request for a throttle (`0x4bc79` to `0x4bd41`):
/// 4 forward, 5 back, 6 left, 7 right, 4 more when hurt or stunned.
fn move_request(b: &Biped, tag: &Tag) -> u8 {
    let f = &b.frame;
    let mut hurt = cmp::gt(ld(f.stun), ld(STUNNED));
    if cmp::gt(ld(tag.hurt), 0.0) && cmp::gt(ld(f.vitality), ld(tag.hurt)) {
        hurt = true;
    }
    let extra = if hurt { 4 } else { 0 };
    let [t0, t1, _] = f.throttle.map(ld);
    if t1.abs() > t0.abs() {
        if t1 < 0.0 { 7 + extra } else { 6 + extra }
    } else if t0 < 0.0 {
        5 + extra
    } else {
        4 + extra
    }
}

/// `0x4bd4a` to `0x4bf9a`: the root motion `root` scaled by `k` is the
/// desired velocity; its yaw turns forward about up, and the biped is
/// oriented again.
fn root_motion(b: &mut Biped, def: &Definition, root: super::Root, k: f32, stages: &mut dyn Stages) -> [f32; 3] {
    let d = root.motion.map(|c| st(ld(c) * ld(k)));
    // `0x4be5c`: a yaw under 1e-4 turns nothing.
    if ld(root.yaw).abs() < super::vector::TINY {
        return d;
    }
    let x = X87::new(CONTROL);
    let yaw = x.load32(root.yaw.to_bits());
    let cos = f32::from_bits(x.store32(x.cos(yaw)));
    let sin = f32::from_bits(x.store32(x.sin(yaw)));
    let f = &b.frame;
    let turned = rotate(f.forward, f.up, sin, cos);
    let snaps = f.control_flags & (1 << 5) != 0 && matches!(f.animation_turn, 2 | 3) && {
        let (df, fw) = (f.desired_facing.map(ld), f.forward.map(ld));
        cmp::gt((df[2] * fw[2] + df[1] * fw[1]) + fw[0] * df[0], 0.5) && {
            let u = f.up.map(ld);
            let a = super::vector::cross(f.desired_facing, f.forward).map(ld);
            let c = super::vector::cross(f.desired_facing, turned).map(ld);
            let side = ((a[1] * u[1] + a[2] * u[2]) + a[0] * u[0]) * ((c[1] * u[1] + c[2] * u[2]) + c[0] * u[0]);
            // `0x4bf5a`: `jp` past the snap when greater or unordered.
            side <= 0.0
        }
    };
    if snaps {
        // `0x4bf5c`: the turn passed the desired facing: forward takes it
        // and `0x40880` runs on the unit with 0.
        b.frame.forward = b.frame.desired_facing;
        stages.root_snap(b);
    } else {
        b.frame.forward = turned;
    }
    orient::orient(b, def);
    d
}

/// `0x4bfb9` to `0x4c126`: a flying biped's desired velocity and limits.
fn flying(m: &mut Move, b: &Biped, tag: &Tag, k: f32) {
    let t = b.frame.throttle.map(ld);
    let len = ((t[0] * t[0] + t[1] * t[1]) + t[2] * t[2]).sqrt();
    let len = if len < 1.0 { len } else { 1.0 };
    let rest = 1.0 - len;
    let crouch = ld(b.frame.crouch);
    let mut scale = 1.0;
    if cmp::gt(ld(tag.crouch_velocity), 0.0) {
        if b.frame.crouch.to_bits() == 1f32.to_bits() {
            scale = ld(tag.crouch_velocity);
        } else if cmp::gt(crouch, 0.0) {
            scale = (ld(tag.crouch_velocity) - 1.0) * crouch + 1.0;
        }
    }
    let k = ld(k);
    let top = [st(scale * ld(tag.maximum_velocity) * k), st(scale * ld(tag.sidestep_velocity) * k), st(scale * ld(tag.sidestep_velocity) * k)];
    let change = ((1.0 - rest) * ld(tag.acceleration) + rest * ld(tag.deceleration)) * scale * k;
    for i in 0..3 {
        m.desired[i] = st(ld(top[i]) * t[i] * ld(TICK));
    }
    let change = st(change * ld(TICK));
    m.acceleration = change;
    m.air_acceleration = change;
}

/// `0x4c140` to `0x4c2e4`: player physics: the globals' run and sneak
/// speeds blended by the crouch, times the throttle.
fn player(m: &mut Move, b: &Biped, globals: &Globals, k: f32) {
    let f = &b.frame;
    let info = &globals.player;
    let p = if f.player != u32::MAX { ld(f.player_speed) } else { 1.0 };
    let big_k = p * (1.0 - ld(info.stun_movement_penalty) * ld(f.stun)) * ld(k);
    let [t0, t1, _] = f.throttle.map(ld);
    let crouch = ld(f.crouch);
    let stand = 1.0 - crouch;
    let (sneak, run) = if cmp::gt(t0, 0.0) { (info.sneak[0], info.run[0]) } else { (info.sneak[1], info.run[1]) };
    let ahead = st(ld(sneak) * crouch + stand * ld(run));
    let side = st(ld(info.sneak[2]) * crouch + stand * ld(info.run[2]));
    let change = st(ld(info.sneak_acceleration) * crouch + stand * ld(info.run_acceleration));
    let (ahead, side) = if f.animation_state != 1 {
        (ld(ahead), side)
    } else if cmp::gt(t0, 0.0) {
        (ld(info.walking_speed), 0.0)
    } else {
        (0.0, 0.0)
    };
    m.desired = [st(big_k * t0 * ahead * ld(TICK)), st(big_k * t1 * ld(side) * ld(TICK)), 0.0];
    m.acceleration = st(ld(change) * ld(TICK));
    m.air_acceleration = st(ld(info.airborne_acceleration) * ld(TICK));
    if f.control_flags & (1 << 8) == 0 {
        m.forward = f.desired_facing;
    }
    if globals.double_speed {
        let x = ld(info.double_speed);
        m.desired = [st(ld(m.desired[0]) * x), st(ld(m.desired[1]) * x), st(x * 0.0)];
    }
}

/// `0x4c34c` to `0x4c4a1`: the crouch moved toward the animation's
/// (state 3 crouches), the rise it makes in the air, and the block's flags.
fn crouch(m: &mut Move, b: &mut Biped, def: &Definition, tag: &Tag, requests: &Requests) {
    let step = ld(tag.crouch_transition);
    let c = ld(b.frame.crouch);
    let moved = if b.frame.animation_state == 3 {
        let room = 1.0 - c;
        if cmp::gt(room, step) {
            b.frame.crouch = st(c + step);
            step
        } else {
            b.frame.crouch = 1.0;
            room
        }
    } else if -c < -step {
        b.frame.crouch = st(c - step);
        -step
    } else {
        b.frame.crouch = 0.0;
        -c
    };
    if cmp::gt(moved.abs(), ld(CROUCH_STEP)) && b.state.flags & flag::AIRBORNE != 0 {
        let [standing, crouching, _] = tag.collision;
        m.rise = st((ld(standing) - ld(crouching)) * moved);
    }
    let mut flags = 0;
    if b.frame.crouch != 0.0 {
        flags |= walk::flag::CROUCHING;
        if requests[1] == 0 {
            flags |= walk::flag::CROUCH_ONLY;
        }
    }
    let s = b.state.flags;
    for (bit, f) in [(0, walk::flag::AIRBORNE), (1, walk::flag::SECOND), (2, walk::flag::SET), (3, walk::flag::FOURTH)] {
        if s & (1 << bit) != 0 {
            flags |= f;
        }
    }
    let limp = b.frame.limp;
    if limp {
        flags |= walk::flag::LIMP;
    }
    if def.flags & definition_flag::FLYING != 0 && !limp {
        flags |= walk::flag::FLYING;
    }
    if def.flags & tag_flag::PASSES != 0 {
        flags |= walk::flag::PASSES;
    }
    if def.flags & definition_flag::CLIMBS != 0 && !limp {
        flags |= walk::flag::CLIMBS;
    }
    m.flags = flags;
}

/// `0x4c133`: whether a biped that does not fly takes the player's
/// speeds ([`player`]): its tag has player physics or a player drives it
/// (`player`), unless its animation turn byte is `0x1c`.
fn takes_player_speeds(def: &Definition, player: bool, animation_turn: i8) -> bool {
    (def.flags & tag_flag::PLAYER_PHYSICS != 0 || player) && animation_turn != 0x1c
}

/// Whether [`block`] moves a living biped by its animation's root motion:
/// one that neither flies (`0x4bfac`) nor takes the player's speeds
/// (`0x4c133`), whose ground velocity is the root motion (`0x4c2ef`).
/// The cyborg (player physics) and any biped a player drives move by the
/// globals' run and sneak speeds, so the clip they play moves them not at
/// all; an actor's marine or crewman moves only as far as its clip
/// carries it. A live frame is never limp and its turn byte is never
/// `0x1c` ([`crate::host::frame`]).
pub fn moves_by_root_motion(def: &Definition, player: bool) -> bool {
    def.flags & definition_flag::FLYING == 0 && !takes_player_speeds(def, player, 0)
}

/// `0x4b9d0` up to its call of `0x49600`: the move block for the biped
/// `handle`, with the requests' move byte written. `None` when the routine
/// does nothing (`0x4b9f9`).
pub fn block(
    b: &mut Biped,
    def: &Definition,
    tag: &Tag,
    globals: &Globals,
    handle: u32,
    requests: &mut Requests,
    stages: &mut dyn Stages,
) -> Result<Option<Move>, &'static str> {
    if b.frame.at_rest && b.frame.limp && b.frame.held {
        return Ok(None);
    }
    let (position, height) = pill(b, def, tag);
    let f = b.frame;
    let mut m = Move {
        flags: 0,
        position,
        forward: f.forward,
        up: if def.unit_flags & UNIT_FORWARD != 0 { f.forward } else { f.aim },
        velocity: f.velocity,
        rise: 0.0,
        desired: [0.0; 3],
        blend: 0.0,
        acceleration: START_ACCELERATION,
        air_acceleration: 0.0,
        height,
        radius: tag.collision[2],
        ledge: [f32::MAX, 0.0],
        slope: tag.slope,
        normal: b.state.normal,
        ground: b.state.ground,
    };
    if b.state.action == 1 {
        // `0x4bb9d`: no velocity wanted, the start one dropped.
        m.blend = 1.0;
        crouch(&mut m, b, def, tag, requests);
        return Ok(Some(m));
    }
    let mut k = 1.0f32;
    if def.flags & tag_flag::RANDOM_SPEED != 0 && !b.frame.variance_off {
        // `0xfaed0` with 8: the difficulty table's speed variance scale.
        let r = f64::from(super::difficulty_value(globals.speed_variance, globals.difficulty));
        k = st(f64::from(handle % 137) * ld(VARIANCE) * r + 1.0);
    }
    let flies = def.flags & definition_flag::FLYING != 0 && !b.frame.limp;
    if flies {
        requests[0] = 0;
    } else if b.frame.throttle != [0.0; 3] {
        requests[0] = move_request(b, tag);
    }
    if let Some(root) = b.frame.root {
        if (b.frame.limp || def.flags & definition_flag::FLYING == 0) && !b.frame.held {
            m.desired = root_motion(b, def, root, k, stages);
            // `0x4bf95`: the block keeps the forward it read before.
        }
    }
    if flies {
        flying(&mut m, b, tag, k);
    } else if takes_player_speeds(def, b.frame.player != u32::MAX, b.frame.animation_turn) {
        // A biped a player drives takes the player's speeds whether or not
        // its tag has the bit. Halo 1 only lets a player drive the cyborg,
        // which has it, so retail is unchanged; the sandbox's Elite is an
        // AI biped with a player in it (docs/games/h1/physics.md).
        player(&mut m, b, globals, k);
    } else if b.state.flags & (flag::AIRBORNE | flag::SECOND) == 0 {
        // `0x4c2ef`: the root motion is the velocity, with no limit.
        b.frame.velocity[0] = m.desired[0];
        b.frame.velocity[1] = m.desired[1];
        m.acceleration = f32::MAX;
    }
    let actor = b.frame.actors[0];
    if b.state.flags & flag::AIRBORNE != 0 && (b.state.airborne_ticks as i8) < LEDGE_TICKS && actor != u32::MAX && stages.actor_falls(actor)? {
        m.ledge = LEDGE;
    }
    crouch(&mut m, b, def, tag, requests);
    Ok(Some(m))
}

/// The unit flag (`+0x1b4` bit 24, **S**) that holds the biped where it
/// was: no move, no velocity (`0x4c4e9`).
pub const UNIT_FROZEN: u32 = 1 << 24;
/// The `bipd` flag bit 5 the biped flags' bit 4 copies (`0x4c661`).
const COPIED: u32 = 1 << 5;
/// `0x1f0b08`: the squared speed under which a grounded biped rests.
const REST: f64 = 9.999_999_747_378_752e-5;

/// `0x4c4b0` to `0x4c96d`: what `0x49600` left, written back to the biped:
/// the riding unit's timer (`+0x42b`, `+0x42c`), the position (the
/// sphere's centre less the radius unless the `bipd` is centred, also
/// kept at `+0x438`) and velocity, the ground surface, plane normal and
/// distance, the airborne and falling bits, the crouch request a blocked
/// head forces; then the landing `0x47520` ([`land::landing`]), the stand
/// `0x4b330` ([`land::stand`]), the ride through `+0x44c`
/// ([`Stages::ride`]), the object underfoot `0x4b720` ([`land::bump`]), the
/// fall `0x4b820` ([`land::fall`]), and the ground and rest bits of the
/// object flags. The object's cluster reconnect (`0x8c9d0`, `0x8e970`) is
/// the host placing the object at the position.
#[allow(clippy::too_many_arguments)]
pub fn writeback(
    b: &mut Biped,
    def: &Definition,
    tag: &Tag,
    globals: &Globals,
    m: &Move,
    moved: &walk::Moved,
    requests: &mut Requests,
    stages: &mut dyn Stages,
) {
    // `0x4c4b0`: a ride keeps its unit 60 ticks.
    if moved.ride != u32::MAX {
        b.frame.ride_ticks = land::RIDE_TICKS;
        b.frame.ride_unit = moved.ride;
    } else if b.frame.ride_ticks > 0 {
        b.frame.ride_ticks -= 1;
    } else {
        b.frame.ride_unit = u32::MAX;
    }
    let mut flags = moved.flags;
    // `0x4c4e9`: a frozen unit stays, with no velocity, and bumps with none.
    let (moved_to, velocity, start_velocity) = if b.frame.unit_flags & UNIT_FROZEN != 0 {
        flags &= !walk::moved::NO_GROUND;
        (m.position, [0.0; 3], [0.0; 3])
    } else {
        (moved.position, moved.velocity, m.velocity)
    };
    let mut position = moved_to;
    if def.flags & tag_flag::CENTRED == 0 {
        position[2] = st(ld(position[2]) - ld(m.radius));
    }
    b.frame.position = position;
    b.frame.velocity = velocity;
    b.frame.last_position = position;
    b.state.ground = moved.ground;
    b.frame.ground_object = u32::MAX;
    if requests[1] == 0 && flags & walk::moved::HEAD_BLOCKED != 0 {
        requests[1] = 1;
    }
    let s = &mut b.state;
    s.flags = (s.flags & !(flag::AIRBORNE | flag::SECOND | 0x10))
        | u32::from(flags & walk::moved::NO_GROUND)
        | u32::from(flags & walk::out::FALLS)
        | if def.flags & COPIED != 0 { 0x10 } else { 0 };
    s.normal = [moved.plane[0], moved.plane[1], moved.plane[2]];
    b.frame.ground_d = moved.plane[3];
    // `0x4c6bf`: a landing deeper than 0.
    if moved.depth > 0.0 {
        land::landing(b, tag, moved.depth);
    }
    if flags & walk::moved::HEAD_BLOCKED == 0 {
        land::stand(b, def, globals, stages);
    }
    // `0x4c6fa`: in unit mode 3, the move through the object ridden.
    if b.frame.unit_mode == 3 && b.frame.riding != u32::MAX {
        stages.ride(b, b.frame.riding, m.position, moved_to);
    }
    land::bump(b, moved.object, start_velocity, globals, stages);
    land::fall(b, def, globals, moved.depth, stages);
    // `0x4c8d5`: the object's ground and rest bits.
    let grounded = m.flags & walk::flag::FLYING == 0 && b.state.flags & flag::AIRBORNE == 0;
    let v = b.frame.velocity.map(ld);
    b.frame.at_rest = grounded && flags & walk::moved::TOUCHED == 0 && (v[0] * v[0] + v[1] * v[1]) + v[2] * v[2] < REST;
    if grounded {
        b.frame.angular = [0.0; 3];
    }
}
