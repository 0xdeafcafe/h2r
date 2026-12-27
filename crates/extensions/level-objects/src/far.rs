//! The 3D sky's far models (docs/engine/native-render/notes/2026-12-07-3d-sky.md,
//! "Far models and geometry"): a painted element of a retail sky (Delta
//! Halo's carrier) drawn as the real retail model it was painted from.
//!
//! A far item is part of the level. Its object tag, model, shaders and
//! bitmaps are in the map that runs (retail 05a and 05b hold the carrier;
//! Studio copies the closure into a map that lacks it), so the map load
//! reads them as it reads the level's own tags, and builds their
//! pipelines with them:
//!
//! ```text
//!  sky_far::wanted()  (each preset far item, with the sky model it was resolved for)
//!        |  load_wanted, in the map's objects load, after the sky's parts offered
//!        v
//!  per item: this load's cache --miss--> native_map::open(the running map)
//!        |                                -> the object tag of that path
//!        |                                -> host::HostObjects::load (the game's own loader,
//!        |                                   its own GPU model set: no key meets the level's)
//!        |                                -> HostObjects::prewarm (its pipelines, built)
//!        v
//!  Models::far  --draw, each frame in sky::draw-->  sky_far::pose  -> HostObjects::stage_as
//!        (the sky model of the draw only)             -> the opaque slot, drawn as an object
//! ```
//!
//! The item is drawn as an object on the walk's far layer
//! (`native_render::sky_far_layer`; the stage says `Stage::far_layer`): a
//! colour and depth of its own, where it hides only itself, and the sky stage
//! lays that colour over the pixels the level's depth leaves to the sky,
//! under the sky's tint and before its air. It is brought in along its line
//! of sight to [`native_render::sky_far::NEAR_FRACTION`] of the far plane at
//! most and shrunk by as much (the same angle, inside its own depth range):
//! that is the projection only, its true optical distance stays
//! [`native_render::sky_far::FarPose::optical`]. The sky's sun lights it
//! ([`native_render::sky_far::sky_sun`], as the placement's light), never
//! the level's cascades or gameplay light. Its roll is the fit of its
//! silhouette to the painted part's anchors ([`FarItem::fitted`]). Its material inputs are the frame's: the
//! inputs' defaults and the render time the sky's own layer reads
//! (`LayerInputs`); a frame without them names that once and draws no far
//! model. Its pipelines are built when the map loads
//! ([`host::HostObjects::prewarm`]) and a variant the frame needs that the
//! load did not make is built in the plan, so no frame is held and no far
//! model is "loaded yet".
//!
//! The models are the load's: read for this device when the map loads and
//! dropped with the map's `Models`, charged at the bytes their buffers
//! hold. A tag the load does not find is one named gap in the log; the
//! painted parts the item replaces stay left out (there is no painted
//! fallback). A far structure (`FarKind::Structure`) is a named gap too:
//! Studio refuses a preset that holds one.
use super::*;
use frame_scene::SceneBuilder;
use native_render::sky_far::{self, FarCache, MODEL_BUDGET};
use sky_light::far::{FarItem, FarKind, Silhouette};

/// What a far model's load made: the running map's object, loaded by the
/// game's loader for a host with no game.
pub struct Loaded {
    pub objects: host::HostObjects,
    pub definition: TagId,
    /// The rest model's bounding sphere, in model units.
    pub sphere: ([f32; 3], f32),
    /// What it shows broadside, for the fit to its painted silhouette: half
    /// its box along its forward (x) and up (z) axes.
    pub silhouette: Silhouette,
}

/// One far item that loaded: the sky model it was resolved for, its
/// resolved item and the model it draws.
pub struct FarModel {
    /// The sky model (its render model's datum) whose survey placed the
    /// item: only that sky draws it.
    pub sky: u32,
    pub item: FarItem,
    /// Its roll about the line of sight: the fit of its silhouette to the
    /// painted part's anchors ([`FarItem::fitted`]).
    pub roll: f32,
    pub loaded: Arc<Loaded>,
}

/// How a map is opened by its name.
pub type OpenMap<'a> = dyn Fn(&str) -> Result<OpenedMap, load::Error> + 'a;

/// The scene instance keys of far models: well clear of the objects'.
pub const KEY_BASE: u32 = 0xfa00_0000;

