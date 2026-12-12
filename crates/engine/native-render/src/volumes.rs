//! Lighting Dynamic's volumetrics (docs/engine/native-render/lighting/dynamic-live-gi.md,
//! "Haze and shafts", slice 3): one froxel grid a view carries the sun's
//! shafts and the chosen lights' volumes, composited over the scene after
//! the view's last opaque op, before its transparents.
//!
//! | Piece | Where |
//! |---|---|
//! | The grid: size, mixed slice spacing, the grid camera | [`grid_size`], [`Spacing`], [`slice_depth`], [`GridCamera`] |
//! | The jitter and dither: spatiotemporal blue noise | [`NOISE`], [`noise`], `scripts/stbn.c` |
//! | What the passes read: the block, the lights, the planar fog | [`GridBlock`], [`VolLight`], [`light_of`], [`planar_row`] |
//! | The passes: tiles, froxels (visibility history, light, integration), apply | `volumes.wgsl`, [`crate::volumes_gpu`] |
//! | The visibility history's weight, by time | [`history_weight`] |
//! | Where they run: one stage a game view | `frame_graph::volumes` |
//! | The dials (`vol.*`) | [`set_on`] and the setters after it |
//! | Slice 2's seams: the aerial LUT, the cloud shadow map | [`AerialBinding`], [`CloudShadowBinding`] |
//! | The live solve's sun colour, sky fill, whole-level sun map, roof map and floor | [`LiveSun`] |
//!
//! The sun is the view's own: its cascades and block
//! (`sun_world::SunShared`, written by the world stage ahead of the view's
//! passes) near the eye, the live solve's whole-level sun map of the static
//! world past them, so a beam keeps its shape with the sun off screen. In a
//! two-eye draw one grid over both eyes' cover (`immersive::cover`) is
//! built by the first eye's walk and read by both, under `vol.vr`.
//!
//! Nothing here runs under Retail: [`runs`]. Evolved (`Lighting::Vibey`) and
//! Dynamic draw the one grid (docs/engine/native-render/lighting/clouds-sun-fog.md,
//! "One fog"); Dynamic alone adds the atmosphere's aerial haze.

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
/// Slices in depth, in [`slice_depth`]'s mixed spacing from [`NEAR`] to
/// [`REACH`].
pub const SLICES: u32 = 64;
/// Slices a doubling of `exp2` holds in the mixed spacing (Unreal's
/// `DepthDistributionScale`): 14 puts the first slice's far side about a
/// unit out and keeps 9 slices inside 10 units.
pub const SPREAD: f32 = 14.0;
/// The first slice's near depth, world units.
pub const NEAR: f32 = 0.1;
/// The last slice's far depth, world units (or the camera's far plane,
/// if nearer). A Halo 2 level is under 400 units across.
pub const REACH: f32 = 400.0;
/// The air's density a world unit at `vol.density` 1 (extinction, all of
/// it scattering): a tenth of the light lost over 70 units. **Guess**.
pub const DENSITY: f32 = 0.0015;
/// The level's planar fog's density a world unit at its full depth under
/// its plane, at `vol.planar` 1: a tenth lost over 2 units. **Guess**.
pub const PLANAR_DENSITY: f32 = 0.05;
/// The roof taps' distance from the froxel's point, world units: the haze
/// a step from a window or an eave sees part of the sky.
pub const ROOF_TAPS: f32 = 2.0;
/// The lights the grid takes: Vibey's chosen lights' cap.
pub const MAX_LIGHTS: usize = crate::light_choice::LIT_CAP;
/// The integrated volume's format: rgb the in-scatter to a slice's far
/// side, a the transmittance.
pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// The visibility volume's format (two, for its history): r the sun's, g
/// the sky's, b 1 where the texel holds this frame's (0: no history).
/// R16Float and Rg16Float are not WebGPU storage formats; 8 bits a channel
/// with a dithered write hold a visibility.
pub const VISIBILITY_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// A stored W-buffer depth from which a pixel is the sky.
pub const SKY_DEPTH: f32 = 0.9999;
/// The spatiotemporal blue-noise mask (Wolfe et al. 2022): 64 x 64 texels,
/// 16 frames, a byte each, x fastest (`scripts/stbn.c`).
pub const NOISE: &[u8; 65536] = include_bytes!("stbn_64x64x16.bin");
/// The heaviest history weight a frame takes.
pub const HISTORY_CAP: f32 = 0.98;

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
static LAMPS: Dial = Dial::new(150.0);
static SKY: Dial = Dial::new(1.0);
static HISTORY: Dial = Dial::new(0.1);
static HEIGHT: Dial = Dial::new(40.0);
static PLANAR: Dial = Dial::new(1.0);
static VR: Dial = Dial::new(0.0);

