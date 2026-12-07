//! Oracle level 4 (docs/games/h1/physics.md, "Oracle"; slice 13): the
//! biped routines `0x478d0` (orientation), `0x48090` (facing) and
//! `0x4b170` (jump), Halo 1's against the port, tick by tick and bit for
//! bit. Ignored, disc-only (`H1_ISO`).
//!
//! `cargo xtask test -p h1-sim --disc -E 'test(h1_oracle_biped)'`
//!
//! Each tick runs the routines in `0x4c980`'s order on a disc `bipd`: the
//! host's words scripted, then `0x478d0`, the rest of the update's head
//! (the port's, written to both sides), `0x48090` unless the biped is limp
//! (a flier's head runs `0x3d320` and `0x478d0` again), the move stubbed to a free plane (the port's stand-in,
//! written to both sides), and `0x4b170` on the ticks the script launches
//! a jump. After each routine every word of the biped
//! (`h1_sim::biped::Biped`) is compared, with the request bytes, the
//! jump's answer and the contact points of its effects.
//!
//! Each case also prints the object offsets the routines touched outside
//! the port's words (expected: none).

// Each case binary uses part of the rig.
#[allow(dead_code)]
mod oracle;

use h1_map::H1Map;
use h1_sim::biped::{self, Biped, Definition, FreePlane, Globals, facing, jump, orient};
use oracle::biped::{self as scene, BipedScene};
use oracle::rig::{self, say};

/// Every word of a biped, named, as bits.
fn words(b: &Biped) -> Vec<(&'static str, u32)> {
    let (f, s) = (&b.frame, &b.state);
    let mut v = Vec::new();
    for (name, w) in [
        ("position", f.position),
        ("velocity", f.velocity),
        ("forward", f.forward),
        ("up", f.up),
        ("angular", f.angular),
        ("desired facing", f.desired_facing),
        ("throttle", f.throttle),
        ("normal", s.normal),
    ] {
        for c in w {
            v.push((name, c.to_bits()));
        }
    }
    v.extend([
        ("at rest", u32::from(f.at_rest)),
        ("rest ticks", u32::from(f.rest_ticks)),
        ("limp", u32::from(f.limp)),
        ("parented", u32::from(f.parented)),
        ("actor 0", f.actors[0]),
        ("actor 1", f.actors[1]),
        ("unit flags", f.unit_flags),
        ("control flags", f.control_flags),
        ("player", f.player),
        ("animation turn", f.animation_turn as u8 as u32),
        ("animation state", u32::from(f.animation_state)),
        ("stun", f.stun.to_bits()),
        ("flags", s.flags),
        ("turn mode", u32::from(s.turn_mode)),
        ("ground", s.ground),
        ("airborne ticks", u32::from(s.airborne_ticks)),
        ("state ticks", u32::from(s.state_ticks)),
        ("landing", u32::from(s.landing)),
        ("action", u32::from(s.action)),
        ("bank", s.bank.to_bits()),
    ]);
    v
}

fn compare(tag: &str, tick: usize, what: &str, oracle: &Biped, port: &Biped) {
    let (a, b) = (words(oracle), words(port));
    if let Some(((name, x), (_, y))) = a.iter().zip(&b).find(|(x, y)| x.1 != y.1) {
        panic!(
            "{tag}: tick {tick}: {what}: {name} differs: oracle {x:#010x} ({}), port {y:#010x} ({})\noracle {oracle:?}\nport   {port:?}",
            f32::from_bits(*x),
            f32::from_bits(*y)
        );
    }
}

/// What a case scripts.
struct Case<'a> {
    map: &'a H1Map,
    tag: &'a str,
    start: Biped,
    ticks: usize,
    globals: Globals,
    /// The host's words before each tick.
    script: &'a dyn Fn(usize, &mut Biped),
    /// The ticks the unit animation update answers 1.
    jumps: &'a dyn Fn(usize) -> bool,
}

