//! Shadow maps for the local lights of the Dynamic lighting mode
//! (docs/engine/native-render/lighting/dynamic-lighting.md, "Local lights", slice 6).
//!
//! The sun's cascades (`sun_world`) shadow one direction. A typed light is
//! a point in the scene with a reach, so its shadow is a perspective depth
//! map from the light, drawn with the casters the sun already draws: the
//! static world from GPU-resident geometry, then the scene's skinned
//! casters ([`crate::sun_world::SunDepth::record_faces`], the same
//! pipelines with a perspective's fourth row).
//!
//! | Light | Faces | Fit |
//! |---|---|---|
//! | A frustum (shape code 2) | one | [`crate::cone_shadows::Cone::of`], the tile Vibey lighting draws |
//! | A sphere | six, +x, -x, +y, -y, +z, -z | [`cube_face`]: a 90 degree perspective a texel wider than the face, so the filter never reads past a seam |
//!
//! There is no cap on lights: [`plan`] gives each light its faces in the
//! order the caller ranks them, until the depth array's layers
//! ([`max_layers`]: the device's limit and the [`face_budget`]) are used. A light that does not
//! fit is [`Plan::refused`] and its record has no faces, so the lookup
//! reads it as lit: the guest's own per-light passes still draw it, with
//! no live shadow. The refusal is named by the caller's gap, not hidden.
//!
//! The lookup is `shaders::psh::LOCAL_SHADOW_WGSL`; its two storage
//! buffers are [`GpuLight`] and [`GpuFace`], and its depth array is
//! [`LocalShadowMaps::map`].

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use bytemuck::{Pod, Zeroable};
use frame_scene::{Light, LightVolume};

use crate::cone_shadows::Cone;
use crate::sun_tiles_gpu::SunMesh;
use crate::sun_world::{SunDepth, SunGeometry};

/// Each face's edge in texels.
pub const EDGE: u32 = 1024;
/// The faces' texel format, the sun's.
pub const FORMAT: wgpu::TextureFormat = crate::sun_world::FORMAT;
/// Faces of a sphere's cube.
pub const CUBE_FACES: usize = 6;
/// The most layers the depth array is made with, whatever the device offers.
pub const LAYER_CEILING: u32 = 1024;
/// The most memory the depth array may take: 256 MiB, 64 faces at
/// [`EDGE`] ([`face_budget`]), so a crowd of sphere lights cannot grow it
/// to the gigabytes the device's layer limit alone would allow. A plan that
/// wants more faces keeps the lights ranked first ([`plan`]).
pub const BYTE_BUDGET: u64 = 256 << 20;
/// Layers the array grows by: a need is rounded up to a multiple of this.
pub const GROW_STEP: u32 = 8;
/// Frames the plan must need at most half the array's layers before
/// [`LocalShadowMaps::prepare`] gives the rest back (about two seconds at 60).
pub const SHRINK_AFTER: u32 = 120;

/// The bytes one face's layer takes.
pub const fn face_bytes() -> u64 {
    EDGE as u64 * EDGE as u64 * 4
}

/// The faces [`BYTE_BUDGET`] allows.
pub const fn face_budget() -> u32 {
    (BYTE_BUDGET / face_bytes()) as u32
}

/// A light that may cast: where it is, how far it reaches, and its frustum
/// when it has one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Source {
    pub position: [f32; 3],
    /// Distance past which the light, and so its shadow, is not read.
    pub radius: f32,
    pub cone: Option<Cone>,
}

impl Source {
    /// A sphere light.
    pub fn sphere(position: [f32; 3], radius: f32) -> Self {
        Self { position, radius, cone: None }
    }

    /// A frustum light.
    pub fn frustum(cone: Cone) -> Self {
        // The far corner is the farthest point of the frustum.
        let corner = (1.0 + cone.slopes[0] * cone.slopes[0] + cone.slopes[1] * cone.slopes[1]).sqrt();
        Self { position: cone.apex, radius: cone.far * corner, cone: Some(cone) }
    }

    /// The faces this light needs.
    pub fn faces(&self) -> usize {
        if self.cone.is_some() { 1 } else { CUBE_FACES }
    }

    /// The source of `light`'s effective volume: a frustum as Vibey lighting
    /// fits it, a sphere as its centre and radius. `None` for a light with
    /// no volume, a shape that is neither, a volume that is not finite, or
    /// a definition that forbids shadows ([`crate::cone_shadows::NO_SHADOW`]):
    /// retail draws such a light, the Chief's flashlight among them, with
    /// its unshadowed passes only (layers 12 and 13).
    pub fn of(light: &Light) -> Option<Self> {
        if light.definition_flags & crate::cone_shadows::NO_SHADOW != 0 {
            return None;
        }
        let c = light.candidate.as_ref()?;
        match c.volume.as_ref()? {
            &LightVolume::Sphere { origin, radius } => {
                (radius.is_finite() && radius > 0.0 && origin.iter().all(|v| v.is_finite()))
                    .then(|| Self::sphere(origin, radius))
            }
            LightVolume::Projected { .. } => Cone::of(light).ok().map(Self::frustum),
        }
    }
}

