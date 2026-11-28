//! Dynamic lights on the native renderer. The one frame's light pass
//! ([`draw_view`]) ranks the view's lights, puts them into the scene and
//! hands them to the host ([`Host::draw_view_lights`]). The light layers
//! the scene holds as groups ([`SceneGroup`], [`scene_frame`],
//! [`typed_groups`]) are drawn by the host ([`draw_cut_light`],
//! [`draw_scene`]); `walk` and the light-layer end hook keep the guest
//! light layers' bookkeeping. On with the native renderer
//! (`impl.render.native`, on by default).
pub mod chosen;
mod first_person;
pub mod slot_visibility;
mod frame;
mod handoff;
pub mod host;
pub mod object_shadow_scene;
pub mod scene_frame;
mod view;
pub(crate) use view::draw_view;
mod typed;
mod typed_groups;
pub mod walk;

pub use handoff::Source;
pub use typed_groups::GroupRefusal;

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use guest_layout::handle::DatumHandle;
use guest_layout::memory::GuestMemory;
use guest_layout::points;
use engine::render::light;
use native_render::camera::GuestRead;
use native_render::light_list::SortedCall;
use native_render::lights::{Light, LightConstants};

use crate::native_map_work::Stage;
use hooks::{BuildError, Builder, Feature, Manifest};

pub const ID: &str = "native-lights";

/// Whether the native lights are on.
pub fn on(_: &hooks::Switches) -> bool {
    true
}

/// The light's list, which `RENDER_LIGHT_PASSES` makes current for its
/// layers (`0x000312c4`; a list as `native_render::skip` reads it: its
/// count at `+4`, the light's first item at `+0xc`, the items at `+0x14`).
pub const LIGHT_LIST: u32 = 0x004c_1a60;

/// `RENDER_LIGHT_PASSES`' draws of the light's own list, by the layer
/// draw's return address: 14 (`0x000313dd`), 12 (`0x0003144a`) and 13
/// (`0x000314ca`). The gathered walk takes any of them; the resolved-draw
/// path takes 12 and 13 ([`RESOLVED_LAYERS`]). Layers 10 and 11 are the
/// shadow stage's (`native_render::shadows::site`); the first-person
/// lights' draws on the same list are [`FIRST_PERSON_LAYERS`].
pub const SPLIT_LAYERS: [(u32, u32); 3] = [(14, 0x0003_13e2), (12, 0x0003_144f), (13, 0x0003_14cf)];

/// The first-person lights' (`0x000404b0`) draws of the light's list, by
/// the layer draw's return address, in their order: 11 (`0x00040642`),
/// 14 (`0x000406ab`), 12 (`0x00040718`) and 13 (`0x0004079c`). Their 12
/// and 13 are drawn from the scene alone when the scene holds the group
/// whole (`walk`); every other draw, and a group the host refuses, keeps
/// its handlers. The resolved-draw path takes none of them. Under the
/// first-person body ([`first_person`]) the draw's caller is read through
/// `passes::caller`.
pub const FIRST_PERSON_LAYERS: [(u32, u32); 4] = [
    (11, 0x0004_0642),
    (14, 0x0004_06ab),
    (12, 0x0004_0718),
    (13, 0x0004_079c),
];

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

/// `view`'s light layers, owned, in draw order.
pub fn gather_scene_passes(scene: &frame_scene::FrameScene, view: &frame_scene::View) -> Vec<ScenePass> {
    native_render::light_scene::order(scene, view)
        .into_iter()
        .map(|(slot, light, group)| {
            let entries = scene.entries_of(group).to_vec();
            let rows = entries.iter().map(|e| scene.pose_rows(e).to_vec()).collect();
            ScenePass {
                slot,
                light: scene.lights[light as usize].clone(),
                group: SceneGroup { group: group.clone(), entries, rows },
            }
        })
        .collect()
}

/// Whether the scene's own light path runs this frame: the host draws
/// the scene's light layers, so the guest's light frame is cut
/// ([`crate::cut`], row `dynamic_lights`). Without it the frame body
/// gathers and the guest's passes draw.
/// Whether a renderer (a host) is set. Without one nothing draws.
pub fn has_host() -> bool {
    HOST.lock().unwrap_or_else(|e| e.into_inner()).is_some()
}

pub fn scene_path_ready() -> bool {
    HOST.lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .is_some_and(|h| h.draws_scene())
}

/// What the host holds for an entry's state ([`Host::held_state`]);
/// nothing without a host.
pub fn held_state(mem: &dyn GuestMemory) -> frame_scene::EntryState {
    let host = HOST.lock().unwrap_or_else(|e| e.into_inner()).clone();
    host.map_or_else(frame_scene::EntryState::default, |h| h.held_state(mem))
}

