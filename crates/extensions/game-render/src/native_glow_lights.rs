//! The game's side of the glow lights
//! (docs/engine/native-render/lighting/glow-lights.md):
//! the frame step's source (`render_bridge::scene_step::set_glow_lights`)
//! that turns each glowing region of the open game view's objects into a
//! light (`render_bridge::native_lights::glow`). A render model's materials
//! are read once a map from the tags in guest memory; its glowing regions
//! (the triangles of its default sections' glowing materials, by node) and
//! each self-illumination map's mean colour are read from the running map
//! on a background thread, and a model waits (makes no light) until they
//! are in. Nothing is made while `glow.lights` is off or the last walk drew
//! a Lighting that does not emit glow (Retail).
//!
//! The same source adds the emitted lights
//! (docs/engine/native-render/lighting/emitted-lights.md): plasma bolts in
//! flight and shield flashes, classed by their tags' paths once a map
//! (`render_bridge::native_lights::emitters`), behind `emitted.lights`.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};

use frame_scene::{FrameScene, Light, View};
use guest_layout::memory::GuestMemory;
use render_bridge::native_lights::glow::{self, GlowRegion, GlowTriangle, Glows, History, Mean, ModelGlow, ModelMaterials};
use tags::model::RenderModelGeometry;
use render_bridge::native_lights::emitters::{self, Class, Shields};

use crate::native_map::NativeMap;
use crate::world_read::Raw;

pub(crate) mod structure;

/// Installs the source with the frame step.
pub fn install(world: crate::native_world_glue::State) {
    render_bridge::scene_step::set_glow_lights(Some(Arc::new(move |mem, scene, view| {
        let mut lights = glow_lights(mem, scene, view, &world);
        lights.extend(emitted(mem, view));
        crate::level_mist::shine(mem, scene, view, &lights);
        lights
    })));
}

/// A model's glow as far as it is known.
enum Model {
    /// Its materials, waiting for its regions or a map's mean.
    Reading(ModelMaterials),
    /// Known: `None` when it does not glow (or its tag did not read).
    Known(Option<ModelGlow>),
}

/// A model's glowing regions as the decoding thread has them.
#[derive(Clone, Debug, PartialEq)]
enum Regions {
    Ready(Vec<GlowRegion>),
    /// Being read: the model's glow waits for them.
    Pending,
    /// Its geometry does not read: it casts no glow light.
    Missing,
}

/// The means decoded so far, shared with the decoding thread.
type Means = Arc<Mutex<HashMap<u32, Mean>>>;
/// The models' regions read so far, shared with the decoding thread.
type Shapes = Arc<Mutex<HashMap<u32, Regions>>>;