/// `vol.on`: 1 the grid draws under Dynamic, 0 off.
pub fn set_on(v: f32) {
    ON.set(if v >= 0.5 { 1.0 } else { 0.0 }, 0.0, 1.0);
}

/// `vol.density`: the air's density over [`DENSITY`], 0 to 16.
pub fn set_density(v: f32) {
    DENSITY_SCALE.set(v, 0.0, 16.0);
}

/// `vol.g`: the medium's Henyey-Greenstein anisotropy, -0.95 to 0.95.
pub fn set_g(v: f32) {
    G.set(v, -0.95, 0.95);
}

/// `vol.sun`: the sun's light in the air, 0 to 8.
pub fn set_sun(v: f32) {
    SUN.set(v, 0.0, 8.0);
}

/// `vol.lamps`: the chosen lights' light in the air over the irradiance
/// they give a surface, 0 to 256.
pub fn set_lamps(v: f32) {
    LAMPS.set(v, 0.0, 256.0);
}

/// `vol.sky`: the sky's fill in the air, 0 to 4.
pub fn set_sky(v: f32) {
    SKY.set(v, 0.0, 4.0);
}

/// `vol.history`: the visibility history's time constant, seconds, 0
/// (none: a capture is one frame) to 1.
pub fn set_history(v: f32) {
    HISTORY.set(v, 0.0, 1.0);
}

/// `vol.height`: the haze's height scale over the level's floor, world
/// units (0: even at every height), 0 to 1000.
pub fn set_height(v: f32) {
    HEIGHT.set(v, 0.0, 1000.0);
}

/// `vol.planar`: the level's planar fog in the air over
/// [`PLANAR_DENSITY`], 0 to 16.
pub fn set_planar(v: f32) {
    PLANAR.set(v, 0.0, 16.0);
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
    /// Seconds.
    pub history: f32,
    pub height: f32,
    pub planar: f32,
    pub vr: bool,
}

impl Default for Dials {
    fn default() -> Self {
        Self { on: true, density: 1.0, g: 0.7, sun: 1.0, lamps: 150.0, sky: 1.0, history: 0.1, height: 40.0, planar: 1.0, vr: false }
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
        height: HEIGHT.get(),
        planar: PLANAR.get(),
        vr: VR.get() >= 0.5,
    }
}

/// Whether the grid draws for a frame of `lighting`: Evolved or Dynamic
/// with `vol.on`; Retail keeps the game's own fog.
pub fn runs(lighting: Lighting) -> bool {
    matches!(lighting, Lighting::Vibey | Lighting::Dynamic) && dials().on
}

