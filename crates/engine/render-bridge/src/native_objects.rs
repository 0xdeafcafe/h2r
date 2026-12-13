//! Third-person objects drawn from the frame's visible handles and pose rows.
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use guest_layout::memory::GuestMemory;
use frame_scene::{FrameScene, View, ViewKind, ViewSlot};
use scene_extract::GuestRead;
use scene_extract::layout::object_walk::{Entry, Run};
use native_render::objects::ItemKey;
use timeline::native::{ObjectWalk, ReservationCause, Stage};

use hooks::{BuildError, Builder, Feature, Manifest};

pub const ID: &str = "native-objects";

/// The view slot the layer-3 objects draw in: slot 1, with the opaque base.
pub const SLOT: ViewSlot = ViewSlot::OpaqueBase;

pub fn on(_: &hooks::Switches) -> bool {
    true
}

/// What the host draws natively right now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NativeSet {
    /// The map the set is for (the per-map counts start again at another).
    pub map: String,
    /// The load the set belongs to: the host's models for one map, BSP
    /// and load (`Host::draw` refuses a view planned against another).
    pub generation: u64,
    /// Object definitions by tag index (the low word of the body's `+0`
    /// datum), each with its model's node count.
    pub definitions: HashMap<u16, usize>,
    /// The parts the host draws, by (definition, section, part): what a
    /// layer-3 item's render record names ([`ItemKey`]). An item
    /// is offered to the host only when its shader is the part's and its
    /// record's implementation one the part has; the rest keep their D3D
    /// draws.
    pub parts: HashMap<(u16, u16, u8), SetPart>,
    /// Each loaded model's section node maps, by model tag datum: what
    /// sections remap their nodes through ([`DisplayGeometry::Mounted`](crate::native_scene_lists::DisplayGeometry)),
    /// since one_frame never fills the guest's geometry cache.
    pub node_maps: HashMap<u32, Vec<Vec<u8>>>,
    /// Retail VR measurements by weapon definition index and arm membership by model node.
    pub weapon_grips: HashMap<u16, native_render::hand_pose::Grip>,
    pub arm_sides: HashMap<u32, Vec<Option<native_render::hand_pose::Side>>>,
    /// Each loaded model as a look-down body: its nodes' parts and
    /// parents and its skin, what the VR own body folds away and keeps
    /// clear of the eye (`native_render::hand_pose::body::BodyRig`).
    pub body_rigs: HashMap<u32, std::sync::Arc<native_render::hand_pose::body::BodyRig>>,
    /// Each arms model's left finger bones, by node, for the middle-finger pose.
    pub arm_fingers: HashMap<u32, Vec<Option<native_render::hand_pose::FingerBone>>>,
    /// The first-person item's section geometry from that same mount.
    pub section_parts: engine::render::light_gather::first_person_items::MountedParts,
}

/// One native part: its material's shader (tag index), the
/// implementations it has (bit `n`), and those of them whose program
/// samples the texture accumulation target (drawn only while the game has
/// it bound, [`native_render::object_nodes::texaccum_bound`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SetPart {
    pub shader: u16,
    pub implementations: u8,
    pub texaccum: u8,
}

impl NativeSet {
    /// The part an item of `definition` with `key` draws, when the host
    /// draws it with the key's shader and implementation.
    pub fn part(&self, definition: u32, key: &ItemKey) -> Option<SetPart> {
        if !self.definitions.contains_key(&(definition as u16)) {
            return None;
        }
        let p = *self.parts.get(&(definition as u16, key.section, key.part))?;
        (p.shader == key.shader as u16 && key.implementation < 8 && p.implementations & (1 << key.implementation) != 0).then_some(p)
    }

    pub fn accepts(&self, definition: u32, key: &ItemKey) -> bool {
        self.part(definition, key).is_some()
    }

    pub fn node_count(&self, definition: u32) -> Option<usize> {
        self.definitions.get(&(definition as u16)).copied()
    }
}

/// Why an accepted item is given back before the host sees it, or `None`:
/// its object did not read with its model's node count, its record's node
/// rows do not read, or its part samples the texture accumulation target
/// and the game has none bound. `rows`: its record's.
pub fn item_refusal(
    m: &dyn GuestRead,
    set: &NativeSet,
    definition: u32,
    key: &ItemKey,
    frame_ok: bool,
    rows: &Result<Vec<native_render::object_nodes::Row>, String>,
) -> Option<String> {
    if !frame_ok {
        return Some("its object does not read with its model's node count".into());
    }
    let Some(part) = set.part(definition, key) else {
        return Some("not a native part".into());
    };
    if let Err(e) = rows {
        return Some(e.clone());
    }
    if part.texaccum & (1 << key.implementation) != 0 && !native_render::object_nodes::texaccum_bound(m) {
        return Some("it samples the texture accumulation target and none is bound".into());
    }
    None
}

