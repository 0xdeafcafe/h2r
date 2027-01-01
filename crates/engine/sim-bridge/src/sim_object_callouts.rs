//! Typed entries for the walks' callouts, marked `replaces_guest`
//! (docs/engine/sim-bridge/object-callouts.md, "Walk callouts"). Each
//! runs its kernel in `sim_objects::object_callouts` over [`Host`]; the
//! kernel reserves the frame retail keeps below the entry `ESP` on each
//! guest call, so each callee starts at retail's `ESP`.
//!
//! | Entry | In | Out | Kernel | Guest calls |
//! |---|---|---|---|---|
//! | `a9570` (`OBJECT_REPLICATED_TRANSFORM`) | `eax` object; `ret` | `eax` | `replicated_transform` | `a9640`, `a9820`, `a9a70`, `a9b40`, `a99f0` |
//! | `108a90` (`OBJECT_TYPE_NEW`) | `ebx` object, stack: a, b; `ret 8` | `al` | `type_new` | each ancestor's slot `+2c` |
//! | `fd910` (`WEAPONS_DEFERRED_FIRE`) | `ret` | | `deferred_fire` | `baeb0`, `fd980` |
//! | `bf380` (`OBJECTS_COLLECT`) | `ret` | | `collect` | each pass's `pre` and `main` |
//! | `bf1c0` (`OBJECTS_COLLECT_GATE`) | `eax` mode, `esi` done; `ret` | `al` | `collect_gate` | none |
//! | `bf240` (`OBJECTS_COLLECT_GATHER`) | stack: mode, scratch, size; `ret c` | | `collect_gather` | none |
//! | `bb050` (`OBJECT_SPATIAL_VISIT`) | stack: lists, types, location, centre, radius, out, capacity; `ret 1c` | `ax` | `spatial_visit` | `14a5b0`, `b8940`, `b8a10` |
//! | `bb430` (`OBJECT_CLUSTER_OBJECTS`) | stack: lists, count, clusters, capacity, out; `ret 14` | `ax` | `mark_walks::cluster_objects` | none |
//! | `bec70` (`OBJECT_MARK`) | `eax` object; `ret` | `al` | `mark_walks::mark_object` | none |
//! | `13c5a0` (`OBJECT_MARKER_CHILDREN`) | `esi` object, `eax` name, stack: a, b; `ret 8` | `eax` | `mark_walks::marker_children` | `b8d30`, `b9a90`, `b8ee0` |
//! | `1a54a0` (`AIM_TARGET_CANDIDATES`) | stack: params, cluster, point, direction, a, candidates, b; `ret 1c` | `eax` | `mark_walks::aim_candidates`, with `1a56c0` (each object's candidates, nested for its children) in Rust | `14a6d0`, `1a5910`, `1a5c00` |
//! | `14b6a0` (`PLAYERS_BSP_SWITCH`) | `ret` | `eax` | `mark_walks::players_bsp_switch` | `b9dd0`, `b75a0`, `168f40`, `df5f0`, `6b380`, `1c7e70`, `14e0f0`, `152340` |
//! | `b67c0` (`OBJECTS_INITIALIZE`) | `ret` | `eax` | `storage::initialize` (the ABI) over `object_storage::initialize` (the plan) at `limits::running()`; a raised pool's marks installed (`marks::install`), else `marks::reset` | `1088e0`, `bffa0`, and `d4830`'s table rows that are not `115d10`, `116a10`, `c3a40`; `16b570`, `11c9c0`, `296270` only for an allocator that is not the game-state one or a format `guest_layout::game_state` does not model |
//!
//! The retail names of the entries and of the guest functions they call
//! (`6b380` has none):
//!
//! | Address | Retail name | Address | Retail name |
//! |---|---|---|---|
//! | `a9570` | `simulation_update_object_interpolation` | `a9640` | `simulation_disable_object_interpolation` |
//! | `a9820` | `simulation_object_get_interpolation_data` | `a9a70` | `simulation_update_object_interpolated_position` |
//! | `a9b40` | `simulation_update_object_interpolated_orientation` | `a99f0` | `simulation_object_set_interpolation_data` |
//! | `108a90` | `object_type_new` | `fd910` | `weapons_fire_barrels` |
//! | `fd980` | `weapon_fire_barrels` | `baeb0` | `object_iterator_next` |
//! | `bf380` | `objects_garbage_collection` | `bf1c0` | `objects_garbage_should_collect` |
//! | `bf240` | `objects_garbage_find` | `bb050` | `objects_in_sphere` |
//! | `14a5b0` | `structure_clusters_in_sphere_recursive` | `b8940` | `cluster_get_first_collideable_object_and_payload` |
//! | `b8a10` | `cluster_get_first_noncollideable_object_and_payload` | `bb430` | `objects_in_clusters_by_indices` |
//! | `bec70` | `object_mark` | `13c5a0` | `cinematic_move_attached_objects` |
//! | `b8d30` | `internal_object_get_markers_by_string_id` | `b9a90` | `object_detach` |
//! | `b8ee0` | `object_attach_to_marker` | `1a54a0` | `find_aim_assist_targets` |
//! | `1a56c0` | `find_aim_assist_targets_recursive` | `14a6d0` | `structure_clusters_in_cone` |
//! | `1a5910` | `aim_assist_object_should_be_aimed_at` | `1a5c00` | `aim_assist_compute_targets_from_object` |
//! | `14b6a0` | `player_positions_initialize_for_new_structure_bsp` | `b9dd0` | `object_get_origin` |
//! | `b75a0` | `object_set_position_direct` | `168f40` | `collision_test_point` |
//! | `df5f0` | `biped_get_physics_pill_from_definition` | `6b380` | |
//! | `1c7e70` | `ai_handle_player_bsp_teleport` | `14e0f0` | `player_teleport_on_bsp_switch` |
//! | `152340` | `players_death_status_update` | `b67c0` | `objects_initialize` |
//! | `1088e0` | `object_types_initialize` | `bffa0` | `lights_initialize` |
//! | `d4830` | `widgets_initialize` | `115d10` | `antennas_initialize` |
//! | `116a10` | `cloth_initialize` | `c3a40` | `liquid_initialize` |
//! | `16b570` | `data_new` | `11c9c0` | `csnzprintf` |
//! | `296270` | `reference_list_new` | `163ba0` | `crc_checksum_buffer` |
//! | `1cabc0` | `cluster_partition_new` | `d5b60` | `object_get_damage_info` |
//!
//! `collect` runs `collect_gate` as Rust and calls each pass's `pre`, the
//! second pass's `bf240`, as a guest call; the three read
//! `sim_objects::limits::LIMITS`.
//! The marks readers (`bb050` and the last five) take each object's
//! mark from `sim_objects::marks::current()` (docs/engine/sim-objects/object-update.md,
//! "Visit marks").

