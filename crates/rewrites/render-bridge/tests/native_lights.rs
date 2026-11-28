//! Context-only admission inside the original light layers.
#![cfg(feature = "native-render")]
use hooks::plan::Base;
use hooks::{Registry, Switches};
use render_bridge::native_lights::{self, NativeLights};

#[test]
fn its_chains_run_on_the_render_thread() {
    let mut r = Registry::new(Switches::parse("").unwrap());
    assert!(r.add(&NativeLights).unwrap());
    let plan = r.build(&Base).unwrap();
    let text = plan.text();
    // Only the light layers' end is observed; the light passes, their item
    // lists, the first-person lights, the object shadows and the layer
    // draws run as Rust or not at all.
    for gone in [
        "native_lights_geometry",
        "native_lights_items",
        "native_lights_passes",
        "native_lights_first_person",
        "native_lights_additional_casters",
        "native_lights_object_shadow",
        "native_lights_layer",
        "native_lights_begin",
    ] {
        assert!(!text.contains(gone), "{gone}: {text}");
    }
    let chain = plan
        .chains
        .values()
        .find(|c| c.point.name == "LAYER_END")
        .expect("placed at LAYER_END");
    assert!(!chain.needs_shadow(), "nothing after the body");
    assert!(chain.render_thread().is_ok());
}

#[test]
fn render_timing_on_places_nothing() {
    let mut r = Registry::new(Switches::parse("render-timing").unwrap());
    r.add(&NativeLights).unwrap();
    let plan = r.build(&Base).unwrap();
    let text = plan.text();
    assert!(!text.contains("native_lights"), "{text}");
    // Nothing placed, nothing held: no snapshot blocker.
    assert!(plan.snapshot_blockers().is_empty());
}

/// Placed, its section (no bytes) forgets the open run and the pending
/// light at a load.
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
fn light_walk_follows_the_master_switch_with_context_only_chains() {
    use native_lights::walk::{self, NativeLightWalk};
    for (spec, enabled) in [
        ("", true),
        ("impl.render=off", true),
    ] {
        let switches = Switches::parse(spec).unwrap();
        assert_eq!(walk::on(&switches), enabled);
        let mut r = Registry::new(switches);
        r.add(&NativeLightWalk).unwrap();
        let plan = r.build(&Base).unwrap();
        assert_eq!(plan.text().contains("light walk result"), enabled);
        for chain in plan.chains.values() {
            assert!(chain.render_thread().is_ok());
        }
    }
}

#[test]
fn the_light_layers_draw_in_slots_4_and_10() {
    assert_eq!(native_lights::LIGHT_SLOT.number(), Some(4));
    assert_eq!(native_lights::FIRST_PERSON_SLOT.number(), Some(10));
    assert_eq!(native_lights::SCENE_PASSES, [10, 11, 14, 12, 13]);
    // The light frame is a cut producer: its guest body never runs.
    assert!(render_bridge::cut::CUTS.iter().any(|c| c.name == "dynamic_lights" && c.entry == 0x0003_1c80));
}
