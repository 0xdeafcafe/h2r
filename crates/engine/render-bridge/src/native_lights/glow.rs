//! Glow lights (docs/engine/native-render/lighting/glow-lights.md): under
//! Lighting Evolved and Dynamic each visible object whose render model has
//! a self-illuminated material casts one live sphere light of its glow's
//! colour, drawn as a host light (layer 12 through the material's own
//! passes, so bump maps light per pixel; no colour B, so no layer 13).
//! Retail makes none: the game's own lights are its only dynamic lights.
//!
//! - **Which materials.** A render model's materials (`mode +0x60`, `0x20`
//!   bytes each, the shader datum at `+0xc`) whose `shad` parameter block
//!   (`+0x0c`, element 0) holds a self-illumination map and a colour above
//!   zero: the "Emission" row of live-gi.md.
//! - **Colour.** Per glowing material: the colour times the map's mean
//!   times `scalar_1c` when set; the model's glow is their mean, times the
//!   `glow.lights.scale` param, held at a brightest channel of
//!   [`MAX_COLOUR`] with its hue.
//! - **Where and how far.** At the object's bounding-sphere centre. The
//!   glowing area is the sphere's disc times the share of the model's
//!   materials that glow; strength is the colour's luminance times that
//!   area, and the light reaches the sphere's radius plus
//!   [`REACH`] times the strength's square root, held in [`REACH_RANGE`].
//! - **Left out.** A glow weaker than [`MIN_STRENGTH`], and an object that
//!   owns or carries a lit light of its own (its `ligh` already lights).
//! - **How many.** Per view the [`CAP`] highest scores (projected size
//!   times luminance, retail's rank), fading in and out by [`FADE`] a frame
//!   as retail's weights do, at most [`CAP`] plus [`FADING_CAP`] drawn.
//!
//! The pure parts are here; the map's self-illumination means come from the
//! caller (`game_render::native_glow_lights`), which reads the map's bitmaps.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use frame_scene::{FrameScene, Light, View};
use guest_layout::datum::DatumArray;
use guest_layout::memory::GuestMemory;

/// The render model's materials block (`mode +0x60`): count, then address.
pub const MODEL_MATERIALS: u32 = 0x60;
/// One material's bytes, and its shader datum (the `shad` tagref's datum).
pub const MATERIAL_BYTES: u32 = 0x20;
pub const MATERIAL_SHADER: u32 = 0x0c;
/// The shader's parameter block (`shad +0x0c`): count, then address.
pub const SHADER_PARAMETERS: u32 = 0x0c;
/// The parameter element's bytes the glow reads: through `scalar_1c`.
pub const PARAMETER_BYTES: usize = 0x20;
/// A model with more materials than this is not read.
pub const MAX_MATERIALS: u32 = 512;

/// The brightest a glow light's colour channel is.
pub const MAX_COLOUR: f32 = 1.0;
/// Below this strength (luminance times glowing area, world units
/// squared) a glow casts no light.
pub const MIN_STRENGTH: f32 = 0.05;
/// The reach past the object's sphere per square root of strength.
pub const REACH: f32 = 4.0;
/// The reach past the object's sphere is held in this range.
pub const REACH_RANGE: (f32, f32) = (0.5, 6.0);
/// The glow lights a view draws at full weight.
pub const CAP: usize = 8;
/// The glow lights fading out a view still draws beyond [`CAP`].
pub const FADING_CAP: usize = 4;
/// The weight a glow light gains or loses a frame.
pub const FADE: f32 = 0.125;

/// One glowing material of a model: its shader and the `shad +0x0c`
/// parameter words the glow reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlowMaterial {
    pub shader: u32,
    /// The self-illumination map's bitmap datum.
    pub self_illum_map: u32,
    pub colour: [f32; 3],
    /// `scalar_1c`, the lightmap emission strength; 0 when unset.
    pub power: f32,
}

impl GlowMaterial {
    /// The material of shader `shader` from its parameter element, when it
    /// glows: a self-illumination map and a colour above zero.
    pub fn decode(shader: u32, element: &[u8]) -> Option<Self> {
        let word = |at: usize| element.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().expect("four bytes")));
        let f = |at: usize| word(at).map(f32::from_bits).filter(|x| x.is_finite()).unwrap_or(0.0);
        let map = word(0x0c).filter(|&d| d != u32::MAX && d != 0)?;
        let colour = [f(0x10), f(0x14), f(0x18)];
        if !colour.iter().any(|&c| c > 0.0) {
            return None;
        }
        Some(Self { shader, self_illum_map: map, colour: colour.map(|c| c.max(0.0)), power: f(0x1c).max(0.0) })
    }

    /// Its emission: the colour times the map's mean, times the power when
    /// set (live-gi.md, "Emission").
    pub fn emission(&self, map_mean: [f32; 3]) -> [f32; 3] {
        let power = if self.power > 0.0 { self.power } else { 1.0 };
        std::array::from_fn(|k| self.colour[k] * map_mean[k] * power)
    }
}

