//! The Halo 1 physics oracle, one case per vehicle type: ignored,
//! disc-only (`H1_ISO`). docs/games/h1/physics.md, slice 2.
//!
//! Each case runs the type's control routine (the target of the jump table
//! at `0x39cf8` in the vehicle update `0x39450`) with scripted inputs, so
//! stages 2 and 3 of the vehicle step run as Halo 1 runs them: the routine
//! fills the powered mass point inputs and calls the physics entry
//! (`0x84d40`). The head of `0x39450` (driver throttle to the vehicle's
//! speed and turn words) and its tail (`0x37330`, `0x369f0`, `0x37520`,
//! `0x35630`) are not run: the scripted words stand for the head's output
//! (docs/games/h1/notes/2026-12-06-h1-physics-census.md, "The vehicle
//! update on the rig"). The thrusters' effects the flying controls call
//! after their physics (`oracle::EFFECTS`) are answered.
//!
//! A type whose control the port has (`h1_sim::vehicle::control`) runs in
//! the port beside it, tick by tick and bit for bit: the pose, every mass
//! point record, the flag bits the physics owns (`+0x04`), the hover word
//! `+0x444` and the flight word `+0x448`. A type the port answers with a
//! named gap is run twice on the interpreter and the runs compared.
//!
//! `cargo xtask test -p h1-sim --disc -E 'test(h1_oracle_control)'`

// Each case binary uses part of the rig.
#[allow(dead_code)]
mod oracle;

use h1_sim::physics::entry::Queued;
use h1_sim::physics::integrate::object_flag;
use h1_sim::physics::record::Record;
use h1_sim::physics;
use h1_sim::state::VehicleState;
use h1_sim::vehicle::{self, Pieces};
use oracle::rig::{self, say};
use oracle::world::Plane;
use oracle::{ARGS, Control, OBJECT, POINT_LEN, Pose, Scene, Tick, tags};

/// Object words the type routines read in place of the driver's throttle
/// (written by the head of `0x39450`): the speed `+0x42c` (`0x391c0`,
/// `0x392e0`, `0x38ac0`, `0x37ab0`), the turn `+0x434` (`0x391c0` scales it
/// to a steer angle, `0x392e0` splits it between the treads), the unit's
/// forward throttle `+0x228` (`0x37ff0` reads it directly), its facing
/// `+0x1d4` (the plane and flying controls) and the driver's power
/// `+0x2e8` (the hover, plane and flying controls).
const SPEED: u32 = 0x42c;
const TURN: u32 = 0x434;
const THROTTLE: u32 = 0x228;
const FACING: u32 = 0x1d4;
const POWER: u32 = 0x2e8;
/// The object flags, the hover word and the flight word.
const FLAGS: u32 = 0x04;
const HOVER: u32 = 0x444;
const FLIGHT: u32 = 0x448;
/// `vehi +0x2f8`: the maximum forward speed (`0x38ac0`, `0x37ff0` read it).
const MAX_SPEED: usize = 0x2f8;
/// `vehi +0x2f4`: the type word.
const TYPE: usize = 0x2f4;
const TICK_CONTROL: u16 = 0x027f;
const TICKS: usize = 60;

fn start(height: f32) -> Pose {
    Pose {
        position: [0.0, 0.0, height],
        velocity: [0.0; 3],
        forward: [1.0, 0.0, 0.0],
        up: [0.0, 0.0, 1.0],
        angular: [0.0; 3],
    }
}

/// The driver faces 30 degrees left of +x, level.
fn facing() -> [f32; 3] {
    let r = 30f32.to_radians();
    [r.cos(), r.sin(), 0.0]
}

fn port_pose(p: &Pose) -> physics::Pose {
    physics::Pose { position: p.position, velocity: p.velocity, forward: p.forward, up: p.up, angular: p.angular }
}

fn pose_bits(p: &physics::Pose) -> Vec<u32> {
    [p.position, p.velocity, p.forward, p.up, p.angular].iter().flatten().map(|f| f.to_bits()).collect()
}

