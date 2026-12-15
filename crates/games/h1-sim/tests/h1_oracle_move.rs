//! Oracle level 4 (docs/games/h1/physics.md, "Oracle"; slice 14): the
//! biped's move `0x49600` run to its end, Halo 1's against the port's
//! [`walk::step`], bit for bit. Ignored, disc-only (`H1_ISO`).
//!
//! `cargo xtask test -p h1-sim --disc -E 'test(h1_oracle_move)'`
//!
//! Each case writes a move block to the rig and calls `0x49600` on it,
//! with the feature gather `0x171f10` and the sweep `0x864c0` answered
//! from an analytic ground plane ([`oracle::moves::answer`]); the port's
//! step runs on the same plane. Everything the move writes is compared:
//! the ground plane `+0x80`, the riding words `+0x98`, `+0x9c`, the out
//! flags `+0xa0`, the ground and edge surfaces `+0xa4`, `+0xa8`, the
//! position `+0xac`, the velocity `+0xb8`, the depth `+0xc4` and the loss
//! `+0xc8`.
//!
//! The cases stand on no structure surface (`+0x90` -1: the edge walk reads
//! the BSP) and are not crouched (the head probe reads the biped object).

// Each case binary uses part of the rig.
#[allow(dead_code)]
mod oracle;

use h1_sim::biped::walk::{self, Move, Moved, flag};
use h1_sim::world::Plane;
use oracle::moves::{BLOCK, MOVE, answer, block};
use oracle::rig::{self, Machine, Mem, say};

/// The block's words after the move, by offset.
fn read(mem: &mut Mem) -> Vec<(u32, u32)> {
    let mut words = Vec::new();
    for at in [0x80, 0x84, 0x88, 0x8c, 0x98, 0x9c, 0xa4, 0xa8, 0xac, 0xb0, 0xb4, 0xb8, 0xbc, 0xc0, 0xc4, 0xc8] {
        words.push((at, mem.u32(BLOCK + at)));
    }
    let mut f = [0u8; 2];
    mem.read_into(BLOCK + 0xa0, &mut f);
    words.push((0xa0, u32::from(u16::from_le_bytes(f))));
    words
}

/// The port's [`Moved`] as the same words.
fn words(m: &Moved) -> Vec<(u32, u32)> {
    let b = f32::to_bits;
    vec![
        (0x80, b(m.plane[0])),
        (0x84, b(m.plane[1])),
        (0x88, b(m.plane[2])),
        (0x8c, b(m.plane[3])),
        (0x98, m.object),
        (0x9c, m.ride),
        (0xa4, m.ground),
        (0xa8, m.edge),
        (0xac, b(m.position[0])),
        (0xb0, b(m.position[1])),
        (0xb4, b(m.position[2])),
        (0xb8, b(m.velocity[0])),
        (0xbc, b(m.velocity[1])),
        (0xc0, b(m.velocity[2])),
        (0xc4, b(m.depth)),
        (0xc8, b(m.lost)),
        (0xa0, u32::from(m.flags)),
    ]
}

fn check(machine: &mut Machine, name: &str, m: &Move, ground: f32) {
    machine.mem.put(BLOCK, &block(m));
    let mut world = Plane::ground(ground);
    machine
        .call(MOVE, &[BLOCK], &[], &mut |pc, cpu, mem| answer(&mut world, pc, cpu, mem))
        .unwrap_or_else(|e| panic!("{name}: 0x49600 on the interpreter: {e}"));
    let halo = read(&mut machine.mem);
    let port = words(&walk::step(m, None, &mut Plane::ground(ground)));
    for ((at, h), (_, p)) in halo.iter().zip(&port) {
        assert_eq!(p, h, "{name}: +{at:#x} differs: oracle {h:#010x}, port {p:#010x}\n{m:?}");
    }
}

/// A cyborg-like biped standing on the ground at z 0, its sphere's
/// centre a radius up.
// The slope values are the f32 literals the oracle compares bit for bit.
#[allow(clippy::approx_constant)]
fn standing() -> Move {
    Move {
        flags: 0,
        position: [10.0, -4.0, 0.2],
        forward: [1.0, 0.0, 0.0],
        up: [1.0, 0.0, 0.0],
        velocity: [0.0; 3],
        rise: 0.0,
        desired: [0.0; 3],
        blend: 1.0,
        acceleration: 0.022,
        air_acceleration: 0.002,
        height: 0.3,
        radius: 0.2,
        ledge: [f32::MAX, 0.0],
        slope: [0.707_106_8, -0.342_020_1, -0.642_787_6, 1.2, 0.342_020_1, 0.642_787_6, 0.7],
        normal: [0.0, 0.0, 1.0],
        ground: u32::MAX,
    }
}