/// A render model's materials as the glow reads them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelMaterials {
    pub count: u32,
    pub glowing: Vec<GlowMaterial>,
}

/// A self-illumination map's mean colour, as the caller has it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mean {
    Ready([f32; 3]),
    /// Being read: the model's glow waits for it.
    Pending,
    /// It does not decode (a palette format, no 2D image): white, as the
    /// bake takes it.
    Missing,
}

/// A model's glow: the mean emission of its glowing materials and the
/// share of its materials that glow.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModelGlow {
    pub emission: [f32; 3],
    pub share: f32,
}

/// `materials`' glow: `Some(None)` for a model that does not glow, `None`
/// while a map's mean is pending.
pub fn model_glow(materials: &ModelMaterials, mean: &mut dyn FnMut(u32) -> Mean) -> Option<Option<ModelGlow>> {
    if materials.glowing.is_empty() || materials.count == 0 {
        return Some(None);
    }
    let mut sum = [0.0f32; 3];
    for m in &materials.glowing {
        let map_mean = match mean(m.self_illum_map) {
            Mean::Ready(c) => c,
            Mean::Pending => return None,
            Mean::Missing => [1.0; 3],
        };
        for (s, e) in sum.iter_mut().zip(m.emission(map_mean)) {
            *s += e;
        }
    }
    let n = materials.glowing.len() as f32;
    Some(Some(ModelGlow {
        emission: sum.map(|s| s / n),
        share: (n / materials.count as f32).min(1.0),
    }))
}

/// Rec. 709 luminance.
pub fn luminance(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// One glow light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glow {
    /// The object's handle (its `InstanceKey`).
    pub handle: u32,
    /// Its definition and render model tag datums.
    pub definition: u32,
    pub model: u32,
    pub origin: [f32; 3],
    pub radius: f32,
    /// Linear RGB at full weight.
    pub colour: [f32; 3],
    pub strength: f32,
    /// The fade weight the light draws at, `0..=1`.
    pub weight: f32,
}

impl Glow {
    /// The light the passes draw: a host light of the faded colour.
    pub fn light(&self) -> Light {
        Light::host_light(0, self.origin, self.colour.map(|c| c * self.weight), self.radius)
    }
}

/// The glow light of an object at `sphere` whose model glows `glow`, its
/// colour times `scale`; `None` below [`MIN_STRENGTH`] or for a sphere
/// that does not read.
pub fn glow_of(
    handle: u32,
    definition: u32,
    model: u32,
    sphere: ([f32; 3], f32),
    glow: &ModelGlow,
    scale: f32,
) -> Option<Glow> {
    let (origin, r) = sphere;
    if !r.is_finite() || r <= 0.0 || !origin.iter().all(|c| c.is_finite()) {
        return None;
    }
    let raw = glow.emission.map(|c| c * scale);
    let brightest = raw.iter().copied().fold(0.0f32, f32::max);
    if brightest <= 0.0 {
        return None;
    }
    let colour = if brightest > MAX_COLOUR { raw.map(|c| c * MAX_COLOUR / brightest) } else { raw };
    let area = std::f32::consts::PI * r * r * glow.share;
    let strength = luminance(raw) * area;
    if strength.is_nan() || strength < MIN_STRENGTH {
        return None;
    }
    let reach = (REACH * strength.sqrt()).clamp(REACH_RANGE.0, REACH_RANGE.1);
    Some(Glow { handle, definition, model, origin, radius: r + reach, colour, strength, weight: 1.0 })
}

/// Retail's rank of a light for a view: its projected size (the sphere's
/// radius over its distance from the camera) times its luminance.
pub fn score(g: &Glow, camera: [f32; 3]) -> f32 {
    let d: f32 = (0..3).map(|k| (g.origin[k] - camera[k]).powi(2)).sum::<f32>().sqrt();
    let s = g.radius / d.max(0.1) * luminance(g.colour);
    if s.is_finite() { s } else { 0.0 }
}

