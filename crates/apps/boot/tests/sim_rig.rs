//! Simulation checks on the sim rig (docs/apps/boot/sim-rig.md): the played
//! game's tick in this process, on a fixture, with no window, renderer,
//! audio, kernel or image build.
//!
//! Disc tier: each test is ignored by default and needs the XBE and its
//! fixture (`disc/sim-rig/<name>.h2snap`); without either it skips.
//!
//! ```sh
//! cargo xtask test -p boot --disc -E 'test(walk)'
//! ```
//!
//! A new check is one function: open the rig on a fixture, set the pad, run
//! frames, read the state back.

use boot::sim_rig::{Body, Pad, Rig};

#[path = "sim_rig/mopp_tree_construction.rs"]
mod mopp_tree_construction;

/// Multiplayer Cyclotron, the local player spawned and standing on the
/// ground, nothing held (`h2 agent state save cyclotron`).
const CYCLOTRON: &str = "cyclotron";

/// The rig on `fixture`, or `None` to skip; a rig that will not open fails
/// the test with its reason.
fn rig(fixture: &str) -> Option<Rig> {
    Rig::find(fixture).map(|r| r.unwrap_or_else(|e| panic!("the sim rig on {fixture}: {e}")))
}

fn player(rig: &Rig) -> Body {
    rig.local_unit(0)
        .unwrap_or_else(|e| panic!("{e}"))
        .expect("the fixture has a local player with a unit")
}

fn frames(rig: &mut Rig, n: u32) {
    for _ in 0..n {
        let tick = rig.ticks();
        rig.frame().unwrap_or_else(|e| panic!("tick {tick}: {e}"));
    }
}

fn horizontal(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt()
}

#[test]
#[ignore = "disc tier: needs the XBE and the cyclotron fixture"]
fn walk_standing_still_on_ground_stays_grounded() {
    let Some(mut rig) = rig(CYCLOTRON) else { return };
    let start = player(&rig);
    assert_eq!(start.airborne, Some(false), "the fixture's player must start on the ground: {start:?}");
    rig.set_pad(Pad::default());
    frames(&mut rig, 30);
    let end = player(&rig);
    assert_eq!(end.airborne, Some(false), "a second standing still left the player airborne: {start:?} -> {end:?}");
    let moved = horizontal(start.position, end.position);
    assert!(moved < 0.05, "a second standing still moved the player {moved} units: {start:?} -> {end:?}");
    assert!((end.position[2] - start.position[2]).abs() < 0.05, "the player rose or fell: {start:?} -> {end:?}");
}

#[test]
#[ignore = "disc tier: needs the XBE and the cyclotron fixture"]
fn walk_left_stick_moves_the_player() {
    let Some(mut rig) = rig(CYCLOTRON) else { return };
    let start = player(&rig);
    rig.set_pad(Pad::forward());
    frames(&mut rig, 30);
    let end = player(&rig);
    let moved = horizontal(start.position, end.position);
    // Retail walks about two world units a second; half a unit is far
    // below that and far above any drift.
    assert!(moved > 0.5, "a second of left stick moved the player {moved} units: {start:?} -> {end:?}");
    assert_eq!(end.airborne, Some(false), "walking left the player airborne: {end:?}");
}
