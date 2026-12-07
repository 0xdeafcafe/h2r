//! Lighting Dynamic's volumetrics (docs/engine/native-render/lighting/dynamic-live-gi.md,
//! "Haze and shafts", slice 3): one froxel grid a view carries the sun's
//! shafts and the chosen lights' volumes, composited over the scene after
//! the view's last opaque op, before its transparents.
//!
//! | Piece | Where |
//! |---|---|
//! | The grid: size, exponential slices, jitter, the grid camera | [`grid_size`], [`slice_depth`], [`jitter`], [`GridCamera`] |
//! | What the passes read: the block, the lights | [`GridBlock`], [`VolLight`], [`light_of`] |
//! | The passes: inject (with history), integrate, apply | `volumes.wgsl`, [`crate::volumes_gpu`] |
//! | Where they run: one stage a game view | `frame_graph::volumes` |
//! | The dials (`vol.*`) | [`set_on`] and the setters after it |
//! | Slice 2's seams: the aerial LUT, the cloud shadow map | [`AerialBinding`], [`CloudShadowBinding`] |
//! | The live solve's sun colour, sky fill and whole-level sun map | [`LiveSun`] |
//!
//! The sun is the view's own: its cascades and block
//! (`sun_world::SunShared`, written by the world stage ahead of the view's
//! passes) near the eye, the live solve's whole-level sun map of the static
//! world past them, so a beam keeps its shape with the sun off screen. In a
//! two-eye draw one grid over both eyes' cover (`immersive::cover`) is
//! built by the first eye's walk and read by both, under `vol.vr`.
//!
//! Nothing here runs under Retail or Evolved (`Lighting::Vibey`): [`runs`].

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use bytemuck::{Pod, Zeroable};
use frame_scene::{Light, LightVolume, RenderCamera};

use crate::lighting::Lighting;

/// The grid's columns; its rows follow the grid camera's aspect.
pub const COLUMNS: u32 = 160;
/// The fewest and most rows: a 16:9 view has 90; a two-eye cover, nearer
/// square, has more.
pub const ROWS: (u32, u32) = (64, 160);
/// Slices in depth, exponential from [`NEAR`] to [`REACH`].
pub const SLICES: u32 = 64;
/// The first slice's near depth, world units.
pub const NEAR: f32 = 0.1;
/// The last slice's far depth, world units (or the camera's far plane,
/// if nearer). A Halo 2 level is under 400 units across.
pub const REACH: f32 = 400.0;
/// The air's density a world unit at `vol.density` 1 (extinction, all of
/// it scattering): a tenth of the light lost over 70 units. **Guess**.
pub const DENSITY: f32 = 0.0015;
/// The chosen lights' strength in the air at `vol.lamps` 1, over the
/// sun's: a light's volume is a few units across where the sun's beams are
/// a hundred. **Guess**.
pub const LAMP_GAIN: f32 = 150.0;
/// The lights the grid takes: Vibey's chosen lights' cap.
pub const MAX_LIGHTS: usize = crate::light_choice::LIT_CAP;
/// The grid's texel format: rgb light, a the extinction or transmittance.
pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// A stored W-buffer depth from which a pixel is the sky.
pub const SKY_DEPTH: f32 = 0.9999;

/// A dial held as an `f32`'s bits.
struct Dial(AtomicU32);

impl Dial {
    const fn new(v: f32) -> Self {
        Self(AtomicU32::new(v.to_bits()))
    }
    fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
    fn set(&self, v: f32, lo: f32, hi: f32) {
        if v.is_finite() {
            self.0.store(v.clamp(lo, hi).to_bits(), Ordering::Relaxed);
        }
    }
}

// The `vol.*` dials (dynamic-live-gi.md, "Dials").
static ON: Dial = Dial::new(1.0);
static DENSITY_SCALE: Dial = Dial::new(1.0);
static G: Dial = Dial::new(0.7);
static SUN: Dial = Dial::new(1.0);
static LAMPS: Dial = Dial::new(1.0);
static SKY: Dial = Dial::new(1.0);
static HISTORY: Dial = Dial::new(0.9);
static VR: Dial = Dial::new(0.0);

/// `vol.on`: 1 the grid draws under Dynamic, 0 off.
pub fn set_on(v: f32) {
    ON.set(if v >= 0.5 { 1.0 } else { 0.0 }, 0.0, 1.0);
}

/// `vol.density`: the air's density over [`DENSITY`], 0 to 16.
pub fn set_density(v: f32) {
    DENSITY_SCALE.set(v, 0.0, 16.0);
}