/// Face `k` (+x, -x, +y, -y, +z, -z) of the cube a sphere light at
/// `position` reaching `radius` is drawn with: a perspective of a little
/// over 90 degrees, so the percentage-closer filter at a face's edge reads
/// its own texels. The lookup picks the face by the largest axis of the
/// offset from the light, in this order.
pub fn cube_face(position: [f32; 3], radius: f32, k: usize) -> Cone {
    cube_face_at(position, radius, k, EDGE)
}

/// [`cube_face`] for a face `edge` texels a side: the face is a texel
/// wider than 90 degrees at that edge (the live solve's attached lights
/// draw 128-texel cubes, `live_bounce::attached`).
pub fn cube_face_at(position: [f32; 3], radius: f32, k: usize, edge: u32) -> Cone {
    const AXES: [([f32; 3], [f32; 3]); CUBE_FACES] = [
        ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
        ([0.0, -1.0, 0.0], [0.0, 0.0, 1.0]),
        ([0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
        ([0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
    ];
    let (axis, up) = AXES[k % CUBE_FACES];
    let right = [
        axis[1] * up[2] - axis[2] * up[1],
        axis[2] * up[0] - axis[0] * up[2],
        axis[0] * up[1] - axis[1] * up[0],
    ];
    let slope = 1.0 + 2.0 / edge.max(1) as f32;
    Cone {
        apex: position,
        axis,
        right,
        up,
        slopes: [slope, slope],
        near: (radius * 0.002).max(0.02),
        far: radius,
    }
}

/// A light as the lookup reads it (`XpsLocalLight`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct GpuLight {
    /// xyz the position, w the radius.
    pub pos_radius: [f32; 4],
    /// x the first layer, y the face count (0, 1 or 6), z the edge.
    pub info: [f32; 4],
}

/// A face as the lookup reads it (`XpsLocalFace`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct GpuFace {
    /// World to clip x, y, depth and w.
    pub rows: [[f32; 4]; 4],
    /// x the larger half-extent per unit of depth.
    pub info: [f32; 4],
}

/// What a frame's lights come to: a record a light, a face a layer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// One record per source, in the order given.
    pub lights: Vec<GpuLight>,
    /// One per layer of the depth array in use.
    pub faces: Vec<GpuFace>,
    /// The sources (indices into the input) that found no layers.
    pub refused: Vec<usize>,
}

impl Plan {
    /// Layers the plan draws.
    pub fn layers(&self) -> u32 {
        self.faces.len() as u32
    }
}

/// Gives each of `sources`, in order, its faces, until `max_layers` are
/// used; a source that does not fit is refused and the next is tried (a
/// frustum may fit where a sphere did not). The order is the caller's
/// rank: put the lights that matter most first.
pub fn plan(sources: &[Source], max_layers: u32) -> Plan {
    let mut out = Plan::default();
    for (i, s) in sources.iter().enumerate() {
        let need = s.faces();
        let valid = s.radius.is_finite() && s.radius > 0.0 && s.position.iter().all(|v| v.is_finite());
        let pos_radius = [s.position[0], s.position[1], s.position[2], s.radius];
        if !valid || out.faces.len() + need > max_layers as usize {
            out.refused.push(i);
            out.lights.push(GpuLight { pos_radius, info: [0.0; 4] });
            continue;
        }
        let first = out.faces.len();
        for k in 0..need {
            let cone = s.cone.unwrap_or_else(|| cube_face(s.position, s.radius, k));
            out.faces.push(GpuFace {
                rows: cone.rows(),
                info: [cone.slopes[0].max(cone.slopes[1]), 0.0, 0.0, 0.0],
            });
        }
        out.lights.push(GpuLight { pos_radius, info: [first as f32, need as f32, EDGE as f32, 0.0] });
    }
    out
}

/// The depth array's layers: the device's limit, up to [`LAYER_CEILING`]
/// and the [`face_budget`].
pub fn max_layers(device: &wgpu::Device) -> u32 {
    layers_allowed(device.limits().max_texture_array_layers)
}

/// [`max_layers`] for a device that allows `device_layers`.
pub fn layers_allowed(device_layers: u32) -> u32 {
    device_layers.min(LAYER_CEILING).min(face_budget()).max(1)
}

/// The layers an array holding `capacity` is made with when the plan needs
/// `need` and the device allows `device_layers`: `need` rounded up to a
/// multiple of [`GROW_STEP`], never past the allowance ([`layers_allowed`]).
/// A plan made with [`max_layers`] for the same device never needs more
/// than that, so the array is never short of its plan either.
pub fn grown(need: u32, device_layers: u32) -> u32 {
    need.div_ceil(GROW_STEP).saturating_mul(GROW_STEP).min(layers_allowed(device_layers))
}

/// Whether an array of `capacity` layers is to be shrunk, given `quiet`
/// frames in a row that needed at most half of it.
pub fn shrinks(capacity: u32, need: u32, quiet: u32) -> bool {
    capacity > GROW_STEP && need.saturating_mul(2) <= capacity && quiet >= SHRINK_AFTER
}

/// A light offered to a view's plan: its datum, its source and how bright
/// it is. Host lights have no datum and are not offered.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Candidate {
    pub handle: u32,
    pub source: Source,
    /// The light's intensity over the brighter of its two colours' luma.
    pub brightness: f32,
}

