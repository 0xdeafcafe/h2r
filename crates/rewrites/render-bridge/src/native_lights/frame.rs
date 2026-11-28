//! Shared refusal accounting and delegation for the remaining light leaf entries.

use engine::render::light_gather::Refusal;
use runtime::{CpuAbi, ExecCtx, GuestFault, TransferAbi};
use timeline::native::{SceneList, SceneListResult};

pub(super) fn refused(stage: SceneList, why: Refusal) {
    stage.count(SceneListResult::Fallback);
    stage.count(match why {
        Refusal::Memory => SceneListResult::Memory,
        Refusal::Layout => SceneListResult::Layout,
        Refusal::Unsupported => SceneListResult::Unsupported,
        Refusal::Residency => SceneListResult::Residency,
    });
}

/// The original at `addr`, for a call the body declines.
pub(super) fn original(
    cpu: &mut CpuAbi,
    ctx: &mut ExecCtx,
    addr: u32,
) -> Result<TransferAbi, GuestFault> {
    if let Some(original) = ctx.runtime().resolve_original(addr) {
        return Ok(original.invoke(cpu, ctx, addr));
    }
    let event = ctx.emit(runtime::Event::UnsupportedTarget {
        pc: cpu.eip,
        target: addr,
        kind: runtime::abi::JUMP,
        route: runtime::abi::ENTRY,
    });
    Ok(TransferAbi::fault(event))
}
