//! The Halo 1 physics oracle: ignored, disc-only (`H1_ISO`).
//!
//! `cargo xtask test -p sim-h1 --disc -E 'test(h1_oracle)'` with the disc in
//! `disc/` runs these; without the disc each passes with a notice.

// Each case binary uses part of the rig.
#[allow(dead_code)]
mod oracle;

use oracle::rig::{self, say};
use oracle::world::Plane;
use oracle::{Pose, Scene, Tick, tags};

/// The map and tag the first oracle case runs: the Covenant gun turret, a
/// turret-type vehicle (type word 6) with a `phys` tag of mass points.
const MAP: &str = "a50";
const TURRET: &str = "vehicles\\c gun turret\\c gun turret";
/// The x87 control word the tick runs under: 53-bit precision, round to
/// nearest, every exception masked (docs/rewrites/h1-physics.md, "Oracle").
const TICK_CONTROL: u16 = 0x027f;
const TICKS: usize = 120;

fn drop_pose(height: f32) -> Pose {
    Pose {
        position: [0.0, 0.0, height],
        velocity: [0.0; 3],
        forward: [1.0, 0.0, 0.0],
        up: [0.0, 0.0, 1.0],
        angular: [0.0; 3],
    }
}

/// The turret dropped from `height` onto the ground plane, `TICKS` ticks.
/// Returns the trajectory, and the control-word changes the run made.
fn run(image: &'static rig::H1Image, control: u16, height: f32) -> (Vec<Tick>, Vec<(u32, u16)>, Vec<String>) {
    let map = tags::open_map(image, MAP);
    let vehi = map.find(tags::group(b"vehi"), TURRET).expect("the turret's vehi tag");
    assert_eq!(tags::u16_at(&map, vehi, 0x2f4), 6, "the vehicle type word: a turret");
    let mut scene = Scene::new(image, &map, TURRET, drop_pose(height), Plane::ground(0.0), control);
    let mut ticks = Vec::new();
    for tick in 0..TICKS {
        match scene.tick() {
            Ok(t) => ticks.push(t),
            Err(e) => {
                for w in &scene.machine.mem.watches {
                    say(format!("{} reads {:x?}", w.name, w.reads));
                }
                panic!("tick {tick}: {e}");
            }
        }
    }
    let reads = scene
        .machine
        .mem
        .watches
        .iter()
        .map(|w| format!("{}: read {:x?}, written {:x?}", w.name, w.reads, w.writes))
        .collect();
    say(format!(
        "{TURRET}: {} mass points; over {TICKS} ticks {} gathers, {} tests, {} rays, {} interpreter steps",
        scene.points, scene.calls.gathers, scene.calls.tests, scene.calls.rays, scene.machine.steps
    ));
    (ticks, scene.machine.control.clone(), reads)
}

#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_turret_falls_onto_a_plane() {
    let Some(image) = rig::image() else { return };
    let (a, control, reads) = run(image, TICK_CONTROL, 2.0);
    let (b, _, _) = run(image, TICK_CONTROL, 2.0);

    say(format!("x87 control word at entry {TICK_CONTROL:#06x}; changes during {TICKS} ticks: {control:x?}"));
    assert!(control.is_empty(), "the tick wrote the x87 control word: {control:x?}");
    for r in reads {
        say(r);
    }
    for (i, t) in a.iter().enumerate() {
        if i % 10 == 0 || i == TICKS - 1 {
            let p = &t.pose;
            say(format!(
                "tick {i:3} pos {:?} vel {:?} | point 0 at {:?} depth {:?} flags {:#x} material {}",
                p.position,
                p.velocity,
                t.points[0].position(),
                t.points[0].depth(),
                t.points[0].flags(),
                t.points[0].material()
            ));
        }
    }

    // The turret falls, reaches the plane and is held above it.
    let last = &a[TICKS - 1].pose;
    assert!(a[0].pose.position[2] < 2.0, "it falls");
    assert!(last.position[2] > 0.0 && last.position[2] < 1.0, "it rests above the plane: {:?}", last.position);
    assert!(last.velocity.iter().all(|v| v.abs() < 0.01), "it has come to rest: {:?}", last.velocity);
    // Two runs are identical, to the bit.
    assert_eq!(a.len(), b.len());
    for (i, (x, y)) in a.iter().zip(&b).enumerate() {
        assert_eq!(x.bits(), y.bits(), "tick {i} differs between two runs");
    }
    say("two runs are bit-identical".into());
}

#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_precision_changes_the_trajectory() {
    let Some(image) = rig::image() else { return };
    let (base, _, _) = run(image, TICK_CONTROL, 2.0);
    for (name, word) in [("64-bit precision", 0x037f_u16), ("24-bit precision", 0x007f)] {
        let (other, _, _) = run(image, word, 2.0);
        let first = base.iter().zip(&other).position(|(x, y)| x.bits() != y.bits());
        say(format!("{name} ({word:#06x}) against 0x027f: first differing tick {first:?}"));
    }
}
