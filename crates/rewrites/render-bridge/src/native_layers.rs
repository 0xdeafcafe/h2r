//! The one frame's world layer producer: the host that plans a BSP
//! layer's passes into the frame scene ([`frame_layer`], [`frame_late`];
//! `one_frame` calls them for layers 1, 2, 15 and 17), and the counters
//! `render.scene` reports for the layers' items ([`count`],
//! [`count_kept`], [`counters`]; docs/graphics/framescene.md, slice 4).
//! No guest hook is placed here: the layer draw's guest body does not run
//! under `one_frame`.

use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex};

use guest_layout::memory::GuestMemory;
use frame_scene::SceneBuilder;
use native_render::camera::GuestRead;

/// The cause an untaken caller's items are counted under.
pub const CALLER_CAUSE: &str = "caller";

/// What draws the layers: boot's glue over the plan, the GPU world and
/// the device.
pub trait Host: Send + Sync {
    fn frame_layer(&self, _mem: &dyn GuestMemory, _scene: &mut SceneBuilder, _placements: &[u16], layer: u8, _inputs: frame_scene::LayerInputs) {
        panic!("one_frame: no host for BSP layer {layer}");
    }
}

/// Why the host left items of a layer to the guest: by list slot, and for
/// the whole layer when it stopped before naming items (the world not
/// loaded, the device refusing the pass). A slot it names keeps that
/// cause; the rest take the layer's, or `unnamed`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Left {
    pub layer: Option<&'static str>,
    pub items: std::collections::HashMap<u32, &'static str>,
}

impl Left {
    /// The cause of slot `slot`: its own, else the layer's, else `unnamed`.
    pub fn cause(&self, slot: u32) -> &'static str {
        self.items.get(&slot).copied().or(self.layer).unwrap_or("unnamed")
    }

    /// Names `slot`'s cause unless one is named already.
    pub fn item(&mut self, slot: u32, why: &'static str) {
        self.items.entry(slot).or_insert(why);
    }

    /// Names the whole layer's cause unless one is named already.
    pub fn all(&mut self, why: &'static str) {
        self.layer.get_or_insert(why);
    }
}

pub(crate) fn frame_layer(mem: &dyn GuestMemory, scene: &mut SceneBuilder, placements: &[u16], layer: u8) {
    let host = HOST.lock().unwrap_or_else(|e| e.into_inner()).clone().expect("one_frame: no world layer producer");
    host.frame_layer(mem, scene, placements, layer, scene_extract::layout::layer_inputs::read(&Ro(mem)));
}

pub(crate) fn frame_late(mem: &dyn GuestMemory, placements: &[u16], layer: u8) {
    crate::scene_step::with_builder(|scene| frame_layer(mem, scene, placements, layer));
}

static HOST: Mutex<Option<Arc<dyn Host>>> = Mutex::new(None);

/// The plan's outcomes by cause (`taken`, `refused_<cause>`), per layer.
static OUTCOMES: Mutex<BTreeMap<String, u64>> = Mutex::new(BTreeMap::new());

/// Installs the host (boot). Without one nothing is skipped.
pub fn set_host(host: Arc<dyn Host>) {
    *HOST.lock().unwrap_or_else(|e| e.into_inner()) = Some(host);
}

/// Items of a cut world layer that kept their guest draw, by
/// `<site><layer>_<kind>_<cause>`.
static KEPT: Mutex<BTreeMap<String, u64>> = Mutex::new(BTreeMap::new());

/// Counts `n` items of `layer` (`site` `""` for the scene, `alt` for the
/// alternate view) of `kind` (`world`, `object`, `unreadable`) that keep
/// their guest draw under `cause`: `scene_kept_<site><layer>_<kind>_<cause>`
/// in [`counters`].
pub fn count_kept_as(site: &str, layer: u32, kind: &str, cause: &str, n: u64) {
    if n == 0 {
        return;
    }
    *KEPT.lock().unwrap_or_else(|e| e.into_inner()).entry(format!("{site}{layer}_{kind}_{cause}")).or_default() += n;
}

/// The items of the current list still holding `layer`'s bit after the
/// host's clear, each counted by kind and its cause in `left`
/// ([`count_kept_as`]): `record` for an item whose render record does not
/// read, `remainder` for one outside `extracted` (the slots the layer's
/// scene holds) that the host did not name. `objects` false leaves the
/// objects out (layer 3's are the sorted walk's). Nothing is written: they
/// keep their guest draw. A list that does not read is one `unreadable`
/// count under `list`.
pub fn count_kept(mem: &dyn GuestRead, layer: u32, site: &str, objects: bool, left: &Left, extracted: Option<&HashSet<u32>>) {
    let Some(held) = native_render::layer_items::held_items(mem, layer, objects) else {
        count_kept_as(site, layer, "unreadable", "list", 1);
        return;
    };
    for h in held {
        let cause = match h.item {
            None => "record",
            Some(_) if !left.items.contains_key(&h.slot) && extracted.is_some_and(|e| !e.contains(&h.slot)) => "remainder",
            Some(_) => left.cause(h.slot),
        };
        count_kept_as(site, layer, h.kind(), cause, 1);
    }
}

/// Counts `n` items of `layer` under `outcome` (`taken`, or a refusal's
/// cause): the host reports each ask's plan.
pub fn count(layer: u32, outcome: &str, n: u64) {
    if n == 0 {
        return;
    }
    let mut o = OUTCOMES.lock().unwrap_or_else(|e| e.into_inner());
    *o.entry(format!("layer_plan_{layer}_{outcome}")).or_default() += n;
}

/// The counters `render.scene` reports: the plan's outcomes by layer and
/// cause, the items that keep a guest draw, and the open shader's.
pub fn counters() -> Vec<(String, u64)> {
    let mut out = Vec::new();
    out.extend(OUTCOMES.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(k, &v)| (k.clone(), v)));
    out.extend(KEPT.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(k, &v)| (format!("scene_kept_{k}"), v)));
    out.extend(crate::open_shader::counters());
    out
}

/// The guest's memory, read only.
struct Ro<'a>(&'a dyn GuestMemory);

impl GuestRead for Ro<'_> {
    fn read_u32(&self, addr: u32) -> Option<u32> {
        self.0.u32(addr).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plans_outcomes_count_by_layer_and_cause() {
        count(5, "taken", 3);
        count(5, "refused_object", 2);
        count(7, "taken", 0);
        let c: BTreeMap<String, u64> = counters().into_iter().collect();
        assert!(c["layer_plan_5_taken"] >= 3);
        assert!(c["layer_plan_5_refused_object"] >= 2);
        assert!(!c.contains_key("layer_plan_7_taken"), "nothing counted, no row");
    }
}