use crate::native_scene_lists::LodDetail;

/// A model projection planned before the opaque draw, recorded after transparents.
pub struct MarkerDraw {
    pub replaced: Option<u32>,
    pub submit: Box<dyn FnOnce(&mut frame_scene::SceneBuilder)>,
}

/// What draws the objects: boot's glue over the GPU models and the device.
pub trait Host: Send + Sync {
    /// Add the visible handles and their mounted geometry to the open scene,
    /// then enqueue the view's object stage. `records` are the view's
    /// globals and objects as the sim published them after the lighting
    /// step (`native_scene_lists::publish_records`).
    fn frame_objects(
        &self, _mem: &dyn GuestMemory, _handles: &[u32], _lod: LodDetail, _records: &frame_scene::ObjectRecords,
        _scene: &mut frame_scene::SceneBuilder,
    ) {
        panic!("one_frame: visible objects have no frame producer");
    }

    fn prepare_markers(&self, _mem: &dyn GuestMemory, _scene: &frame_scene::SceneBuilder) -> Option<MarkerDraw> {
        None
    }

    /// The selected sky's draw in the open view; `mirror` the words the
    /// water's reflection made for `c[0..12]` (`0x0003bd00`), which draw
    /// it on the bound target instead of the view's.
    fn frame_sky(&self, _mem: &dyn GuestMemory, _model: u32, _inputs: frame_scene::LayerInputs, _mirror: Option<&[u32; 48]>, _scene: &mut frame_scene::SceneBuilder) {
        panic!("one_frame: selected sky has no model producer");
    }

    /// Whether the sky of render model `model` is one the atmosphere's
    /// fog leaves alone, so the view draws it after the fog's screen pass
    /// rather than before: a Halo 1 sky, which Halo 1 never fogs
    /// (docs/graphics/retire-d3d-r5.md, "The sky and the fog"). Halo 2's
    /// own skies draw before it and take the fog, as `0x0002c0d1` orders
    /// them.
    fn sky_draws_after_fog(&self, _mem: &dyn GuestMemory, _model: u32) -> bool {
        false
    }

    /// The ocean's mirror in the open view (`words` the mirrored view's
    /// `c[0..12]`, `height` the water's): the op that draws the view's
    /// opaque stages again under it when Reflections is Planar.
    fn frame_mirror(&self, _words: &[u32; 48], _height: f32, _scene: &mut frame_scene::SceneBuilder) {}

    fn retire_map(&self) {}

    /// Start the tag-index load on map activation or a snapshot's first view.
    fn preload(&self, _mem: &dyn GuestMemory) {}

    /// Reserve and commit all of a sorted run (`run`, the walk's entries
    /// from slot `first`). `view` is the frame step's open view with the
    /// scene it is in ([`crate::scene_step`]): the camera, and each
    /// object's frame and each part's rows, as extraction read them at the
    /// walk's start; `None` when the view has no camera. `consume` updates
    /// the guest loop only after all resources and both target copies are
    /// ready.
    fn draw_walk(
        &self,
        _mem: &mut dyn GuestMemory,
        _view: Option<(&FrameScene, &View)>,
        _slot: ViewSlot,
        _first: usize,
        _run: &[Entry],
        _display_lod: Option<LodDetail>,
        _consume: &mut dyn FnMut(&mut dyn GuestMemory) -> bool,
    ) -> Result<(), ObjectWalk> {
        Stage::Objects.reservation_cause(ReservationCause::Declined);
        Err(ObjectWalk::Reservation)
    }
}

