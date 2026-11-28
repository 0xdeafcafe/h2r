//! The effects' host (`render_bridge::native_particles`): particles,
//! contrails, effect quads and billboards' bitmaps. A cut setup's Rust
//! material is made and held ([`material_proof`]). Particles are births
//! of the frame's GPU particle set (`native_particle_systems`), drawn by
//! the frame graph's slot 9 stage; contrails are items of the view's
//! effects (`native_effect_items`), drawn by its ribbon stage, as are the
//! light volumes' and lens flare reflections' billboards
//! (`render_bridge::native_billboards`), whose bitmaps are decoded here.

use std::sync::Arc;

use guest_layout::memory::GuestMemory;
use render_bridge::effect_materials::Kind;
use render_bridge::native_particles::{Call, Host, Producer};

mod material_proof;
pub(crate) mod mirror_host;

struct Effects;

impl Host for Effects {
    /// The guest's particle draw feeds a draw the native stage does from
    /// its own data: every particle whose system builds is a birth of the
    /// frame's set (the walk's batches, or the mirror's,
    /// `native_particle_systems`), and the guest's emitter never runs for
    /// it. One that reaches here is of a system the set cannot build
    /// (`accepts`' named refusal): it has no native draw, so it panics.
    fn try_emit(&self, _: &mut dyn GuestMemory, call: &Call) -> bool {
        unimplemented!(
            "particles: the guest's particle emitter reached a draw of a system the GPU particle set cannot build (see its `accepts` refusal), return {:#x}, {} attribute slots set",
            call.return_address,
            call.emission.attributes.iter().flatten().count()
        )
    }

    /// A contrail becomes an item of the open view's effects, drawn by
    /// the frame graph's ribbon stage (`native_effect_items`).
    fn try_dynamic(&self, mem: &mut dyn GuestMemory, esp: u32, data: Option<u32>) -> bool {
        crate::native_effect_items::draw(mem, esp, data)
    }

    fn material_cut(&self, mem: &mut dyn GuestMemory, kind: Kind) -> Result<(), &'static str> {
        material_proof::hold(kind, material_proof::cut(mem, kind)?);
        Ok(())
    }

    /// A billboard's bitmap, decoded from the running map
    /// (`native_effect_items`).
    fn register_bitmap(&self, mem: &dyn GuestMemory, bitmap: u32, image: i16) -> Result<(), &'static str> {
        crate::native_effect_items::register(mem, bitmap, image)
    }

    fn publish(&self, _: &mut dyn GuestMemory, _: Producer, _: u32) {}

    fn finish(&self, _: &mut dyn GuestMemory, _: Producer) {}
}

/// Installs the effects' host and the particle mirror's.
pub fn install() {
    render_bridge::native_particles::set_host(Arc::new(Effects));
    mirror_host::install();
}