impl Candidate {
    /// `light` as a candidate; `None` for a host light or one with no
    /// [`Source`].
    pub fn of(light: &Light) -> Option<Self> {
        if light.host.is_some() {
            return None;
        }
        let source = Source::of(light)?;
        let c = light.candidate.as_ref()?;
        let luma = |v: [f32; 3]| 0.299 * v[0] + 0.587 * v[1] + 0.114 * v[2];
        let brightness = c.intensity.max(0.0) * luma(c.colour_a).max(luma(c.colour_b));
        Some(Self { handle: light.handle, source, brightness: if brightness.is_finite() { brightness } else { 0.0 } })
    }
}

/// Puts the lights that matter most to the view at `eye` first, the order
/// [`plan`] gives layers in: the distance from the eye to the edge of the
/// light's reach (0 inside it) ascending, then the brighter light, then the
/// lower datum, so the order is the same from frame to frame. A light with
/// a position that is not finite goes last.
pub fn rank(candidates: &mut [Candidate], eye: [f32; 3]) {
    let reach = |c: &Candidate| {
        let d: f32 = (0..3).map(|i| (c.source.position[i] - eye[i]).powi(2)).sum::<f32>().sqrt();
        if d.is_finite() { (d - c.source.radius).max(0.0) } else { f32::INFINITY }
    };
    candidates.sort_by(|a, b| {
        reach(a)
            .total_cmp(&reach(b))
            .then(b.brightness.total_cmp(&a.brightness))
            .then(a.handle.cmp(&b.handle))
    });
}

/// What [`plan`] made of ranked `candidates`: each placed light's datum
/// and its record's index, and the data of the lights that found no
/// layers.
pub fn slots(candidates: &[Candidate], plan: &Plan) -> (HashMap<u32, u32>, Vec<u32>) {
    let mut placed = HashMap::new();
    let refused = plan.refused.iter().map(|&i| candidates[i].handle).collect();
    for (i, c) in candidates.iter().enumerate() {
        if !plan.refused.contains(&i) {
            placed.insert(c.handle, i as u32);
        }
    }
    (placed, refused)
}

/// The depth layers of a frame's [`Plan`], to be drawn into a submission
/// (see [`LocalShadowMaps::pass`]).
pub struct LocalPass {
    layers: Arc<Vec<wgpu::TextureView>>,
    plan: Plan,
}

impl LocalPass {
    /// Faces the pass draws.
    pub fn faces(&self) -> usize {
        self.plan.faces.len()
    }

    /// Draws the faces: the world, then `casters`, each layer cleared to
    /// far first; a face whose layer holds its depth already is not drawn
    /// again (`SunDepth::record_faces`). Returns the faces drawn.
    pub fn record(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        depth: &SunDepth,
        world: &SunGeometry,
        casters: &[SunMesh],
    ) -> usize {
        let faces: Vec<(&wgpu::TextureView, [[f32; 4]; 4])> =
            self.plan.faces.iter().zip(self.layers.iter()).map(|(f, view)| (view, f.rows)).collect();
        depth.record_faces(device, encoder, &faces, world, casters)
    }
}

/// What a view's local lights give the passes that look them up: the
/// frame's buffers and depth array, and each placed light's record
/// ([`publish`]). A light pass's texture group takes them at
/// [`shaders::psh::LOCAL_RECEIVE_BINDINGS`].
#[derive(Clone)]
pub struct Published {
    /// Differs for each set of buffers and depth array
    /// ([`LocalShadowMaps::prepare`]), so a pass keeps its group while
    /// they stay; their contents change each frame in place.
    pub generation: u64,
    pub lights: wgpu::Buffer,
    pub faces: wgpu::Buffer,
    pub map: wgpu::TextureView,
    pub compare: wgpu::Sampler,
    /// Each placed light's datum to its record's index.
    pub slots: Arc<HashMap<u32, u32>>,
}

impl Published {
    /// The record index of the light with datum `handle`; `None` for a light
    /// the plan did not place.
    pub fn slot(&self, handle: u32) -> Option<u32> {
        self.slots.get(&handle).copied()
    }

