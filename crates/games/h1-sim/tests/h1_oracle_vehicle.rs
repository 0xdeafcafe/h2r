//! Oracle level 3 (docs/games/h1/physics.md, "Oracle"; slice 8): the
//! vehicle update `0x39450`, Halo 1's against the port, tick by tick and
//! bit for bit. Ignored, disc-only (`H1_ISO`).
//!
//! `cargo xtask test -p h1-sim --disc -E 'test(h1_oracle_vehicle)'`
//!
//! The interpreter runs the whole update, its common tail included, with
//! the game's services the port hands the host as events answered
//! ([`oracle::TAIL`]: the sounds, damage, effects, blur and animation) and
//! the globals it reads zeroed; the port reads the same globals
//! ([`oracle::tags::tail`]). The tail's own words are
//! `tests/h1_oracle_vehicle_tail.rs`'s.
//!
//! | Case | Compares |
//! |---|---|
//! | turret, warthog | `h1_sim::vehicle::step` against the update: the pose (object `+0x0c..+0x48`), the flag bits `0x81b90` owns (`+0x04`) and the vehicle words `+0x424..+0x444`; the warthog through its wheeled control `0x391c0` (slice 9): at rest, full throttle, braking, turning both ways, righted |
//! | warthog, scorpion | `h1_sim::vehicle::head` against the head of the update, the port re-seeded from the interpreter's object each tick: the speed, slide and turn, and the crouch and brake bits |

// Each case binary uses part of the rig.
#[allow(dead_code)]
mod oracle;

use h1_sim::physics::integrate::object_flag;
use h1_sim::physics;
use h1_sim::state::{Body, H1Object, VehicleState, vehicle_flag};
use h1_sim::vehicle::{self, Control, Input, Outcome};
use oracle::rig::{self, say};
use oracle::world::Plane;
use oracle::{OBJECT, Pose, Scene, tags};

const TICK_CONTROL: u16 = 0x027f;
/// Object words: the flags, the unit control bits, the facing, the
/// throttle, the driver's and gunner's power, the vehicle words.
const FLAGS: u32 = 0x04;
const UNIT_CONTROL: u32 = 0x1b8;
const FACING: u32 = 0x1d4;
const THROTTLE: u32 = 0x228;
const POWER: u32 = 0x2e8;
const VEHICLE: u32 = 0x424;
const VEHICLE_LEN: usize = 0x20;

fn port_pose(p: &Pose) -> physics::Pose {
    physics::Pose { position: p.position, velocity: p.velocity, forward: p.forward, up: p.up, angular: p.angular }
}

fn pose_bits(p: &physics::Pose) -> Vec<u32> {
    [p.position, p.velocity, p.forward, p.up, p.angular].iter().flatten().map(|f| f.to_bits()).collect()
}

fn first_difference(oracle: &[u32], port: &[u32]) -> Option<(usize, u32, u32)> {
    oracle.iter().zip(port).enumerate().find(|(_, (a, b))| a != b).map(|(i, (a, b))| (4 * i, *a, *b))
}

