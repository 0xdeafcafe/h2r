//! Oracle level 3 for the hover type (docs/games/h1/physics.md, "Oracle";
//! slice 11): the ghost through the whole vehicle update `0x39450` and its
//! hover control `0x37ff0`, Halo 1's against `h1_sim::vehicle::step`, tick
//! by tick and bit for bit. Ignored, disc-only (`H1_ISO`).
//!
//! `cargo xtask test -p h1-sim --disc -E 'test(h1_oracle_vehicle_ghost)'`
//!
//! The interpreter runs the update, its common tail and thrusters
//! included, with the game's services answered (`oracle::TAIL`: no
//! markers, so no thruster effect) and the globals it reads zeroed; the
//! port reads the same globals (`oracle::tags::tail`). The object's location
//! (`+0x48`) is no leaf and no cluster, so the water depth `0x58020` answers
//! no water, as the analytic world does. Each tick compares the pose
//! (`+0x0c..+0x48`), the flag bits `0x81b90` owns (`+0x04`), the vehicle
//! words `+0x424..+0x438` and the hover word `+0x444`.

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
const GHOST: &str = "vehicles\\ghost\\ghost";
/// Object words: the flags, the location, the unit control bits, the
/// facing, the throttle, the driver's and gunner's power, the vehicle
/// words, the hover word.
const FLAGS: u32 = 0x04;
const LOCATION: u32 = 0x48;
const UNIT_CONTROL: u32 = 0x1b8;
const FACING: u32 = 0x1d4;
const THROTTLE: u32 = 0x228;
const POWER: u32 = 0x2e8;
const VEHICLE: u32 = 0x424;
const VEHICLE_LEN: usize = 0x14;
const HOVER: u32 = 0x444;

fn port_pose(p: &Pose) -> physics::Pose {
    physics::Pose { position: p.position, velocity: p.velocity, forward: p.forward, up: p.up, angular: p.angular }
}

fn pose_bits(p: &physics::Pose) -> Vec<u32> {
    [p.position, p.velocity, p.forward, p.up, p.angular].iter().flatten().map(|f| f.to_bits()).collect()
}

fn fail(tick: usize, what: &str, at: usize, a: u32, b: u32) -> ! {
    panic!(
        "ghost: tick {tick}: {what} differs first at +{at:#x}: oracle {a:#010x} ({}), port {b:#010x} ({})",
        f32::from_bits(a),
        f32::from_bits(b)
    )
}

