//! Register-level ports at the small collision-unit entries: the weapon
//! selection leaves, the slot update, the object filter flags and the
//! public segment-query wrappers (docs/engine/sim-collision/collision-queries.md). Each
//! body replays retail register for register; its guest calls run as
//! runner continuations resumed at the retail site after each.
use crate::sim_native::COLLISION;
use guest_layout::points;
use hooks::Builder;
use runtime::{CpuAbi, ExecCtx, GuestFault, TransferAbi};
use sim_collision_bridge::queries::{object_flags, placement_test, point_test, selection, sphere_contact, volume_query, wrappers};

/// One hook body: the port's `run` for the entry and every resume site.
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

port!(selection_map, "WEAPON_SELECTION_MAP", selection::map::run, selection::map::SITES);
port!(selection_index, "WEAPON_SELECTION_INDEX", selection::index::run, selection::index::SITES);
port!(slot_update, "WEAPON_SLOT_UPDATE", selection::slot::run, selection::slot::SITES);
port!(object_collision_flags, "OBJECT_COLLISION_FLAGS", object_flags::run, object_flags::SITES);
port!(segment_query, "COLLISION_SEGMENT_QUERY", wrappers::segment::run, wrappers::segment::SITES);
port!(segment_clip, "COLLISION_SEGMENT_CLIP", wrappers::clip::run, wrappers::clip::SITES);
port!(instance_query, "COLLISION_INSTANCE_QUERY", wrappers::instance_query::run, wrappers::instance_query::SITES);
port!(placement, "COLLISION_PLACEMENT_TEST", placement_test::run, placement_test::SITES);
port!(point_blocked, "COLLISION_POINT_TEST", point_test::run, point_test::SITES);
port!(volume, "COLLISION_VOLUME_QUERY", volume_query::run, volume_query::SITES);
port!(sphere_contact_port, "COLLISION_SPHERE_CONTACT", sphere_contact::run, sphere_contact::SITES);
port!(object_query, "COLLISION_OBJECT_QUERY", wrappers::object_query::run, wrappers::object_query::SITES);

/// Install the ports and declare the guest functions they call.
pub(crate) fn install(b: &mut Builder) {
    for (addr, name) in [
        (0x0016_65c2, "weapon-slot-status"),
        (0x0016_7e86, "weapon-slot-refresh"),
        (0x0016_6992, "weapon-slot-start"),
        (0x0010_5c20, "weapon-slot-clear"),
        (0x0003_0bf0, "vector-normalise"),
        (0x0016_8ae0, "collision-filter"),
        (0x0024_5aa0, "collision-instance-search"),
        (0x0016_a0a0, "collision-cluster-test"),
        (0x0016_a280, "collision-object-list-test"),
        (0x0016_8d60, "collision-list-test"),
        (0x0016_b500, "collision-type-mask"),
        (0x000b_8940, "object-walk-first"),
        (0x000b_89b0, "object-walk-next"),
        (0x0016_8e20, "collision-object-blocks"),
        (0x0016_89b0, "collision-definition-filter"),
        (0x0014_1590, "placement-inverse"),
        (0x0018_3fc0, "placement-breakable-mask"),
        (0x0016_8b40, "placement-record"),
        (0x000b_9ce0, "object-valid"),
        (0x0016_9510, "collision-object-test"),
    ] {
        b.calls_guest_at(addr, name);
    }
    b.calls_guest(&points::SIM_COLLISION_QUERY);
    b.calls_guest(&points::COLLISION_LOCATION);
    b.calls_guest(&points::COLLISION_POINT_TO_LEAF);
    b.calls_guest(&points::COLLISION_PLACEMENT_TEST);
    b.calls_guest(&points::COLLISION_GEOMETRY_TEST);
    b.calls_guest(&points::COLLISION_VECTOR_TEST);
    b.calls_guest(&points::COLLISION_VOLUME_SEARCH);
    let ports: [(&'static points::Point, fn(&mut CpuAbi, &mut ExecCtx, u32) -> Result<TransferAbi, GuestFault>); 11] = [
        (&points::WEAPON_SELECTION_MAP, selection_map),
        (&points::WEAPON_SELECTION_INDEX, selection_index),
        (&points::WEAPON_SLOT_UPDATE, slot_update),
        (&points::OBJECT_COLLISION_FLAGS, object_collision_flags),
        (&points::COLLISION_SEGMENT_QUERY, segment_query),
        (&points::COLLISION_SEGMENT_CLIP, segment_clip),
        (&points::COLLISION_INSTANCE_QUERY, instance_query),
        (&points::COLLISION_PLACEMENT_TEST, placement),
        (&points::COLLISION_POINT_TEST, point_blocked),
        (&points::COLLISION_VOLUME_QUERY, volume),
        (&points::COLLISION_OBJECT_QUERY, object_query),
    ];
    for (point, body) in ports {
        b.raw().implement(point, COLLISION, body).optional().replaces_guest();
    }
    // What a sweep is surely clear of is left out of it.
    sphere_contact::leave_out(true);
    // Both entries share the same native sweep. The alternate entry
    // starts at the alignment instruction before the record loop.
    b.calls_guest(&points::COLLISION_VOLUME_QUERY);
    for point in [&points::COLLISION_SPHERE_CONTACT, &points::COLLISION_SPHERE_RECORDS] {
        b.raw().implement(point, COLLISION, sphere_contact_port).optional().replaces_guest();
    }
    b.raw().implement(&points::COLLISION_CONTACT_SWEEP, COLLISION, |cpu, ctx, pc| {
        sphere_contact::sweep(cpu, &mut *ctx.memory(), pc)
    }).optional().replaces_guest();
}