fn fail(tag: &str, tick: usize, what: &str, at: usize, a: u32, b: u32) -> ! {
    panic!(
        "{tag}: tick {tick}: {what} differs first at +{at:#x}: oracle {a:#010x} ({}), port {b:#010x} ({})",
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

/// The port's vehicle state from the interpreter's object words.
fn vehicle_from(b: &[u8], points: usize) -> VehicleState {
    let f = |at: usize| f32::from_le_bytes(b[at..at + 4].try_into().unwrap());
    VehicleState {
        flags: u16::from_le_bytes([b[0], b[1]]),
        rest_ticks: i16::from_le_bytes([b[2], b[3]]),
        air_ticks: b[4],
        flip_kind: b[5],
        flip_ticks: b[6],
        ground_ticks: b[7],
        speed: f(8),
        slide: f(12),
        turn: f(16),
        travel: [f(20), f(24), f(28)],
        ..VehicleState::at_rest(points)
    }
}

/// The driver's control on a tick, written to the object as the unit
/// leaves it and handed to the port.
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

fn read_vehicle(scene: &mut Scene) -> Vec<u8> {
    let mut b = vec![0u8; VEHICLE_LEN];
    scene.machine.mem.read_into(OBJECT + VEHICLE, &mut b);
    b
}

fn upright(height: f32) -> Pose {
    Pose { position: [1.5, -0.75, height], velocity: [0.0; 3], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], angular: [0.0; 3] }
}

/// A full update case: `tag` on `map` from `start` with the vehicle words
/// `seed`, `ticks` ticks of `control`.
fn full(map: &str, tag: &str, start: Pose, seed: impl Fn(&mut VehicleState), ticks: usize, control: impl Fn(usize) -> Control) {
    let Some(image) = rig::image() else { return };
    let m = tags::open_map(image, map);
    let phys = tags::phys(&m, tag);
    let words = tags::vehicle(&m, tag);
    let materials = tags::materials(&m);
    let falling = [0u8; oracle::FALLING_LEN];
    let tail_words = tags::tail(&m, tag, &falling);
    let mut scene = Scene::new(image, &m, tag, start, Plane::ground(0.0), TICK_CONTROL);
    let mut world = h1_sim::world::Plane::ground(0.0);

    let mut state = VehicleState::at_rest(phys.points.len());
    seed(&mut state);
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
            panic!("{tag}: tick {tick}: 0x39450 on the interpreter: {e}");
        }
        let input = Input { control: c, ..Input::default() };
        let tail = match vehicle::step(&mut object, &words, &tail_words, Some(&phys), &materials, &input, &mut world) {
            Outcome::Ran(t) => t,
            Outcome::Unported(why) => panic!("{tag}: tick {tick}: the port: {why}"),
        };

        let oracle_pose = pose_bits(&port_pose(&scene.pose()));
        if let Some((at, a, b)) = first_difference(&oracle_pose, &pose_bits(object.pose.as_ref().unwrap())) {
            fail(tag, tick, "the pose (position, velocity, forward, up, angular)", at, a, b);
        }
        let flags = scene.machine.mem.u32(OBJECT + FLAGS) & object_flag::MASK;
        assert_eq!(flags, object.flags & object_flag::MASK, "{tag}: tick {tick}: the object flags (+0x04)");
        let Body::Vehicle(v) = &object.body else { unreachable!() };
        let oracle_words = read_vehicle(&mut scene);
        assert_eq!(oracle_words, vehicle_bytes(v), "{tag}: tick {tick}: the vehicle words +0x424..+0x444");
        rests += usize::from(flags & object_flag::REST != 0);
        if tick % 20 == 0 || tick + 1 == ticks {
            let p = object.pose.unwrap();
            say(format!(
                "{tag} tick {tick:3}: pos {:?} vel {:?} up {:?} flags {flags:#x} physics {} events {}",
                p.position,
                p.velocity,
                p.up,
                tail.physics,
                tail.events.len()
            ));
        }
    }
    let answered: Vec<String> = scene.machine.answered.iter().map(|(a, n)| format!("{a:#x} x{n}")).collect();
    say(format!(
        "{map} {tag}: 0x39450 matches bit for bit over {ticks} ticks (at rest on {rests}); answered {}",
        answered.join(", ")
    ));
}

/// A head case: `ticks` ticks of the whole update on the interpreter (its
/// type control included), the port's head on the interpreter's state and
/// pose before each.
fn head_only(map: &str, tag: &str, start: Pose, ticks: usize, control: impl Fn(usize) -> Control) {
    let Some(image) = rig::image() else { return };
    let m = tags::open_map(image, map);
    let words = tags::vehicle(&m, tag);
    let mut scene = Scene::new(image, &m, tag, start, Plane::ground(0.0), TICK_CONTROL);
    let owned = vehicle_flag::CROUCH | vehicle_flag::BRAKE;
    for tick in 0..ticks {
        let c = control(tick);
        write_control(&mut scene, &c);
        let mut state = vehicle_from(&read_vehicle(&mut scene), 0);
        let mut pose = port_pose(&scene.pose());
        let mut flags = scene.machine.mem.u32(OBJECT + FLAGS);
        let angle = vehicle::head(&mut state, &words, &mut pose, &mut flags, &c);
        if let Err(e) = scene.update() {
            panic!("{tag}: tick {tick}: 0x39450 on the interpreter: {e}");
        }
        let oracle = vehicle_from(&read_vehicle(&mut scene), 0);
        for (what, a, b) in [("speed", oracle.speed, state.speed), ("slide", oracle.slide, state.slide), ("turn", oracle.turn, state.turn)] {
            if a.to_bits() != b.to_bits() {
                fail(tag, tick, what, 0, a.to_bits(), b.to_bits());
            }
        }
        assert_eq!(oracle.flags & owned, state.flags & owned, "{tag}: tick {tick}: the crouch and brake bits");
        if tick % 20 == 0 || tick + 1 == ticks {
            say(format!(
                "{tag} tick {tick:3}: speed {} slide {} turn {} angle {} ({})",
                state.speed,
                state.slide,
                state.turn,
                angle,
                angle.to_degrees()
            ));
        }
    }
    say(format!("{map} {tag}: the head of 0x39450 matches bit for bit over {ticks} ticks"));
}

const TURRET: &str = "vehicles\\c gun turret\\c gun turret";
const WARTHOG: &str = "vehicles\\warthog\\warthog";
const SCORPION: &str = "vehicles\\scorpion\\scorpion";