static SCENE_DRAWN: AtomicU64 = AtomicU64::new(0);

/// Light layers the host drew from the scene's groups (slots 4 and 10).
pub fn scene_drawn() -> u64 {
    SCENE_DRAWN.load(Ordering::Relaxed)
}

/// Draws the open view's light layers from the scene, once its light pass
/// is over: the native producer the cut `dynamic_lights` leaves the frame
/// to. Returns the layers drawn.
pub fn draw_scene(mem: &mut dyn GuestMemory, passes: &[ScenePass]) -> usize {
    if passes.is_empty() || Stage::Lights.standing_down() {
        return 0;
    }
    let Some(view_target) = VIEW_TARGET.get() else {
        refused("light view target unavailable");
        return 0;
    };
    let Some(host) = HOST.lock().unwrap_or_else(|e| e.into_inner()).clone() else {
        return 0;
    };
    host.flush_light_run(mem);
    let serial = SERIAL.fetch_add(passes.len() as u64, Ordering::Relaxed);
    let drawn = host.draw_scene(mem, SceneDraw { passes, view_target, serial });
    SCENE_DRAWN.fetch_add(drawn as u64, Ordering::Relaxed);
    drawn
}

/// Draws one cut light's layers (`passes`, all of one light) now, at its
/// passes `0x00031170` or its first-person slot, on `view_target`: the
/// place the guest's own passes would draw them. `false` when the host
/// refuses or is not there, or the target is unknown: nothing is drawn,
/// and the caller runs the guest's passes, so a light the host cannot
/// take is never dropped. A light with no drawn layer draws nothing.
pub(crate) fn draw_cut_light(
    mem: &mut dyn GuestMemory,
    passes: &[ScenePass],
    view_target: Option<[u32; 8]>,
) -> bool {
    if passes.is_empty() {
        return true;
    }
    if Stage::Lights.standing_down() {
        return false;
    }
    let (Some(view_target), Some(host)) = (view_target, HOST.lock().unwrap_or_else(|e| e.into_inner()).clone())
    else {
        return false;
    };
    let serial = SERIAL.fetch_add(passes.len() as u64, Ordering::Relaxed);
    // A light of slot 4 the host can draw tiled joins its run, drawn when
    // the run ends ([`flush_light_run`]); any other draws after the run.
    let draw = SceneDraw { passes, view_target, serial };
    if passes[0].slot == LIGHT_SLOT && host.hold_scene_light(mem, &draw) {
        SCENE_DRAWN.fetch_add(passes.len() as u64, Ordering::Relaxed);
        return true;
    }
    host.flush_light_run(mem);
    if !host.draw_scene_light(mem, draw) {
        return false;
    }
    SCENE_DRAWN.fetch_add(passes.len() as u64, Ordering::Relaxed);
    true
}

/// Draws the host's held run of lights ([`Host::hold_scene_light`]) now:
/// before anything else draws on the view's target (a light the guest or
/// the host draws per light, the first-person lights) and at the end of
/// the view's light frame. Returns the lights drawn.
pub fn flush_light_run(mem: &mut dyn GuestMemory) -> usize {
    match HOST.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        Some(host) => host.flush_light_run(mem),
        None => 0,
    }
}

/// The game view's target, read at the view's start.
pub(crate) fn view_target() -> Option<[u32; 8]> {
    VIEW_TARGET.get()
}

/// The target the device has bound now.
pub(crate) fn bound_target() -> Option<[u32; 8]> {
    HOST.lock().unwrap_or_else(|e| e.into_inner()).clone()?.target()
}

/// Draws the first-person lights' layers the scene path took
/// at the loop's exit, on the target then
/// bound. Returns the layers drawn.
pub fn draw_first_person_scene(mem: &mut dyn GuestMemory, passes: &[ScenePass]) -> usize {
    if passes.is_empty() || Stage::Lights.standing_down() {
        return 0;
    }
    let Some(host) = HOST.lock().unwrap_or_else(|e| e.into_inner()).clone() else {
        return 0;
    };
    let Some(view_target) = host.target() else {
        refused("first-person light view target unavailable");
        return 0;
    };
    host.flush_light_run(mem);
    let serial = SERIAL.fetch_add(passes.len() as u64, Ordering::Relaxed);
    let drawn = host.draw_scene(mem, SceneDraw { passes, view_target, serial });
    SCENE_DRAWN.fetch_add(drawn as u64, Ordering::Relaxed);
    drawn
}

/// The layers the resolved-draw path admits: diffuse and specular.
pub const RESOLVED_LAYERS: u32 = 1 << 12 | 1 << 13;

