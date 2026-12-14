//! Register-level ports of the collision reference lists (`0x1ded00` to
//! `0x1defb0`), the volume search (`0x1dde10`), its sphere walk
//! (`0x1ddea0`) and the volume plane-tree walk (`0x1de220`)
//! (docs/engine/sim-collision/collision-queries.md, "Reference lists" and
//! "Volume search"). Each body replays
//! retail register for register; its guest calls (the node pool, the heads'
//! array, the list manager's vtable and the leaf handler) resume at
//! their retail sites. The sphere walk batches its own recursive calls.
use crate::sim_native::COLLISION;
use guest_layout::points;
use hooks::Builder;
use runtime::{CpuAbi, ExecCtx, GuestFault, TransferAbi};
use sim_collision_bridge::bsp::{volume_search, volume_tree};
use sim_collision_bridge::clusters::{lists, volume_walk};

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

port!(volume_search_body, "COLLISION_VOLUME_SEARCH", volume_search::run, volume_search::SITES);
port!(volume_walk_body, "COLLISION_VOLUME_WALK", volume_walk::advance, volume_walk::NATIVE_SITES);
port!(list_init, "COLLISION_LIST_INIT", lists::init::run, lists::init::SITES);
port!(list_reset, "COLLISION_LIST_RESET", lists::reset::run, lists::reset::SITES);
port!(list_push, "COLLISION_LIST_PUSH", lists::push_front::run, lists::push_front::SITES);
port!(list_remove, "COLLISION_LIST_REMOVE", lists::remove::run, lists::remove::SITES);
port!(list_first, "COLLISION_LIST_FIRST", lists::first::run, lists::first::SITES);
port!(list_next, "COLLISION_LIST_NEXT", lists::next::run, lists::next::SITES);
port!(list_prune, "COLLISION_LIST_PRUNE", lists::prune::run, lists::prune::SITES);
port!(list_count, "COLLISION_LIST_COUNT", lists::count::run, lists::count::SITES);

fn volume_tree_body(cpu: &mut CpuAbi, ctx: &mut ExecCtx, pc: u32) -> Result<TransferAbi, GuestFault> {
    resume_tree(cpu, ctx, pc, volume_tree::Batch::default())
}

fn resume_tree(
    cpu: &mut CpuAbi,
    ctx: &mut ExecCtx,
    pc: u32,
    mut batch: volume_tree::Batch,
) -> Result<TransferAbi, GuestFault> {
    let transfer = batch.advance_native(cpu, &mut *ctx.memory(), pc)?;
    let sites = if volume_walk::NATIVE_SITES.contains(&transfer.resume_pc) {
        volume_walk::NATIVE_SITES
    } else {
        volume_tree::SITES
    };
    crate::port_callout::finish(cpu, ctx, transfer, sites, "COLLISION_VOLUME_TREE", move |cpu, ctx, site| {
        resume_tree(cpu, ctx, site, batch)
    })
}

/// Install the ports and declare the guest functions they call.
pub(crate) fn install(b: &mut Builder) {
    for (addr, name) in [
        (lists::POOL_ALLOCATE, "collision-pool-allocate"),
        (lists::ARRAY_FIRST, "collision-array-first"),
        (lists::ARRAY_FREE, "collision-array-free"),
        (lists::ARRAY_INIT, "collision-array-init"),
        (lists::POOL_INIT, "collision-pool-init"),
        (lists::POOL_FIND, "collision-pool-find"),
        (lists::POOL_UNLINK, "collision-pool-unlink"),
        (lists::POOL_FREE, "collision-pool-free"),
        (volume_walk::LEAF, "collision-volume-leaf"),
    ] {
        b.calls_guest_at(addr, name);
    }
    // The sphere walk yields long recursions to its hook. It also calls
    // the plane-tree walk, which recurses. The search calls the sphere
    // walk, and the reset prunes, through their own hooks.
    b.calls_guest(&points::COLLISION_GEOMETRY_TEST);
    b.calls_guest(&points::COLLISION_VOLUME_TREE);
    b.calls_guest(&points::COLLISION_VOLUME_WALK);
    b.calls_guest(&points::COLLISION_LIST_PRUNE);
    let ports: [(&'static points::Point, fn(&mut CpuAbi, &mut ExecCtx, u32) -> Result<TransferAbi, GuestFault>); 11] = [
        (&points::COLLISION_VOLUME_SEARCH, volume_search_body),
        (&points::COLLISION_VOLUME_TREE, volume_tree_body),
        (&points::COLLISION_VOLUME_WALK, volume_walk_body),
        (&points::COLLISION_LIST_INIT, list_init),
        (&points::COLLISION_LIST_RESET, list_reset),
        (&points::COLLISION_LIST_PUSH, list_push),
        (&points::COLLISION_LIST_REMOVE, list_remove),
        (&points::COLLISION_LIST_FIRST, list_first),
        (&points::COLLISION_LIST_NEXT, list_next),
        (&points::COLLISION_LIST_PRUNE, list_prune),
        (&points::COLLISION_LIST_COUNT, list_count),
    ];
    for (point, body) in ports {
        b.raw().implement(point, COLLISION, body).optional().replaces_guest();
    }
}
