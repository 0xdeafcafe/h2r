//! The Halo 1 vehicle step: Halo 1's vehicle update `0x39450`, the update
//! slot of the vehicle type definition at `0x1fc2d0` (docs/games/h1/physics.md,
//! "Vehicle step"; the stages are the reference note's "Vehicle step").
//!
//! | Stage | Halo 1 | Here |
//! |---|---|---|
//! | parent | `0x39492..0x394b9`: an attached vehicle's velocities zeroed | [`step`] |
//! | head | `0x394be..0x39976`: the driver's control bits, the turn angle, flipping, speed, slide and turn, the wake | [`head`] |
//! | type control | the jump table at `0x39cf8` | [`control`]: type 6 (turret) runs the physics entry with no powered inputs, type 0 is [`tread`] (`0x392e0`), type 1 is [`wheeled`] (`0x391c0`), type 3 is [`plane`] (`0x38ac0`), type 4 is [`hover`] (`0x37ff0`), type 5 is [`flying`] (`0x37f80`); boat (`0x38e90`) is a named gap: no disc vehicle has type 2 |
//! | physics entry | `0x84d40` | [`crate::physics::entry`] |
//! | common tail | `0x39a01..0x39a44`: `0x37330`, `0x369f0`, then `0x37520` when it answers 0, `0x35630` | [`tail`] |
//! | rest and ceiling | `0x39a49..0x39b1b` | [`step`]; the ceiling for types 3 and 5 |
//! | at rest | `0x39b9c..0x39bb1`: while the rest timer runs, `0x36870` and `0x369f0` | [`tail::coast`], [`tail::suspension`] |
//! | end | `0x39bb6..0x39cf4`: the rider damage past the terminal velocity (`0x95680`), the animation (`0x41b40`), the blur (`0x8af00`) | [`step`]: events for the host |
//! | thrusters | `0x36d20`, from the hover and flying controls | [`thrusters`] |
//! | function export | `0x35a70`, the type definition's export slot | [`export`] |
//!
//! What Halo 1 hands its own services (sounds, damage, effects, the blur
//! permutation, the animation update) the step hands the host as
//! [`StepEvent`]s in [`Tail::events`], in the order Halo 1 calls them.
//! The update answers `al` 1 on every path (`0x39cca`, `0x39cec`).

pub mod export;
pub mod flight;
pub mod flying;
pub mod hover;
pub mod plane;
pub mod ramp;
pub mod tail;
pub mod thrusters;
pub mod tread;
pub mod wheeled;

#[cfg(test)]
mod tests;

use h1_contract::physics::materials::Terrain;
use h1_contract::physics::phys::Phys;
use h1_contract::physics::tail::{Suspension, TailWords};
use h1_contract::physics::vehicle::{Type, Vehicle};
use sim_core::det::X87;
use sim_objects::steps::{Marker, StepEvent};

use crate::physics::entry::{self, Inputs, Queued};
use crate::physics::integrate::object_flag;
use crate::physics::record::Record;
use crate::physics::{Pose, ld, st};
use crate::state::{H1Object, VehicleState, vehicle_flag};
use crate::world::World;
use ramp::Words;

/// What the step answers for a vehicle it has no state of.
pub const NOT_A_VEHICLE: &str = "the Halo 1 object is not a vehicle (docs/games/h1/physics.md, \"Vehicle step\")";
/// What the step answers when the physics entry refuses the `phys`.
pub const ENTRY_REFUSED: &str = "the Halo 1 physics entry (0x84d40) refused the vehicle's phys (docs/games/h1/physics.md, \"Vehicle step\")";

/// The type controls not ported yet, one named gap each (the slices of
/// docs/games/h1/physics.md).
/// Type 2 has no vehicle on the disc (census note), so its routine is
/// not ported.
pub const BOAT: &str = "the Halo 1 boat control (0x38e90) is not ported: no disc vehicle has type 2 (docs/games/h1/physics.md, slice 12)";