use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Regs, Ret};
use guest_layout::{Datum, points};
use hooks::Builder;
use sim_objects::callout::Callout;
use sim_objects::damage::guest::GuestMem;
use sim_objects::limits::{self, LIMITS};
use sim_objects::mark_walks::{self, MarkerRegs};
use sim_objects::marks;
use sim_objects::object_callouts;
use sim_objects::object_names;

use crate::callouts::call;
use crate::typed_entries::TypedEntries;

mod storage;

#[cfg(test)]
mod tests;

/// The label of the entries.
pub const LABEL: &str = "walk callouts: typed";

/// The fixed guest functions the kernels call.
pub const GUEST_CALLS: &[u32] = &object_callouts::GUEST_CALLS;

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: TypedEntries =
    TypedEntries { entries: &[(LABEL, &REPLACED)], calls: &[GUEST_CALLS, &mark_walks::GUEST_CALLS, &storage::GUEST_CALLS], install };

/// The objects array's and a tag entry's data pointer.
const DATA: u32 = 0x44;

/// Guest memory over the entry's context. The kernels set each call's
/// reserve themselves.
pub(crate) struct Host {
    cx: Cx,
}

impl Host {
    fn new(cx: &Cx) -> Self {
        Host { cx: cx.clone() }
    }

    /// The entry's registers and the host over its context.
    fn with_regs(cx: &Cx) -> (Regs, Self) {
        (cx.entry(), Self::new(cx))
    }
}

/// A read the guest memory refused.
fn read_failed(at: u32, e: impl std::fmt::Debug) -> ! {
    panic!("walk callouts: read {at:#x}: {e:?}")
}

/// A write the guest memory refused.
fn write_failed(at: u32, e: impl std::fmt::Debug) -> ! {
    panic!("walk callouts: write {at:#x}: {e:?}")
}

