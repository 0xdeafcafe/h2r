//! Oracle level 3 for the flying types (docs/games/h1/physics.md, "Oracle";
//! slice 12): every disc vehicle of type 3 (the plane `0x38ac0`) and type 5
//! (`0x37f80`: the staged fighter `0x37ab0` for a `phys` radius of 0 or
//! less, the single fighter `0x37760` for a positive one) through the whole
//! vehicle update `0x39450`, Halo 1's against `h1_sim::vehicle::step`, tick
//! by tick and bit for bit. Ignored, disc-only (`H1_ISO`).
//!
//! `cargo xtask test -p h1-sim --disc -E 'test(h1_oracle_vehicle_flying)'`
//!
//! The interpreter runs the update with the callees the port leaves as
//! named gaps answered (`oracle::TAIL`, and the thrusters' effects
//! `oracle::EFFECTS`) and the globals it reads zeroed. The rig leaves the
//! vehicle with no driver, no gunner and no location; the case writes the
//! vehicle's actor (`+0x1a4`, which `0x3a580` reads when there is no
//! driver) for an AI pilot. Each tick compares the pose (`+0x0c..+0x48`),
//! the flag bits `0x81b90` owns (`+0x04`), the vehicle words
//! `+0x424..+0x438`, the hover word `+0x444` and the flight word `+0x448`.

// Each case binary uses part of the rig.
#[allow(dead_code)]
mod oracle;

use std::fs::File;

use h1_contract::physics::vehicle::Type;
use h1_map::H1Map;
use h1_sim::physics;
use h1_sim::physics::integrate::object_flag;
use h1_sim::state::{Body, H1Object, VehicleState};
use h1_sim::vehicle::{self, Control, Input, Outcome, plane};
use oracle::rig::{self, H1Image, say};
use oracle::world::Plane;
use oracle::{OBJECT, Pose, Scene, tags};

const TICK_CONTROL: u16 = 0x027f;
/// Object words: the flags, the unit control bits, the facing, the
/// throttle, the driver's and gunner's power, the vehicle words, the hover
/// word, the flight word.
const FLAGS: u32 = 0x04;
const UNIT_CONTROL: u32 = 0x1b8;
const FACING: u32 = 0x1d4;
const THROTTLE: u32 = 0x228;
const POWER: u32 = 0x2e8;
const VEHICLE: u32 = 0x424;
const VEHICLE_LEN: usize = 0x14;
const HOVER: u32 = 0x444;
const FLIGHT: u32 = 0x448;
/// An actor handle for an AI pilot: `0x3a580` only tests it against -1.
const AN_ACTOR: u32 = 0;

fn port_pose(p: &Pose) -> physics::Pose {
    physics::Pose { position: p.position, velocity: p.velocity, forward: p.forward, up: p.up, angular: p.angular }
}

fn pose_bits(p: &physics::Pose) -> Vec<u32> {
    [p.position, p.velocity, p.forward, p.up, p.angular].iter().flatten().map(|f| f.to_bits()).collect()
}

