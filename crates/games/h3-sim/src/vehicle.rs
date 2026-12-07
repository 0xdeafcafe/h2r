//! The `vehi` engine extension's Halo 3 behaviours, run on top of the
//! Halo 2 type physics for a vehicle whose definition carries the
//! extension (`docs/formats/tags/objects.md`, "Engine extension: vehi";
//! `docs/engine/sim-objects/object-update-bodies-units.md`, "Halo 3
//! behaviours"). Only a definition in Halo 3's format has the extension
//! (its format marker, `sim_tags::formats`); for any other nothing here
//! runs.
//!
//! Each function is one formula of Halo 3's `default.xex` (addresses as
//! the `h3` Ghidra project loads them,
//! `docs/games/h3/notes/2026-12-06-hornet-chopper-research.md`), as pure
//! maths over plain values. [`step`] composes the ones the native update
//! applies; the rest are ported for the kernels that will need them and
//! tested on the tags' numbers. [`crate::seam::Halo3Vehicle`] gives them to
//! `sim-objects`'s `VehicleBehaviour` seam.

pub use sim_objects::vehicle_behaviour::{Aim, Motion, Rise, Tick, TrickInput};

/// Where the extension starts: the retail root's size.
pub const RETAIL: u32 = 0x300;
/// `h3_behaviours` (`+0x304`) bits.
pub const VTOL: u32 = 1 << 0;
pub const CHOPPER: u32 = 1 << 1;
/// The Banshee's trick (`alien_fighter_type`).
pub const FIGHTER: u32 = 1 << 2;
/// A ground vehicle on Halo 2's jeep type, which has no boost of its own
/// (the Mongoose): the boost raises its forward speed ([`jeep_boost`]).
pub const BOOST: u32 = 1 << 3;

/// The `1e-4` Halo 3's maths treats as zero (`0x8202490c`).
const EPSILON: f32 = 1.0e-4;

/// The extension's values the behaviours read, and the two retail fields
/// the gyroscope needs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Extension {
    /// `+0x304`: [`VTOL`], [`CHOPPER`].
    pub behaviours: u32,
    /// `+0x338`: hold (no input) and reach (full input).
    pub rise_target_lag: [f32; 2],
    /// `+0x340`: the wanted up acceleration's bounds.
    pub up_acceleration: [f32; 2],
    /// `+0x350`, `+0x354`.
    pub drag: f32,
    pub constant_deceleration: f32,
    /// `+0x348`, `+0x34c`: the Hornet's turn acceleration limit and gain.
    pub turn_acceleration_limit: f32,
    pub turn_gain: f32,
    /// `+0x358`.
    pub rotor_damping: f32,
    /// `+0x35c`, `+0x360`, `+0x364`: the self-righting.
    pub righting_exponent: f32,
    pub righting_scale: f32,
    pub righting_k: f32,
    /// `+0x36c..+0x378`.
    pub turning_scale: f32,
    pub turning_acceleration: f32,
    pub turning_maximum_velocity: f32,
    pub turning_exponent: f32,
    /// `+0x37c..+0x390`: bank to slide ratio and exponent, bank to turn
    /// ratio and exponent, bank fraction, bank rate.
    pub bank_slide_ratio: f32,
    pub bank_slide_exponent: f32,
    pub bank_turn_ratio: f32,
    pub bank_turn_exponent: f32,
    pub bank_fraction: f32,
    pub bank_rate: f32,
    /// `+0x394`, `+0x398`, `+0x39c`.
    pub wheel_acceleration: f32,
    pub gyroscopic_damping: f32,
    pub boost_push: f32,
    /// A fighter's trick numbers, in the vtol words it has no use for:
    /// `+0x348` the least seconds between tricks, `+0x34c` a loop's and
    /// `+0x350` a roll's seconds.
    pub trick_frequency: f32,
    pub loop_trick_duration: f32,
    pub roll_trick_duration: f32,
    /// Retail `+0x1d0` (`boost_peak`, Halo 2's speed multiplier at the boost's
    /// peak) and `+0x1f4` (`maximum_forward_speed`).
    pub boost_peak: f32,
    pub maximum_forward_speed: f32,
    /// Retail `+0x20c`, `+0x264`.
    pub wheel_circumference: f32,
    pub engine_maximum_angular_velocity: f32,
}