pub struct Dispatch {
    pub light: Light,
    pub serial: u64,
    /// The layer being drawn, 12 or 13.
    pub layer: u32,
    pub shader_gel: Option<(u32, u32)>,
    pub view_target: [u32; 8],
    pub sorted: SortedCall,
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

/// A layer the light's steps draw, whose group the scene holds whole: the
/// host may draw it from the scene alone, and then no handler runs
/// (framescene.md, slice 4).
pub struct Alone<'a> {
    pub light: Light,
    pub serial: u64,
    /// 12 or 13.
    pub layer: u32,
    pub shader_gel: Option<(u32, u32)>,
    pub view_target: [u32; 8],
    pub group: &'a SceneGroup,
}

/// A shadow layer whose whole gathered group is in the scene.
pub struct ShadowAlone<'a> {
    pub view: u32,
    pub group: &'a SceneGroup,
    /// The running dynamic light's static gel, when it has one.
    pub light: Option<LightConstants>,
}

pub trait Host: Send + Sync {
    /// Submit the scene's ranked light and host-light items on its bound targets.
    fn draw_view_lights(
        &self,
        _mem: &mut dyn GuestMemory,
        _lights: &[frame_scene::Light],
        _host_lights: &[frame_scene::Light],
        _clusters: &[u16],
        _placements: &[u16],
        _fpu: engine::light_constants::Fpu,
    ) {
        panic!("one_frame: light host cannot draw scene light items")
    }

    fn retire_map(&self) {}

    /// Plan a sorted prefix of one layer. The handlers still emit their
    /// D3D packets so each native draw can fall back in the same queue
    /// slot. A light asks once per layer it draws.
    fn submit(&self, mem: &mut dyn GuestMemory, dispatch: Dispatch) -> bool;
    fn clear_admission(&self);
    /// Before the guest constants or gel quad for this invocation.
    fn checkpoint_gel(&self, serial: u64);
    fn target(&self) -> Option<[u32; 8]>;
    /// Draw `alone`'s layer from the scene at this point of the device's
    /// queue, before its handlers would run; `false` leaves the layer to
    /// them, nothing issued.
    fn draw_alone(&self, _mem: &mut dyn GuestMemory, _alone: Alone<'_>) -> bool {
        false
    }
    /// Draw the host's own lights' layers 12 and 13 ([`host`]) in the view
    /// whose light pass is over: each [`host::HostLight`] a sphere of its
    /// constants, the geometry it touches the host's to choose. Returns
    /// the lights drawn; a light it keeps draws nothing.
    fn draw_host(&self, _mem: &mut dyn GuestMemory, _draw: host::HostDraw<'_>) -> usize {
        0
    }
    /// Whether the host draws the scene's light layers ([`Self::draw_scene`])
    /// and the frame fills the scene's groups itself, so the guest's light
    /// frame can be cut whole.
    fn draws_scene(&self) -> bool {
        false
    }
    /// The entry state ([`frame_scene::EntryState`]) the host can draw a
    /// layer 12 or 13 entry with now: `aux_depth` while the device holds
    /// what the auxiliary state toggle leaves off and the toggle's values
    /// read, `fade` while the stipple is off and at rest. An entry with
    /// state the host does not hold keeps the guest's passes
    /// ([`held_state`]).
    fn held_state(&self, _mem: &dyn GuestMemory) -> frame_scene::EntryState {
        frame_scene::EntryState::default()
    }
    /// Draw `draw`'s light layers from the scene, slot 4's and then slot
    /// 10's, in the view whose light pass is over. Returns the layers
    /// drawn; one it keeps draws nothing.
    fn draw_scene(&self, _mem: &mut dyn GuestMemory, _draw: SceneDraw<'_>) -> usize {
        0
    }
    /// Take one cut light of slot 4 into the run of lights drawn tiled
    /// (docs/graphics/native-light-tiles.md): `true` holds it, and
    /// [`Self::flush_light_run`] draws it with the run's others or, when
    /// the run cannot draw tiled, on its per-light pass. `false` holds
    /// nothing; the caller flushes the run and draws the light per light.
    fn hold_scene_light(&self, _mem: &mut dyn GuestMemory, _draw: &SceneDraw<'_>) -> bool {
        false
    }
    /// Draws the held run, if any; the lights drawn.
    fn flush_light_run(&self, _mem: &mut dyn GuestMemory) -> usize {
        0
    }
    /// Draw one cut light's layers now, where its passes or its
    /// first-person slot stand ([`draw_cut_light`]), as one sequence.
    /// `false` issues nothing, and the guest's passes draw the light.
    fn draw_scene_light(&self, _mem: &mut dyn GuestMemory, _draw: SceneDraw<'_>) -> bool {
        false
    }
    /// Draw the view's object shadows from the scene in slot 3, before
    /// layer 7. Returns the shadows drawn; one it keeps draws nothing.
    fn draw_object_shadows(
        &self,
        _mem: &mut dyn GuestMemory,
        _draw: object_shadow_scene::ObjectShadowDraw<'_>,
    ) -> usize {
        0
    }
    /// Draw E3's chosen lights beyond the guest's ([`chosen`]) in the view
    /// whose light pass is over: each [`chosen::ChosenLight`]'s layers 12
    /// and 13 over the geometry its sphere meets, queued as a scene stage
    /// of E3 alone (`native_render::Stage::lighting_only`). Returns the
    /// lights queued; a light it keeps draws nothing.
    fn draw_chosen(&self, _mem: &mut dyn GuestMemory, _draw: chosen::ChosenDraw<'_>) -> usize {
        0
    }
    /// Draw E3's chosen first-person lights that retail's first-person
    /// pass did not record ([`chosen::first_person`]): each light's layers
    /// 12 and 13 over the first-person view's object parts, posed by
    /// their node rows, queued as a scene stage of E3 alone. Returns the
    /// lights queued; a light it keeps draws nothing.
    fn draw_first_person(
        &self,
        _mem: &mut dyn GuestMemory,
        _draw: chosen::first_person::FirstPersonDraw<'_>,
    ) -> usize {
        0
    }
    /// Draw a caster group from the scene, or return the refusal category
    /// the shadow stage counts. No draw is issued on refusal.
    fn draw_shadow_alone(
        &self,
        _mem: &mut dyn GuestMemory,
        _alone: ShadowAlone<'_>,
    ) -> Result<(), &'static str> {
        Err("device")
    }
}

