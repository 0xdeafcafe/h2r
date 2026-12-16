//! Dynamic lights on the native renderer. The one frame's light pass
//! ([`draw_view`]) ranks the view's lights, puts them into the scene and
//! hands them to the host ([`Host::draw_view_lights`]). On with the native
//! renderer (`impl.render.native`, on by default).
pub mod chosen;
pub mod emitters;
pub mod slot_visibility;
pub mod glow;
pub mod host;
pub mod outcome;
mod view;
pub(crate) use view::{draw_view, visible_handles};

use std::sync::{Arc, Mutex};

use guest_layout::memory::GuestMemory;
use native_render::lights::LightConstants;

use hooks::{BuildError, Builder, Feature, Manifest};

pub const ID: &str = "native-lights";

/// Whether the native lights are on.
pub fn on(_: &hooks::Switches) -> bool {
    true
}

/// Whether a renderer (a host) is set. Without one nothing draws.
pub fn has_host() -> bool {
    HOST.lock().unwrap_or_else(|e| e.into_inner()).is_some()
}

pub trait Host: Send + Sync {
    /// Submit the scene's ranked light and host-light items on its bound targets.
    fn draw_view_lights(
        &self,
        _mem: &mut dyn GuestMemory,
        _lights: &[frame_scene::Light],
        _host_lights: &[frame_scene::Light],
        // The view's glow lights ([`glow`], `scene_step::set_glow_lights`):
        // host lights drawn in frames whose Lighting emits glow alone.
        _glow: &[frame_scene::Light],
        _clusters: &[u16],
        _placements: &[u16],
        _fpu: engine::light_constants::Fpu,
    ) {
        panic!("one_frame: light host cannot draw scene light items")
    }

    fn retire_map(&self) {}
}

static HOST: Mutex<Option<Arc<dyn Host>>> = Mutex::new(None);

pub fn set_host(host: Arc<dyn Host>) {
    *HOST.lock().unwrap_or_else(|e| e.into_inner()) = Some(host);
}

pub(crate) fn retire_map() {
    let host = HOST.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(host) = host {
        host.retire_map();
    }
}

/// [`LightConstants`] of the globals `g` with the passes' `flags` and the
/// `ligh` definition at `definition`.
fn constants_of(
    mem: &dyn GuestMemory,
    g: &engine::light_constants::LightGlobals,
    flags: u32,
    definition: u32,
) -> Option<LightConstants> {
    use engine::light_passes as lp;
    let definition_flags = mem.u32(definition).ok()?;
    let gel_shader = mem
        .u32(definition.wrapping_add(lp::DEFINITION_GEL_SHADER))
        .ok()?;
    let gel = lp::gel(
        flags,
        definition_flags,
        gel_shader,
        mem.u32(definition.wrapping_add(lp::DEFINITION_GEL)).ok()?,
    );
    Some(LightConstants {
        frame: g.frame_constants(mem).ok()?,
        flags,
        colour_a: g.colour_a_input(),
        colour_b: g.colour_b_input(),
        mode: g.mode,
        definition_flags,
        definition_8a: mem.u16(definition.wrapping_add(0x8a)).ok()?,
        definition_80: mem.u16(definition.wrapping_add(0x80)).ok()?,
        falloff_0: g.falloff[0],
        default_colour: default_colour(mem)?,
        gel,
        animated_gel: gel_shader != u32::MAX,
    })
}

/// The colour `[0x00468710]` points at, as bits: engine vector 3 of a
/// light pass, which draws with no current lighting
/// (`scene_extract::layout::object_lighting::vector_input`).
fn default_colour(mem: &dyn GuestMemory) -> Option<[u32; 3]> {
    use scene_extract::layout::object_lighting::DEFAULT_COLOUR;
    let at = mem.u32(DEFAULT_COLOUR).ok()?;
    let word = |i: u32| mem.u32(at.checked_add(4 * i)?).ok();
    Some([word(0)?, word(1)?, word(2)?])
}

pub struct NativeLights;

impl Feature for NativeLights {
    fn manifest(&self) -> Manifest {
        Manifest::new(
            ID,
            "Dynamic lights and their shadows drawn by the native GPU renderer",
        ).always_on()
        .doc("docs/engine/native-render/native-renderer.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        if !on(b.switches()) {
            b.snapshot(hooks::SnapshotPolicy::Stateless);
            return Ok(());
        }
        // The slots' visibility counts belong to the render they were read
        // in, so a load drops them.
        b.snapshot(hooks::SnapshotPolicy::section(Vec::new, |_, _| {
            slot_visibility::forget();
            Ok(())
        }));
        Ok(())
    }
}