    /// The entries of [`receive_layout_entries`]'s bindings.
    pub fn receive_entries(&self) -> [wgpu::BindGroupEntry<'_>; 4] {
        let [lights, faces, map, compare] = shaders::psh::LOCAL_RECEIVE_BINDINGS;
        [
            wgpu::BindGroupEntry { binding: lights, resource: self.lights.as_entire_binding() },
            wgpu::BindGroupEntry { binding: faces, resource: self.faces.as_entire_binding() },
            wgpu::BindGroupEntry { binding: map, resource: wgpu::BindingResource::TextureView(&self.map) },
            wgpu::BindGroupEntry { binding: compare, resource: wgpu::BindingResource::Sampler(&self.compare) },
        ]
    }
}

/// The lookup's layout entries at [`shaders::psh::LOCAL_RECEIVE_BINDINGS`],
/// for a light pass's texture group
/// ([`shaders::psh::PixelOptions::local_shadow`]).
pub fn receive_layout_entries() -> [wgpu::BindGroupLayoutEntry; 4] {
    let [lights, faces, map, compare] = LocalShadowMaps::layout_entries();
    let [bl, bf, bm, bc] = shaders::psh::LOCAL_RECEIVE_BINDINGS;
    [
        wgpu::BindGroupLayoutEntry { binding: bl, ..lights },
        wgpu::BindGroupLayoutEntry { binding: bf, ..faces },
        wgpu::BindGroupLayoutEntry { binding: bm, ..map },
        wgpu::BindGroupLayoutEntry { binding: bc, ..compare },
    ]
}

/// The lights each game view's light stages draw this frame, by view.
static OFFERS: Mutex<Vec<(u8, Vec<Candidate>)>> = Mutex::new(Vec::new());

/// Offers `candidates`, the lights the stages of game view `view` draw, to
/// the view's world stage, which plans them when it records
/// ([`take_offer`]). Each offer replaces the view's last.
pub fn offer(view: u8, candidates: Vec<Candidate>) {
    let mut all = OFFERS.lock().unwrap_or_else(|e| e.into_inner());
    match all.iter_mut().find(|(v, _)| *v == view) {
        Some((_, c)) => *c = candidates,
        None => all.push((view, candidates)),
    }
}

/// What the two-eye draw in progress took for each view, by its number
/// ([`crate::immersive::WalkEyes::draw`]).
static DRAW_OFFERS: Mutex<Vec<(u64, u8, Vec<Candidate>)>> = Mutex::new(Vec::new());

/// Reads what was [`offer`]ed for game view `view`: the light stages'
/// latest offer, which every display frame up to the next tick's offer
/// shares, so a shadow holds between ticks. Within a two-eye draw
/// ([`crate::immersive::walk_eyes`]) the offer is taken once and every
/// walk of the draw (each eye, a scope ring) gets the same lights, so the
/// plan and its faces are the draw's, drawn once
/// (`gpu::SunFrame::record`).
pub fn take_offer(view: u8) -> Vec<Candidate> {
    take_offer_in(view, crate::immersive::walk_eyes().map(|w| w.draw))
}

/// [`take_offer`] in the two-eye draw numbered `draw` (`None`: a flat
/// draw).
fn take_offer_in(view: u8, draw: Option<u64>) -> Vec<Candidate> {
    let mut kept = DRAW_OFFERS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(draw) = draw
        && let Some((_, _, lights)) = kept.iter().find(|(d, v, _)| *d == draw && *v == view)
    {
        return lights.clone();
    }
    let taken = {
        let mut all = OFFERS.lock().unwrap_or_else(|e| e.into_inner());
        // The offer stays until the next tick replaces it, whatever kind of
        // draw took it: a two-eye draw keeps its own copy for its walks, and
        // the display frames that follow before the next tick still find it.
        match all.iter().find(|(v, _)| *v == view) {
            Some((_, c)) => c.clone(),
            None => Vec::new(),
        }
    };
    kept.retain(|(d, v, _)| Some(*d) == draw && *v != view);
    if let Some(draw) = draw {
        kept.push((draw, view, taken.clone()));
    }
    taken
}

/// Each device's latest [`Published`].
static PUBLISHED: Mutex<Vec<(wgpu::Device, Published)>> = Mutex::new(Vec::new());
static GENERATION: AtomicU64 = AtomicU64::new(1);

/// Makes `published` the frame the light passes on `device` look up, until
/// the next view's. The world stage publishes when it records its view,
/// and the view's light stages record after it.
pub fn publish(device: &wgpu::Device, published: Published) {
    let mut all = PUBLISHED.lock().unwrap_or_else(|e| e.into_inner());
    match all.iter_mut().find(|(d, _)| d == device) {
        Some((_, p)) => *p = published,
        None => all.push((device.clone(), published)),
    }
}

/// Takes `device`'s [`publish`]ed frame back, for a view that has none: the
/// light passes then draw their receivers as nothing (lit).
pub fn withdraw(device: &wgpu::Device) {
    let mut all = PUBLISHED.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|(d, _)| d != device);
}

