//! The frame graph's opaque BSP stage. A game view supplies visible
//! clusters and instanced geometry from its Rust portal flood. The host
//! resolves the sections against the resident BSP and queues a WorldPass.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use guest_layout::memory::GuestMemory;
use frame_scene::View;
use scene_extract::{GuestRead, GuestWrite};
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
pub type PartSet = HashMap<(Owner, u32), u32>;

/// One part of the world a ray met (`render.pick`): the nearest hit in it,
/// its shader and the same owner's other parts of the same material.
#[derive(Clone, Debug, PartialEq)]
pub struct StructureHit {
    pub hit: native_render::world_pick::WorldHit,
    /// The material's shader tag, by tag index (the low word of its datum).
    pub shader: Option<u32>,
    /// The owner's native draw parts of this material as `(layer, part)`:
    /// layer 3 for an opaque part, 15 for a transparent one.
    pub same_material: Vec<(u8, u32)>,
}

/// What a ray met in the active BSP's world, nearest first.
#[derive(Clone, Debug, PartialEq)]
pub struct StructurePick {
    /// The map the world is of, as the loader names it.
    pub map: String,
    /// The BSP's index in the scenario.
    pub bsp: u16,
    pub hits: Vec<StructureHit>,
}

/// What draws the world: boot's glue over the GPU world and the device.
pub trait Host: Send + Sync {
    /// The parts of the resident world the ray meets within `max`
    /// (`render.pick`); the error says why there is no world to ask.
    fn pick_structure(
        &self,
        _mem: &dyn GuestMemory,
        _origin: [f32; 3],
        _dir: [f32; 3],
        _max: f32,
    ) -> Result<StructurePick, String> {
        Err("this world host holds no resident world".into())
    }

    /// The hits of the ray in the world's transparent parts and in the
    /// opaque-list parts named by `extra` (`(owner, part)`: those another
    /// layer of the frame draws), the nearest hit of each, nearest first
    /// (`render.pick`'s `transparents`). `same_material` is left empty.
    fn pick_parts(
        &self,
        _mem: &dyn GuestMemory,
        _origin: [f32; 3],
        _dir: [f32; 3],
        _max: f32,
        _extra: &[(Owner, u32)],
    ) -> Result<Vec<StructureHit>, String> {
        Err("this world host holds no resident world".into())
    }

    /// The parts of the resident world the water renderer draws instead
    /// of the layers (`world.pick` names them water); none without a world.
    fn water_parts(&self, _mem: &dyn GuestMemory) -> Vec<(Owner, u32)> {
        Vec::new()
    }

    /// Release the displaced BSP before any stage asks for new resources.
    fn retire_bsp(&self) {}

    /// Publish completed worker resources before the frame draws its views.
    fn begin_frame(&self, _mem: &dyn GuestMemory) {}

    /// Starts the shared BSP load once the scene binds its world palettes.
    fn load_bsp(&self, _mem: &dyn GuestMemory, _bsp: u32) -> bool {
        false
    }

    /// Draw the opaque sections of a Rust-built frame scene. `select`: the
    /// camera the parts are chosen by when the view's gather read another
    /// than the view's own (the headset's cover,
    /// docs/extensions/game/vr-head-look.md "Culling"); `None`, the view's
    /// display lens.
    fn draw_scene(&self, _mem: &dyn GuestMemory, _scene: &frame_scene::FrameScene,
        _view: &View, _placements: &[u16], _select: Option<frame_scene::RenderCamera>) {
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
    view: &View, placements: &[u16], select: Option<frame_scene::RenderCamera>) {
    let host = HOST.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(host) = host {
        host.draw_scene(mem, scene, view, placements, select);
    }
}

/// What the ray meets in the active BSP's drawn world (`render.pick`).
pub fn pick_structure(
    mem: &dyn GuestMemory,
    origin: [f32; 3],
    dir: [f32; 3],
    max: f32,
) -> Result<StructurePick, String> {
    let host = HOST.lock().unwrap_or_else(|e| e.into_inner()).clone();
    host.ok_or_else(|| "no native world host is installed (headless run: nothing is drawn)".to_owned())?
        .pick_structure(mem, origin, dir, max)
}

/// What the ray meets in the world's transparent parts and in `extra`
/// (`render.pick` with `transparents`).
pub fn pick_parts(
    mem: &dyn GuestMemory,
    origin: [f32; 3],
    dir: [f32; 3],
    max: f32,
    extra: &[(Owner, u32)],
) -> Result<Vec<StructureHit>, String> {
    let host = HOST.lock().unwrap_or_else(|e| e.into_inner()).clone();
    host.ok_or_else(|| "no native world host is installed (headless run: nothing is drawn)".to_owned())?
        .pick_parts(mem, origin, dir, max, extra)
}

/// The resident world's water parts (`world.pick`): none with no host.
pub fn water_parts(mem: &dyn GuestMemory) -> Vec<(Owner, u32)> {
    let host = HOST.lock().unwrap_or_else(|e| e.into_inner()).clone();
    host.map(|h| h.water_parts(mem)).unwrap_or_default()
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

    /// One read of the whole range (a node matrix, a palette): through a
    /// setup's overlay over the sim's view that is one walk of each,
    /// where word by word it was one a word. A range the one read does
    /// not answer is read word by word, as the words would answer it.
    fn read_bytes(&self, addr: u32, buf: &mut [u8]) -> Option<()> {
        if self.0.read(addr, buf).is_ok() {
            return Some(());
        }
        scene_extract::read_words(self, addr, buf)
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

pub(crate) fn begin_frame(mem: &dyn GuestMemory) {
    let host = HOST.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(host) = host { host.begin_frame(mem); }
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
    native_map_work::bsp_load_started(native_map_work::active_bsp(mem));
    if !host.is_some_and(|host| host.load_bsp(mem, bsp)) {
        native_map_work::bsp_load_started(None);
        native_map_work::request_bsp_load();
    }
}

pub struct NativeWorld;

impl Feature for NativeWorld {
    fn manifest(&self) -> Manifest {
        Manifest::new(ID, "The static world drawn by the native GPU renderer").always_on()
            .doc("docs/engine/native-render/native-renderer.md")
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