impl GuestMem for Host {
    fn read_u8(&self, at: u32) -> u8 {
        self.cx.read(|m| m.u8(at)).unwrap_or_else(|e| read_failed(at, e))
    }
    fn read_u16(&self, at: u32) -> u16 {
        self.cx.read(|m| m.u16(at)).unwrap_or_else(|e| read_failed(at, e))
    }
    fn read_u32(&self, at: u32) -> u32 {
        self.cx.read(|m| m.u32(at)).unwrap_or_else(|e| read_failed(at, e))
    }
    fn write_u8(&mut self, at: u32, v: u8) {
        self.cx.write(|m| m.write(at, &[v])).unwrap_or_else(|e| write_failed(at, e));
    }
    fn write_u16(&mut self, at: u32, v: u16) {
        self.cx.write(|m| m.write(at, &v.to_le_bytes())).unwrap_or_else(|e| write_failed(at, e));
    }
    fn write_u32(&mut self, at: u32, v: u32) {
        self.cx.write(|m| m.write(at, &v.to_le_bytes())).unwrap_or_else(|e| write_failed(at, e));
    }
    fn header(&self, h: Datum) -> u32 {
        let data = self.read_u32(self.read_u32(points::OBJECTS.base).wrapping_add(DATA));
        data.wrapping_add((h.raw() & 0xffff).wrapping_mul(12))
    }
    fn definition(&self, tag: u32) -> u32 {
        self.read_u32(self.read_u32(points::TAG_ENTRIES.base).wrapping_add((tag & 0xffff) << 4).wrapping_add(8))
    }
    fn info(&mut self, h: Datum) -> u32 {
        logging::gap!(0, "walk callouts: no kernel here asks d5b60 (object {:#x})", h.raw())
    }
    fn enter(&mut self, _lowest: u32) {}
}

impl Callout for Host {
    async fn call(&mut self, what: &'static str, c: GuestCall) -> Regs {
        call(&self.cx, what, c).await
    }
}

/// `a9570 (object: eax)`; `ret`.
pub async fn replicated_transform_entry(cx: Cx) -> EntryResult {
    let (e, mut host) = Host::with_regs(&cx);
    let eax = object_callouts::replicated_transform(&mut host, e.esp, e.ebx, e.eax).await;
    Ok(Ret::new(eax, 0))
}

/// `108a90 (object: ebx, a, b) -> al`; `ret 8`.
pub async fn type_new_entry(cx: Cx) -> EntryResult {
    let (a, b) = (cx.arg(0)?, cx.arg(1)?);
    let (e, mut host) = Host::with_regs(&cx);
    let eax = object_callouts::type_new(&mut host, e.ebx, a, b).await;
    Ok(Ret::new(eax, 8))
}

/// `fd910`; `ret`.
pub async fn deferred_fire_entry(cx: Cx) -> EntryResult {
    let (e, mut host) = Host::with_regs(&cx);
    let eax = object_callouts::deferred_fire(&mut host, e.esp).await;
    Ok(Ret::new(eax, 0))
}

/// `bf380`; `ret`.
pub async fn collect_entry(cx: Cx) -> EntryResult {
    let (e, mut host) = Host::with_regs(&cx);
    let eax = object_callouts::collect(&mut host, &LIMITS, e.esp, e.ebx, e.ecx).await;
    Ok(Ret::new(eax, 0))
}

/// `bf1c0 (mode: eax, done: esi) -> al`; `ret`. No guest call.
pub async fn collect_gate_entry(cx: Cx) -> EntryResult {
    let (e, mut host) = Host::with_regs(&cx);
    let eax = object_callouts::collect_gate(&mut host, &LIMITS, e.esp, e.eax, e.esi, e.edi);
    Ok(Ret::new(eax, 0))
}

/// `bf240 (mode, scratch, size)`; `ret c`. No guest call.
pub async fn collect_gather_entry(cx: Cx) -> EntryResult {
    let scratch = cx.arg(1)?;
    let mut host = Host::new(&cx);
    let eax = object_callouts::collect_gather(&mut host, &LIMITS, scratch);
    Ok(Ret::new(eax, 12))
}

/// `bb050 (lists, types, location, centre, radius, out, capacity) -> ax`;
/// `ret 1c`.
pub async fn spatial_visit_entry(cx: Cx) -> EntryResult {
    let (e, mut host) = Host::with_regs(&cx);
    let eax = object_callouts::spatial_visit(&mut host, &marks::current(), e.esp).await;
    Ok(Ret::new(eax, 28))
}

/// `bb430 (lists, count, clusters, capacity, out) -> ax`; `ret 14`. No
/// guest call.
pub async fn cluster_objects_entry(cx: Cx) -> EntryResult {
    let (e, mut host) = Host::with_regs(&cx);
    let eax = mark_walks::cluster_objects(&mut host, &marks::current(), e.esp);
    Ok(Ret::new(eax, 20))
}