/// `vol.g`: the sun's Henyey-Greenstein anisotropy, -0.95 to 0.95.
pub fn set_g(v: f32) {
    G.set(v, -0.95, 0.95);
}

/// `vol.sun`: the sun's light in the air, 0 to 8.
pub fn set_sun(v: f32) {
    SUN.set(v, 0.0, 8.0);
}

/// `vol.lamps`: the chosen lights' light in the air, 0 to 8.
pub fn set_lamps(v: f32) {
    LAMPS.set(v, 0.0, 8.0);
}

/// `vol.sky`: the sky's fill in the air, 0 to 4.
pub fn set_sky(v: f32) {
    SKY.set(v, 0.0, 4.0);
}

/// `vol.history`: last frame's grid's weight, 0 (none: a capture is one
/// frame) to 0.98.
pub fn set_history(v: f32) {
    HISTORY.set(v, 0.0, 0.98);
}

/// `vol.vr`: 1 the grid draws in a two-eye draw too, 0 (the default) not.
pub fn set_vr(v: f32) {
    VR.set(if v >= 0.5 { 1.0 } else { 0.0 }, 0.0, 1.0);
}

/// The dials now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dials {
    pub on: bool,
    pub density: f32,
    pub g: f32,
    pub sun: f32,
    pub lamps: f32,
    pub sky: f32,
    pub history: f32,
    pub vr: bool,
}

impl Default for Dials {
    fn default() -> Self {
        Self { on: true, density: 1.0, g: 0.7, sun: 1.0, lamps: 1.0, sky: 1.0, history: 0.9, vr: false }
    }
}

pub fn dials() -> Dials {
    Dials {
        on: ON.get() >= 0.5,
        density: DENSITY_SCALE.get(),
        g: G.get(),
        sun: SUN.get(),
        lamps: LAMPS.get(),
        sky: SKY.get(),
        history: HISTORY.get(),
        vr: VR.get() >= 0.5,
    }
}

/// Whether the grid draws for a frame of `lighting`: Dynamic with `vol.on`.
pub fn runs(lighting: Lighting) -> bool {
    lighting == Lighting::Dynamic && dials().on
}

// ------------------------------------------------------------------- grid

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(a: [f32; 3]) -> Option<[f32; 3]> {
    let l = dot(a, a).sqrt();
    (l.is_finite() && l > 1e-6).then(|| a.map(|x| x / l))
}

/// The lens a grid is laid over: its eye and axes, the projection's
/// `xs, ys, dx, dy` and the slices' near and far depth.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridCamera {
    pub eye: [f32; 3],
    pub right: [f32; 3],
    pub up: [f32; 3],
    pub forward: [f32; 3],
    pub proj: [f32; 4],
    pub near: f32,
    pub far: f32,
}

impl GridCamera {
    /// `camera`'s grid: slices from [`NEAR`] (or the near plane) to
    /// [`REACH`] (or the far plane). `None` for an unusable camera.
    pub fn of(camera: &RenderCamera) -> Option<Self> {
        if !camera.is_usable() {
            return None;
        }
        let p = camera.projection();
        let forward = unit(camera.forward)?;
        let right = unit(cross(forward, camera.up))?;
        let up = cross(right, forward);
        let near = NEAR.max(camera.near);
        let far = REACH.min(camera.far).max(near * 2.0);
        Some(Self { eye: camera.position, right, up, forward, proj: [p[0][0], p[1][1], p[2][0], p[2][1]], near, far })
    }

    /// The block's five rows: eye (w the near depth), right (w the far
    /// depth), up (w `ln(far / near)`), forward, the projection.
    pub fn rows(&self) -> [[f32; 4]; 5] {
        let v = |a: [f32; 3], w: f32| [a[0], a[1], a[2], w];
        [
            v(self.eye, self.near),
            v(self.right, self.far),
            v(self.up, (self.far / self.near).ln()),
            v(self.forward, 0.0),
            self.proj,
        ]
    }

    /// The world point at `at` (each 0..1 across the grid: x right, y
    /// down, z the slice coordinate), as `froxel_world` finds it.
    pub fn world(&self, at: [f32; 3]) -> [f32; 3] {
        let ndc = [at[0] * 2.0 - 1.0, 1.0 - at[1] * 2.0];
        let z = slice_depth(at[2], self.near, self.far);
        let (vx, vy) = ((ndc[0] + self.proj[2]) / self.proj[0], (ndc[1] + self.proj[3]) / self.proj[1]);
        std::array::from_fn(|i| self.eye[i] + (self.forward[i] + self.right[i] * vx + self.up[i] * vy) * z)
    }

