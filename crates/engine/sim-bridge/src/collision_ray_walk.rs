//! `SIM_MOPP_RAY` `0x3009e0`, the float MOPP ray interpreter: a
//! register-exact port that answers every caller (the setup `0x301800`'s
//! Rust arm no longer reaches it, the wrapper `0x301720`'s, and its own
//! nested calls). Each call the body makes runs as a runner continuation
//! resumed at the retail site after it
//! ([`sim_collision_bridge::mopp::walk_ray`]): the nested interpreter is
//! this hook again, and the optional filter, the collection's child method
//! and the child's ray method are guest code reached through the vtables
//! the VM names (their targets are dynamic, so no declared guest call
//! covers them; the vtables keep them in the lift).
use crate::sim_native::COLLISION;
use guest_layout::points;
use hooks::Builder;
use runtime::{CpuAbi, ExecCtx, GuestFault, TransferAbi};
use sim_collision_bridge::mopp::walk_ray;

fn mopp_ray_walk(cpu: &mut CpuAbi, ctx: &mut ExecCtx, pc: u32) -> Result<TransferAbi, GuestFault> {
    let transfer = {
        let mut mem = ctx.memory();
        walk_ray::run(cpu, &mut *mem, pc)?
    };
    crate::port_callout::finish(cpu, ctx, transfer, walk_ray::SITES, "SIM_MOPP_RAY", move |cpu, ctx, site| {
        mopp_ray_walk(cpu, ctx, site)
    })
}

/// Install the interpreter's port.
pub(crate) fn install(b: &mut Builder) {
    b.raw()
        .implement(&points::SIM_MOPP_RAY, COLLISION, mopp_ray_walk)
        .optional()
        .replaces_guest();
}
