//! Glow lights (docs/engine/native-render/lighting/glow-lights.md): under
//! Lighting Evolved and Dynamic each glowing region of a visible object's
//! render model casts one live sphere light of its glow's colour, drawn as
//! a host light (layer 12 through the material's own passes, so bump maps
//! light per pixel; no colour B, so no layer 13). Retail makes none: the
//! game's own lights are its only dynamic lights.
//!
//! - **Which materials.** A render model's materials (`mode +0x60`, `0x20`
//!   bytes each, the shader datum at `+0xc`) whose `shad` parameter block
//!   (`+0x0c`, element 0) holds a self-illumination map and a colour above
//!   zero: the "Emission" row of live-gi.md.
//! - **Which regions.** A glowing material's triangles of the model's
//!   default sections, by the node that carries each, joined where they
//!   lie within [`JOIN`] of each other ([`regions`]): a region is where
//!   the glow is, its area the triangles'.
//! - **Colour.** Per region: its material's colour times the map's mean
//!   times `scalar_1c` when set, times the `glow.lights.scale` param, held
//!   at a brightest channel of [`MAX_COLOUR`] with its hue.
//! - **Where and how far.** At the region's centre on its node's pose.
//!   Strength is the colour's luminance times the region's area, and the
//!   light reaches the region's radius plus [`REACH`] times the strength's
//!   square root, held in [`REACH_RANGE`].
//! - **Left out.** A region under [`MIN_AREA`] (tail lights, indicators),
//!   a glow weaker than [`MIN_STRENGTH`], and an object that owns or
//!   carries a lit light of its own (its `ligh` already lights).
//! - **How many.** Per view the [`CAP`] highest scores (projected size
//!   times luminance, retail's rank), fading in and out by [`FADE`] a frame
//!   as retail's weights do, at most [`CAP`] plus [`FADING_CAP`] drawn.
//!
//! The pure parts are here; the map's self-illumination means and the
//! models' glowing triangles come from the caller
//! (`game_render::native_glow_lights`), which reads the map.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use frame_scene::{FrameScene, Light, NodeMatrix, View};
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
/// Below this glowing area (world units squared, about 0.19 m²) a region
/// casts no light: a vehicle's tail lights and indicators, a weapon's
/// display. A power-up's or a teleporter's glow is well above it.
pub const MIN_AREA: f32 = 0.02;
/// Triangles of one glowing material on one node join one region when
/// their boxes come within this (world units) of each other.
pub const JOIN: f32 = 0.25;
/// The most regions a model's glow keeps, the largest first.
pub const MAX_REGIONS: usize = 16;
/// The reach past the region per square root of strength.
pub const REACH: f32 = 4.0;
/// The reach past the region is held in this range.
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

/// One triangle of a glowing material: its corners in the model's rest
/// space, and the model node that carries it (its first corner's
/// heaviest influence, or its section's rigid node).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlowTriangle {
    pub shader: u32,
    pub node: u16,
    pub corners: [[f32; 3]; 3],
}

/// One glowing region of a model: triangles of one glowing material on
/// one node that lie together, in that node's space (the rest space
/// through the node's inverse rest frame), so the node's pose places it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlowRegion {
    pub shader: u32,
    pub node: u16,
    /// The triangles' area-weighted centre.
    pub centre: [f32; 3],
    /// Half the diagonal of the triangles' box.
    pub radius: f32,
    /// The triangles' area, world units squared at scale 1.
    pub area: f32,
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|k| a[k] - b[k])
}

fn length(a: [f32; 3]) -> f32 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

/// A region being joined: its key, box, area and area-weighted sum of
/// centres.
struct Joining {
    shader: u32,
    node: u16,
    lo: [f32; 3],
    hi: [f32; 3],
    area: f32,
    weighted: [f32; 3],
}

impl Joining {
    fn near(&self, shader: u32, node: u16, lo: [f32; 3], hi: [f32; 3]) -> bool {
        self.shader == shader && self.node == node && (0..3).all(|k| lo[k] <= self.hi[k] + JOIN && hi[k] >= self.lo[k] - JOIN)
    }