impl Extension {
    /// The extension of a definition in `format` whose little-endian
    /// words `word` reads by offset, or `None` for a definition not in
    /// Halo 3's format (a retail one, whose `+0x300` is whatever follows
    /// its root). A Halo 3 definition's root always holds the whole area.
    pub fn read(format: sim_tags::formats::TagFormat, word: impl Fn(u32) -> u32) -> Option<Self> {
        if format != sim_tags::formats::TagFormat::Halo3 {
            return None;
        }
        let f = |at: u32| f32::from_bits(word(at));
        Some(Extension {
            behaviours: word(0x304),
            rise_target_lag: [f(0x338), f(0x33c)],
            up_acceleration: [f(0x340), f(0x344)],
            drag: f(0x350),
            constant_deceleration: f(0x354),
            turn_acceleration_limit: f(0x348),
            turn_gain: f(0x34c),
            rotor_damping: f(0x358),
            righting_exponent: f(0x35c),
            righting_scale: f(0x360),
            righting_k: f(0x364),
            turning_scale: f(0x36c),
            turning_acceleration: f(0x370),
            turning_maximum_velocity: f(0x374),
            turning_exponent: f(0x378),
            bank_slide_ratio: f(0x37c),
            bank_slide_exponent: f(0x380),
            bank_turn_ratio: f(0x384),
            bank_turn_exponent: f(0x388),
            bank_fraction: f(0x38c),
            bank_rate: f(0x390),
            wheel_acceleration: f(0x394),
            gyroscopic_damping: f(0x398),
            boost_push: f(0x39c),
            trick_frequency: f(0x348),
            loop_trick_duration: f(0x34c),
            roll_trick_duration: f(0x350),
            boost_peak: f(0x1d0),
            maximum_forward_speed: f(0x1f4),
            wheel_circumference: f(0x20c),
            engine_maximum_angular_velocity: f(0x264),
        })
    }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn length(a: [f32; 3]) -> f32 {
    dot(a, a).sqrt()
}

fn scaled(a: [f32; 3], s: f32) -> [f32; 3] {
    a.map(|x| x * s)
}

fn plus(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// `0x82375b18` step 6: the Hornet's drag on velocity `v`, an
/// acceleration against it: `-v ((drag |v|)^2 + clamp(constant -
/// (drag |v|)^2, 0, ticks |v|))`, `ticks` the tick rate.
pub fn drag(v: [f32; 3], drag: f32, constant: f32, ticks: f32) -> [f32; 3] {
    let speed = length(v);
    let quad = (drag * speed) * (drag * speed);
    let bracket = quad + (constant - quad).clamp(0.0, ticks * speed);
    scaled(v, -bracket)
}

/// `0x82375b18` step 2: the rise target (vehicle state `+8`) after a
/// tick. With no rise input it is held within `lag[0]` of the body's
/// `height`; with input it is `height + input * lag[1]`, within `lag[1]`.
pub fn rise_target(target: f32, height: f32, input: f32, lag: [f32; 2]) -> f32 {
    if input.abs() < EPSILON {
        target.clamp(height - lag[0], height + lag[0])
    } else {
        (height + input * lag[1]).clamp(height - lag[1], height + lag[1])
    }
}

/// `0x82377118`: the wanted up acceleration toward a rise target `d`
/// above, at vertical speed `v`, gravity `g` (negative: down), within
/// `[minimum, maximum]`, over tick `dt`. It aims for the speed that stops
/// at the target under the deceleration it has.
pub fn up_acceleration(v: f32, g: f32, minimum: f32, maximum: f32, d: f32, dt: f32) -> f32 {
    let mut wanted = d / dt - dt * g;
    let decel = if v <= 0.0 { g + maximum } else { g }.abs();
    let ticks = if decel >= EPSILON { (v / decel).abs() / dt } else { 1000.0 };
    if d.abs() <= (dt * ticks * v * 0.5).abs() - 0.1 {
        wanted = (decel * d / (dt * 0.5)).abs().sqrt() * d.signum() - dt * g;
    }
    // The speed cap bounds the climb toward the target, not the part that
    // holds against gravity: at rest on the target the thrust is gravity's.
    let wanted = (wanted + dt * g).min((decel * d.abs() * 2.0).sqrt()) - dt * g;
    ((wanted - v) / dt).clamp(minimum, maximum)
}

/// `0x82375b18` step 7: the self-righting angular acceleration for body
/// up `up`: `k * power * (scale * angle)^exponent` about the axis that
/// turns `up` toward world up, `angle` between them.
pub fn righting(up: [f32; 3], power: f32, exponent: f32, scale: f32, k: f32) -> [f32; 3] {
    let cos = (up[2] / length(up).max(EPSILON)).clamp(-1.0, 1.0);
    let angle = cos.acos();
    let axis = [up[1], -up[0], 0.0];
    let n = length(axis);
    if n < EPSILON {
        return [0.0; 3];
    }
    let magnitude = k * power * (scale * angle).powf(exponent);
    scaled(axis, magnitude / n)
}

/// `0x82376c58`: rotor damping. The angular velocity's x and y lose
/// `clamp(damping * power * dt, 0, 1)` of themselves; z (yaw) keeps.
pub fn rotor_damping(w: [f32; 3], damping: f32, power: f32, dt: f32) -> [f32; 3] {
    let k = (damping * power * dt).clamp(0.0, 1.0);
    [w[0] * (1.0 - k), w[1] * (1.0 - k), w[2]]
}

/// `0x82377618`: the Chopper's magic turning for an error `x` at rate `v`
/// (the call site at `0x82377fb0` passes the same value for both): the
/// angular acceleration about up, before the turning scale and mass.
pub fn magic_turning(x: f32, v: f32, acceleration: f32, exponent: f32, dt: f32) -> f32 {
    let dv = dt * x.abs().powf(exponent) * acceleration;
    if dv <= EPSILON {
        return 0.0;
    }
    let stop = (0.5 * (v.abs() / dv + 1.0) * dt * v).abs();
    let wanted = if stop >= x.abs() { -x.signum() * (2.0 * x.abs() * dv).sqrt() } else { -x.signum() * dv };
    wanted.clamp(-dv, dv)
}

/// `0x82378a28`: the boost's push, a velocity change along `forward`.
pub fn boost_push(forward: [f32; 3], push: f32, fraction: f32, dt: f32) -> [f32; 3] {
    scaled(forward, push * fraction * dt)
}

/// Halo 2's boost on a type that runs none (the jeep's): its speed limit is
/// `maximum_forward_speed * (fraction * (boost_peak - 1) + 1)` (the scale
/// `f2360` and `f3010` apply to theirs). The forward speed `vf` is brought
/// toward that limit along `forward` at `maximum_forward_speed * (boost_peak
/// - 1) * fraction` a second (S: the rate; Halo 2's types reach it through
/// their own acceleration limits). Nothing while reversing, at the limit or
/// past it, or with a peak of 1 or less.
pub fn jeep_boost(forward: [f32; 3], vf: f32, maximum: f32, peak: f32, fraction: f32, dt: f32) -> [f32; 3] {
    if maximum <= EPSILON || peak <= 1.0 || vf < 0.0 || fraction <= 0.0 {
        return [0.0; 3];
    }
    let extra = maximum * (peak - 1.0) * fraction;
    let dv = (maximum + extra - vf).min(extra * dt).max(0.0);
    scaled(forward, dv)
}

/// `0x82378af8`: what the roll rate keeps under the gyroscope: `1 -
/// |engine| * dt / maximum * damping`, within 0..1.
pub fn gyroscopic_scale(engine: f32, maximum: f32, damping: f32, dt: f32) -> f32 {
    if maximum.abs() < EPSILON {
        return 1.0;
    }
    (1.0 - engine.abs() * (dt / maximum) * damping).clamp(0.0, 1.0)
}

/// The Hornet's yaw (`0x82376a28`, close enough): the driver's yaw error
/// `err` (positive turning left) wants a turn rate of `gain * err`; the
/// angular velocity about up, `rate`, moves toward it by at most `limit` a
/// second squared over `dt`. Returns the change of that rate.
pub fn hornet_yaw(err: f32, rate: f32, gain: f32, limit: f32, dt: f32) -> f32 {
    let wanted = gain * err;
    (wanted - rate).clamp(-limit * dt, limit * dt)
}

/// The Chopper's lean (`0x82577f38`'s target, close enough), a sine of the
/// tilt toward its right, positive leaning right. The slide `slide` (speed
/// along the body's right) over the forward speed `speed` and the yaw error
/// `err` (positive turning left) each give a lean fraction, `ratio *
/// |x|^exponent` within 0..1; the larger wins, and `fraction` is the most
/// the body leans. A slide leans toward it, a turn into it.
pub fn bank_target(slide: f32, speed: f32, err: f32, ext: &Extension) -> f32 {
    let slip = slide / speed.abs().max(1.0);
    let from_slide = (ext.bank_slide_ratio * slip.abs().powf(ext.bank_slide_exponent)).clamp(0.0, 1.0);
    let from_turn = (ext.bank_turn_ratio * err.abs().powf(ext.bank_turn_exponent)).clamp(0.0, 1.0);
    if from_slide >= from_turn {
        slip.signum() * from_slide * ext.bank_fraction
    } else {
        -err.signum() * from_turn * ext.bank_fraction
    }
}

/// The share of its friction the leaning side's friction points lose
/// (`0x82377818` step 4): `bank_fraction * lean^2`, `lean` the sine of the
/// tilt, within 0..1.
pub fn bank_friction_loss(lean: f32, fraction: f32) -> f32 {
    (fraction * lean * lean).clamp(0.0, 1.0)
}

/// The lateral acceleration the lost friction lets through, along the
/// body's right (close enough: Halo 2's friction points are the type's, not
/// run per point here). The leaning side's wheels grip less, so the body
/// drifts toward the lean at the lost share of its forward speed a second:
/// `sign(lean) * loss * |speed|`.
pub fn bank_slip(lean: f32, speed: f32, fraction: f32) -> f32 {
    lean.signum() * bank_friction_loss(lean, fraction) * speed.abs()
}

/// The Hornet's vertical correction for a tick: the rise target is the
/// body's height held within the lag, or reached by the input
/// ([`rise_target`], stateless: the target a tick ago is the height, so a
/// released stick brakes to a hover where it is), the wanted up
/// acceleration toward it ([`up_acceleration`]) is a thrust, and what the
/// type's own lift leaves of it past gravity is a change of the vertical
/// speed. At rest on its target the thrust is gravity's and the change nil.
pub fn hover(vz: f32, rise: Rise, ext: &Extension, dt: f32) -> f32 {
    hover_from(vz, rise, ext, dt, None).0
}

/// [`hover`] with the rise target kept from the tick before (`prev`, `None`
/// for none: the body's height). Returns the vertical speed change and the
/// target to keep. A released stick keeps the target within `lag[0]` of the
/// height, so the Hornet settles on the height it was climbing to or
/// sinking toward rather than braking where it is.
pub fn hover_from(vz: f32, rise: Rise, ext: &Extension, dt: f32, prev: Option<f32>) -> (f32, f32) {
    let held = prev.unwrap_or(rise.height);
    if dt <= EPSILON * 0.01 || ext.up_acceleration[1] <= 0.0 {
        return (0.0, rise.height);
    }
    let target = rise_target(held, rise.height, rise.input, ext.rise_target_lag);
    let thrust = up_acceleration(vz, rise.gravity, ext.up_acceleration[0], ext.up_acceleration[1], target - rise.height, dt);
    ((thrust + rise.gravity) * dt, target)
}

/// The Hornets' rise targets (vehicle state `+8`), by object datum. They
/// live here, not in the world: a save or a rollback drops a target and the
/// body's height replaces it.
static RISE_TARGETS: std::sync::Mutex<Option<std::collections::HashMap<u32, f32>>> = std::sync::Mutex::new(None);

/// [`hover_from`] with the target kept for `object` (0: none kept).
fn hover_kept(vz: f32, rise: Rise, ext: &Extension, dt: f32, object: u32) -> f32 {
    if object == 0 {
        return hover(vz, rise, ext, dt);
    }
    let mut guard = RISE_TARGETS.lock().unwrap_or_else(|e| e.into_inner());
    let all = guard.get_or_insert_with(Default::default);
    if all.len() > 512 {
        all.clear();
    }
    let (dv, target) = hover_from(vz, rise, ext, dt, all.get(&object).copied());
    all.insert(object, target);
    dv
}

/// The behaviours the native update applies after the type physics:
/// for a vtol the self-righting and the rotor damping, for a chopper the
/// boost push and the gyroscope (the engine's speed taken from the
/// forward speed over the wheel). A vtol with a [`Rise`] also holds and
/// reaches its rise target ([`hover`]). With an [`Aim`] a vtol turns its
/// yaw toward it ([`hornet_yaw`]) and a chopper turns by magic turning
/// ([`magic_turning`]) and banks ([`bank_target`]). A chopper's lean also
/// costs its leaning side friction ([`bank_slip`]). The Hornet's drag is not
/// run: the converter writes it as type 3's speed limits (the terminal
/// speeds, `h3_convert::vehicles::vtol_speeds`), and running it again would
/// count it twice. Its lift arms drive the model's function values only.
pub fn step(ext: &Extension, m: Motion, t: Tick) -> Motion {
    let mut out = m;
    if ext.behaviours & VTOL != 0 {
        let a = righting(m.up, t.power, ext.righting_exponent, ext.righting_scale, ext.righting_k);
        out.angular = plus(out.angular, scaled(a, t.dt));
        if let Some(rise) = t.rise {
            out.linear[2] += hover_kept(m.linear[2], rise, ext, t.dt, t.object);
        }
        out.angular = rotor_damping(out.angular, ext.rotor_damping, t.power, t.dt);
        if let Some(aim) = t.aim {
            let rate = dot(out.angular, m.up);
            let d = hornet_yaw(aim.yaw_error, rate, ext.turn_gain, ext.turn_acceleration_limit, t.dt);
            out.angular = plus(out.angular, scaled(m.up, d * t.power));
        }
    }
    if ext.behaviours & BOOST != 0 {
        if let Some(fraction) = t.boost {
            let vf = dot(m.linear, m.forward);
            out.linear = plus(
                out.linear,
                jeep_boost(m.forward, vf, ext.maximum_forward_speed, ext.boost_peak, fraction, t.dt),
            );
        }
    }
    if ext.behaviours & CHOPPER != 0 {
        if let Some(fraction) = t.boost {
            out.linear = plus(out.linear, boost_push(m.forward, ext.boost_push, fraction, t.dt));
        }
        let engine = if ext.wheel_circumference > EPSILON {
            (dot(m.linear, m.forward).abs() * std::f32::consts::TAU / ext.wheel_circumference)
                .min(ext.engine_maximum_angular_velocity)
        } else {
            0.0
        };
        let keep = gyroscopic_scale(engine, ext.engine_maximum_angular_velocity, ext.gyroscopic_damping, t.dt);
        let roll = dot(out.angular, m.forward);
        out.angular = plus(out.angular, scaled(m.forward, -roll * (1.0 - keep)));
        if let Some(aim) = t.aim {
            // Magic turning at the rotation marker: a torque about up, here
            // an acceleration (the mass cancels), against the heading's error
            // (the aim's negated).
            let x = -aim.yaw_error;
            let a = magic_turning(x, x, ext.turning_acceleration, ext.turning_exponent, t.dt);
            out.angular = plus(out.angular, scaled(m.up, a * ext.turning_scale * t.power));
            // Bank: the roll about forward moves the lean toward its target
            // at the bank rate; the right is forward cross up.
            let right = [
                m.forward[1] * m.up[2] - m.forward[2] * m.up[1],
                m.forward[2] * m.up[0] - m.forward[0] * m.up[2],
                m.forward[0] * m.up[1] - m.forward[1] * m.up[0],
            ];
            let target = bank_target(dot(m.linear, right), dot(m.linear, m.forward), aim.yaw_error, ext);
            // The lean is the sine of the tilt: the right dips as the body leans
            // right (the body's up is always across its right).
            let lean = -right[2];
            let wanted = (target - lean) * ext.bank_rate;
            let roll = dot(out.angular, m.forward);
            out.angular = plus(out.angular, scaled(m.forward, wanted - roll));
            // The leaning side's friction loss lets the body drift toward it.
            let slip = bank_slip(lean, dot(m.linear, m.forward), ext.bank_fraction);
            out.linear = plus(out.linear, scaled(right, slip * t.dt));
        }
    }
    out
}

/// Which trick the Banshee is doing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TrickKind {
    /// A barrel roll about the heading.
    Roll,
    /// A loop (flip) about the body's right.
    Loop,
}

/// One vehicle's trick state: the running trick, the time since the last
/// one started (the frequency limit's clock) and whether the button was
/// held last tick (a trick starts on the press).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrickState {
    pub kind: Option<TrickKind>,
    /// +1 rolls right or loops nose up, -1 the other way.
    pub sign: f32,
    /// Seconds since the trick (or the last one) started.
    pub age: f32,
    pub held: bool,
}