/// A map's glow state.
#[derive(Default)]
struct State {
    generation: u64,
    models: HashMap<u32, Model>,
    means: Means,
    regions: Shapes,
    history: History,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

/// One read for the decoding thread, from map `map`.
enum Request {
    /// A bitmap's mean, put in `means`.
    Mean { map: String, bitmap: u32, means: Means },
    /// A render model's glowing regions of the materials whose shaders are
    /// `shaders`, put in `regions`.
    Regions { map: String, model: u32, shaders: HashSet<u32>, regions: Shapes },
}

impl Request {
    fn map(&self) -> &str {
        match self {
            Self::Mean { map, .. } | Self::Regions { map, .. } => map,
        }
    }
}

static DECODER: Mutex<Option<Sender<Request>>> = Mutex::new(None);

/// Sends `request` to the decoding thread, started on first use; `false`
/// when it cannot start.
fn decode(request: Request) -> bool {
    let mut sender = DECODER.lock().unwrap_or_else(|e| e.into_inner());
    if sender.is_none() {
        let (tx, rx) = channel::<Request>();
        let mut opened: Option<(String, NativeMap, Raw)> = None;
        let started = background::serve("glow-lights means", rx, move |batch| {
            for r in batch {
                if opened.as_ref().is_none_or(|(name, _, _)| name.as_str() != r.map()) {
                    opened = crate::native_map::open(r.map()).ok().map(|(m, f)| (r.map().to_owned(), m, Raw(f)));
                }
                match r {
                    Request::Mean { bitmap, means, .. } => {
                        let mean = match opened.as_mut() {
                            Some((_, map, raw)) => map_mean(map, &mut raw.0, bitmap),
                            None => Mean::Missing,
                        };
                        means.lock().unwrap_or_else(|e| e.into_inner()).insert(bitmap, mean);
                    }
                    Request::Regions { model, shaders, regions, .. } => {
                        let found = opened.as_mut().and_then(|(_, map, raw)| model_regions(map, raw, model, &shaders));
                        regions
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .insert(model, found.map_or(Regions::Missing, Regions::Ready));
                    }
                }
            }
            background::Flow::Continue
        });
        if let Err(why) = started {
            logging::warn_once!(target: "native_lights", "glow lights: the means thread does not start ({why}); no glow lights");
            return false;
        }
        *sender = Some(tx);
    }
    sender.as_ref().is_some_and(|s| s.send(request).is_ok())
}

/// Bitmap `datum`'s mean colour from its smallest 2D level, as the bake
/// takes it (`cmd-live`'s `lighting::gi::disc`).
fn map_mean(map: &mut NativeMap, files: &mut assets::ResourceFiles, datum: u32) -> Mean {
    let Some(id) = map.tags().iter().find(|t| t.group == map::FourCC(*b"bitm") && t.id.0 == datum).map(|t| t.id) else {
        return Mean::Missing;
    };
    let Ok(image) = tags::Image::read(map, id, 0) else { return Mean::Missing };
    let Ok(decoded) = assets::decode_image(&image, files) else { return Mean::Missing };
    decoded
        .levels
        .iter()
        .filter(|l| l.face == 0 && l.depth <= 1 && !l.rgba.is_empty())
        .max_by_key(|l| l.level)
        .map_or(Mean::Missing, |l| Mean::Ready(rgba_mean(&l.rgba)))
}

/// The mean of RGBA8 texels' colour, `0..1`.
fn rgba_mean(rgba: &[u8]) -> [f32; 3] {
    let n = (rgba.len() / 4).max(1) as f64;
    let mut sum = [0.0f64; 3];
    for px in rgba.chunks_exact(4) {
        for k in 0..3 {
            sum[k] += f64::from(px[k]);
        }
    }
    sum.map(|s| (s / n / 255.0) as f32)
}

/// Render model `model`'s glowing regions of the materials whose shaders
/// are `shaders` (`glow::regions`), from its geometry in the running map;
/// `None` when the geometry or a node's inverse rest frame does not read.
fn model_regions(map: &mut NativeMap, raw: &mut Raw, model: u32, shaders: &HashSet<u32>) -> Option<Vec<GlowRegion>> {
    let geo = RenderModelGeometry::read(map, map::TagId(model), raw).ok()?;
    let inverse_binds = geo
        .nodes
        .iter()
        .map(|n| native_render::model_load::inverse_bind(&n.wire.unknown_028[..]))
        .collect::<Option<Vec<_>>>()?;
    Some(glow::regions(&glow_triangles(&geo, shaders), &inverse_binds))
}

/// The drawn triangles of `geo`'s default sections (each region's first
/// permutation, its highest detail) whose material's shader is one of
/// `shaders`, in the model's rest space, each on the model node that
/// carries its first corner: that vertex's heaviest influence through the
/// section's node map, or the section's rigid node (`section +0x2c`) when
/// it has no vertex nodes. A triangle with a corner past the vertices or
/// no node is left out.
fn glow_triangles(geo: &RenderModelGeometry, shaders: &HashSet<u32>) -> Vec<GlowTriangle> {
    let mut out = Vec::new();
    for si in geo.default_sections() {
        let Some(s) = geo.sections.get(si) else { continue };
        let v = &s.vertices;
        let rigid = u16::try_from(s.wire.rigid_node).ok();
        let node_of = |vertex: u16| -> Option<u16> {
            let i = usize::from(vertex);
            let (Some(indices), Some(weights)) = (v.node_indices.get(i), v.node_weights.get(i)) else { return rigid };
            let heaviest = (0..4).max_by(|&a, &b| weights[a].total_cmp(&weights[b]))?;
            let local = indices[heaviest];
            if s.node_map.is_empty() {
                Some(u16::from(local))
            } else {
                s.node_map.get(usize::from(local)).map(|&n| u16::from(n))
            }
        };
        for p in s.geometry.parts.iter().filter(|p| p.is_drawn()) {
            let Some(shader) = geo.materials.get(usize::from(p.material)).map(|m| m.shader.id.0) else { continue };
            if !shaders.contains(&shader) {
                continue;
            }
            for t in s.geometry.part_triangles(p) {
                let corner = |k: usize| v.positions.get(usize::from(t[k])).copied();
                let (Some(a), Some(b), Some(c)) = (corner(0), corner(1), corner(2)) else { continue };
                let Some(node) = node_of(t[0]) else { continue };
                out.push(GlowTriangle { shader, node, corners: [a, b, c] });
            }
        }
    }
    out
}

/// Model `model`'s regions of `materials`' glowing shaders, asking the
/// decoding thread for them the first time; `Pending` while they are read
/// or the running map's name is not known.
fn regions_of(shapes: &Shapes, map: Option<&str>, model: u32, materials: &ModelMaterials) -> Regions {
    let mut known = shapes.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(r) = known.get(&model) {
        return r.clone();
    }
    let Some(map) = map else { return Regions::Pending };
    known.insert(model, Regions::Pending);
    drop(known);
    let shaders = materials.glowing.iter().map(|m| m.shader).collect();
    if decode(Request::Regions { map: map.to_owned(), model, shaders, regions: Arc::clone(shapes) }) {
        Regions::Pending
    } else {
        shapes.lock().unwrap_or_else(|e| e.into_inner()).insert(model, Regions::Missing);
        Regions::Missing
    }
}

/// [`Glows`] over a map's state and the running map's name.
struct Known<'a> {
    state: &'a mut State,
    map: Option<String>,
}