/// `0x1f0b40`: degrees to radians.
const DEGREES: f32 = f32::from_bits(0x3c8e_fa35);
/// `0x1f0aac`: a thirtieth, a second's turn rate to a tick's.
const PER_TICK: f32 = f32::from_bits(0x3d08_8889);
/// `0x1f1198`: `2 / pi`, the tread's turn angle to a fraction.
const TWO_OVER_PI: f32 = f32::from_bits(0x3f22_f983);
/// `0x1f0cc4`: the up's z above which righting stops.
const UPRIGHT: f32 = f32::from_bits(0x3f66_6666);
/// `0x1f0ac8`: the righting speed's scale of the up's z.
const RIGHTING: f32 = -2.0;
/// `0x1f1200` and `0x1f1208` (doubles), stored to a dword: the righting
/// speed's sign for flip kinds 2 and 4, and for the others.
const RIGHT_FORWARD: f64 = 0.3;
const RIGHT_BACK: f64 = -0.3;
/// `0x1f0d80`: the fall a flying vehicle being righted keeps at least.
const RIGHT_FALL: f32 = f32::from_bits(0xbc23_d70a);
/// The ticks righting may last (`0x395c9`).
const RIGHT_TICKS: u8 = 30;
/// `0x1f1138` and `0x1f0f38`: the ceiling's spring on the height past it
/// and its damping of the vertical velocity.
const CEILING_SPRING: f64 = 0.015625;
const CEILING_DAMPING: f64 = 0.0625;
/// What `0x39a50` sets the rest timer to.
const REST_TICKS: i16 = 15;
/// Object flag bit 24: the ceiling does not apply (`0x39a59`, **S**).
const NO_CEILING: u32 = 1 << 24;
/// The x87 control word of the tick ([`crate::physics`], "Arithmetic").
const CONTROL: u16 = 0x027f;

/// The vehicle's own `vehi` flag bits `0x39450` reads (`vehi +0x2f0`,
/// **E**; names **S**, the tag definition's).
pub mod def_flag {
    /// The speed wakes the physics.
    pub const SPEED_WAKES: u32 = 1 << 0;
    pub const TURN_WAKES: u32 = 1 << 1;
    pub const DRIVER_POWER_WAKES: u32 = 1 << 2;
    pub const GUNNER_POWER_WAKES: u32 = 1 << 3;
    /// Throttle against the speed brakes.
    pub const OPPOSITE_BRAKES: u32 = 1 << 4;
    pub const SLIDE_WAKES: u32 = 1 << 5;
    /// The riders take damage at terminal velocity (`0x39bb6`).
    pub const KILLS_RIDERS: u32 = 1 << 6;
}

/// The driver's control as the vehicle reads it from its unit (**S** for
/// each offset's role).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Control {
    /// The unit control's bit 0 (object `+0x1b8`): crouch.
    pub crouch: bool,
    /// Its bit 1: jump, the brake.
    pub jump: bool,
    /// Object `+0x1d4`: the direction the driver faces, world axes.
    pub facing: [f32; 3],
    /// Object `+0x228`, `+0x22c`: the forward and left throttle.
    pub throttle: [f32; 2],
    /// Object `+0x2e8`, `+0x2ec`: the driver's and the gunner's power.
    pub power: [f32; 2],
    /// The driver (object `+0x2d4`, else the vehicle) has an actor
    /// (`+0x1a4` not -1), as `0x3a580` answers: an AI flies a staged
    /// fighter without the fixed gun pitch (`0x37c53..0x37c7e`).
    pub ai: bool,
}

/// One tick's input beyond the object's own state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Input {
    pub control: Control,
    /// The object rides a parent (object `+0xcc` set).
    pub attached: bool,
    /// The world frames of the model's `hover thrusters` markers, which
    /// the thrusters read (`0x8d650`, [`thrusters`]); none when the host
    /// has none.
    pub markers: Vec<Marker>,
    /// The `jet thrusters` markers the plane's thrusters also read
    /// (`0x37080`, [`thrusters::plane`]).
    pub jet_markers: Vec<Marker>,
}

/// What the step did.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// The step ran.
    Ran(Tail),
    /// The step does not run for this vehicle: a named gap.
    Unported(&'static str),
}

/// What a tick that ran leaves beyond the state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tail {
    /// What the host does for the vehicle, in the order Halo 1 calls it.
    pub events: Vec<StepEvent>,
    /// Whether the physics entry ran this tick (the vehicle was awake and
    /// has a `phys`).
    pub physics: bool,
}

