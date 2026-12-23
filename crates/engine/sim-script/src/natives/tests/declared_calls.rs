//! The declared guest calls (`natives::GUEST_CALLS`) cover every call a body
//! hands the host: the evaluators that made them are replaced, so the lift
//! keeps a callee only when it is declared, and an undeclared one runs as
//! interpreted pruned code (docs/recompiler/emit/lift-pruning.md,
//! "Reachability").
use super::*;
use std::collections::BTreeSet;

fn declared() -> BTreeSet<u32> {
    crate::natives::GUEST_CALLS.iter().flat_map(|(_, l)| l.iter().copied()).collect()
}

/// The areas whose bodies make guest calls.
fn calling_specs() -> impl Iterator<Item = &'static Spec> {
    [
        crate::natives::calls::SPECS,
        crate::natives::cinematic_calls::SPECS,
        sound::SPECS,
        crate::natives::guest_calls::SPECS,
        crate::natives::hand_calls::SPECS,
        crate::natives::cs_commands::SPECS,
    ].into_iter().flatten()
}

/// Every call each body makes for a few argument sets: the entry, the entry
/// run after it, and the callback the `*_containing` loop is handed.
#[test]
fn every_guest_call_a_body_makes_is_declared() {
    let declared = declared();
    let mut made = 0;
    for spec in calling_specs() {
        for word in [1u32, 0, 0x0001_0005, 0x0005_0002] {
            let mut m = Mock::default();
            let args = vec![Cell(word); 8];
            let _ = (spec.body)(&mut m, &args);
            for c in &m.sound_calls {
                made += 1;
                assert!(declared.contains(&c.entry), "{} calls {:#x}, not declared", spec.name, c.entry);
                if let sound::SoundThen::ThenIfZero { entry, .. } = c.then {
                    assert!(declared.contains(&entry), "{} calls {entry:#x} after, not declared", spec.name);
                }
                if c.entry == 0x0029_ff60 {
                    let callback = c.stack[0];
                    assert!(declared.contains(&callback), "{} pushes callback {callback:#x}, not declared", spec.name);
                }
            }
        }
    }
    assert!(made >= calling_specs().count(), "every calling body made a call");
}

/// Only the three calling areas build a guest call, so the test above sees
/// every one.
#[test]
fn no_other_area_hands_the_host_a_guest_call() {
    for (name, text) in [
        ("ai.rs", include_str!("../ai.rs")),
        ("camera.rs", include_str!("../camera.rs")),
        ("campaign.rs", include_str!("../campaign.rs")),
        ("cinematic.rs", include_str!("../cinematic.rs")),
        ("cs.rs", include_str!("../cs.rs")),
        ("function_variables.rs", include_str!("../function_variables.rs")),
        ("game.rs", include_str!("../game.rs")),
        ("generated.rs", include_str!("../generated.rs")),
        ("object.rs", include_str!("../object.rs")),
        ("player.rs", include_str!("../player.rs")),
        ("unit.rs", include_str!("../unit.rs")),
        ("volume.rs", include_str!("../volume.rs")),
        ("world.rs", include_str!("../world.rs")),
    ] {
        assert!(
            !text.contains("SoundCall::new") && !text.contains("sound_call("),
            "{name} hands the host a guest call: add its area to calling_specs and its callees to GUEST_CALLS"
        );
    }
}

/// Each area's list names each callee once.
#[test]
fn the_lists_hold_no_repeats() {
    for (module, list) in crate::natives::GUEST_CALLS {
        let set: BTreeSet<_> = list.iter().collect();
        assert_eq!(set.len(), list.len(), "{module}");
    }
}
