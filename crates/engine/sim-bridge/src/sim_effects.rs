//! Effects, particles and contrails, phase 6 of the simulation
//! rewrite (docs/engine/sim-effects/sim-effects.md; design docs/engine/sim-rewrite.md,
//! "Effects (phase 6)"). Always installed, with no switch.
//!
//! Each port starts at its function entry and finishes in Rust. Guest
//! callouts return to Rust continuations that work from the retail frame.
//! Calls outside a port's `supported` check are counted and still run in
//! Rust. The differential tests compare each segment with the original.
use engine::sim_effects::{Port, ports};
use hooks::Builder;
use runtime::{CpuAbi, ExecCtx, GuestFault, TransferAbi};
use std::collections::BTreeMap;
use std::sync::Mutex;

/// The label of the ports' implementations.
pub const EFFECTS: &str = "sim.native.effects";

/// Calls each port ran outside its `supported` check, by point name.
static OUTSIDE: Mutex<BTreeMap<&'static str, u64>> = Mutex::new(BTreeMap::new());

/// Every port's count of calls run outside its `supported` check, in
/// name order.
pub fn outside() -> Vec<(&'static str, u64)> {
    OUTSIDE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .map(|(&k, &v)| (k, v))
        .collect()
}

fn count_outside(name: &'static str) {
    *OUTSIDE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry(name)
        .or_default() += 1;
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
    b.raw()
        .implement(port.point, EFFECTS, move |cpu, ctx, pc| {
            assert_eq!(pc, port.point.base, "{}", port.point.name);
            run_port(port, cpu, ctx, pc)
        })
        .context_only()
        .replaces_guest();
}

fn run_port(
    port: &'static Port,
    cpu: &mut CpuAbi,
    ctx: &mut ExecCtx,
    pc: u32,
) -> Result<TransferAbi, GuestFault> {
    let transfer = {
        let mut mem = ctx.memory();
        if !(port.supported)(cpu, &mem, pc) {
            count_outside(port.point.name);
        }
        port.invoke(cpu, &mut mem, pc)?
    };
    crate::port_callout::finish(
        cpu,
        ctx,
        transfer,
        port.sites,
        port.point.name,
        move |cpu, ctx, site| run_port(port, cpu, ctx, site),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim_native::SimNative;
    use hooks::{Base, Registry, Switches};
    use runtime::Guest;

    #[test]
    fn every_port_replaces_its_guest_body() {
        let mut registry = Registry::new(Switches::defaults());
        registry.add(&SimNative::for_tests()).unwrap();
        let plan = registry.build(&Base).unwrap();
        for port in ports() {
            let implement = plan.chains[&port.point.base].implement.as_ref().unwrap();
            assert_eq!(implement.label, EFFECTS, "{}", port.point.name);
            assert_eq!(implement.continuation_sites(), (&[][..], &[][..]));
            assert!(implement.replaces_guest(), "{}", port.point.name);
        }
        let entries = ports().map(|port| port.point.base).collect();
        assert_eq!(plan.replaced(&entries).len(), ports().count());
        // The manager keeps the "sim-native" section; it holds no bytes.
        assert!(
            plan.save_sections()
                .iter()
                .all(|(_, bytes)| bytes.is_empty())
        );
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
        let mut cpu = CpuAbi {
            mxcsr: 0,
            ..CpuAbi::default()
        };
        let empty = Guest::new();
        let port = ports()
            .find(|p| !(p.supported)(&cpu, &empty, p.point.base))
            .unwrap();
        let rt = runtime::Runtime::new(Guest::new(), runtime::Dispatch::default());
        let mut ctx = runtime::ExecCtx::new(rt, 1);
        let before = outside()
            .iter()
            .find(|(n, _)| *n == port.point.name)
            .map_or(0, |e| e.1);
        let hook = plan.chains[&port.point.base].implement.as_ref().unwrap();
        let hooks::Run::Implement(run) = &hook.run else {
            unreachable!()
        };
        let _ = run(&mut cpu, &mut ctx, port.point.base);
        let after = outside()
            .iter()
            .find(|(n, _)| *n == port.point.name)
            .map_or(0, |e| e.1);
        assert_eq!(after, before + 1, "{}", port.point.name);
    }
}
