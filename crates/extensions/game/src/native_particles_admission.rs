//! The effects' host (`render_bridge::native_particles`): particles,
//! contrails, effect quads, the immediate effect leaves and the flares'
//! fans. A cut setup's Rust material is made and held
//! ([`material_proof`]). Particles are births of the frame's GPU particle
//! set (`native_particle_systems`), drawn by the frame graph's slot 9
//! stage; the draws of the other producers have no native stage yet, so
//! each of their sites panics by name.

use std::sync::Arc;

use guest_layout::memory::GuestMemory;
use native_render::effect_geometry::DynamicCall;
use native_render::effect_immediate::Site;
use native_render::flares;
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

    fn try_dynamic(&self, _: &mut dyn GuestMemory, _: u32, _: Option<u32>) -> bool {
        unimplemented!("particles: a contrail or effect quad drawn from its generated stream")
    }

    fn material_cut(&self, mem: &mut dyn GuestMemory, kind: Kind) -> Result<(), &'static str> {
        material_proof::hold(kind, material_proof::cut(mem, kind)?);
        Ok(())
    }

    fn arm(&self, _: &mut dyn GuestMemory, _: &Call) -> bool {
        unimplemented!("particles: a particle call's guest draw")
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

/// Installs the effects' host and the particle mirror's.
pub fn install() {
    render_bridge::native_particles::set_host(Arc::new(Effects));
    mirror_host::install();
}