    fn take(&mut self, other: &Joining) {
        for k in 0..3 {
            self.lo[k] = self.lo[k].min(other.lo[k]);
            self.hi[k] = self.hi[k].max(other.hi[k]);
            self.weighted[k] += other.weighted[k];
        }
        self.area += other.area;
    }
}

/// The glowing regions of a model's `triangles`, each corner taken into
/// its node's space by `inverse_binds` (model node order): triangles of
/// one material on one node join while their boxes lie within [`JOIN`];
/// the [`MAX_REGIONS`] largest are kept, largest first. A triangle on a
/// node past `inverse_binds`, or with no area, is left out.
pub fn regions(triangles: &[GlowTriangle], inverse_binds: &[NodeMatrix]) -> Vec<GlowRegion> {
    let mut out: Vec<Joining> = Vec::new();
    for t in triangles {
        let Some(bind) = inverse_binds.get(usize::from(t.node)) else { continue };
        let c = t.corners.map(|p| bind.point(p));
        let (e1, e2) = (sub(c[1], c[0]), sub(c[2], c[0]));
        let cross = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]];
        let area = 0.5 * length(cross);
        if !(area > 0.0 && area.is_finite()) {
            continue;
        }
        let lo: [f32; 3] = std::array::from_fn(|k| c[0][k].min(c[1][k]).min(c[2][k]));
        let hi: [f32; 3] = std::array::from_fn(|k| c[0][k].max(c[1][k]).max(c[2][k]));
        let one = Joining {
            shader: t.shader,
            node: t.node,
            lo,
            hi,
            area,
            weighted: std::array::from_fn(|k| area * (c[0][k] + c[1][k] + c[2][k]) / 3.0),
        };
        match out.iter_mut().find(|j| j.near(t.shader, t.node, lo, hi)) {
            Some(j) => j.take(&one),
            None => out.push(one),
        }
    }
    // A region that grew can come near another: join until none do.
    loop {
        let pair = (0..out.len()).find_map(|i| {
            ((i + 1)..out.len()).find(|&j| out[i].near(out[j].shader, out[j].node, out[j].lo, out[j].hi)).map(|j| (i, j))
        });
        let Some((i, j)) = pair else { break };
        let other = out.swap_remove(j);
        out[i].take(&other);
    }
    out.sort_by(|a, b| b.area.total_cmp(&a.area).then(a.shader.cmp(&b.shader)).then(a.node.cmp(&b.node)));
    out.truncate(MAX_REGIONS);
    out.into_iter()
        .map(|j| GlowRegion {
            shader: j.shader,
            node: j.node,
            centre: j.weighted.map(|w| w / j.area),
            radius: 0.5 * length(sub(j.hi, j.lo)),
            area: j.area,
        })
        .collect()
}

/// One glowing region with its emission.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RegionGlow {
    pub region: GlowRegion,
    pub emission: [f32; 3],
}

/// A model's glow: its glowing regions, the largest first.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelGlow {
    pub regions: Vec<RegionGlow>,
}

/// The glow of a model with `materials` and glowing `regions`: each region
/// of a glowing material with that material's emission. `Some(None)` for
/// a model with no such region, `None` while a map's mean is pending (every
/// mean it needs is asked for).
pub fn model_glow(
    materials: &ModelMaterials,
    regions: &[GlowRegion],
    mean: &mut dyn FnMut(u32) -> Mean,
) -> Option<Option<ModelGlow>> {
    let mut out = Vec::new();
    let mut pending = false;
    for r in regions {
        let Some(m) = materials.glowing.iter().find(|m| m.shader == r.shader) else { continue };
        let map_mean = match mean(m.self_illum_map) {
            Mean::Ready(c) => c,
            Mean::Pending => {
                pending = true;
                continue;
            }
            Mean::Missing => [1.0; 3],
        };
        out.push(RegionGlow { region: *r, emission: m.emission(map_mean) });
    }
    if pending {
        return None;
    }
    Some((!out.is_empty()).then_some(ModelGlow { regions: out }))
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
    /// Which of the model's glowing regions ([`ModelGlow::regions`]).
    pub region: u16,
    pub origin: [f32; 3],
    pub radius: f32,
    /// The region's glowing area on its node's pose, world units squared.
    pub area: f32,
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

    /// Its row across frames: the object and the region.
    fn key(&self) -> (u32, u16) {
        (self.handle, self.region)
    }
}