/// The vehicle's own words, as the head reads them.
fn speed_words(v: &Vehicle) -> Words {
    Words {
        max: v.maximum_forward_speed,
        min: v.maximum_reverse_speed,
        acceleration: v.speed_acceleration,
        deceleration: v.speed_deceleration,
    }
}

fn slide_words(v: &Vehicle) -> Words {
    Words {
        max: v.maximum_left_slide,
        min: v.maximum_right_slide,
        acceleration: v.slide_acceleration,
        deceleration: v.slide_deceleration,
    }
}

/// `vehi +0x308`: the turn's range (no rates: `0x80e80` reads two words).
fn turn_words(v: &Vehicle) -> Words {
    Words { max: v.maximum_left_turn, min: v.maximum_right_turn, acceleration: 0.0, deceleration: 0.0 }
}

/// `0x11270` (**E**): `a x b`, each component one chain, stored.
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    let (a, b) = (a.map(ld), b.map(ld));
    [st(a[1] * b[2] - a[2] * b[1]), st(a[2] * b[0] - a[0] * b[2]), st(a[0] * b[1] - a[1] * b[0])]
}

/// `0x39541..0x395b1` (**E**): the angle from the vehicle's forward to the
/// driver's facing about its up, `fpatan` of the facing along the vehicle's
/// left (`up x forward`) over the facing along its forward.
pub fn facing_angle(pose: &Pose, facing: [f32; 3]) -> f32 {
    let x = X87::new(CONTROL);
    let l = |v: f32| x.load32(v.to_bits());
    let (f, u, c) = (pose.forward.map(l), pose.up.map(l), facing.map(l));
    // The left vector's components, as the stack holds them.
    let lx = x.sub(x.mul(f[2], u[1]), x.mul(u[2], f[1]));
    let ly = x.sub(x.mul(u[2], f[0]), x.mul(u[0], f[2]));
    let lz = x.sub(x.mul(u[0], f[1]), x.mul(f[0], u[1]));
    let along_left = x.add(x.add(x.mul(lz, c[2]), x.mul(ly, c[1])), x.mul(lx, c[0]));
    let along_forward = x.add(x.add(x.mul(c[2], f[2]), x.mul(c[1], f[1])), x.mul(c[0], f[0]));
    f32::from_bits(x.store32(x.patan(along_left, along_forward)))
}

/// Notes the rest test's inputs of this tick's records for the agent API's
/// `h1` report ([`crate::reconcile::note_rest`]).
fn note_rest(handle: u32, records: &[Record], pose: &Pose) {
    use crate::physics::record::flag;
    let count = |bit: u32| records.iter().filter(|r| r.flags & bit != 0).count() as u32;
    let square = |a: [f32; 3]| a[0] * a[0] + a[1] * a[1] + a[2] * a[2];
    crate::reconcile::note_rest(
        handle,
        crate::reconcile::Rest {
            points: records.len() as u32,
            slow: count(flag::SLOW),
            ground: count(flag::GROUND),
            foreign: count(flag::FOREIGN),
            hover: count(flag::HOVER),
            v2: square(pose.velocity),
            w2: square(pose.angular),
        },
    );
}

