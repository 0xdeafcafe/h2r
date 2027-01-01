//! Halo 3 object parts in the frame (docs/games/h3/materials.md, "Object
//! materials"): the parts of a model whose material is a stored Halo 3
//! shader, resident per model, and the stage that draws a view's parts
//! through the standard family beside Halo 2's object passes, as Halo 1's
//! object parts draw (`h1::objects`).
//!
//! A model's parts upload once at its load ([`H3Objects::add_model`]): the
//! section's streams as [`ObjectVertex`]es (up to four nodes a vertex) and
//! the part's triangle list. A part's material group is made at its first
//! draw. The BSP's texture pack ([`Level`]) takes priority over the
//! sandbox's exported images ([`textures`]). The world can install the
//! pack after the model loads. A view's draws ([`Draw`]) give a part's palette rows
//! and the object's light probe ([`super::probe`]); [`ObjectStage`] records
//! them on the bound colour and depth in one render pass.
//!
//! The family's fragment stage is the world's (`standard.wgsl`): the batch
//! says object (`params.y` 3) and the vertex stage (`object.wgsl`)
//! hands every vertex the probe, so the pixel lights the probe's SH at its
//! normal (`reference::probe_irradiance`). Exposure and the tone curve are
//! the world's camera block.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};

use bytemuck::{Pod, Zeroable};
use level_packs::lightmap_bundle::Bundle;
use level_packs::texture_pack::{Curve, Pack};
use frame_scene::carried::TargetRef;
use gfx::external::{ExternalAttachments, ExternalEncoded};
use h3_tags::shader::Family;

use super::probe::{Probe, Probes};
use super::reference::ChangeColours;
use super::world::{self, Camera, Defaults, H3Look, Layouts, MapCache};
use native_render::frame_graph::probe::ObjectCull;
use native_render::object_program::CAMERA_TARGET;
use native_render::object_streams::{self, Attribute, StreamData, StreamElement};
use native_render::program::ViewInputs;
use native_render::stage::{Stage, StageWork};

mod first_person;
mod textures;
pub(crate) mod reflections;

/// A part by model tag, section and part index.
pub type PartKey = (u32, u16, u8);

/// One vertex of an object part as the family reads it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct ObjectVertex {
    /// Model space, decompressed.
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub binormal: [f32; 3],
    pub tangent: [f32; 3],
    pub uv: [f32; 2],
    /// Palette indices of the nodes that move it.
    pub nodes: [u32; 4],
    /// Their weights, summing to 1.
    pub weights: [f32; 4],
    /// The vertex's colour (a section's colour stream, stream type `0x2e`):
    /// a Halo 3 mesh's per-vertex colour, which lights the part in place
    /// of the probe (`vertex_color_lighting`; docs/games/h3/objects.md,
    /// "The sky"). Alpha 0 for a vertex with none.
    pub colour: [f32; 4],
}

/// The semantics the family declares, one per [`ObjectVertex`] attribute
/// in order: position, normal, binormal, tangent, texture coordinate,
/// node indices, node weights, vertex colour
/// ([`object_streams::semantic_name`]).
pub const SEMANTICS: [u16; 8] = [0, 4, 5, 6, 3, 1, 2, object_streams::VERTEX_COLOUR];

/// The vertex attributes of [`ObjectVertex`], at shader locations 0 to 7.
pub fn vertex_attributes() -> [wgpu::VertexAttribute; 8] {
    use std::mem::offset_of as at;
    let attribute = |format, offset, shader_location| wgpu::VertexAttribute { format, offset: offset as u64, shader_location };
    [
        attribute(wgpu::VertexFormat::Float32x3, at!(ObjectVertex, position), 0),
        attribute(wgpu::VertexFormat::Float32x3, at!(ObjectVertex, normal), 1),
        attribute(wgpu::VertexFormat::Float32x3, at!(ObjectVertex, binormal), 2),
        attribute(wgpu::VertexFormat::Float32x3, at!(ObjectVertex, tangent), 3),
        attribute(wgpu::VertexFormat::Float32x2, at!(ObjectVertex, uv), 4),
        attribute(wgpu::VertexFormat::Uint32x4, at!(ObjectVertex, nodes), 5),
        attribute(wgpu::VertexFormat::Float32x4, at!(ObjectVertex, weights), 6),
        attribute(wgpu::VertexFormat::Float32x4, at!(ObjectVertex, colour), 7),
    ]
}

/// The components an attribute of `format` stores.
fn components(format: Attribute) -> usize {
    match format {
        Attribute::Float(n) | Attribute::PByte(n) | Attribute::Short(n) | Attribute::NormShort(n) => usize::from(n),
        Attribute::NormPacked3 => 3,
        Attribute::Colour => 4,
    }
}

/// The palette index an attribute value names: a byte attribute is stored
/// over 255, the others as they are.
fn index(format: Attribute, v: f32) -> u32 {
    let raw = if matches!(format, Attribute::PByte(_)) { v * 255.0 } else { v };
    raw.round().max(0.0) as u32
}

/// A vertex's node weights from the stored element of `format`: one or two
/// stored weights are the first node's and its complement the second's
/// (Halo 2's two-node skin); three or four are each node's, scaled to sum
/// to 1 (bytes round to a sum near 255).
fn weights(format: Attribute, w: [f32; 4]) -> [f32; 4] {
    let n = components(format);
    if n <= 2 {
        return [w[0], 1.0 - w[0], 0.0, 0.0];
    }
    let mut out = [0.0; 4];
    out[..n.min(4)].copy_from_slice(&w[..n.min(4)]);
    let sum: f32 = out.iter().sum();
    if sum > 0.0 { out.map(|v| v / sum) } else { [1.0, 0.0, 0.0, 0.0] }
}