fn run(image: &'static rig::H1Image, c: Case<'_>) {
    let (tag, def): (_, Definition) = scene::definition(c.map, c.tag);
    let mut s = BipedScene::new(image, c.map, tag, 0x027f);
    s.set_globals(c.globals.jump_penalty, c.globals.super_jump);
    let mut plane = FreePlane::new(0.0);
    let mut port = c.start;
    let (mut requests_seen, mut launches) = (0usize, 0usize);
    for tick in 0..c.ticks {
        (c.script)(tick, &mut port);

        s.put(&port);
        if let Err(e) = s.orient() {
            panic!("{}: tick {tick}: 0x478d0 on the interpreter: {e}", c.tag);
        }
        orient::orient(&mut port, &def);
        compare(c.tag, tick, "0x478d0", &s.get(), &port);

        biped::controls(&mut port, &def);
        let mut requests = [0, (port.frame.control_flags & 1) as u8];
        if !port.frame.limp {
            s.put(&port);
            let out = s.facing(requests).unwrap_or_else(|e| panic!("{}: tick {tick}: 0x48090: {e}", c.tag));
            facing::facing(&mut port, &def, &mut requests);
            compare(c.tag, tick, "0x48090", &s.get(), &port);
            assert_eq!(out, requests, "{}: tick {tick}: 0x48090's requests", c.tag);
            requests_seen += usize::from(requests[0] != 0);
        }

        // The move, stubbed: the free plane.
        plane.advance(&mut port);

        if (c.jumps)(tick) {
            s.put(&port);
            let a = s.jump().unwrap_or_else(|e| panic!("{}: tick {tick}: 0x4b170: {e}", c.tag));
            let b = jump::jump(&mut port, &def, &c.globals, &mut plane);
            compare(c.tag, tick, "0x4b170", &s.get(), &port);
            assert_eq!(a, b, "{}: tick {tick}: 0x4b170's answer", c.tag);
            assert_eq!(s.effects, plane.effects, "{}: tick {tick}: 0x4b170's effects", c.tag);
            launches += usize::from(b);
        }
        if tick % 10 == 0 || tick == c.ticks - 1 {
            let f = &port.frame;
            say(format!(
                "{} tick {tick:3} pos {:?} vel {:?} fwd {:?} up {:?} flags {:#x}",
                c.tag, f.position, f.velocity, f.forward, f.up, port.state.flags
            ));
        }
    }
    let unknown = s.unknown_touches();
    say(format!(
        "{}: {} ticks bit for bit; {requests_seen} turn requests, {launches} launches; {} interpreter steps; touched outside the port's words: {}",
        c.tag,
        c.ticks,
        s.machine.steps,
        if unknown.is_empty() { "none".to_string() } else { unknown.join(", ") }
    ));
}

fn standing() -> Biped {
    let mut b = Biped { frame: biped::Frame::default(), state: h1_sim::state::BipedState::default() };
    b.frame.animation_state = 1;
    b
}

const CYBORG: &str = "characters\\cyborg\\cyborg";

/// A wandering desired facing, off the ground plane.
fn wander(tick: usize, b: &mut Biped, z: f32) {
    let a = 0.37 * tick as f32;
    b.frame.desired_facing = [a.cos(), a.sin(), z];
}

/// The cyborg standing, turning and jumping: turn mode 0 (the requests)
/// for 30 ticks, turn mode 1 (a tick's share of the moving turning speed,
/// the snap) for 30, then mode 0 with the animation turn byte picking the
/// side of a facing behind. Control flag bits 0, 5 (the precise threshold)
/// and 8 (no turn) come and go; the throttle crosses its dead zone. A
/// grounded biped slides on the plane as the walk would move it. Jumps
/// launch at 8 (9 is refused: airborne), 40 and 72.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_biped_cyborg_turns_and_jumps() {
    let Some(image) = rig::image() else { return };
    let map = oracle::tags::open_map(image, "a10");
    let script = |t: usize, b: &mut Biped| {
        wander(t, b, 0.25);
        b.frame.animation_turn = match t {
            0..30 => 0,
            30..60 => 5,
            60..75 => 3,
            _ => 2,
        };
        b.frame.control_flags = u32::from(t % 2 == 1) | (u32::from(t % 7 == 3) << 5) | (u32::from(t % 11 == 5) << 8);
        b.frame.throttle = if t % 2 == 1 { [0.5, -0.2, 0.0] } else { [0.05, 0.05, 0.0] };
        if b.state.flags & biped::flag::AIRBORNE == 0 {
            b.frame.velocity[0] = 0.03;
            b.frame.velocity[1] = -0.01;
        }
    };
    run(
        image,
        Case {
            map: &map,
            tag: CYBORG,
            start: standing(),
            ticks: 90,
            globals: Globals::default(),
            script: &script,
            jumps: &|t| matches!(t, 8 | 9 | 40 | 72),
        },
    );
}

/// A player's jump: the stun penalty from the game globals and the super
/// jump cheat.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_biped_player_jump() {
    let Some(image) = rig::image() else { return };
    let map = oracle::tags::open_map(image, "a10");
    let mut start = standing();
    start.frame.player = 0xe100_0000;
    start.frame.stun = 0.6;
    let script = |t: usize, b: &mut Biped| wander(t, b, 0.0);
    run(
        image,
        Case {
            map: &map,
            tag: CYBORG,
            start,
            ticks: 240,
            globals: Globals { jump_penalty: 0.5, super_jump: true, ..Globals::default() },
            script: &script,
            jumps: &|t| t % 60 == 3,
        },
    );
}