fn words(bytes: &[u8]) -> Vec<u32> {
    bytes.chunks(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect()
}

fn check(tag: &str, tick: usize, what: &str, oracle: &[u32], port: &[u32]) {
    if let Some((i, (a, b))) = oracle.iter().zip(port).enumerate().find(|(_, (a, b))| a != b) {
        panic!(
            "{tag}: tick {tick}: {what} differs first at +{:#x}: oracle {a:#010x} ({}), port {b:#010x} ({})",
            4 * i,
            f32::from_bits(*a),
            f32::from_bits(*b)
        );
    }
}

/// The port beside the interpreter: the routine, the object's words.
struct Port {
    routine: vehicle::TypeControl,
    words: h1_contract::physics::vehicle::Vehicle,
    phys: h1_contract::physics::phys::Phys,
    materials: Vec<h1_contract::physics::materials::Terrain>,
    pose: physics::Pose,
    queued: Queued,
    state: VehicleState,
    flags: u32,
    world: h1_sim::world::Plane,
}

impl Port {
    /// One tick with the words the case writes; the records.
    fn tick(&mut self, max: f32) -> Vec<Record> {
        self.state.speed = max;
        self.state.turn = 0.25;
        let control = vehicle::Control { throttle: [1.0, 0.0], facing: facing(), power: [1.0, 0.0], ..vehicle::Control::default() };
        let mut records = vec![Record::default(); self.phys.points.len()];
        let mut pieces = Pieces {
            handle: oracle::HANDLE,
            flags: self.flags,
            pose: &mut self.pose,
            queued: &mut self.queued,
            state: &mut self.state,
            words: &self.words,
            phys: &self.phys,
            materials: &self.materials,
            angle: 0.0,
            control: &control,
            records: &mut records,
            world: &mut self.world,
            markers: &[],
            jet_markers: &[],
            tail: &h1_contract::physics::tail::TailWords::default(),
            events: &mut Vec::new(),
        };
        let owned = (self.routine)(&mut pieces).unwrap_or_else(|e| panic!("the port's type control: {e}"));
        self.flags = (self.flags & !object_flag::MASK) | owned;
        records
    }
}

/// `TICKS` ticks of `tag` on `map` under its type's control routine, and
/// of the port's beside it when it has one.
fn run(image: &'static rig::H1Image, map: &str, tag: &str, kind: u16, height: f32) -> Vec<Tick> {
    let m = tags::open_map(image, map);
    let vehi = m.find(tags::group(b"vehi"), tag).unwrap_or_else(|| panic!("no vehi {tag} on {map}"));
    assert_eq!(tags::u16_at(&m, vehi, TYPE), kind, "{tag}: the type word");
    let control = Control::of(kind).expect("a type with a routine");
    let max = f32::from_bits(tags::u32_at(&m, vehi, MAX_SPEED));
    let mut scene = Scene::new(image, &m, tag, start(height), Plane::ground(0.0), TICK_CONTROL);
    scene.stubs = oracle::EFFECTS.to_vec();
    let words_read = tags::vehicle(&m, tag);
    let mut port = vehicle::control(words_read.kind).ok().map(|routine| {
        let phys = tags::phys(&m, tag);
        Port {
            routine,
            state: VehicleState::at_rest(phys.points.len()),
            words: words_read.clone(),
            phys,
            materials: tags::materials(&m),
            pose: port_pose(&start(height)),
            queued: Queued::default(),
            flags: 0,
            world: h1_sim::world::Plane::ground(0.0),
        }
    });
    if port.is_none() {
        say(format!("{tag}: the port has no control for type {kind}; the interpreter runs alone"));
    }
    let mut out = Vec::with_capacity(TICKS);
    for tick in 0..TICKS {
        // Full throttle and power, a quarter turn and a facing 30 degrees
        // left, written each tick as the head of the update would.
        scene.set_f32(THROTTLE, 1.0);
        scene.set_f32(SPEED, max);
        scene.set_f32(TURN, 0.25);
        scene.set_f32(POWER, 1.0);
        for (i, v) in facing().iter().enumerate() {
            scene.set_f32(FACING + 4 * i as u32, *v);
        }
        let t = match scene.tick_control(control) {
            Ok(t) => t,
            Err(e) => {
                let answered: Vec<String> =
                    scene.machine.answered.iter().map(|(a, n)| format!("{a:#x} x{n}")).collect();
                panic!("{tag} ({control:?}) tick {tick}: {e}; answered {}", answered.join(", "));
            }
        };
        if let Some(p) = port.as_mut() {
            let records = p.tick(max);
            check(tag, tick, "the pose (position, velocity, forward, up, angular)", &pose_bits(&port_pose(&t.pose)), &pose_bits(&p.pose));
            for (i, r) in records.iter().enumerate() {
                let mut oracle = vec![0u8; POINT_LEN];
                scene.machine.mem.read_into(ARGS + (i * POINT_LEN) as u32, &mut oracle);
                check(tag, tick, &format!("mass point {i}'s record"), &words(&oracle), &words(&r.to_bytes()));
            }
            let flags = scene.machine.mem.u32(OBJECT + FLAGS) & object_flag::MASK;
            assert_eq!(flags, p.flags & object_flag::MASK, "{tag}: tick {tick}: the object flags (+0x04)");
            let hover = scene.machine.mem.u32(OBJECT + HOVER);
            check(tag, tick, "the hover word +0x444", &[hover], &[p.state.hover.to_bits()]);
            let flight = scene.machine.mem.u32(OBJECT + FLIGHT);
            check(tag, tick, "the flight word +0x448", &[flight], &[p.state.flight.to_bits()]);
        }
        out.push(t);
    }
    say(format!(
        "{map} {tag} ({control:?}, max speed {max}): {} mass points; {} gathers, {} tests, {} rays, {} interpreter steps{}",
        scene.points,
        scene.calls.gathers,
        scene.calls.tests,
        scene.calls.rays,
        scene.machine.steps,
        if port.is_some() { "; the port matches bit for bit" } else { "" }
    ));
    out
}

/// Runs the case twice, prints its trajectory and checks the two runs are
/// bit-identical and every pose is finite; each run checks the port when
/// it has the type.
fn case(map: &str, tag: &str, kind: u16, height: f32) {
    let Some(image) = rig::image() else { return };
    let a = run(image, map, tag, kind, height);
    let b = run(image, map, tag, kind, height);
    for (i, t) in a.iter().enumerate() {
        if i % 10 == 0 || i == TICKS - 1 {
            let p = &t.pose;
            say(format!(
                "{tag} tick {i:3} pos {:?} vel {:?} fwd {:?} ang {:?}",
                p.position, p.velocity, p.forward, p.angular
            ));
        }
        assert!(t.bits().iter().take(15).all(|w| f32::from_bits(*w).is_finite()), "{tag} tick {i}: a pose word is not finite");
    }
    for (i, (x, y)) in a.iter().zip(&b).enumerate() {
        assert_eq!(x.bits(), y.bits(), "{tag} tick {i} differs between two runs");
    }
    say(format!("{tag}: two runs are bit-identical"));
}

#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_control_tread_scorpion() {
    case("b40", "vehicles\\scorpion\\scorpion", 0, 1.0);
}

#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_control_wheeled_warthog() {
    case("b40", "vehicles\\warthog\\warthog", 1, 1.0);
}

/// A positive `phys` radius: the physics entry takes its single-routine
/// path (`0x824b0`).
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_control_plane_pelican() {
    case("b40", "vehicles\\pelican\\pelican", 3, 3.0);
}

#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_control_plane_dropship() {
    case("b40", "vehicles\\c_dropship\\c_dropship", 3, 3.0);
}

#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_control_hover_ghost() {
    case("b40", "vehicles\\ghost\\ghost", 4, 1.0);
}

#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_control_hover_wraith() {
    case("b40", "vehicles\\wraith\\wraith", 4, 1.0);
}

/// A staged `phys` (radius -1): `0x37f80` takes `0x37ab0`.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_control_flying_banshee() {
    case("b40", "vehicles\\banshee\\banshee", 5, 3.0);
}

/// A positive radius: `0x37f80` takes `0x37760`; the lifepod has no
/// powered mass points, so the physics entry runs with no input.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_control_flying_lifepod() {
    case("a30", "vehicles\\lifepod\\lifepod", 5, 3.0);
}

#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_control_turret() {
    case("b40", "vehicles\\c gun turret\\c gun turret", 6, 2.0);
}
