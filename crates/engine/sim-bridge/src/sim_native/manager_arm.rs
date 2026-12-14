//! A phase 1d segment: the Rust body answers it. A segment the body
//! declines panics, naming the entry `name`; no guest runs it.
use engine::sim_anim::manager::{self, arm};
use runtime::{CpuAbi, ExecCtx, GuestFault, TransferAbi};

pub(super) fn run(
    cpu: &mut CpuAbi,
    ctx: &mut ExecCtx,
    pc: u32,
    entry: u32,
    name: &str,
) -> Result<TransferAbi, GuestFault> {
    let transfer = if pc == manager::GRAPH_RECORD {
        let names = crate::world::graph_names();
        let mut ram = ctx.memory();
        let mut names = names.lock().unwrap_or_else(|e| e.into_inner());
        manager::run_graph_record(cpu, &mut ram, &mut names)
    } else if manager::is_event_consumer(entry) {
        let events = crate::world::animation_events();
        let mut ram = ctx.memory();
        let mut payloads = events.lock().unwrap_or_else(|e| e.into_inner());
        manager::run_event_consumer(cpu, &mut ram, pc, &mut payloads)
    } else if manager::uses_resource_state(entry) {
        let resources = crate::world::animation_resources();
        let mut ram = ctx.memory();
        let mut state = resources.lock().unwrap_or_else(|e| e.into_inner());
        manager::run_resource(cpu, &mut ram, pc, &mut state)
    } else {
        manager::run(cpu, &mut ctx.memory(), pc)
    };
    let Some(transfer) = transfer? else {
        let mem = ctx.memory();
        let stack = super::stack_words(|at| mem.u32(at).ok(), cpu.esp);
        let end = manager::bodies().find(|b| b.entry == entry).map(|b| b.end);
        return super::segment_declined(name, cpu, &mem, pc, entry, end, stack);
    };
    arm::answered(pc);
    Ok(transfer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim_native::{ANIM_INVALIDATE, SimNative};
    use engine::sim_anim::manager;
    use hooks::{Base, Registry, Switches};
    use runtime::{Dispatch, Guest, Runtime, guest::Permissions};
    use std::sync::atomic::{AtomicU64, Ordering};

    const DATA: u32 = 0x10000;
    const SP: u32 = DATA + 0x800;

    #[test]
    fn the_rust_answers_every_segment_and_never_enters_the_guest() {
        // The graph view just after its graph-element callback: save the
        // argument and return PC, then enter the resource lookup with the
        // callback's answer in ESI. No other test here records this entry.
        const VIEW: u32 = 0x1ddb40;
        const AFTER_CALLBACK: u32 = 0x1ddb60;
        const RESOURCE: u32 = 0x1dd7c0;
        const RETURN_TO: u32 = 0x1ddb6a;
        static GUEST: AtomicU64 = AtomicU64::new(0);
        let mut d = Dispatch::default();
        d.register_generated_rust(VIEW, |_, _, _| {
            GUEST.fetch_add(1, Ordering::Relaxed);
            panic!("the guest never runs an answerable segment")
        })
        .unwrap();
        d.register_resume(AFTER_CALLBACK, VIEW, AFTER_CALLBACK).unwrap();
        let body = manager::bodies().find(|b| b.entry == VIEW).unwrap();
        let mut g = Guest::new();
        g.map_zeroed(VIEW, body.end - VIEW, Permissions::RX).unwrap();
        g.map_zeroed(DATA, 0x1000, Permissions::RW).unwrap();
        let mut ctx = ExecCtx::new(Runtime::new(g, d), 1);
        let entry = CpuAbi {
            eip: AFTER_CALLBACK,
            esp: SP,
            eax: 0x123456,
            ebx: 0xabcdef01,
            ebp: 0x35,
            ..Default::default()
        };
        let counts = || {
            arm::stats()
                .into_iter()
                .find(|(pc, _)| *pc == VIEW)
                .map(|(_, s)| s)
                .unwrap_or_default()
        };
        let before = counts();
        for _ in 0..8 {
            let mut cpu = entry;
            let t = run(&mut cpu, &mut ctx, AFTER_CALLBACK, VIEW, "graph view").unwrap();
            assert_eq!(t, TransferAbi::call(RESOURCE, RETURN_TO));
            assert_eq!((cpu.esp, cpu.ecx, cpu.esi), (SP - 8, 0x35, 0x123456));
            assert_eq!(ctx.memory().u32(SP - 8).unwrap(), RETURN_TO);
            assert_eq!(ctx.memory().u32(SP - 4).unwrap(), 0xabcdef01);
        }
        assert_eq!(GUEST.load(Ordering::Relaxed), 0);
        assert_eq!(counts().answered, before.answered + 8);
    }

    #[test]
    fn sampling_view_resumes_in_rust_without_an_image_selector() {
        const VIEW: u32 = 0x1ddb40;
        const RESOURCE: u32 = 0x1dd7c0;
        const EXIT: u32 = 0x30000;
        let body = *super::super::ANIM_BODIES.iter().find(|b| b.point.base == VIEW).unwrap();
        let mut guest = Guest::new();
        // The runner executes only mapped text, so the callee and the
        // exit stub are mapped too (the callee shares the view's page).
        guest.map_zeroed(RESOURCE, VIEW + 0x50 - RESOURCE, Permissions::RX).unwrap();
        guest.map_zeroed(EXIT, 0x10, Permissions::RX).unwrap();
        guest.map_zeroed(DATA, 0x1000, Permissions::RW).unwrap();
        guest.set_u32(SP, 0xaabb_ccdd).unwrap(); // saved EBP
        guest.set_u32(SP + 4, EXIT).unwrap();
        guest.set_u8(DATA + 17, 3).unwrap();
        guest.set_u8(DATA + 19, 7).unwrap();
        guest.set_u16(DATA + 20, 21).unwrap();
        let mut dispatch = Dispatch::default();
        dispatch.register_generated_rust(RESOURCE, |cpu, ctx, _| {
            assert_eq!(cpu.ecx, 0x1350);
            assert_eq!(cpu.esi, DATA);
            let memory = ctx.memory();
            assert_eq!(memory.u32(cpu.esp + 4)?, 0x0001_ffff);
            cpu.eax = 0x123456;
            memory.ret(cpu, 4)
        }).unwrap();
        dispatch.register_generated_rust(EXIT, |_, _, _| Ok(TransferAbi::stop(0))).unwrap();
        let mut ctx = ExecCtx::new(Runtime::new(guest, dispatch), 1);
        let mut cpu = CpuAbi {
            eip: 0x1ddb60,
            esp: SP - 8,
            eax: DATA,
            ebx: 0x0001_ffff,
            ebp: 0x1350,
            edi: DATA + 0x200,
            ..Default::default()
        };
        // Off `impl.sim.anim-direct`: the call to the resource row goes to the
        // runner, which runs the callee registered here.
        let transfer = super::super::run_rows(body, Vec::new(), false, &mut cpu, &mut ctx, 0x1ddb60).unwrap();
        assert_ne!(transfer.resume_pc, 0x1ddb6a);
        let done = runtime::Runner::default().run_from(&mut cpu, &mut ctx, transfer);
        assert_eq!(done, TransferAbi::stop(0), "events: {:?}", ctx.take_events());
        let words = { let memory = ctx.memory(); [memory.u32(DATA + 0x200).unwrap(), memory.u32(DATA + 0x204).unwrap(), memory.u32(DATA + 0x208).unwrap()] };
        assert_eq!(words, [0x123456, DATA + 60, 0x0015_0307]);
        assert!(ctx.live_continuations().is_empty());
    }

    #[test]
    fn the_defaults_install_the_phase_1d_entries() {
        let mut registry = Registry::new(Switches::defaults());
        registry.add(&SimNative::for_tests()).unwrap();
        let plan = registry.build(&Base).unwrap();
        for entry in arm::ENTRIES {
            let hook = plan.chains[&entry].implement.as_ref().unwrap();
            assert_eq!(hook.label, crate::sim_native::ANIM, "{entry:#x}");
        }
        for (point, _) in ANIM_INVALIDATE {
            assert!(plan.chains.contains_key(&point.base));
        }
    }
}
