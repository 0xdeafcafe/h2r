//! Register-level ports of the object, effect and variant bodies of the
//! `0x2116xx`..`0x2130xx` family: the object collector (`0x2116f0`), the
//! effect table update (`0x2118c0`), the effect offset (`0x211b70`), the
//! curve point (`0x212100`), the variant finder (`0x212c20`) and the
//! variant defaults (`0x212f40`). Each body replays retail register for
//! register; its guest calls run as runner continuations resumed at the
//! retail site after each (docs/rewrites/sim-collision/collision-queries.md).
use crate::sim_native::COLLISION;
use guest_layout::points;
use hooks::Builder;
use runtime::{CpuAbi, ExecCtx, GuestFault, TransferAbi};
use sim_collision::clusters::abi::{
    curve_point, effect_offset, effect_update, object_collect, variant_defaults, variant_find,
};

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

port!(object_collect_port, "OBJECT_COLLECT", object_collect);
port!(effect_update_port, "EFFECT_TABLE_UPDATE", effect_update);
port!(effect_offset_port, "EFFECT_OFFSET", effect_offset);
port!(curve_point_port, "CURVE_POINT", curve_point);
port!(variant_find_port, "VARIANT_FIND", variant_find);
port!(variant_defaults_port, "VARIANT_DEFAULTS", variant_defaults);

/// Install the ports and declare the guest functions they call.
pub(crate) fn install(b: &mut Builder) {
    b.calls_guest(&points::OBJECT_FILTER);
    b.calls_guest(&points::VARIANT_CHECK);
    b.calls_guest_slice(&[
        // The object collector's entry fill and row bit lookup.
        0x000c_8a40,
        0x000c_8f60,
        // The effect offset's placement callee.
        0x0021_1fd0,
        // The variant finder's probe, enumeration, naming and string
        // callees, and the shared copy and flag helpers.
        0x0032_0560,
        0x0021_5900,
        0x0021_5b50,
        0x0032_0e4c,
        0x001a_0180,
        0x0032_07ed,
        0x0019_d220,
        0x000b_fe20,
    ]);
    type Body = fn(&mut CpuAbi, &mut ExecCtx, u32) -> Result<TransferAbi, GuestFault>;
    let ports: [(&'static points::Point, Body); 6] = [
        (&points::OBJECT_COLLECT, object_collect_port),
        (&points::EFFECT_TABLE_UPDATE, effect_update_port),
        (&points::EFFECT_OFFSET, effect_offset_port),
        (&points::CURVE_POINT, curve_point_port),
        (&points::VARIANT_FIND, variant_find_port),
        (&points::VARIANT_DEFAULTS, variant_defaults_port),
    ];
    for (point, body) in ports {
        b.raw().implement(point, COLLISION, body).optional().replaces_guest();
    }
}