/// The vehicle words `+0x424..+0x438` as the port holds them.
fn vehicle_bytes(v: &VehicleState) -> Vec<u8> {
    let mut b = Vec::with_capacity(VEHICLE_LEN);
    b.extend(v.flags.to_le_bytes());
    b.extend(v.rest_ticks.to_le_bytes());
    b.extend([v.air_ticks, v.flip_kind, v.flip_ticks, v.ground_ticks]);
    for f in [v.speed, v.slide, v.turn] {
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

/// One call of `0x39450` with the game's services answered, as
/// `Scene::update` runs it (the thrusters `0x36d20` run, finding no
/// markers).
fn update(scene: &mut Scene) -> Result<(), String> {
    scene.machine.mem.put_u32(oracle::cell::GAME_GLOBALS, oracle::GLOBALS);
    scene.machine.mem.put_u32(oracle::GLOBALS + 0x18c, oracle::GLOBALS_INNER);
    scene.machine.mem.put_u32(oracle::cell::STRUCTURE, oracle::STRUCTURE_BLOCK);
    scene.stubs = oracle::TAIL.to_vec();
    let r = scene.call(oracle::UPDATE, &[], &[(1, oracle::HANDLE)]).map(|_| ());
    scene.stubs.clear();
    r
}

/// The driver faces `degrees` left of +x, level.
fn facing(degrees: f32) -> [f32; 3] {
    let r = degrees.to_radians();
    [r.cos(), r.sin(), 0.0]
}

fn level(height: f32) -> Pose {
    Pose { position: [1.5, -0.75, height], velocity: [0.0; 3], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], angular: [0.0; 3] }
}

/// The ghost on b40 from `start` with the hover word `hover`, `ticks`
/// ticks of `control` (the driver at full power unless it says).
fn ghost(start: Pose, hover: f32, ticks: usize, control: impl Fn(usize) -> Control) {
    let Some(image) = rig::image() else { return };
    let m = tags::open_map(image, "b40");
    let phys = tags::phys(&m, GHOST);
    let words = tags::vehicle(&m, GHOST);
    let materials = tags::materials(&m);
    let falling = [0u8; oracle::FALLING_LEN];
    let tail_words = tags::tail(&m, GHOST, &falling);
    let mut scene = Scene::new(image, &m, GHOST, start, Plane::ground(0.0), TICK_CONTROL);
    let mut world = h1_sim::world::Plane::ground(0.0);
    // No leaf, no cluster: `0x58020` answers no water.
    scene.machine.mem.put_u32(OBJECT + LOCATION, u32::MAX);
    scene.machine.mem.put(OBJECT + LOCATION + 4, &u16::MAX.to_le_bytes());

    let state = VehicleState { hover, ..VehicleState::at_rest(phys.points.len()) };
    scene.machine.mem.put(OBJECT + VEHICLE, &vehicle_bytes(&state));
    scene.set_f32(HOVER, hover);
    let mut object = H1Object {
        handle: oracle::HANDLE,
        entry: 0,
        force: [0.0; 3],
        torque: [0.0; 3],
        flags: 0,
        pose: Some(port_pose(&start)),
        body: Body::Vehicle(state),
    };
    for tick in 0..ticks {
        let c = control(tick);
        write_control(&mut scene, &c);
        if let Err(e) = update(&mut scene) {
            panic!("ghost: tick {tick}: 0x39450 on the interpreter: {e}");
        }
        let input = Input { control: c, ..Input::default() };
        let tail = match vehicle::step(&mut object, &words, &tail_words, Some(&phys), &materials, &input, &mut world) {
            Outcome::Ran(t) => t,
            Outcome::Unported(why) => panic!("ghost: tick {tick}: the port: {why}"),
        };

        let oracle_pose = pose_bits(&port_pose(&scene.pose()));
        let port = pose_bits(object.pose.as_ref().unwrap());
        if let Some((i, (a, b))) = oracle_pose.iter().zip(&port).enumerate().find(|(_, (a, b))| a != b) {
            fail(tick, "the pose (position, velocity, forward, up, angular)", 4 * i, *a, *b);
        }
        let flags = scene.machine.mem.u32(OBJECT + FLAGS) & object_flag::MASK;
        assert_eq!(flags, object.flags & object_flag::MASK, "ghost: tick {tick}: the object flags (+0x04)");
        let Body::Vehicle(v) = &object.body else { unreachable!() };
        let mut words_now = vec![0u8; VEHICLE_LEN];
        scene.machine.mem.read_into(OBJECT + VEHICLE, &mut words_now);
        assert_eq!(words_now, vehicle_bytes(v), "ghost: tick {tick}: the vehicle words +0x424..+0x438");
        let h = scene.machine.mem.u32(OBJECT + HOVER);
        if h != v.hover.to_bits() {
            fail(tick, "the hover word +0x444", 0, h, v.hover.to_bits());
        }
        if tick % 20 == 0 || tick + 1 == ticks {
            let p = object.pose.unwrap();
            say(format!(
                "ghost tick {tick:3}: pos {:?} vel {:?} up {:?} ang {:?} hover {} flags {flags:#x} events {}",
                p.position,
                p.velocity,
                p.up,
                p.angular,
                v.hover,
                tail.events.len()
            ));
        }
    }
    let answered: Vec<String> = scene.machine.answered.iter().map(|(a, n)| format!("{a:#x} x{n}")).collect();
    say(format!("b40 ghost: 0x39450 with 0x37ff0 matches bit for bit over {ticks} ticks; answered {}", answered.join(", ")));
}

fn driver(throttle: [f32; 2], degrees: f32) -> Control {
    Control { throttle, facing: facing(degrees), power: [1.0, 0.0], ..Control::default() }
}

/// Dropped level from 0.8 with the hover word 0, no throttle: the word
/// rises as the antigravity rays hold and the ghost settles at its hover
/// height.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_vehicle_ghost_hovers_at_rest() {
    ghost(level(0.8), 0.0, 150, |_| driver([0.0; 2], 0.0));
}

/// Full throttle from rest, then the brake (jump) at speed, then coasting:
/// the drive, the air pitch while the word rises, the brake's lift.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_vehicle_ghost_full_throttle() {
    ghost(level(0.8), 0.0, 180, |tick| match tick {
        0..=119 => driver([1.0, 0.0], 0.0),
        120..=149 => Control { jump: true, ..driver([0.0; 2], 0.0) },
        _ => driver([0.0; 2], 0.0),
    });
}

/// Turning: facing left, then hard right past 45 degrees, at half throttle
/// (the yaw toward the angle, the small-angle half).
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_vehicle_ghost_turns() {
    ghost(level(0.8), 1.0, 150, |tick| match tick {
        0..=49 => driver([0.5, 0.0], 90.0),
        50..=99 => driver([0.5, 0.0], -120.0),
        _ => driver([0.5, 0.0], -2.0),
    });
}

/// Strafing left, then right with some throttle, then reversing.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_vehicle_ghost_strafes() {
    ghost(level(0.8), 1.0, 150, |tick| match tick {
        0..=49 => driver([0.0, 1.0], 0.0),
        50..=99 => driver([0.5, -1.0], 10.0),
        _ => driver([-1.0, 0.0], 0.0),
    });
}

/// Dropped upside down from 2 units: the control adds nothing (up's z at
/// most -0.2) and the hover word falls to 0.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_vehicle_ghost_dropped_upside_down() {
    let flipped = Pose { up: [0.0, 0.0, -1.0], ..level(2.0) };
    ghost(flipped, 0.5, 90, |_| driver([1.0, 0.5], 30.0));
}
