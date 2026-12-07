//! Oracle level 4 (docs/games/h1/physics.md, "Oracle"; slice 14): the
//! target part of `0x49600` (the biped's move), Halo 1's against the
//! port's [`walk::target`], bit for bit. Ignored, disc-only (`H1_ISO`).
//!
//! `cargo xtask test -p h1-sim --disc -E 'test(h1_oracle_walk)'`
//!
//! Each case writes a move block ([`walk::Move`], laid out as `0x4b9d0`
//! builds it on its stack) to the rig and calls `0x49600` on it. The
//! target part reads only the block and the XBE's constants. The call is
//! stopped where the collide part starts (`0x172bf0`, called from
//! `0x49d8e`), and the block's `+0xa0` flag halfword and `+0xb8` velocity
//! are compared with the port's.

// Each case binary uses part of the rig.
#[allow(dead_code)]
mod oracle;

use h1_sim::biped::walk::{self, Move, flag};
use oracle::rig::{self, EXIT, Hook, Machine, Mem, say};

/// `0x49600` (stack: the block; `ret 4`).
const MOVE: u32 = 0x0004_9600;
/// The collide part's sweep: where the target is done.
const COLLIDE: u32 = 0x0017_2bf0;
/// The move block, in free RAM above the rig's other buffers.
const BLOCK: u32 = 0x0200_a000;
const BLOCK_LEN: usize = 0xd0;

/// `m` as `0x4b9d0` lays it out from its `+0x34`.
fn block(m: &Move) -> Vec<u8> {
    let mut b = vec![0u8; BLOCK_LEN];
    let mut put = |at: usize, v: f32| b[at..at + 4].copy_from_slice(&v.to_le_bytes());
    for (at, v) in [(0x08, m.position), (0x14, m.forward), (0x20, m.up), (0x2c, m.velocity), (0x3c, m.desired), (0x80, m.normal)] {
        for (i, c) in v.iter().enumerate() {
            put(at + 4 * i, *c);
        }
    }
    for (at, v) in [
        (0x38, m.rise),
        (0x48, m.blend),
        (0x4c, m.acceleration),
        (0x50, m.air_acceleration),
        (0x54, m.height),
        (0x58, m.radius),
        (0x5c, m.ledge[0]),
        (0x60, m.ledge[1]),
    ] {
        put(at, v);
    }
    for (i, s) in m.slope.iter().enumerate() {
        put(0x64 + 4 * i, *s);
    }
    b[0x04..0x06].copy_from_slice(&m.flags.to_le_bytes());
    b[0x90..0x94].copy_from_slice(&m.ground.to_le_bytes());
    b
}

/// Halo 1's target of `m`: the block's `+0xb8` velocity and `+0xa0`
/// flags when `0x49600` reaches the collide part.
fn oracle(machine: &mut Machine, m: &Move) -> Result<([f32; 3], u16), String> {
    machine.mem.put(BLOCK, &block(m));
    let mut seen = None;
    machine.call(MOVE, &[BLOCK], &[], &mut |pc, cpu, mem| {
        if pc != COLLIDE {
            return Hook::Run;
        }
        let v = std::array::from_fn(|i| mem.f32(BLOCK + 0xb8 + 4 * i as u32));
        let mut f = [0u8; 2];
        mem.read_into(BLOCK + 0xa0, &mut f);
        seen = Some((v, u16::from_le_bytes(f)));
        // Return from the move itself: the collide part is not this case's.
        mem.put_u32(cpu.gpr[4], EXIT);
        Hook::Answer { eax: 0, pop: 0, st0: None }
    })?;
    seen.ok_or_else(|| "0x49600 returned without reaching 0x172bf0".to_string())
}

/// A cyborg-like move on flat ground, standing still.
fn standing() -> Move {
    Move {
        flags: 0,
        position: [10.0, -4.0, 0.3],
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
        // cos 45 degrees; downhill falloff and cutoff -sin 20, -sin 40,
        // scale 1.2; uphill sin 20, sin 40, scale 0.7.
        slope: [0.707_106_8, -0.342_020_1, -0.642_787_6, 1.2, 0.342_020_1, 0.642_787_6, 0.7],
        normal: [0.0, 0.0, 1.0],
        ground: 1,
    }
}

/// A small deterministic generator (the cases are fixed, not sampled).
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 40) as f32) / (1u64 << 24) as f32
    }

    /// In `-r..r`.
    fn signed(&mut self, r: f32) -> f32 {
        (2.0 * self.next() - 1.0) * r
    }

    fn unit(&mut self, z: f32) -> [f32; 3] {
        let v = [self.signed(1.0), self.signed(1.0), self.signed(z)];
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-3);
        v.map(|c| c / l)
    }
}

fn check(machine: &mut Machine, name: &str, m: &Move) {
    let (velocity, flags) = oracle(machine, m).unwrap_or_else(|e| panic!("{name}: 0x49600 on the interpreter: {e}"));
    let port = walk::target(m).unwrap_or_else(|e| panic!("{name}: the port: {e}"));
    let bits = |v: [f32; 3]| v.map(f32::to_bits);
    assert_eq!(bits(port.velocity), bits(velocity), "{name}: +0xb8 differs: oracle {velocity:?}, port {:?}\n{m:?}", port.velocity);
    assert_eq!(port.flags, flags, "{name}: +0xa0 differs\n{m:?}");
}