    /// Where world point `p` is in the grid, each 0..1 as [`Self::world`]
    /// takes it; `None` behind the first slice.
    pub fn at(&self, p: [f32; 3]) -> Option<[f32; 3]> {
        let rel = std::array::from_fn(|i| p[i] - self.eye[i]);
        let z = dot(rel, self.forward);
        if z < self.near {
            return None;
        }
        let ndc = [dot(rel, self.right) / z * self.proj[0] - self.proj[2], dot(rel, self.up) / z * self.proj[1] - self.proj[3]];
        Some([ndc[0] * 0.5 + 0.5, 0.5 - ndc[1] * 0.5, depth_slice(z, self.near, self.far)])
    }
}

/// The grid's froxels for a grid camera: [`COLUMNS`] across, rows by its
/// aspect within [`ROWS`], [`SLICES`] deep.
pub fn grid_size(camera: &GridCamera) -> [u32; 3] {
    let [xs, ys, ..] = camera.proj;
    let aspect = if xs > 0.0 && ys > 0.0 { xs / ys } else { 9.0 / 16.0 };
    let rows = (COLUMNS as f32 * aspect).round();
    let rows = if rows.is_finite() { rows as u32 } else { 90 };
    [COLUMNS, rows.clamp(ROWS.0, ROWS.1), SLICES]
}

/// The view depth at slice coordinate `t` (0 the near side of the first
/// slice, 1 the far side of the last).
pub fn slice_depth(t: f32, near: f32, far: f32) -> f32 {
    near * (far / near).powf(t)
}

/// The slice coordinate of view depth `z`, [`slice_depth`]'s inverse.
pub fn depth_slice(z: f32, near: f32, far: f32) -> f32 {
    (z / near).ln() / (far / near).ln()
}

/// The jitter sequence's step for the grid's `frame`th build: x, y and z
/// each 0..1, additive recurrences of irrational steps (the plastic and
/// golden ratios'), a function of the count, never the clock.
pub fn jitter(frame: u64) -> [f32; 3] {
    let n = (frame % 4096) as f32;
    let step = |a: f32| (n * a).fract();
    [step(0.754_877_7), step(0.569_840_3), step(0.618_034)]
}

// ------------------------------------------------------------------ lights

/// A chosen light as the inject pass reads it (`VolLight`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct VolLight {
    /// xyz the position (a cone's apex), w its reach.
    pub pos_radius: [f32; 4],
    /// rgb colour times intensity, w 0 a sphere and 1 a cone.
    pub colour_kind: [f32; 4],
    pub axis_near: [f32; 4],
    pub right_slope: [f32; 4],
    pub up_slope: [f32; 4],
    /// x a cone's far depth, y the local shadow record plus 1 (0 none).
    pub info: [f32; 4],
}

/// `light` in the air: a sphere by its volume, a cone as Vibey lighting
/// fits it (`cone_shadows::Cone::of`), its colour A times its intensity,
/// `record` its local shadow's record (`local_shadows::Published::slot`).
/// `None` for a light with no volume, a shape that is neither, or no
/// colour.
pub fn light_of(light: &Light, record: Option<u32>) -> Option<VolLight> {
    let c = light.candidate.as_ref()?;
    let colour = c.colour_a.map(|x| x * c.intensity.max(0.0));
    if !colour.iter().all(|x| x.is_finite()) || colour.iter().all(|&x| x <= 0.0) {
        return None;
    }
    let record = record.map_or(0.0, |r| (r + 1) as f32);
    match c.volume.as_ref()? {
        &LightVolume::Sphere { origin, radius } => (radius.is_finite() && radius > 0.0 && origin.iter().all(|v| v.is_finite())).then(|| VolLight {
            pos_radius: [origin[0], origin[1], origin[2], radius],
            colour_kind: [colour[0], colour[1], colour[2], 0.0],
            info: [0.0, record, 0.0, 0.0],
            ..VolLight::default()
        }),
        LightVolume::Projected { .. } => {
            let cone = crate::cone_shadows::Cone::of(light).ok()?;
            let corner = (1.0 + cone.slopes[0] * cone.slopes[0] + cone.slopes[1] * cone.slopes[1]).sqrt();
            let v = |a: [f32; 3], w: f32| [a[0], a[1], a[2], w];
            Some(VolLight {
                pos_radius: v(cone.apex, cone.far * corner),
                colour_kind: [colour[0], colour[1], colour[2], 1.0],
                axis_near: v(cone.axis, cone.near),
                right_slope: v(cone.right, cone.slopes[0]),
                up_slope: v(cone.up, cone.slopes[1]),
                info: [cone.far, record, 0.0, 0.0],
            })
        }
    }
}

