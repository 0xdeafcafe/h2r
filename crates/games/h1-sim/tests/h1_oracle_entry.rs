//! Oracle level 2 (docs/games/h1/physics.md, "Oracle"; slice 7): the
//! physics entry `0x84d40`, Halo 1's against the port, tick by tick and bit
//! for bit. Ignored, disc-only (`H1_ISO`).
//!
//! `cargo xtask test -p h1-sim --disc -E 'test(h1_oracle_entry)'`
//!
//! Each case places a disc vehicle over the analytic plane and runs the
//! entry on the interpreter and in the port for a number of ticks. After
//! every tick it compares the pose (object `+0x0c..+0x48`), every mass
//! point record (`0x130` bytes), the hit mask (`+0x478`), the flag bits
//! `0x81b90` and `0x824b0` own (`+0x04`), the queued force and torque
//! cells (`+0x460..+0x478`: cleared by the staged path, left by `0x824b0`)
//! and the powered inputs (`0x60` each).
//!
//! Scripted pushes go through both routes the entry reads: the queued
//! cells, and its fourth and fifth arguments. A positive `phys` radius (the
//! pelican, the lifepod) runs the single routine `0x824b0`.

// Each case binary uses part of the rig.
#[allow(dead_code)]
mod oracle;

use oracle::rig::{self, say};
use oracle::world::Plane;
use oracle::{ARGS, HANDLE, INPUTS, OBJECT, PHYSICS, POINT_LEN, Pose, Scene, tags};
use h1_sim::physics::entry::{self, Inputs, Queued};
use h1_sim::physics::integrate::object_flag;
use h1_sim::physics::matrix::Matrix;
use h1_sim::physics::record::Record;
use h1_sim::physics::{self, Powered};

const TICK_CONTROL: u16 = 0x027f;
/// The entry's fourth and fifth arguments, above the rig's own buffers.
const EXTRA_FORCE: u32 = 0x0200_8300;
const EXTRA_TORQUE: u32 = 0x0200_8310;
/// Object words: the flags, the queued force and torque, the hit mask.
const FLAGS: u32 = 0x04;
const QUEUED: u32 = 0x460;
const HITS: u32 = 0x478;

fn port_pose(p: &Pose) -> physics::Pose {
    physics::Pose { position: p.position, velocity: p.velocity, forward: p.forward, up: p.up, angular: p.angular }
}

fn pose_bits(p: &physics::Pose) -> Vec<u32> {
    [p.position, p.velocity, p.forward, p.up, p.angular].iter().flatten().map(|f| f.to_bits()).collect()
}

/// A pose tilted about x by `tilt` radians, moving and spinning.
fn pose(height: f32, tilt: f32, velocity: [f32; 3], angular: [f32; 3]) -> Pose {
    let (s, c) = (tilt.sin(), tilt.cos());
    Pose { position: [1.5, -0.75, height], velocity, forward: [1.0, 0.0, 0.0], up: [0.0, -s, c], angular }
}

/// Scripted powered inputs: every scale set, a quaternion off the
/// identity.
fn inputs(n: usize) -> Vec<Powered> {
    (0..n)
        .map(|i| {
            let k = i as f32;
            Powered {
                scales: [0.5 + k * 0.125, 0.25, 0.125, 0.75, 0.3, 0.02 + k * 0.01, 1.0],
                orientation: [0.1 + k * 0.05, 0.2, -0.05, 0.97],
                matrix: Matrix::ZERO,
            }
        })
        .collect()
}

/// A push on a tick: the queued cells and the entry's own arguments.
#[derive(Clone, Copy, Default)]
struct Push {
    queued: Option<([f32; 3], [f32; 3])>,
    force: Option<[f32; 3]>,
    torque: Option<[f32; 3]>,
}

