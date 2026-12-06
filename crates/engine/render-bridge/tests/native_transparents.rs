//! The sorted geometry hook runs on the render thread.
#![cfg(feature = "native-render")]

use hooks::plan::Base;
use hooks::{Registry, Switches};
use render_bridge::native_transparents::{self, NativeTransparents};

/// On too: what it holds lasts one view and changes no guest memory.
#[test]
fn on_its_snapshot_policy_is_stateless() {
    let mut r = Registry::new(Switches::defaults());
    assert!(r.add(&NativeTransparents).unwrap());
    let plan = r.build(&Base).unwrap();
    let policies: Vec<_> = plan
        .snapshot
        .iter()
        .map(|f| (f.id, f.policy.name()))
        .collect();
    assert_eq!(policies, vec![(native_transparents::ID, "stateless")]);
}

#[test]
fn the_sorted_handler_runs_on_the_render_thread() {
    let mut r = Registry::new(Switches::defaults());
    assert!(r.add(&NativeTransparents).unwrap());
    let plan = r.build(&Base).unwrap();
    let text = plan.text();
    assert!(text.contains("native_transparents_entry"), "{text}");
    let chain = plan.chains.values().find(|c| c.point.name == "TRANSPARENT_GEOMETRY").unwrap();
    assert!(!chain.needs_shadow());
    assert!(chain.implement.as_ref().is_some_and(|h| h.replaces_guest()), "no case runs the guest handler");
    assert!(chain.render_thread().is_ok());
}
