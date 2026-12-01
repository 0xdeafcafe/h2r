//! Planar fog at the game view’s layer 16. The frame passes its visible
//! BSP clusters and placements to the GPU host after the lighting stage.
//! See docs/rewrites/native-render/world/native-water-fog.md.

use std::sync::{Arc, Mutex};

use guest_layout::memory::GuestMemory;

use hooks::{BuildError, Builder, Feature, Manifest};

pub const ID: &str = "native-fog";
/// Whether the native fog is on.
pub fn on(_: &hooks::Switches) -> bool {
    true
}

/// What draws the fog: boot's glue over the GPU world and the device.
pub trait Host: Send + Sync {
    fn draw_view(&self, _mem: &dyn GuestMemory, _key: frame_scene::ViewKey, _clusters: &[u16], _placements: &[u16]) {
        panic!("one_frame: missing fog view producer");
    }
}

static HOST: Mutex<Option<Arc<dyn Host>>> = Mutex::new(None);
pub(crate) fn draw_view(mem: &dyn GuestMemory, key: frame_scene::ViewKey, clusters: &[u16], placements: &[u16]) {
    // No host when native rendering is off (headless `h2 serve`, dedicated hosts, sims): nothing draws.
    let Some(host) = HOST.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
    host.draw_view(mem, key, clusters, placements);
}

/// Installs the host (boot). Without one nothing is skipped.
pub fn set_host(host: Arc<dyn Host>) {
    *HOST.lock().unwrap_or_else(|e| e.into_inner()) = Some(host);
}

pub struct NativeFog;

impl Feature for NativeFog {
    fn manifest(&self) -> Manifest {
        Manifest::new(ID, "Planar fog drawn by the native GPU renderer").always_on()
            .doc("docs/rewrites/native-render/native-renderer.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        if !on(b.switches()) {
            return Ok(());
        }
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        Ok(())
    }
}