fn words(bytes: &[u8]) -> Vec<u32> {
    bytes.chunks(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect()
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

/// One case: `tag` on `map` from `start`, `ticks` ticks, scripted inputs
/// or none, `push` on each tick.
fn case(map: &str, tag: &str, start: Pose, with_inputs: bool, ticks: usize, push: impl Fn(usize) -> Push) {
    let Some(image) = rig::image() else { return };
    let m = tags::open_map(image, map);
    let phys = tags::phys(&m, tag);
    let materials = tags::materials(&m);
    let mut scene = Scene::new(image, &m, tag, start, Plane::ground(0.0), TICK_CONTROL);
    let mut world = h1_sim::world::Plane::ground(0.0);

    let mut powered = inputs(phys.powered.len());
    let input_arg = if with_inputs && !powered.is_empty() { INPUTS } else { 0 };
    for (i, p) in powered.iter().enumerate() {
        scene.machine.mem.put(INPUTS + 0x60 * i as u32, &p.to_bytes());
    }
    let mut pose = port_pose(&start);
    let mut queued = Queued::default();
    let mut records = vec![Record::default(); phys.points.len()];
    let (mut hits_seen, mut rests) = (0u32, 0usize);

    for tick in 0..ticks {
        let p = push(tick);
        if let Some((f, t)) = p.queued {
            for (i, v) in f.iter().chain(&t).enumerate() {
                scene.machine.mem.put_f32(OBJECT + QUEUED + 4 * i as u32, *v);
            }
            queued = Queued { force: f, torque: t };
        }
        let mut args = [HANDLE, input_arg, ARGS, 0, 0];
        if let Some(f) = p.force {
            for (i, v) in f.iter().enumerate() {
                scene.machine.mem.put_f32(EXTRA_FORCE + 4 * i as u32, *v);
            }
            args[3] = EXTRA_FORCE;
        }
        if let Some(t) = p.torque {
            for (i, v) in t.iter().enumerate() {
                scene.machine.mem.put_f32(EXTRA_TORQUE + 4 * i as u32, *v);
            }
            args[4] = EXTRA_TORQUE;
        }
        if let Err(e) = scene.call(PHYSICS, &args, &[]) {
            panic!("{tag}: tick {tick}: 0x84d40 on the interpreter: {e}");
        }

        let motion = entry::entry(
            HANDLE,
            &mut pose,
            &mut queued,
            &phys,
            &materials,
            Inputs { powered: (input_arg != 0).then_some(&mut powered[..]), force: p.force, torque: p.torque },
            &mut records,
            &mut world,
        )
        .unwrap_or_else(|e| panic!("{tag}: tick {tick}: the port: {e}"));

        let oracle_pose = pose_bits(&port_pose(&scene.pose()));
        if let Some((at, a, b)) = first_difference(&oracle_pose, &pose_bits(&pose)) {
            fail(tag, tick, "the pose (position, velocity, forward, up, angular)", at, a, b);
        }
        for (i, r) in records.iter().enumerate() {
            let mut oracle = vec![0u8; POINT_LEN];
            scene.machine.mem.read_into(ARGS + (i * POINT_LEN) as u32, &mut oracle);
            if let Some((at, a, b)) = first_difference(&words(&oracle), &words(&r.to_bytes())) {
                fail(tag, tick, &format!("mass point {i}'s record"), at, a, b);
            }
        }
        let hits = scene.machine.mem.u32(OBJECT + HITS);
        assert_eq!(hits, motion.hits, "{tag}: tick {tick}: the hit mask (+0x478)");
        let flags = scene.machine.mem.u32(OBJECT + FLAGS) & object_flag::MASK;
        assert_eq!(flags, motion.flags, "{tag}: tick {tick}: the object flags 0x81b90 owns (+0x04)");
        let mut cells = [0u8; 0x18];
        scene.machine.mem.read_into(OBJECT + QUEUED, &mut cells);
        let port_cells: Vec<u32> = queued.force.iter().chain(&queued.torque).map(|f| f.to_bits()).collect();
        assert_eq!(words(&cells), port_cells, "{tag}: tick {tick}: the queued cells");
        if phys.radius <= 0.0 {
            assert_eq!(queued, Queued::default(), "{tag}: tick {tick}: the staged path clears the queued cells");
        }
        for (i, p) in powered.iter().enumerate().take(if input_arg != 0 { powered.len() } else { 0 }) {
            let mut oracle = [0u8; 0x60];
            scene.machine.mem.read_into(INPUTS + 0x60 * i as u32, &mut oracle);
            assert_eq!(words(&oracle), words(&p.to_bytes()), "{tag}: tick {tick}: powered input {i}");
        }
        hits_seen |= hits;
        rests += usize::from(motion.flags & object_flag::REST != 0);
        if tick % 20 == 0 || tick + 1 == ticks {
            say(format!(
                "{tag} tick {tick:3}: pos {:?} vel {:?} up {:?} hits {hits:#x} flags {:#x}",
                pose.position, pose.velocity, pose.up, motion.flags
            ));
        }
    }
    say(format!(
        "{map} {tag}: 0x84d40 matches bit for bit over {ticks} ticks ({} points, hit mask seen {hits_seen:#x}, at rest on {rests} ticks)",
        records.len()
    ));
}

const TURRET: &str = "vehicles\\c gun turret\\c gun turret";
const WARTHOG: &str = "vehicles\\warthog\\warthog";
const GHOST: &str = "vehicles\\ghost\\ghost";
const SCORPION: &str = "vehicles\\scorpion\\scorpion";
const PELICAN: &str = "vehicles\\pelican\\pelican";
const DROPSHIP: &str = "vehicles\\c_dropship\\c_dropship";
const LIFEPOD: &str = "vehicles\\lifepod\\lifepod";

/// The pelican (radius 4): `0x824b0` drops it onto the plane, tumbling,
/// pushed through its fourth and fifth arguments; the queued cells it
/// leaves alone.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_entry_single_pelican_drops_and_is_pushed() {
    case("b40", PELICAN, pose(2.5, 0.2, [0.05, 0.0, -0.05], [0.0, 0.01, 0.02]), false, 150, |tick| match tick {
        0 => Push { queued: Some(([30.0, -10.0, 50.0], [5.0, 20.0, -8.0])), ..Push::default() },
        10..=30 => Push { force: Some([0.0, 400.0, 900.0]), torque: Some([200.0, 0.0, 600.0]), ..Push::default() },
        _ => Push::default(),
    });
}

#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_entry_single_dropship_settles() {
    case("b40", DROPSHIP, pose(1.0, -0.1, [0.0; 3], [0.01, 0.0, 0.0]), false, 150, |_| Push::default());
}

