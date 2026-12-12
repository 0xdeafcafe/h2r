//! The display-surface pair `DISPLAY_REFRESH` and `DISPLAY_CENTRE`
//! ([`sim_collision_bridge::clusters::display_layout`]): register-exact
//! bodies whose guest calls finish through runner continuations.
use crate::sim_native::COLLISION;
use guest_layout::points;
use hooks::Builder;
use runtime::{CpuAbi, ExecCtx, GuestFault, TransferAbi};
use sim_collision_bridge::clusters::display_layout as d;

macro_rules! port {
    ($name:ident, $label:literal, $run:path, $sites:path) => {
        fn $name(cpu: &mut CpuAbi, ctx: &mut ExecCtx, pc: u32) -> Result<TransferAbi, GuestFault> {
            let transfer = {
                let mut mem = ctx.memory();
                $run(cpu, &mut *mem, pc)?
            };
            crate::port_callout::finish(cpu, ctx, transfer, $sites, $label, move |cpu, ctx, site| {
                $name(cpu, ctx, site)
            })
        }
    };
}

port!(refresh, "DISPLAY_REFRESH", d::refresh::run, d::refresh::SITES);
port!(centre, "DISPLAY_CENTRE", d::centre::run, d::centre::SITES);

pub(crate) fn install(b: &mut Builder) {
    for &(addr, name) in d::CALLEES {
        b.calls_guest_at(addr, name);
    }
    b.raw().implement(&points::DISPLAY_REFRESH, COLLISION, refresh).optional().replaces_guest();
    b.raw().implement(&points::DISPLAY_CENTRE, COLLISION, centre).optional().replaces_guest();
}