fn fail(name: &str, tick: usize, what: &str, at: usize, a: u32, b: u32) -> ! {
    panic!(
        "{name}: tick {tick}: {what} differs first at +{at:#x}: oracle {a:#010x} ({}), port {b:#010x} ({})",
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

/// The driver's control, written to the object as the unit leaves it, and
/// the vehicle's actor for an AI pilot.
fn write_control(scene: &mut Scene, c: &Control) {
    let bits = u32::from(c.crouch) | u32::from(c.jump) << 1;
    scene.machine.mem.put_u32(OBJECT + UNIT_CONTROL, bits);
    scene.machine.mem.put_u32(OBJECT + oracle::ACTOR, if c.ai { AN_ACTOR } else { u32::MAX });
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

/// One call of `0x39450` with the tail's callees and the thrusters
/// answered, as `Scene::update` runs it.
fn update(scene: &mut Scene) -> Result<(), String> {
    scene.machine.mem.put_u32(oracle::cell::GAME_GLOBALS, oracle::GLOBALS);
    scene.machine.mem.put_u32(oracle::GLOBALS + 0x18c, oracle::GLOBALS_INNER);
    scene.machine.mem.put_u32(oracle::cell::STRUCTURE, oracle::STRUCTURE_BLOCK);
    scene.stubs = oracle::TAIL.iter().copied().chain(oracle::EFFECTS).collect();
    let r = scene.call(oracle::UPDATE, &[], &[(1, oracle::HANDLE)]).map(|_| ());
    scene.stubs.clear();
    r
}

/// The disc map holding a `vehi` whose path ends in `\name`, `first`
/// tried first, and the tag's path.
fn find(image: &H1Image, first: &str, name: &str) -> (H1Map, String) {
    let tail = format!("\\{name}");
    let named = |m: &H1Map| {
        m.tags()
            .iter()
            .find(|t| t.group == tags::group(b"vehi") && !t.external && t.name.to_ascii_lowercase().ends_with(&tail))
            .map(|t| t.name.clone())
    };
    let m = tags::open_map(image, first);
    if let Some(path) = named(&m) {
        return (m, path);
    }
    let mut x = xiso::Xiso::open(File::open(&image.iso).unwrap()).unwrap();
    let disc = h1_map::disc::Disc::open(&mut x).unwrap();
    for e in &disc.maps {
        let stem = h1_map::disc::map_stem(e).to_string();
        let Ok(m) = disc.read_map(&mut x, &stem) else { continue };
        if let Some(path) = named(&m) {
            say(format!("{name}: found on {stem}, not {first}"));
            return (m, path);
        }
    }
    panic!("no vehi named {name} on the disc");
}

/// The driver faces `yaw` degrees left of +x and `pitch` degrees up.
fn facing(yaw: f32, pitch: f32) -> [f32; 3] {
    let (y, p) = (yaw.to_radians(), pitch.to_radians());
    [p.cos() * y.cos(), p.cos() * y.sin(), p.sin()]
}

fn level(height: f32) -> Pose {
    Pose { position: [1.5, -0.75, height], velocity: [0.0; 3], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], angular: [0.0; 3] }
}

/// A driver at full power.
fn driver(throttle: f32, yaw: f32, pitch: f32) -> Control {
    Control { throttle: [throttle, 0.0], facing: facing(yaw, pitch), power: [1.0, 0.0], ..Control::default() }
}

/// The vehicle `name` (on `first` or the first map that has it) from
/// `start` with the vehicle state `state` sets, `ticks` ticks of `control`.
fn fly(
    first: &str,
    name: &str,
    start: Pose,
    state: impl FnOnce(&mut VehicleState),
    ticks: usize,
    control: impl Fn(usize) -> Control,
) {
    let Some(image) = rig::image() else { return };
    let (m, path) = find(image, first, name);
    let phys = tags::phys(&m, &path);
    let words = tags::vehicle(&m, &path);
    assert!(matches!(words.kind, Type::Plane | Type::Flying), "{path}: type {:?}", words.kind);
    let materials = tags::materials(&m);
    let falling = [0u8; oracle::FALLING_LEN];
    let tail_words = tags::tail(&m, &path, &falling);
    let mut scene = Scene::new(image, &m, &path, start, Plane::ground(0.0), TICK_CONTROL);
    let mut world = h1_sim::world::Plane::ground(0.0);

    let mut v = VehicleState::at_rest(phys.points.len());
    state(&mut v);
    scene.machine.mem.put(OBJECT + VEHICLE, &vehicle_bytes(&v));
    scene.set_f32(HOVER, v.hover);
    scene.set_f32(FLIGHT, v.flight);
    let mut object = H1Object {
        handle: oracle::HANDLE,
        entry: 0,
        force: [0.0; 3],
        torque: [0.0; 3],
        flags: 0,
        pose: Some(port_pose(&start)),
        body: Body::Vehicle(v),
    };
    for tick in 0..ticks {
        let c = control(tick);
        write_control(&mut scene, &c);
        if let Err(e) = update(&mut scene) {
            let answered: Vec<String> = scene.machine.answered.iter().map(|(a, n)| format!("{a:#x} x{n}")).collect();
            panic!("{name}: tick {tick}: 0x39450 on the interpreter: {e}; answered {}", answered.join(", "));
        }
        let input = Input { control: c, ..Input::default() };
        let tail = match vehicle::step(&mut object, &words, &tail_words, Some(&phys), &materials, &input, &mut world) {
            Outcome::Ran(t) => t,
            Outcome::Unported(why) => panic!("{name}: tick {tick}: the port: {why}"),
        };

        let oracle_pose = pose_bits(&port_pose(&scene.pose()));
        let port = pose_bits(object.pose.as_ref().unwrap());
        if let Some((i, (a, b))) = oracle_pose.iter().zip(&port).enumerate().find(|(_, (a, b))| a != b) {
            fail(name, tick, "the pose (position, velocity, forward, up, angular)", 4 * i, *a, *b);
        }
        let flags = scene.machine.mem.u32(OBJECT + FLAGS) & object_flag::MASK;
        assert_eq!(flags, object.flags & object_flag::MASK, "{name}: tick {tick}: the object flags (+0x04)");
        let Body::Vehicle(v) = &object.body else { unreachable!() };
        let mut words_now = vec![0u8; VEHICLE_LEN];
        scene.machine.mem.read_into(OBJECT + VEHICLE, &mut words_now);
        assert_eq!(words_now, vehicle_bytes(v), "{name}: tick {tick}: the vehicle words +0x424..+0x438");
        for (at, what, port) in [(HOVER, "the hover word +0x444", v.hover), (FLIGHT, "the flight word +0x448", v.flight)] {
            let w = scene.machine.mem.u32(OBJECT + at);
            if w != port.to_bits() {
                fail(name, tick, what, 0, w, port.to_bits());
            }
        }
        if tick % 20 == 0 || tick + 1 == ticks {
            let p = object.pose.unwrap();
            say(format!(
                "{name} tick {tick:3}: pos {:?} vel {:?} fwd {:?} up {:?} ang {:?} hover {} flight {} flags {flags:#x} events {}",
                p.position,
                p.velocity,
                p.forward,
                p.up,
                p.angular,
                v.hover,
                v.flight,
                tail.events.len()
            ));
        }
    }
    let answered: Vec<String> = scene.machine.answered.iter().map(|(a, n)| format!("{a:#x} x{n}")).collect();
    say(format!(
        "{path} ({:?}, radius {}): 0x39450 matches bit for bit over {ticks} ticks; answered {}",
        words.kind,
        phys.radius,
        answered.join(", ")
    ));
}

/// No change to the at-rest vehicle state.
fn as_is(_: &mut VehicleState) {}

/// Climb, bank left, bank right, then level out: a flight every case of the
/// fighters flies.
fn sortie(tick: usize) -> Control {
    match tick {
        0..=39 => driver(1.0, 0.0, 30.0),
        40..=79 => driver(0.5, 90.0, 0.0),
        80..=119 => driver(0.5, -90.0, 10.0),
        _ => driver(0.0, -90.0, 0.0),
    }
}

// The banshee: radius -1, two antigravity points, `0x37ab0`.

/// Dropped level from 1 unit with no driver's power: it falls as a body
/// and rests on its mass points.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_vehicle_flying_banshee_rests() {
    fly("b40", "banshee", level(1.0), as_is, 120, |_| Control { power: [0.0; 2], ..driver(0.0, 0.0, 0.0) });
}

/// Full throttle with the facing 30 degrees up: the speed word chases its
/// share, the nose turns toward the facing, the antigravity lifts it.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_vehicle_flying_banshee_climbs() {
    fly("b40", "banshee", level(3.0), as_is, 150, |_| driver(1.0, 0.0, 30.0));
}

