//! `native-decorators`: the model decorators of the scene's layer 3 drawn
//! by the native renderer, instanced, instead of the guest's build and
//! per-instance draws (docs/rewrites/native-render/objects/native-decorators.md). On with the
//! native renderer (`impl.render.native`).
//!
//! The Rust view builds the visible model placements from its portal windows.
//! The frame queues the material batches through the installed host.

mod grid;

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use guest_layout::memory::GuestMemory;
use native_render::camera::{GuestRead, GuestWrite};
use native_render::decorators::{Material, Plan, plan};
use scene_extract::layout::decorators::MountedRecords;

use hooks::{BuildError, Builder, Feature, Manifest};

pub const ID: &str = "native-decorators";

/// Whether the native decorators are on.
pub fn on(_: &hooks::Switches) -> bool {
    true
}

/// What draws the decorators: boot's glue over the loaded world and the
/// D3D device.
pub trait Host: Send + Sync {
    /// The active BSP's decorator records as the native load mounted them
    /// from the map (`scene_extract::decorators::frame` reads the
    /// placements' instances from them): `None` until the world's
    /// decorator load is ready.
    fn records(&self, mem: &dyn GuestMemory) -> Option<Arc<MountedRecords>>;
    /// Has each of `materials` ready to draw, where it can be: the set's
    /// geometry read and the pass compiled, once per loaded world. Returns
    /// those that are.
    fn prepare(&self, mem: &dyn GuestMemory, materials: &[Material]) -> HashSet<Material>;
    /// Queues the native pass for `plan`.
    fn draw(&self, mem: &dyn GuestMemory, plan: Plan);
}

static HOST: Mutex<Option<Arc<dyn Host>>> = Mutex::new(None);
/// Installs the host (boot). Without one nothing is skipped.
pub fn set_host(host: Arc<dyn Host>) {
    *HOST.lock().unwrap_or_else(|e| e.into_inner()) = Some(host);
}

/// The stage's counters, for `render.scene`: the grid comparison's.
pub fn counters() -> impl Iterator<Item = (&'static str, u64)> {
    grid::counters().into_iter()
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

/// The open view's decorator materials, each once.
fn open_materials() -> Vec<Material> {
    crate::scene_step::with_open(|open| {
        let Some((scene, view)) = open else { return Vec::new() };
        let mut seen = HashSet::new();
        scene.decorators_of(view).iter().map(Material::of).filter(|m| seen.insert(*m)).collect()
    })
}

/// The host's mounted decorator records ([`Host::records`]); `None` until
/// the world's decorator load is ready.
pub(crate) fn records(mem: &dyn GuestMemory) -> Option<Arc<MountedRecords>> {
    HOST.lock().unwrap_or_else(|e| e.into_inner()).clone()?.records(mem)
}

pub(crate) fn draw_scene(mem: &dyn GuestMemory) {
    let materials = open_materials();
    if materials.is_empty() {
        return;
    }
    // No host when native rendering is off (headless): nothing to draw.
    let Some(host) = HOST.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
    let ready = host.prepare(mem, &materials);
    let plan = crate::scene_step::with_open(|open| {
        let (scene, view) = open.expect("one_frame: decorator view");
        plan(scene, view, |m| ready.contains(m))
    });
    if !plan.batches.is_empty() {
        host.draw(mem, plan);
    }
}

pub struct NativeDecorators;

impl Feature for NativeDecorators {
    fn manifest(&self) -> Manifest {
        Manifest::new(ID, "Model decorators drawn instanced by the native GPU renderer").always_on()
            .doc("docs/rewrites/native-render/objects/native-decorators.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        if !on(b.switches()) {
            return Ok(());
        }
        grid::install(b);
        Ok(())
    }
}
