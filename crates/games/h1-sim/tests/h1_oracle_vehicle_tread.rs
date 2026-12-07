//! Oracle level 3 for the tread type (docs/games/h1/physics.md, "Oracle";
//! slice 10): the scorpion through the whole vehicle update `0x39450` and
//! its tread control `0x392e0`, Halo 1's against `h1_sim::vehicle::step`,
//! tick by tick and bit for bit. Ignored, disc-only (`H1_ISO`).
//!
//! `cargo xtask test -p h1-sim --disc -E 'test(h1_oracle_vehicle_scorpion)'`
//!
//! The interpreter runs the update, its common tail included, with the
//! game's services answered ([`oracle::TAIL`]) and the globals it reads
//! zeroed; the port reads the same globals ([`oracle::tags::tail`]).
//! Each tick compares the pose (`+0x0c..+0x48`), the flag bits `0x81b90`
//! owns (`+0x04`) and the vehicle words `+0x424..+0x444`, the two treads'
//! travel (`+0x43c`, `+0x440`) among them.

// Each case binary uses part of the rig.
#[allow(dead_code)]
mod oracle;

use h1_sim::physics;
use h1_sim::physics::integrate::object_flag;
use h1_sim::state::{Body, H1Object, VehicleState};
use h1_sim::vehicle::{self, Control, Input, Outcome};
use oracle::rig::{self, say};
use oracle::world::Plane;
use oracle::{OBJECT, Pose, Scene, tags};

const TICK_CONTROL: u16 = 0x027f;
const SCORPION: &str = "vehicles\\scorpion\\scorpion";
/// Object words: the flags, the unit control bits, the facing, the
/// throttle, the driver's and gunner's power, the vehicle words.
const FLAGS: u32 = 0x04;
const UNIT_CONTROL: u32 = 0x1b8;
const FACING: u32 = 0x1d4;
const THROTTLE: u32 = 0x228;
const POWER: u32 = 0x2e8;
const VEHICLE: u32 = 0x424;
const VEHICLE_LEN: usize = 0x20;
/// A slope rising along +x: the normal `(-0.28, 0, 0.96)` (about 16
/// degrees), through the origin.
const SLOPE: [f32; 3] = [-0.28, 0.0, 0.96];

fn port_pose(p: &Pose) -> physics::Pose {
    physics::Pose { position: p.position, velocity: p.velocity, forward: p.forward, up: p.up, angular: p.angular }
}

fn pose_bits(p: &physics::Pose) -> Vec<u32> {
    [p.position, p.velocity, p.forward, p.up, p.angular].iter().flatten().map(|f| f.to_bits()).collect()
}

fn fail(tick: usize, what: &str, at: usize, a: u32, b: u32) -> ! {
    panic!(
        "scorpion: tick {tick}: {what} differs first at +{at:#x}: oracle {a:#010x} ({}), port {b:#010x} ({})",
        f32::from_bits(a),
        f32::from_bits(b)
    )
}

/// The vehicle words `+0x424..+0x444` as the port holds them.
fn vehicle_bytes(v: &VehicleState) -> Vec<u8> {
    let mut b = Vec::with_capacity(VEHICLE_LEN);
    b.extend(v.flags.to_le_bytes());
    b.extend(v.rest_ticks.to_le_bytes());
    b.extend([v.air_ticks, v.flip_kind, v.flip_ticks, v.ground_ticks]);
    for f in [v.speed, v.slide, v.turn, v.travel[0], v.travel[1], v.travel[2]] {
        b.extend(f.to_bits().to_le_bytes());
    }
    b
}

/// The driver's control, written to the object as the unit leaves it.
fn write_control(scene: &mut Scene, c: &Control) {
    let bits = u32::from(c.crouch) | u32::from(c.jump) << 1;
    scene.machine.mem.put_u32(OBJECT + UNIT_CONTROL, bits);
    for (i, v) in c.facing.iter().enumerate() {
        scene.set_f32(FACING + 4 * i as u32, *v);
    }
    for (i, v) in c.throttle.iter().enumerate() {
        scene.set_f32(THROTTLE + 4 * i as u32, *v);
    }
    for (i, v) in c.power.iter().enumerate() {
        scene.set_f32(POWER + 4 * i as u32, *v);
    }
}

/// The driver faces `degrees` left of +x, level.
fn facing(degrees: f32) -> [f32; 3] {
    let r = degrees.to_radians();
    [r.cos(), r.sin(), 0.0]
}

fn upright(height: f32) -> Pose {
    Pose { position: [1.5, -0.75, height], velocity: [0.0; 3], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], angular: [0.0; 3] }
}

fn driver(throttle: f32, degrees: f32, jump: bool) -> Control {
    Control { throttle: [throttle, 0.0], facing: facing(degrees), jump, ..Control::default() }
}

