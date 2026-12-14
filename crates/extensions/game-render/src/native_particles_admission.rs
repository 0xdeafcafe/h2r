//! The effects' host (`render_bridge::native_particles`): particles,
//! contrails, effect quads and billboard bitmaps. A cut setup's Rust
//! material is made and held by [`material_proof`]. The walk's batches
//! build GPU particle systems ([`mirror_host`]) for the frame graph's
//! slot 9 stage. A refused walk panics by name. The ribbon stage draws
//! the view's contrails and the light volume and lens flare reflection
//! billboards. This host decodes their bitmaps through
//! `native_effect_items`.

use std::sync::Arc;

use guest_layout::memory::GuestMemory;
use render_bridge::effect_materials::Kind;
use render_bridge::native_particles::{Host, Producer};

mod material_proof;
pub(crate) mod mirror_host;

struct Effects;

impl Host for Effects {
    /// A contrail becomes an item of the open view's effects, drawn by
    /// the frame graph's ribbon stage (`native_effect_items`).
    fn try_dynamic(&self, mem: &mut dyn GuestMemory, esp: u32, data: Option<u32>) -> bool {
        crate::native_effect_items::draw(mem, esp, data)
    }

    fn material_cut(&self, mem: &mut dyn GuestMemory, kind: Kind) -> Result<(), &'static str> {
        material_proof::cut(mem, kind)
    }

    /// A billboard's bitmap, decoded from the running map
    /// (`native_effect_items`).
    fn register_bitmap(&self, mem: &dyn GuestMemory, bitmap: u32, image: i16) -> Result<(), &'static str> {
        crate::native_effect_items::register(mem, bitmap, image)
    }

    fn bitmap_name(&self, bitmap: u32) -> Option<String> {
        crate::native_effect_items::bitmap_name(bitmap)
    }

    fn publish(&self, _: &mut dyn GuestMemory, _: Producer, _: u32) {}

    fn finish(&self, _: &mut dyn GuestMemory, _: Producer) {}
}

/// Installs the effects' host.
pub fn install() {
    render_bridge::native_particles::set_host(Arc::new(Effects));
}
