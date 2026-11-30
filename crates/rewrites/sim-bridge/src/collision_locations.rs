//! Register-level ports of the structure-BSP location helpers beside
//! `COLLISION_LOCATION` (`0x11bed0`): each body replays retail register for
//! register; its guest calls run as runner continuations resumed at the
//! retail site after each (docs/rewrites/sim-collision/collision-queries.md).
use crate::sim_native::COLLISION;
use guest_layout::points;
use hooks::Builder;
use runtime::{CpuAbi, ExecCtx, GuestFault, TransferAbi};
use sim_collision::clusters::abi::locations as l;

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

port!(structure_reset, "STRUCTURE_BSP_RESET", l::structure_reset);
port!(location_from_leaf, "COLLISION_LOCATION_FROM_LEAF", l::location_from_leaf);
port!(cluster_tag_bit, "LOCATION_CLUSTER_TAG_BIT", l::cluster_tag_bit);
port!(point_raise, "COLLISION_POINT_RAISE_TO_LEAF", l::point_raise);
port!(leaf_cluster, "COLLISION_LEAF_CLUSTER", l::leaf_cluster);
port!(cluster_matrix_bit, "COLLISION_CLUSTER_MATRIX_BIT", l::cluster_matrix_bit);
port!(location_bit_a, "LOCATION_CLUSTER_BIT_A", l::location_bit_a);
port!(location_bit_b, "LOCATION_CLUSTER_BIT_B", l::location_bit_b);
port!(name_index, "COLLISION_NAME_INDEX", l::name_index);
port!(plane_test, "LOCATION_PLANE_TEST", l::plane_test);
port!(placement_apply, "STRUCTURE_PLACEMENT_APPLY", l::placement_apply);

/// Install the ports and declare the guest functions they call.
pub(crate) fn install(b: &mut Builder) {
    for (addr, name) in [
        (0x0012_2af0, "structure-bsp-reset"),
        (0x0016_da90, "object-marker-index"),
        (0x0014_20f0, "placement-frame-matrix"),
    ] {
        b.calls_guest_at(addr, name);
    }
    b.calls_guest(&points::COLLISION_POINT_TO_LEAF);
    b.calls_guest(&points::OBJECT_TRANSFORM_COMPOSE);
    type Body = fn(&mut CpuAbi, &mut ExecCtx, u32) -> Result<TransferAbi, GuestFault>;
    let ports: [(&'static points::Point, Body); 11] = [
        (&points::STRUCTURE_BSP_RESET, structure_reset),
        (&points::COLLISION_LOCATION_FROM_LEAF, location_from_leaf),
        (&points::LOCATION_CLUSTER_TAG_BIT, cluster_tag_bit),
        (&points::COLLISION_POINT_RAISE_TO_LEAF, point_raise),
        (&points::COLLISION_LEAF_CLUSTER, leaf_cluster),
        (&points::COLLISION_CLUSTER_MATRIX_BIT, cluster_matrix_bit),
        (&points::LOCATION_CLUSTER_BIT_A, location_bit_a),
        (&points::LOCATION_CLUSTER_BIT_B, location_bit_b),
        (&points::COLLISION_NAME_INDEX, name_index),
        (&points::LOCATION_PLANE_TEST, plane_test),
        (&points::STRUCTURE_PLACEMENT_APPLY, placement_apply),
    ];
    for (point, body) in ports {
        b.raw().implement(point, COLLISION, body).optional().replaces_guest();
    }
}
