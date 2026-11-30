//! The `native-world` feature (docs/rewrites/native-render/native-renderer.md): the one
//! frame builds the world's lists itself, so its plan places no hook, and its
//! snapshot policy is a section.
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

/// It is on by default and places no guest hook: the guest's cluster and
/// placement record walks are never reached.
#[test]
fn it_is_on_by_default_and_places_no_hook() {
    assert!(native_world::on(&Switches::parse("").unwrap()));
    let mut r = Registry::new(Switches::parse("").unwrap());
    r.add(&NativeWorld).unwrap();
    let plan = r.build(&Base).unwrap();
    assert!(plan.chains.is_empty(), "{}", plan.text());
}
