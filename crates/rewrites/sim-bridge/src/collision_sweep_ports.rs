//! Register-level ports of the slide sweep (`0x211060`) and the variant
//! dispatcher (`0x212380`). Each body replays retail register for register;
//! its guest calls run as runner continuations resumed at the retail site
//! after each (docs/rewrites/sim-collision/collision-queries.md).
use crate::sim_native::COLLISION;
use guest_layout::points;
use hooks::Builder;
use runtime::{CpuAbi, ExecCtx, GuestFault, TransferAbi};
use sim_collision::clusters::abi::{slide_sweep, variant_template};

macro_rules! port {
    ($name:ident, $label:literal, $($module:ident)::+) => {
        fn $name(cpu: &mut CpuAbi, ctx: &mut ExecCtx, pc: u32) -> Result<TransferAbi, GuestFault> {
            let transfer = {
                let mut mem = ctx.memory();
                $($module)::+::run(cpu, &mut *mem, pc)?
            };
            crate::port_callout::finish(cpu, ctx, transfer, $($module)::+::SITES, $label, move |cpu, ctx, site| {
                $name(cpu, ctx, site)
            })
        }
    };
}

port!(slide_sweep_port, "SLIDE_SWEEP", slide_sweep);
port!(variant_template_port, "VARIANT_TEMPLATE", variant_template);

/// Install the ports and declare the guest functions they call.
pub(crate) fn install(b: &mut Builder) {
    b.calls_guest_at(slide_sweep::CHECK_SELF, "slide-sweep-check-self");
    b.calls_guest_at(slide_sweep::CHECK_OTHER, "slide-sweep-check-other");
    b.calls_guest(&points::SIM_COLLISION_QUERY);
    b.calls_guest(&points::COLLISION_LOCATION);
    b.raw().implement(&points::SLIDE_SWEEP, COLLISION, slide_sweep_port).optional().replaces_guest();
    for (addr, name) in [
        (variant_template::LOOKUP, "variant-template-lookup"),
        (variant_template::LOCALISE, "variant-template-localise"),
        (variant_template::COPY, "variant-template-copy"),
        (variant_template::SEAL, "variant-template-seal"),
        (variant_template::DISCARD, "variant-template-discard"),
    ] {
        b.calls_guest_at(addr, name);
    }
    b.calls_guest(&points::VARIANT_SAVE);
    b.raw().implement(&points::VARIANT_TEMPLATE, COLLISION, variant_template_port).optional().replaces_guest();
}
