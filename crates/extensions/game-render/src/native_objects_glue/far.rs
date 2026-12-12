//! The 3D sky's far models (docs/engine/native-render/notes/2026-12-07-3d-sky.md,
//! "Far models and geometry"): a painted element of a retail sky (Delta
//! Halo's carrier) drawn as the real retail model it was painted from,
//! read from the user's installed map that holds it.
//!
//! ```text
//!  sky_far::wanted()  (the preset's far list, resolved against the sky's survey)
//!        |  load_wanted, at the map's objects load, after the sky's parts offered
//!        v
//!  per item: cache (session) --miss--> native_map::open(from_map)
//!        |                              -> the object tag of that path
//!        |                              -> host::HostObjects::load (the game's own loader,
//!        |                                 its own GPU model set: no key meets the level's)
//!        |  sky_far::note_loaded / note_failed   (hides the painted part, or keeps it)
//!        v
//!  Models::far  --draw, each frame in sky::draw-->  sky_far::pose  -> HostObjects::stage_as
//!                                                   -> the opaque slot, drawn as an object
//! ```
//!
//! The item is drawn as an ordinary lit object, brought in along its line
//! of sight to [`native_render::sky_far::NEAR_FRACTION`] of the far plane at
//! most and shrunk by as much (the same angle, inside the depth range), so
//! level geometry hides it and the live sun lights it
//! (`LitObjects::set_sun_live`). A model that does not load leaves its
//! painted part (`sky_far::hides`): the sky is never empty.
//!
//! A far structure (`FarKind::Structure`) is a named gap here: it does not
//! load, so its painted parts stay.
use super::*;
use frame_scene::SceneBuilder;
use native_render::sky_far::{self, FarCache, MODEL_BUDGET};
use sky_light::far::{FarItem, FarKind};

/// What a far model's load made: the source map's one object, loaded by the
/// game's loader for a host with no game.
pub(super) struct Loaded {
    objects: host::HostObjects,
    definition: TagId,
    /// The rest model's bounding sphere, in model units.
    sphere: ([f32; 3], f32),
}

/// One far item that loaded: its resolved item and the model it draws.
pub(super) struct FarModel {
    item: FarItem,
    loaded: Arc<Loaded>,
}

/// A model's GPU memory is not measured; each is held at this estimate
/// against [`MODEL_BUDGET`] (a ship's textures and geometry).
const MODEL_BYTES: u64 = 48 << 20;

/// The models read this session, by their source's key: reading one from
/// the installed maps is a map open and a model load.
static MODELS: Mutex<FarCache<Loaded>> = Mutex::new(FarCache::new(MODEL_BUDGET));

/// The scene instance keys of far models: well clear of the objects'.
const KEY_BASE: u32 = 0xfa00_0000;

/// Loads the far items the sky preset wants (`sky_far::wanted`) with the
/// game's loader on `device`: each model from its map, or the session's
/// copy. Each one that loads is noted so its painted parts are left out
/// ([`sky_far::note_loaded`]); one that does not is said once and noted
/// failed, and its painted parts stay. `palettes` and `formats` are the
/// map load's.
pub(super) fn load_wanted(palettes: &StagePalettes, formats: &Option<StreamFormats>, device: &wgpu::Device, queue: &wgpu::Queue) -> Vec<FarModel> {
    let (generation, wanted) = sky_far::wanted();
    let mut out = Vec::new();
    for item in wanted {
        match load_one(&item, palettes, formats, device, queue) {
            Ok(loaded) => {
                if sky_far::note_loaded(generation, item.index) {
                    logging::info!(target: "native_objects", "3D sky: far {} {} stands in the sky", item.kind.name(), item.kind.key());
                    out.push(FarModel { item, loaded });
                }
            }
            Err(why) => {
                if sky_far::first_time(&why) {
                    logging::warn!(target: "native_objects", "3D sky: {why}; its painted parts stay");
                }
                sky_far::note_failed(generation, item.index, &why);
            }
        }
    }
    out
}

fn load_one(item: &FarItem, palettes: &StagePalettes, formats: &Option<StreamFormats>, device: &wgpu::Device, queue: &wgpu::Queue) -> Result<Arc<Loaded>, String> {
    let FarKind::Model { path, map } = &item.kind else {
        return Err(format!("far structure {}: a second structure drawn in the sky is not built", item.kind.key()));
    };
    let key = item.kind.key();
    if let Some(hit) = MODELS.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return Ok(hit);
    }
    let (native, files) = native_map::open(map).map_err(|e| format!("far model {path}: map {map} does not open ({e})"))?;
    let definition = native
        .tags()
        .iter()
        .find(|t| tags::object::is_object_group(t.group) && t.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(path)))
        .map(|t| t.id)
        .ok_or_else(|| format!("far model {path}: map {map} has no object tag of that name"))?;
    let objects = host::HostObjects::load(native, files, palettes.clone(), formats.clone(), &[definition], device, queue)
        .map_err(|e| format!("far model {path}: {e}"))?;
    // A model that read but whose parts did not upload has nothing to draw.
    if objects.loaded() == 0 {
        let why = if objects.gaps().is_empty() { "it has no render model".to_owned() } else { objects.gaps().join("; ") };
        return Err(format!("far model {path}: {why}"));
    }
    let sphere = objects.sphere_of(definition).ok_or_else(|| format!("far model {path}: no bounding sphere"))?;
    MODELS.lock().unwrap_or_else(|e| e.into_inner()).insert(&key, Loaded { objects, definition, sphere }, MODEL_BYTES, false)
}

/// Pushes each loaded far model into the open view of `builder` and its
/// stage into the opaque slot: placed along its line of sight
/// ([`sky_far::pose`]) about the view's eye. Nothing under the original
/// sky (`sky_far::loaded`).
pub(super) fn draw(far: &[FarModel], builder: &mut SceneBuilder) {
    if far.is_empty() {
        return;
    }
    let drawing = sky_far::loaded();
    let Some((eye, far_plane, view)) = builder.open().map(|(_, v)| (v.camera.position, v.camera.far, v.key.view)) else { return };
    for fm in far.iter().filter(|f| drawing.iter().any(|d| *d == f.item)) {
        let (centre, radius) = fm.loaded.sphere;
        let Some(pose) = sky_far::pose(&fm.item, eye, far_plane, centre, radius) else {
            render_bridge::gap::once(format_args!("one_frame: 3D sky: far {} has no size or the view no depth", fm.item.kind.key()));
            continue;
        };
        let placement = host::HostPlacement {
            key: KEY_BASE + fm.item.index as u32,
            definition: fm.loaded.definition,
            placement: frame_scene::NodeMatrix { scale: pose.scale, forward: pose.forward, left: pose.left, up: pose.up, position: pose.position },
            light: None,
        };
        match fm.loaded.objects.stage_as(builder, &[placement], None, None, crate::native_world_glue::pipeline_target(), true) {
            Ok(drawn) => {
                if let Some(stage) = drawn.stage {
                    native_render::stage::frame_builder().push(native_render::stage::FrameOp::Stage {
                        slot: frame_types::SlotAt { slot: frame_types::Slot::Opaque, view },
                        stage,
                    });
                }
            }
            Err(why) => {
                render_bridge::gap::once(format_args!("one_frame: 3D sky: far {}: {why}", fm.item.kind.key()));
            }
        }
    }
}
