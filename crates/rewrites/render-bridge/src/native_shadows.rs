//! Layer boundaries for the native shadow maps, on with the native
//! renderer (`impl.render.native`, on by default). No observer mutates
//! guest state, including on a malformed or partially readable list.
//!
//! The object shadows (`0x000335e0`) are a cut (`crate::cut`): their layers
//! draw from the scene in [`SLOT`], before layer 7, at any render scale.

use engine::render::light_gather::passes;
use guest_layout::{memory::GuestMemory, points};
use engine::shadow_constants;
use hooks::{BuildError, Builder, Feature, Manifest};
use native_render::{
    shadows::{self, Item, Site},
    skip,
};
use std::sync::{Arc, Mutex};

pub const ID: &str = "native-shadows";

/// The view slot the object shadows draw in: slot 3, then layer 7.
pub const SLOT: frame_scene::ViewSlot = frame_scene::ViewSlot::ShadowsAndLayer7;

pub fn on(_: &hooks::Switches) -> bool {
    true
}

#[derive(Debug)]
pub struct Layer {
    pub site: Site,
    pub layer: u32,
    pub target: u32,
    pub view: u32,
    pub flags: u32,
    pub items: Vec<Item>,
    /// Hardware constant slots 40..49, including the word kept from the
    /// previous setup. Never reconstruct from the main view camera.
    pub projection: [u32; shadow_constants::BLOCK_WORDS],
}

#[derive(Debug, Clone, Copy)]
pub struct Entry {
    pub index: u16,
    pub implementation: u8,
    pub shader: u32,
    pub argument: u32,
    pub definition_bit5: Option<bool>,
    pub int4: Option<bool>,
}

pub trait Host: Send + Sync {
    fn parent(&self, site: Option<Site>, identity: Option<[u32; 2]>);
    fn entry(&self, mem: &mut dyn GuestMemory, entry: Option<Entry>);
    fn begin(&self, mem: &mut dyn GuestMemory, layer: Layer);
    fn end(&self, mem: &mut dyn GuestMemory, site: Site, layer: u32);
    /// Replace the object filter's guest quads at its return.
    fn filter(
        &self,
        _mem: &mut dyn GuestMemory,
        _esp: u32,
        _filter: frame_scene::ShadowFilter,
    ) -> Result<(), &'static str> {
        Err("device")
    }
    /// The filter was refused before the host saw it: its guest quads run.
    /// A private chain hands its casters back to target 10 first.
    fn filter_kept(&self, _mem: &mut dyn GuestMemory) {}
}

static HOST: Mutex<Option<Arc<dyn Host>>> = Mutex::new(None);
pub fn set_host(host: Arc<dyn Host>) {
    *HOST.lock().unwrap_or_else(|e| e.into_inner()) = Some(host);
}