/// `bec70 (object: eax) -> al`; `ret`. No guest call.
pub async fn mark_object_entry(cx: Cx) -> EntryResult {
    let (e, mut host) = Host::with_regs(&cx);
    let eax = mark_walks::mark_object(&mut host, &marks::current(), e.eax);
    Ok(Ret::new(eax, 0))
}

/// `13c5a0 (object: esi, name: eax, a, b) -> eax`; `ret 8`.
pub async fn marker_children_entry(cx: Cx) -> EntryResult {
    let (e, mut host) = Host::with_regs(&cx);
    let regs = MarkerRegs { object: e.esi, name: e.eax, ecx: e.ecx };
    let eax = mark_walks::marker_children(&mut host, &marks::current(), e.esp, regs).await;
    Ok(Ret::new(eax, 8))
}

/// `1a54a0 (params, cluster, point, direction, a, candidates, b) -> eax`;
/// `ret 1c`.
pub async fn aim_candidates_entry(cx: Cx) -> EntryResult {
    let (e, mut host) = Host::with_regs(&cx);
    let eax = mark_walks::aim_candidates(&mut host, &marks::current(), e.esp, e.ecx).await;
    Ok(Ret::new(eax, 28))
}

/// `14b6a0`; `ret`.
pub async fn players_bsp_switch_entry(cx: Cx) -> EntryResult {
    let (e, mut host) = Host::with_regs(&cx);
    let eax = mark_walks::players_bsp_switch(&mut host, &marks::current(), e.esp).await;
    Ok(Ret::new(eax, 0))
}

/// `b67c0`; `ret`: the storage at [`limits::running`]. Without room for this
/// build's object names, every reader of the table keeps to retail's number.
/// A raised pool's marks are installed; retail's pool uses retail's array.
pub async fn objects_initialize_entry(cx: Cx) -> EntryResult {
    let (e, mut host) = Host::with_regs(&cx);
    let asked = limits::running();
    let made = storage::initialize(&mut host, &asked, e.esp, e.ecx).await;
    if made.limits.names != asked.names {
        object_names::keep_retail();
    }
    match made.marks {
        Some(m) => {
            if let Err(why) = marks::install(m) {
                logging::gap!((), "objects initialize b67c0: the raised pool's marks did not install ({why:?})");
            }
        }
        None => marks::reset(),
    }
    Ok(Ret::new(made.eax, 0))
}

/// The point of each walk callout and the entry that runs it: [`REPLACED`]
/// and [`install`] both come from this one list, in this order. The
/// thirteen run no guest body.
macro_rules! walk_entries {
    ($($point:ident => $entry:ident),+ $(,)?) => {
        /// The points whose lifted bodies these replace.
        pub const REPLACED: [&points::Point; 13] = [$(&points::$point),+];

        fn install(b: &mut Builder) {
            // OBJECTS_INITIALIZE makes these arrays itself. Other words
            // still go through Operations::callback at the guest frame.
            let [antenna, cloth, liquid] = sim_objects::object_storage::STATE_ARRAYS;
            b.replaces_guest_at(antenna.entry, "antennas_initialize");
            b.replaces_guest_at(cloth.entry, "cloth_initialize");
            b.replaces_guest_at(liquid.entry, "liquid_initialize");
            $(
                b.raw()
                    .implement_async(&points::$point, LABEL, |cx| -> EntryFuture { Box::pin($entry(cx)) })
                    .replaces_guest();
            )+
        }
    };
}

walk_entries! {
    OBJECT_REPLICATED_TRANSFORM => replicated_transform_entry,
    OBJECT_TYPE_NEW => type_new_entry,
    WEAPONS_DEFERRED_FIRE => deferred_fire_entry,
    OBJECTS_COLLECT => collect_entry,
    OBJECTS_COLLECT_GATE => collect_gate_entry,
    OBJECTS_COLLECT_GATHER => collect_gather_entry,
    OBJECT_SPATIAL_VISIT => spatial_visit_entry,
    OBJECT_CLUSTER_OBJECTS => cluster_objects_entry,
    OBJECT_MARK => mark_object_entry,
    OBJECT_MARKER_CHILDREN => marker_children_entry,
    AIM_TARGET_CANDIDATES => aim_candidates_entry,
    PLAYERS_BSP_SWITCH => players_bsp_switch_entry,
    OBJECTS_INITIALIZE => objects_initialize_entry,
}