/// `device`'s latest [`publish`]ed frame.
pub fn published(device: &wgpu::Device) -> Option<Published> {
    let all = PUBLISHED.lock().unwrap_or_else(|e| e.into_inner());
    all.iter().find(|(d, _)| d == device).map(|(_, p)| p.clone())
}

/// The local lights' depth array, comparison sampler and per-frame
/// buffers.
pub struct LocalShadowMaps {
    #[allow(dead_code)]
    texture: wgpu::Texture,
    /// The array as the programs read it.
    pub map: wgpu::TextureView,
    layers: Arc<Vec<wgpu::TextureView>>,
    /// Compares a depth with a face's, `LessEqual`, linear (2 by 2).
    pub compare: wgpu::Sampler,
    /// The light records of the frame's [`Plan`] (at least one, zeroed).
    pub lights: wgpu::Buffer,
    /// The face rows of the frame's [`Plan`] (at least one, zeroed).
    pub faces: wgpu::Buffer,
    capacity: u32,
    /// Frames in a row the plan needed half of `capacity` or less.
    quiet: u32,
    /// The [`Published::generation`] of the array and buffers held now.
    generation: u64,
}

impl LocalShadowMaps {
    pub fn new(device: &wgpu::Device) -> Self {
        let (texture, map, layers) = Self::array(device, 1);
        let compare = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("local shadow compare"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let (lights, faces) = Self::buffers(device, &Plan::default());
        let generation = GENERATION.fetch_add(1, Ordering::Relaxed);
        Self { texture, map, layers: Arc::new(layers), compare, lights, faces, capacity: 1, quiet: 0, generation }
    }

    fn array(device: &wgpu::Device, layers: u32) -> (wgpu::Texture, wgpu::TextureView, Vec<wgpu::TextureView>) {
        let texture = gfx::churn::create_texture(device, &wgpu::TextureDescriptor {
            label: Some("local shadow faces"),
            size: wgpu::Extent3d { width: EDGE, height: EDGE, depth_or_array_layers: layers },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let map = texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("local shadow faces"),
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let views = (0..layers)
            .map(|k| {
                texture.create_view(&wgpu::TextureViewDescriptor {
                    label: Some("local shadow face"),
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: k,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        (texture, map, views)
    }

    /// `plan`'s records and faces as the buffers hold them: never empty,
    /// one zeroed record standing in (a light with no faces, which reads
    /// as lit).
    fn rows(plan: &Plan) -> (Vec<u8>, Vec<u8>) {
        let (no_light, no_face) = ([GpuLight::default()], [GpuFace::default()]);
        let lights: &[GpuLight] = if plan.lights.is_empty() { &no_light } else { &plan.lights };
        let faces: &[GpuFace] = if plan.faces.is_empty() { &no_face } else { &plan.faces };
        (bytemuck::cast_slice(lights).to_vec(), bytemuck::cast_slice(faces).to_vec())
    }

    fn buffers(device: &wgpu::Device, plan: &Plan) -> (wgpu::Buffer, wgpu::Buffer) {
        let (lights, faces) = Self::rows(plan);
        let mut none = Vec::new();
        let usage = wgpu::BufferUsages::STORAGE;
        (
            crate::sun_tiles_gpu::held_or_new(device, None, "local shadow lights", lights, usage, &mut none),
            crate::sun_tiles_gpu::held_or_new(device, None, "local shadow faces", faces, usage, &mut none),
        )
    }

    /// Makes the depth array and buffers fit `plan`. The array grows to
    /// the need rounded up to a multiple of [`GROW_STEP`] (capped at
    /// [`max_layers`]) and is given back when the plan has needed half of it
    /// or less for [`SHRINK_AFTER`] frames.
    /// The light and face buffers are kept and grown to fit
    /// (`sun_tiles_gpu::room`): `plan`'s rows go into them as writes pushed
    /// to `writes`, run ahead of the passes that read them in their
    /// submission. The [`Published::generation`] changes only when the
    /// array or a buffer is replaced, so a light pass keeps its texture
    /// group across frames (docs/engine/native-render/lighting/dynamic-gpu-memory.md).
    /// Returns whether the array was replaced.
    pub fn prepare(&mut self, device: &wgpu::Device, plan: &Plan, writes: &mut Vec<crate::sun_tiles_gpu::BufferWrite>) -> bool {
        let need = plan.layers().max(1);
        let device_layers = device.limits().max_texture_array_layers;
        self.quiet = if need.saturating_mul(2) <= self.capacity { self.quiet + 1 } else { 0 };
        let resized = need > self.capacity || shrinks(self.capacity, need, self.quiet);
        if resized {
            let capacity = grown(need, device_layers);
            let (texture, map, layers) = Self::array(device, capacity);
            self.texture = texture;
            self.map = map;
            self.layers = Arc::new(layers);
            self.capacity = capacity;
            self.quiet = 0;
        }
        let (lights, faces) = Self::rows(plan);
        let usage = wgpu::BufferUsages::STORAGE;
        let lights = crate::sun_tiles_gpu::held_or_new(device, Some(&self.lights), "local shadow lights", lights, usage, writes);
        let faces = crate::sun_tiles_gpu::held_or_new(device, Some(&self.faces), "local shadow faces", faces, usage, writes);
        if resized || lights != self.lights || faces != self.faces {
            self.generation = GENERATION.fetch_add(1, Ordering::Relaxed);
        }
        self.lights = lights;
        self.faces = faces;
        resized
    }

    /// Draws `plan`'s faces: the world, then `casters`, each layer cleared
    /// to far first, as [`LocalPass::record`]. Run after [`Self::prepare`].
    /// Returns the faces drawn.
    pub fn record(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        depth: &SunDepth,
        plan: &Plan,
        world: &SunGeometry,
        casters: &[SunMesh],
    ) -> usize {
        let faces: Vec<(&wgpu::TextureView, [[f32; 4]; 4])> =
            plan.faces.iter().zip(self.layers.iter()).map(|(f, view)| (view, f.rows)).collect();
        depth.record_faces(device, encoder, &faces, world, casters)
    }

    /// The bind group layout entries of the lookup in a group of its own
    /// ([`shaders::psh::LOCAL_SHADOW_BINDINGS`]).
    pub fn layout_entries() -> [wgpu::BindGroupLayoutEntry; 4] {
        let storage = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        [
            storage(0),
            storage(1),
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 3,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                count: None,
            },
        ]
    }

    /// The entries that fill [`Self::layout_entries`].
    pub fn entries(&self) -> [wgpu::BindGroupEntry<'_>; 4] {
        [
            wgpu::BindGroupEntry { binding: 0, resource: self.lights.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: self.faces.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&self.map) },
            wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&self.compare) },
        ]
    }

    /// `plan`'s faces to be drawn later ([`LocalPass::record`]), over the
    /// layers [`Self::prepare`] made for it.
    pub fn pass(&self, plan: Plan) -> LocalPass {
        LocalPass { layers: Arc::clone(&self.layers), plan }
    }

    /// The frame [`Self::prepare`] made, for [`publish`]: `slots` from
    /// [`slots`].
    pub fn published(&self, slots: HashMap<u32, u32>) -> Published {
        Published {
            generation: self.generation,
            lights: self.lights.clone(),
            faces: self.faces.clone(),
            map: self.map.clone(),
            compare: self.compare.clone(),
            slots: Arc::new(slots),
        }
    }

    /// Layers the array holds.
    pub fn capacity(&self) -> u32 {
        self.capacity
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both eyes of a two-eye draw (and a scope ring) plan from the one
    /// offer: the first walk takes it, the later ones get the same lights;
    /// it stays until the next tick's offer replaces it.
    #[test]
    fn the_array_stays_within_the_limit_and_the_budget() {
        assert_eq!(face_budget(), 64);
        assert_eq!(layers_allowed(2048), 64, "the byte budget caps a roomy device");
        assert_eq!(layers_allowed(30), 30, "the device's limit caps a small one");
        assert_eq!(layers_allowed(0), 1);
        assert_eq!(grown(70, 2048), 64, "the budget caps the rounding");
        assert_eq!(grown(1, 2048), 8);
        assert_eq!(grown(9, 2048), 16);
        assert_eq!(grown(16, 2048), 16);
        assert_eq!(grown(33, 2048), 40, "a multiple of eight, not a power of two");
        assert_eq!(grown(30, 20), 20, "never past the device limit: a plan made for it refuses the rest");
        assert_eq!(grown(17, 20), 20);
        assert!(!shrinks(32, 17, SHRINK_AFTER), "half is 16");
        assert!(shrinks(32, 16, SHRINK_AFTER));
        assert!(!shrinks(32, 16, SHRINK_AFTER - 1), "a brief lull keeps the array");
        assert!(!shrinks(8, 1, SHRINK_AFTER), "a small array is not worth resizing");
        assert_eq!(SHRINK_AFTER, 120);
    }

    #[test]
    fn every_walk_of_a_two_eye_draw_gets_the_one_offer() {
        // A view number no other test offers for.
        const VIEW: u8 = 0xd7;
        let lit = vec![Candidate { handle: 0xe1, source: Source::sphere([1.0, 2.0, 3.0], 4.0), brightness: 1.0 }];
        offer(VIEW, lit.clone());
        assert_eq!(take_offer_in(VIEW, Some(u64::MAX - 1)), lit, "the first eye takes it");
        assert_eq!(take_offer_in(VIEW, Some(u64::MAX - 1)), lit, "the second eye gets the same lights");
        assert_eq!(take_offer_in(VIEW, Some(u64::MAX)), lit, "the next draw before a tick keeps the offer");
        assert_eq!(take_offer_in(VIEW, None), lit, "a display frame after a two-eye draw keeps it too");
        offer(VIEW, lit.clone());
        assert_eq!(take_offer_in(VIEW, None), lit);
        assert_eq!(take_offer_in(VIEW, None), lit, "every display frame before the next tick keeps the tick's lights");
        offer(VIEW, Vec::new());
        assert_eq!(take_offer_in(VIEW, None), Vec::new(), "the next tick's offer replaces it");
    }

    /// The Chief's flashlight (`flashlight_1p`) is a frustum with no
    /// shadow; retail never shadows it, so Dynamic does not either.
    #[test]
    fn a_light_whose_definition_forbids_shadows_has_no_source() {
        let mut l = light(9, [0.0; 3], 6.0, 1.0);
        assert!(Source::of(&l).is_some());
        l.definition_flags |= crate::cone_shadows::NO_SHADOW;
        assert_eq!(Source::of(&l), None);
        assert_eq!(Candidate::of(&l), None, "nor is it offered for a shadow");
    }

    fn at(rows: [[f32; 4]; 4], p: [f32; 3]) -> [f32; 4] {
        let q = |r: [f32; 4]| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3];
        [q(rows[0]), q(rows[1]), q(rows[2]), q(rows[3])]
    }

    #[test]
    fn a_sphere_has_six_faces_a_frustum_one() {
        let sphere = Source::sphere([0.0; 3], 10.0);
        assert_eq!(sphere.faces(), 6);
        let cone = cube_face([0.0; 3], 10.0, 0);
        assert_eq!(Source::frustum(cone).faces(), 1);
    }

    #[test]
    fn each_cube_face_holds_the_points_the_lookup_sends_it() {
        // The lookup picks the face of the largest offset axis, in the
        // order +x, -x, +y, -y, +z, -z; the point must project inside it.
        let centre = [3.0, -2.0, 1.0];
        let offsets = [
            [4.0, 1.0, -2.0],
            [-4.0, 3.9, 3.9],
            [0.5, 5.0, 2.0],
            [-3.0, -6.0, 6.0],
            [2.0, -2.0, 7.0],
            [-1.0, 1.0, -8.0],
        ];
        for (k, d) in offsets.iter().enumerate() {
            let p = [centre[0] + d[0], centre[1] + d[1], centre[2] + d[2]];
            let r = at(cube_face(centre, 20.0, k).rows(), p);
            assert!(r[3] > 0.0, "face {k}: behind its own face");
            let (x, y, z) = (r[0] / r[3], r[1] / r[3], r[2] / r[3]);
            assert!(x.abs() <= 1.0 && y.abs() <= 1.0, "face {k}: {x} {y}");
            assert!((0.0..=1.0).contains(&z), "face {k}: depth {z}");
        }
    }

    #[test]
    fn a_nearer_point_on_a_ray_has_the_smaller_depth() {
        let r = cube_face([0.0; 3], 20.0, 2).rows();
        let z = |t: f32| {
            let v = at(r, [t * 0.3, t, t * -0.2]);
            v[2] / v[3]
        };
        assert!(z(2.0) < z(5.0) && z(5.0) < z(15.0));
    }

    #[test]
    fn faces_are_given_in_order_until_the_array_is_full() {
        let sources = [
            Source::sphere([0.0; 3], 5.0),
            Source::frustum(cube_face([9.0, 0.0, 0.0], 8.0, 0)),
            Source::sphere([20.0, 0.0, 0.0], 5.0),
            Source::frustum(cube_face([30.0, 0.0, 0.0], 8.0, 1)),
        ];
        let p = plan(&sources, 8);
        // Six, one, the second sphere does not fit, the last frustum does.
        assert_eq!(p.layers(), 8);
        assert_eq!(p.refused, vec![2]);
        assert_eq!(p.lights.len(), 4);
        assert_eq!(p.lights[0].info, [0.0, 6.0, EDGE as f32, 0.0]);
        assert_eq!(p.lights[1].info, [6.0, 1.0, EDGE as f32, 0.0]);
        assert_eq!(p.lights[2].info, [0.0; 4], "a refused light has no faces: it reads as lit");
        assert_eq!(p.lights[3].info, [7.0, 1.0, EDGE as f32, 0.0]);
        assert_eq!(p.lights[2].pos_radius, [20.0, 0.0, 0.0, 5.0]);
    }

    #[test]
    fn many_lights_all_get_faces_when_the_array_allows() {
        let sources: Vec<Source> = (0..100).map(|i| Source::sphere([i as f32, 0.0, 0.0], 3.0)).collect();
        let p = plan(&sources, LAYER_CEILING);
        assert!(p.refused.is_empty());
        assert_eq!(p.layers(), 600);
        assert_eq!(p.lights[99].info[0], 594.0);
    }

    #[test]
    fn a_bad_source_is_refused_without_a_face() {
        let p = plan(&[Source::sphere([f32::NAN, 0.0, 0.0], 5.0), Source::sphere([0.0; 3], 0.0), Source::sphere([0.0; 3], 4.0)], 16);
        assert_eq!(p.refused, vec![0, 1]);
        assert_eq!(p.layers(), 6);
        assert_eq!(p.lights[2].info[0], 0.0);
    }

    #[test]
    fn the_records_are_the_size_the_shader_declares() {
        assert_eq!(std::mem::size_of::<GpuLight>(), 32);
        assert_eq!(std::mem::size_of::<GpuFace>(), 80);
    }

    #[test]
    fn a_frustums_radius_reaches_its_far_corner() {
        let cone = cube_face([0.0; 3], 10.0, 0);
        let s = Source::frustum(cone);
        assert!(s.radius > 10.0 && s.radius < 10.0 * 1.75);
        assert_eq!(s.position, [0.0; 3]);
    }

    /// A guest light (a host light's record with a datum) at `origin`.
    fn light(handle: u32, origin: [f32; 3], radius: f32, intensity: f32) -> Light {
        let mut l = Light::host_light(0, origin, [1.0; 3], radius);
        l.host = None;
        l.handle = handle;
        l.candidate.as_mut().expect("a host light has its record").intensity = intensity;
        l
    }

    #[test]
    fn only_a_guest_light_with_a_volume_is_offered() {
        let guest = light(7, [1.0, 2.0, 3.0], 5.0, 2.0);
        let c = Candidate::of(&guest).expect("a sphere light is offered");
        assert_eq!((c.handle, c.source), (7, Source::sphere([1.0, 2.0, 3.0], 5.0)));
        assert!((c.brightness - 2.0).abs() < 1e-4, "intensity over unit-luma white: {}", c.brightness);
        let mut host = guest.clone();
        host.host = Some(0);
        assert_eq!(Candidate::of(&host), None, "a host light has no datum and no shadow");
        let mut none = guest;
        none.candidate.as_mut().unwrap().volume = None;
        assert_eq!(Candidate::of(&none), None);
    }

    #[test]
    fn the_view_ranks_the_nearest_reach_first_then_the_brighter_then_the_lower_datum() {
        let at = |handle, x, radius, intensity| Candidate::of(&light(handle, [x, 0.0, 0.0], radius, intensity)).unwrap();
        // From the origin: reach (distance less radius, 0 inside) 8, 2, 2, 0, 2.
        let mut got = vec![at(1, 10.0, 2.0, 1.0), at(2, 3.0, 1.0, 1.0), at(3, 3.0, 1.0, 4.0), at(4, 1.0, 5.0, 0.5), at(5, 3.0, 1.0, 1.0)];
        rank(&mut got, [0.0; 3]);
        let order: Vec<u32> = got.iter().map(|c| c.handle).collect();
        assert_eq!(order, [4, 3, 2, 5, 1]);
        // The same lights from the other side rank the other way.
        rank(&mut got, [10.0, 0.0, 0.0]);
        assert_eq!(got[0].handle, 1);
    }

    #[test]
    fn a_light_with_no_position_ranks_last() {
        let near = Candidate::of(&light(1, [2.0, 0.0, 0.0], 1.0, 1.0)).unwrap();
        let mut gone = near;
        gone.handle = 2;
        gone.source.position = [f32::NAN; 3];
        let mut got = vec![gone, near];
        rank(&mut got, [0.0; 3]);
        assert_eq!(got.iter().map(|c| c.handle).collect::<Vec<_>>(), [1, 2]);
    }

    #[test]
    fn the_slots_name_the_placed_lights_and_the_refused_ones() {
        let at = |handle, x| Candidate::of(&light(handle, [x, 0.0, 0.0], 3.0, 1.0)).unwrap();
        let ranked = [at(10, 0.0), at(11, 1.0), at(12, 2.0)];
        let sources: Vec<Source> = ranked.iter().map(|c| c.source).collect();
        // Room for two spheres' six faces each: the third is refused.
        let p = plan(&sources, 12);
        let (placed, refused) = slots(&ranked, &p);
        assert_eq!(placed.get(&10), Some(&0));
        assert_eq!(placed.get(&11), Some(&1));
        assert_eq!(placed.get(&12), None, "no record index for a refused light");
        assert_eq!(refused, [12]);
        // Its record exists and has no faces, so a lookup of it would read lit.
        assert_eq!(p.lights[2].info[1], 0.0);
    }

    #[test]
    fn a_views_offer_lasts_until_the_next_replaces_it() {
        let one = Candidate::of(&light(1, [0.0; 3], 3.0, 1.0)).unwrap();
        let two = Candidate::of(&light(2, [0.0; 3], 3.0, 1.0)).unwrap();
        assert!(take_offer(201).is_empty(), "nothing offered");
        offer(201, vec![one]);
        offer(201, vec![two]);
        offer(202, vec![one]);
        assert_eq!(take_offer(201), [two], "the newer offer replaces the older");
        assert_eq!(take_offer(201), [two], "every display frame before the next tick reads it");
        assert_eq!(take_offer(202), [one], "the other view's is its own");
    }
}
