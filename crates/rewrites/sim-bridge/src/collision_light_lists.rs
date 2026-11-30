//! Register-level ports of the light cluster lists (`0x1cac60`, `0x1cadf0`,
//! `0x1cae40`) and the animation manager's record initialisers (`0x1caed0`,
//! `0x1cafc0`): each body replays retail register for register; its guest
//! calls run as runner continuations resumed at the retail site after each
//! (docs/rewrites/sim-collision/collision-queries.md).
use crate::sim_native::COLLISION;
use guest_layout::points;
use hooks::Builder;
use runtime::{CpuAbi, ExecCtx, GuestFault, TransferAbi};
use sim_collision::clusters::abi::{anim_records as a, light_lists as l};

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

port!(light_list_add, "LIGHT_LIST_ADD", l::add);
port!(light_list_walk, "LIGHT_LIST_WALK", l::walk);
port!(light_list_remove, "LIGHT_LIST_REMOVE", l::remove);
port!(animation_records_init, "ANIMATION_RECORDS_INIT", a::records);
port!(animation_record_init, "ANIMATION_RECORD_INIT", a::record);

/// Install the ports and declare the guest functions they call.
pub(crate) fn install(b: &mut Builder) {
    for (addr, name) in [
        (l::ARRAY_ALLOCATE, "datum-array-allocate"),
        (l::ARRAY_FREE, "datum-array-free"),
        (l::CLUSTERS_OF_SET, "clusters-of-set"),
        (l::LIST_VISIT, "light-list-visit"),
    ] {
        b.calls_guest_at(addr, name);
    }
    b.calls_guest(&points::COLLISION_CLUSTER_FLOOD);
    type Body = fn(&mut CpuAbi, &mut ExecCtx, u32) -> Result<TransferAbi, GuestFault>;
    let ports: [(&'static points::Point, Body); 5] = [
        (&points::LIGHT_LIST_ADD, light_list_add),
        (&points::LIGHT_LIST_WALK, light_list_walk),
        (&points::LIGHT_LIST_REMOVE, light_list_remove),
        (&points::ANIMATION_RECORDS_INIT, animation_records_init),
        (&points::ANIMATION_RECORD_INIT, animation_record_init),
    ];
    for (point, body) in ports {
        b.raw().implement(point, COLLISION, body).optional().replaces_guest();
    }
}
