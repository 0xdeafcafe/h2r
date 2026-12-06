//! The Halo 1 physics oracle, one case per vehicle type: ignored,
//! disc-only (`H1_ISO`). docs/rewrites/h1-physics.md, slice 2.
//!
//! Each case runs the type's control routine (the target of the jump table
//! at `0x39cf8` in the vehicle update `0x39450`) with scripted inputs, so
//! stages 2 and 3 of the vehicle step run as Halo 1 runs them: the routine
//! fills the powered mass point inputs and calls the physics entry
//! (`0x84d40`). The head of `0x39450` (driver throttle to the vehicle's
//! speed and turn words) and its tail (`0x37330`, `0x369f0`, `0x37520`,
//! `0x35630`) are not run: the scripted words stand for the head's output
//! (docs/rewrites/notes/2026-12-06-h1-physics-census.md, "The vehicle
//! update on the rig").
//!
//! `cargo xtask test -p sim-h1 --disc -E 'test(h1_oracle_control)'`

// Each case binary uses part of the rig.
#[allow(dead_code)]
mod oracle;

use oracle::rig::{self, say};
use oracle::world::Plane;
use oracle::{Control, Pose, Scene, Tick, tags};

/// Object words the type routines read in place of the driver's throttle
/// (written by the head of `0x39450`): the speed `+0x42c` (`0x391c0`,
/// `0x392e0`, `0x38ac0`), the turn `+0x434` (`0x391c0` scales it to a steer
/// angle, `0x392e0` splits it between the treads), and the unit's forward
/// throttle `+0x228` (`0x37ff0` reads it directly).
const SPEED: u32 = 0x42c;
const TURN: u32 = 0x434;
const THROTTLE: u32 = 0x228;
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

/// `TICKS` ticks of `tag` on `map` under its type's control routine.
fn run(image: &'static rig::H1Image, map: &str, tag: &str, kind: u16, height: f32) -> Vec<Tick> {
    let m = tags::open_map(image, map);
    let vehi = m.find(tags::group(b"vehi"), tag).unwrap_or_else(|| panic!("no vehi {tag} on {map}"));
    assert_eq!(tags::u16_at(&m, vehi, TYPE), kind, "{tag}: the type word");
    let control = Control::of(kind).expect("a type with a routine");
    let max = f32::from_bits(tags::u32_at(&m, vehi, MAX_SPEED));
    let mut scene = Scene::new(image, &m, tag, start(height), Plane::ground(0.0), TICK_CONTROL);
    let mut out = Vec::with_capacity(TICKS);
    for tick in 0..TICKS {
        // Full throttle and a quarter turn, written each tick as the head
        // of the update would.
        scene.set_f32(THROTTLE, 1.0);
        scene.set_f32(SPEED, max);
        scene.set_f32(TURN, 0.25);
        match scene.tick_control(control) {
            Ok(t) => out.push(t),
            Err(e) => {
                let answered: Vec<String> =
                    scene.machine.answered.iter().map(|(a, n)| format!("{a:#x} x{n}")).collect();
                panic!("{tag} ({control:?}) tick {tick}: {e}; answered {}", answered.join(", "));
            }
        }
    }
    say(format!(
        "{map} {tag} ({control:?}, max speed {max}): {} mass points; {} gathers, {} tests, {} rays, {} interpreter steps",
        scene.points, scene.calls.gathers, scene.calls.tests, scene.calls.rays, scene.machine.steps
    ));
    out
}

/// Runs the case twice, prints its trajectory and checks the two runs are
/// bit-identical and every pose is finite.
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

/// A negative radius: `0x37f80` takes `0x37760`.
#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_oracle_control_flying_banshee() {
    case("b40", "vehicles\\banshee\\banshee", 5, 3.0);
}

/// A positive radius: `0x37f80` takes `0x37ab0`.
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