pub fn clear_host() {
    *HOST.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

static CHAINS_PRIVATE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static CHAINS_SPILLED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// An object chain whose casters went into the stage's private pair
/// (native-shadow-layers.md, "A private chain").
pub fn chain_private() {
    CHAINS_PRIVATE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// A private chain whose filter stayed with the guest: its mask was copied
/// back into target 10 before the guest's quads.
pub fn chain_spilled() {
    CHAINS_SPILLED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// `render.scene` counters for private chains.
pub fn chain_counters() -> Vec<(&'static str, u64)> {
    use std::sync::atomic::Ordering;
    vec![
        (
            "scene_shadow_chains_private",
            CHAINS_PRIVATE.load(Ordering::Relaxed),
        ),
        (
            "scene_shadow_chains_spilled",
            CHAINS_SPILLED.load(Ordering::Relaxed),
        ),
    ]
}

const FILTER_REFUSALS: [&str; 5] = ["program", "state", "target", "callback", "device"];
static FILTERS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static FILTER_REFUSED: [std::sync::atomic::AtomicU64; FILTER_REFUSALS.len()] =
    [const { std::sync::atomic::AtomicU64::new(0) }; FILTER_REFUSALS.len()];

fn filter_refused(why: &'static str) {
    let n = FILTER_REFUSALS
        .iter()
        .position(|&name| name == why)
        .unwrap_or(FILTER_REFUSALS.len() - 1);
    FILTER_REFUSED[n].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// The filter wrapper pushes ten words and calls the blur at
/// `0x000222c2`. Its physical return site identifies that call even
/// after the pipelined renderer hands a native caster back to the game
/// thread. D3D scopes the swallow to the enclosing wrapper's after hook.
fn filter_entry(mem: &dyn GuestMemory, blur_esp: u32) -> Option<u32> {
    if mem.u32(blur_esp).ok()? != 0x0002_22c7 {
        return None;
    }
    blur_esp.checked_add(4 + 10 * 4)
}

/// Replace the current object shadow's filter with its scene's native
/// quads. Refusal leaves every guest quad in place.
pub fn filter(mem: &mut dyn GuestMemory, esp: u32, mxcsr: u32, x87_control: u16) -> bool {
    let Some(filter) = crate::scene_step::shadow_filter(mem, mxcsr, x87_control) else {
        filter_refused("program");
        if let Some(host) = host() {
            host.filter_kept(mem);
        }
        return false;
    };
    let result = HOST
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .ok_or("device")
        .and_then(|host| host.filter(mem, esp, filter));
    match result {
        Ok(()) => {
            FILTERS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            true
        }
        Err(why) => {
            filter_refused(why);
            false
        }
    }
}

/// `render.scene` counters for native object filters and their refusals.
pub fn filter_counters() -> Vec<(&'static str, u64)> {
    std::iter::once((
        "scene_shadow_filters_native",
        FILTERS.load(std::sync::atomic::Ordering::Relaxed),
    ))
    .chain(
        FILTER_REFUSALS
            .iter()
            .zip(&FILTER_REFUSED)
            .map(|(name, count)| {
                let name = match *name {
                    "program" => "scene_dropped_shadow_filter_program",
                    "state" => "scene_dropped_shadow_filter_state",
                    "target" => "scene_dropped_shadow_filter_target",
                    "callback" => "scene_dropped_shadow_filter_callback",
                    _ => "scene_dropped_shadow_filter_device",
                };
                (name, count.load(std::sync::atomic::Ordering::Relaxed))
            }),
    )
    .collect()
}

fn host() -> Option<Arc<dyn Host>> {
    HOST.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub struct NativeShadows;

impl Feature for NativeShadows {
    fn manifest(&self) -> Manifest {
        Manifest::new(ID, "Native shadow-map production and comparison")
            .doc("docs/graphics/native-shadows.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        if !on(b.switches()) {
            return Ok(());
        }
        b.raw()
            .observe_before(&points::SCREEN_CONVOLUTION_BLUR, "object shadow filter", |o| {
                let mut mem = o.guest();
                if let Some(esp) = filter_entry(&*mem, o.cpu.esp) {
                    filter(&mut *mem, esp, o.cpu.mxcsr, o.cpu.x87.control);
                }
            })
            .context_only();
        b.raw()
            .observe_before(&points::LAYER_END, "shadow layer end", |o| {
                let mut mem = o.guest();
                let Ok(layer) = mem.u32(skip::CURRENT_LAYER) else {
                    return;
                };
                // Both calls have a five-byte direct CALL instruction.
                let Some(site) = passes::caller(&*mem, o.cpu.esp)
                    .and_then(|ret| shadows::site(layer, ret.checked_sub(5)?))
                else {
                    return;
                };
                let host = HOST.lock().unwrap_or_else(|e| e.into_inner()).clone();
                if let Some(host) = host {
                    host.end(&mut *mem, site, layer);
                }
            })
            .context_only();
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_wrappers_blur_scopes_a_filter_to_its_after_hook() {
        let mut mem = guest_layout::FlatMemory::new(0x1000, 0x100);
        let wrapper = 0x1080;
        let blur = wrapper - 44;
        mem.set_u32(wrapper, 0xbd00_0100).unwrap(); // synthetic after-hook token
        mem.set_u32(blur, 0x0002_22c7).unwrap();
        assert_eq!(filter_entry(&mem, blur), Some(wrapper));
        mem.set_u32(blur, 0x1004).unwrap();
        assert_eq!(filter_entry(&mem, blur), None);
    }

    /// The host is one global: tests that set it take turns.
    static HOST_TURN: Mutex<()> = Mutex::new(());

    fn counter(rows: &[(&'static str, u64)], name: &str) -> u64 {
        rows.iter()
            .find(|(n, _)| *n == name)
            .map_or(u64::MAX, |r| r.1)
    }

    #[test]
    fn chain_counters_are_rows_of_the_scene() {
        let private = counter(&chain_counters(), "scene_shadow_chains_private");
        let spilled = counter(&chain_counters(), "scene_shadow_chains_spilled");
        chain_private();
        chain_private();
        chain_spilled();
        // Other tests may count too: the rows rise by at least ours.
        assert!(counter(&chain_counters(), "scene_shadow_chains_private") >= private + 2);
        assert!(counter(&chain_counters(), "scene_shadow_chains_spilled") > spilled);
    }

    struct Kept(std::sync::atomic::AtomicU32);
    impl Host for Kept {
        fn parent(&self, _: Option<Site>, _: Option<[u32; 2]>) {}
        fn entry(&self, _: &mut dyn GuestMemory, _: Option<Entry>) {}
        fn begin(&self, _: &mut dyn GuestMemory, _: Layer) {}
        fn end(&self, _: &mut dyn GuestMemory, _: Site, _: u32) {}
        fn filter_kept(&self, _: &mut dyn GuestMemory) {
            self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }

    #[test]
    fn a_filter_refused_before_the_host_tells_it_so_a_private_chain_can_spill() {
        let _turn = HOST_TURN.lock().unwrap_or_else(|e| e.into_inner());
        // No open frame step: the scene has no filter, so `program` refuses.
        let mut mem = guest_layout::FlatMemory::new(0, 0x1000);
        let host = Arc::new(Kept(std::sync::atomic::AtomicU32::new(0)));
        set_host(host.clone());
        assert!(!filter(&mut mem, 0x800, 0x1f80, 0x027f));
        assert_eq!(host.0.load(std::sync::atomic::Ordering::Relaxed), 1);
        clear_host();
    }
}
