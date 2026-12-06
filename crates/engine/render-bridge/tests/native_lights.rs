//! The native lights' feature and the light layers' slots.
#![cfg(feature = "native-render")]
use hooks::plan::Base;
use hooks::{Registry, Switches};
use render_bridge::native_lights::{self, NativeLights};

/// The one frame draws the lights itself: the feature places no guest hook.
#[test]
fn it_places_no_guest_hook() {
    let mut r = Registry::new(Switches::parse("").unwrap());
    assert!(r.add(&NativeLights).unwrap());
    let plan = r.build(&Base).unwrap();
    assert!(plan.chains.is_empty(), "{}", plan.text());
}

/// Placed, its section (no bytes) forgets the slots' visibility counts at a
/// load.
#[test]
fn placed_its_snapshot_policy_is_a_section() {
    let mut r = Registry::new(Switches::parse("").unwrap());
    assert!(r.add(&NativeLights).unwrap());
    let plan = r.build(&Base).unwrap();
    let policies: Vec<_> = plan
        .snapshot
        .iter()
        .map(|f| (f.id, f.policy.name()))
        .collect();
    assert_eq!(policies, vec![(native_lights::ID, "section")]);
    assert!(plan.snapshot_blockers().is_empty());
}

#[test]
fn the_light_layers_draw_in_slots_4_and_10() {
    assert_eq!(native_lights::LIGHT_SLOT.number(), Some(4));
    assert_eq!(native_lights::FIRST_PERSON_SLOT.number(), Some(10));
    assert_eq!(native_lights::SCENE_PASSES, [10, 11, 14, 12, 13]);
    // The light frame is a cut producer: its guest body never runs.
    assert!(render_bridge::cut::CUTS.iter().any(|c| c.name == "dynamic_lights" && c.entry == 0x0003_1c80));
}
