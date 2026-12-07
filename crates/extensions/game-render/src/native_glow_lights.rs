//! The game's side of the glow lights
//! (docs/engine/native-render/lighting/glow-lights.md):
//! the frame step's source (`render_bridge::scene_step::set_glow_lights`)
//! that turns each glowing object of the open game view into a light
//! (`render_bridge::native_lights::glow`). A render model's materials are
//! read once a map from the tags in guest memory; each self-illumination
//! map's mean colour is decoded from the running map on a background
//! thread, and a model waits (makes no light) until its maps' means are in.
//! Nothing is made while `glow.lights` is off or the last walk drew a
//! Lighting that does not emit glow (Retail).
//!
//! The same source adds the emitted lights
//! (docs/engine/native-render/lighting/emitted-lights.md): plasma bolts in
//! flight and shield flashes, classed by their tags' paths once a map
//! (`render_bridge::native_lights::emitters`), behind `emitted.lights`.

use std::collections::HashMap;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};

use frame_scene::{FrameScene, Light, View};
use guest_layout::memory::GuestMemory;
use render_bridge::native_lights::glow::{self, Glows, History, Mean, ModelGlow, ModelMaterials};
use render_bridge::native_lights::emitters::{self, Class, Shields};

use crate::native_map::NativeMap;

/// Installs the source with the frame step.
pub fn install() {
    render_bridge::scene_step::set_glow_lights(Some(source));
}

/// A model's glow as far as it is known.
enum Model {
    /// Its materials, waiting for a map's mean.
    Reading(ModelMaterials),
    /// Known: `None` when it does not glow (or its tag did not read).
    Known(Option<ModelGlow>),
}

/// The means decoded so far, shared with the decoding thread.
type Means = Arc<Mutex<HashMap<u32, Mean>>>;

/// A map's glow state.
#[derive(Default)]
struct State {
    generation: u64,
    models: HashMap<u32, Model>,
    means: Means,
    history: History,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

/// One bitmap to decode from map `map`, its mean put in `means`.
struct Request {
    map: String,
    bitmap: u32,
    means: Means,
}

static DECODER: Mutex<Option<Sender<Request>>> = Mutex::new(None);

/// Sends `request` to the decoding thread, started on first use; `false`
/// when it cannot start.
fn decode(request: Request) -> bool {
    let mut sender = DECODER.lock().unwrap_or_else(|e| e.into_inner());
    if sender.is_none() {
        let (tx, rx) = channel::<Request>();
        let mut opened: Option<(String, NativeMap, assets::ResourceFiles)> = None;
        let started = background::serve("glow-lights means", rx, move |batch| {
            for r in batch {
                if opened.as_ref().is_none_or(|(name, _, _)| *name != r.map) {
                    opened = crate::native_map::open(&r.map).ok().map(|(m, f)| (r.map.clone(), m, f));
                }
                let mean = match opened.as_mut() {
                    Some((_, map, files)) => map_mean(map, files, r.bitmap),
                    None => Mean::Missing,
                };
                r.means.lock().unwrap_or_else(|e| e.into_inner()).insert(r.bitmap, mean);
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
        let materials = match entry {
            Model::Known(g) => return Some(*g),
            Model::Reading(m) => m.clone(),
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
            if decode(Request { map, bitmap, means: Arc::clone(&means) }) {
                Mean::Pending
            } else {
                means.lock().unwrap_or_else(|e| e.into_inner()).insert(bitmap, Mean::Missing);
                Mean::Missing
            }
        };
        let glow = glow::model_glow(&materials, &mut mean)?;
        state.models.insert(model, Model::Known(glow));
        Some(glow)
    }
}

/// The open game view's renderer-made lights: its glow lights and its
/// emitted lights ([`emitted`]).
fn source(mem: &dyn GuestMemory, scene: &FrameScene, view: &View) -> Vec<Light> {
    let mut lights = glow_lights(mem, scene, view);
    lights.extend(emitted(mem, view));
    lights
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
fn glow_lights(mem: &dyn GuestMemory, scene: &FrameScene, view: &View) -> Vec<Light> {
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
    let mut history = std::mem::take(&mut state.history);
    let lights = glow::view_lights(
        mem,
        scene,
        view,
        &mut Known { state: &mut *state, map },
        &skip,
        &mut history,
        native_render::glow_lights::scale(),
    );
    state.history = history;
    glow::publish(view.key.view, &lights);
    lights.iter().map(glow::Glow::light).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_maps_mean_is_its_texels_colour() {
        let rgba = [255, 0, 0, 255, 0, 0, 255, 0];
        assert_eq!(rgba_mean(&rgba), [0.5, 0.0, 0.5]);
        assert_eq!(rgba_mean(&[]), [0.0; 3]);
    }

    #[test]
    fn a_known_model_answers_without_reading_the_guest() {
        let mut state = State::default();
        let blue = ModelGlow { emission: [0.1, 0.2, 0.9], share: 1.0 };
        state.models.insert(7, Model::Known(Some(blue)));
        state.models.insert(8, Model::Known(None));
        let mem = guest_layout::FlatMemory::new(0x1000, 0x10);
        let mut k = Known { state: &mut state, map: None };
        assert_eq!(k.model(&mem, 7), Some(Some(blue)));
        assert_eq!(k.model(&mem, 8), Some(None));
        // A model whose tag does not read glows nowhere.
        assert_eq!(k.model(&mem, 9), Some(None));
    }

    #[test]
    fn a_model_waits_for_its_maps_mean_then_glows() {
        let camo = glow::GlowMaterial { shader: 1, self_illum_map: 0xe100_0040, colour: [0.2, 0.45, 1.0], power: 0.0 };
        let mut state = State::default();
        state.models.insert(3, Model::Reading(ModelMaterials { count: 1, glowing: vec![camo] }));
        state.means.lock().unwrap().insert(0xe100_0040, Mean::Pending);
        let mem = guest_layout::FlatMemory::new(0x1000, 0x10);
        assert_eq!(Known { state: &mut state, map: None }.model(&mem, 3), None, "pending");
        state.means.lock().unwrap().insert(0xe100_0040, Mean::Ready([1.0; 3]));
        let g = Known { state: &mut state, map: None }.model(&mem, 3).unwrap().unwrap();
        assert_eq!(g.emission, [0.2, 0.45, 1.0]);
        assert!(matches!(state.models.get(&3), Some(Model::Known(Some(_)))), "kept");
    }
}