impl Glows for Known<'_> {
    fn model(&mut self, mem: &dyn GuestMemory, model: u32) -> Option<Option<ModelGlow>> {
        let state = &mut *self.state;
        let entry = state
            .models
            .entry(model)
            .or_insert_with(|| match glow::read_model(mem, model) {
                Some(m) if !m.glowing.is_empty() => Model::Reading(m),
                _ => Model::Known(None),
            });
        let mut materials = match entry {
            Model::Known(g) => return Some(g.clone()),
            Model::Reading(m) => m.clone(),
        };
        // A material look's glow dial (docs/engine/native-render/material-look.md).
        for g in &mut materials.glowing {
            let scale = crate::material_look_package::glow_scale_of_datum(g.shader);
            g.colour = g.colour.map(|c| c * scale);
        }
        let regions = match regions_of(&state.regions, self.map.as_deref(), model, &materials) {
            Regions::Ready(r) => r,
            Regions::Pending => return None,
            Regions::Missing => {
                logging::warn_once!(
                    target: "native_lights",
                    "glow lights: a render model's geometry does not read (the first: {model:#010x}); it casts no glow light"
                );
                state.models.insert(model, Model::Known(None));
                return Some(None);
            }
        };
        let means = Arc::clone(&state.means);
        let map = self.map.clone();
        let mut mean = |bitmap: u32| {
            let mut known = means.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(&m) = known.get(&bitmap) {
                return m;
            }
            let Some(map) = map.clone() else { return Mean::Missing };
            known.insert(bitmap, Mean::Pending);
            drop(known);
            if decode(Request::Mean { map, bitmap, means: Arc::clone(&means) }) {
                Mean::Pending
            } else {
                means.lock().unwrap_or_else(|e| e.into_inner()).insert(bitmap, Mean::Missing);
                Mean::Missing
            }
        };
        let glow = glow::model_glow(&materials, &regions, &mut mean)?;
        state.models.insert(model, Model::Known(glow.clone()));
        Some(glow)
    }
}

