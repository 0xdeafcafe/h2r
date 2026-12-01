//! The one frame's world layer producer: the host that plans a BSP
//! layer's passes into the frame scene ([`frame_layer`], [`frame_late`];
//! `one_frame` calls them for layers 1, 2, 15 and 17), and the counters
//! `render.scene` reports for the layers' items ([`count`],
//! [`count_kept_as`], [`counters`]; docs/rewrites/frame-scene/frame-scene.md, slice 4).
//! No guest hook is placed here: the layer draw's guest body does not run
//! under `one_frame`.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use guest_layout::memory::GuestMemory;
use frame_scene::SceneBuilder;
use native_render::camera::GuestRead;

/// What draws the layers: boot's glue over the plan, the GPU world and
/// the device.
pub trait Host: Send + Sync {
    fn frame_layer(&self, _mem: &dyn GuestMemory, _scene: &mut SceneBuilder, _placements: &[u16], layer: u8, _inputs: frame_scene::LayerInputs) {
        panic!("one_frame: no host for BSP layer {layer}");
    }
}

pub(crate) fn frame_layer(mem: &dyn GuestMemory, scene: &mut SceneBuilder, placements: &[u16], layer: u8) {
    // No host when native rendering is off (headless `h2 serve`, the
    // slim profile): the layer draws nothing, as `native_lights` does.
    let Some(host) = HOST.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
    host.frame_layer(mem, scene, placements, layer, layer_inputs(mem));
}

/// The material inputs every item of a layer draw reads alike
/// (`frame_scene::LayerInputs`), read as [`frame_layer`] reads them: the
/// objects' producer plans its parts' layers with them.
pub fn layer_inputs(mem: &dyn GuestMemory) -> frame_scene::LayerInputs {
    scene_extract::layout::layer_inputs::read(&Ro(mem))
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

/// Counts `n` items of `layer` under `outcome` (`taken`, or a refusal's
/// cause): the host reports each ask's plan. The name is made in a buffer
/// the thread keeps, so a counter that exists costs no allocation.
pub fn count(layer: u32, outcome: impl std::fmt::Display, n: u64) {
    use std::fmt::Write;
    thread_local! {
        static KEY: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    }
    if n == 0 {
        return;
    }
    KEY.with(|k| {
        let mut k = k.borrow_mut();
        k.clear();
        let _ = write!(k, "layer_plan_{layer}_{outcome}");
        let mut o = OUTCOMES.lock().unwrap_or_else(|e| e.into_inner());
        match o.get_mut(k.as_str()) {
            Some(v) => *v += n,
            None => {
                o.insert(k.clone(), n);
            }
        }
    });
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