impl TrickState {
    /// A vehicle that has never tricked: the frequency limit is long past.
    pub const FRESH: TrickState = TrickState { kind: None, sign: 1.0, age: f32::INFINITY, held: false };
}

/// The trick a press and stick ask for, close enough to Halo 3's (the
/// numbers are the tag's; the choice of stick is not read from the game):
/// the stick sideways rolls that way, forward or back loops (back, nose
/// up), neutral rolls right.
pub fn trick_choice(input: TrickInput) -> (TrickKind, f32) {
    const DEAD: f32 = 0.2;
    if input.left.abs() >= input.forward.abs() || input.forward.abs() < DEAD {
        let sign = if input.left > DEAD { -1.0 } else { 1.0 };
        (TrickKind::Roll, sign)
    } else {
        (TrickKind::Loop, if input.forward < 0.0 { 1.0 } else { -1.0 })
    }
}

/// One tick of the Banshee's trick: the new state (`None` when it holds
/// nothing worth keeping) and the angular velocity. A press that comes
/// when none runs and `trick_frequency` seconds have passed since the last
/// start begins a roll or loop; while it runs, the angular velocity about
/// its axis (the heading, or the body's right) is a whole turn over the
/// trick's duration, the rest left to the type's physics. A duration of
/// zero or less means the tag has no such trick.
pub fn trick(state: Option<TrickState>, ext: &Extension, input: TrickInput, m: Motion, dt: f32) -> (Option<TrickState>, [f32; 3]) {
    let mut s = state.unwrap_or(TrickState::FRESH);
    s.age += dt;
    let edge = input.pressed && !s.held;
    s.held = input.pressed;
    let duration = |kind| match kind {
        TrickKind::Roll => ext.roll_trick_duration,
        TrickKind::Loop => ext.loop_trick_duration,
    };
    if let Some(kind) = s.kind {
        if s.age >= duration(kind) {
            s.kind = None;
        }
    }
    if s.kind.is_none() && edge && s.age >= ext.trick_frequency {
        let (kind, sign) = trick_choice(input);
        if duration(kind) > EPSILON {
            s = TrickState { kind: Some(kind), sign, age: 0.0, held: true };
        }
    }
    let mut angular = m.angular;
    if let Some(kind) = s.kind {
        let axis = match kind {
            TrickKind::Roll => m.forward,
            // The right is forward cross up; a turn about it lifts the nose.
            TrickKind::Loop => [
                m.forward[1] * m.up[2] - m.forward[2] * m.up[1],
                m.forward[2] * m.up[0] - m.forward[0] * m.up[2],
                m.forward[0] * m.up[1] - m.forward[1] * m.up[0],
            ],
        };
        let rate = std::f32::consts::TAU / duration(kind) * s.sign;
        angular = plus(angular, scaled(axis, rate - dot(angular, axis)));
    }
    let idle = s.kind.is_none() && !s.held && s.age >= ext.trick_frequency;
    (if idle { None } else { Some(s) }, angular)
}