// ------------------------------------------------------------------ blocks

/// The grid's block (`Grid` in `volumes.wgsl`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct GridBlock {
    /// [`GridCamera::rows`].
    pub camera: [[f32; 4]; 5],
    /// Froxels x, y, z; w the lights.
    pub size: [u32; 4],
    /// xyz the jitter's step ([`jitter`]), w the history's weight.
    pub jitter: [f32; 4],
    /// Density a unit, g, the sun's scale, the sky fill's scale.
    pub medium: [f32; 4],
    /// xyz towards the sun, w 1 when it lights the air.
    pub sun: [f32; 4],
    /// rgb the sun's light, w 1 when the whole-level map holds this sun.
    pub sun_colour: [f32; 4],
    /// rgb the sky fill's radiance, w the lamps' scale.
    pub sky: [f32; 4],
    /// Cascades live, local shadows bound, a cloud map bound, the history holds.
    pub flags: [u32; 4],
    /// The whole-level sun map's u, v, depth rows, then x its depth bias.
    pub far: [[f32; 4]; 4],
    /// The cloud shadow map's u and v rows, then x its optical depth's scale.
    pub cloud: [[f32; 4]; 3],
    /// Last frame's [`GridCamera::rows`].
    pub prev: [[f32; 4]; 5],
    pub lights: [VolLight; MAX_LIGHTS],
}

impl Default for GridBlock {
    fn default() -> Self {
        Self::zeroed()
    }
}

/// The apply pass's block (`Apply` in `volumes.wgsl`): the view's own lens.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct ApplyBlock {
    /// eye, right, up, forward, projection, as [`GridCamera::rows`].
    pub camera: [[f32; 4]; 5],
    /// The view's rectangle in the scene's texels.
    pub rect: [f32; 4],
    /// Far (the W-buffer's scale), [`SKY_DEPTH`], the aerial LUT's reach,
    /// the frame (the dither's).
    pub depth: [f32; 4],
    /// z 1 with an aerial LUT bound, w its share (`fog.aerial`); xy 0.
    pub aerial: [f32; 4],
}

/// The view's block: `camera` the view's lens (each eye's own in a
/// two-eye draw), `far` its far plane.
pub fn apply_block(camera: &GridCamera, far: f32, rect: [f32; 4], aerial: Option<&AerialBinding>, frame: u64) -> ApplyBlock {
    ApplyBlock {
        camera: camera.rows(),
        rect,
        depth: [far, SKY_DEPTH, aerial.map_or(1.0, |a| a.reach), (frame % 4096) as f32],
        aerial: [0.0, 0.0, if aerial.is_some() { 1.0 } else { 0.0 }, aerial.map_or(0.0, |a| a.share.clamp(0.0, 1.0))],
    }
}

/// What a grid's build reads, besides its camera.
#[derive(Clone, Debug, Default)]
pub struct Inputs {
    pub dials: Dials,
    /// Towards the sun; `None` with no sun noted.
    pub to_sun: Option<[f32; 3]>,
    /// The view's cascades are live (`sun_world::cascades_live`).
    pub cascades: bool,
    /// The live solve's sun, sky and map, and the live sun's strength.
    pub live: Option<LiveSun>,
    pub strength: f32,
    pub cloud: Option<CloudShadowBinding>,
    /// Local shadows are bound (`local_shadows::published`).
    pub local: bool,
    pub lights: Vec<VolLight>,
}

/// The sun's light where it is up: full from 3 degrees over the horizon,
/// none below it.
fn sun_height(to_sun: [f32; 3]) -> f32 {
    (to_sun[2] / 0.05).clamp(0.0, 1.0)
}