static HOST: Mutex<Option<Arc<dyn Host>>> = Mutex::new(None);
static SERIAL: AtomicU64 = AtomicU64::new(0);

/// The light whose passes run: the layers of [`RESOLVED_LAYERS`] its
/// steps draw and that have not run yet, and the one running.
struct Candidate {
    light: Light,
    serial: u64,
    shader_gel: Option<(u32, u32)>,
    layers: u32,
    inside: Option<u32>,
    /// A first-person light's (`0x000404b0`): its layers are drawn only
    /// alone, and the object shadows do not read its constants.
    first_person: bool,
}
thread_local! {
    static CANDIDATE: RefCell<Option<Candidate>> = const { RefCell::new(None) };
    static VIEW_TARGET: Cell<Option<[u32; 8]>> = const { Cell::new(None) };
    /// The first-person light whose layers draw: its entry's datum
    /// address in `light_passes::FIRST_PERSON_LIGHTS` and the order (in
    /// [`FIRST_PERSON_LAYERS`]) of its last layer draw.
    static FIRST_PERSON: Cell<Option<(u32, usize)>> = const { Cell::new(None) };
}

pub fn set_host(host: Arc<dyn Host>) {
    *HOST.lock().unwrap_or_else(|e| e.into_inner()) = Some(host);
}

pub(crate) fn retire_map() {
    let host = HOST.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(host) = host {
        host.retire_map();
    }
}

struct Ro<'a>(&'a dyn GuestMemory);

impl GuestRead for Ro<'_> {
    fn read_u32(&self, addr: u32) -> Option<u32> {
        self.0.u32(addr).ok()
    }
}

/// A light's passes are over: a layer it was to draw that never ran is
/// refused.
fn finish_candidate() {
    if CANDIDATE.take().is_some_and(|c| c.layers != 0) {
        refused("no eligible sorted geometry dispatch");
    }
}

/// The running layer is over, or another stage owns it: it leaves the
/// candidate, whose other layer stays.
fn leave_layer() -> Option<u32> {
    CANDIDATE.with_borrow_mut(|slot| {
        let c = slot.as_mut()?;
        let layer = c.inside.take()?;
        c.layers &= !(1 << layer);
        Some(layer)
    })
}

/// The dynamic light at an indexed emission from its diffuse or specular
/// layer. The sorted reservation may already have consumed the layer bit.
pub struct IndexedLight {
    pub targets: [u32; 2],
    pub serial: u64,
    pub shader_gel: Option<(u32, u32)>,
}