fn machine() -> Option<Machine> {
    let image = rig::image()?;
    Some(Machine::new(image, Mem::new(image), 0x027f))
}

/// The named moves: standing, walking on the ground, a landing (the
/// depth), a fall with no ground in reach, a jump off the ground, a slide
/// along a slope's ground plane, and a flying biped into the ground and
/// clear of it.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_move_named_moves() {
    let Some(mut machine) = machine() else { return };
    let s = standing();
    let cases: Vec<(&str, Move, f32)> = vec![
        ("standing", s, 0.0),
        ("walk start", Move { desired: [0.15, 0.0, 0.0], ..s }, 0.0),
        ("walking", Move { velocity: [0.14, 0.02, 0.0], desired: [0.15, 0.0, 0.0], ..s }, 0.0),
        ("landing", Move { flags: flag::AIRBORNE, position: [10.0, -4.0, 0.25], velocity: [0.05, 0.0, -0.2], ..s }, 0.0),
        ("falling clear", Move { flags: flag::AIRBORNE, position: [10.0, -4.0, 5.0], velocity: [0.05, 0.0, -0.2], ..s }, 0.0),
        ("jump off", Move { flags: flag::AIRBORNE, velocity: [0.05, 0.0, 0.08], ..s }, 0.0),
        ("ground below the sphere", Move { position: [10.0, -4.0, 0.21], desired: [0.1, 0.0, 0.0], ..s }, 0.0),
        ("raised ground", Move { position: [10.0, -4.0, 2.2], desired: [0.0, 0.1, 0.0], ..s }, 2.0),
        ("flying into the ground", Move { flags: flag::FLYING, forward: [0.6, 0.0, -0.8], desired: [0.1, 0.0, 0.0], blend: 0.0, acceleration: 0.5, ..s }, 0.0),
        ("flying clear", Move { flags: flag::FLYING, position: [10.0, -4.0, 3.0], desired: [0.1, 0.05, 0.02], blend: 0.2, ..s }, 0.0),
    ];
    for (name, m, ground) in &cases {
        check(&mut machine, name, m, *ground);
    }
    say(format!("{} named moves to the end bit for bit; {} interpreter steps", cases.len(), machine.steps));
}

/// 500 moves from a fixed generator about the ground: heights from in it
/// to well clear, velocities about a walk's and a fall's, every flag but
/// the crouch and set.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_move_swept() {
    let Some(mut machine) = machine() else { return };
    let mut seed = 0x4960_0001u64;
    let mut next = || {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((seed >> 40) as f32) / (1u64 << 24) as f32
    };
    let n = 500;
    for i in 0..n {
        let mut signed = |r: f32| (2.0 * next() - 1.0) * r;
        let mut flags = 0;
        for (b, p) in [(flag::AIRBORNE, 0.4), (flag::SECOND, 0.2), (flag::FLYING, 0.15), (flag::PASSES, 0.3), (flag::LIMP, 0.1), (flag::FOURTH, 0.1)] {
            if (signed(0.5) + 0.5) < p {
                flags |= b;
            }
        }
        let a = signed(std::f32::consts::PI);
        let m = Move {
            flags,
            position: [signed(20.0), signed(20.0), 0.19 + (signed(0.5) + 0.5) * 0.6],
            forward: [a.cos(), a.sin(), if flags & flag::FLYING != 0 { signed(0.5) } else { 0.0 }],
            velocity: [signed(0.2), signed(0.2), signed(0.25)],
            desired: [signed(0.2), signed(0.2), signed(0.05)],
            blend: signed(0.5) + 0.5,
            acceleration: 0.005 + 0.03 * (signed(0.5) + 0.5),
            air_acceleration: 0.004 * (signed(0.5) + 0.5),
            ..standing()
        };
        check(&mut machine, &format!("move {i}"), &m, 0.0);
    }
    say(format!("{n} swept moves to the end bit for bit; {} interpreter steps", machine.steps));
}