/// The grid's block for `camera`, the jitter's `frame`, last frame's grid
/// camera `prev` when the history holds.
pub fn grid_block(camera: &GridCamera, size: [u32; 3], frame: u64, prev: Option<&GridCamera>, inputs: &Inputs) -> GridBlock {
    let d = &inputs.dials;
    let lights = inputs.lights.len().min(MAX_LIGHTS);
    let j = jitter(frame);
    let mut b = GridBlock {
        camera: camera.rows(),
        size: [size[0], size[1], size[2], lights as u32],
        jitter: [j[0], j[1], j[2], if prev.is_some() { d.history } else { 0.0 }],
        medium: [DENSITY * d.density, d.g, d.sun, d.sky],
        flags: [u32::from(inputs.cascades), u32::from(inputs.local), u32::from(inputs.cloud.is_some()), u32::from(prev.is_some())],
        prev: prev.map_or(camera.rows(), GridCamera::rows),
        ..GridBlock::default()
    };
    let live = inputs.live.as_ref();
    let sky = live.map_or([0.2; 3], |l| l.sky);
    b.sky = [sky[0], sky[1], sky[2], d.lamps * LAMP_GAIN];
    if let Some(to_sun) = inputs.to_sun.and_then(unit) {
        let k = live.map_or([1.0; 3], |l| l.colour).map(|c| c * inputs.strength.max(0.0) * sun_height(to_sun));
        let far = live.and_then(|l| l.far.as_ref()).filter(|f| dot(unit(f.towards).unwrap_or([0.0; 3]), to_sun) > 0.9999);
        b.sun = [to_sun[0], to_sun[1], to_sun[2], 1.0];
        b.sun_colour = [k[0], k[1], k[2], if far.is_some() { 1.0 } else { 0.0 }];
        if let Some(f) = far {
            b.far = [f.rows[0], f.rows[1], f.rows[2], [f.bias, 0.0, 0.0, 0.0]];
        }
    }
    if let Some(c) = &inputs.cloud {
        b.cloud = [c.rows[0], c.rows[1], [c.scale, 0.0, 0.0, 0.0]];
    }
    b.lights[..lights].copy_from_slice(&inputs.lights[..lights]);
    b
}

// ------------------------------------------------------------------- seams

/// Slice 2's aerial perspective (`atmosphere::AerialLut`) as the apply
/// pass reads it ([`offer_aerial`], offered by
/// `atmosphere::offer_to_volumes`). With none offered the apply pass
/// reads no LUT: no haze past the grid's own.
#[derive(Clone, Debug)]
pub struct AerialBinding {
    /// A 3D texture, filterable float (`Rgba16Float`), the view's frustum
    /// (`atmosphere.wgsl`'s `cs_aerial`): rgb the light scattered in
    /// between the eye and a point, page units; a the transmittance there
    /// (1: clear air). u, v the pixel's place in the view (0..1, y down);
    /// slice `z` holds view depth `(z + 1) / slices * reach`, and before the
    /// first slice the haze fades in from none (`atmosphere::aerial_wgsl`).
    pub view: wgpu::TextureView,
    /// The far slice's view depth, world units; a sky pixel reads it.
    pub reach: f32,
    /// `fog.aerial`: the share of the haze the apply pass lays on, 0 to 1.
    pub share: f32,
}

/// Slice 2's cloud shadow map (`cloud_shadow::CloudShadowMap`) as the
/// inject pass reads it ([`offer_cloud_shadow`]). With none offered the
/// sun's light in the air is unclouded.
#[derive(Clone, Debug)]
pub struct CloudShadowBinding {
    /// A 2D texture, filterable float (`R16Float`): r the clouds' optical
    /// depth towards the sun above a point. Sampled linear, clamped.
    pub view: wgpu::TextureView,
    /// World (x, y, z, 1) to u and v, 0..1 across the map.
    pub rows: [[f32; 4]; 2],
    /// The optical depth's scale: the share let through is `exp(-scale * r)`.
    pub scale: f32,
}

static AERIAL: Mutex<Vec<(wgpu::Device, AerialBinding)>> = Mutex::new(Vec::new());
static CLOUD: Mutex<Vec<(wgpu::Device, CloudShadowBinding)>> = Mutex::new(Vec::new());

fn offer_in<T>(all: &Mutex<Vec<(wgpu::Device, T)>>, device: &wgpu::Device, binding: Option<T>) {
    let mut all = all.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|(d, _)| d != device);
    if let Some(b) = binding {
        all.push((device.clone(), b));
    }
}

fn read_in<T: Clone>(all: &Mutex<Vec<(wgpu::Device, T)>>, device: &wgpu::Device) -> Option<T> {
    let all = all.lock().unwrap_or_else(|e| e.into_inner());
    all.iter().find(|(d, _)| d == device).map(|(_, b)| b.clone())
}

/// Offers (or with `None`, withdraws) the aerial LUT the apply passes on
/// `device` read from their next frame: `atmosphere::AerialLut` calls it
/// when its LUT is drawn and when it goes.
pub fn offer_aerial(device: &wgpu::Device, binding: Option<AerialBinding>) {
    offer_in(&AERIAL, device, binding);
}

/// Offers (or withdraws) the cloud shadow map the inject passes on
/// `device` read: `cloud_shadow::CloudShadowMap` calls it.
pub fn offer_cloud_shadow(device: &wgpu::Device, binding: Option<CloudShadowBinding>) {
    offer_in(&CLOUD, device, binding);
}

