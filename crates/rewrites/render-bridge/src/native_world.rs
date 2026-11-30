//! The frame graph's opaque BSP stage. A game view supplies visible
//! clusters and instanced geometry from its Rust portal flood. The host
//! resolves the sections against the resident BSP and queues a WorldPass.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use guest_layout::memory::GuestMemory;
use frame_scene::View;
use native_render::camera::{GuestRead, GuestWrite};
use native_render::world::Owner;

use crate::native_map_work::{self, BSP_LOAD_PENDING};
use hooks::{BuildError, Builder, Feature, Manifest};

pub const ID: &str = "native-world";
/// Whether the native world is on: the native renderer's master switch.
pub fn on(_: &hooks::Switches) -> bool {
    true
}

pub(crate) mod scene_build;

/// The active structure BSP's tag data (docs/formats/tags/structure-bsp.md).
pub const ACTIVE_BSP: u32 = 0x004e_0348;

/// The world parts the native world draws, by owner (cluster or
/// placement) and part index in its section, each with its material's
/// shader by tag index (the low word of the datum an item's `+8` holds).
pub type PartSet = HashMap<(Owner, u8), u32>;

/// What draws the world: boot's glue over the GPU world and the device.
pub trait Host: Send + Sync {
    /// Release the displaced BSP before any stage asks for new resources.
    fn retire_bsp(&self) {}

    /// Publish completed worker resources before the frame draws its views.
    fn begin_frame(&self) {}

    /// Starts the shared BSP load once the scene binds its world palettes.
    fn load_bsp(&self, _mem: &dyn GuestMemory, _bsp: u32) -> bool {
        false
    }

    /// Draw the opaque sections of a Rust-built frame scene.
    fn draw_scene(&self, _mem: &dyn GuestMemory, _scene: &frame_scene::FrameScene,
        _view: &View, _placements: &[u16]) {
        unimplemented!("one_frame: world host has no scene producer")
    }
}

static HOST: Mutex<Option<Arc<dyn Host>>> = Mutex::new(None);

/// Installs the host (boot). Without one nothing is skipped.
/// Whether a GPU world host is installed: false when native rendering is
/// off (headless `h2 serve`, the slim profile), where views gather but draw
/// nothing (`one_frame::draw_record`).
pub fn has_host() -> bool {
    HOST.lock().unwrap_or_else(|e| e.into_inner()).is_some()
}

pub fn set_host(host: Arc<dyn Host>) {
    *HOST.lock().unwrap_or_else(|e| e.into_inner()) = Some(host);
}

/// Queue the open view on the installed renderer.
pub(crate) fn draw_scene(mem: &dyn GuestMemory, scene: &frame_scene::FrameScene,
    view: &View, placements: &[u16]) {
    let host = HOST.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(host) = host {
        host.draw_scene(mem, scene, view, placements);
    }
}

/// Detach the renderer.
pub fn clear_host() {
    *HOST.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// The guest's memory as `native_render` reads and writes it.
pub struct Mem<'a>(pub &'a mut dyn GuestMemory);

impl GuestRead for Mem<'_> {
    fn read_u32(&self, addr: u32) -> Option<u32> {
        self.0.u32(addr).ok()
    }
}

impl GuestWrite for Mem<'_> {
    fn write_u32(&mut self, addr: u32, value: u32) -> Option<()> {
        self.0.set_u32(addr, value).ok()
    }
}

pub(crate) fn retire_bsp() {
    let host = HOST.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(host) = host { host.retire_bsp(); }
}

pub(crate) fn begin_frame() {
    let host = HOST.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(host) = host { host.begin_frame(); }
}

/// Both a scene base layer and the dynamic light pass can be the first
/// consumer in a BSP. They share the activation's single pending load.
/// The map load starts it too (`crate::map_load`).
pub fn load_active_bsp(mem: &dyn GuestMemory) {
    // An activation's loading frames wait for its start, which loads the
    // map's sets once (`native_map_work::activating`).
    if !BSP_LOAD_PENDING.load(Ordering::Acquire) || native_map_work::activating() {
        return;
    }
    let Ok(bsp) = mem.u32(ACTIVE_BSP) else {
        return;
    };
    if bsp == 0 || !BSP_LOAD_PENDING.swap(false, Ordering::AcqRel) {
        return;
    }
    let host = HOST.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let _dispatch = timeline::setup::dispatch();
    if !host.is_some_and(|host| host.load_bsp(mem, bsp)) {
        native_map_work::request_bsp_load();
    }
}

pub struct NativeWorld;

impl Feature for NativeWorld {
    fn manifest(&self) -> Manifest {
        Manifest::new(ID, "The static world drawn by the native GPU renderer").always_on()
            .doc("docs/rewrites/native-render/native-renderer.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        if !on(b.switches()) {
            b.snapshot(hooks::SnapshotPolicy::Stateless);
            return Ok(());
        }
        b.snapshot(hooks::SnapshotPolicy::section(Vec::new, |_, _| Ok(())));
        Ok(())
    }
}
