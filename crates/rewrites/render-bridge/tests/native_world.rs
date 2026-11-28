//! The `native-world` feature (docs/graphics/native-renderer.md): its plan
//! places no layer draw hook, its snapshot policy is a section, and its
//! scene hooks run on a second executor.
#![cfg(feature = "native-render")]

use render_bridge::native_world::{self, NativeWorld};
use hooks::plan::Base;
use hooks::{Registry, Switches};

#[test]
fn world_draws_without_a_guest_layer_draw_hook() {
    let mut r = Registry::new(Switches::parse("").unwrap());
    assert!(r.add(&NativeWorld).unwrap());
    let plan = r.build(&Base).unwrap();
    assert!(!plan.chains.values().any(|c| c.point.name == "LAYER_DRAW"));
}

/// Its section holds no bytes.
#[test]
fn its_snapshot_policy_is_a_section() {
    for (switches, policy) in [
        ("", "section"),
    ] {
        let mut r = Registry::new(Switches::parse(switches).unwrap());
        assert!(r.add(&NativeWorld).unwrap());
        let plan = r.build(&Base).unwrap();
        let policies: Vec<_> = plan
            .snapshot
            .iter()
            .map(|f| (f.id, f.policy.name()))
            .collect();
        assert_eq!(policies, vec![(native_world::ID, policy)], "{switches:?}");
        assert!(plan.snapshot_blockers().is_empty(), "{switches:?}");
    }
}

/// The plan text with the native world alone.
fn plan_text(switches: &str) -> String {
    let mut r = Registry::new(Switches::parse(switches).unwrap());
    r.add(&NativeWorld).unwrap();
    r.build(&Base).unwrap().text()
}

#[test]
fn it_is_on_by_default() {
    assert!(native_world::on(&Switches::parse("").unwrap()));
    let text = plan_text("");
    assert!(text.contains("native_world_visible_sections"), "{text}");
}

#[test]
fn the_world_build_places_only_context_only_scene_hooks() {
    let labels = ["native_world_visible_sections", "native_world_resident_row", "native_world_shader_states"];
    for (settings, enabled) in [("", true)] {
        let mut r = Registry::new(Switches::parse(settings).unwrap());
        r.add(&NativeWorld).unwrap();
        let plan = r.build(&Base).unwrap();
        let text = plan.text();
        for label in labels {
            assert_eq!(text.contains(label), enabled, "{settings}: {label}");
        }
        assert!(plan.chains.values().all(|c| c.render_thread().is_ok()));
    }
}