/// Loads the far items the sky presets of this map load resolved
/// (`sky_far::wanted`) from the map that runs (`map`, already resolved by
/// the level's load) with the game's loader on `device`, and builds their
/// pipelines. An item whose tag is not found or does not load is one named
/// gap in the log. `palettes`, `formats` and `seams` are the map load's;
/// `open` opens a map by its name.
///
/// The cache that shares one source between two items is this load's own:
/// nothing outlives the device or the map it was made for.
pub fn load_wanted(
    map: &str, palettes: &StagePalettes, formats: &Option<StreamFormats>, device: &wgpu::Device, queue: &wgpu::Queue,
    open: &OpenMap<'_>, seams: Seams,
) -> Vec<FarModel> {
    let mut cache: FarCache<Loaded> = FarCache::new(MODEL_BUDGET);
    let mut out = Vec::new();
    // Every sky of the level is in force by now: an item none of them
    // paints is refused here, naming them.
    for why in native_render::sky_paint::far_refusals() {
        if sky_far::first_time(&why) {
            logging::info!(target: "native_render", "3D sky preset: {why}");
        }
    }
    for (sky, item) in sky_far::wanted() {
        match load_one(&mut cache, &item, map, palettes, formats, device, queue, open, seams) {
            Ok(loaded) => match item.fitted(loaded.silhouette) {
                Ok(fitted) => {
                    logging::info!(target: "native_objects", "3D sky: far {} stands in the sky, rolled {:.1} degrees to its painted silhouette", item.kind.key(), fitted.roll);
                    out.push(FarModel { sky, roll: fitted.roll, item, loaded });
                }
                // Studio refuses an unstable fit it can see at pick; one only
                // the model's own extent shows is named here, and the item is
                // not drawn.
                Err(why) => {
                    if sky_far::first_time(&why) {
                        logging::warn!(target: "native_objects", "gap: 3D sky: {why}");
                    }
                }
            },
            Err(why) => {
                if sky_far::first_time(&why) {
                    logging::warn!(target: "native_objects", "gap: 3D sky: {why}");
                }
            }
        }
    }
    out
}

pub fn load_one(
    cache: &mut FarCache<Loaded>, item: &FarItem, map: &str, palettes: &StagePalettes, formats: &Option<StreamFormats>,
    device: &wgpu::Device, queue: &wgpu::Queue, open: &OpenMap<'_>, seams: Seams,
) -> Result<Arc<Loaded>, String> {
    let FarKind::Model { path, .. } = &item.kind else {
        return Err(format!("far structure {}: a second structure drawn in the sky is not built", item.kind.key()));
    };
    let key = item.kind.key();
    if let Some(hit) = cache.get(&key) {
        return Ok(hit);
    }
    let (native, files) = open(map).map_err(|e| format!("far model {path}: {map} does not open ({e})"))?;
    let definition = native
        .tags()
        .iter()
        .find(|t| tags::object::is_object_group(t.group) && t.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(path)))
        .map(|t| t.id)
        .ok_or_else(|| format!("far model {path}: {map} has no object tag of that name (Studio copies it into a map that lacks it)"))?;
    let objects = host::HostObjects::load(native, files, palettes.clone(), formats.clone(), &[definition], device, queue, seams)
        .map_err(|e| format!("far model {path}: {e}"))?;
    if objects.loaded() == 0 {
        let why = if objects.gaps().is_empty() { "it has no render model".to_owned() } else { objects.gaps().join("; ") };
        return Err(format!("far model {path}: {why}"));
    }
    let sphere = objects.sphere_of(definition).ok_or_else(|| format!("far model {path}: no bounding sphere"))?;
    let half = objects.half_extent_of(definition).ok_or_else(|| format!("far model {path}: no bounding box"))?;
    let silhouette = Silhouette { forward: half[0], up: half[2] };
    // The pipelines it draws with, built now with the map's other tags: the
    // variants do not read the inputs' values, so the planning here has
    // zeros for the defaults and time (`draw` has the frame's own).
    use native_render::frame_graph::targets::{COLOUR_FORMAT, DEPTH_FORMAT};
    objects
        .prewarm(definition, frame_scene::Defaults::default(), Some(0.0), (device.clone(), COLOUR_FORMAT, DEPTH_FORMAT))
        .map_err(|e| format!("far model {path}: its pipelines: {e}"))?;
    let bytes = objects.geometry_bytes();
    cache.insert(&key, Loaded { objects, definition, sphere, silhouette }, bytes, true).map_err(|e| format!("far model {path}: {e}"))
}

/// The material inputs a far model draws with: the defaults and the render
/// time of the frame's inputs (`LayerInputs`, read as the sky's own layer
/// reads them). `Err` says which the frame lacks.
pub fn plan_inputs(inputs: &frame_scene::LayerInputs) -> Result<(frame_scene::Defaults, f64), String> {
    let defaults = inputs.defaults.ok_or("the inputs' defaults do not read, so its materials have none")?;
    let time = inputs.time.ok_or("the render time does not read, so its materials have no clock")?;
    Ok((defaults, time))
}

/// The sky's sun as the record an object's lighting is made from
/// ([`host::HostPlacement::light`]): colours at half range (0.5 draws the
/// base map whole), the way the light travels, the dome as the ambient.
pub fn sky_light_of(sun: &sky_far::SkySun) -> engine::render::level_light::ObjectLight {
    let travels = sun.to_sun.map(|c| -c);
    engine::render::level_light::ObjectLight {
        ambient: sun.dome.map(|c| c * 0.2),
        primary: sun.light.map(|c| c * 0.5),
        primary_direction: travels,
        secondary: [0.0; 3],
        secondary_direction: [0.0, 0.0, 1.0],
    }
}

