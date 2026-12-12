//! Register-level ports of the collision geometry helpers: the plane
//! fetch (`0x14a300`), the sphere root (`0x11e6f0`), the triangle test
//! (`0x11e800`), the cone flood (`0x14a6d0`) and the model hit
//! (`0x14a8e0`). Each body replays retail register for register; its guest
//! calls run as runner continuations resumed at the retail site after each
//! (docs/engine/sim-collision/collision-queries.md).
use crate::sim_native::COLLISION;
use guest_layout::points;
use hooks::Builder;
use runtime::{CpuAbi, ExecCtx, GuestFault, TransferAbi};
use sim_collision_bridge::clusters::{cone_flood, model_hit, plane};
use sim_collision_bridge::queries::{ray_triangle, sphere_root};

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

port!(plane_fetch, "COLLISION_PLANE_FETCH", plane);
port!(sphere_root_port, "COLLISION_SPHERE_ROOT", sphere_root);
port!(ray_triangle_port, "COLLISION_RAY_TRIANGLE", ray_triangle);
port!(cone_flood_port, "COLLISION_CONE_FLOOD", cone_flood);
port!(model_hit_port, "COLLISION_MODEL_HIT", model_hit);

/// Install the ports and declare the guest functions they call.
pub(crate) fn install(b: &mut Builder) {
    for (addr, name) in [
        // The dominant-axis helper the triangle test calls.
        (0x0012_0850, "collision-dominant-axis"),
        (model_hit::CHAIN, "model-hit-chain"),
        (model_hit::MATRIX, "model-hit-matrix"),
        (model_hit::MODEL, "model-hit-model"),
        (model_hit::PARTS, "model-hit-parts"),
        (model_hit::VERTEX, "model-hit-vertex"),
    ] {
        b.calls_guest_at(addr, name);
    }
    b.calls_guest(&points::COLLISION_RAY_TRIANGLE);
    type Body = fn(&mut CpuAbi, &mut ExecCtx, u32) -> Result<TransferAbi, GuestFault>;
    let ports: [(&'static points::Point, Body); 5] = [
        (&points::COLLISION_PLANE_FETCH, plane_fetch),
        (&points::COLLISION_SPHERE_ROOT, sphere_root_port),
        (&points::COLLISION_RAY_TRIANGLE, ray_triangle_port),
        (&points::COLLISION_CONE_FLOOD, cone_flood_port),
        (&points::COLLISION_MODEL_HIT, model_hit_port),
    ];
    for (point, body) in ports {
        b.raw().implement(point, COLLISION, body).optional().replaces_guest();
    }
}
