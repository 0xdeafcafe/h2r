//! The late layers per item, in the guest's order: fog (layer 16) and
//! water (layer 6) draw every item their stage can, and only the items it
//! refuses keep their guest draw, each in its place
//! (docs/graphics/retire-d3d-r5.md, "Fog and water per item").
//!
//! The walk before the layer's build (`native_render::fog::clear_fog`)
//! cannot place an accepted item beside a kept one: the layer draw sorts
//! its entries and the passes blend, so the order is the sort's. It names
//! each accepted item `order` and clears nothing, and [`defer`] holds the
//! layer.
//!
//! The items the guest still draws are counted
//! `scene_kept_<layer>_<kind>_<cause>` once, when the layer is done (the
//! next layer draw: [`stale`]); the layers held are
//! `layer_plan_<layer>_sorted_views`.

use std::sync::Mutex;

use guest_layout::memory::GuestMemory;
use frame_scene::LatePart;
use native_render::camera::GuestRead;
use native_render::skip::CURRENT_LIST;
use native_render::sorted_entries::Sorted;

use crate::native_layers::{Left, count, count_kept_as};

/// The cause the walk before the build gives an accepted item beside a
/// kept one.
pub const ORDER: &str = "order";

/// Where a run starts: the layer's sorted entries, the first entry, and
/// the parts the layer's earlier runs drew (the scene's late layer holds
/// them all).
pub struct RunAt<'a> {
    pub sorted: Sorted,
    pub from: u32,
    pub prior: &'a [LatePart],
}

/// What a stage made of a run.
#[derive(Debug, PartialEq, Eq)]
pub enum Run {
    /// Drawn and committed: the list slots, the entries to pass over and
    /// the parts.
    Drawn { slots: Vec<u32>, entries: Vec<u32>, parts: Vec<LatePart> },
    /// Its first entry is one the guest keeps (named in `left`): the next
    /// run starts after it.
    Stopped,
    /// The view is refused (named in `left`): no later run is asked.
    Refused,
}

/// A late layer held for its sorted entries.
#[derive(Debug)]
pub struct Deferred {
    layer: u32,
    /// The causes: the walk's before the build, `order` dropped as the
    /// runs decide, then the runs'.
    left: Left,
    /// What the guest's layer draw held before the build, by slot and
    /// kind, with whether the item's record read.
    held: Vec<(u32, &'static str, bool)>,
    /// The kept counters' site (`""` the scene, `alt` the alternate view).
    site: &'static str,
    /// A late layer (6 or 16), which the scene records as the guest
    /// draws it when no run draws.
    late: bool,
}

/// Whether the walk before the build left accepted items to the sort.
pub fn wants(left: &Left) -> bool {
    left.items.values().any(|&c| c == ORDER)
}

/// Holds `layer` of the current list for its sorted entries, with the
/// walk's causes. `false` (nothing held) when the list does not read: the
/// caller counts what it keeps as before.
pub fn defer(slot: &Mutex<Option<Deferred>>, mem: &dyn GuestRead, layer: u32, left: &Left) -> bool {
    let (Some(_), Some(held)) = (mem.read_u32(CURRENT_LIST), native_render::fog::guest_items(mem, layer)) else {
        return false;
    };
    let held = held.into_iter().map(|h| (h.slot, h.kind(), h.item.is_some())).collect();
    hold(slot, Hold { layer, site: "", late: true, held }, left);
    true
}

/// A layer to hold: its list, the counters' site, whether it is a late
/// layer, and what the guest's layer draw holds of it, by slot and kind,
/// with whether the item's record read.
struct Hold {
    layer: u32,
    site: &'static str,
    late: bool,
    held: Vec<(u32, &'static str, bool)>,
}

/// Holds a layer for its sorted entries with the walk's causes, its
/// `order` items to be decided by the runs.
fn hold(slot: &Mutex<Option<Deferred>>, h: Hold, left: &Left) {
    let mut left = left.clone();
    left.items.retain(|_, c| *c != ORDER);
    count(h.layer, "sorted_views", 1);
    *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(Deferred {
        layer: h.layer,
        left,
        held: h.held,
        site: h.site,
        late: h.late,
    });
}

/// Counts what the guest drew of a held layer, once: every item it held,
/// by its cause. A late layer is written to the scene as the guest draws
/// it.
fn finish(mem: &dyn GuestMemory, d: Deferred) {
    for &(slot, kind, record) in &d.held {
        let cause = if record { d.left.cause(slot) } else { "record" };
        count_kept_as(d.site, d.layer, kind, cause, 1);
    }
    if d.late {
        crate::scene_step::late_kept(mem, d.layer as u8, true);
    }
}

/// At a layer draw: a layer still held is done.
pub fn stale(slot: &Mutex<Option<Deferred>>, mem: &dyn GuestMemory) {
    let held = slot.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(d) = held {
        finish(mem, d);
    }
}

/// Drops what is held (a snapshot restore or a new map).
pub fn forget(slot: &Mutex<Option<Deferred>>) {
    slot.lock().unwrap_or_else(|e| e.into_inner()).take();
}