/// The `count` vertices of a section, read through `formats` (each
/// stream's elements, in the streams' order) and `decompression` (the
/// section's rows: position `v * rows[0] + rows[1]`, texture coordinate
/// `uv * rows[2].xy + rows[2].zw`), as `h1::object::vertices` reads them.
/// A section with no node indices moves with palette index 0, weight 1;
/// one with no tangent frame gets one about its normal; one with no colour
/// stream has colour 0 (alpha 0: not lit by its colour).
pub fn vertices(
    streams: &[Option<StreamData<'_>>],
    formats: &[Vec<StreamElement>],
    count: usize,
    decompression: &[[f32; 4]; 3],
) -> Result<Vec<ObjectVertex>, String> {
    let declaration = object_streams::declaration(&SEMANTICS, formats);
    let per = declaration.len();
    let expanded = object_streams::expand(&declaration, streams, count)?;
    let slot = |register: u8| declaration.iter().position(|e| e.register == register);
    let format = |register: u8| declaration.iter().find(|e| e.register == register).map(|e| e.format);
    let [scale, shift, tex] = *decompression;
    let mut out = Vec::with_capacity(count);
    for v in 0..count {
        let row = &expanded[v * per..(v + 1) * per];
        let get = |register: u8| slot(register).map(|k| row[k]);
        let mut vertex = ObjectVertex { weights: [1.0, 0.0, 0.0, 0.0], normal: [0.0, 0.0, 1.0], ..Default::default() };
        if let Some(p) = get(0) {
            vertex.position = [0, 1, 2].map(|i| p[i] * scale[i] + shift[i]);
        }
        if let Some(n) = get(1) {
            vertex.normal = [n[0], n[1], n[2]];
        }
        match (get(2), get(3)) {
            (Some(b), Some(t)) => {
                vertex.binormal = [b[0], b[1], b[2]];
                vertex.tangent = [t[0], t[1], t[2]];
            }
            _ => (vertex.tangent, vertex.binormal) = frame_about(vertex.normal),
        }
        if let Some(t) = get(4) {
            vertex.uv = [t[0] * tex[0] + tex[2], t[1] * tex[1] + tex[3]];
        }
        if let (Some(n), Some(f)) = (get(5), format(5)) {
            let k = components(f).min(4);
            for i in 0..k {
                vertex.nodes[i] = index(f, n[i]);
            }
            if let (Some(w), Some(wf)) = (get(6), format(6)) {
                vertex.weights = weights(wf, w);
            } else if k > 1 {
                // Nodes with no weights: an even share each.
                vertex.weights = std::array::from_fn(|i| if i < k { 1.0 / k as f32 } else { 0.0 });
            }
        }
        if let Some(c) = get(7) {
            vertex.colour = c;
        }
        out.push(vertex);
    }
    Ok(out)
}

/// A tangent and binormal about `n`: any frame, for a section with none
/// (its bump map then turns about an arbitrary axis).
fn frame_about(n: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let cross = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let up = if n[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
    let t = cross(up, n);
    let l = (t[0] * t[0] + t[1] * t[1] + t[2] * t[2]).sqrt().max(1e-12);
    let t = t.map(|v| v / l);
    (t, cross(n, t))
}

/// One Halo 3 part of a model, as its load gives it.
pub struct PartInput {
    /// A solar layer of an imported sky model.
    pub solar_layer: crate::sky_sun::Layer,
    pub section: u16,
    pub part: u8,
    pub look: H3Look,
    pub vertices: Vec<ObjectVertex>,
    /// A triangle list over `vertices`.
    pub indices: Vec<u32>,
}

/// One part's draw in a view.
#[derive(Clone, Debug, PartialEq)]
pub struct Draw {
    pub key: PartKey,
    /// World-space centre and radius for culling against a live probe
    /// face. First-person and sky parts have no object sphere here.
    pub sphere: Option<([f32; 3], f32)>,
    /// The record's palette rows, three per node.
    pub palette: Vec<[f32; 4]>,
    /// The object's light probe.
    pub probe: Probe,
    /// The object's change colours (Halo 2's for the object, as its own
    /// shaders read them; docs/games/h3/materials.md, "Change colours").
    pub change_colours: ChangeColours,
    /// The object's weapon function values, when it is a weapon (Halo 2's
    /// object functions, [`frame_scene::object::WEAPON_INPUTS`]): a
    /// material whose self-illumination map's frame follows them (the
    /// assault rifle's counter, [`h3_tags::shader::FrameInput`]) draws
    /// that frame, a meter its value; empty draws image 0 and the meter's
    /// first value.
    pub functions: frame_scene::FunctionValues,
    /// Where [`Self::palette`] sits in the scene's rows, when the draw is
    /// a scene's part (`frame_scene::FrameScene::native_parts`): a display
    /// frame's blended pose is read from there at every draw
    /// ([`Draw::bind_rows`]). `None`: the palette is the draw's own.
    pub scene_rows: Option<std::ops::Range<u32>>,
}

impl Draw {
    /// Takes the palette from the scene being drawn (`scene_rows`), the
    /// blended pose on a display frame. A palette with no scene rows, or
    /// rows of another length, stays as it is.
    pub fn bind_rows(&mut self, scene: &[frame_scene::Row]) {
        let Some(range) = &self.scene_rows else { return };
        let rows = scene.get(range.start as usize..range.end as usize);
        if let Some(rows) = rows.filter(|r| r.len() == self.palette.len()) {
            self.palette.copy_from_slice(rows);
        }
    }
}

/// Steps a meter's value is kept in: a Halo 3 meter draws at one of these
/// many values, so one material group each.
pub const METER_STEPS: u8 = 32;

/// The Halo 2 object function a Halo 3 input reads, the one the Halo 2
/// shaders of the same name read; `None` for the compass, which Halo 2
/// has no function for (the viewer's heading is the view's).
fn function_of(input: h3_tags::shader::FrameInput) -> Option<u32> {
    use frame_scene::object::{
        BODY_VITALITY, DRIVER_SEAT_POWER, HEAT, OCCUPIED_BOOST, PRIMARY_AMMUNITION, PRIMARY_AMMUNITION_ONES, PRIMARY_AMMUNITION_TENS, RANDOM_GLOW, SHIELD_VITALITY, TALKING,
    };
    use h3_tags::shader::FrameInput;
    match input {
        FrameInput::BodyVitality => Some(BODY_VITALITY),
        FrameInput::ShieldVitality => Some(SHIELD_VITALITY),
        FrameInput::AmmunitionOnes => Some(PRIMARY_AMMUNITION_ONES),
        FrameInput::AmmunitionTens => Some(PRIMARY_AMMUNITION_TENS),
        FrameInput::Heat => Some(HEAT),
        FrameInput::Ammo => Some(PRIMARY_AMMUNITION),
        FrameInput::RandomGlow => Some(RANDOM_GLOW),
        FrameInput::Talking => Some(TALKING),
        FrameInput::DriverSeatPower => Some(DRIVER_SEAT_POWER),
        FrameInput::OccupiedBoost => Some(OCCUPIED_BOOST),
        FrameInput::Compass => None,
    }
}

/// What a draw changes of `shader`'s material: the frame of its
/// self-illumination map and, for a meter, its value in
/// [`METER_STEPS`], from the object's weapon `functions` and the view's
/// `heading` (turns). A digit's frame is Halo 2's value (the digit times
/// 0.1) times ten; a compass frame is
/// the heading's share of the `frames_of` images the bitmap with key
/// `maps[0]` has in the pack. `(None, None)` for a material with no frame
/// input.
pub fn map_frame(
    shader: &h3_tags::shader::Halo3Shader,
    functions: &frame_scene::FunctionValues,
    heading: Option<f32>,
    frames_of: impl Fn(u64) -> u32,
) -> (Option<u32>, Option<u8>) {
    use h3_tags::shader::{FrameInput, Glow};
    let Some(s) = shader.self_illum.as_ref() else { return (None, None) };
    let Some(input) = s.frame else { return (None, None) };
    let value = match input {
        FrameInput::Compass => heading,
        _ => function_of(input).and_then(|name| functions.get(name)),
    };
    if s.glow == Glow::Meter {
        let step = value.map(|v| (v.clamp(0.0, 1.0) * f32::from(METER_STEPS)).round() as u8);
        return (None, step);
    }
    match input {
        FrameInput::Compass => {
            let (Some(turns), Some(base)) = (value, s.maps[0]) else { return (None, None) };
            let n = frames_of(base);
            ((n > 1).then(|| ((turns.rem_euclid(1.0) * n as f32) as u32).min(n - 1)), None)
        }
        FrameInput::Heat
        | FrameInput::Ammo
        | FrameInput::BodyVitality
        | FrameInput::ShieldVitality
        | FrameInput::RandomGlow
        | FrameInput::Talking
        | FrameInput::DriverSeatPower
        | FrameInput::OccupiedBoost => (None, None),
        FrameInput::AmmunitionOnes | FrameInput::AmmunitionTens => (value.map(|v| (v.clamp(0.0, 1.0) * 10.0).round() as u32), None),
    }
}

/// The object function values a material's colour functions follow
/// ([`h3_tags::shader::ColourFn::input`]), each in [`METER_STEPS`], from the
/// object's `functions` (a weapon's, and every object's vitalities): none for
/// a colour that follows the clock, an object function the renderer has no
/// value for, or an object that gives none (the function then reads 0).
pub fn colour_inputs(shader: &h3_tags::shader::Halo3Shader, functions: &frame_scene::FunctionValues) -> [Option<u8>; 3] {
    std::array::from_fn(|k| {
        let f = shader.colour_fns[k]?;
        let name = function_of(h3_tags::shader::FrameInput::from_code(f.input)?)?;
        let value = functions.get(name)?;
        Some((value.clamp(0.0, 1.0) * f32::from(METER_STEPS)).round() as u8)
    })
}

/// The viewer's heading in turns from the world's +x axis, from the view
/// block's clip-w row (`c[3]`, whose xyz is the view's forward times a
/// scale; `program::game_view_block`); `None` for a view with none.
pub fn heading_of(view: &ViewInputs) -> Option<f32> {
    let c = view.constants[3];
    let len = (c[0] * c[0] + c[1] * c[1]).sqrt();
    (len > 1e-6).then(|| (c[1].atan2(c[0]) / std::f32::consts::TAU).rem_euclid(1.0))
}

/// `shader` with a meter's value set to `step` of
/// [`METER_STEPS`] (`meter_value`, the first
/// scalar of the glow).
pub fn metered(shader: &h3_tags::shader::Halo3Shader, step: Option<u8>) -> std::borrow::Cow<'_, h3_tags::shader::Halo3Shader> {
    let Some(step) = step else { return std::borrow::Cow::Borrowed(shader) };
    if shader.self_illum.as_ref().is_none_or(|s| s.glow != h3_tags::shader::Glow::Meter) {
        return std::borrow::Cow::Borrowed(shader);
    }
    let mut s = shader.clone();
    if let Some(illum) = s.self_illum.as_mut() {
        illum.scalars[0] = f32::from(step) / f32::from(METER_STEPS);
    }
    std::borrow::Cow::Owned(s)
}

/// The level the parts draw in: the BSP's texture pack, its Halo 3
/// lightmap bundle and the probes made from it, our bake of the level and
/// its probes when baked, and the level's fog. The world installs it when
/// a BSP with Halo 3 materials loads ([`install_level`]).
pub struct Level {
    /// Raised by each install: the parts' material groups are made again.
    pub generation: u64,
    pub pack: Option<Arc<Pack>>,
    /// The level's own bundle (Halo 3's, converted): the camera, the
    /// exposure and the sky's sun come from it under every Lighting value.
    pub bundle: Option<Arc<Bundle>>,
    /// The probes of the level's own bundle.
    pub own_probes: Probes,
    /// Our bake of the level and its probes, when baked.
    pub ours: Option<(Arc<Bundle>, Probes)>,
    /// Whether an object part draws under its material's atmosphere
    /// ([`atmosphere_of`]).
    pub fog: world::LevelFog,
    /// The level's map textures, shared by the world's install and the
    /// object parts' material groups: a map is uploaded once, and the cache
    /// goes with the level.
    pub(crate) maps: Arc<Mutex<MapCache>>,
    /// Local lights for each view of this BSP, shared by world and object draws.
    pub(crate) lights: super::lights::Offers,
    reflections: Vec<reflections::Probe>,
}

impl Level {
    /// The probes the Lighting row lights objects by: ours under Evolved
    /// and Dynamic when baked, else the level's own ([`crate::bundles`]).
    /// Every object (Halo 1, 2 or 3) reads its light through these.
    pub fn probes(&self) -> &Probes {
        self.probes_of(crate::bundles::now(self.ours.is_some()))
    }

    /// The probes of the bundle `pick`; the level's own when ours is not
    /// baked.
    pub fn probes_of(&self, pick: crate::bundles::Pick) -> &Probes {
        match (pick, &self.ours) {
            (crate::bundles::Pick::Ours, Some((_, p))) => p,
            _ => &self.own_probes,
        }
    }
}

/// The map textures on the device of levels that are up together, each once
/// whichever of them draws it: the structures of one map.
#[derive(Clone, Default)]
pub struct SharedMaps(Arc<Mutex<MapCache>>);

static LEVEL: RwLock<Option<Arc<Level>>> = RwLock::new(None);
static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// The loaded BSP's level: its pack, its own bundle and probes, ours when
/// baked, and its fog, with its map textures in `maps`. It draws once it is
/// shown ([`show_level`]).
pub fn make_level(pack: Option<Arc<Pack>>, bundle: Option<Arc<Bundle>>, own_probes: Probes, ours: Option<(Arc<Bundle>, Probes)>, fog: world::LevelFog, maps: &SharedMaps) -> Arc<Level> {
    let generation = GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let reflections = reflections::install(bundle.as_deref(), pack.as_deref());
    Arc::new(Level { generation, pack, bundle, own_probes, ours, fog, maps: Arc::clone(&maps.0), lights: Default::default(), reflections })
}

/// Makes `level` the one every object part draws in. A host that keeps
/// several levels shows the one a frame is of.
pub fn show_level(level: &Arc<Level>) {
    let shown = |now: &Option<Arc<Level>>| now.as_ref().is_some_and(|l| Arc::ptr_eq(l, level));
    if shown(&LEVEL.read().unwrap_or_else(|e| e.into_inner())) {
        return;
    }
    *LEVEL.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::clone(level));
}

/// Makes the loaded BSP's level ([`make_level`]) and shows it.
pub fn install_level(pack: Option<Arc<Pack>>, bundle: Option<Arc<Bundle>>, own_probes: Probes, ours: Option<(Arc<Bundle>, Probes)>, fog: world::LevelFog) {
    show_level(&make_level(pack, bundle, own_probes, ours, fog, &SharedMaps::default()));
}

/// Removes the installed level.
pub fn remove_level() {
    *LEVEL.write().unwrap_or_else(|e| e.into_inner()) = None;
}