fn host() -> Option<Arc<dyn Host>> {
    HOST.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub(crate) fn frame_sky(mem: &mut dyn GuestMemory) -> Result<(), guest_layout::memory::MemFault> {
    sky_in(mem, None)
}

/// Whether the selected sky draws after the atmosphere's fog
/// ([`Host::sky_draws_after_fog`]). False with no sky selected or no
/// host.
pub(crate) fn sky_after_fog(mem: &mut dyn GuestMemory) -> Result<bool, guest_layout::memory::MemFault> {
    use scene_extract::layout::sky_rows::sky_and_model;
    if mem.u8(0x004b_9ee9)? == 0 || mem.u32(0x004b_9eec)? == u32::MAX {
        return Ok(false);
    }
    let Some(host) = host() else { return Ok(false) };
    let Ok((sky, _)) = sky_and_model(&crate::native_world::Mem(&mut *mem)) else { return Ok(false) };
    let mode = mem.u32(sky + 4)?;
    Ok(host.sky_draws_after_fog(mem, mode))
}

/// The sky the ocean's reflection draws on its bound target (`0x0003bd00`
/// calls `0x0003ede0` there) under the mirrored view's constants
/// `mirror`: the same gates and the same stage as [`frame_sky`].
pub(crate) fn frame_mirrored_sky(mem: &mut dyn GuestMemory, mirror: &[u32; 48]) -> Result<(), guest_layout::memory::MemFault> {
    sky_in(mem, Some(mirror))
}

/// The ocean's mirror of the open view ([`Host::frame_mirror`]), pushed
/// in order with the reflection's bind and clear and before its sky. No
/// host (no native objects) has none to draw.
pub(crate) fn frame_mirror(words: &[u32; 48], height: f32) {
    if let Some(host) = host() {
        crate::scene_step::with_builder(|scene| host.frame_mirror(words, height, scene));
    }
}

fn sky_in(mem: &mut dyn GuestMemory, mirror: Option<&[u32; 48]>) -> Result<(), guest_layout::memory::MemFault> {
    use scene_extract::layout::sky_rows::{REST_COUNT, REST_MADE, sky_and_model};
    if mem.u8(0x004b_9ee9)? == 0 || mem.u32(0x004b_9eec)? == u32::MAX {
        crate::native_sky::step("no_sky");
        return Ok(());
    }
    let (sky, model) = sky_and_model(&crate::native_world::Mem(mem)).expect("one_frame: selected sky model");
    let nodes = mem.u32(model + 0x48)?;
    if mem.u32(REST_COUNT)? != nodes || mem.u8(REST_MADE)? == 0 {
        // The rest pose is made for this model at the next view setup
        // (`0x0003ea60`); until then the sky has no pose to draw.
        if mem.u32(REST_COUNT)? != nodes {
            mem.set_u32(REST_COUNT, nodes)?;
            mem.set_u8(REST_MADE, 0)?;
        }
        crate::native_sky::step("rest_pose_held");
        crate::frame_wait::hold("sky");
    } else {
        let mode = mem.u32(sky + 4)?;
        // No host when native rendering is off (headless): the sky draws nothing.
        let Some(host) = host() else { return Ok(()) };
        let inputs = scene_extract::layout::layer_inputs::read(&crate::native_world::Mem(mem));
        crate::scene_step::with_builder(|scene| host.frame_sky(mem, mode, inputs, mirror, scene));
    }
    Ok(())
}

/// `records`: the view's published records; without them the objects
/// draw nothing (the publisher logged why), and the markers still do.
pub(crate) fn frame_objects(
    mem: &dyn GuestMemory, handles: &[u32], records: Option<&frame_scene::ObjectRecords>,
) -> Option<MarkerDraw> {
    let Some(host) = host() else {
        assert!(handles.is_empty(), "one_frame: visible objects have no model host");
        return None;
    };
    crate::scene_step::with_builder(|scene| {
        // The markers and the objects read the sim's pool and players
        // (`crate::sim_view`), not the guest's stale copies.
        crate::sim_view::with_sim_owned(mem, |mem| {
            let markers = host.prepare_markers(mem, scene);
            let kept;
            let handles = if let Some(held) = markers.as_ref().and_then(|m| m.replaced) {
                // The held object draws as the marker's replacement: say so.
                if handles.contains(&held) {
                    let view = scene.view().map(|v| v.key.to_string()).unwrap_or_default();
                    crate::object_ledger::note_draw(
                        &view,
                        held,
                        crate::object_ledger::DrawNote::Excluded("replaced by the held marker's draw"),
                    );
                }
                kept = handles.iter().copied().filter(|h| *h != held).collect::<Vec<_>>();
                kept.as_slice()
            } else {
                handles
            };
            if let Some(records) = records.filter(|_| !handles.is_empty()) {
                host.frame_objects(mem, handles, view_lod(), records, scene);
            }
            markers
        })
    })
}

/// The cause of the objects a walk keeps when the scene step refuses
/// their extraction (`scene_kept_<site>3_object_scene`).
pub const SCENE_REFUSED: &str = "scene";

/// The objects of `entries` (each once, by handle): what a walk the scene
/// refused leaves to the guest handlers.
pub fn scene_refused(entries: &[Entry]) -> usize {
    let mut seen = std::collections::HashSet::new();
    entries.iter().filter(|e| matches!(e, Entry::Object { handle, .. } if seen.insert(*handle))).count()
}

/// What the walk does at a geometry handler call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandlerAt {
    /// The first slot of the next admitted run: the host is asked to draw
    /// the run whole.
    Run,
    /// Any other call: an object of a span the walk did not admit or of a
    /// run the host refused, an entry that is not an object, or a call
    /// outside the walk's entries. Its guest handler draws.
    Guest,
}