fn machine() -> Option<Machine> {
    let image = rig::image()?;
    Some(Machine::new(image, Mem::new(image), 0x027f))
}

/// The named moves: the set target, a jump arc (air), the walk on flat
/// ground at, under and over its acceleration, up and down slopes past
/// the falloff and the cutoff, past the maximum slope, a climber on a
/// wall, and the fall with `+0x424` bit 1.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_walk_named_moves() {
    let Some(mut machine) = machine() else { return };
    let s = standing();
    // The normal leans to -x: +x is uphill.
    let slope = |deg: f32, facing: [f32; 3]| {
        let r = deg.to_radians();
        Move { normal: [-r.sin(), 0.0, r.cos()], forward: facing, desired: [0.1, 0.0, 0.0], ..s }
    };
    let cases: Vec<(&str, Move)> = vec![
        ("standing", s),
        ("set", Move { flags: flag::SET, forward: [0.6, 0.8, 0.0], desired: [0.2, -0.1, 0.05], ..s }),
        ("jump arc", Move { flags: flag::AIRBORNE, velocity: [0.1, 0.0, 0.08], desired: [0.15, 0.05, 0.0], ..s }),
        ("falling", Move { flags: flag::AIRBORNE, velocity: [0.0, 0.0, -0.3], desired: [0.0; 3], ground: u32::MAX, ..s }),
        ("walk start", Move { desired: [0.15, 0.0, 0.0], ..s }),
        ("walk within", Move { velocity: [0.14, 0.0, 0.0], desired: [0.15, 0.0, 0.0], ..s }),
        ("walk turn", Move { velocity: [0.1, 0.1, 0.0], desired: [0.0, -0.15, 0.0], ..s }),
        ("walk stop", Move { velocity: [0.15, 0.05, 0.0], desired: [0.0; 3], blend: 0.5, ..s }),
        ("falls at the limit", Move { flags: flag::SECOND, velocity: [0.3, 0.0, 0.0], desired: [-0.15, 0.0, 0.0], ..s }),
        ("crouched", Move { flags: flag::CROUCHING | flag::CROUCH_ONLY, desired: [0.05, 0.02, 0.0], ..s }),
        ("uphill under the falloff", slope(10.0, [1.0, 0.0, 0.0])),
        ("uphill in the falloff", slope(30.0, [1.0, 0.0, 0.0])),
        ("uphill past the cutoff", slope(44.0, [1.0, 0.0, 0.0])),
        ("downhill in the falloff", slope(30.0, [-1.0, 0.0, 0.0])),
        ("downhill past the cutoff", slope(44.0, [-1.0, 0.0, 0.0])),
        ("past the maximum slope", slope(60.0, [1.0, 0.0, 0.0])),
        ("across a slope", slope(35.0, [0.0, 1.0, 0.0])),
        ("climber on a wall", Move { flags: flag::CLIMBS, normal: [-1.0, 0.0, 0.0], up: [-1.0, 0.0, 0.0], desired: [0.1, 0.0, 0.0], ..s }),
        ("climber on a ceiling", Move { flags: flag::CLIMBS, normal: [0.0, 0.0, -1.0], up: [0.0, 0.0, -1.0], desired: [0.1, 0.05, 0.0], ..s }),
    ];
    for (name, m) in &cases {
        check(&mut machine, name, m);
    }
    say(format!("{} named moves bit for bit; {} interpreter steps", cases.len(), machine.steps));
}

/// 2000 moves from a fixed generator: every block flag but flying, any
/// ground normal, velocities about a walk's.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_walk_swept() {
    let Some(mut machine) = machine() else { return };
    let mut g = Lcg(0x4960_0000);
    let bits = [flag::AIRBORNE, flag::SECOND, flag::CROUCHING, flag::CROUCH_ONLY, flag::SET, flag::FOURTH, flag::LIMP, flag::PASSES, flag::CLIMBS];
    let n = 2000;
    for i in 0..n {
        let mut flags = 0;
        for b in bits {
            // SET is rare in play: one move in eight.
            let p = if b == flag::SET { 0.125 } else { 0.3 };
            if g.next() < p {
                flags |= b;
            }
        }
        let mut normal = g.unit(1.0);
        if flags & flag::CLIMBS == 0 {
            normal[2] = normal[2].abs().max(0.05);
        }
        let m = Move {
            flags,
            forward: g.unit(0.2),
            up: g.unit(1.0),
            velocity: [g.signed(0.3), g.signed(0.3), g.signed(0.2)],
            rise: if flags & flag::AIRBORNE != 0 { g.signed(0.01) } else { 0.0 },
            desired: [g.signed(0.2), g.signed(0.2), g.signed(0.05)],
            blend: g.next(),
            acceleration: 0.005 + 0.03 * g.next(),
            air_acceleration: 0.004 * g.next(),
            normal,
            ground: if g.next() < 0.1 { u32::MAX } else { 1 },
            ..standing()
        };
        check(&mut machine, &format!("move {i}"), &m);
    }
    say(format!("{n} swept moves bit for bit; {} interpreter steps", machine.steps));
}
