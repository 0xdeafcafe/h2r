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
//! The item is drawn as an ordinary lit object, brought in along its line
//! of sight to [`native_render::sky_far::NEAR_FRACTION`] of the far plane at
//! most and shrunk by as much (the same angle, inside the depth range), so
//! level geometry hides it and the live sun lights it
//! (`LitObjects::set_sun_live`). Its material inputs are the frame's: the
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
use sky_light::far::{FarItem, FarKind};

/// What a far model's load made: the running map's object, loaded by the
/// game's loader for a host with no game.
pub(super) struct Loaded {
    objects: host::HostObjects,
    definition: TagId,
    /// The rest model's bounding sphere, in model units.
    sphere: ([f32; 3], f32),
}

/// One far item that loaded: the sky model it was resolved for, its
/// resolved item and the model it draws.
pub(super) struct FarModel {
    /// The sky model (its render model's datum) whose survey placed the
    /// item: only that sky draws it.
    sky: u32,
    item: FarItem,
    loaded: Arc<Loaded>,
}

/// The scene instance keys of far models: well clear of the objects'.
const KEY_BASE: u32 = 0xfa00_0000;

/// Loads the far items the sky presets of this map load resolved
/// (`sky_far::wanted`) from the map that runs (`map`, already resolved by
/// the level's load) with the game's loader on `device`, and builds their
/// pipelines. An item whose tag is not found or does not load is one named
/// gap in the log. `palettes` and `formats` are the map load's.
///
/// The cache that shares one source between two items is this load's own:
/// nothing outlives the device or the map it was made for.
pub(super) fn load_wanted(
    map: &str, palettes: &StagePalettes, formats: &Option<StreamFormats>, device: &wgpu::Device, queue: &wgpu::Queue,
) -> Vec<FarModel> {
    let mut cache: FarCache<Loaded> = FarCache::new(MODEL_BUDGET);
    let mut out = Vec::new();
    for (sky, item) in sky_far::wanted() {
        match load_one(&mut cache, &item, map, palettes, formats, device, queue) {
            Ok(loaded) => {
                logging::info!(target: "native_objects", "3D sky: far {} stands in the sky", item.kind.key());
                out.push(FarModel { sky, item, loaded });
            }
            Err(why) => {
                if sky_far::first_time(&why) {
                    logging::warn!(target: "native_objects", "gap: 3D sky: {why}");
                }
            }
        }
    }
    out
}

fn load_one(
    cache: &mut FarCache<Loaded>, item: &FarItem, map: &str, palettes: &StagePalettes, formats: &Option<StreamFormats>,
    device: &wgpu::Device, queue: &wgpu::Queue,
) -> Result<Arc<Loaded>, String> {
    let FarKind::Model { path, .. } = &item.kind else {
        return Err(format!("far structure {}: a second structure drawn in the sky is not built", item.kind.key()));
    };
    let key = item.kind.key();
    if let Some(hit) = cache.get(&key) {
        return Ok(hit);
    }
    let (native, files) = native_map::open(map).map_err(|e| format!("far model {path}: {map} does not open ({e})"))?;
    let definition = native
        .tags()
        .iter()
        .find(|t| tags::object::is_object_group(t.group) && t.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(path)))
        .map(|t| t.id)
        .ok_or_else(|| format!("far model {path}: {map} has no object tag of that name (Studio copies it into a map that lacks it)"))?;
    let objects = host::HostObjects::load(native, files, palettes.clone(), formats.clone(), &[definition], device, queue)
        .map_err(|e| format!("far model {path}: {e}"))?;
    if objects.loaded() == 0 {
        let why = if objects.gaps().is_empty() { "it has no render model".to_owned() } else { objects.gaps().join("; ") };
        return Err(format!("far model {path}: {why}"));
    }
    let sphere = objects.sphere_of(definition).ok_or_else(|| format!("far model {path}: no bounding sphere"))?;
    // The pipelines it draws with, built now with the map's other tags: the
    // variants do not read the inputs' values, so the planning here has
    // zeros for the defaults and time (`draw` has the frame's own).
    use native_render::frame_graph::targets::{COLOUR_FORMAT, DEPTH_FORMAT};
    objects
        .prewarm(definition, frame_scene::Defaults::default(), Some(0.0), (device.clone(), COLOUR_FORMAT, DEPTH_FORMAT))
        .map_err(|e| format!("far model {path}: its pipelines: {e}"))?;
    let bytes = objects.geometry_bytes();
    cache.insert(&key, Loaded { objects, definition, sphere }, bytes, true).map_err(|e| format!("far model {path}: {e}"))
}

/// The material inputs a far model draws with: the defaults and the render
/// time of the frame's inputs (`LayerInputs`, read as the sky's own layer
/// reads them). `Err` says which the frame lacks.
fn plan_inputs(inputs: &frame_scene::LayerInputs) -> Result<(frame_scene::Defaults, f64), String> {
    let defaults = inputs.defaults.ok_or("the inputs' defaults do not read, so its materials have none")?;
    let time = inputs.time.ok_or("the render time does not read, so its materials have no clock")?;
    Ok((defaults, time))
}