/// The emitted lights' state across frames: what each definition is, and
/// the shields.
#[derive(Default)]
struct EmittedState {
    generation: u64,
    classes: HashMap<u32, Class>,
    shields: Shields,
}

static EMITTED: Mutex<Option<EmittedState>> = Mutex::new(None);

/// What definition `datum` is to the emitted lights, from its tag path
/// (`sim_bridge::tag_names`); a datum the map does not name is neither.
fn class_of(datum: u32) -> Class {
    let Some(path) = sim_bridge::tag_names::path_of(datum) else { return Class::Neither };
    if let Some(b) = emitters::bolt_of(&path) {
        Class::Bolt(b)
    } else if let Some(k) = emitters::shield_of(&path) {
        Class::Shield(k)
    } else {
        Class::Neither
    }
}

/// The open game view's emitted lights
/// (docs/engine/native-render/lighting/emitted-lights.md): its nearest
/// plasma bolts in flight and shield flashes. None while `emitted.lights`
/// is off or the last walk drew Retail.
fn emitted(mem: &dyn GuestMemory, view: &View) -> Vec<Light> {
    if !native_render::glow_lights::emitted_active() {
        emitters::clear_published();
        return Vec::new();
    }
    let Some(tick) = mem
        .u32(guest_layout::global::GAME_TIME.base)
        .and_then(|t| mem.u32(t.wrapping_add(8)))
        .ok()
    else {
        return Vec::new();
    };
    let generation = render_bridge::native_map_work::generation();
    let mut guard = EMITTED.lock().unwrap_or_else(|e| e.into_inner());
    let state = guard.get_or_insert_with(EmittedState::default);
    if state.generation != generation {
        *state = EmittedState { generation, ..EmittedState::default() };
    }
    state.shields.for_generation(generation);
    let seen = emitters::walk(mem);
    let classes = &mut state.classes;
    let mut class = |d: u32| *classes.entry(d).or_insert_with(|| class_of(d));
    let units = emitters::shielded(&seen, &mut class);
    let bolts = emitters::bolts(&seen, &mut class, &glow::lit_owners(mem));
    state.shields.step(tick, &units);
    let camera = view.camera.position;
    let mut lit = emitters::nearest(bolts, camera, emitters::BOLT_CAP);
    lit.extend(emitters::nearest(state.shields.lights(tick), camera, emitters::FLASH_CAP));
    emitters::publish(view.key.view, &lit);
    lit.iter().map(emitters::Emitted::light).collect()
}