/// The installed level, if any.
pub fn level() -> Option<Arc<Level>> {
    LEVEL.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The probe at `point` in the installed level; white light with none.
pub fn probe_at(point: [f32; 3]) -> Probe {
    level().map_or_else(super::probe::white, |l| l.probes().at(point))
}

/// The probe of an object whose bounding sphere is `centre`, `radius`, in
/// the installed level ([`Probes::at_sphere`]); white light with none.
pub fn probe_of(centre: [f32; 3], radius: f32) -> Probe {
    level().map_or_else(super::probe::white, |l| l.probes().at_sphere(centre, radius))
}

/// A part's vertices and its triangle-list indices on the GPU.
#[derive(Clone)]
struct Part {
    solar_layer: bool,
    disc: Option<crate::sky_sun::Centre>,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
    colour_sky: bool,
}

struct Resident {
    look: H3Look,
    part: Part,
    /// The BSP used to resolve the shader's exported maps at load.
    texture_generation: u64,
}

/// A material group's key: its shader tag, the change colours it was
/// made with when its material reads them ([`world::reads_change_colours`]),
/// and its self-illumination map's frame when the draw picks it
/// ([`map_frame`]).
type GroupKey = (map::TagId, Option<[u32; 12]>, Option<u32>, Option<u8>, [Option<u8>; 3], Option<[u64; 2]>);

/// A screen's material group, and the picture in it.
struct Screen {
    picture: wgpu::TextureView,
    group: wgpu::BindGroup,
    live: Option<crate::colour_fns::Live>,
}

/// The most material groups kept before they are made again: each
/// object's change colours make their own group of a material that reads
/// them.
const MAX_GROUPS: usize = 4096;

/// A pipeline by its target formats and its kind: an object part's
/// (`None`: opaque, depth written) or a sky part's by its blend mode
/// ([`H3Objects::encode`]'s `sky`).
type Built = (wgpu::TextureFormat, wgpu::TextureFormat, Option<h3_tags::shader::BlendMode>, bool);

/// A device's resident Halo 3 object parts and the family pipeline they
/// draw with.
pub struct H3Objects {
    device: wgpu::Device,
    parts: HashMap<PartKey, Resident>,
    /// Parts with invalid geometry stay owned by this renderer even when
    /// upload fails. The frame leaves them out by name ([`Self::unsupported`]).
    unsupported: std::collections::HashSet<PartKey>,
    layouts: Layouts,
    /// The draw group (group 2): the palette, the probe and the atmosphere,
    /// at dynamic offsets ([`super::draw_slots`]).
    draw: wgpu::BindGroupLayout,
    /// The draw groups made, by ring buffer and palette class.
    slots: super::draw_slots::Groups,
    /// A draw's blob, built here and staged.
    blob: Vec<u8>,
    pipelines: HashMap<Built, wgpu::RenderPipeline>,
    module: Option<wgpu::ShaderModule>,
    defaults: Defaults,
    /// The SH layers a batch binds and never reads (the probe is the
    /// vertex stage's).
    unread: wgpu::TextureView,
    /// Each wrap sampler of `world::WRAP_CLAMPS`.
    wraps: Vec<wgpu::Sampler>,
    /// The material groups by shader tag and, for a material that reads
    /// them, the change colours' bits, for the level of `generation`.
    generation: u64,
    groups: HashMap<GroupKey, wgpu::BindGroup>,
    /// The groups' moving self-illumination colours, written each frame
    /// ([`H3Objects::encode`]).
    lives: Vec<crate::colour_fns::Live>,
    /// The groups of the screens that show the texture camera's picture,
    /// each with the picture it was made on: a target of another size is
    /// another texture.
    screens: HashMap<GroupKey, Screen>,
    /// Exported images the active BSP doesn't supply, and their GPU cache.
    textures: textures::Textures,
    maps: MapCache,
    /// The lights' resources while the device has none of its own.
    fallback: super::lights::Fallback,
}

impl H3Objects {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, data_root: Option<std::path::PathBuf>) -> Self {
        let draw = super::draw_slots::layout(device);
        let zero = [[0u16; 4]];
        Self {
            device: device.clone(),
            parts: HashMap::new(),
            unsupported: std::collections::HashSet::new(),
            layouts: Layouts::new(device),
            draw,
            slots: Default::default(),
            blob: Vec::new(),
            pipelines: HashMap::new(),
            module: None,
            defaults: Defaults::new(device, queue),
            unread: world::sh_texture(device, queue, 1, 1, [&zero; 4], "h3 object unread sh"),
            wraps: world::WRAP_CLAMPS.iter().map(|&c| device.create_sampler(&world::wrap_sampler(c))).collect(),
            generation: 0,
            groups: HashMap::new(),
            lives: Vec::new(),
            screens: HashMap::new(),
            textures: textures::Textures::new(data_root),
            maps: MapCache::new(),
            fallback: super::lights::Fallback::new(device),
        }
    }

    /// Whether these parts live on `device`.
    pub fn on(&self, device: &wgpu::Device) -> bool {
        self.device == *device
    }

    /// Uploads model `model`'s Halo 3 parts. Answers each part that did not
    /// upload, by name; those draw nothing.
    pub fn add_model(&mut self, queue: &wgpu::Queue, model: u32, parts: Vec<PartInput>) -> Vec<String> {
        let mut refused = Vec::new();
        let level = level();
        let pack = level.as_ref().and_then(|l| l.pack.as_deref());
        let texture_generation = level.as_ref().map_or(0, |l| l.generation);
        for p in parts {
            self.unsupported.insert((model, p.section, p.part));
            let what = || format!("model {model:#x} section {} part {}: halo 3 {:?}", p.section, p.part, p.look.tag);
            if p.indices.is_empty() || p.vertices.is_empty() {
                refused.push(format!("{}: no triangles", what()));
                continue;
            }
            if let Some(&bad) = p.indices.iter().find(|&&i| i as usize >= p.vertices.len()) {
                refused.push(format!("{}: index {bad} past its {} vertices", what(), p.vertices.len()));
                continue;
            }
            // Terrain on scenery uses the same UVs and layer weights as
            // structure terrain. Its SH rows come from the object's probe.
            self.textures.prepare(pack, &p.look.shader);
            let make = |label: &str, usage, bytes: &[u8]| {
                let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(label),
                    size: bytes.len().max(4) as u64,
                    usage: usage | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                queue.write_buffer(&buffer, 0, bytes);
                buffer
            };
            let part = Part {
                solar_layer: p.solar_layer != crate::sky_sun::Layer::Static,
                disc: if p.solar_layer == crate::sky_sun::Layer::Disc {
                    crate::sky_sun::Centre::of(&p.vertices, &p.indices)
                } else { None },
                vertices: make("h3 object vertices", wgpu::BufferUsages::VERTEX, bytemuck::cast_slice(&p.vertices)),
                indices: make("h3 object indices", wgpu::BufferUsages::INDEX, bytemuck::cast_slice(&p.indices)),
                index_count: p.indices.len() as u32,
                colour_sky: colour_sky(&p.look.shader, &p.vertices, &p.indices),
            };
            self.unsupported.remove(&(model, p.section, p.part));
            self.parts.insert((model, p.section, p.part), Resident { look: p.look, part, texture_generation });
        }
        refused
    }

    /// Drops model `model`'s parts (a reload or an edit).
    pub fn remove_model(&mut self, model: u32) {
        self.parts.retain(|&(m, _, _), _| m != model);
        self.unsupported.retain(|&(m, _, _)| m != model);
    }

    /// Whether the geometry for this Halo 3 part failed to upload.
    pub fn unsupported(&self, key: PartKey) -> bool {
        self.unsupported.contains(&key)
    }

    /// The look part `key` draws with, when resident.
    pub fn look(&self, key: PartKey) -> Option<&H3Look> {
        self.parts.get(&key).map(|r| &r.look)
    }

    /// How many parts are resident.
    pub fn len(&self) -> usize {
        self.parts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// The family's object pipeline over these formats: an object part's
    /// (`sky` `None`), or a sky part's drawn with blend mode `sky`
    /// ([`sky_states`]).
    fn pipeline(&mut self, color: wgpu::TextureFormat, depth: wgpu::TextureFormat, sky: Option<h3_tags::shader::BlendMode>, colour_sky: bool) -> wgpu::RenderPipeline {
        let key = (color, depth, sky, colour_sky);
        if let Some(p) = self.pipelines.get(&key) {
            return p.clone();
        }
        let device = &self.device;
        let module = self.module.get_or_insert_with(|| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("h3 objects"),
                source: wgpu::ShaderSource::Wgsl(source().into()),
            })
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("h3 object layout"),
            bind_group_layouts: &[Some(&self.layouts.frame), Some(&self.layouts.batch), Some(&self.draw)],
            immediate_size: 0,
        });
        let attributes = vertex_attributes();
        let (blend, depth_write) = match sky {
            Some(mode) => sky_states(mode),
            None => (None, true),
        };
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(if sky.is_some() { "h3 sky" } else { "h3 object" }),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module,
                entry_point: Some("vs_object"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<ObjectVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attributes,
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module,
                entry_point: Some(if colour_sky { "fs_sky_colour" } else { "fs_main" }),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: color, blend, write_mask: wgpu::ColorWrites::ALL })],
            }),
            // Two-sided and depth-written, as the family's world pipeline;
            // a blended sky part tests depth and writes none.
            primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: depth,
                depth_write_enabled: Some(depth_write),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        self.pipelines.insert(key, pipeline.clone());
        pipeline
    }

    /// The material group of `look` in `level` drawn for an object with
    /// `colours`: its maps from the level's pack and the sandbox's
    /// exported textures, lit by the vertex
    /// stage's probe. A material that reads no change colour shares one
    /// group whatever the object's. A self-illumination map whose frame
    /// the draw picks (`frame`, [`map_frame`]) reads that image of its
    /// bitmap ([`h3_tags::shader::frame_key`]), or image 0 when the pack
    /// lacks it. A colour function of an object function reads the draw's
    /// value of it (`inputs`, [`colour_inputs`]): one group each value.
    /// A screen shows `picture`, the texture camera's, or the bitmap it
    /// names without one.
    #[allow(clippy::too_many_arguments)]
    fn material(&mut self, queue: &wgpu::Queue, look: &H3Look, level: Option<&Level>, colours: &ChangeColours, frame: (Option<u32>, Option<u8>), inputs: [Option<u8>; 3], pair: Option<reflections::Pair>, picture: Option<&wgpu::TextureView>) -> wgpu::BindGroup {
        let generation = level.map_or(0, |l| l.generation);
        // The groups are made again with the level or past the cap; the
        // maps are the level's and stay ([`Level::maps`]).
        if generation != self.generation || self.groups.len() >= MAX_GROUPS {
            if generation != self.generation {
                self.maps = MapCache::new();
            }
            self.generation = generation;
            self.groups.clear();
            self.lives.clear();
            self.screens.clear();
        }
        let keys = pair.map(|p| p.keys);
        let key = (look.tag, world::reads_change_colours(&look.shader).then(|| colour_bits(colours)), frame.0, frame.1, inputs, keys);
        let picture = picture.filter(|_| look.shader.screens.contains(&true));
        let made = match picture {
            Some(picture) => self.screens.get(&key).filter(|s| s.picture == *picture).map(|s| &s.group),
            None => self.groups.get(&key),
        };
        if let Some(group) = made {
            return group.clone();
        }
        let pack = level.and_then(|l| l.pack.as_deref());
        let textures = &self.textures;
        let bc = world::takes_bc(&self.device);
        let mut image = |key: u64| world::texture_image(textures.get(pack, key)?, bc);
        let shader = framed(&look.shader, frame.0, |key| {
            look.shader.self_illum.as_ref().and_then(|s| s.maps[0]).is_some_and(|base| textures.frames(pack, base)(key))
        });
        let shader = metered(&shader, frame.1);
        let shader = if picture.is_some() { std::borrow::Cow::Owned(filmed(shader.into_owned())) } else { shader };
        // The structure cache records missing keys as well. A material
        // using an additional exported image needs its own cache.
        let local = pack.is_some_and(|p| shader.map_keys().all(|k| p.get(k).is_some()));
        let mut shared = level.filter(|_| local).map(|l| l.maps.lock().unwrap_or_else(|e| e.into_inner()));
        let maps = match shared.as_deref_mut() {
            Some(m) => {
                m.for_device(&self.device);
                m
            }
            None => &mut self.maps,
        };
        if let Some(picture) = picture {
            maps.lend(SCREEN_KEY, picture);
        }
        let (group, live, _, _) = world::batch_group(&self.device, queue, &self.layouts, &self.defaults, &shader, &self.unread, maps, &mut image, keys, |curves, bumps| {
            let mut u = object_uniform(&shader, curves, bumps, colours);
            if let (Some(pair), Some(row)) = (pair, shader.cook.and_then(|c| c.dynamic)) {
                // Standard objects share the terrain's unused environment rows.
                u[world::ENV + 4..world::ENV + 8].copy_from_slice(&row);
                u[world::ENV + 8..world::ENV + 10].copy_from_slice(&pair.curves.map(|c| c as u8 as f32));
                u[world::ENV + 10] = 1.0;
            }
            u
        });
        let live = live.map(|l| l.with_inputs(inputs, METER_STEPS));
        match picture {
            Some(picture) => {
                maps.take_back(SCREEN_KEY);
                self.screens.insert(key, Screen { picture: picture.clone(), group: group.clone(), live });
            }
            None => {
                self.lives.extend(live);
                self.groups.insert(key, group.clone());
            }
        }
        group
    }

    /// `draws` as commands on `color` and `depth` (of `formats`) under
    /// `view` and `camera`, in `level`: one render pass, the draws in the
    /// order given. A draw whose part is not resident is refused (logged
    /// once) and the rest draw. `sky`: the parts are a sky's
    /// ([`SkyStage`]): their depth clamped to the far plane, each drawn
    /// with its material's blend mode under its material's atmosphere,
    /// the opaque ones first. An object part draws under its material's
    /// atmosphere on a level that takes Halo 3's ([`atmosphere_of`]).
    #[allow(clippy::too_many_arguments)]
    pub fn encode(
        &mut self,
        queue: &wgpu::Queue,
        uploads: &gfx::ring::SubmissionUploads,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        formats: (wgpu::TextureFormat, wgpu::TextureFormat),
        view: &ViewInputs,
        camera: Camera,
        level: Option<&Level>,
        mut draws: Vec<&Draw>,
        sky: bool,
        window: Option<gfx::ScissorRect>,
        picture: Option<&wgpu::TextureView>,
    ) -> Encoded {
        let buffer = |device: &wgpu::Device, label: &str, usage: wgpu::BufferUsages, bytes: &[u8]| {
            super::draw_slots::buffer_made();
            let b = gfx::churn::create_buffer(device, &wgpu::BufferDescriptor {
                label: Some(label),
                size: (bytes.len() as u64).max(16),
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&b, 0, bytes);
            b
        };
        let view = if sky { sky_view(view) } else { *view };
        let view = &view;
        let horizon = sky.then(|| native_render::atmosphere::fog_colour([1.0; 3]));
        let frame = object_frame(view, horizon);
        let frame_buffer = buffer(&self.device, "h3 object frame", wgpu::BufferUsages::UNIFORM, bytemuck::cast_slice(&frame));
        let camera_buffer = buffer(&self.device, "h3 object camera", wgpu::BufferUsages::UNIFORM, bytemuck::cast_slice(&camera.bytes()));
        for live in self.lives.iter().chain(self.screens.values().filter_map(|s| s.live.as_ref())) {
            live.write(queue, camera.time);
        }
        let heading = heading_of(view);
        let eye = world::eye_of(view);
        let eye_buffer = buffer(&self.device, "h3 object eye", wgpu::BufferUsages::UNIFORM, bytemuck::cast_slice(&eye));
        // The view's lights, live when its world stage drew the cascades
        // (docs/games/h3/dynamic-lighting.md); a sky takes none. Both take
        // the day under Dynamic (`crate::day`).
        let published = native_render::local_shadows::published(&self.device);
        let live = !sky && native_render::sun_world::cascades_live();
        let listed = if sky { std::sync::Arc::default() } else { super::lights::for_level(level) };
        let direct = level.and_then(|l| l.bundle.as_deref()).and_then(|b| b.manifest.sky_sun).map(|sun| sun.colour);
        let mut lights = super::lights::bytes(&listed, [eye[0], eye[1], eye[2]], published.as_ref().map(|p| &*p.slots), live, crate::day::Day::now(sky), direct);
        lights.resize(super::lights::H3_LIGHTS as usize, 0);
        let lights_buffer = buffer(&self.device, "h3 object lights", wgpu::BufferUsages::STORAGE, &lights);
        let bound = super::lights::Bound::of(native_render::sun_world::registered(&self.device).as_ref(), published.as_ref(), &self.fallback);
        let mut entries = vec![
            wgpu::BindGroupEntry { binding: 0, resource: frame_buffer.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.wraps[world::wrap_index()]) },
            wgpu::BindGroupEntry { binding: 2, resource: camera_buffer.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 3, resource: eye_buffer.as_entire_binding() },
        ];
        entries.extend(bound.entries(&lights_buffer));
        super::draw_slots::group_made();
        let frame = gfx::churn::create_bind_group(&self.device, &wgpu::BindGroupDescriptor {
            label: Some("h3 object frame"),
            layout: &self.layouts.frame,
            entries: &entries,
        });
        // The opaque parts first, then the blended in the order given.
        draws.sort_by_key(|d| self.parts.get(&d.key).is_some_and(|r| r.look.shader.blend_mode.blended()));
        let mut recorded = Vec::with_capacity(draws.len());
        let align = super::draw_slots::alignment(&self.device.limits());
        let mut staged = 0usize;
        let pack = level.and_then(|l| l.pack.as_deref());
        let generation = level.map_or(0, |l| l.generation);
        let slot = crate::camera_atmosphere::slot();
        let setting = crate::camera_atmosphere::setting(slot);
        let fog = level.map_or(world::LevelFog::Halo2, |l| l.fog);
        let solar_motion = if sky {
            crate::sky_sun::motion([eye[0], eye[1], eye[2]], || {
                draws.iter().find_map(|d| self.parts.get(&d.key)?.part.disc?.world(&d.palette))
            })
        } else { None };
        for d in draws {
            let Some(resident) = self.parts.get_mut(&d.key) else {
                logging::warn_once!(target: "native_render", "halo 3 object part {:?} is not resident: it draws nothing", d.key);
                continue;
            };
            let motion = solar_motion.filter(|_| resident.part.solar_layer);
            if motion.is_some_and(|sun| !sun.visible) {
                continue;
            }
            // A model may have loaded against the previous BSP. Resolve
            // the new frame sequence before picking the compass heading.
            if resident.texture_generation != generation {
                self.textures.prepare(pack, &resident.look.shader);
                resident.texture_generation = generation;
            }
            let (look, part) = (resident.look.clone(), resident.part.clone());
            let frames_of = |base: u64| {
                let packed = self.textures.frames(pack, base);
                let mut n = 1;
                while n < textures::MAX_FRAMES && packed(h3_tags::shader::frame_key(base, n)) {
                    n += 1;
                }
                n
            };
            let picked = map_frame(&look.shader, &d.functions, heading, frames_of);
            let pair = if !sky && look.shader.cook.is_some_and(|c| c.dynamic.is_some()) {
                level.and_then(|l| reflections::select(&l.reflections, &d.palette))
            } else {
                None
            };
            let material = self.material(queue, &look, level, &d.change_colours, picked, colour_inputs(&look.shader, &d.functions), pair, picture);
            let atmosphere = part_atmosphere(&look.shader, sky, fog, slot, setting);
            let mut probe = d.probe;
            // The first three .w values hold dominant RGB. The fourth
            // travels with each draw and never contributes to SH.
            probe[3][3] = pair.map_or(0.0, |p| p.weight);
            let rotated = motion.map(|sun| sun.pose(&d.palette));
            let palette = rotated.as_deref().unwrap_or(&d.palette);
            let packed = super::draw_slots::pack(palette, &probe, &atmosphere, align, &mut self.blob);
            if packed.truncated {
                logging::warn_once!(target: "native_render", "halo 3 object part {:?}: a palette of {} rows is cut to {}", d.key, d.palette.len(), super::draw_slots::CLASS_ROWS[packed.class]);
            }
            let (ring, base) = uploads.stage_aligned(&self.device, queue, &self.blob, align as u64);
            staged += self.blob.len();
            let Some(offsets) = super::draw_slots::offsets(base, &packed) else {
                logging::warn_once!(target: "native_render", "halo 3 object part {:?}: its constants are past the upload ring's 4 GiB: it draws nothing", d.key);
                continue;
            };
            let group = self.slots.get(&self.device, &self.draw, &ring, packed.class);
            // A sky part draws by its blend mode, opaque or not; an object
            // part's blended material too (with no depth write, after the
            // stage's opaque parts), an opaque one as the objects do.
            let mode = look.shader.blend_mode;
            let pipeline = self.pipeline(formats.0, formats.1, (sky || mode.blended()).then_some(mode), sky && part.colour_sky);
            recorded.push(Recorded { material, group, offsets, part, pipeline });
        }
        let count = recorded.len();
        super::draw_slots::drawn(count, staged);
        let (color, depth) = (color.clone(), depth.clone());
        let stencil = formats.1.has_stencil_aspect();
        Encoded {
            draws: count,
            commands: Box::new(move |encoder: &mut wgpu::CommandEncoder| {
                if recorded.is_empty() {
                    return;
                }
                fn keep<V>() -> wgpu::Operations<V> {
                    wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }
                }
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("h3 objects"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &color, depth_slice: None, resolve_target: None, ops: keep() })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &depth,
                        depth_ops: Some(keep()),
                        stencil_ops: stencil.then(keep),
                    }),
                    timestamp_writes: gfx::timing::pass_stamps(if sky { "h3 sky" } else { "h3 objects" }).render(),
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                gfx::external::clip_to_window(&mut pass, window);
                pass.set_bind_group(0, &frame, &[]);
                for r in &recorded {
                    pass.set_pipeline(&r.pipeline);
                    pass.set_bind_group(1, &r.material, &[]);
                    pass.set_bind_group(2, &r.group, &r.offsets);
                    pass.set_vertex_buffer(0, r.part.vertices.slice(..));
                    pass.set_index_buffer(r.part.indices.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..r.part.index_count, 0, 0..1);
                }
            }),
        }
    }
}