/// The lifepod (radius 1) on a30.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_entry_single_lifepod_lands() {
    case("a30", LIFEPOD, pose(2.0, 0.3, [0.1, 0.0, -0.2], [0.0, 0.02, 0.0]), false, 120, |_| Push::default());
}

#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_entry_turret_falls_and_rests() {
    case("b40", TURRET, pose(2.0, 0.0, [0.0; 3], [0.0; 3]), false, 150, |_| Push::default());
}

#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_entry_warthog_tumbles_onto_the_ground() {
    case("b40", WARTHOG, pose(1.5, 0.4, [0.05, 0.02, -0.1], [0.01, 0.03, 0.02]), false, 150, |tick| match tick {
        0 => Push { queued: Some(([30.0, -10.0, 50.0], [5.0, 20.0, -8.0])), ..Push::default() },
        10..=20 => Push { force: Some([0.0, 15.0, 0.0]), torque: Some([2.0, 0.0, 1.0]), ..Push::default() },
        60 => Push { queued: Some(([0.0, 0.0, 400.0], [0.0, 60.0, 0.0])), ..Push::default() },
        _ => Push::default(),
    });
}

#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_entry_warthog_driven() {
    case("b40", WARTHOG, pose(0.4, 0.05, [0.1, 0.0, 0.0], [0.0; 3]), true, 120, |_| Push::default());
}

#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_entry_ghost_hovers() {
    case("b40", GHOST, pose(0.8, 0.05, [0.1, 0.0, -0.01], [0.0, 0.0, 0.01]), true, 120, |_| Push::default());
}

#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_entry_scorpion_lands_hard() {
    case("b40", SCORPION, pose(3.0, -0.2, [0.3, 0.0, -0.4], [0.02, 0.0, 0.0]), false, 120, |_| Push::default());
}