/// At speed, the facing hard left then hard right: the bank about forward
/// and the turn word rising with the spin and falling back.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_vehicle_flying_banshee_banks() {
    fly("b40", "banshee", level(3.0), as_is, 180, |tick| match tick {
        0..=29 => driver(1.0, 0.0, 0.0),
        30..=89 => driver(0.75, 120.0, 0.0),
        90..=149 => driver(0.75, -120.0, 0.0),
        _ => driver(0.0, -120.0, 0.0),
    });
}

/// Nose down at half throttle from 4 units, then idle, then the power off:
/// it comes down onto the ground and settles.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_vehicle_flying_banshee_lands() {
    fly("b40", "banshee", level(4.0), as_is, 210, |tick| match tick {
        0..=59 => driver(0.5, 0.0, -25.0),
        60..=119 => driver(0.0, 0.0, 0.0),
        _ => Control { power: [0.0; 2], ..driver(0.0, 0.0, 0.0) },
    });
}

/// An AI pilot (the vehicle's actor set): the fixed gun pitch is not added.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_vehicle_flying_banshee_ai_pilot() {
    fly("b40", "banshee", level(3.0), as_is, 150, |tick| Control { ai: true, ..sortie(tick) });
}

// The single fighter: a positive radius, `0x37760`.

/// The lifepod has no powered mass points: it falls whatever the pilot
/// does.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_vehicle_flying_lifepod_falls() {
    fly("a30", "lifepod", level(6.0), as_is, 150, sortie);
}

/// The entry lifepod has two antigravity points: the single fighter's
/// thrust, lift and turn.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_vehicle_flying_lifepod_entry_flies() {
    fly("a30", "lifepod_entry", level(4.0), as_is, 160, sortie);
}

/// The old playback banshee shares the entry lifepod's `phys`.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_vehicle_flying_banshee_oldplayback_flies() {
    fly("a30", "banshee_oldplayback", level(4.0), as_is, 160, sortie);
}

// The planes: `0x38ac0`.

/// No throttle from 3 units: the lift word eases to its share and the
/// pelican hovers on it.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_vehicle_flying_pelican_hovers() {
    fly("b40", "pelican", level(3.0), as_is, 150, |_| driver(0.0, 0.0, 0.0));
}

/// Cruising and turning, then crouch (the lift word down to a quarter)
/// and the brake (up to one).
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_vehicle_flying_pelican_cruises() {
    fly("b40", "pelican", level(4.0), as_is, 200, |tick| match tick {
        0..=59 => driver(1.0, 0.0, 0.0),
        60..=119 => driver(1.0, 60.0, 0.0),
        120..=159 => Control { crouch: true, ..driver(0.5, 60.0, 0.0) },
        _ => Control { jump: true, ..driver(0.0, 0.0, 0.0) },
    });
}

/// Held (`+0x424` bit 1): no physics runs and the records are the default.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_vehicle_flying_pelican_held() {
    fly("b40", "pelican", level(3.0), |v| v.flags |= plane::HELD, 40, |_| driver(1.0, 45.0, 0.0));
}

#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_vehicle_flying_dropship_cruises() {
    fly("b40", "c_dropship", level(4.0), as_is, 160, sortie);
}

/// The fighterbomber (a10's): no solid collision, one sphere.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_vehicle_flying_fighterbomber_cruises() {
    fly("a10", "fighterbomber", level(4.0), as_is, 160, sortie);
}
