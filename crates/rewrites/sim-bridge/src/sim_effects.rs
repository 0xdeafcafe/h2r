//! Effects, particles, contrails and decals, phase 6 of the simulation
//! rewrite (docs/rewrites/sim-effects/sim-effects.md; design docs/rewrites/sim-rewrite.md,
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
    fn decal_root_finishes_after_a_callee_stops_and_returns() {
        use runtime::{Dispatch, Event, Runner, Runtime, exec::HARNESS_EXIT, guest::Permissions};

        const ROOT: u32 = 0x17cc60;
        const CLOCK: u32 = 0x17ccd0;
        const CALLEE_CONTINUE: u32 = 0x300000;
        const STACK: u32 = 0x7f0800;
        const POOL: u32 = 0x600000;
        const DATA: u32 = 0x600800;
        const ROOT_HANDLE: u32 = 0x8100_0001;
        const CHILD_HANDLE: u32 = 0x8100_0002;

        let mut memory = Guest::new();
        memory.map_zeroed(0, 0x800000, Permissions::RWX).unwrap();
        memory.set_u32(STACK, HARNESS_EXIT).unwrap();
        memory.set_u32(0x4ea950, POOL).unwrap();
        memory.set_u32(POOL + 0x44, DATA).unwrap();
        memory.set_u32(POOL + 0x20, 16).unwrap();
        memory.set_u32(DATA + 0x40 + 0x38, ROOT_HANDLE).unwrap();
        memory.set_u32(DATA + 0x40 + 0x3c, CHILD_HANDLE).unwrap();
        memory.set_u8(DATA + 0x40 + 0x27, 0x6a).unwrap();
        memory.set_u32(DATA + 0x80 + 0x24, 0xff12_3456).unwrap();
        memory.set_u32(DATA + 0x80 + 0x3c, u32::MAX).unwrap();

        let mut dispatch = Dispatch::default();
        dispatch
            .register_generated_rust(CLOCK, |cpu, _, _| {
                assert_eq!(cpu.eax, ROOT_HANDLE);
                Ok(TransferAbi::stop(0))
            })
            .unwrap();
        dispatch
            .register_generated_rust(CALLEE_CONTINUE, |cpu, ctx, _| {
                cpu.eax = 0;
                ctx.memory().ret(cpu, 0)
            })
            .unwrap();
        let runtime = Runtime::new(memory, dispatch);
        let mut registry = Registry::new(Switches::defaults());
        registry
            .add(&hooks::from_fn("decal-root-test", |b| {
                b.snapshot(hooks::SnapshotPolicy::Stateless);
                let port = ports().find(|port| port.point.base == ROOT).unwrap();
                install_port(b, port);
                b.calls_guest_at(CLOCK, "DECAL_UPDATE_LIFETIME");
                Ok(())
            }))
            .unwrap();
        let plan = registry.build(&Base).unwrap();
        plan.install(&runtime).unwrap();

        let mut cpu = CpuAbi {
            esp: STACK,
            edx: ROOT_HANDLE,
            esi: 7,
            edi: 9,
            ..Default::default()
        };
        let mut ctx = ExecCtx::new(runtime.clone(), 1);
        let runner = Runner::default();
        let stop = runner.run(&mut cpu, &mut ctx, ROOT);
        assert_eq!(stop, TransferAbi::stop(0));
        assert_eq!(ctx.live_continuations().len(), 1);
        assert_eq!(
            runtime.memory().u32(DATA + 0x80 + 0x24).unwrap(),
            0xff12_3456
        );

        let done = runner.run(&mut cpu, &mut ctx, CALLEE_CONTINUE);
        assert!(matches!(ctx.event(done.event_id), Some(Event::HarnessExit)));
        assert!(ctx.live_continuations().is_empty());
        assert_eq!((cpu.esp, cpu.esi, cpu.edi), (STACK + 4, 7, 9));
        assert_eq!(
            runtime.memory().u32(DATA + 0x80 + 0x24).unwrap(),
            0x6a12_3456
        );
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
