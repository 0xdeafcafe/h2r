//! Dynamic lights on the native renderer. The one frame's light pass
//! ([`draw_view`]) ranks the view's lights, puts them into the scene and
//! hands them to the host ([`Host::draw_view_lights`]). On with the native
//! renderer (`impl.render.native`, on by default).
pub mod chosen;
pub mod slot_visibility;
pub mod host;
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

/// Where the light layers draw in the view's pass graph: every light's
/// layers 10, 11, 14, 12 and 13 in slot 4 ([`SCENE_PASSES`]), the
/// first-person lights' in slot 10. The scene's groups give both orders
/// whatever the view's render scale ([`native_render::light_scene::passes`]).
pub const LIGHT_SLOT: frame_scene::ViewSlot = frame_scene::ViewSlot::LightAccumulation;
pub const FIRST_PERSON_SLOT: frame_scene::ViewSlot = frame_scene::ViewSlot::FirstPerson;
pub use native_render::light_scene::{PER_LIGHT_LAYERS as SCENE_PASSES, passes as scene_passes};

/// One light layer of the open view, owned, in the slot it draws in.
#[derive(Clone, Debug, PartialEq)]
pub struct ScenePass {
    pub slot: frame_scene::ViewSlot,
    pub light: frame_scene::Light,
    pub group: SceneGroup,
}

/// What the host is asked to draw: `view`'s light layers in the order the
/// game draws them ([`native_render::light_scene::order`]): slot 4's, then
/// slot 10's.
pub struct SceneDraw<'a> {
    pub passes: &'a [ScenePass],
    pub view_target: [u32; 8],
    /// The serial of the first pass; pass `n` takes `serial + n`.
    pub serial: u64,
}

/// Vibey's first-person lights over `view`, the open first-person view of
/// `scene`, handed to the host once its parts are in the frame; nothing
/// when no light host is set.
pub(crate) fn draw_first_person_lights(
    mem: &mut dyn GuestMemory,
    scene: &frame_scene::FrameScene,
    view: &frame_scene::View,
    previous: &[frame_scene::ViewKey],
) {
    let Some(host) = HOST.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
    let recorded = engine::render::light_gather::first_person::recorded(&*mem)
        .expect("one_frame: first-person recorded lights");
    let lights = chosen::first_person::lights(scene, view, previous, &recorded);
    if !lights.is_empty() {
        host.draw_first_person_lights(mem, scene, view, &lights);
    }
}

/// Whether a renderer (a host) is set. Without one nothing draws.
pub fn has_host() -> bool {
    HOST.lock().unwrap_or_else(|e| e.into_inner()).is_some()
}

/// A gathered group as the scene holds it (`frame_scene::LightGroup`),
/// copied out of the frame step: its entries and each entry's node rows
/// (empty but for an object's).
#[derive(Clone, Debug, PartialEq)]
pub struct SceneGroup {
    pub group: frame_scene::LightGroup,
    pub entries: Vec<frame_scene::LightEntry>,
    pub rows: Vec<Vec<frame_scene::Row>>,
}

impl SceneGroup {
    /// The node rows of `entry`, one of [`Self::entries`].
    pub fn rows_of(&self, entry: &frame_scene::LightEntry) -> &[frame_scene::Row] {
        self.entries
            .iter()
            .position(|e| std::ptr::eq(e, entry))
            .and_then(|n| self.rows.get(n))
            .map_or(&[], Vec::as_slice)
    }
}

pub trait Host: Send + Sync {
    /// Submit the scene's ranked light and host-light items on its bound targets.
    fn draw_view_lights(
        &self,
        _mem: &mut dyn GuestMemory,
        _lights: &[frame_scene::Light],
        _host_lights: &[frame_scene::Light],
        // Vibey's lit lights the guest did not draw ([`chosen::beyond_guest`]):
        // drawn in a Vibey frame alone.
        _beyond_guest: &[frame_scene::Light],
        // The handles of the guest's unshadowed cones among `_lights` the
        // renderer shadows under Shadows Ultra ([`chosen::guest_casts`]):
        // each draws its shadowed sequence where the frame shadows cones
        // and its unshadowed pass where it does not.
        _guest_casts: &[u32],
        _clusters: &[u16],
        _placements: &[u16],
        _fpu: engine::light_constants::Fpu,
    ) {
        panic!("one_frame: light host cannot draw scene light items")
    }

    /// Vibey's first-person lights, drawn over the first-person view's parts
    /// (`scene`'s `view`) in a Vibey frame alone ([`chosen::first_person::lights`]).
    fn draw_first_person_lights(
        &self,
        _mem: &mut dyn GuestMemory,
        _scene: &frame_scene::FrameScene,
        _view: &frame_scene::View,
        _lights: &[frame_scene::Light],
    ) {
        panic!("one_frame: light host cannot draw first-person lights")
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