pub fn aerial(device: &wgpu::Device) -> Option<AerialBinding> {
    read_in(&AERIAL, device)
}

pub fn cloud_shadow(device: &wgpu::Device) -> Option<CloudShadowBinding> {
    read_in(&CLOUD, device)
}

/// The live solve's whole-level sun map of the static world
/// (`live_bounce::LiveBounce`, `MAP_EDGE` texels, `Depth32Float`).
#[derive(Clone, Debug)]
pub struct FarMap {
    pub view: wgpu::TextureView,
    /// The direction it was drawn towards.
    pub towards: [f32; 3],
    /// World to x, y in -1..1 and depth 0..1 (`live_bounce::map_rows`).
    pub rows: [[f32; 4]; 4],
    pub bias: f32,
}

/// What the live solve of the BSP drawn gives the air
/// (`live_bounce::LiveBounce::plan`).
#[derive(Clone, Debug)]
pub struct LiveSun {
    /// The fit's sun colour `k`, page units, at strength 1.
    pub colour: [f32; 3],
    /// The sky fill's radiance: the clusters' flat skies' mean over pi,
    /// times `gi.sky`.
    pub sky: [f32; 3],
    pub far: Option<FarMap>,
}

static LIVE: Mutex<Vec<(wgpu::Device, LiveSun)>> = Mutex::new(Vec::new());

/// Notes (or with `None`, clears) the live solve's sun for `device`.
pub fn note_live_sun(device: &wgpu::Device, live: Option<LiveSun>) {
    offer_in(&LIVE, device, live);
}

/// Clears every device's live sun: the BSP that gave it went.
pub fn retire_live_sun() {
    LIVE.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

pub fn live_sun(device: &wgpu::Device) -> Option<LiveSun> {
    read_in(&LIVE, device)
}

// ------------------------------------------------------------------ status

/// What `lighting.state`'s `volumes` says of the last grid drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Status {
    pub grid: [u32; 3],
    /// Grids drawn in the last walk (one a game view; one a two-eye draw).
    pub grids: u32,
    pub lights: u32,
    pub history: bool,
    pub sun: bool,
    pub far_map: bool,
    pub aerial: bool,
    pub cloud_shadow: bool,
    /// The last grid was a two-eye draw's.
    pub vr: bool,
}

struct Walked {
    /// Game views the apply pass drew over in this walk.
    views: Vec<u8>,
    status: Option<Status>,
    grids: u32,
}

static WALKED: Mutex<Walked> = Mutex::new(Walked { views: Vec::new(), status: None, grids: 0 });

/// A walk starts (`frame_graph`): no view has its grid yet.
pub fn note_walk() {
    let mut w = WALKED.lock().unwrap_or_else(|e| e.into_inner());
    w.views.clear();
    w.grids = 0;
}

/// Game view `view` took the apply pass; `built` the status of a grid this
/// call built (`None`: it read a grid an earlier eye built).
pub fn note_drawn(view: u8, built: Option<Status>) {
    let mut w = WALKED.lock().unwrap_or_else(|e| e.into_inner());
    if !w.views.contains(&view) {
        w.views.push(view);
    }
    if let Some(s) = built {
        w.grids += 1;
        w.status = Some(Status { grids: w.grids, ..s });
    }
}

/// Whether game view `view` took the apply pass in this walk: the clouds'
/// shafts then light the sky's pixels alone (`clouds.wgsl`, `fs_composite`).
pub fn drawn(view: u8) -> bool {
    WALKED.lock().unwrap_or_else(|e| e.into_inner()).views.contains(&view)
}

/// The last grid's status; `None` before any is drawn.
pub fn status() -> Option<Status> {
    WALKED.lock().unwrap_or_else(|e| e.into_inner()).status
}

