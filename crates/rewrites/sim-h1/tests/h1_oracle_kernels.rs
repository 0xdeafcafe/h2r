//! Oracle level 1 (docs/rewrites/h1-physics.md, "Oracle"; slice 6): the
//! mass point kernels, one call each, Halo 1's against the port, bit for
//! bit. Ignored, disc-only (`H1_ISO`).
//!
//! `cargo xtask test -p sim-h1 --disc -E 'test(h1_oracle_kernels)'`
//!
//! Each case places a disc vehicle in a pose over the analytic plane, then
//! runs on the interpreter and in the port:
//!
//! | Routine | Compared |
//! |---|---|
//! | `0xb5f60` | the matrix of each scripted powered input's quaternion |
//! | `0x81900` | the body frame's matrix |
//! | `0x83970` | every mass point record (`0x130` bytes), the force and the torque |
//!
//! The powered inputs (`0x60` each) are scripted in place of a type
//! control routine, written to the rig as the port lays them out.

// Each case binary uses part of the rig.
#[allow(dead_code)]
mod oracle;

use oracle::rig::{self, say};
use oracle::world::Plane;
use oracle::{ARGS, HANDLE, INPUTS, POINT_LEN, Pose, Scene, tags};
use sim_h1::physics::frame::Frame;
use sim_h1::physics::matrix::Matrix;
use sim_h1::physics::record::{self, Record};
use sim_h1::physics::{self, Powered, forces};

const TICK_CONTROL: u16 = 0x027f;
/// Scratch for the frame, the sums and the quaternion test, above the rig's
/// own buffers.
const FRAME: u32 = 0x0200_8000;
const FORCE: u32 = 0x0200_8100;
const TORQUE: u32 = 0x0200_8110;
const QUATERNION: u32 = 0x0200_8200;
const QUATERNION_MATRIX: u32 = 0x0200_8220;

const FORCES: u32 = 0x0008_3970;
const FRAME_ROUTINE: u32 = 0x0008_1900;
const FROM_QUATERNION: u32 = 0x000b_5f60;

fn port_pose(p: &Pose) -> physics::Pose {
    physics::Pose { position: p.position, velocity: p.velocity, forward: p.forward, up: p.up, angular: p.angular }
}

/// A pose tilted about x by `tilt` radians (as `f32` words), moving and
/// spinning.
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