/// The fade weights by view and object, across frames, and the glow each
/// row last had (a light fading out keeps drawing where it was).
#[derive(Default)]
pub struct History {
    generation: u64,
    rows: HashMap<(u8, u32), Glow>,
}

impl History {
    /// Forgets every row when the map's generation changes.
    pub fn for_generation(&mut self, generation: u64) {
        if self.generation != generation {
            self.rows.clear();
            self.generation = generation;
        }
    }
}

/// The glow lights view `view` draws this frame from its candidates
/// `glows`: the [`CAP`] highest scores gain [`FADE`] of weight, the rest
/// of the view's rows lose it, and every row above zero draws, the chosen
/// first, at most [`CAP`] plus [`FADING_CAP`].
pub fn choose(history: &mut History, view: u8, camera: [f32; 3], mut glows: Vec<Glow>) -> Vec<Glow> {
    glows.sort_by(|a, b| score(b, camera).total_cmp(&score(a, camera)).then(a.handle.cmp(&b.handle)));
    glows.truncate(CAP);
    let chosen: HashSet<u32> = glows.iter().map(|g| g.handle).collect();
    let mut out = Vec::with_capacity(CAP + FADING_CAP);
    for g in glows {
        let before = history.rows.get(&(view, g.handle)).map_or(0.0, |r| r.weight);
        let row = Glow { weight: (before + FADE).min(1.0), ..g };
        history.rows.insert((view, g.handle), row);
        out.push(row);
    }
    let mut fading: Vec<Glow> = Vec::new();
    history.rows.retain(|&(v, handle), row| {
        if v != view || chosen.contains(&handle) {
            return true;
        }
        row.weight -= FADE;
        if row.weight <= 0.0 {
            return false;
        }
        fading.push(*row);
        true
    });
    fading.sort_by(|a, b| b.weight.total_cmp(&a.weight).then(a.handle.cmp(&b.handle)));
    out.extend(fading.into_iter().take(FADING_CAP));
    out
}

/// The objects that own or carry a lit light (flag 2, active): their glow
/// is already a light.
pub fn lit_owners(mem: &dyn GuestMemory) -> HashSet<u32> {
    use engine::render::light::{ARRAY_POINTER, RECORD_SIZE, layout};
    const ACTIVE: u16 = 2;
    let mut out = HashSet::new();
    let Some(ptr) = mem.u32(ARRAY_POINTER).ok().filter(|&p| p != 0) else { return out };
    let array = DatumArray::at(ptr);
    let Ok(header) = array.header(mem) else { return out };
    if header.element_size != RECORD_SIZE as i32 {
        return out;
    }
    for index in 0..header.high_water.max(0) {
        let Ok(Some(h)) = array.handle_of(mem, index) else { continue };
        if h.0 >> 16 == 0 {
            continue;
        }
        let Ok(at) = array.element_addr(mem, index) else { continue };
        let lit = mem.u16(at + layout::FLAGS as u32).is_ok_and(|f| f & ACTIVE != 0);
        if !lit {
            continue;
        }
        for field in [layout::DRIVER_OBJECT, layout::PARENT_OBJECT] {
            if let Ok(owner) = mem.u32(at + field as u32)
                && owner != u32::MAX
            {
                out.insert(owner);
            }
        }
    }
    out
}

/// A tag block's elements' addresses: count at `field`, address after it.
fn block(mem: &dyn GuestMemory, tag: u32, field: u32, stride: u32, max: u32) -> Option<Vec<u32>> {
    let count = mem.u32(tag.checked_add(field)?).ok()?;
    if count > max {
        return None;
    }
    let at = mem.u32(tag.checked_add(field + 4)?).ok()?;
    if count > 0 && at == 0 {
        return None;
    }
    (0..count).map(|i| at.checked_add(i * stride)).collect()
}

/// Render model `model`'s materials, read from the tags in guest memory;
/// `None` when the tag does not read.
pub fn read_model(mem: &dyn GuestMemory, model: u32) -> Option<ModelMaterials> {
    let tag = scene_extract::hud::tag_data(mem, model)?;
    let materials = block(mem, tag, MODEL_MATERIALS, MATERIAL_BYTES, MAX_MATERIALS)?;
    let mut out = ModelMaterials { count: materials.len() as u32, glowing: Vec::new() };
    let mut seen = HashSet::new();
    for at in materials {
        let shader = mem.u32(at + MATERIAL_SHADER).ok()?;
        if shader == u32::MAX || !seen.insert(shader) {
            continue;
        }
        let Some(shad) = scene_extract::hud::tag_data(mem, shader) else { continue };
        let Some(first) = block(mem, shad, SHADER_PARAMETERS, 0x50, 64).and_then(|e| e.first().copied()) else {
            continue;
        };
        let mut element = [0u8; PARAMETER_BYTES];
        if mem.read(first, &mut element).is_err() {
            continue;
        }
        if let Some(g) = GlowMaterial::decode(shader, &element) {
            out.glowing.push(g);
        }
    }
    Some(out)
}