/// A limp cyborg: its up turned onto the surface normal on the ground
/// (`acos` on the interpreter), upright while airborne, the normal moving
/// every ten ticks (one antiparallel: no axis).
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_biped_limp_settles() {
    let Some(image) = rig::image() else { return };
    let map = oracle::tags::open_map(image, "a10");
    let mut start = standing();
    start.frame.limp = true;
    let normals = [[0.6, 0.0, 0.8], [0.0, -0.28, 0.96], [0.0, 0.0, 1.0], [0.0, 0.0, -1.0], [-0.8, 0.0, 0.6], [0.0, 0.6, 0.8]];
    let script = |t: usize, b: &mut Biped| {
        b.state.normal = normals[(t / 10) % normals.len()];
        b.frame.at_rest = t % 3 == 0;
        if (40..45).contains(&t) {
            b.state.flags |= biped::flag::AIRBORNE;
        }
    };
    run(
        image,
        Case {
            map: &map,
            tag: CYBORG,
            start,
            ticks: 60,
            globals: Globals::default(),
            script: &script,
            jumps: &|t| t == 25,
        },
    );
}

/// A flood infection form (it turns freely and climbs): up turned toward a
/// floor's, a wall's and a ceiling's normal ten degrees a tick (the
/// ceiling's is antiparallel: the turn is about forward), forward square
/// to it, the facing square to up; jumps along a tilted up.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_biped_flood_infection_climbs() {
    let Some(image) = rig::image() else { return };
    let Some((map, tag)) = scene::find(image, &["c10", "c20", "d20", "d40", "c40", "b30"], "flood_infection") else {
        panic!("no flood_infection bipd on the maps tried");
    };
    let script = |t: usize, b: &mut Biped| {
        wander(t, b, 0.1);
        b.frame.animation_turn = if t % 20 < 10 { 0 } else { 4 };
        b.state.ground = if t < 5 { u32::MAX } else { 1 };
        b.state.normal = match t {
            0..25 => [0.6, 0.0, 0.8],
            25..45 => [0.0, 1.0, 0.0],
            45..60 => [0.0, 0.0, -1.0],
            _ => [0.0, 0.0, 1.0],
        };
    };
    run(
        image,
        Case {
            map: &map,
            tag: &tag,
            start: standing(),
            ticks: 90,
            globals: Globals::default(),
            script: &script,
            jumps: &|t| matches!(t, 30 | 70),
        },
    );
}

/// A sentinel (it flies): up square to forward and the world's up, banked
/// about forward, then turned toward a still desired facing from a
/// scripted forward and bank (straight up on two ticks).
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_biped_sentinel_banks() {
    let Some(image) = rig::image() else { return };
    let map = oracle::tags::open_map(image, "c10");
    let script = |t: usize, b: &mut Biped| {
        let a = 0.21 * t as f32;
        let z = 0.4 * (0.5 * t as f32).sin();
        b.frame.forward = [a.cos(), a.sin(), z];
        b.state.bank = 0.05 * t as f32 - 1.0;
        // Straight up on two ticks: no side vector.
        if t % 25 == 7 {
            b.frame.forward = [0.0, 0.0, 1.0];
        }
    };
    run(
        image,
        Case {
            map: &map,
            tag: "characters\\sentinel\\sentinel",
            start: standing(),
            ticks: 60,
            globals: Globals::default(),
            script: &script,
            jumps: &|_| false,
        },
    );
}

/// A sentinel flying its own facing (`0x480e0` to `0x483cf`, `0x3d320`):
/// it turns and pitches toward a facing above, then one behind it (the
/// yaw wraps past a half turn), then a wandering one, banking by the
/// throttle's x and y and pitched by its z; a kick to the angular
/// velocity every 17 ticks; control flag bit 5 (the precise threshold)
/// on some ticks; and from tick 120 still, facing almost its forward (the
/// held target).
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_biped_flying_sentinel_turns_and_banks() {
    let Some(image) = rig::image() else { return };
    let map = oracle::tags::open_map(image, "c10");
    let script = |t: usize, b: &mut Biped| {
        let f = &mut b.frame;
        f.desired_facing = match t {
            0..40 => [0.0, 1.0, 0.4],
            40..80 => [-1.0, -0.1, -0.3],
            80..120 => {
                let a = 0.29 * t as f32;
                [a.cos(), a.sin(), 0.3 * (0.4 * t as f32).sin()]
            }
            _ => {
                let w = f.forward;
                [w[0] + 0.01, w[1] - 0.02, w[2]]
            }
        };
        f.control_flags = u32::from(t % 9 == 4) << 5;
        if t < 120 {
            f.velocity = [0.02, 0.01, 0.0];
            f.throttle = match t % 4 {
                0 => [0.4, -0.2, 0.3],
                1 => [0.9, 0.3, -0.5],
                2 => [0.0, 0.0, 0.0],
                _ => [-0.6, 0.1, 0.0],
            };
            if t % 17 == 5 {
                f.angular = [0.02, -0.01, 0.05];
            }
        } else {
            f.velocity = [0.0; 3];
            f.throttle = [0.0; 3];
            if t == 120 {
                f.angular = [0.0; 3];
            }
        }
    };
    run(
        image,
        Case {
            map: &map,
            tag: "characters\\sentinel\\sentinel",
            start: standing(),
            ticks: 150,
            globals: Globals::default(),
            script: &script,
            jumps: &|_| false,
        },
    );
}