fn words(bytes: &[u8]) -> Vec<u32> {
    bytes.chunks(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect()
}

/// The first word that differs, as `(byte offset, oracle, port)`.
fn first_difference(oracle: &[u8], port: &[u8]) -> Option<(usize, u32, u32)> {
    words(oracle).into_iter().zip(words(port)).enumerate().find(|(_, (a, b))| a != b).map(|(i, (a, b))| (4 * i, a, b))
}

/// One case: `tag` on `map` at `start`, with or without scripted inputs.
fn case(map: &str, tag: &str, start: Pose, with_inputs: bool) {
    let Some(image) = rig::image() else { return };
    let m = tags::open_map(image, map);
    let phys = tags::phys(&m, tag);
    let materials = tags::materials(&m);
    let mut scene = Scene::new(image, &m, tag, start, Plane::ground(0.0), TICK_CONTROL);
    let mut world = sim_h1::world::Plane::ground(0.0);

    // `0xb5f60` per scripted input, then the inputs as `0x84d40` leaves
    // them for `0x83970`.
    let mut powered = inputs(phys.powered.len());
    for (i, p) in powered.iter_mut().enumerate() {
        for (j, q) in p.orientation.iter().enumerate() {
            scene.machine.mem.put_f32(QUATERNION + 4 * j as u32, *q);
        }
        scene.call(FROM_QUATERNION, &[], &[(1, QUATERNION), (2, QUATERNION_MATRIX)]).expect("0xb5f60 runs");
        let mut oracle = [0u8; 0x34];
        scene.machine.mem.read_into(QUATERNION_MATRIX, &mut oracle);
        let port = Matrix::from_quaternion(p.orientation).words();
        assert_eq!(words(&oracle), port.to_vec(), "{tag}: 0xb5f60 of input {i}");
        p.orient();
        scene.machine.mem.put(INPUTS + 0x60 * i as u32, &p.to_bytes());
    }

    // `0x81900`: `eax` the frame, the handle on the stack.
    let ok = scene.call(FRAME_ROUTINE, &[HANDLE], &[(0, FRAME)]).expect("0x81900 runs");
    assert_eq!(ok & 0xff, 1, "{tag}: 0x81900 found the phys");
    let frame = Frame::new(HANDLE, &port_pose(&start), &phys);
    let mut oracle = [0u8; 0x34];
    scene.machine.mem.read_into(FRAME + 8, &mut oracle);
    assert_eq!(words(&oracle), frame.matrix.words().to_vec(), "{tag}: the frame of 0x81900");

    // `0x83970`.
    let input_arg = if with_inputs && !powered.is_empty() { INPUTS } else { 0 };
    scene.call(FORCES, &[FRAME, input_arg, ARGS, FORCE, TORQUE], &[]).expect("0x83970 runs");
    let mut records = vec![Record::default(); phys.points.len()];
    let sums = forces::forces(
        &frame,
        &port_pose(&start),
        &phys,
        &materials,
        (input_arg != 0).then_some(&powered[..]),
        &mut records,
        &mut world,
    )
    .expect("the port runs");
    for (i, r) in records.iter().enumerate() {
        let mut oracle = vec![0u8; POINT_LEN];
        scene.machine.mem.read_into(ARGS + (i * POINT_LEN) as u32, &mut oracle);
        let port = r.to_bytes();
        if let Some((at, a, b)) = first_difference(&oracle, &port) {
            panic!(
                "{tag}: mass point {i} record differs first at +{at:#x}: oracle {a:#010x} ({}), port {b:#010x} ({})",
                f32::from_bits(a),
                f32::from_bits(b)
            );
        }
        say(format!(
            "{tag} point {i}: flags {:#x} depth {} water {} force {:?}",
            r.flags, r.depth, r.water_depth, r.force
        ));
    }
    let mut sum = [0u8; 0x18];
    scene.machine.mem.read_into(FORCE, &mut sum[..0xc]);
    scene.machine.mem.read_into(TORQUE, &mut sum[0xc..]);
    let port: Vec<u32> = sums.force.iter().chain(&sums.torque).map(|f| f.to_bits()).collect();
    assert_eq!(words(&sum), port, "{tag}: the force and torque of 0x83970");
    say(format!("{map} {tag}: 0xb5f60, 0x81900, 0x83970 match bit for bit ({} records)", records.len()));
    assert_eq!(record::LEN, POINT_LEN);
}

const TURRET: &str = "vehicles\\c gun turret\\c gun turret";
const WARTHOG: &str = "vehicles\\warthog\\warthog";
const GHOST: &str = "vehicles\\ghost\\ghost";

#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_kernels_turret_in_the_air() {
    case("b40", TURRET, pose(2.0, 0.0, [0.0; 3], [0.0; 3]), false);
}

#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_kernels_turret_sunk_and_spinning() {
    case("b40", TURRET, pose(0.2, 0.3, [0.01, -0.02, -0.05], [0.002, 0.01, -0.003]), false);
}

#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_kernels_warthog_on_the_ground() {
    case("b40", WARTHOG, pose(0.3, 0.1, [0.2, 0.05, -0.03], [0.0, 0.004, 0.02]), false);
}

#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_kernels_warthog_driven() {
    case("b40", WARTHOG, pose(0.3, 0.1, [0.2, 0.05, -0.03], [0.0, 0.004, 0.02]), true);
}

#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_kernels_ghost_hovering() {
    case("b40", GHOST, pose(0.6, 0.05, [0.1, 0.0, -0.01], [0.0, 0.0, 0.01]), true);
}