/// The glow lights of an object posed by `nodes` (world node matrices,
/// model node order) whose model glows `glow`, their colours times
/// `scale`: one a region at its centre on its node, less a region under
/// [`MIN_AREA`] or [`MIN_STRENGTH`] or on a node the pose lacks.
pub fn glows_of(
    handle: u32,
    definition: u32,
    model: u32,
    nodes: &[NodeMatrix],
    glow: &ModelGlow,
    scale: f32,
) -> Vec<Glow> {
    let mut out = Vec::new();
    for (k, g) in glow.regions.iter().enumerate() {
        let r = &g.region;
        let Some(node) = nodes.get(usize::from(r.node)).filter(|n| n.is_finite()) else { continue };
        let s = node.scale.abs();
        let (area, radius) = (r.area * s * s, r.radius * s);
        if !(area >= MIN_AREA) {
            continue;
        }
        let raw = g.emission.map(|c| c * scale);
        let brightest = raw.iter().copied().fold(0.0f32, f32::max);
        if !(brightest > 0.0) {
            continue;
        }
        let colour = if brightest > MAX_COLOUR { raw.map(|c| c * MAX_COLOUR / brightest) } else { raw };
        let strength = luminance(raw) * area;
        if !(strength >= MIN_STRENGTH) {
            continue;
        }
        let reach = (REACH * strength.sqrt()).clamp(REACH_RANGE.0, REACH_RANGE.1);
        out.push(Glow {
            handle,
            definition,
            model,
            region: k as u16,
            origin: node.point(r.centre),
            radius: radius + reach,
            area,
            colour,
            strength,
            weight: 1.0,
        });
    }
    out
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
    rows: HashMap<(u8, (u32, u16)), Glow>,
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
    glows.sort_by(|a, b| score(b, camera).total_cmp(&score(a, camera)).then(a.key().cmp(&b.key())));
    glows.truncate(CAP);
    let chosen: HashSet<(u32, u16)> = glows.iter().map(Glow::key).collect();
    let mut out = Vec::with_capacity(CAP + FADING_CAP);
    for g in glows {
        let before = history.rows.get(&(view, g.key())).map_or(0.0, |r| r.weight);
        let row = Glow { weight: (before + FADE).min(1.0), ..g };
        history.rows.insert((view, g.key()), row);
        out.push(row);
    }
    let mut fading: Vec<Glow> = Vec::new();
    history.rows.retain(|&(v, key), row| {
        if v != view || chosen.contains(&key) {
            return true;
        }
        row.weight -= FADE;
        if row.weight <= 0.0 {
            return false;
        }
        fading.push(*row);
        true
    });
    fading.sort_by(|a, b| b.weight.total_cmp(&a.weight).then(a.key().cmp(&b.key())));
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

/// The glow lights of the open view `view` of `scene`: every glowing
/// region of each instance on its pose ([`glows_of`]), less the objects in
/// `skip`, chosen and faded through `history`, with colours times `scale`.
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
        let nodes = scene.nodes_of(instance);
        candidates.extend(glows_of(handle, instance.definition, instance.model, nodes, &glow, scale));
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

    /// A flat rectangle of material `shader` on `node`: `lo` to `lo + size`
    /// across x and y at height `lo[2]`, two triangles.
    fn rect(shader: u32, node: u16, lo: [f32; 3], size: [f32; 2]) -> [GlowTriangle; 2] {
        let [x, y, z] = lo;
        let (a, b, c, d) = ([x, y, z], [x + size[0], y, z], [x + size[0], y + size[1], z], [x, y + size[1], z]);
        [GlowTriangle { shader, node, corners: [a, b, c] }, GlowTriangle { shader, node, corners: [a, c, d] }]
    }

    /// A node at `at` facing +x, scale 1.
    fn at(p: [f32; 3]) -> NodeMatrix {
        NodeMatrix { position: p, ..NodeMatrix::IDENTITY }
    }

    fn near(a: [f32; 3], b: [f32; 3]) -> bool {
        (0..3).all(|k| (a[k] - b[k]).abs() < 1e-4)
    }

    const ORANGE: GlowMaterial = GlowMaterial { shader: 1, self_illum_map: 9, colour: [1.0, 0.5, 0.0], power: 0.0 };

    #[test]
    fn a_glowing_region_yields_a_light_of_its_colour_where_it_glows() {
        // A one-unit orange panel off to the side of the model's origin.
        let tris = rect(1, 0, [2.0, 0.0, 1.0], [1.0, 1.0]);
        let regions = regions(&tris, &[NodeMatrix::IDENTITY]);
        assert_eq!(regions.len(), 1);
        assert!(near(regions[0].centre, [2.5, 0.5, 1.0]) && (regions[0].area - 1.0).abs() < 1e-5, "{regions:?}");
        let m = materials(vec![ORANGE], 2);
        let glow = model_glow(&m, &regions, &mut |_| Mean::Ready([0.8; 3])).unwrap().expect("glows");
        // The object stands at (10, 20, 30): the light is on the panel.
        let lights = glows_of(0xe100_0001, 2, 3, &[at([10.0, 20.0, 30.0])], &glow, 1.0);
        let [g] = lights.as_slice() else { panic!("one light: {lights:?}") };
        assert!(near(g.origin, [12.5, 20.5, 31.0]), "{:?}", g.origin);
        assert_eq!(g.colour, [0.8, 0.4, 0.0], "its colour times its map's mean");
        assert!((g.area - 1.0).abs() < 1e-5);
        let half_diagonal = 0.5 * 2f32.sqrt();
        assert!(g.radius >= half_diagonal + REACH_RANGE.0 - 1e-5 && g.radius <= half_diagonal + REACH_RANGE.1);
        let light = g.light();
        let c = light.candidate.as_ref().unwrap();
        assert_eq!(c.colour_a, [0.8, 0.4, 0.0]);
        assert_eq!(light.host, Some(0));
        assert!(!light.shadowed());
        // A model with no glowing material yields none, a region of a
        // material that does not glow is left out, and a pending map waits.
        assert_eq!(model_glow(&materials(Vec::new(), 4), &regions, &mut |_| Mean::Pending), Some(None));
        let other = regions.iter().map(|r| GlowRegion { shader: 2, ..*r }).collect::<Vec<_>>();
        assert_eq!(model_glow(&m, &other, &mut |_| Mean::Ready([1.0; 3])), Some(None));
        assert_eq!(model_glow(&m, &regions, &mut |_| Mean::Pending), None);
        let white = model_glow(&m, &regions, &mut |_| Mean::Missing).unwrap().unwrap();
        assert_eq!(white.regions[0].emission, [1.0, 0.5, 0.0]);
    }

    /// The Warthog's red glow: its lights material glows at the tail lights
    /// and indicators, a few centimetres across at the back corners. They
    /// make no light; were they one light at the hog's centre, it would
    /// light the ground under it red.
    #[test]
    fn a_vehicles_tail_lights_cast_no_light_and_a_large_panel_lights_where_it_is() {
        let red = GlowMaterial { shader: 4, self_illum_map: 9, colour: [1.0, 0.1, 0.05], power: 3.0 };
        let mut tris = Vec::new();
        for y in [-0.45, 0.4] {
            tris.extend(rect(4, 0, [-0.95, y, 0.35], [0.02, 0.05]));
        }
        tris.extend(rect(4, 0, [0.9, 0.3, 0.4], [0.03, 0.03]));
        let regions = regions(&tris, &[NodeMatrix::IDENTITY]);
        assert_eq!(regions.len(), 3, "the corners lie apart: {regions:?}");
        let glow = model_glow(&materials(vec![red], 30), &regions, &mut |_| Mean::Ready([1.0; 3])).unwrap().unwrap();
        let hog = [at([50.0, 60.0, 2.0])];
        assert!(glows_of(1, 2, 3, &hog, &glow, 1.0).is_empty(), "every region is under MIN_AREA");
        assert!(glows_of(1, 2, 3, &hog, &glow, 50.0).is_empty(), "however bright");
        // A glowing panel half a unit square at the back: one light, at the
        // back, not under the hog.
        tris.extend(rect(4, 0, [-1.2, -0.25, 0.6], [0.5, 0.5]));
        let regions = super::regions(&tris, &[NodeMatrix::IDENTITY]);
        let glow = model_glow(&materials(vec![red], 30), &regions, &mut |_| Mean::Ready([1.0; 3])).unwrap().unwrap();
        let lights = glows_of(1, 2, 3, &hog, &glow, 1.0);
        let [g] = lights.as_slice() else { panic!("one light: {lights:?}") };
        assert!(g.origin[0] < 50.0 - 0.8, "at the back: {:?}", g.origin);
        assert!(g.area >= MIN_AREA);
    }

    #[test]
    fn a_camo_like_object_gets_a_blue_light() {
        // The camouflage's look: a bright blue self-illumination over a
        // small ball (here a 0.24 box), its power above one; held at
        // MAX_COLOUR, still blue, at the ball.
        let camo = GlowMaterial { shader: 1, self_illum_map: 9, colour: [0.2, 0.45, 1.0], power: 2.0 };
        let s = 0.24;
        let mut tris = Vec::new();
        for z in [0.0, s] {
            tris.extend(rect(1, 0, [-s / 2.0, -s / 2.0, z], [s, s]));
        }
        let regions = regions(&tris, &[NodeMatrix::IDENTITY]);
        assert_eq!(regions.len(), 1, "both faces are one ball");
        let glow = model_glow(&materials(vec![camo], 1), &regions, &mut |_| Mean::Ready([0.9; 3])).unwrap().unwrap();
        let lights = glows_of(0xe100_0002, 2, 3, &[at([106.0, -108.0, 2.0])], &glow, 1.0);
        let [g] = lights.as_slice() else { panic!("a light: {lights:?}") };
        assert!(near(g.origin, [106.0, -108.0, 2.0 + s / 2.0]), "{:?}", g.origin);
        let [r, gr, b] = g.colour;
        assert!((b - MAX_COLOUR).abs() < 1e-6, "the brightest channel is held: {:?}", g.colour);
        assert!(b > gr && gr > r, "blue: {:?}", g.colour);
    }

    #[test]
    fn a_dim_glow_or_scale_zero_casts_nothing() {
        let region = GlowRegion { shader: 1, node: 0, centre: [0.0; 3], radius: 0.5, area: 0.25 };
        let dim = ModelGlow { regions: vec![RegionGlow { region, emission: [0.1; 3] }] };
        assert!(glows_of(1, 2, 3, &[NodeMatrix::IDENTITY], &dim, 1.0).is_empty(), "under MIN_STRENGTH");
        let lit = ModelGlow { regions: vec![RegionGlow { region, emission: [1.0; 3] }] };
        assert_eq!(glows_of(1, 2, 3, &[NodeMatrix::IDENTITY], &lit, 1.0).len(), 1);
        assert!(glows_of(1, 2, 3, &[NodeMatrix::IDENTITY], &lit, 0.0).is_empty(), "glow.lights.scale 0");
        assert!(glows_of(1, 2, 3, &[], &lit, 1.0).is_empty(), "no pose for its node");
    }

    #[test]
    fn a_region_rides_its_nodes_pose() {
        // Node 1's rest frame is at x = 1 (its inverse moves -1 along x);
        // the glow sits 0.5 past it. Posed at (5, 5, 5) turned a quarter
        // about z, the glow is 0.5 along the node's forward, +y.
        let bind = at([-1.0, 0.0, 0.0]);
        let tris = rect(1, 1, [1.25, -0.25, 0.0], [0.5, 0.5]);
        let regions = regions(&tris, &[NodeMatrix::IDENTITY, bind]);
        assert!(near(regions[0].centre, [0.5, 0.0, 0.0]), "in the node's space: {:?}", regions[0].centre);
        let turned = NodeMatrix { forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], ..at([5.0, 5.0, 5.0]) };
        let glow = model_glow(&materials(vec![ORANGE], 1), &regions, &mut |_| Mean::Ready([1.0; 3])).unwrap().unwrap();
        let lights = glows_of(1, 2, 3, &[NodeMatrix::IDENTITY, turned], &glow, 1.0);
        assert!(near(lights[0].origin, [5.0, 5.5, 5.0]), "{:?}", lights[0].origin);
        // A triangle on a node the model lacks is left out.
        assert!(super::regions(&tris, &[NodeMatrix::IDENTITY]).is_empty());
    }

    #[test]
    fn regions_join_by_material_node_and_distance() {
        let id = [NodeMatrix::IDENTITY; 2];
        // Two patches 0.1 apart join; one a unit away does not.
        let mut tris = Vec::new();
        tris.extend(rect(1, 0, [0.0, 0.0, 0.0], [0.2, 0.2]));
        tris.extend(rect(1, 0, [0.3, 0.0, 0.0], [0.2, 0.2]));
        tris.extend(rect(1, 0, [1.5, 0.0, 0.0], [0.2, 0.2]));
        let r = regions(&tris, &id);
        assert_eq!(r.len(), 2, "{r:?}");
        assert!((r[0].area - 0.08).abs() < 1e-5 && (r[1].area - 0.04).abs() < 1e-5, "largest first: {r:?}");
        // Another material, or another node, at the same place stays apart.
        let mut apart = rect(1, 0, [0.0; 3], [0.2, 0.2]).to_vec();
        apart.extend(rect(2, 0, [0.0; 3], [0.2, 0.2]));
        apart.extend(rect(1, 1, [0.0; 3], [0.2, 0.2]));
        assert_eq!(regions(&apart, &id).len(), 3);
        // A patch that bridges two regions joins them into one.
        let mut bridged = rect(1, 0, [0.0; 3], [0.2, 0.2]).to_vec();
        bridged.extend(rect(1, 0, [0.9, 0.0, 0.0], [0.2, 0.2]));
        bridged.extend(rect(1, 0, [0.4, 0.0, 0.0], [0.3, 0.2]));
        assert_eq!(regions(&bridged, &id).len(), 1);
        // A degenerate triangle has no area and is left out.
        let flat = GlowTriangle { shader: 1, node: 0, corners: [[0.0; 3]; 3] };
        assert!(regions(&[flat], &id).is_empty());
        // At most MAX_REGIONS, the largest.
        let many: Vec<GlowTriangle> =
            (0..MAX_REGIONS + 4).flat_map(|i| rect(1, 0, [2.0 * i as f32, 0.0, 0.0], [0.1 + 0.01 * i as f32, 0.1])).collect();
        let kept = regions(&many, &id);
        assert_eq!(kept.len(), MAX_REGIONS);
        assert!(kept.windows(2).all(|w| w[0].area >= w[1].area));
    }

    fn glow(handle: u32, at: f32) -> Glow {
        Glow {
            handle,
            definition: 0,
            model: 0,
            region: 0,
            origin: [at, 0.0, 0.0],
            radius: 2.0,
            area: 1.0,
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