/// The batch uniform of an object part: the world's ([`world::batch_uniform`])
/// with `params.y` 3: the vertex stage hands it the probe as a part lit per
/// vertex hands its texel, and the pixel lights it as `static_sh` does;
/// and the object's change colours ([`world::put_change_colours`]).
pub fn object_uniform(
    shader: &h3_tags::shader::Halo3Shader,
    curves: [[Curve; 2]; h3_tags::shader::LAYERS],
    bumps: [bool; h3_tags::shader::LAYERS],
    colours: &ChangeColours,
) -> [f32; world::BATCH_FLOATS] {
    let mut u = world::batch_uniform(shader, true, curves, bumps);
    u[5] = 3.0;
    if let Some(cook) = shader.cook {
        u[world::COOK..].copy_from_slice(cook.rows().as_flattened());
    }
    world::put_change_colours(&mut u, colours);
    u
}

/// `shader` with its self-illumination map read at image `frame` of its
/// bitmap ([`h3_tags::shader::frame_key`]) when `packed` has that image;
/// as it is for no frame, frame 0 or an image the pack lacks.
pub fn framed(shader: &h3_tags::shader::Halo3Shader, frame: Option<u32>, packed: impl Fn(u64) -> bool) -> std::borrow::Cow<'_, h3_tags::shader::Halo3Shader> {
    let Some(frame) = frame.filter(|&f| f > 0) else { return std::borrow::Cow::Borrowed(shader) };
    let Some(base) = shader.self_illum.as_ref().and_then(|s| s.maps[0]) else { return std::borrow::Cow::Borrowed(shader) };
    let key = h3_tags::shader::frame_key(base, frame);
    if !packed(key) {
        return std::borrow::Cow::Borrowed(shader);
    }
    let mut s = shader.clone();
    if let Some(illum) = s.self_illum.as_mut() {
        illum.maps[0] = Some(key);
    }
    std::borrow::Cow::Owned(s)
}

/// The key the texture camera's picture is lent to the map cache under while
/// a screen's group is made. No bitmap has it ([`h3_tags::shader::map_key`]
/// is a hash of a path, and it is never looked up in a pack).
const SCREEN_KEY: u64 = u64::MAX;

/// `shader` with the texture camera's picture in the maps that show it
/// ([`h3_tags::shader::Halo3Shader::screens`]).
fn filmed(mut shader: h3_tags::shader::Halo3Shader) -> h3_tags::shader::Halo3Shader {
    let [base, glow] = shader.screens;
    if let Some(layer) = shader.layers.first_mut().filter(|_| base) {
        layer.maps[h3_tags::shader::Map::Base as usize] = Some(SCREEN_KEY);
    }
    if let Some(illum) = shader.self_illum.as_mut().filter(|_| glow) {
        illum.maps[0] = Some(SCREEN_KEY);
    }
    shader
}

/// The change colours' bits, a material group's key.
fn colour_bits(colours: &ChangeColours) -> [u32; 12] {
    std::array::from_fn(|i| colours[i / 3][i % 3].to_bits())
}

/// Check once at upload. A mixed triangle needs the fragment's colour
/// test, and glass can replace the vertex lighting with the probe again.
fn colour_sky(s: &h3_tags::shader::Halo3Shader, vertices: &[ObjectVertex], indices: &[u32]) -> bool {
    use h3_tags::shader::{Albedo, Glow};
    s.family == Family::Standard
        && s.fresnel.is_none()
        && s.alpha_test.is_none()
        && s.parallax.is_none()
        && s.warp.is_none()
        && s.overlay.is_none()
        && s.self_illum.as_ref().is_none_or(|i| i.glow == Glow::Map && i.times_diffuse.is_none())
        && matches!(s.albedo, Albedo::Default | Albedo::ConstantColor | Albedo::DetailBlend
            | Albedo::TwoDetailOverlay | Albedo::TwoDetailBlackPoint | Albedo::ThreeDetailBlend)
        && indices.iter().all(|&i| vertices[i as usize].colour[3] > 0.5)
}

/// Object and sky stages share the world's material definitions.
pub fn source() -> String {
    format!("{}\n{}\n{}", world::source(Family::Standard), super::OBJECT, include_str!("sky_colour.wgsl"))
}

struct Recorded {
    material: wgpu::BindGroup,
    group: wgpu::BindGroup,
    /// The draw group's palette, probe and atmosphere offsets.
    offsets: [u32; 3],
    part: Part,
    pipeline: wgpu::RenderPipeline,
}

/// A sky part's colour blend and depth write for blend mode `mode`: the
/// world's blend ([`world::blend_state`]; a mode with no traced blend
/// draws opaque), depth written when opaque only.
pub fn sky_states(mode: h3_tags::shader::BlendMode) -> (Option<wgpu::BlendState>, bool) {
    (world::blend_state(mode).unwrap_or(None), !mode.blended())
}