/// The scorpion on b40 from `start` on the plane through the origin with
/// the normal `normal`, `ticks` ticks of `control`.
fn scorpion(start: Pose, normal: [f32; 3], ticks: usize, control: impl Fn(usize) -> Control) {
    let Some(image) = rig::image() else { return };
    let m = tags::open_map(image, "b40");
    let phys = tags::phys(&m, SCORPION);
    let words = tags::vehicle(&m, SCORPION);
    let materials = tags::materials(&m);
    let falling = [0u8; oracle::FALLING_LEN];
    let tail_words = tags::tail(&m, SCORPION, &falling);
    let mut scene = Scene::new(image, &m, SCORPION, start, Plane { n: normal, d: 0.0 }, TICK_CONTROL);
    let mut world = h1_sim::world::Plane::ground(0.0);
    world.normal = normal;

    let state = VehicleState::at_rest(phys.points.len());
    scene.machine.mem.put(OBJECT + VEHICLE, &vehicle_bytes(&state));
    let mut object = H1Object {
        handle: oracle::HANDLE,
        entry: 0,
        force: [0.0; 3],
        torque: [0.0; 3],
        flags: 0,
        pose: Some(port_pose(&start)),
        body: Body::Vehicle(state),
    };
    let mut rests = 0;
    for tick in 0..ticks {
        let c = control(tick);
        write_control(&mut scene, &c);
        if let Err(e) = scene.update() {
            panic!("scorpion: tick {tick}: 0x39450 on the interpreter: {e}");
        }
        let input = Input { control: c, ..Input::default() };
        let tail = match vehicle::step(&mut object, &words, &tail_words, Some(&phys), &materials, &input, &mut world) {
            Outcome::Ran(t) => t,
            Outcome::Unported(why) => panic!("scorpion: tick {tick}: the port: {why}"),
        };

        let oracle_pose = pose_bits(&port_pose(&scene.pose()));
        let port = pose_bits(object.pose.as_ref().unwrap());
        if let Some((i, (a, b))) = oracle_pose.iter().zip(&port).enumerate().find(|(_, (a, b))| a != b) {
            fail(tick, "the pose (position, velocity, forward, up, angular)", 4 * i, *a, *b);
        }
        let flags = scene.machine.mem.u32(OBJECT + FLAGS) & object_flag::MASK;
        assert_eq!(flags, object.flags & object_flag::MASK, "scorpion: tick {tick}: the object flags (+0x04)");
        let Body::Vehicle(v) = &object.body else { unreachable!() };
        let mut words_now = vec![0u8; VEHICLE_LEN];
        scene.machine.mem.read_into(OBJECT + VEHICLE, &mut words_now);
        assert_eq!(words_now, vehicle_bytes(v), "scorpion: tick {tick}: the vehicle words +0x424..+0x444");
        rests += usize::from(flags & object_flag::REST != 0);
        if tick % 20 == 0 || tick + 1 == ticks {
            let p = object.pose.unwrap();
            say(format!(
                "scorpion tick {tick:3}: pos {:?} vel {:?} fwd {:?} ang {:?} speed {} turn {} travel {:?} flags {flags:#x} events {}",
                p.position,
                p.velocity,
                p.forward,
                p.angular,
                v.speed,
                v.turn,
                v.travel,
                tail.events.len()
            ));
        }
    }
    let answered: Vec<String> = scene.machine.answered.iter().map(|(a, n)| format!("{a:#x} x{n}")).collect();
    say(format!(
        "b40 scorpion: 0x39450 with 0x392e0 matches bit for bit over {ticks} ticks (at rest on {rests}); answered {}",
        answered.join(", ")
    ));
}

const LEVEL: [f32; 3] = [0.0, 0.0, 1.0];

/// Dropped level from 1 unit with no input: it lands on its treads and
/// settles; the speed, turn and travel stay 0.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_vehicle_scorpion_rests() {
    scorpion(upright(1.0), LEVEL, 150, |_| driver(0.0, 0.0, false));
}

/// Full throttle straight ahead: the speed ramps to the top speed by the
/// acceleration, both treads run at it and drive the scorpion along +x;
/// each tread's travel wraps at the wheel circumference.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_vehicle_scorpion_full_throttle() {
    scorpion(upright(1.0), LEVEL, 240, |_| driver(1.0, 0.0, false));
}

/// A touch of throttle with the driver facing behind on the left, then on
/// the right: the turn ramps past the speed at twice the rate, the treads
/// run opposite ways and the scorpion turns nearly in place; then no
/// throttle, the speed reaches 0 and the turn follows it to 0.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_vehicle_scorpion_turns_in_place() {
    scorpion(upright(1.0), LEVEL, 240, |tick| match tick {
        0..=89 => driver(0.05, 120.0, false),
        90..=179 => driver(0.05, -150.0, false),
        _ => driver(0.0, 0.0, false),
    });
}

/// Full throttle, then the brake (jump) ramps the speed to 0 by the
/// deceleration, then reverse (braking first when the definition's flag
/// bit 4 is set and it still moves forward), then coasting.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_vehicle_scorpion_brakes() {
    scorpion(upright(1.0), LEVEL, 240, |tick| match tick {
        0..=89 => driver(1.0, 20.0, false),
        90..=149 => driver(0.0, 20.0, true),
        150..=179 => driver(-1.0, 0.0, false),
        _ => driver(0.0, 0.0, false),
    });
}

/// On a slope of about 16 degrees, set on it facing up it: held still,
/// then full throttle up the slope, then the brake.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_vehicle_scorpion_climbs_a_slope() {
    let on_slope = Pose { forward: [SLOPE[2], 0.0, -SLOPE[0]], up: SLOPE, ..upright(1.5) };
    scorpion(on_slope, SLOPE, 240, |tick| match tick {
        0..=59 => driver(0.0, 0.0, false),
        60..=179 => driver(1.0, 0.0, false),
        _ => driver(0.0, 0.0, true),
    });
}