/// Pushes each far model of sky model `mode` into the open view of
/// `builder` and its stage into the opaque slot: placed along its line of
/// sight ([`sky_far::pose`]) about the view's eye, planned with the frame's
/// `inputs`. Nothing under the original sky (`sky_far::items_for`), and
/// nothing of another sky model's items. A model with no draw or a frame
/// with no inputs is one named gap.
pub(super) fn draw(far: &[FarModel], mode: TagId, inputs: &frame_scene::LayerInputs, builder: &mut SceneBuilder) {
    if far.is_empty() {
        return;
    }
    let drawing = sky_far::items_for(mode.0);
    if drawing.is_empty() {
        return;
    }
    let Some((eye, far_plane, view)) = builder.open().map(|(_, v)| (v.camera.position, v.camera.far, v.key.view)) else { return };
    let (defaults, time) = match plan_inputs(inputs) {
        Ok(planned) => planned,
        Err(why) => {
            render_bridge::gap::once(format_args!("one_frame: 3D sky: far models: {why}"));
            return;
        }
    };
    for fm in far.iter().filter(|f| f.sky == mode.0 && drawing.iter().any(|d| *d == f.item)) {
        let (centre, radius) = fm.loaded.sphere;
        let Some(pose) = sky_far::pose(&fm.item, eye, far_plane, centre, radius) else {
            render_bridge::gap::once(format_args!("one_frame: 3D sky: far {} has no size, the eye is inside it or the view has no depth", fm.item.kind.key()));
            continue;
        };
        let placement = host::HostPlacement {
            key: KEY_BASE + fm.item.index as u32,
            definition: fm.loaded.definition,
            placement: frame_scene::NodeMatrix { scale: pose.scale, forward: pose.forward, left: pose.left, up: pose.up, position: pose.position },
            light: None,
        };
        match fm.loaded.objects.stage_as(builder, &[placement], Some(defaults), Some(time), crate::native_world_glue::pipeline_target(), true) {
            Ok(drawn) => match drawn.stage {
                Some(stage) => {
                    native_render::stage::frame_builder().push(native_render::stage::FrameOp::Stage {
                        slot: frame_types::SlotAt { slot: frame_types::Slot::Opaque, view },
                        stage,
                    });
                }
                None => {
                    render_bridge::gap::once(format_args!(
                        "one_frame: 3D sky: far {} has no draw this frame ({})",
                        fm.item.kind.key(),
                        if drawn.placed.left_out.is_empty() { "no part planned".to_owned() } else { drawn.placed.left_out.join("; ") }
                    ));
                }
            },
            Err(why) => {
                render_bridge::gap::once(format_args!("one_frame: 3D sky: far {}: {why}", fm.item.kind.key()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// Carrier of Delta Halo: the installed 05a_deltaapproach holds the
    /// object; loaded with the map's loader, its pipelines built by the
    /// load, a frame's plan with the inputs' defaults and time records a
    /// draw packet for it (the stage holds draws, no part is left out and
    /// nothing is warming).
    #[test]
    #[ignore = "needs the installed 05a_deltaapproach map and a GPU"]
    fn the_carrier_reaches_a_recorded_draw_packet() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let map = "05a_deltaapproach";
        let (native, files) = native_map::open(map).expect("05a_deltaapproach is installed");
        let path = r"scenarios\objects\covenant\military\capital_ship\capital_ship";
        let definition = native
            .tags()
            .iter()
            .find(|t| tags::object::is_object_group(t.group) && t.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(path)))
            .map(|t| t.id)
            .expect("05a holds the capital ship");
        let objects =
            host::HostObjects::load(native, files, StagePalettes::default(), None, &[definition], &ctx.device, &ctx.queue).expect("the ship loads");
        assert_eq!(objects.loaded(), 1, "{:?}", objects.gaps());
        use native_render::frame_graph::targets::{COLOUR_FORMAT, DEPTH_FORMAT};
        let target = (ctx.device.clone(), COLOUR_FORMAT, DEPTH_FORMAT);
        let defaults = frame_scene::Defaults { vector: [0; 3], colour: [1.0f32.to_bits(); 3] };
        let parts = objects.prewarm(definition, defaults, Some(0.0), target.clone()).expect("its pipelines build at the load");
        assert!(parts > 0, "the ship has layer-3 parts");
        // A frame: the same plan with the frame's own inputs gets a stage of
        // draws, none warming, none left out.
        let mut scene = SceneBuilder::default();
        scene.begin(frame_scene::SceneId { map_epoch: 1, frame: 1, tick: 1 });
        let camera = frame_scene::Camera {
            position: [0.0; 3],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 1.2,
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.0625,
            far: 1024.0,
        };
        scene.open_view(frame_scene::ViewKey { kind: frame_scene::ViewKind::Game, player: 0, view: 0 }, camera).unwrap();
        let (centre, radius) = objects.sphere_of(definition).unwrap();
        let item = FarItem {
            index: 0,
            kind: FarKind::Model { path: path.to_owned(), map: map.to_owned() },
            replaces: vec![],
            yaw: 0.0,
            pitch: 10.0,
            roll: 0.0,
            distance: sky_light::far::FarDistance::Subtends(0.05),
            scale: 1.0,
            lod: 0,
        };
        let pose = sky_far::pose(&item, camera.position, camera.far, centre, radius).expect("it has a pose");
        let placement = host::HostPlacement {
            key: KEY_BASE,
            definition,
            placement: frame_scene::NodeMatrix { scale: pose.scale, forward: pose.forward, left: pose.left, up: pose.up, position: pose.position },
            light: None,
        };
        let drawn = objects.stage_as(&mut scene, &[placement], Some(defaults), Some(1.0), target, true).unwrap();
        assert!(!drawn.warming && drawn.stage.is_some(), "left out: {:?}", drawn.placed.left_out);
        assert!(drawn.placed.parts > 0);
    }
}