/// The tricks of every vehicle, by object datum. They live here, not in
/// the world: a save or a rollback drops a trick in flight and nothing
/// else.
static TRICKS: std::sync::Mutex<Option<std::collections::HashMap<u32, TrickState>>> = std::sync::Mutex::new(None);

/// The Banshee's trick on top of the motion `m` the other behaviours left
/// ([`trick`], with the state kept for `t.object`). A vehicle without the
/// [`FIGHTER`] bit, or with no driver (`t.trick` none), is `m` untouched.
pub fn fighter_step(ext: &Extension, m: Motion, t: Tick) -> Motion {
    if ext.behaviours & FIGHTER == 0 {
        return m;
    }
    let mut guard = TRICKS.lock().unwrap_or_else(|e| e.into_inner());
    let all = guard.get_or_insert_with(Default::default);
    let Some(input) = t.trick else {
        all.remove(&t.object);
        return m;
    };
    if all.len() > 512 {
        all.clear();
    }
    let (state, angular) = trick(all.get(&t.object).copied(), ext, input, m, t.dt);
    match state {
        Some(s) => all.insert(t.object, s),
        None => all.remove(&t.object),
    };
    Motion { angular, ..m }
}

#[cfg(test)]
#[path = "vehicle_tests.rs"]
mod tests;