/// What the caller knows of a model's glow.
pub trait Glows {
    /// Model `model`'s glow: `Some(None)` when it does not glow, `None`
    /// while it is being read.
    fn model(&mut self, mem: &dyn GuestMemory, model: u32) -> Option<Option<ModelGlow>>;
}

/// The glow lights of the open view `view` of `scene`: every instance whose
/// model glows, less the objects in `skip`, chosen and faded through
/// `history`, with colours times `scale`.
pub fn view_lights(
    mem: &dyn GuestMemory,
    scene: &FrameScene,
    view: &View,
    glows: &mut dyn Glows,
    skip: &HashSet<u32>,
    history: &mut History,
    scale: f32,
) -> Vec<Glow> {
    let mut candidates = Vec::new();
    let mut seen = HashSet::new();
    for instance in scene.instances_of(view) {
        let handle = instance.key.0;
        if skip.contains(&handle) || !seen.insert(handle) {
            continue;
        }
        let Some(Some(glow)) = glows.model(mem, instance.model) else { continue };
        if let Some(g) = glow_of(handle, instance.definition, instance.model, instance.sphere, &glow, scale) {
            candidates.push(g);
        }
    }
    choose(history, view.key.view, view.camera.position, candidates)
}

/// The glow lights last drawn, by view (`sim.lights`' `glow`).
static PUBLISHED: Mutex<Vec<(u8, Glow)>> = Mutex::new(Vec::new());

/// Sets view `view`'s glow lights as the last drawn.
pub fn publish(view: u8, lights: &[Glow]) {
    let mut p = PUBLISHED.lock().unwrap_or_else(|e| e.into_inner());
    p.retain(|(v, _)| *v != view);
    p.extend(lights.iter().map(|g| (view, *g)));
}