/// The handler call at `slot` (`None` outside the list) of a walk of
/// `entries` entries whose next admitted run is `next`.
pub fn handler_at(entries: usize, next: Option<&Run>, slot: Option<usize>) -> HandlerAt {
    match (slot, next) {
        (Some(slot), Some(run)) if slot < entries && run.slots.start == slot => HandlerAt::Run,
        _ => HandlerAt::Guest,
    }
}

/// `objects` the walk does not draw, under `reason`: they keep their
/// guest handlers' draws. Counted `native_objects_walk_fallback` and the
/// cause's `walk_*` column, and `scene_kept_<site>3_object_<cause>` in
/// `render.scene` (`site` from [`kept_site`]).
pub fn keep(site: &str, reason: ObjectWalk, objects: usize) {
    if objects == 0 {
        return;
    }
    reason.fallback(objects);
    crate::native_layers::count_kept_as(site, 3, "object", reason.name(), objects as u64);
}

/// The `scene_kept_*` site of a walk's view: `""` for the scene, `alt`
/// for the alternate view.
pub fn kept_site(kind: ViewKind) -> &'static str {
    match kind {
        ViewKind::Alternate => "alt",
        _ => "",
    }
}

/// Samples LOD Distance's display choice for a game view: the local
/// setting at the rendered output (`lod_distance`), as the record reset
/// `0x0002cb30` sampled it into the display word for a world view. The
/// one_frame game view never calls that reset, so the word it would read
/// keeps whatever an earlier view left (none: retail).
pub type DisplayLod = Arc<dyn Fn() -> LodDetail + Send + Sync>;

static VIEW_LOD: Mutex<Option<DisplayLod>> = Mutex::new(None);

/// The game view's display LOD, sampled now ([`DisplayLod`]); retail with
/// no sampler (no output or LOD Distance feature).
fn view_lod() -> LodDetail {
    let sample = VIEW_LOD.lock().unwrap_or_else(|e| e.into_inner()).clone();
    sample.map_or(LodDetail::Retail, |sample| sample())
}
static HOST: Mutex<Option<Arc<dyn Host>>> = Mutex::new(None);
/// Installs the host (boot). Without one nothing is skipped.
pub fn set_host(host: Arc<dyn Host>) {
    *HOST.lock().unwrap_or_else(|e| e.into_inner()) = Some(host);
}

pub(crate) fn retire_map() {
    if let Some(host) = host() { host.retire_map(); }
}

pub struct NativeObjects;

impl NativeObjects {
    /// With the game view's display LOD taken from `lod` at each frame.
    pub fn with_display_lod(lod: Option<DisplayLod>) -> impl Feature {
        SceneObjects(lod)
    }
}

impl Feature for NativeObjects {
    fn manifest(&self) -> Manifest {
        Manifest::new(ID, "Objects' render models drawn and skinned by the native GPU renderer").always_on()
            .doc("docs/engine/native-render/native-renderer.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        SceneObjects(None).build(b)
    }
}

struct SceneObjects(Option<DisplayLod>);

impl Feature for SceneObjects {
    fn manifest(&self) -> Manifest {
        NativeObjects.manifest()
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        // Switched off: no hooks, nothing held. On: the host's models are
        // keyed by the map name it reads from guest RAM at every ask, so
        // a load re-keys them.
        if !on(b.switches()) {
            b.snapshot(hooks::SnapshotPolicy::Stateless);
            return Ok(());
        }
        b.snapshot(hooks::SnapshotPolicy::section(Vec::new, |_, _| Ok(())));
        b.game()
            .on_start("native_objects_preload", |o| {
                if let Some(host) = host() {
                    host.preload(&*o.guest());
                }
            })
            .after_feature(crate::native_map_work::ID);
        *VIEW_LOD.lock().unwrap_or_else(|e| e.into_inner()) = self.0.clone();
        Ok(())
    }
}