/// The head of `0x39450` (`0x394be..0x39976`, **E**) for a vehicle with no
/// parent: the control bits, the turn angle, the righting of a flipped
/// vehicle, the speed, slide and turn toward the driver's input, and the
/// wake (the rest bit of `flags` cleared when the definition's flags say a
/// moving input wakes the physics). Changes `state`, `pose` (righting) and
/// `flags`; answers the turn angle (`[esp+0x1c]`, the hover control's
/// heading).
pub fn head(state: &mut VehicleState, words: &Vehicle, pose: &mut Pose, flags: &mut u32, control: &Control) -> f32 {
    // `0x394be`: crouch.
    if control.crouch {
        state.flags |= vehicle_flag::CROUCH;
    } else {
        state.flags &= !vehicle_flag::CROUCH;
    }
    // `0x394d8..0x3953a`: the brake.
    let (throttle, speed) = (ld(control.throttle[0]), ld(state.speed));
    let opposite = (throttle > 0.0 && speed < 0.0) || (throttle < 0.0 && speed > 0.0);
    if control.jump || (words.flags & def_flag::OPPOSITE_BRAKES != 0 && opposite) {
        state.flags |= vehicle_flag::BRAKE;
    } else {
        state.flags &= !vehicle_flag::BRAKE;
    }
    let angle = facing_angle(pose, control.facing);

    // `0x395b5`: righting, while the flag holds, a kind is set, fewer than
    // 30 ticks have passed and the up's z is at most 0.9.
    let righting = state.flags & vehicle_flag::FLIPPING != 0
        && state.flip_kind != 0
        && state.flip_ticks < RIGHT_TICKS
        && ld(pose.up[2]) <= ld(UPRIGHT);
    if righting {
        right(state, words, pose, flags);
    } else {
        // `0x3975f`.
        state.flags &= !vehicle_flag::FLIPPING;
        state.flip_ticks = 0;
        state.flip_kind = 0;
    }

    // `0x3977a`: the speed, then the slide, toward the throttle.
    if state.flags & vehicle_flag::BRAKE != 0 {
        ramp::toward(&mut state.speed, &speed_words(words), 0.0, 1.0);
    } else {
        ramp::toward(&mut state.speed, &speed_words(words), control.throttle[0], 1.0);
        ramp::toward(&mut state.slide, &slide_words(words), control.throttle[1], 1.0);
    }

    // `0x397d4`: the turn.
    if words.kind == Type::Tread {
        // `0x3987d`: a tank turns by its speed words, toward 0 when still.
        if ld(state.speed) == 0.0 {
            ramp::toward(&mut state.turn, &speed_words(words), 0.0, 1.0);
        } else {
            let mut t = ld(angle) * ld(TWO_OVER_PI);
            if t < -1.0 {
                t = -1.0;
            } else if t > 1.0 {
                t = 1.0;
            }
            ramp::toward(&mut state.turn, &speed_words(words), st(t * ld(words.maximum_forward_speed)), 2.0);
        }
    } else {
        // `0x397ec`: backing up steers the other way; the angle within the
        // turn limits, in radians.
        let mut a = if ld(state.speed) < 0.0 { -angle } else { angle };
        let low = ld(words.maximum_right_turn) * ld(DEGREES);
        if ld(a) < low {
            a = st(low);
        } else {
            let high = ld(words.maximum_left_turn) * ld(DEGREES);
            if ld(a) > high {
                a = st(high);
            }
        }
        let rate = st((ld(words.turn_rate) * ld(DEGREES)) * ld(PER_TICK));
        ramp::step_toward(&mut state.turn, &turn_words(words), false, a, rate);
    }

    // `0x398f0..0x39966`: a moving input wakes the physics.
    let f = words.flags;
    let moving = |bit: u32, v: f32| f & bit != 0 && ld(v) != 0.0;
    if moving(def_flag::SPEED_WAKES, state.speed)
        || moving(def_flag::TURN_WAKES, state.turn)
        || moving(def_flag::DRIVER_POWER_WAKES, control.power[0])
        || moving(def_flag::GUNNER_POWER_WAKES, control.power[1])
        || moving(def_flag::SLIDE_WAKES, state.slide)
    {
        *flags &= !object_flag::REST;
    }
    angle
}

