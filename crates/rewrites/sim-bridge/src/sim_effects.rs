//! Effects, particles, contrails and decals, phase 6 of the simulation
//! rewrite (docs/engine/sim-effects.md; design docs/engine/sim-rewrite.md,
//! "Effects (phase 6)"). Always installed, with no switch.
//!
//! Every [`engine::sim_effects::Port`] gets its entry and return sites,
//! and the Rust answers each of them. A call outside what the port's
//! `supported` check describes (a float environment off the one the sim
//! runs in, an armed memory trap, a chain or emission loop past the
//! port's bound) is still the port's: it is counted by port name
//! ([`outside`]) and run. No call goes to the original. The ports keep no
//! state, so the feature adds no snapshot section.
//!
//! A port is checked by its differential test
//! (`engine/tests/sim_effects_differential.rs`: each entry and each return
//! site against the lifted original), not while the game runs. A port with
//! no return site is marked `replaces_guest`: its closure never transfers
//! to its own guest body, so the plan drops the lifted body. The others
//! keep it for their sites. [`crate::sim_native::SimNative`] calls
//! [`install`].
use engine::sim_effects::{Port, ports};
use hooks::Builder;
use std::collections::BTreeMap;
use std::sync::Mutex;

/// The label of the ports' implementations.
pub const EFFECTS: &str = "sim.native.effects";

/// Calls each port ran outside its `supported` check, by point name.
static OUTSIDE: Mutex<BTreeMap<&'static str, u64>> = Mutex::new(BTreeMap::new());

/// Every port's count of calls run outside its `supported` check, in
/// name order.
pub fn outside() -> Vec<(&'static str, u64)> {
    OUTSIDE.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(&k, &v)| (k, v)).collect()
}

fn count_outside(name: &'static str) {
    *OUTSIDE.lock().unwrap_or_else(|e| e.into_inner()).entry(name).or_default() += 1;
}

/// Install every port.
pub(crate) fn install(b: &mut Builder) {
    for &(_, calls) in engine::sim_effects::GUEST_CALL_LISTS {
        b.calls_guest_slice(calls);
    }
    for port in ports() {
        install_port(b, port);
    }
}

fn install_port(b: &mut Builder, port: &'static Port) {
    let hook = b
        .raw()
        .implement(port.point, EFFECTS, move |cpu, ctx, pc| {
            assert!(
                port.handles(pc),
                "{}: entered at {pc:#x}, not its entry or a return site",
                port.point.name
            );
            let mut mem = ctx.memory();
            if !(port.supported)(cpu, &mem, pc) {
                count_outside(port.point.name);
            }
            port.invoke(cpu, &mut mem, pc)
        })
        .resumes(port.sites)
        .context_only();
    if port.sites.is_empty() {
        hook.replaces_guest();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim_native::SimNative;
    use hooks::{Base, Registry, Switches};
    use runtime::{CpuAbi, Guest};

    #[test]
    fn every_port_installs_with_its_sites() {
        let mut registry = Registry::new(Switches::defaults());
        registry.add(&SimNative::for_tests()).unwrap();
        let plan = registry.build(&Base).unwrap();
        for port in ports() {
            let implement = plan.chains[&port.point.base].implement.as_ref().unwrap();
            assert_eq!(implement.label, EFFECTS, "{}", port.point.name);
            assert_eq!(implement.continuation_sites().0, port.sites);
            // A port with a return site resumes in the body's frame, so
            // the plan keeps the body lifted for it.
            assert_eq!(implement.replaces_guest(), port.sites.is_empty(), "{}", port.point.name);
        }
        // The manager keeps the "sim-native" section; it holds no bytes.
        assert!(plan.save_sections().iter().all(|(_, bytes)| bytes.is_empty()));
        // The old switch no longer parses.
        assert!(Switches::parse("impl.sim.native.effects").is_err());
    }

    #[test]
    fn a_call_outside_the_check_is_counted_and_answered_by_the_port() {
        let mut registry = Registry::new(Switches::defaults());
        registry.add(&SimNative::for_tests()).unwrap();
        let plan = registry.build(&Base).unwrap();
        // An unmasked MXCSR is outside the float checks; the empty guest
        // maps nothing, so the port faults rather than handing the call
        // to the original.
        let mut cpu = CpuAbi { mxcsr: 0, ..CpuAbi::default() };
        let empty = Guest::new();
        let port = ports().find(|p| !(p.supported)(&cpu, &empty, p.point.base)).unwrap();
        let rt = runtime::Runtime::new(Guest::new(), runtime::Dispatch::default());
        let mut ctx = runtime::ExecCtx::new(rt, 1);
        let before = outside().iter().find(|(n, _)| *n == port.point.name).map_or(0, |e| e.1);
        let hook = plan.chains[&port.point.base].implement.as_ref().unwrap();
        let hooks::Run::Implement(run) = &hook.run else { unreachable!() };
        let _ = run(&mut cpu, &mut ctx, port.point.base);
        let after = outside().iter().find(|(n, _)| *n == port.point.name).map_or(0, |e| e.1);
        assert_eq!(after, before + 1, "{}", port.point.name);
    }
}