/// Forgets every view's glow lights (the Lighting draws none, or the
/// param is off).
pub fn clear_published() {
    PUBLISHED.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

/// The glow lights last drawn, with their views.
pub fn published() -> Vec<(u8, Glow)> {
    PUBLISHED.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn element(map: u32, colour: [f32; 3], power: f32) -> [u8; PARAMETER_BYTES] {
        let mut e = [0u8; PARAMETER_BYTES];
        e[0x08..0x0c].copy_from_slice(&u32::from_be_bytes(*b"bitm").to_le_bytes());
        e[0x0c..0x10].copy_from_slice(&map.to_le_bytes());
        for (k, c) in colour.into_iter().enumerate() {
            e[0x10 + 4 * k..0x14 + 4 * k].copy_from_slice(&c.to_le_bytes());
        }
        e[0x1c..0x20].copy_from_slice(&power.to_le_bytes());
        e
    }

    fn materials(glowing: Vec<GlowMaterial>, count: u32) -> ModelMaterials {
        ModelMaterials { count, glowing }
    }

    #[test]
    fn a_material_glows_with_a_self_illumination_map_and_a_colour() {
        let g = GlowMaterial::decode(7, &element(0xe100_0040, [1.0, 0.5, 0.25], 2.0)).expect("glows");
        assert_eq!((g.shader, g.self_illum_map, g.colour, g.power), (7, 0xe100_0040, [1.0, 0.5, 0.25], 2.0));
        assert_eq!(g.emission([0.5, 0.5, 1.0]), [1.0, 0.5, 0.5], "colour times mean times power");
        assert!(GlowMaterial::decode(7, &element(u32::MAX, [1.0; 3], 0.0)).is_none(), "no map");
        assert!(GlowMaterial::decode(7, &element(0xe100_0040, [0.0; 3], 1.0)).is_none(), "black");
        let unset = GlowMaterial::decode(7, &element(0xe100_0040, [0.2; 3], 0.0)).unwrap();
        assert_eq!(unset.emission([1.0; 3]), [0.2; 3], "an unset power is one");
    }

    #[test]
    fn a_glowing_material_yields_a_light_of_its_colour() {
        // An orange glow over half a one-unit sphere's materials.
        let m = materials(vec![GlowMaterial { shader: 1, self_illum_map: 9, colour: [1.0, 0.5, 0.0], power: 0.0 }], 2);
        let glow = model_glow(&m, &mut |_| Mean::Ready([0.8; 3])).unwrap().expect("glows");
        assert_eq!(glow.share, 0.5);
        let g = glow_of(0xe100_0001, 2, 3, ([1.0, 2.0, 3.0], 1.0), &glow, 1.0).expect("strong enough");
        assert_eq!(g.origin, [1.0, 2.0, 3.0]);
        assert_eq!(g.colour, [0.8, 0.4, 0.0], "its colour times its map's mean");
        assert!(g.radius > 1.0 + REACH_RANGE.0 - 1e-6 && g.radius <= 1.0 + REACH_RANGE.1);
        let light = g.light();
        let c = light.candidate.as_ref().unwrap();
        assert_eq!(c.colour_a, [0.8, 0.4, 0.0]);
        assert_eq!(light.host, Some(0));
        assert!(!light.shadowed());
        // A model with no glowing material yields none, and a pending map
        // waits.
        assert_eq!(model_glow(&materials(Vec::new(), 4), &mut |_| Mean::Pending), Some(None));
        assert_eq!(model_glow(&m, &mut |_| Mean::Pending), None);
        assert_eq!(model_glow(&m, &mut |_| Mean::Missing).unwrap().unwrap().emission, [1.0, 0.5, 0.0]);
    }

    #[test]
    fn a_camo_like_object_gets_a_blue_light() {
        // The camouflage's look: a bright blue self-illumination over a
        // small sphere, its power above one; held at MAX_COLOUR, still blue.
        let camo = GlowMaterial { shader: 1, self_illum_map: 9, colour: [0.2, 0.45, 1.0], power: 2.0 };
        let glow = model_glow(&materials(vec![camo], 1), &mut |_| Mean::Ready([0.9; 3])).unwrap().unwrap();
        let g = glow_of(0xe100_0002, 2, 3, ([106.0, -108.0, 2.0], 0.4), &glow, 1.0).expect("a light");
        let [r, gr, b] = g.colour;
        assert!((b - MAX_COLOUR).abs() < 1e-6, "the brightest channel is held: {:?}", g.colour);
        assert!(b > gr && gr > r, "blue: {:?}", g.colour);
    }

    #[test]
    fn a_tiny_glow_casts_nothing() {
        let dim = ModelGlow { emission: [0.1; 3], share: 0.1 };
        assert!(glow_of(1, 2, 3, ([0.0; 3], 0.1), &dim, 1.0).is_none());
        let off = ModelGlow { emission: [1.0; 3], share: 1.0 };
        assert!(glow_of(1, 2, 3, ([0.0; 3], 1.0), &off, 0.0).is_none(), "glow.lights.scale 0");
    }

    fn glow(handle: u32, at: f32) -> Glow {
        Glow {
            handle,
            definition: 0,
            model: 0,
            origin: [at, 0.0, 0.0],
            radius: 2.0,
            colour: [1.0; 3],
            strength: 1.0,
            weight: 1.0,
        }
    }

    #[test]
    fn a_view_draws_the_cap_nearest_and_fades_them_in_and_out() {
        let mut h = History::default();
        let all: Vec<Glow> = (0..12).map(|i| glow(i, 1.0 + i as f32)).collect();
        let first = choose(&mut h, 0, [0.0; 3], all.clone());
        assert_eq!(first.len(), CAP, "nothing fading yet");
        assert_eq!(first.iter().map(|g| g.handle).collect::<Vec<_>>(), (0..CAP as u32).collect::<Vec<_>>());
        assert!(first.iter().all(|g| g.weight == FADE), "each fades in");
        let mut last = first;
        for _ in 0..10 {
            last = choose(&mut h, 0, [0.0; 3], all.clone());
        }
        assert!(last.iter().all(|g| g.weight == 1.0));
        // The nearest light goes: it fades out where it was, after the chosen.
        let rest: Vec<Glow> = all.iter().copied().filter(|g| g.handle != 0).collect();
        let next = choose(&mut h, 0, [0.0; 3], rest);
        assert_eq!(next.len(), CAP + 1);
        let gone = next.last().unwrap();
        assert_eq!((gone.handle, gone.weight), (0, 1.0 - FADE));
        // Another view keeps its own rows.
        let other = choose(&mut h, 1, [0.0; 3], Vec::new());
        assert!(other.is_empty());
        h.for_generation(9);
        assert!(choose(&mut h, 0, [0.0; 3], Vec::new()).is_empty(), "a new map forgets the rows");
    }
}