/// The driver faces `degrees` left of +x, level.
fn facing(degrees: f32) -> [f32; 3] {
    let r = degrees.to_radians();
    [r.cos(), r.sin(), 0.0]
}

/// The turret dropped from 2 units: it falls, lands and comes to rest; the
/// rest timer is set and the at-rest path runs.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_vehicle_turret_drops_and_rests() {
    full("b40", TURRET, upright(2.0), |_| {}, 150, |tick| Control {
        facing: facing(if tick < 40 { 30.0 } else { -60.0 }),
        crouch: tick % 25 == 0,
        ..Control::default()
    });
}

/// A turret on its side, being righted (flip kind 2): the head sets the
/// angular velocity about its forward for up to 30 ticks.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_vehicle_turret_is_righted() {
    let side = Pose { up: [0.0, -1.0, 0.0], ..upright(1.0) };
    full(
        "b40",
        TURRET,
        side,
        |v| {
            v.flags = vehicle_flag::FLIPPING;
            v.flip_kind = 2;
        },
        60,
        |_| Control { facing: facing(0.0), ..Control::default() },
    );
}

/// The warthog's head: throttle up, steer both ways, brake (jump), throttle
/// against the speed, reverse.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_vehicle_warthog_head() {
    head_only("b40", WARTHOG, upright(0.4), 150, |tick| {
        let (throttle, degrees, jump) = match tick {
            0..=29 => ([1.0, 0.0], 20.0, false),
            30..=59 => ([1.0, 0.5], -45.0, false),
            60..=74 => ([0.0, 0.0], 0.0, true),
            75..=99 => ([-1.0, -0.25], 170.0, false),
            _ => ([-0.5, 0.0], -120.0, false),
        };
        Control { throttle, facing: facing(degrees), jump, crouch: tick % 30 == 0, ..Control::default() }
    });
}

/// The scorpion's head: the tread turn (by the speed words, `2 / pi` of the
/// angle) while moving, toward 0 at rest.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_vehicle_scorpion_head() {
    head_only("b40", SCORPION, upright(1.0), 120, |tick| {
        let (throttle, degrees) = match tick {
            0..=39 => ([1.0, 0.0], 60.0),
            40..=79 => ([0.5, 0.0], -100.0),
            _ => ([0.0, 0.0], 10.0),
        };
        Control { throttle, facing: facing(degrees), ..Control::default() }
    });
}

/// The warthog dropped from 1 unit with no input: it lands on its wheels
/// and settles; the travel stays where the speed left it (0).
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_vehicle_warthog_rests() {
    full("b40", WARTHOG, upright(1.0), |_| {}, 150, |_| Control { facing: facing(0.0), ..Control::default() });
}

/// Full throttle straight ahead: the speed ramps to the top speed by the
/// acceleration and the two powered points drive the warthog along +x;
/// the travel wraps at the wheel circumference.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_vehicle_warthog_full_throttle() {
    full("b40", WARTHOG, upright(1.0), |_| {}, 240, |_| Control {
        throttle: [1.0, 0.0],
        facing: facing(0.0),
        ..Control::default()
    });
}

/// Full throttle, then the brake (jump) ramps the speed to 0 by the
/// deceleration, then throttle against the speed (reverse, the brake by
/// the definition's flag bit 4), then coasting.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_vehicle_warthog_brakes() {
    full("b40", WARTHOG, upright(1.0), |_| {}, 240, |tick| {
        let (throttle, jump) = match tick {
            0..=89 => (1.0, false),
            90..=149 => (0.0, true),
            150..=179 => (-1.0, false),
            _ => (0.0, false),
        };
        Control { throttle: [throttle, 0.0], facing: facing(0.0), jump, ..Control::default() }
    });
}

/// Driving while the facing swings left, then right, then behind: the
/// turn ramps within the turn limits and both powered points steer, the
/// second the other way (the turning circle).
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_vehicle_warthog_turns() {
    full("b40", WARTHOG, upright(1.0), |_| {}, 240, |tick| {
        let degrees = match tick {
            0..=29 => 0.0,
            30..=109 => 45.0,
            110..=189 => -70.0,
            _ => 170.0,
        };
        Control { throttle: [1.0, 0.0], facing: facing(degrees), ..Control::default() }
    });
}

/// A warthog on its side being righted (flip kind 1: about its forward,
/// with the lean), then landing on its wheels.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_vehicle_warthog_is_righted() {
    let side = Pose { up: [0.0, 1.0, 0.0], ..upright(1.0) };
    full(
        "b40",
        WARTHOG,
        side,
        |v| {
            v.flags = vehicle_flag::FLIPPING;
            v.flip_kind = 1;
        },
        120,
        |_| Control { facing: facing(0.0), ..Control::default() },
    );
}
