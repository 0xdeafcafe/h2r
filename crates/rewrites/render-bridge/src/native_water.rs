//! Water edge blending at layer 6. The game frame supplies visible BSP
//! clusters and placements, then runs the ocean teardown after the edges.
//! See docs/rewrites/native-render/world/native-water-fog.md.

use std::sync::{Arc, Mutex};

use guest_layout::memory::GuestMemory;

use hooks::{BuildError, Builder, Feature, Manifest};

pub const ID: &str = "native-water";
/// Whether the native water is on.
pub fn on(_: &hooks::Switches) -> bool {
    true
}

/// Bit 4 of `0x004b9fe0`: set, `0x0003c3c0(0, 0)` runs instead of the
/// water setup and layer 6 does not draw (the lifted port's `0x0002c0ee`).
pub const WATER_GATE: u32 = 0x004b_9fe0;

/// What draws the water edge blend: boot's glue over the GPU world and
/// the device.
pub trait Host: Send + Sync {
    fn draw_view(&self, _mem: &dyn GuestMemory, _key: frame_scene::ViewKey, _clusters: &[u16], _placements: &[u16]) {
        panic!("one_frame: missing water view producer");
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

pub struct NativeWater;

impl Feature for NativeWater {
    fn manifest(&self) -> Manifest {
        Manifest::new(ID, "Native water edge blend").always_on()
            .doc("docs/rewrites/native-render/native-renderer.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        if !on(b.switches()) {
            return Ok(());
        }
        // The teardown after it: its gates and its ocean's steps in Rust
        // (docs/rewrites/render-bridge/display.md, "The water end").
        crate::water_end::place(b);
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        Ok(())
    }
}