/// Clears [`status`]: a map went.
pub fn retire() {
    let mut w = WALKED.lock().unwrap_or_else(|e| e.into_inner());
    w.status = None;
    w.views.clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn camera() -> RenderCamera {
        RenderCamera {
            position: [1.0, 2.0, 3.0],
            forward: [1.0, 0.0, -0.2],
            up: [0.0, 0.0, 1.0],
            fov: 1.2,
            projection_xy: None,
            viewport: [0, 0, 720, 1280],
            near: 0.05,
            far: 1000.0,
        }
    }

    #[test]
    fn a_wide_view_has_the_paper_grid_and_a_cover_more_rows() {
        let g = GridCamera::of(&camera()).unwrap();
        assert_eq!(grid_size(&g), [160, 90, 64]);
        let square = GridCamera { proj: [1.0, 1.0, 0.0, 0.0], ..g };
        assert_eq!(grid_size(&square), [160, 160, 64], "a square cover: as many rows as columns");
        let tall = GridCamera { proj: [4.0, 1.0, 0.0, 0.0], ..g };
        assert_eq!(grid_size(&tall)[1], ROWS.1);
        assert_eq!((g.near, g.far), (NEAR, REACH), "the grid's reach, not the camera's planes");
    }

    #[test]
    fn slices_are_exponential_and_invert() {
        let (n, f) = (0.1, 400.0);
        assert!((slice_depth(0.0, n, f) - n).abs() < 1e-6);
        assert!((slice_depth(1.0, n, f) - f).abs() < 1e-2);
        let ratio = |k: f32| slice_depth((k + 1.0) / 64.0, n, f) / slice_depth(k / 64.0, n, f);
        assert!((ratio(3.0) - ratio(40.0)).abs() < 1e-4, "each slice the last's times one ratio");
        for z in [0.3, 2.0, 50.0, 399.0] {
            assert!((slice_depth(depth_slice(z, n, f), n, f) - z).abs() < z * 1e-4);
        }
    }

    /// A froxel's world point comes back to where it was taken, and its
    /// view depth is the slice's.
    #[test]
    fn a_froxel_round_trips_through_the_grid() {
        let c = camera();
        let g = GridCamera::of(&c).unwrap();
        for at in [[0.5, 0.5, 0.5], [0.1, 0.9, 0.2], [0.95, 0.05, 0.99]] {
            let p = g.world(at);
            let back = g.at(p).unwrap();
            for i in 0..3 {
                assert!((back[i] - at[i]).abs() < 1e-3, "{at:?} -> {back:?}");
            }
            assert!((c.depth_of(p) - slice_depth(at[2], g.near, g.far)).abs() < 1e-2);
        }
        let (_, centre) = c.ray([0.0, 0.0]);
        let p = g.world([0.5, 0.5, 0.5]);
        let d = unit(std::array::from_fn(|i| p[i] - c.position[i])).unwrap();
        assert!(dot(d, centre) > 0.9999, "the grid's centre is the camera's centre ray");
        assert_eq!(g.at(c.position), None, "the eye is behind the first slice");
    }

    #[test]
    fn the_jitter_walks_every_froxel_depth_without_the_clock() {
        assert_eq!(jitter(0), [0.0; 3]);
        assert_eq!(jitter(7), jitter(7));
        let mut z: Vec<f32> = (0..8).map(|f| jitter(f)[2]).collect();
        z.sort_by(f32::total_cmp);
        let widest = z.windows(2).map(|w| w[1] - w[0]).fold(0.0, f32::max);
        assert!(widest < 0.25, "eight frames leave no quarter of a froxel unsampled: {z:?}");
    }

    /// The blocks are the shader's sizes: 24 rows and 16 lights of 6.
    #[test]
    fn the_blocks_are_the_shaders_sizes() {
        assert_eq!(std::mem::size_of::<VolLight>(), 96);
        assert_eq!(std::mem::size_of::<GridBlock>(), 16 * (24 + 6 * MAX_LIGHTS));
        assert_eq!(std::mem::size_of::<ApplyBlock>(), 16 * 8);
        assert_eq!(std::mem::size_of::<crate::sun_world::SunBlock>(), 16 * 27, "VolSun mirrors the sun block");
        assert_eq!(crate::sun_world::CASCADES, 3, "VolSun reads three cascades");
    }

    #[test]
    fn the_block_takes_the_sun_the_dials_and_the_lights() {
        let g = GridCamera::of(&camera()).unwrap();
        let light = VolLight { pos_radius: [0.0, 0.0, 0.0, 2.0], ..VolLight::default() };
        let inputs = Inputs {
            dials: Dials { density: 2.0, ..Dials::default() },
            to_sun: Some([0.0, 0.6, 0.8]),
            cascades: true,
            live: Some(LiveSun { colour: [2.0, 1.0, 0.5], sky: [0.1, 0.2, 0.3], far: None }),
            strength: 0.5,
            lights: vec![light; 20],
            ..Inputs::default()
        };
        let b = grid_block(&g, [160, 90, 64], 3, None, &inputs);
        assert_eq!(b.size, [160, 90, 64, MAX_LIGHTS as u32], "the lights held at the cap");
        assert_eq!(b.medium[0], 2.0 * DENSITY);
        assert_eq!(b.jitter[3], 0.0, "no history, no weight");
        assert_eq!(b.flags, [1, 0, 0, 0]);
        assert_eq!(&b.sun[..3], &[0.0, 0.6, 0.8]);
        assert_eq!(&b.sun_colour, &[1.0, 0.5, 0.25, 0.0], "k times the strength; no whole-level map");
        assert_eq!(b.sky, [0.1, 0.2, 0.3, LAMP_GAIN]);
        let held = grid_block(&g, [160, 90, 64], 4, Some(&g), &inputs);
        assert_eq!((held.jitter[3], held.flags[3]), (0.9, 1));
        let night = grid_block(&g, [160, 90, 64], 3, None, &Inputs { to_sun: Some([1.0, 0.0, -0.2]), ..inputs.clone() });
        assert_eq!(&night.sun_colour[..3], &[0.0; 3], "a sun under the horizon lights no air");
        let none = grid_block(&g, [160, 90, 64], 3, None, &Inputs { to_sun: None, ..inputs });
        assert_eq!(none.sun[3], 0.0);
    }

    /// A sphere light keeps its volume; a cone its frustum's planes; a dark
    /// light or one with no volume is left out.
    #[test]
    fn a_light_takes_its_volume() {
        use frame_scene::LightCandidate;
        let candidate = |volume, colour: [f32; 3]| Light {
            candidate: Some(LightCandidate {
                position: [5.0, 0.0, 1.0],
                forward: [1.0, 0.0, 0.0],
                up: [0.0, 0.0, 1.0],
                colour_a: colour,
                colour_b: colour,
                intensity: 2.0,
                bounds: ([5.0, 0.0, 1.0], 3.0),
                owner: None,
                definition_kind: 0,
                volume,
                view_eligible: Some(true),
                priority: Some(1.0),
                weight: 1.0,
                gel_bitmap: None,
                gel_shader: None,
                constants: None,
            }),
            ..Default::default()
        };
        let sphere = candidate(Some(LightVolume::Sphere { origin: [5.0, 0.0, 1.0], radius: 3.0 }), [0.5, 0.25, 1.0]);
        let l = light_of(&sphere, Some(4)).unwrap();
        assert_eq!(l.pos_radius, [5.0, 0.0, 1.0, 3.0]);
        assert_eq!(l.colour_kind, [1.0, 0.5, 2.0, 0.0]);
        assert_eq!(l.info[1], 5.0, "the record plus one");
        assert_eq!(light_of(&sphere, None).unwrap().info[1], 0.0);
        let cone = candidate(
            Some(LightVolume::Projected { kind: crate::cone_shadows::FRUSTUM, origin: [4.0, 0.0, 1.0], axis: [1.0, 0.0, 0.0], near: 0.1, far: 10.0, far_extent: [2.0, 1.0] }),
            [1.0; 3],
        );
        let c = light_of(&cone, None).expect("a frustum light is a cone");
        assert_eq!(c.colour_kind[3], 1.0);
        assert!(c.info[0] > c.axis_near[3] && c.pos_radius[3] >= c.info[0]);
        assert!((c.axis_near[0] - 1.0).abs() < 1e-6);
        assert_eq!(light_of(&candidate(None, [1.0; 3]), None), None);
        assert_eq!(light_of(&candidate(Some(LightVolume::Sphere { origin: [0.0; 3], radius: 1.0 }), [0.0; 3]), None), None);
    }

    #[test]
    fn the_dials_hold_their_ranges_and_gate_dynamic() {
        set_g(3.0);
        set_history(f32::NAN);
        set_density(-1.0);
        let d = dials();
        assert_eq!((d.g, d.history, d.density), (0.95, 0.9, 0.0));
        assert!(runs(Lighting::Dynamic));
        for other in [Lighting::Retail, Lighting::Vibey] {
            assert!(!runs(other), "{other:?} keeps its look");
        }
        set_on(0.0);
        assert!(!runs(Lighting::Dynamic));
        set_on(1.0);
        set_g(0.7);
        set_density(1.0);
        assert_eq!(dials(), Dials::default());
    }

    #[test]
    fn the_apply_block_names_its_lut() {
        let g = GridCamera::of(&camera()).unwrap();
        let b = apply_block(&g, 1000.0, [0.0, 0.0, 1280.0, 720.0], None, 5);
        assert_eq!(b.depth, [1000.0, SKY_DEPTH, 1.0, 5.0]);
        assert_eq!(b.aerial, [0.0, 0.0, 0.0, 0.0], "no LUT");
    }

    #[test]
    fn the_shaders_validate() {
        shaders::validate(&crate::volumes_gpu::source()).expect("volumes WGSL");
    }
}