pub fn indexed_light(layer: u32, caller: u32, list: u32) -> Option<IndexedLight> {
    if !matches!(layer, 12 | 13) || list != LIGHT_LIST || !SPLIT_LAYERS.contains(&(layer, caller)) {
        return None;
    }
    CANDIDATE.with_borrow(|candidate| {
        let current = candidate.as_ref().filter(|c| !c.first_person)?;
        let [color, depth, ..] = VIEW_TARGET.get()?;
        Some(IndexedLight {
            targets: [color, depth],
            serial: current.serial,
            shader_gel: current.shader_gel,
        })
    })
}

pub fn new_view() {
    handoff::new_view();
    finish_candidate();
    FIRST_PERSON.set(None);
    SERIAL.fetch_add(1, Ordering::Relaxed);
    let host = HOST.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let target = host.and_then(|h| {
        h.clear_admission();
        h.target()
    });
    VIEW_TARGET.set(target);
}

/// Forgets the pending light candidate and the view's target, without
/// refusing or setting anything back: a snapshot load, whose guest RAM is
/// not the memory they were read from. Takes no device lock (unlike
/// [`new_view`], which asks the host for the next view's target).
pub fn forget_runs() {
    slot_visibility::forget();
    first_person::forget();
    handoff::forget();
    CANDIDATE.take();
    VIEW_TARGET.set(None);
    FIRST_PERSON.set(None);
    if let Some(host) = HOST.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        host.clear_admission();
    }
}

/// The light `handle` as the passes would draw it, with the caller's
/// shadow decision and weight. `None` when the record cannot be read, is
/// gone, or fails the record's checks (`light::LightRecord::check`).
pub fn read_light(mem: &dyn GuestMemory, handle: u32, shadow: bool, weight: f32) -> Option<Light> {
    let r = light::read(mem, DatumHandle(handle)).ok()??.ok()?;
    r.check().ok()?;
    Some(Light {
        handle,
        definition: r.definition.0,
        position: r.position,
        forward: r.forward,
        up: r.up,
        colour_a: r.colour_a,
        colour_b: r.colour_b,
        intensity: r.intensity,
        bounds: (r.bounds_centre, r.bounds_radius),
        shadow,
        weight,
        constants: None,
    })
}

fn refused(why: &'static str) -> bool {
    timeline::native::Stage::Lights.count(timeline::native::Metric::RefusedOwnership, 1);
    static SEEN: std::sync::LazyLock<Mutex<HashSet<&'static str>>> =
        std::sync::LazyLock::new(|| Mutex::new(HashSet::new()));
    if SEEN.lock().unwrap_or_else(|e| e.into_inner()).insert(why) {
        eprintln!("native-lights: a light keeps its D3D passes: {why}");
    }
    false
}

/// The registers at the light passes' entry the constants need: EAX the
/// `ligh` datum, ECX the light volume, ESP (the return address; the light
/// datum, its frame, the shadow word and the weight above it), and the
/// floating-point modes the arithmetic runs under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub eax: u32,
    pub ecx: u32,
    pub esp: u32,
    pub mxcsr: u32,
    pub x87_control: u16,
}

impl Entry {
    fn fpu(&self) -> engine::light_constants::Fpu {
        engine::light_constants::Fpu {
            mxcsr: self.mxcsr,
            x87_control: self.x87_control,
        }
    }
}

/// The light's constants as `0x00031170` sets them for `source`: its call
/// to `0x0004a1e0` (`engine::light_constants`), then its flag code
/// (`engine::light_passes::pass_flags`). Reads guest memory, writes none.
/// `None` when a read faults or the arithmetic would raise an unmasked
/// exception. The per-layer candidate needs only the frame and flags.
/// Whole-pass admission also computes the sphere's six projected words. S: the item lists `0x00040e90` (the passes' first call)
/// leave what `0x0004a1e0` reads alone, but for the casters' layer 10,
/// which `source`'s shadow word carries.
pub fn source_constants(
    mem: &dyn GuestMemory,
    source: &Source,
    fpu: engine::light_constants::Fpu,
) -> Option<LightConstants> {
    use engine::light_constants as lc;
    use engine::light_passes as lp;
    let g = lc::light_globals(mem, &source.call, fpu, &mut |_| None).ok()?;
    let f = lp::pass_flags(mem, &g, source.call.shadow as u8, fpu.mxcsr).ok()?;
    constants_of(mem, &g, f.flags, source.call.definition)
}

/// The constants of the light whose `0x0004a1e0` call has run and whose
/// flags are set: the globals as the call left them
/// (`engine::light_constants::LightGlobals::stored`) and the flags at
/// `[0x004ba014]`. The first-person lights' (`0x000404b0`): their call's
/// light volume is a local of the loop's frame, and the loop sets the
/// flags itself (`light_passes::first_person_steps`), so they are read,
/// not computed. `None` when a read faults.
pub fn stored_light_constants(mem: &dyn GuestMemory) -> Option<LightConstants> {
    let g = engine::light_constants::LightGlobals::stored(mem).ok()?;
    let flags = mem.u32(engine::light_passes::global::PASS_FLAGS).ok()?;
    constants_of(mem, &g, flags, g.definition)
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
        gel,
        animated_gel: gel_shader != u32::MAX,
    })
}