/// `0x395bb..0x3975d` (**E**): one tick of righting a flipped vehicle. The
/// angular velocity is set about an axis the flip kind picks (forward for
/// 1 and 2, `forward x up` for 3 and 4, kinds 1 and 2 leaning it by
/// `forward x up` times the forward's fall), at a speed of the up's z
/// clamped to the definition's flipping range; a tank keeps only its
/// velocity along its forward, a flying vehicle falls at least 0.01.
fn right(state: &mut VehicleState, words: &Vehicle, pose: &mut Pose, flags: &mut u32) {
    let kind = state.flip_kind;
    let sign = st(if kind == 2 || kind == 4 { RIGHT_FORWARD } else { RIGHT_BACK });
    let mut axis = if kind == 4 || kind == 3 { cross(pose.forward, pose.up) } else { pose.forward };
    let mut speed = ld(pose.up[2]) * ld(RIGHTING);
    if speed < ld(words.minimum_flipping_angular_velocity) {
        speed = ld(words.minimum_flipping_angular_velocity);
    } else if speed > ld(words.maximum_flipping_angular_velocity) {
        speed = ld(words.maximum_flipping_angular_velocity);
    }
    let scale = st(speed * ld(sign));
    *flags &= !object_flag::REST;
    // `0x39689`: the lean; its z stays on the stack, unrounded.
    let z = if kind == 2 || kind == 1 {
        let t = cross(pose.forward, pose.up);
        let fall = -ld(pose.forward[2]);
        axis[0] = st(ld(t[0]) * fall + ld(axis[0]));
        axis[1] = st(ld(t[1]) * fall + ld(axis[1]));
        fall * ld(t[2]) + ld(axis[2])
    } else {
        ld(axis[2])
    };
    pose.angular = [st(ld(axis[0]) * ld(scale)), st(ld(axis[1]) * ld(scale)), st(z * ld(scale))];
    match words.kind {
        Type::Tread => {
            // `0x39735`: the velocity along the forward (`0x11180`).
            let (f, v) = (pose.forward.map(ld), pose.velocity.map(ld));
            let along = st((f[2] * v[2] + f[1] * v[1]) + f[0] * v[0]);
            pose.velocity = pose.forward.map(|c| st(ld(along) * ld(c)));
        }
        // `0x396f6`: `test ah,41h; jne`: not falling faster than 0.01.
        Type::Flying if !(ld(RIGHT_FALL) > ld(pose.velocity[2])) => {
            pose.velocity[2] = RIGHT_FALL;
        }
        _ => {}
    }
    state.flip_ticks = state.flip_ticks.wrapping_add(1);
}

/// The type control the jump table at `0x39cf8` picks, ported or a named
/// gap. A ported type's control is called with the tick's pieces and runs
/// the physics entry itself.
pub fn control(kind: Type) -> Result<TypeControl, &'static str> {
    match kind {
        Type::Turret => Ok(turret),
        Type::Tread => Ok(tread::tread),
        Type::Wheeled => Ok(wheeled::wheeled),
        Type::Boat => Err(BOAT),
        Type::Plane => Ok(plane::plane),
        Type::Hover => Ok(hover::hover),
        Type::Flying => Ok(flying::flying),
    }
}

/// What a type control routine is handed (`0x399aa..0x39b97`): the
/// vehicle's handle, its object flag word and state, its definition's
/// words, the turn angle the head worked out, the driver's control (the
/// hover and flying controls read the throttle, facing and power words
/// themselves), and the tick's mass point records, which the routine
/// passes to the physics entry; the thrusters' markers, the definition's
/// tail words and the tick's events, for the controls that call
/// [`thrusters::run`].
pub struct Pieces<'a> {
    pub handle: u32,
    /// The object flag word (`+0x04`) as the head left it: a held plane
    /// runs no physics and answers its own bits.
    pub flags: u32,
    pub pose: &'a mut Pose,
    pub queued: &'a mut Queued,
    pub state: &'a mut VehicleState,
    pub words: &'a Vehicle,
    pub phys: &'a Phys,
    pub materials: &'a [Terrain],
    pub angle: f32,
    pub control: &'a Control,
    pub records: &'a mut [Record],
    pub world: &'a mut dyn World,
    pub markers: &'a [Marker],
    pub jet_markers: &'a [Marker],
    pub tail: &'a TailWords,
    pub events: &'a mut Vec<StepEvent>,
}