/// The family's last view row is the fog colour. Only sky geometry
/// carries a horizon multiplier in RGB and the sky pass's W-depth cutoff
/// in alpha. Other draws keep the empty row from `family::frame_bytes`.
pub fn object_frame(view: &ViewInputs, horizon: Option<[f32; 3]>) -> [f32; native_render::family::FRAME_FLOATS] {
    let mut frame = native_render::family::frame_bytes(view);
    if let Some([r, g, b]) = horizon {
        frame[native_render::family::FRAME_FLOATS - 4..].copy_from_slice(&[r, g, b, native_render::sky_draw::SKY_DEPTH]);
    }
    frame
}

/// The view a sky's parts draw under: `view` with its W range clamped
/// (`ViewInputs::w_clip` clamp on), so a sky part past the far plane
/// draws at the far plane instead of clipping away, as Halo 2's sky draw
/// clamps its depth (`0x0004c690`, `D3DDCC_DEPTHCLAMP`).
pub fn sky_view(view: &ViewInputs) -> ViewInputs {
    let mut v = *view;
    let range = view.w_clip.map_or([0.0, view.z_scale], |(range, _)| range);
    v.w_clip = Some((range, true));
    v
}

// A character from a shared cast can carry a different map's table.
// Camera selection belongs to this view. Fixed settings, sky materials
// and explicit fog opt-outs retain their own authored behaviour.
fn part_atmosphere(
    shader: &h3_tags::shader::Halo3Shader,
    sky: bool,
    fog: world::LevelFog,
    slot: u8,
    setting: Option<h3_tags::shader::Atmosphere>,
) -> h3_tags::shader::Atmosphere {
    if !sky && fog == world::LevelFog::Halo3 && !shader.camera_atmospheres.is_empty()
        && let Some(a) = setting
    {
        return a;
    }
    atmosphere_at(shader, sky, fog, slot)
}

/// The atmosphere a part draws under: a sky part's, its material's
/// (`Halo3Shader::atmosphere`) whatever the level's fog, as Halo 2's
/// screen pass draws before the sky; an object part's as a level surface's
/// ([`world::surface_atmosphere`]): its material's on a level that takes
/// Halo 3's, none under Halo 2's authored fog, which fogs it instead.
pub fn atmosphere_of(shader: &h3_tags::shader::Halo3Shader, sky: bool, fog: world::LevelFog) -> h3_tags::shader::Atmosphere {
    let slot = crate::camera_atmosphere::slot();
    part_atmosphere(shader, sky, fog, slot, crate::camera_atmosphere::setting(slot))
}

/// [`atmosphere_of`] with the camera's cluster in atmosphere slot `slot`
/// ([`crate::camera_atmosphere`]): a material that follows the camera's
/// cluster draws under that slot's setting.
pub fn atmosphere_at(shader: &h3_tags::shader::Halo3Shader, sky: bool, fog: world::LevelFog, slot: u8) -> h3_tags::shader::Atmosphere {
    match shader.atmosphere_at(slot) {
        Some(a) if sky => a,
        _ => world::surface_atmosphere_at(shader, fog, slot),
    }
}

/// [`H3Objects::encode`]'s answer: how many draws it records, and the
/// commands that record them.
pub struct Encoded {
    pub draws: usize,
    pub commands: Box<dyn Fn(&mut wgpu::CommandEncoder) + Send>,
}

/// A device's Halo 3 object parts, shared by the load that uploads them
/// and the stages that draw them.
pub type Shared = Arc<Mutex<Option<H3Objects>>>;

/// The material clock keeps running on other games' BSPs. Their objects
/// must not inherit the exposure of the last Halo 3 world drawn.
fn object_camera(level: Option<&Level>, current: Option<Camera>) -> Camera {
    match level {
        Some(l) => current.unwrap_or_else(|| Camera::of(l.bundle.as_deref())),
        None => Camera { time: world::clock_seconds(), ..Camera::of(None) },
    }
}

/// A view's Halo 3 object draws, after the objects' opaque pass or the
/// first person's layer 3.
pub struct ObjectStage {
    objects: Shared,
    draws: Vec<Draw>,
    /// The `render.toggle` pass the draws belong to.
    pass: native_render::passes::Pass,
    aim: Option<first_person::Aim>,
    aux_depth: Option<frame_scene::AuxDepth>,
    aux_shown: Option<frame_scene::AuxDepth>,
    /// The texture camera's picture is there for the screens to show.
    is_filmed: bool,
}

impl ObjectStage {
    /// A stage shares one frame block. Parts with the auxiliary depth
    /// toggle need a separate block from parts that draw at world depth.
    pub fn new(objects: Shared, draws: Vec<Draw>, pass: native_render::passes::Pass, aux_depth: Option<frame_scene::AuxDepth>) -> Self {
        Self { objects, draws, pass, aim: None, aux_depth, aux_shown: None, is_filmed: false }
    }

    /// Aim in the active HUD's guest window, captured with this player's
    /// scene. Only the first-person auxiliary group uses the held lens.
    pub fn with_aim(mut self, y: f32, window: [i16; 4]) -> Self {
        self.aim = Some(first_person::Aim { y, window });
        self
    }

    /// The screens show the texture camera's picture, and not the bitmap
    /// each names for when no camera is on.
    pub fn filmed(mut self, is_filmed: bool) -> Self {
        self.is_filmed = is_filmed;
        self
    }

    /// The picture [`Stage::samples`] asked for.
    fn picture<'t>(&self, t: &'t ExternalAttachments) -> Option<&'t wgpu::TextureView> {
        t.sampled.first().filter(|_| self.is_filmed)?.as_ref().map(|level| &level.view)
    }

    fn draw_view(&self, view: &ViewInputs, projection_factor: f32) -> ViewInputs {
        let mut out = *view;
        if let Some(aux) = self.aux_shown.as_ref().or(self.aux_depth.as_ref()) {
            let mut drawn = native_render::object_program_gpu::aux_for_display(aux, view, projection_factor);
            if self.pass == native_render::passes::Pass::FirstPerson && !drawn.at_hand {
                if let Some(aim) = self.aim {
                    aim.project(view, &mut drawn.rows);
                }
            }
            out.constants[..4].copy_from_slice(&drawn.rows);
            out.w_clip = Some((drawn.clip, view.w_clip.is_some_and(|(_, clamp)| clamp)));
        }
        out
    }
}

impl Stage for ObjectStage {
    fn name(&self) -> &'static str {
        "h3 objects"
    }

    fn pass(&self) -> Option<native_render::passes::Pass> {
        Some(self.pass)
    }

    fn probe_objects(&self) -> bool {
        self.pass == native_render::passes::Pass::Objects
    }

    fn samples(&self) -> Vec<TargetRef> {
        self.is_filmed.then_some(TargetRef::Game(CAMERA_TARGET as u8)).into_iter().collect()
    }

    fn record_mirrored(&mut self, t: &ExternalAttachments, view: &ViewInputs) -> StageWork {
        self.record_objects(t, view, Some(ObjectCull::new(view)))
    }

    fn set_model_rows(&mut self, rows: &[frame_scene::Row]) {
        for draw in &mut self.draws {
            draw.bind_rows(rows);
        }
    }

    fn set_aux_depth(&mut self, swaps: &[(frame_scene::AuxDepth, frame_scene::AuxDepth)]) {
        self.aux_shown = self.aux_depth.and_then(|a| swaps.iter().find(|(sealed, _)| *sealed == a).map(|(_, drawn)| *drawn));
    }

    fn record(&mut self, t: &ExternalAttachments, view: &ViewInputs) -> StageWork {
        self.record_objects(t, view, None)
    }
}

impl ObjectStage {
    fn record_objects(&self, t: &ExternalAttachments, view: &ViewInputs, face: Option<ObjectCull>) -> StageWork {
        let nothing = || StageWork::Encoded(ExternalEncoded { ranges: 0, draws: 0, passes: 0, commands: Box::new(|_| {}) });
        if !native_render::passes::drawn(self.pass) || (face.is_some() && !self.probe_objects()) {
            return nothing();
        }
        // Filter the usual sort list before making GPU resources or
        // uploading palettes. Each entry borrows the displayed pose.
        let mut draws: Vec<_> = self.draws.iter().collect();
        if let Some(face) = face {
            draws.retain(|d| d.sphere.is_some_and(|s| face.visible(s)));
        }
        if draws.is_empty() {
            return nothing();
        }
        if native_render::program::drawing_multiview() {
            logging::warn_once!(target: "native_render", "halo 3 object parts are not drawn in a multiview pass yet");
            return nothing();
        }
        let mut guard = self.objects.lock().unwrap_or_else(|e| e.into_inner());
        let Some(objects) = guard.as_mut().filter(|o| o.on(&t.device)) else {
            logging::warn_once!(target: "native_render", "halo 3 object parts are not resident on this device: they draw nothing");
            return nothing();
        };
        let level = level();
        let camera = object_camera(level.as_deref(), world::current_camera());
        let view = self.draw_view(view, native_render::stage::drawing_projection_factor().unwrap_or(1.0));
        let encoded = objects.encode(&t.queue, &t.uploads, &t.color, &t.depth, (t.color_format, t.depth_format), &view, camera, level.as_deref(), draws, false, t.window, self.picture(t));
        StageWork::Encoded(ExternalEncoded {
            ranges: 0,
            draws: encoded.draws,
            passes: usize::from(encoded.draws > 0),
            commands: encoded.commands,
        })
    }
}

/// A view's Halo 3 sky parts (docs/games/h3/objects.md, "The sky"): the
/// parts of the selected sky's model whose material is a stored Halo 3
/// shader, drawn where Halo 2's sky draws (after the lights), each with
/// its blend mode, its depth clamped to the far plane, lit by its vertex
/// colour and under its material's atmosphere ([`H3Objects::encode`]).
pub struct SkyStage {
    pub objects: Shared,
    pub draws: Vec<Draw>,
}

impl Stage for SkyStage {
    fn name(&self) -> &'static str {
        "h3 sky"
    }

    fn pass(&self) -> Option<native_render::passes::Pass> {
        Some(native_render::passes::Pass::Sky)
    }

    fn mirrors(&self) -> bool {
        true
    }

    /// The sky is fixed in world space and its pipeline is double-sided.
    /// Use the reflected clip rows and eye with the ordinary sky depth
    /// test so the world already in the mirror occludes it.
    fn record_mirrored(&mut self, t: &ExternalAttachments, view: &ViewInputs) -> StageWork {
        self.record(t, view)
    }

    fn record(&mut self, t: &ExternalAttachments, view: &ViewInputs) -> StageWork {
        let nothing = || StageWork::Encoded(ExternalEncoded { ranges: 0, draws: 0, passes: 0, commands: Box::new(|_| {}) });
        if !native_render::passes::drawn(native_render::passes::Pass::Sky) || self.draws.is_empty() {
            return nothing();
        }
        if native_render::program::drawing_multiview() {
            logging::warn_once!(target: "native_render", "halo 3 sky parts are not drawn in a multiview pass yet");
            return nothing();
        }
        let mut guard = self.objects.lock().unwrap_or_else(|e| e.into_inner());
        let Some(objects) = guard.as_mut().filter(|o| o.on(&t.device)) else {
            logging::warn_once!(target: "native_render", "halo 3 sky parts are not resident on this device: they draw nothing");
            return nothing();
        };
        let level = level();
        let camera = object_camera(level.as_deref(), world::current_camera());
        let encoded = objects.encode(&t.queue, &t.uploads, &t.color, &t.depth, (t.color_format, t.depth_format), view, camera, level.as_deref(), self.draws.iter().collect(), true, t.window, None);
        StageWork::Encoded(ExternalEncoded {
            ranges: 0,
            draws: encoded.draws,
            passes: usize::from(encoded.draws > 0),
            commands: encoded.commands,
        })
    }
}