/// Pushes each far model of sky model `mode` into the open view of
/// `builder` and its stage into the opaque slot: placed along its line of
/// sight ([`sky_far::pose`]) about the view's eye, planned with the frame's
/// `inputs`. Nothing under the original sky (`sky_far::items_for`), and
/// nothing of another sky model's items. A model with no draw or a frame
/// with no inputs is one named gap. `target` is the device and the formats
/// the pipelines are made for, asked for only when a model draws.
pub fn draw(far: &[FarModel], mode: TagId, inputs: &frame_scene::LayerInputs, builder: &mut SceneBuilder, target: impl Fn() -> Target) {
    if far.is_empty() {
        return;
    }
    let drawing = sky_far::items_for(mode.0);
    if drawing.is_empty() {
        return;
    }
    let Some((eye, far_plane, view)) = builder.open().map(|(_, v)| (v.camera.position, v.camera.far, v.key.view)) else { return };
    // Lit by the sky's sun, as the sky's tint and air are: the level's
    // gameplay light and cascades do not reach a far model.
    let Some(sun) = sky_far::sky_sun() else {
        gap::once(format_args!("one_frame: 3D sky: far models: no sky sun is noted for this map, so they have no light"));
        return;
    };
    let light = Some(sky_light_of(&sun));
    let (defaults, time) = match plan_inputs(inputs) {
        Ok(planned) => planned,
        Err(why) => {
            gap::once(format_args!("one_frame: 3D sky: far models: {why}"));
            return;
        }
    };
    for fm in far.iter().filter(|f| f.sky == mode.0 && drawing.contains(&f.item)) {
        let (centre, radius) = fm.loaded.sphere;
        let mut item = fm.item.clone();
        item.roll = fm.roll;
        let Some(pose) = sky_far::pose(&item, eye, far_plane, centre, radius) else {
            gap::once(format_args!("one_frame: 3D sky: far {} has no size, the eye is inside it or the view has no depth", fm.item.kind.key()));
            continue;
        };
        let placement = host::HostPlacement {
            key: KEY_BASE + fm.item.index as u32,
            definition: fm.loaded.definition,
            placement: frame_scene::NodeMatrix { scale: pose.scale, forward: pose.forward, left: pose.left, up: pose.up, position: pose.position },
            light: light.map(Into::into),
            nodes: None,
            colours: None,
        };
        match fm.loaded.objects.stage_as(builder, &[placement], Some(defaults), Some(time), target(), true) {
            Ok(mut drawn) => match drawn.stage {
                Some(stage) => {
                    native_render::stage::frame_builder().push(native_render::stage::FrameOp::Stage {
                        slot: frame_types::SlotAt { slot: frame_types::Slot::Opaque, view },
                        stage,
                    });
                }
                None => {
                    gap::once(format_args!(
                        "one_frame: 3D sky: far {} has no draw this frame ({})",
                        fm.item.kind.key(),
                        if drawn.placed.left_out.is_empty() { "no part planned".to_owned() } else { drawn.placed.take_lines().join("; ") }
                    ));
                }
            },
            Err(why) => {
                gap::once(format_args!("one_frame: 3D sky: far {}: {why}", fm.item.kind.key()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A far model is lit by the sky's sun: the light travels from it, the
    /// colour is the sky's own sun at half range and nothing is the level's.
    #[test]
    fn a_far_model_is_lit_by_the_skys_sun() {
        let sun = sky_far::SkySun { to_sun: [0.0, 0.6, 0.8], light: [1.0, 0.5, 0.25], dome: [1.0; 3] };
        let l = sky_light_of(&sun);
        assert_eq!(l.primary_direction, [0.0, -0.6, -0.8]);
        assert_eq!(l.primary, [0.5, 0.25, 0.125]);
        assert_eq!(l.secondary, [0.0; 3]);
    }

    /// The frame's inputs must hold the defaults and the render time: a far
    /// model drawn without them would plan no part (the planner needs the
    /// defaults), so a frame that lacks one says which.
    #[test]
    fn a_far_model_is_planned_with_the_frames_defaults_and_time() {
        let mut inputs = frame_scene::LayerInputs::default();
        assert!(plan_inputs(&inputs).unwrap_err().contains("defaults"));
        inputs.defaults = Some(frame_scene::Defaults { vector: [0; 3], colour: [1.0f32.to_bits(); 3] });
        assert!(plan_inputs(&inputs).unwrap_err().contains("render time"));
        inputs.time = Some(12.5);
        let (defaults, time) = plan_inputs(&inputs).unwrap();
        assert_eq!((defaults.colour[0], time), (1.0f32.to_bits(), 12.5));
    }
}