/// The history's weight for a frame `dt` seconds after the last, with
/// time constant `tau` seconds: `exp(-dt / tau)`, so the look is the same
/// at 30, 60 or 120 Hz. 0 with no time constant; at most [`HISTORY_CAP`].
pub fn history_weight(tau: f32, dt: f32) -> f32 {
    if !(tau > 0.0) || !dt.is_finite() {
        return 0.0;
    }
    (-dt.max(0.0) / tau).exp().min(HISTORY_CAP)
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
    /// depth), up (w the spacing's exponent `e`), forward (w its offset
    /// `o`), the projection ([`Spacing`]).
    pub fn rows(&self) -> [[f32; 4]; 5] {
        let v = |a: [f32; 3], w: f32| [a[0], a[1], a[2], w];
        let s = Spacing::of(self.near, self.far);
        [v(self.eye, self.near), v(self.right, self.far), v(self.up, s.e), v(self.forward, s.o), self.proj]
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

/// Unreal's mixed slice spacing between `near` and `far`: view depth
/// `z = (exp2(t * e) - o) / b` at slice coordinate `t`, with
/// `e = SLICES / SPREAD`, `o = (far - near * exp2(e)) / (far - near)` and
/// `b = (1 - o) / near`, so `t` 0 is `near` and 1 is `far`. Exponential far
/// out, near linear by the eye: no slices spent inside the first unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spacing {
    pub e: f32,
    pub o: f32,
    pub b: f32,
}

impl Spacing {
    pub fn of(near: f32, far: f32) -> Self {
        let e = SLICES as f32 / SPREAD;
        let o = (far - near * e.exp2()) / (far - near);
        Self { e, o, b: (1.0 - o) / near }
    }
}

/// The view depth at slice coordinate `t` (0 the near side of the first
/// slice, 1 the far side of the last), in [`Spacing`].
pub fn slice_depth(t: f32, near: f32, far: f32) -> f32 {
    let s = Spacing::of(near, far);
    ((t * s.e).exp2() - s.o) / s.b
}

/// The slice coordinate of view depth `z`, [`slice_depth`]'s inverse.
pub fn depth_slice(z: f32, near: f32, far: f32) -> f32 {
    let s = Spacing::of(near, far);
    (z * s.b + s.o).max(1e-6).log2() / s.e
}

/// The blue-noise mask's value at texel `(x, y)` of frame `t`, 0..1, as
/// `volumes.wgsl`'s `stbn` reads it.
pub fn noise(x: u32, y: u32, t: u32) -> f32 {
    let i = ((t % 16) * 64 + y % 64) * 64 + x % 64;
    (f32::from(NOISE[i as usize]) + 0.5) / 256.0
}

/// The level's planar fog in the air, from the view's fog block (the
/// plane `c[13]` holds, `frame_scene::ViewFog::constants`): the row whose
/// `dot(xyz, p) + w` is a point's depth under the plane over the fog's
/// depth. `None` where the view is in no fog plane's cluster (`+0xac` 0)
/// or the plane is degenerate. The sign (positive under the plane) is
/// read from the retail shaders' use of `c[13]`, not run: **Guess**.
pub fn planar_row(fog: &frame_scene::ViewFog) -> Option<[f32; 4]> {
    let [a, b, c, w] = fog.plane;
    let scale = fog.plane_scale;
    let live = fog.copied[1] > 0.0 && scale > 1e-4 && (a * a + b * b + c * c) > 1e-8;
    (live && [a, b, c, w, scale].iter().all(|v| v.is_finite())).then(|| [-a / scale, -b / scale, -c / scale, w / scale])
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
    /// x a cone's far depth, y the local shadow record plus 1 (never 0:
    /// [`light_of`] leaves out a light with no record).
    pub info: [f32; 4],
}

/// `light` in the air: a sphere by its volume, a cone as Vibey lighting
/// fits it (`cone_shadows::Cone::of`), its colour A times its intensity,
/// `record` its local shadow's record (`local_shadows::Published::slot`).
/// `None` for a light with no volume, a shape that is neither, or no
/// colour, and for a light with no local shadow record: the air has no
/// other test of what a lamp sees, so an unshadowed lamp would light the
/// air through every wall in its reach (dynamic-live-gi.md, "Lamp
/// volumes": a lamp inside a base glowing in the air outside it).
pub fn light_of(light: &Light, record: Option<u32>) -> Option<VolLight> {
    let record = record?;
    let c = light.candidate.as_ref()?;
    let colour = c.colour_a.map(|x| x * c.intensity.max(0.0));
    if !colour.iter().all(|x| x.is_finite()) || colour.iter().all(|&x| x <= 0.0) {
        return None;
    }
    let record = (record + 1) as f32;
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
    /// x the build count (the blue noise's frame), w the visibility
    /// history's weight ([`history_weight`]).
    pub jitter: [f32; 4],
    /// Density a unit, g, the sun's scale, the sky fill's scale.
    pub medium: [f32; 4],
    /// xyz towards the sun, w 1 when it lights the air.
    pub sun: [f32; 4],
    /// rgb the sun's light, w 1 when the whole-level map holds this sun.
    pub sun_colour: [f32; 4],
    /// rgb the sky fill's radiance, w the lamps' scale (`vol.lamps`).
    pub sky: [f32; 4],
    /// Cascades live, local shadows bound, a cloud map bound, the history holds.
    pub flags: [u32; 4],
    /// The whole-level sun map's u, v, depth rows, then x its depth bias.
    pub far: [[f32; 4]; 4],
    /// The cloud shadow map's u and v rows, then x its optical depth's scale.
    pub cloud: [[f32; 4]; 3],
    /// Last frame's [`GridCamera::rows`].
    pub prev: [[f32; 4]; 5],
    /// x the haze's floor z, y one over its height scale (0 even), z the
    /// planar fog's density.
    pub haze: [f32; 4],
    /// The planar fog's row ([`planar_row`]).
    pub planar: [f32; 4],
    /// The roof map's u, v, depth rows, then x its bias, y 1 bound, z the
    /// taps' distance ([`ROOF_TAPS`]).
    pub roof: [[f32; 4]; 4],
    /// x 1 when the tile pass gives this view's farthest depths.
    pub tiles: [u32; 4],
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
    /// The painted sky's tint for the live sun (`atmosphere::SkyTint`,
    /// read by `fs_sky_tint`), rgb each: the zenith's (w the dome's share,
    /// `SkyTint::dome`), the horizon's three
    /// rows towards the sun and three away from it, the glow round it, the
    /// night's floor (w 1 when the tint is drawn), and towards the sun
    /// (xyz) with the repaint's share (w), then the sun's disc: its
    /// colour (rgb, `atmosphere::sun_disc` before the profile) and radius
    /// in radians (w).
    pub sky: [[f32; 4]; 11],
    /// The 3D sky's bodies (`sky_bodies::rows`, read by `fs_sky_bodies`
    /// and `fs_sun_disc`): count 0 under the original sky. [`apply_block`]
    /// leaves it empty; the frame sets it (`volumes_gpu`).
    pub bodies: [[f32; 4]; crate::sky_bodies::ROWS],
}

/// The view's block: `camera` the view's lens (each eye's own in a
/// two-eye draw), `far` its far plane, `tint` the painted sky's tint
/// (`None`: the sky as painted, no tint pass).
pub fn apply_block(
    camera: &GridCamera, far: f32, rect: [f32; 4], aerial: Option<&AerialBinding>, frame: u64,
    tint: Option<&crate::atmosphere::SkyTint>,
) -> ApplyBlock {
    let rgb = |c: [f32; 3], w: f32| [c[0], c[1], c[2], w];
    let sky = tint.map_or([[0.0; 4]; 11], |t| {
        [
            rgb(t.zenith, if crate::day_cycle::sky_3d() { t.dome } else { 1.0 }),
            // w: 1 when the sky has a stars part (`sky_bodies::stars`): only
            // then does the night's dome take the stars' gain and twinkle.
            rgb(t.toward[0], if crate::sky_bodies::stars() { 1.0 } else { 0.0 }),
            // w: the star cut (`sky_compose::star_cut_now`) with a stars part, else 0
            // (`fs_sky_star_cut`, `sky_k`).
            rgb(t.toward[1], if crate::sky_bodies::stars() { crate::sky_compose::star_cut_now() } else { 0.0 }),
            rgb(t.toward[2], 0.0),
            rgb(t.away[0], 0.0),
            rgb(t.away[1], 0.0),
            rgb(t.away[2], 0.0),
            // w: the game clock in seconds, wrapped (`sky_compose::clock`), the stars'
            // scintillation's time.
            rgb(t.glow, crate::sky_compose::clock(crate::sun_live::game_tick())),
            rgb(t.floor, 1.0),
            rgb(t.to_sun, t.repaint.clamp(0.0, 1.0)),
            rgb(t.light.map(|k| k * crate::atmosphere::DISC_PEAK), crate::atmosphere::disc_radius()),
        ]
    });
    crate::sky_compose::note(|s| s.block_w = tint.map(|t| if crate::day_cycle::sky_3d() { t.dome } else { 1.0 }));
    ApplyBlock {
        camera: camera.rows(),
        rect,
        depth: [far, SKY_DEPTH, aerial.map_or(1.0, |a| a.reach), (frame % 4096) as f32],
        aerial: [0.0, 0.0, if aerial.is_some() { 1.0 } else { 0.0 }, aerial.map_or(0.0, |a| a.share.clamp(0.0, 1.0))],
        sky,
        bodies: [[0.0; 4]; crate::sky_bodies::ROWS],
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
    /// The live solve's sun, sky and maps, and the live sun's strength.
    pub live: Option<LiveSun>,
    pub strength: f32,
    pub cloud: Option<CloudShadowBinding>,
    /// Local shadows are bound (`local_shadows::published`).
    pub local: bool,
    pub lights: Vec<VolLight>,
    /// The view's planar fog ([`planar_row`]).
    pub planar: Option<[f32; 4]>,
    /// A cloud layer lowered to the ground, as fog ([`crate::cloud_fog`]).
    pub ground_fog: Option<crate::cloud_fog::GroundFog>,
    /// The painted sky's mean tint now (`atmosphere::sky_mean_tint`: 1 at
    /// the authored sun, the night's floor after dark, warm and dim at
    /// dusk), which the haze's sky fill follows where no live solve gives
    /// the sky; `None` is 1.
    pub sky_tint: Option<[f32; 3]>,
}

/// The haze's sky fill with no live solve, at the authored sun.
pub const NO_SOLVE_SKY: f32 = 0.2;

/// The sun's light where it is up: full from 3 degrees over the horizon,
/// none below it.
fn sun_height(to_sun: [f32; 3]) -> f32 {
    (to_sun[2] / 0.05).clamp(0.0, 1.0)
}

/// What a build knows of the frames before it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Built<'a> {
    /// The grid's builds so far (the blue noise's frame).
    pub frame: u64,
    /// Last frame's grid camera when its visibility is this one's history.
    pub prev: Option<&'a GridCamera>,
    /// Seconds since that build.
    pub dt: f32,
    /// The tile pass gives the farthest depths (a flat view).
    pub tiles: bool,
}

/// The grid's block for `camera`.
pub fn grid_block(camera: &GridCamera, size: [u32; 3], built: Built<'_>, inputs: &Inputs) -> GridBlock {
    let d = &inputs.dials;
    let lights = inputs.lights.len().min(MAX_LIGHTS);
    let weight = built.prev.map_or(0.0, |_| history_weight(d.history, built.dt));
    let mut b = GridBlock {
        camera: camera.rows(),
        size: [size[0], size[1], size[2], lights as u32],
        jitter: [(built.frame % 4096) as f32, 0.0, 0.0, weight],
        medium: [DENSITY * d.density, d.g, d.sun, d.sky],
        flags: [u32::from(inputs.cascades), u32::from(inputs.local), u32::from(inputs.cloud.is_some()), u32::from(built.prev.is_some())],
        prev: built.prev.map_or(camera.rows(), GridCamera::rows),
        tiles: [u32::from(built.tiles), 0, 0, 0],
        ..GridBlock::default()
    };
    let live = inputs.live.as_ref();
    // With no solve the fill is the authored sky's, times the painted
    // sky's tint now: it goes dark at night as the sky does (a fixed fill
    // lit the far haze blue after dark).
    let sky = live.map_or_else(|| inputs.sky_tint.unwrap_or([1.0; 3]).map(|k| NO_SOLVE_SKY * k.max(0.0)), |l| l.sky);
    b.sky = [sky[0], sky[1], sky[2], d.lamps];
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
    // The haze thins over the level's floor; even with no solve to give it.
    // A low cloud layer is more of the same haze, nearer the floor
    // ([`crate::cloud_fog`]): its density on top, its height scale blended
    // in by its share, standing on the ground it names when no solve gave
    // a floor.
    let ground = inputs.ground_fog.filter(|g| g.ground.is_finite() && g.boost > 0.0 && g.height > 0.0);
    b.medium[0] *= 1.0 + ground.map_or(0.0, |g| g.boost);
    let floor = live.and_then(|l| l.floor).or(ground.map(|g| g.ground)).filter(|f| f.is_finite());
    let height = ground.map_or(d.height, |g| if d.height > 0.0 { d.height + (g.height - d.height) * g.share } else { g.height });
    let fall = if height > 0.0 && floor.is_some() { 1.0 / height } else { 0.0 };
    let planar = inputs.planar.filter(|_| d.planar > 0.0);
    b.haze = [floor.unwrap_or(0.0), fall, planar.map_or(0.0, |_| PLANAR_DENSITY * d.planar), 0.0];
    b.planar = planar.unwrap_or([0.0; 4]);
    if let Some(r) = live.and_then(|l| l.roof.as_ref()) {
        b.roof = [r.rows[0], r.rows[1], r.rows[2], [r.bias, 1.0, ROOF_TAPS, 0.0]];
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
    /// The static world's depth from straight above (`towards` the
    /// zenith, `live_bounce::ROOF_EDGE` texels): the sky fill's visibility.
    /// `None` until a record has drawn it.
    pub roof: Option<FarMap>,
    /// The level's floor, world z (the surfels' lowest): the haze's height
    /// falloff starts there.
    pub floor: Option<f32>,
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
    /// Game views whose grid the walk plans ([`note_planned`]).
    planned: Vec<u8>,
    status: Option<Status>,
    grids: u32,
}

static WALKED: Mutex<Walked> = Mutex::new(Walked { views: Vec::new(), planned: Vec::new(), status: None, grids: 0 });

/// A walk starts (`frame_graph`): no view has its grid yet.
pub fn note_walk() {
    let mut w = WALKED.lock().unwrap_or_else(|e| e.into_inner());
    w.views.clear();
    w.planned.clear();
    w.grids = 0;
}

/// The walk plans game view `view`'s grid, which draws after the clouds
/// do (they sit in the scene's colour ahead of the air).
pub fn note_planned(view: u8) {
    let mut w = WALKED.lock().unwrap_or_else(|e| e.into_inner());
    if !w.planned.contains(&view) {
        w.planned.push(view);
    }
}

/// Whether the walk plans game view `view`'s grid ([`note_planned`]).
pub fn planned(view: u8) -> bool {
    WALKED.lock().unwrap_or_else(|e| e.into_inner()).planned.contains(&view)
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
    w.planned.clear();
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

    /// The mixed spacing meets its ends, inverts, and spends no slice
    /// inside the first unit: exponential far out, near linear by the eye
    /// (the research note's table, `SPREAD` 14).
    #[test]
    fn slices_are_mixed_and_invert() {
        let (n, f) = (NEAR, REACH);
        assert!((slice_depth(0.0, n, f) - n).abs() < 1e-5);
        assert!((slice_depth(1.0, n, f) - f).abs() < 1e-2);
        let edge = |k: u32| slice_depth(k as f32 / SLICES as f32, n, f);
        assert!(edge(1) > 0.9 && edge(1) < 1.1, "the first slice ends about a unit out: {}", edge(1));
        let inside = |d: f32| (1..=SLICES).filter(|&k| edge(k) <= d).count();
        assert_eq!(inside(10.0), 9);
        assert!((25..=29).contains(&inside(50.0)), "{}", inside(50.0));
        let ratio = |k: u32| edge(k + 1) / edge(k);
        assert!(ratio(1) > ratio(40) * 1.5, "near slices grow faster than far ones: not pure exponential");
        assert!((ratio(50) - ratio(60)).abs() < 5e-3, "far out each slice the last's times nearly one ratio");
        let thick = |z: f32| {
            let k = (1..=SLICES).find(|&k| edge(k) >= z).unwrap();
            edge(k) - edge(k - 1)
        };
        assert!(thick(200.0) < 11.0, "half the pure exponential's 25 units at 200: {}", thick(200.0));
        for z in [0.3, 2.0, 50.0, 399.0] {
            assert!((slice_depth(depth_slice(z, n, f), n, f) - z).abs() < z * 1e-3, "{z}");
        }
        // A near far plane keeps the spacing monotonic.
        let (n2, f2) = (0.1, 0.25);
        assert!((slice_depth(1.0, n2, f2) - f2).abs() < 1e-4);
        assert!((0..SLICES).all(|k| slice_depth((k + 1) as f32 / 64.0, n2, f2) > slice_depth(k as f32 / 64.0, n2, f2)));
        let s = Spacing::of(n, f);
        let rows = GridCamera::of(&camera()).unwrap().rows();
        assert_eq!((rows[2][3], rows[3][3]), (s.e, s.o), "the block carries the spacing");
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

    /// The mask is the generator's: every value 256 times in its 65536
    /// texels, each frame a full set, and a texel's neighbours in space and
    /// in time further from it than white noise's (85 of 255 on average).
    #[test]
    fn the_blue_noise_is_flat_and_blue_in_space_and_time() {
        let mut count = [0u32; 256];
        NOISE.iter().for_each(|&b| count[b as usize] += 1);
        assert!(count.iter().all(|&c| c == 256), "a flat histogram");
        let mean = |pairs: &mut dyn Iterator<Item = (u32, u32, u32, u32, u32, u32)>| {
            let (mut sum, mut n) = (0.0, 0.0);
            for (x, y, t, a, b, u) in pairs {
                sum += (noise(x, y, t) - noise(a, b, u)).abs() * 255.0;
                n += 1.0;
            }
            sum / n
        };
        let space = mean(&mut (0..64 * 64 * 16).map(|i| (i % 64, (i / 64) % 64, i / 4096, i % 64 + 1, (i / 64) % 64, i / 4096)));
        let time = mean(&mut (0..64 * 64 * 16).map(|i| (i % 64, (i / 64) % 64, i / 4096, i % 64, (i / 64) % 64, i / 4096 + 1)));
        assert!(space > 92.0, "spatial neighbours differ more than white noise's: {space}");
        assert!(time > 92.0, "temporal neighbours differ more than white noise's: {time}");
        assert_eq!(noise(64, 0, 16), noise(0, 0, 0), "the tile wraps in space and time");
        for t in 0..16 {
            let slice = &NOISE[t * 4096..(t + 1) * 4096];
            let m = slice.iter().map(|&b| f64::from(b)).sum::<f64>() / 4096.0;
            assert!((m - 127.5).abs() < 3.0, "frame {t}'s mean {m}");
        }
    }

    /// The history weight is a time constant: the same share of the
    /// visibility kept after the same time at any frame rate.
    #[test]
    fn the_history_weight_is_a_time_constant() {
        let after = |hz: f32| history_weight(0.1, 1.0 / hz).powf(hz * 0.2);
        assert!((after(30.0) - after(120.0)).abs() < 1e-3, "{} {}", after(30.0), after(120.0));
        assert!((history_weight(0.1, 1.0 / 60.0) - (-1.0f32 / 6.0).exp()).abs() < 1e-6);
        assert_eq!(history_weight(0.0, 0.016), 0.0, "0: a one-frame capture");
        assert_eq!(history_weight(1.0, 0.0), HISTORY_CAP, "never all history");
        assert_eq!(history_weight(0.1, f32::NAN), 0.0);
    }

    /// The blocks are the shader's sizes: 31 rows and 16 lights of 6.
    #[test]
    fn the_blocks_are_the_shaders_sizes() {
        assert_eq!(std::mem::size_of::<VolLight>(), 96);
        assert_eq!(std::mem::size_of::<GridBlock>(), 16 * (31 + 6 * MAX_LIGHTS));
        assert_eq!(std::mem::size_of::<ApplyBlock>(), 16 * (19 + crate::sky_bodies::ROWS));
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
            live: Some(LiveSun { colour: [2.0, 1.0, 0.5], sky: [0.1, 0.2, 0.3], far: None, roof: None, floor: Some(-3.0) }),
            strength: 0.5,
            lights: vec![light; 20],
            ..Inputs::default()
        };
        let first = Built { frame: 3, ..Built::default() };
        let b = grid_block(&g, [160, 90, 64], first, &inputs);
        assert_eq!(b.size, [160, 90, 64, MAX_LIGHTS as u32], "the lights held at the cap");
        assert_eq!(b.medium[0], 2.0 * DENSITY);
        assert_eq!(b.jitter, [3.0, 0.0, 0.0, 0.0], "the noise's frame; no history, no weight");
        assert_eq!(b.flags, [1, 0, 0, 0]);
        assert_eq!(b.tiles, [0; 4]);
        assert_eq!(&b.sun[..3], &[0.0, 0.6, 0.8]);
        assert_eq!(&b.sun_colour, &[1.0, 0.5, 0.25, 0.0], "k times the strength; no whole-level map");
        assert_eq!(b.sky, [0.1, 0.2, 0.3, 150.0], "vol.lamps alone scales the lamps");
        assert_eq!(b.haze, [-3.0, 1.0 / 40.0, 0.0, 0.0], "the floor and vol.height; no planar fog");
        assert_eq!(b.roof[3][1], 0.0, "no roof map: the sky is open");
        let held = grid_block(&g, [160, 90, 64], Built { frame: 4, prev: Some(&g), dt: 1.0 / 60.0, tiles: true }, &inputs);
        assert_eq!(held.flags[3], 1);
        assert!((held.jitter[3] - history_weight(0.1, 1.0 / 60.0)).abs() < 1e-6);
        assert_eq!(held.tiles[0], 1);
        let night = grid_block(&g, [160, 90, 64], first, &Inputs { to_sun: Some([1.0, 0.0, -0.2]), ..inputs.clone() });
        assert_eq!(&night.sun_colour[..3], &[0.0; 3], "a sun under the horizon lights no air");
        let none = grid_block(&g, [160, 90, 64], first, &Inputs { to_sun: None, ..inputs.clone() });
        assert_eq!(none.sun[3], 0.0);
        let even = grid_block(&g, [160, 90, 64], first, &Inputs { live: None, ..inputs.clone() });
        assert_eq!(even.haze[1], 0.0, "no floor known: the haze is even");
        let fog = grid_block(&g, [160, 90, 64], first, &Inputs { planar: Some([0.0, 0.0, -0.5, 2.0]), ..inputs.clone() });
        assert_eq!((fog.haze[2], fog.planar), (PLANAR_DENSITY, [0.0, 0.0, -0.5, 2.0]));
        // A cloud layer lowered to the ground is more haze near the floor.
        let low = crate::cloud_fog::GroundFog { ground: -3.0, boost: 6.0, height: 10.0, share: 1.0 };
        let cloudy = grid_block(&g, [160, 90, 64], first, &Inputs { ground_fog: Some(low), ..inputs.clone() });
        assert_eq!(cloudy.medium[0], 2.0 * DENSITY * 7.0, "the haze's density and the fog's");
        assert_eq!(cloudy.haze[..2], [-3.0, 1.0 / 10.0], "thinning over the fog's height at a full share");
        let half = grid_block(&g, [160, 90, 64], first, &Inputs { ground_fog: Some(crate::cloud_fog::GroundFog { share: 0.5, ..low }), ..inputs.clone() });
        assert_eq!(half.haze[1], 1.0 / 25.0, "half way between vol.height and the fog's");
        let no_solve = grid_block(&g, [160, 90, 64], first, &Inputs { live: None, ground_fog: Some(low), ..inputs.clone() });
        assert_eq!(no_solve.haze[..2], [-3.0, 0.1], "no solve: the fog stands on its own ground");
        // With no solve the sky fill follows the painted sky's tint: as
        // authored with none, the night's floor after dark.
        assert_eq!(&even.sky[..3], &[NO_SOLVE_SKY; 3], "no tint: the authored fill");
        let floor = [0.02, 0.025, 0.035];
        let dark = grid_block(&g, [160, 90, 64], first, &Inputs { live: None, sky_tint: Some(floor), ..inputs });
        assert_eq!(&dark.sky[..3], &floor.map(|k| NO_SOLVE_SKY * k), "the haze goes dark with the sky at night");
    }

    /// The planar fog's row is `c[13]`, the plane over its depth; none out
    /// of a fog plane's cluster.
    #[test]
    fn the_planar_fog_is_the_plane_c13_holds() {
        let fog = frame_scene::ViewFog { plane: [0.0, 0.0, 1.0, 5.0], plane_scale: 2.0, copied: [0.0, 1.0, 0.0], ..frame_scene::ViewFog::NONE };
        let row = planar_row(&fog).unwrap();
        let c13 = fog.constants([0.0; 3], [1.0, 0.0, 0.0])[1];
        assert_eq!(row, c13);
        let at = |z: f32| row[2] * z + row[3];
        assert_eq!((at(5.0), at(3.0)), (0.0, 1.0), "0 on the plane, 1 its depth under it");
        assert_eq!(planar_row(&frame_scene::ViewFog::NONE), None);
        assert_eq!(planar_row(&frame_scene::ViewFog { copied: [0.0; 3], ..fog }), None, "+0xac 0: no planar fog");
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
        let cone = candidate(
            Some(LightVolume::Projected { kind: crate::cone_shadows::FRUSTUM, origin: [4.0, 0.0, 1.0], axis: [1.0, 0.0, 0.0], near: 0.1, far: 10.0, far_extent: [2.0, 1.0] }),
            [1.0; 3],
        );
        let c = light_of(&cone, Some(0)).expect("a frustum light is a cone");
        assert_eq!(c.colour_kind[3], 1.0);
        assert_eq!(c.info[1], 1.0);
        assert!(c.info[0] > c.axis_near[3] && c.pos_radius[3] >= c.info[0]);
        assert!((c.axis_near[0] - 1.0).abs() < 1e-6);
        assert_eq!(light_of(&candidate(None, [1.0; 3]), Some(0)), None);
        assert_eq!(light_of(&candidate(Some(LightVolume::Sphere { origin: [0.0; 3], radius: 1.0 }), [0.0; 3]), Some(0)), None);
        // A lamp with no local shadow has nothing to tell the air behind a
        // wall from the air in front of it, so it lights no air: a lamp
        // inside a base no longer glows in the air outside its walls.
        assert_eq!(light_of(&sphere, None), None, "a sphere with no record lights no air");
        assert_eq!(light_of(&cone, None), None, "a cone with no record lights no air");
    }

    #[test]
    fn the_dials_hold_their_ranges_and_gate_dynamic() {
        set_g(3.0);
        set_history(f32::NAN);
        set_density(-1.0);
        set_lamps(1000.0);
        set_height(-5.0);
        let d = dials();
        assert_eq!((d.g, d.history, d.density, d.lamps, d.height), (0.95, 0.1, 0.0, 256.0, 0.0));
        set_lamps(150.0);
        set_height(40.0);
        assert!(runs(Lighting::Dynamic));
        assert!(runs(Lighting::Vibey), "Evolved draws the one fog Dynamic does");
        assert!(!runs(Lighting::Retail), "Retail keeps the game's fog");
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
        let b = apply_block(&g, 1000.0, [0.0, 0.0, 1280.0, 720.0], None, 5, None);
        assert_eq!(b.depth, [1000.0, SKY_DEPTH, 1.0, 5.0]);
        assert_eq!(b.aerial, [0.0, 0.0, 0.0, 0.0], "no LUT");
        assert_eq!(b.sky[8][3], 0.0, "no tint: the sky as painted");
        let t = crate::atmosphere::SkyTint { repaint: 0.5, floor: [0.1, 0.2, 0.3], ..crate::atmosphere::SkyTint::NONE };
        let b = apply_block(&g, 1000.0, [0.0, 0.0, 1280.0, 720.0], None, 5, Some(&t));
        assert_eq!((b.sky[8], b.sky[9]), ([0.1, 0.2, 0.3, 1.0], [1.0, 0.0, 0.0, 0.5]));
        // Row 0's w is the painted dome's share (`SkyTint::dome`): whole
        // with the 3D sky off.
        assert_eq!((b.sky[0], b.sky[7]), ([1.0, 1.0, 1.0, 1.0], [1.0, 1.0, 1.0, 0.0]));
    }

    #[test]
    fn the_shaders_validate() {
        shaders::validate(&crate::volumes_gpu::source()).expect("volumes WGSL");
    }
}