/// The same half-alpha test as `standard.wgsl` for object and structure
/// shadows. Each map wraps and filters at its own transformed coordinate.
/// A missing map reads white, so a lone multiply map is itself the mask
/// (docs/engine/native-render/lighting/native-shadows.md, "Cutout casters").
pub fn alpha_cutout(shader: &h3_tags::shader::Halo3Shader, pack: &Pack) -> Result<Option<native_render::sun_casters::Cutout>, String> {
    use native_render::sun_casters::{AlphaCompare, Cutout, CutoutAddress, CutoutMap};
    let Some(key) = shader.alpha_test else { return Ok(None) };
    let read = |key: Option<u64>, transform| -> Result<Option<CutoutMap>, String> {
        let Some(texture) = key.and_then(|key| pack.get(key)) else { return Ok(None) };
        let rgba = texture.rgba_levels().into_iter().next().ok_or("the alpha test map has no levels")?;
        Ok(Some(CutoutMap {
            width: texture.width,
            height: texture.height,
            alpha: rgba.chunks_exact(4).map(|p| p[3]).collect(),
            transform,
            address: [CutoutAddress::Repeat; 2],
            linear: true,
        }))
    };
    let map = read(key, shader.alpha_test_transform)?;
    let multiply = read(shader.alpha_multiply, shader.alpha_multiply_transform)?;
    let (map, multiply) = match (map, multiply) {
        (Some(map), multiply) => (map, multiply),
        (None, Some(map)) => (map, None),
        (None, None) => return Ok(None),
    };
    Ok(Some(Cutout {
        map,
        multiply,
        // alpha < 0.5 is discarded: a byte passes from 128 (127.5 / 255).
        compare: AlphaCompare::Greater,
        reference: 127,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_lights_stay_with_the_level_that_gathered_them() {
        use crate::lights::{Falloff, Light, for_view, offer};

        // No process-wide level or view mutations. Keep the old gather alive
        // across an unlit host map and a second install of the same BSP.
        let installed = |generation| Level {
            generation,
            reflections: Vec::new(),
            pack: None,
            bundle: None,
            own_probes: crate::probe::lit_floor(1.0),
            ours: None,
            fog: world::LevelFog::Halo2,
            maps: Arc::default(),
            lights: Default::default(),
        };
        let light = |handle| Light {
            handle,
            first_person_spot: false,
            position: [0.0; 3],
            forward: [0.0, 0.0, 1.0],
            colour: [1.0; 3],
            falloff: Falloff::sphere(1.0),
        };
        let old = installed(1);
        offer(&old, 0, vec![light(1)]);
        let retained = for_view(Some(&old), 0);
        assert!(for_view(None, 0).is_empty());

        let next = installed(2);
        assert!(for_view(Some(&next), 0).is_empty());
        offer(&next, 0, vec![light(2)]);
        offer(&next, 1, vec![light(3)]);
        offer(&old, 0, vec![light(4)]);
        assert_eq!(retained.as_slice(), &[light(1)]);
        assert_eq!(for_view(Some(&next), 0).as_slice(), &[light(2)]);
        assert_eq!(for_view(Some(&next), 1).as_slice(), &[light(3)]);
        offer(&next, 1, Vec::new());
        assert!(for_view(Some(&next), 1).is_empty());
        assert_eq!(for_view(Some(&next), 0).as_slice(), &[light(2)]);
    }

    #[test]
    fn objects_without_a_level_ignore_the_previous_world_exposure() {
        let camera = object_camera(None, Some(Camera { exposure: 64.0, alt_exposure: 12.0, time: -1.0 }));
        let neutral = Camera::of(None);
        assert_eq!((camera.exposure, camera.alt_exposure), (neutral.exposure, neutral.alt_exposure));
        assert!(camera.time >= 0.0);
    }

    #[test]
    fn first_person_parts_follow_the_displayed_aux_depth_and_leave_body_depth_alone() {
        use native_render::passes::Pass;
        let mut view = ViewInputs {
            constants: [[0.0; 4]; native_render::program::VIEW_CONSTANTS],
            guest_size: (640, 480),
            size: (960, 540),
            z_scale: 1024.0,
            eye_view: false,
            w_clip: Some(([2.0, 900.0], true)),
        };
        let rows = [[2., 0., 0., 0.], [0., 3., 0., 0.], [0., 0., 1., 0.], [0., 0., 1., 0.]];
        view.constants[..4].copy_from_slice(&rows);
        view.constants[7] = [1., 2., 3., 1.];
        let sealed = frame_scene::AuxDepth {
            at_hand: false,
            scale: 0.25,
            rows: rows.map(|r| r.map(|v| v * 0.25)),
            clip: [0.5, 900.0],
            rest_rows: rows,
            rest_clip: [2.0, 900.0],
        };
        let stage = |aux| ObjectStage::new(Shared::default(), Vec::new(), Pass::FirstPerson, aux);
        let mut arms = stage(Some(sealed));
        let mut body = stage(None);
        let mut blended = sealed;
        blended.rows[0][3] = 0.125;
        let swaps = [(sealed, blended)];
        body.set_aux_depth(&swaps);
        arms.set_aux_depth(&swaps);
        assert_eq!(body.draw_view(&view, 0.75), view);
        let drawn = arms.draw_view(&view, 0.75);
        assert_eq!(drawn.constants[0], blended.rows[0].map(|x| x * 0.75));
        assert_eq!(drawn.constants[1..4], blended.rows[1..]);
        assert_eq!(drawn.constants[4..], view.constants[4..]);
        assert_eq!(drawn.w_clip, Some((sealed.clip, true)));
        arms.set_aux_depth(&[]);
        assert_eq!(arms.draw_view(&view, 1.0).constants[..4], sealed.rows);

        let hand = stage(Some(frame_scene::AuxDepth { at_hand: true, ..blended }));
        let eye = hand.draw_view(&ViewInputs { eye_view: true, ..view }, 0.75);
        assert_eq!(eye.constants[..4], sealed.rows, "the tracked hand uses the eye's own lens");
    }

    fn draw(palette: Vec<[f32; 4]>, scene_rows: Option<std::ops::Range<u32>>) -> Draw {
        Draw {
            key: (1, 0, 0),
            sphere: None,
            palette,
            probe: [[0.0; 4]; 4],
            change_colours: [[0.0; 3]; 4],
            functions: Default::default(),
            scene_rows,
        }
    }

    #[test]
    fn only_world_objects_opt_in_to_probe_faces_and_leave_mirrors_alone() {
        use native_render::passes::Pass;
        for pass in [Pass::Objects, Pass::FirstPerson, Pass::TransparentObjects] {
            let stage = ObjectStage::new(Shared::default(), Vec::new(), pass, None);
            assert_eq!(stage.probe_objects(), pass == Pass::Objects);
            assert!(!stage.mirrors());
        }
    }

    /// A display frame's blended rows reach a scene part's palette at the
    /// draw; a draw with no scene rows, or rows of another length, keeps
    /// its own.
    #[test]
    fn a_scene_part_takes_the_displayed_rows_at_its_draw() {
        let scene: Vec<[f32; 4]> = (0..6).map(|i| [i as f32; 4]).collect();
        let mut part = draw(vec![[9.0; 4]; 3], Some(3..6));
        part.bind_rows(&scene);
        assert_eq!(part.palette, scene[3..6]);
        let mut own = draw(vec![[9.0; 4]; 3], None);
        own.bind_rows(&scene);
        assert_eq!(own.palette, vec![[9.0; 4]; 3]);
        let mut resized = draw(vec![[9.0; 4]; 2], Some(3..6));
        resized.bind_rows(&scene);
        assert_eq!(resized.palette, vec![[9.0; 4]; 2]);
        let mut past_the_end = draw(vec![[9.0; 4]; 3], Some(4..7));
        past_the_end.bind_rows(&scene);
        assert_eq!(past_the_end.palette, vec![[9.0; 4]; 3]);
    }

    /// The object caster reads `alpha_test=simple`'s map: its alpha bytes,
    /// the option's transform and the half-alpha reference. A multiply
    /// map has its own transform, and a missing map reads white.
    #[test]
    fn a_halo3_alpha_test_gives_the_caster_its_cutout() {
        use level_packs::texture_pack::{Format, Texture};
        let pack = Pack {
            structure_checksum: 0,
            textures: vec![Texture {
                key: 7,
                width: 2,
                height: 1,
                format: Format::Rgba8,
                curve: Curve::Linear,
                levels: vec![vec![9, 9, 9, 255, 9, 9, 9, 10]],
            }],
        };
        let tested = h3_tags::shader::Halo3Shader { alpha_test: Some(Some(7)), alpha_test_transform: [2.0, 3.0, 0.5, 0.25], ..Default::default() };
        let cut = alpha_cutout(&tested, &pack).unwrap().unwrap();
        assert_eq!((cut.map.width, cut.map.height), (2, 1));
        assert_eq!(cut.map.alpha, vec![255, 10]);
        assert_eq!(cut.map.transform, [2.0, 3.0, 0.5, 0.25]);
        assert!(cut.multiply.is_none());
        assert!(cut.compare.passes(128, cut.reference) && !cut.compare.passes(127, cut.reference));
        assert_eq!(alpha_cutout(&Default::default(), &pack), Ok(None), "no test casts solid");
        let lacking = h3_tags::shader::Halo3Shader { alpha_test: Some(Some(8)), ..Default::default() };
        assert_eq!(alpha_cutout(&lacking, &pack), Ok(None), "a map the pack lacks reads white");
        let no_map = h3_tags::shader::Halo3Shader { alpha_test: Some(None), ..Default::default() };
        assert_eq!(alpha_cutout(&no_map, &pack), Ok(None));
        let mut multiply = h3_tags::shader::Halo3Shader {
            alpha_multiply: Some(7),
            alpha_multiply_transform: [1.0, 1.0, -0.125, 0.0],
            ..tested
        };
        let product = alpha_cutout(&multiply, &pack).unwrap().unwrap();
        assert_eq!(product.map, cut.map);
        assert!(product.covers([0.375, 0.5]));
        assert!(!product.covers([0.875, 0.5]), "the second map opens a hole in the first");
        multiply.alpha_test = Some(None);
        let only_second = alpha_cutout(&multiply, &pack).unwrap().unwrap();
        assert_eq!(Some(only_second.map), product.multiply);
        assert!(only_second.multiply.is_none());
        multiply.alpha_test = Some(Some(7));
        multiply.alpha_multiply = Some(8);
        assert_eq!(alpha_cutout(&multiply, &pack).unwrap().unwrap(), cut);
    }

    /// A Halo 1 or Halo 2 object on a Halo 3 level reads the probe of the
    /// bundle the level shows, through the one seam
    /// (`engine::render::level_light`, [`crate::object_light::ProbeLight`]):
    /// Retail the level's own, Dynamic ours, the own while ours
    /// is not baked. The record it draws with is lit either way.
    #[test]
    fn an_object_on_a_halo3_level_is_lit_by_the_bundle_the_level_shows() {
        use crate::bundles::Pick;
        use crate::object_light::of_probe;
        let level = |ours: Option<Probes>| Level {
            generation: 0,
            reflections: Vec::new(),
            pack: None,
            bundle: None,
            own_probes: crate::probe::lit_floor(1.0),
            ours: ours.map(|p| {
                let manifest = level_packs::lightmap_bundle::Manifest::new("guardian", 0, 0, 0, content_hash::Sha256::of(b"ours"), "standard", 1, Vec::new());
                (Arc::new(Bundle { manifest, pages: Vec::new(), sh_pages: Vec::new(), streams: Vec::new() }), p)
            }),
            fog: world::LevelFog::Halo2,
            maps: Arc::default(),
            lights: Default::default(),
        };
        let at = [0.2, 0.3, 1.0];
        let both = level(Some(crate::probe::lit_floor(3.0)));
        assert_eq!(both.probes_of(Pick::Own).at(at)[0][0], 1.0);
        assert!((both.probes_of(Pick::Ours).at(at)[0][0] - 3.0).abs() < 1e-5);
        let own_only = level(None);
        assert_eq!(own_only.probes_of(Pick::Ours).at(at)[0][0], 1.0, "ours not baked: the level's own");
        for pick in [Pick::Own, Pick::Ours] {
            let light = of_probe(&both.probes_of(pick).at(at), 1.0);
            assert!(light.ambient.iter().all(|&a| a > 0.0), "{pick:?}: {light:?}");
        }
        let dim = of_probe(&both.probes_of(Pick::Own).at(at), 1.0).ambient[0];
        let bright = of_probe(&both.probes_of(Pick::Ours).at(at), 1.0).ambient[0];
        assert!(bright > dim, "ours is the brighter bake here: {bright} vs {dim}");
    }

    /// A sky's parts draw under their material's atmosphere whatever the
    /// level's fog; an object's only on a level that takes Halo 3's (Halo
    /// 2's authored fog is theirs otherwise); a part whose material has
    /// none draws none.
    #[test]
    fn a_sky_part_draws_its_atmosphere_and_an_object_part_only_under_halo_3_s() {
        use world::LevelFog::{Halo2, Halo3};
        let a: h3_tags::shader::Atmosphere = std::array::from_fn(|k| [k as f32; 4]);
        let s = h3_tags::shader::Halo3Shader { atmosphere: Some(a), ..Default::default() };
        assert_eq!(atmosphere_of(&s, true, Halo2), a);
        assert_eq!(atmosphere_of(&s, true, Halo3), a);
        assert_eq!(atmosphere_of(&s, false, Halo2), h3_tags::shader::ATMOSPHERE_OFF);
        assert_eq!(atmosphere_of(&s, false, Halo3), a);
        let none = h3_tags::shader::Halo3Shader::default();
        for (sky, fog) in [(true, Halo2), (false, Halo3)] {
            assert_eq!(atmosphere_of(&none, sky, fog), h3_tags::shader::ATMOSPHERE_OFF);
        }
    }

    #[test]
    fn mixed_objects_use_the_scene_table_without_overriding_custom_or_unfogged_parts() {
        use h3_tags::shader::{ATMOSPHERE_OFF, Halo3Shader};
        use world::LevelFog::{Halo2, Halo3};
        let source = [[1.0; 4]; 7];
        let scene = [[2.0; 4]; 7];
        let mut shader = Halo3Shader { atmosphere: Some(source), camera_atmospheres: vec![source], ..Default::default() };
        assert_eq!(part_atmosphere(&shader, false, Halo3, 2, Some(scene)), scene);
        assert_eq!(part_atmosphere(&shader, false, Halo2, 2, Some(scene)), ATMOSPHERE_OFF);
        assert_eq!(part_atmosphere(&shader, true, Halo3, 2, Some(scene)), source);
        assert_eq!(part_atmosphere(&shader, false, Halo3, 2, None), source);
        shader.camera_atmospheres.clear();
        assert_eq!(part_atmosphere(&shader, false, Halo3, 2, Some(scene)), source);
        shader.atmosphere = None;
        assert_eq!(part_atmosphere(&shader, false, Halo3, 2, Some(scene)), ATMOSPHERE_OFF);
    }

    /// A material that follows the camera's cluster draws under its
    /// cluster's slot, a sky part and an object part on a Halo 3 level
    /// alike; the other levels draw none.
    #[test]
    fn a_camera_selecting_part_draws_under_its_clusters_slot() {
        use world::LevelFog::{Halo2, Halo3};
        let slot = |v: f32| -> h3_tags::shader::Atmosphere { std::array::from_fn(|k| [v + k as f32; 4]) };
        let s = h3_tags::shader::Halo3Shader { atmosphere: Some(slot(1.0)), camera_atmospheres: vec![slot(1.0), slot(10.0)], ..Default::default() };
        for sky in [true, false] {
            assert_eq!(atmosphere_at(&s, sky, Halo3, 0), slot(1.0));
            assert_eq!(atmosphere_at(&s, sky, Halo3, 1), slot(10.0));
            assert_eq!(atmosphere_at(&s, sky, Halo3, 7), slot(1.0), "past the table: slot 0");
        }
        assert_eq!(atmosphere_at(&s, true, Halo2, 1), slot(10.0), "a sky part draws it whatever the fog");
        assert_eq!(atmosphere_at(&s, false, Halo2, 1), h3_tags::shader::ATMOSPHERE_OFF, "Halo 2's fog fogs an object part");
    }

    #[test]
    fn the_reflected_sky_uses_the_mirrored_eye_and_preserves_world_depth() {
        use native_render::frame_graph::mirror;
        let stage = SkyStage { objects: Arc::new(Mutex::new(None)), draws: Vec::new() };
        assert!(stage.draws_sky() && stage.mirrors());
        let mut view = ViewInputs { constants: [[0.0; 4]; native_render::program::VIEW_CONSTANTS], guest_size: (640, 480), size: (640, 480), z_scale: 1024.0, eye_view: false, w_clip: None };
        view.constants[1] = [0.0, 0.0, 1.0, -5.0];
        view.constants[3] = [1.0, 0.0, 0.0, 0.0];
        view.constants[7] = [0.0, 0.0, 5.0, 1.0];
        let reflected = mirror::inputs(&view, &mirror::reflected(&view.constants, 2.0), 2.0, None);
        let sky = sky_view(&reflected);
        assert_eq!(world::eye_of(&sky), [0.0, 0.0, -1.0, 1.0]);
        assert_eq!(sky.constants[1], [0.0, 0.0, -1.0, -1.0]);
        let frame = object_frame(&sky, Some([1.0; 3]));
        assert_eq!(frame[30], 2.0, "sky clamps beyond the far plane");
        assert_eq!(&frame[32..36], &native_render::family::frame_bytes(&reflected)[32..36], "the world's W depth still occludes the sky");
    }

    /// A sky part's depth is clamped to the far plane, its range kept; an
    /// opaque sky part writes depth, a blended one does not.
    #[test]
    fn a_sky_part_is_depth_clamped_and_blends_by_its_mode() {
        let view = ViewInputs { constants: [[0.0; 4]; native_render::program::VIEW_CONSTANTS], guest_size: (640, 480), size: (640, 480), z_scale: 1024.0, eye_view: false, w_clip: Some(([0.0, 900.0], false)) };
        assert_eq!(sky_view(&view).w_clip, Some(([0.0, 900.0], true)));
        assert_eq!(sky_view(&ViewInputs { w_clip: None, ..view }).w_clip, Some(([0.0, 1024.0], true)));
        let ordinary = native_render::family::frame_bytes(&view);
        assert_eq!(object_frame(&view, None), ordinary);
        let sky = object_frame(&sky_view(&view), Some([0.6, 0.3, 0.2]));
        assert_eq!(&sky[44..], &[0.6, 0.3, 0.2, native_render::sky_draw::SKY_DEPTH]);
        assert_eq!(&sky[32..36], &ordinary[32..36], "the real W range still occludes the sun");
        assert_eq!(sky_states(h3_tags::shader::BlendMode::OPAQUE), (None, true));
        let (blend, write) = sky_states(h3_tags::shader::BlendMode(3));
        assert!(blend.is_some() && !write, "alpha_blend");
    }

    /// A section's colour stream (stream type `0x2e`, one `D3DCOLOR`)
    /// reaches the vertex as its colour; a section without one leaves it
    /// 0, alpha 0.
    #[test]
    fn a_colour_stream_lights_the_vertex() {
        use object_streams::{Attribute, StreamElement};
        let position = vec![StreamElement::Attribute { semantic: 0, format: Attribute::Float(3) }];
        let colour = vec![StreamElement::Attribute { semantic: object_streams::VERTEX_COLOUR as u8, format: Attribute::Colour }];
        let p: Vec<u8> = [1.0f32, 2.0, 3.0].iter().flat_map(|x| x.to_le_bytes()).collect();
        // D3DCOLOR bytes B, G, R, A.
        let c = [0u8, 128, 255, 255];
        let rows = [[1.0, 1.0, 1.0, 0.0], [0.0; 4], [1.0, 1.0, 0.0, 0.0]];
        let with = vertices(&[Some(StreamData { bytes: &p, stride: 12 }), Some(StreamData { bytes: &c, stride: 4 })], &[position.clone(), colour], 1, &rows).unwrap();
        assert_eq!(with[0].colour, [1.0, 128.0 / 255.0, 0.0, 1.0]);
        let without = vertices(&[Some(StreamData { bytes: &p, stride: 12 })], &[position], 1, &rows).unwrap();
        assert_eq!(without[0].colour, [0.0; 4]);
    }

    #[test]
    fn one_stored_weight_is_the_first_node_s_and_four_sum_to_one() {
        assert_eq!(weights(Attribute::Float(1), [0.25, 0.0, 0.0, 1.0]), [0.25, 0.75, 0.0, 0.0]);
        let w = weights(Attribute::PByte(4), [100.0 / 255.0, 100.0 / 255.0, 50.0 / 255.0, 6.0 / 255.0]);
        assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-6);
        assert!((w[0] - 100.0 / 256.0).abs() < 1e-6);
    }

    #[test]
    fn byte_node_indices_are_stored_over_255() {
        assert_eq!(index(Attribute::PByte(4), 7.0 / 255.0), 7);
        assert_eq!(index(Attribute::Short(2), 7.0), 7);
    }

    #[test]
    fn a_frame_about_a_normal_is_orthonormal() {
        for n in [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 0.6, 0.8]] {
            let (t, b) = frame_about(n);
            let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
            assert!(dot(t, n).abs() < 1e-6 && dot(b, n).abs() < 1e-6 && dot(t, b).abs() < 1e-6);
            assert!((dot(t, t) - 1.0).abs() < 1e-5 && (dot(b, b) - 1.0).abs() < 1e-5);
        }
    }

    #[test]
    fn model_decals_use_the_shared_decal_pass_without_distance_fade() {
        use h3_tags::shader::{Albedo, Halo3Shader, LAYERS};
        let decal = Halo3Shader {
            family: Family::Decal,
            albedo: Albedo::DecalChangeColor,
            ..Default::default()
        };
        let u = object_uniform(&decal, [[Curve::Gamma2; 2]; LAYERS], [false; LAYERS], &crate::reference::WHITE_CHANGE_COLOURS);
        assert_eq!(&u[world::DECAL..world::DECAL + 3], &[1.0, f32::MAX, f32::MAX]);
        assert!(world::reads_change_colours(&decal));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn terrain_object_keeps_the_blend_map_and_reads_its_probe() {
        use h3_tags::shader::{Halo3Shader, Layer, LAYERS};
        let shader = Halo3Shader {
            family: Family::Terrain,
            blend: Some(11),
            layers: vec![Layer::default(), Layer::default()],
            ..Default::default()
        };
        let u = object_uniform(&shader, [[Curve::Linear; 2]; LAYERS], [false; LAYERS], &crate::reference::WHITE_CHANGE_COLOURS);
        assert_eq!(&u[5..8], &[3.0, 1.0, 3.0], "object SH, terrain, two layers");
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let mut objects = H3Objects::new(&ctx.device, &ctx.queue, None);
        let part = PartInput {
            solar_layer: crate::sky_sun::Layer::Static,
            section: 0,
            part: 0,
            look: H3Look { tag: map::TagId(42), shader },
            vertices: vec![ObjectVertex::default(); 3],
            indices: vec![0, 1, 2],
        };
        assert!(objects.add_model(&ctx.queue, 1, vec![part]).is_empty());
        assert_eq!(objects.look((1, 0, 0)).unwrap().shader.blend, Some(11));
        assert!(!objects.unsupported((1, 0, 0)));
    }

    #[test]
    fn an_object_batch_lights_its_vertex_stage_probe() {
        let s = h3_tags::shader::Halo3Shader::default();
        let u = object_uniform(&s, [[Curve::Gamma2; 2]; h3_tags::shader::LAYERS], [false; h3_tags::shader::LAYERS], &super::super::reference::WHITE_CHANGE_COLOURS);
        assert_eq!(u[5], 3.0);
    }

    /// The object's change colours fill the block's `change_colors`, alpha
    /// 1; a material that reads them keys its group by them, one that does
    /// not shares one group.
    #[test]
    fn an_object_batch_carries_its_change_colours() {
        use h3_tags::shader::{Albedo, Halo3Shader, SelfIllum};
        let colours = [[0.1, 0.2, 0.3], [0.4, 0.5, 0.6], [0.7, 0.8, 0.9], [1.0, 0.5, 0.25]];
        let cc = Halo3Shader { albedo: Albedo::TwoChangeColor, ..Default::default() };
        let u = object_uniform(&cc, [[Curve::Gamma2; 2]; h3_tags::shader::LAYERS], [false; h3_tags::shader::LAYERS], &colours);
        // Halo 2's gamma-2 colours, squared to this family's linear.
        let square = |c: [f32; 3]| c.map(|x| x * x);
        let [a, b, d] = [square(colours[0]), square(colours[1]), square(colours[3])];
        assert_eq!(&u[world::CHANGE_COLOURS..world::CHANGE_COLOURS + 8], &[a[0], a[1], a[2], 1.0, b[0], b[1], b[2], 1.0]);
        assert_eq!(&u[world::CHANGE_COLOURS + 12..world::CHANGE_COLOURS + 16], &[d[0], d[1], d[2], 1.0]);
        assert!(world::reads_change_colours(&cc));
        assert!(world::reads_change_colours(&Halo3Shader { albedo: Albedo::FourChangeColor, ..Default::default() }));
        assert!(world::reads_change_colours(&Halo3Shader { albedo: Albedo::DecalChangeColor, ..Default::default() }));
        assert!(!world::reads_change_colours(&Halo3Shader { albedo: Albedo::DecalFullyModulated, ..Default::default() }));
        let glow = SelfIllum { times_diffuse: Some(0.0), ..Default::default() };
        assert!(world::reads_change_colours(&Halo3Shader { self_illum: Some(glow), ..Default::default() }));
        assert!(!world::reads_change_colours(&Halo3Shader { self_illum: Some(SelfIllum::default()), ..Default::default() }));
        assert_ne!(colour_bits(&colours), colour_bits(&super::super::reference::WHITE_CHANGE_COLOURS));
    }

    /// A screen's maps are the camera's picture while it is on, and its stage
    /// asks for that target then alone.
    #[test]
    fn a_screen_shows_the_texture_camera_s_picture_while_it_is_on() {
        use h3_tags::shader::{Halo3Shader, Layer, SelfIllum};
        let screen = |screens| filmed(Halo3Shader {
            layers: vec![Layer { maps: [Some(1), Some(2), None], ..Default::default() }],
            self_illum: Some(SelfIllum { maps: [Some(3), Some(4)], ..Default::default() }),
            screens,
            ..Default::default()
        });
        let maps = |s: Halo3Shader| (s.layers[0].maps, s.self_illum.unwrap().maps);
        assert_eq!(maps(screen([false, false])), ([Some(1), Some(2), None], [Some(3), Some(4)]));
        assert_eq!(maps(screen([true, false])), ([Some(SCREEN_KEY), Some(2), None], [Some(3), Some(4)]));
        assert_eq!(maps(screen([false, true])), ([Some(1), Some(2), None], [Some(SCREEN_KEY), Some(4)]));
        let stage = |on| ObjectStage::new(Shared::default(), Vec::new(), native_render::passes::Pass::Objects, None).filmed(on);
        assert_eq!(stage(true).samples(), [TargetRef::Game(0x12)]);
        assert!(stage(false).samples().is_empty());
    }

    /// The assault rifle's counter: a self-illumination map with a frame
    /// input reads the image of the digit its weapon's rounds give, when
    /// the pack holds it; a map with none, an object with no magazine or
    /// a frame the pack lacks reads image 0.
    #[test]
    fn a_framed_map_reads_the_digit_of_the_rounds() {
        use h3_tags::shader::{FrameInput, Halo3Shader, SelfIllum, frame_key};
        let ones = Halo3Shader { self_illum: Some(SelfIllum { maps: [Some(77), None], frame: Some(FrameInput::AmmunitionOnes), ..Default::default() }), ..Default::default() };
        let tens = Halo3Shader { self_illum: Some(SelfIllum { maps: [Some(77), None], frame: Some(FrameInput::AmmunitionTens), ..Default::default() }), ..Default::default() };
        use frame_scene::{FunctionValues, object::{HEAT, PRIMARY_AMMUNITION, PRIMARY_AMMUNITION_ONES, PRIMARY_AMMUNITION_TENS}};
        // Halo 2's values for a weapon with 32 rounds, heat 1/4 and a half magazine.
        let weapon = |rounds: i32| {
            let mut f = FunctionValues::default();
            for (name, v) in [(PRIMARY_AMMUNITION_ONES, (rounds % 10) as f32 * 0.1), (PRIMARY_AMMUNITION_TENS, (rounds / 10 % 10) as f32 * 0.1), (HEAT, 0.25), (PRIMARY_AMMUNITION, 0.5)] {
                f.insert(name, v);
            }
            f
        };
        let none = FunctionValues::default();
        let pick = |s: &Halo3Shader, w: &FunctionValues, heading: Option<f32>, n: u32| map_frame(s, w, heading, |_| n);
        assert_eq!((pick(&ones, &weapon(32), None, 1).0, pick(&tens, &weapon(32), None, 1).0), (Some(2), Some(3)));
        assert_eq!(pick(&ones, &none, None, 1), (None, None), "no weapon values");
        let plain = Halo3Shader { self_illum: Some(SelfIllum { maps: [Some(77), None], ..Default::default() }), ..Default::default() };
        assert_eq!(pick(&plain, &weapon(32), None, 1), (None, None), "no frame input");
        // The compass: the heading's share of the bitmap's images.
        let compass = Halo3Shader { self_illum: Some(SelfIllum { maps: [Some(77), None], frame: Some(FrameInput::Compass), ..Default::default() }), ..Default::default() };
        assert_eq!(pick(&compass, &none, Some(0.0), 8), (Some(0), None));
        assert_eq!(pick(&compass, &none, Some(0.3), 8), (Some(2), None));
        assert_eq!(pick(&compass, &none, Some(0.999), 8), (Some(7), None));
        assert_eq!(pick(&compass, &none, Some(0.3), 1), (None, None), "one image");
        assert_eq!(pick(&compass, &none, None, 8), (None, None), "no heading");
        // A meter: heat or ammunition in steps, the shader's first value set.
        use h3_tags::shader::Glow;
        let gauge = |input| Halo3Shader { self_illum: Some(SelfIllum { maps: [Some(77), None], frame: Some(input), glow: Glow::Meter, ..Default::default() }), ..Default::default() };
        assert_eq!(pick(&gauge(FrameInput::Heat), &weapon(1), None, 1), (None, Some(8)));
        assert_eq!(pick(&gauge(FrameInput::Ammo), &weapon(1), None, 1), (None, Some(16)));
        assert_eq!(pick(&gauge(FrameInput::Ammo), &none, None, 1), (None, None), "no weapon");
        let ammo_gauge = gauge(FrameInput::Ammo);
        let set = metered(&ammo_gauge, Some(8));
        assert_eq!(set.self_illum.as_ref().unwrap().scalars[0], 0.25);
        assert!(matches!(metered(&plain, Some(8)), std::borrow::Cow::Borrowed(_)), "only a meter takes a value");
        let all = |_: u64| true;
        let read = |s: &Halo3Shader, f: Option<u32>, packed: &dyn Fn(u64) -> bool| framed(s, f, packed).self_illum.as_ref().unwrap().maps[0];
        assert_eq!(read(&ones, Some(2), &all), Some(frame_key(77, 2)));
        assert_eq!(read(&ones, Some(0), &all), Some(77));
        assert_eq!(read(&ones, None, &all), Some(77));
        assert_eq!(read(&ones, Some(2), &|_: u64| false), Some(77), "an image the pack lacks reads image 0");
    }

    /// A colour function of the object's vitality reads the draw's body or
    /// shield value in steps; one with no value, or of the clock, reads none.
    #[test]
    fn a_colour_follows_the_objects_vitality() {
        use frame_scene::{FunctionValues, object::{BODY_VITALITY, HEAT, SHIELD_VITALITY}};
        use h3_tags::shader::{ColourFn, FrameInput, Halo3Shader, SelfIllum};
        let follows = |input: FrameInput| Some(ColourFn { count: 2, input: input as u8, to: 1.0, piece_count: 1, pieces: [[f32::MAX, 1.0, 0.0], [0.0; 3], [0.0; 3]], ..Default::default() });
        let shader = Halo3Shader {
            self_illum: Some(SelfIllum::default()),
            colour_fns: [follows(FrameInput::ShieldVitality), follows(FrameInput::BodyVitality), Some(ColourFn { count: 2, ..Default::default() })],
            ..Default::default()
        };
        let mut f = FunctionValues::default();
        f.insert(SHIELD_VITALITY, 0.5);
        f.insert(BODY_VITALITY, 1.0);
        f.insert(HEAT, 0.25);
        assert_eq!(colour_inputs(&shader, &f), [Some(16), Some(32), None], "shield, body, the clock");
        assert_eq!(colour_inputs(&shader, &FunctionValues::default()), [None, None, None], "an object with none reads 0");
        // A vitality is no frame input: a map frame follows none.
        let framed = Halo3Shader { self_illum: Some(SelfIllum { frame: Some(FrameInput::ShieldVitality), ..Default::default() }), ..Default::default() };
        assert_eq!(map_frame(&framed, &f, None, |_| 4), (None, None));
    }

    /// A colour function of the object's random glow, its talking, or its
    /// driver seat's power or occupied boost reads the draw's value of it in
    /// steps.
    #[test]
    fn a_colour_follows_the_objects_glow_speech_and_seat() {
        use frame_scene::{FunctionValues, object::{DRIVER_SEAT_POWER, OCCUPIED_BOOST, RANDOM_GLOW, TALKING}};
        use h3_tags::shader::{ColourFn, FrameInput, Halo3Shader, SelfIllum};
        let follows = |input: FrameInput| Some(ColourFn { count: 2, input: input as u8, to: 1.0, piece_count: 1, pieces: [[f32::MAX, 1.0, 0.0], [0.0; 3], [0.0; 3]], ..Default::default() });
        let pick = |inputs: [FrameInput; 3]| Halo3Shader {
            self_illum: Some(SelfIllum::default()),
            colour_fns: inputs.map(follows),
            ..Default::default()
        };
        let mut f = FunctionValues::default();
        f.insert(RANDOM_GLOW, 0.25);
        f.insert(TALKING, 1.0);
        f.insert(DRIVER_SEAT_POWER, 0.5);
        f.insert(OCCUPIED_BOOST, 0.75);
        assert_eq!(colour_inputs(&pick([FrameInput::RandomGlow, FrameInput::Talking, FrameInput::DriverSeatPower]), &f), [Some(8), Some(32), Some(16)]);
        assert_eq!(colour_inputs(&pick([FrameInput::OccupiedBoost, FrameInput::RandomGlow, FrameInput::Talking]), &f), [Some(24), Some(8), Some(32)]);
    }

    #[test]
    fn sky_colour_needs_every_drawn_vertex_and_supported_material_options() {
        use h3_tags::shader::{Albedo, Halo3Shader};
        let coloured = ObjectVertex { colour: [1.0; 4], ..Default::default() };
        let vertices = [coloured, coloured, coloured, ObjectVertex::default()];
        let mut shader = Halo3Shader { albedo: Albedo::TwoDetailOverlay, ..Default::default() };
        assert!(colour_sky(&shader, &vertices, &[0, 1, 2]));
        shader.scroll = Some([[0.0, -1.0, 22.0]; 6]);
        assert!(colour_sky(&shader, &vertices, &[0, 1, 2]));
        assert!(!colour_sky(&shader, &vertices, &[0, 1, 3]));
        shader.fresnel = Some([0.0; 3]);
        assert!(!colour_sky(&shader, &vertices, &[0, 1, 2]));
        shader.fresnel = None;
        shader.alpha_test = Some(None);
        assert!(!colour_sky(&shader, &vertices, &[0, 1, 2]));
    }

    /// The family's fragment stage with the object vertex stage parses and
    /// validates as one module.
    #[test]
    fn the_object_source_validates() {
        let module = wgpu::naga::front::wgsl::parse_str(&source()).unwrap();
        wgpu::naga::valid::Validator::new(wgpu::naga::valid::ValidationFlags::all(), wgpu::naga::valid::Capabilities::all())
            .validate(&module)
            .unwrap();
    }
}