/// A type control routine: the physics entry's flags, or its refusal.
pub type TypeControl = fn(&mut Pieces<'_>) -> Result<u32, entry::Error>;

/// Type 6 (`0x39b7f`, **E**): the physics entry with no powered inputs and
/// no force or torque of its own.
fn turret(p: &mut Pieces<'_>) -> Result<u32, entry::Error> {
    let motion = entry::entry(
        p.handle,
        &mut *p.pose,
        &mut *p.queued,
        p.phys,
        p.materials,
        Inputs::default(),
        &mut *p.records,
        &mut *p.world,
    )?;
    Ok(motion.flags)
}

/// One tick of `object`'s vehicle update over `world`: `words` its
/// definition's, `tail_words` what its common tail and end read
/// ([`TailWords`]), `phys` its `phys` (`None` for one that names none),
/// `materials` the terrain rows. The object's pose must be set
/// ([`H1Object::pose`]); a type whose control is not ported is a named gap
/// before anything changes.
pub fn step(
    object: &mut H1Object,
    words: &Vehicle,
    tail_words: &TailWords,
    phys: Option<&Phys>,
    materials: &[Terrain],
    input: &Input,
    world: &mut dyn World,
) -> Outcome {
    let control_routine = match control(words.kind) {
        Ok(c) => c,
        Err(gap) => return Outcome::Unported(gap),
    };
    let H1Object { handle, force, torque, flags, pose, body, .. } = object;
    let crate::state::Body::Vehicle(state) = body else {
        return Outcome::Unported(NOT_A_VEHICLE);
    };
    let Some(pose) = pose.as_mut() else {
        return Outcome::Unported(NOT_A_VEHICLE);
    };
    let mut out = Tail::default();

    if input.attached {
        // `0x394a1`: a vehicle on a parent stops and wakes, then the
        // animation and the blur (`0x39c64`).
        pose.angular = [0.0; 3];
        pose.velocity = [0.0; 3];
        *flags &= !object_flag::REST;
        end(state, words, tail_words, phys, (&*pose, 0.0, input.control.power[0]), &mut out);
        return Outcome::Ran(out);
    }

    let angle = head(state, words, pose, flags, &input.control);

    match phys {
        Some(phys) if *flags & object_flag::REST == 0 => {
            // `0x39980`: the velocity kept for the crash, the type
            // control, then the common tail.
            let saved = pose.velocity;
            let mut records = vec![Record::default(); phys.points.len()];
            let mut queued = Queued { force: *force, torque: *torque };
            let mut pieces = Pieces {
                handle: *handle,
                flags: *flags,
                pose: &mut *pose,
                queued: &mut queued,
                state: &mut *state,
                words,
                phys,
                materials,
                angle,
                control: &input.control,
                records: &mut records,
                world: &mut *world,
                markers: &input.markers,
                jet_markers: &input.jet_markers,
                tail: tail_words,
                events: &mut out.events,
            };
            let owned = match control_routine(&mut pieces) {
                Ok(f) => f,
                Err(_) => return Outcome::Unported(ENTRY_REFUSED),
            };
            *force = queued.force;
            *torque = queued.torque;
            *flags = (*flags & !object_flag::MASK) | owned;
            // A held plane calls no physics entry (`0x38b36`).
            out.physics = !(words.kind == Type::Plane && state.flags & plane::HELD != 0);
            for (p, r) in state.points.iter_mut().zip(&records) {
                p.take(r);
            }
            // `0x39a01`: the common tail.
            tail::material_effects(&records, phys, pose.velocity, tail_words, &mut out.events);
            if !tail::suspension(state, pose, Some(phys), tail_words, &*world, &mut out.events) {
                tail::crash(pose, saved, &records, tail_words, &mut out.events);
            }
            tail::counters(state, &records);
            note_rest(*handle, &records, pose);
            // `0x39a49`.
            if *flags & object_flag::REST != 0 {
                state.rest_ticks = REST_TICKS;
            }
            if *flags & NO_CEILING == 0 && matches!(words.kind, Type::Plane | Type::Flying) {
                ceiling(pose, input.control.power[0], world.vehicle_limits());
            }
        }
        _ => {
            // `0x39b9c`: no `phys`, or at rest.
            if state.rest_ticks > 0 {
                tail::coast(state, pose);
                tail::suspension(state, pose, phys, tail_words, &*world, &mut out.events);
            }
        }
    }
    // `0x39bb6`: the riders take the globals' falling damage when the
    // vehicle falls faster than the terminal velocity (`fchs; fcomp`,
    // ordered); the host gives it to each child.
    if words.flags & def_flag::KILLS_RIDERS != 0
        && tail_words.rider_damage
        && -ld(tail_words.terminal_velocity) > ld(pose.velocity[2])
    {
        out.events.push(StepEvent::RiderDamage);
    }
    end(state, words, tail_words, phys, (&*pose, angle, input.control.power[0]), &mut out);
    Outcome::Ran(out)
}

/// `0x39a7a..0x39b1b` (**E**): the structure's vehicle floor and ceiling
/// (`limits`, 0 for none) spring the vertical velocity back, scaled by
/// the driver's power.
fn ceiling(pose: &mut Pose, power: f32, limits: (f32, f32)) {
    let (floor, ceiling) = limits;
    let (z, vz) = (ld(pose.position[2]), ld(pose.velocity[2]));
    if ld(floor) != 0.0 && z < ld(floor) {
        let push = (ld(floor) - z) * CEILING_SPRING - vz * CEILING_DAMPING;
        pose.velocity[2] = st(push * ld(power) + vz);
    }
    let (z, vz) = (ld(pose.position[2]), ld(pose.velocity[2]));
    if ld(ceiling) != 0.0 && z > ld(ceiling) {
        let push = (z - ld(ceiling)) * CEILING_SPRING + vz * CEILING_DAMPING;
        pose.velocity[2] = st(vz - push * ld(power));
    }
}

/// `0x39c64..0x39cf4` (**E**): the animation update (`0x41b40`, when the
/// definition names a graph) and the blur bit, which follows whether the
/// speed is at least the blur speed; a change turns the `~blur`
/// permutation on or off (`0x8af00`). With a graph the step hands the host
/// the words Halo 1's vehicle pose reads ([`pose`]) before the update.
fn end(state: &mut VehicleState, words: &Vehicle, tail_words: &TailWords, phys: Option<&Phys>, motion: (&Pose, f32, f32), out: &mut Tail) {
    if tail_words.graph {
        out.events.push(pose(state, words, tail_words, phys, motion));
        out.events.push(StepEvent::Animate);
    }
    let blur = ld(state.speed).abs() >= ld(words.blur_speed);
    if blur != (state.flags & vehicle_flag::BLUR != 0) {
        out.events.push(StepEvent::Blur { on: blur });
        if blur {
            state.flags |= vehicle_flag::BLUR;
        } else {
            state.flags &= !vehicle_flag::BLUR;
        }
    }
}

/// The words Halo 1's vehicle pose `0x36500` (**E**) weighs the graph's
/// vehicle slots and suspension by, as [`StepEvent::Pose`] for the
/// vehicle's graph:
///
/// | `0x36500` | Reads | `Pose` |
/// |---|---|---|
/// | slot 0 steering (`0x36587`, the screen `0xa39b0`) | the turn `+0x434` | `steering` |
/// | slot 2 throttle (`0x3664d`) | the speed `+0x42c` over `vehi +0x2f8` or `+0x2fc` | `speed`, times 30 (a second's) |
/// | slot 5 ground speed (`0x3678e`) | the travel `+0x438` over `vehi +0x310` (0 when that is not above 0) | `thrust` and `brake` |
/// | none (the tread exports) | the treads' travel `+0x43c`, `+0x440` | `treads` |
/// | none (the slide exports) | the slide `+0x430` | `slide`, times 30 |
/// | none (export sources 33, 34) | the hover word `+0x444`, the flight word `+0x448` | `hover`, `flight` |
/// | none (export source 1) | the speed `+0x42c` over the larger speed limit, 0 to 1 | `engine`, gear 0 |
/// | suspension entry `i` (`0x367f0`) | the byte `+0x44c + i`, `ff` full | `suspension` |
///
/// Slot 1 (roll) and slot 3 (velocity) are worked out from the body's
/// velocity, as Halo 2's `f0760` does from the host's; slot 4 (braking)
/// is not read. Halo 2's sixth channel (`ground_speed_rear`, the brake
/// word: the back wheels' travel, body `+364`) has no Halo 1 slot; Halo
/// 1's wheels share one travel, so `brake` is the front's, and a Halo 2
/// graph's back wheels turn with its front ones. The treads' travel goes
/// to Halo 2's tread words (`+368`, `+36c`) its tread exports read. Halo
/// 2 divides by the definition's `+20c`: the converter's copies of Halo
/// 1's divisors for a converted vehicle; for a made one its own wheel
/// circumference, which the made entry's words carry so the travel wraps
/// on it (`h1_contract::physics::entry::from_halo2_points`; the
/// converter's are `h1_objects::rebuild::VEHI_POSE_WORDS`;
/// docs/games/h1/physics.md, "Outputs to animation and effects").
///
/// The suspension bytes follow the converted graph's suspension block,
/// which keeps Halo 1's entries in order but those with no animation
/// (`h1_assets::models::jmad`'s `vehicle_plan`) or whose mass point is
/// not a powered one (no marker to name; the converter refuses such a
/// vehicle). An entry whose animation index passes the graph's count is
/// dropped there too; the step cannot see the count and keeps it (**S**:
/// no retail Halo 1 graph has one).
/// A made entry's suspension animations are its own Halo 2 graph's, one
/// per entry in order, so the bytes land where Halo 2's `f6670` keeps
/// them.
/// Ticks a second: Halo 1's speed is a tick's, Halo 2's a second's.
const TICKS: f32 = 30.0;
/// Halo 1's vehicles have no gears: they drive in one, Halo 2's first.
const ONE_GEAR: u8 = 0;

/// [`end`]'s pose words (the table above). A hover vehicle keeps no speed or turn of Halo 1's own (its routine
/// pushes the velocity itself, `0x38130`, and Halo 1's hover functions
/// read the velocity, export sources 14 to 19), so its words are the
/// body's: `speed` and `slide` its velocity along its forward and its left
/// a second (Halo 2 moves `+354` and `+358` toward the throttle times
/// the speed limits, `0xeed90` through `0x2054b0`: the speed a hover
/// pushes toward), `steering` the head's turn angle within the turn
/// limits (none when both are 0). Halo 2's hover update writes no thrust
/// (`+374`, the flier's, `f5b85`): `flight` stays Halo 1's flight word,
/// which no hover routine moves.
fn pose(state: &VehicleState, words: &Vehicle, tail_words: &TailWords, phys: Option<&Phys>, motion: (&Pose, f32, f32)) -> StepEvent {
    let (body, angle, power) = motion;
    let (steering, speed, slide) = if words.kind == Type::Hover {
        let v = body.velocity.map(ld);
        let dot = |a: [f32; 3]| (v[0] * ld(a[0]) + v[1] * ld(a[1])) + v[2] * ld(a[2]);
        let left = cross(body.up, body.forward);
        let (low, high) = (ld(words.maximum_right_turn) * ld(DEGREES), ld(words.maximum_left_turn) * ld(DEGREES));
        let a = ld(angle);
        let turn = if low == 0.0 && high == 0.0 { a } else { a.clamp(low.min(high), high.max(low)) };
        (st(turn), st(dot(body.forward) * ld(TICKS)), st(dot(left) * ld(TICKS)))
    } else {
        (state.turn, state.speed * TICKS, state.slide * TICKS)
    };
    let kept = |s: &&Suspension| {
        s.animation >= 0
            && usize::try_from(s.point)
                .ok()
                .and_then(|i| phys?.points.get(i))
                .is_some_and(|m| m.powered >= 0)
    };
    let suspension = tail_words
        .suspension
        .iter()
        .zip(state.suspension)
        .filter(|(s, _)| kept(s))
        .map(|(_, level)| level)
        .collect();
    let [wheels, left, right] = state.travel;
    // The engine: Halo 1 has none of its own; its engine sound follows the
    // speed absolute (export source 1, `0x35a70`), the speed over the
    // larger speed limit, 0 to 1.
    let top = ld(words.maximum_forward_speed).abs().max(ld(words.maximum_reverse_speed).abs());
    let engine = if top > 0.0 { st((ld(state.speed).abs() / top).clamp(0.0, 1.0)) } else { 0.0 };
    // The flight word as Halo 2's flier thrust (`+374`): Halo 1's turn word
    // `+0x448` follows the spin and freezes while the vehicle is at rest (the
    // type control does not run), where Halo 2's flier writes its thrust by
    // the driver's seat power (`0xf51cf`): times the driver's power, so an
    // empty flier's is 0.
    let flight = if words.kind == Type::Flying { st(ld(state.flight) * ld(power)) } else { state.flight };
    StepEvent::Pose {
        steering,
        speed,
        slide,
        thrust: wheels,
        brake: wheels,
        treads: [left, right],
        hover: state.hover,
        flight,
        engine,
        gear: ONE_GEAR,
        suspension,
    }
}
