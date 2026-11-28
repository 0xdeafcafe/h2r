//! The effects' host (`render_bridge::native_particles`): particles,
//! contrails, effect quads, the immediate effect leaves and the flares'
//! fans. A cut setup's Rust material is made and checked
//! ([`material_proof`]); the draws it takes come from the material's
//! guest render words and program, which no native stage draws yet, so
//! each draw site panics by name. Particles themselves are the walk's
//! ([`mirror_host`] builds their systems for `native_particle_systems`).

use std::sync::Arc;

use guest_layout::memory::GuestMemory;
use native_render::effect_geometry::DynamicCall;
use native_render::effect_immediate::Site;
use native_render::flares;
use render_bridge::effect_materials::Kind;
use render_bridge::native_particles::{Host, Producer};

mod material_proof;
pub(crate) mod mirror_host;

struct Effects;

impl Host for Effects {
    fn try_dynamic(&self, _: &mut dyn GuestMemory, _: u32, _: Option<u32>) -> bool {
        unimplemented!("particles: a contrail or effect quad drawn from its generated stream")
    }

    fn material_cut(&self, mem: &mut dyn GuestMemory, kind: Kind) -> Result<(), &'static str> {
        material_proof::cut(mem, kind)
    }

    fn arm_dynamic(&self, _: &mut dyn GuestMemory, call: &DynamicCall) -> bool {
        unimplemented!("particles: a {:?} call's guest draw", call.kind)
    }

    fn arm_effect(&self, _: &mut dyn GuestMemory, site: Site) -> bool {
        unimplemented!("particles: the immediate effect leaf {site:?}'s guest draw")
    }

    fn arm_flare(&self, _: &mut dyn GuestMemory, site: flares::Site) {
        unimplemented!("particles: the flare fan at {site:?}'s guest draw")
    }

    fn publish(&self, _: &mut dyn GuestMemory, _: Producer, _: u32) {}

    fn finish(&self, _: &mut dyn GuestMemory, _: Producer) {}
}

/// Installs the effects' host.
pub fn install() {
    render_bridge::native_particles::set_host(Arc::new(Effects));
}