/// The open game view's glow lights.
fn glow_lights(mem: &dyn GuestMemory, scene: &FrameScene, view: &View, world: &crate::native_world_glue::State) -> Vec<Light> {
    if !native_render::glow_lights::active() {
        glow::clear_published();
        return Vec::new();
    }
    let generation = render_bridge::native_map_work::generation();
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let state = guard.get_or_insert_with(State::default);
    if state.generation != generation {
        *state = State { generation, ..State::default() };
    }
    state.history.for_generation(generation);
    let skip = glow::lit_owners(mem);
    let map = crate::health::loaded_map_name(mem).ok().filter(|n| !n.is_empty());
    let scale = native_render::glow_lights::scale();
    let mut candidates = glow::object_candidates(
        mem,
        scene,
        view,
        &mut Known { state: &mut *state, map },
        &skip,
        scale,
    );
    // The frame step holds the scene lock. Never block it on a world upload.
    if let Some(ready) = world.try_lock().ok().and_then(|w| crate::native_world_glue::current_ready(&w, mem).cloned()) {
        ready.glows.gather(scene.clusters_of(view), scale, &mut candidates);
    }
    let lights = glow::choose(&mut state.history, view.key.view, view.camera.position, candidates);
    glow::publish(view.key.view, &lights);
    lights.iter().map(glow::Glow::light).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use render_bridge::native_lights::glow::RegionGlow;

    #[test]
    fn a_maps_mean_is_its_texels_colour() {
        let rgba = [255, 0, 0, 255, 0, 0, 255, 0];
        assert_eq!(rgba_mean(&rgba), [0.5, 0.0, 0.5]);
        assert_eq!(rgba_mean(&[]), [0.0; 3]);
    }

    const CAMO: glow::GlowMaterial =
        glow::GlowMaterial { shader: 1, self_illum_map: 0xe100_0040, colour: [0.2, 0.45, 1.0], power: 0.0 };

    fn ball() -> GlowRegion {
        GlowRegion { shader: 1, node: 0, centre: [0.0, 0.0, 0.1], radius: 0.2, area: 0.12 }
    }

    #[test]
    fn a_known_model_answers_without_reading_the_guest() {
        let mut state = State::default();
        let blue = ModelGlow { regions: vec![RegionGlow { region: ball(), emission: [0.1, 0.2, 0.9] }] };
        state.models.insert(7, Model::Known(Some(blue.clone())));
        state.models.insert(8, Model::Known(None));
        let mem = guest_layout::FlatMemory::new(0x1000, 0x10);
        let mut k = Known { state: &mut state, map: None };
        assert_eq!(k.model(&mem, 7), Some(Some(blue)));
        assert_eq!(k.model(&mem, 8), Some(None));
        // A model whose tag does not read glows nowhere.
        assert_eq!(k.model(&mem, 9), Some(None));
    }

    #[test]
    fn a_model_waits_for_its_regions_and_its_maps_mean_then_glows() {
        let mut state = State::default();
        state.models.insert(3, Model::Reading(ModelMaterials { count: 1, glowing: vec![CAMO] }));
        let mem = guest_layout::FlatMemory::new(0x1000, 0x10);
        // No map name yet: the regions wait, and nothing is asked for.
        assert_eq!(Known { state: &mut state, map: None }.model(&mem, 3), None);
        assert!(state.regions.lock().unwrap().is_empty());
        state.regions.lock().unwrap().insert(3, Regions::Pending);
        assert_eq!(Known { state: &mut state, map: None }.model(&mem, 3), None, "regions pending");
        state.regions.lock().unwrap().insert(3, Regions::Ready(vec![ball()]));
        state.means.lock().unwrap().insert(0xe100_0040, Mean::Pending);
        assert_eq!(Known { state: &mut state, map: None }.model(&mem, 3), None, "mean pending");
        state.means.lock().unwrap().insert(0xe100_0040, Mean::Ready([1.0; 3]));
        let g = Known { state: &mut state, map: None }.model(&mem, 3).unwrap().unwrap();
        assert_eq!(g.regions.len(), 1);
        assert_eq!((g.regions[0].region, g.regions[0].emission), (ball(), [0.2, 0.45, 1.0]));
        assert!(matches!(state.models.get(&3), Some(Model::Known(Some(_)))), "kept");
    }

    #[test]
    fn a_model_whose_geometry_does_not_read_casts_no_glow() {
        let mut state = State::default();
        state.models.insert(4, Model::Reading(ModelMaterials { count: 1, glowing: vec![CAMO] }));
        state.regions.lock().unwrap().insert(4, Regions::Missing);
        let mem = guest_layout::FlatMemory::new(0x1000, 0x10);
        assert_eq!(Known { state: &mut state, map: None }.model(&mem, 4), Some(None));
        assert!(matches!(state.models.get(&4), Some(Model::Known(None))), "known not to glow");
    }
}