pub struct NativeLights;

impl Feature for NativeLights {
    fn manifest(&self) -> Manifest {
        Manifest::new(
            ID,
            "Dynamic lights and their shadows drawn by the native GPU renderer",
        )
        .doc("docs/graphics/native-renderer.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        // Switched off, or not placed with render-timing: no hooks, nothing
        // held. Placed: the pending light (`CANDIDATE`) and the view's
        // target (`VIEW_TARGET`) belong to the render they were read in,
        // so a load drops them ([`forget_runs`]).
        if !on(b.switches()) {
            b.snapshot(hooks::SnapshotPolicy::Stateless);
            return Ok(());
        }
        if b.switches().feature(crate::render_timing::ID, false) {
            b.snapshot(hooks::SnapshotPolicy::Stateless);
            eprintln!(
                "native-lights: not placed with render-timing on (its light passes' timer needs their end)"
            );
            return Ok(());
        }
        b.raw()
            .observe_before(&points::LAYER_END, "native_lights_end", |_| {
                if Stage::Lights.standing_down() {
                    return;
                }
                if leave_layer().is_some() {
                    refused("no eligible sorted geometry dispatch");
                }
                if let Some(host) = HOST.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                    host.clear_admission();
                }
            })
            .context_only();
        b.snapshot(hooks::SnapshotPolicy::section(Vec::new, |_, _| {
            forget_runs();
            Ok(())
        }));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    /// The tests that install a host hold this: the host is global.
    static HOST_TEST: std::sync::Mutex<()> = std::sync::Mutex::new(());
    use super::*;
    use guest_layout::FlatMemory;

    struct Stub(bool);

    impl Host for Stub {
        fn submit(&self, _: &mut dyn GuestMemory, _: Dispatch) -> bool {
            false
        }
        fn clear_admission(&self) {}
        fn checkpoint_gel(&self, _: u64) {}
        fn target(&self) -> Option<[u32; 8]> {
            None
        }
        fn draw_alone(&self, _: &mut dyn GuestMemory, alone: Alone<'_>) -> bool {
            self.0 && alone.group.entries.is_empty()
        }
    }

    /// Records the slots of the layers it is asked to draw.
    struct Records(Mutex<Vec<u8>>);

    impl Host for Records {
        fn submit(&self, _: &mut dyn GuestMemory, _: Dispatch) -> bool {
            false
        }
        fn clear_admission(&self) {}
        fn checkpoint_gel(&self, _: u64) {}
        fn target(&self) -> Option<[u32; 8]> {
            None
        }
        fn draws_scene(&self) -> bool {
            true
        }
        fn draw_scene(&self, _: &mut dyn GuestMemory, draw: SceneDraw<'_>) -> usize {
            let mut slots = self.0.lock().unwrap();
            slots.extend(draw.passes.iter().filter_map(|p| p.slot.number()));
            draw.passes.len()
        }
    }

    #[test]
    fn a_scene_with_one_dynamic_light_records_the_slot_4_pass() {
        let _host = HOST_TEST.lock().unwrap_or_else(|e| e.into_inner());
        use frame_scene::{GroupSite, SceneBuilder, SceneId, SceneLight, Stamp, ViewKey, ViewKind};
        let mut b = SceneBuilder::default();
        b.begin(SceneId::default());
        b.open_view(
            ViewKey { kind: ViewKind::Game, player: 0, view: 0 },
            frame_scene::RenderCamera {
                position: [0.0; 3],
                forward: [1.0, 0.0, 0.0],
                up: [0.0, 0.0, 1.0],
                fov: 1.0,
                projection_xy: None,
                viewport: [0, 0, 480, 640],
                near: 0.1,
                far: 100.0,
            },
        )
        .unwrap();
        b.push_light(SceneLight { handle: 1, definition: 2, flags: 7, ..Default::default() }, &[]).unwrap();
        b.push_light_group(
            frame_scene::LightGroup {
                light: 0,
                layer: 12,
                site: GroupSite::Light,
                projection: None,
                pass: None,
                entries: 0..0,
                remainder: 0,
            },
            &[],
        )
        .unwrap();
        let scene = b.seal(Stamp::default()).unwrap();
        let passes = gather_scene_passes(&scene, &scene.views[0]);
        assert_eq!(passes.len(), 1);
        let host = Arc::new(Records(Mutex::new(Vec::new())));
        set_host(host.clone());
        VIEW_TARGET.set(Some([1; 8]));
        let mut m = FlatMemory::new(0, 0x1000);
        assert_eq!(draw_scene(&mut m, &passes), 1);
        assert_eq!(*host.0.lock().unwrap(), [4], "the light's layer 12 in slot 4");
    }

    /// Draws a cut light now when `accept`, counting what it is handed.
    struct Cut {
        accept: bool,
        handed: Mutex<usize>,
    }

    impl Host for Cut {
        fn submit(&self, _: &mut dyn GuestMemory, _: Dispatch) -> bool {
            false
        }
        fn clear_admission(&self) {}
        fn checkpoint_gel(&self, _: u64) {}
        fn target(&self) -> Option<[u32; 8]> {
            None
        }
        fn draw_scene_light(&self, _: &mut dyn GuestMemory, draw: SceneDraw<'_>) -> bool {
            *self.handed.lock().unwrap() += draw.passes.len();
            self.accept
        }
    }

    /// Holds the lights its `tiled` says, and logs each call in order.
    struct Runs {
        tiled: fn(u32) -> bool,
        log: Mutex<Vec<String>>,
        held: Mutex<usize>,
    }

    impl Host for Runs {
        fn submit(&self, _: &mut dyn GuestMemory, _: Dispatch) -> bool {
            false
        }
        fn clear_admission(&self) {}
        fn checkpoint_gel(&self, _: u64) {}
        fn target(&self) -> Option<[u32; 8]> {
            None
        }
        fn hold_scene_light(&self, _: &mut dyn GuestMemory, draw: &SceneDraw<'_>) -> bool {
            let handle = draw.passes[0].light.handle;
            if !(self.tiled)(handle) {
                return false;
            }
            self.log.lock().unwrap().push(format!("hold {handle}"));
            *self.held.lock().unwrap() += 1;
            true
        }
        fn flush_light_run(&self, _: &mut dyn GuestMemory) -> usize {
            let n = std::mem::take(&mut *self.held.lock().unwrap());
            if n > 0 {
                self.log.lock().unwrap().push(format!("run of {n}"));
            }
            n
        }
        fn draw_scene_light(&self, _: &mut dyn GuestMemory, draw: SceneDraw<'_>) -> bool {
            self.log.lock().unwrap().push(format!("draw {}", draw.passes[0].light.handle));
            true
        }
    }

    /// A held run draws before any light drawn on its own, and at the
    /// view's end; first-person lights are never held.
    #[test]
    fn a_held_run_draws_before_a_light_drawn_per_light_and_at_the_end() {
        let _host = HOST_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let pass = |handle, slot| ScenePass {
            slot,
            light: frame_scene::Light { handle, ..Default::default() },
            group: SceneGroup {
                group: frame_scene::LightGroup {
                    light: 0,
                    layer: 12,
                    site: frame_scene::GroupSite::Light,
                    projection: None,
                    pass: None,
                    entries: 0..0,
                    remainder: 0,
                },
                entries: Vec::new(),
                rows: Vec::new(),
            },
        };
        let host = Arc::new(Runs { tiled: |h| h % 2 == 0, log: Mutex::new(Vec::new()), held: Mutex::new(0) });
        set_host(host.clone());
        let mut m = FlatMemory::new(0, 0x1000);
        for (handle, slot) in [(2, LIGHT_SLOT), (4, LIGHT_SLOT), (5, LIGHT_SLOT), (6, LIGHT_SLOT), (8, FIRST_PERSON_SLOT)] {
            assert!(draw_cut_light(&mut m, &[pass(handle, slot)], Some([1; 8])));
        }
        flush_light_run(&mut m);
        assert_eq!(
            *host.log.lock().unwrap(),
            ["hold 2", "hold 4", "run of 2", "draw 5", "hold 6", "run of 1", "draw 8"],
        );
        *HOST.lock().unwrap() = None;
    }

    /// A cut light draws at its passes or not at all: a host that refuses
    /// it, no host and no target all answer `false`, and the caller panics
    /// (`lights: host`); a light with no drawn layer needs no host.
    #[test]
    fn a_cut_light_the_host_refuses_is_not_drawn() {
        let _host = HOST_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let pass = ScenePass {
            slot: LIGHT_SLOT,
            light: frame_scene::Light::default(),
            group: SceneGroup {
                group: frame_scene::LightGroup {
                    light: 0,
                    layer: 12,
                    site: frame_scene::GroupSite::Light,
                    projection: None,
                    pass: None,
                    entries: 0..0,
                    remainder: 0,
                },
                entries: Vec::new(),
                rows: Vec::new(),
            },
        };
        let mut m = FlatMemory::new(0, 0x1000);
        *HOST.lock().unwrap() = None;
        assert!(!draw_cut_light(&mut m, std::slice::from_ref(&pass), Some([1; 8])), "no host");
        assert!(draw_cut_light(&mut m, &[], None), "nothing to draw");
        for accept in [false, true] {
            let host = Arc::new(Cut { accept, handed: Mutex::new(0) });
            set_host(host.clone());
            assert!(!draw_cut_light(&mut m, std::slice::from_ref(&pass), None), "no target");
            assert_eq!(*host.handed.lock().unwrap(), 0);
            assert_eq!(draw_cut_light(&mut m, std::slice::from_ref(&pass), Some([1; 8])), accept);
            assert_eq!(*host.handed.lock().unwrap(), 1);
        }
        *HOST.lock().unwrap() = None;
    }

    /// The layers a host is handed, with their slots.
    struct Layers(Mutex<Vec<(u8, u8)>>);

    impl Host for Layers {
        fn submit(&self, _: &mut dyn GuestMemory, _: Dispatch) -> bool {
            false
        }
        fn clear_admission(&self) {}
        fn checkpoint_gel(&self, _: u64) {}
        fn target(&self) -> Option<[u32; 8]> {
            None
        }
        fn draws_scene(&self) -> bool {
            true
        }
        fn draw_scene(&self, _: &mut dyn GuestMemory, draw: SceneDraw<'_>) -> usize {
            let mut seen = self.0.lock().unwrap();
            seen.extend(draw.passes.iter().filter_map(|p| Some((p.slot.number()?, p.group.group.layer))));
            draw.passes.len()
        }
    }

    /// A cut light's groups, put into the scene in any order, reach the
    /// host as one pass per layer in slot 4 in the passes' order 10, 11,
    /// 14, 12, 13.
    #[test]
    fn each_layer_of_a_cut_light_is_one_recorded_pass_in_order() {
        let _host = HOST_TEST.lock().unwrap_or_else(|e| e.into_inner());
        use frame_scene::{GroupSite, SceneBuilder, SceneId, SceneLight, Stamp, ViewKey, ViewKind};
        let mut b = SceneBuilder::default();
        b.begin(SceneId::default());
        b.open_view(
            ViewKey { kind: ViewKind::Game, player: 0, view: 0 },
            frame_scene::RenderCamera {
                position: [0.0; 3],
                forward: [1.0, 0.0, 0.0],
                up: [0.0, 0.0, 1.0],
                fov: 1.0,
                projection_xy: None,
                viewport: [0, 0, 480, 640],
                near: 0.1,
                far: 100.0,
            },
        )
        .unwrap();
        b.push_light(SceneLight { handle: 1, definition: 2, flags: 7, ..Default::default() }, &[]).unwrap();
        for layer in [12, 10, 13, 11, 14] {
            b.push_light_group(
                frame_scene::LightGroup {
                    light: 0,
                    layer,
                    site: GroupSite::Light,
                    projection: matches!(layer, 10 | 11).then_some([[0; 4]; frame_scene::PROJECTION_ROWS]),
                    pass: None,
                    entries: 0..0,
                    remainder: 0,
                },
                &[],
            )
            .unwrap();
        }
        let scene = b.seal(Stamp::default()).unwrap();
        let passes = gather_scene_passes(&scene, &scene.views[0]);
        let host = Arc::new(Layers(Mutex::new(Vec::new())));
        set_host(host.clone());
        VIEW_TARGET.set(Some([1; 8]));
        let mut m = FlatMemory::new(0, 0x1000);
        assert_eq!(draw_scene(&mut m, &passes), 5);
        assert_eq!(*host.0.lock().unwrap(), [(4, 10), (4, 11), (4, 14), (4, 12), (4, 13)]);
    }

    #[test]
    fn the_light_frame_is_cut_only_while_the_scene_path_runs() {
        let _host = HOST_TEST.lock().unwrap_or_else(|e| e.into_inner());
        // One implementation at the point: the frame body answers the cut.
        assert!(crate::cut::OWN_PRODUCER.contains(&"dynamic_lights"));
        assert_eq!(crate::cut::cut("dynamic_lights").map(|c| c.entry), Some(0x0003_1c80));
        set_host(Arc::new(Stub(false)));
        assert!(!scene_path_ready(), "a host that does not draw the scene leaves the frame to the body");
        set_host(Arc::new(Records(Mutex::new(Vec::new()))));
        assert!(scene_path_ready());
    }
}
