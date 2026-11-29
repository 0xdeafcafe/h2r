//! Register-level ports of the slide sweep (`0x211060`) and the variant
//! dispatcher (`0x212380`). Each body replays retail register for register;
//! its guest calls run as runner continuations resumed at the retail site
//! after each (docs/engine/collision-queries.md).
use crate::sim_native::COLLISION;
use guest_layout::points;
use hooks::Builder;
use runtime::{CpuAbi, ExecCtx, GuestFault, TransferAbi};
use sim_collision::clusters::abi::slide_sweep;

macro_rules! port {
    ($name:ident, $label:literal, $($module:ident)::+) => {
        fn $name(cpu: &mut CpuAbi, ctx: &mut ExecCtx, pc: u32) -> Result<TransferAbi, GuestFault> {
            let transfer = {
                let mut mem = ctx.memory();
                $($module)::+::run(cpu, &mut mem, pc)?
            };
            crate::port_callout::finish(cpu, ctx, transfer, $($module)::+::SITES, $label, move |cpu, ctx, site| {
                $name(cpu, ctx, site)
            })
        }
    };
}

port!(slide_sweep_port, "SLIDE_SWEEP", slide_sweep);

/// Install the ports and declare the guest functions they call.
pub(crate) fn install(b: &mut Builder) {
    b.calls_guest_at(slide_sweep::CHECK_SELF, "slide-sweep-check-self");
    b.calls_guest_at(slide_sweep::CHECK_OTHER, "slide-sweep-check-other");
    b.calls_guest(&points::SIM_COLLISION_QUERY);
    b.calls_guest(&points::COLLISION_LOCATION);
    b.raw().implement(&points::SLIDE_SWEEP, COLLISION, slide_sweep_port).optional().replaces_guest();
}
