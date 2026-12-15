//! Dispatch the callouts of register-level ports and finish their retail
//! frames in Rust. The retail PC selects a Rust segment only.

use runtime::{CpuAbi, ExecCtx, GuestFault, TransferAbi, abi};

pub(crate) fn finish(
    cpu: &mut CpuAbi,
    ctx: &mut ExecCtx,
    transfer: TransferAbi,
    sites: &'static [u32],
    origin: &'static str,
    resume: impl FnOnce(&mut CpuAbi, &mut ExecCtx, u32) -> Result<TransferAbi, GuestFault>
    + Send
    + 'static,
) -> Result<TransferAbi, GuestFault> {
    let site = transfer.resume_pc;
    assert_ne!(transfer.route, abi::RESUME, "{origin}: generated resume");
    if transfer.kind != abi::CALL {
        return Ok(transfer);
    }
    assert!(
        sites.contains(&site),
        "{origin}: callout at unknown site {site:#x}"
    );

    // The segment already pushed the retail return PC. Replace that slot
    // with the runner's continuation token, leaving the arguments in place.
    let rt = ctx.runtime().clone();
    let stack = cpu.esp;
    cpu.esp = stack.wrapping_add(4);
    // The callee's frame in a tick row's nested timing (`timeline::nest`).
    let nest = timeline::nest::enter(timeline::nest::Kind::Guest, transfer.target_pc);
    let result = ctx.call_guest_named(
        cpu,
        &mut rt.memory(),
        transfer.target_pc,
        origin,
        move |cpu, ctx| {
            drop(nest);
            cpu.eip = site;
            resume(cpu, ctx, site)
        },
    );
    cpu.esp = stack;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use runtime::{Dispatch, Guest, Runner, Runtime, guest::Permissions};

    #[test]
    fn a_callee_returns_to_rust_with_arguments_and_callee_cleanup_intact() {
        const CALLEE: u32 = 0x1000;
        const RETAIL_SITE: u32 = 0x2000;
        const ARG: u32 = 0x3456;
        const STACK: u32 = 0x8100;

        let mut guest = Guest::new();
        guest.map_zeroed(CALLEE, 0x1000, Permissions::RX).unwrap();
        guest.map_zeroed(0x8000, 0x1000, Permissions::RW).unwrap();
        guest.set_u32(STACK, ARG).unwrap();
        let mut dispatch = Dispatch::default();
        dispatch
            .register_generated_rust(CALLEE, |cpu, ctx, _| {
                let memory = ctx.memory();
                assert_eq!(cpu.esp, STACK - 4);
                assert_eq!(memory.u32(cpu.esp + 4)?, ARG);
                cpu.eax = 2 * ARG;
                memory.ret(cpu, 4)
            })
            .unwrap();
        let mut ctx = ExecCtx::new(Runtime::new(guest, dispatch), 1);
        let mut cpu = CpuAbi {
            esp: STACK,
            ..CpuAbi::default()
        };
        let call = ctx.memory().call(&mut cpu, CALLEE, RETAIL_SITE).unwrap();
        let call = finish(
            &mut cpu,
            &mut ctx,
            call,
            &[RETAIL_SITE],
            "port callout test",
            |cpu, _, site| {
                assert_eq!(site, RETAIL_SITE);
                assert_eq!(cpu.eip, RETAIL_SITE);
                assert_eq!(cpu.eax, 2 * ARG);
                assert_eq!(cpu.esp, STACK + 4);
                Ok(TransferAbi::stop(0))
            },
        )
        .unwrap();
        assert_ne!(call.resume_pc, RETAIL_SITE);
        let done = Runner::default().run_from(&mut cpu, &mut ctx, call);
        assert_eq!(done, TransferAbi::stop(0));
        assert!(ctx.live_continuations().is_empty());
    }
}
