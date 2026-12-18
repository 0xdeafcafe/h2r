//! Water surfaces drawn natively (docs/engine/native-render/water.md):
//! a game-neutral port of Halo 3's water shader (`rmw `), tessellated,
//! displaced by its wave arrays, lit, refracting the scene behind it,
//! reflecting its cube or, under the Reflections row, the frame's mirrors
//! and probe.
//!
//! The input is a [`level_packs::water_pack::Pack`]: surfaces of triangles
//! whose vertices carry the water's own values, and the looks (options,
//! values, maps by texture pack key) they draw with. Nothing here names a
//! game: the light a surface reads comes from its game's adapter as WGSL
//! ([`Light`]); Halo 3's is `h3_render::water`.
//!
//! - [`tessellate`] splits each triangle into `level²` uniformly;
//!   [`edges::tessellate_for`] splits per edge by distance from the eye
//!   (retail's `water_tessellation`), which the GPU copy remakes as the eye
//!   moves ([`gpu::Water::retessellate`]).
//! - [`look_block`] is the per-frame uniform: the look's values with its
//!   animation stepped to `time`.
//! - [`reference`] is the CPU copy of the shader's maths the WGSL follows.
//! - [`under`] is the underwater view: the full-screen fog stage and the
//!   values the surface seen from below reads.
//! - [`gpu::Water`] holds the buffers, maps and pipelines and records a
//!   view's draw.

pub mod edges;
pub mod gpu;
mod mirror;
pub mod reference;
pub mod ripple;
pub mod sim;
pub mod under;

use level_packs::water_pack::{Look, Pack, Surface, Vertex, param};

/// The shader (`water.wgsl`): after `family::VIEW`, the light's WGSL and
/// the reflections' declarations (`shaders::psh::ssr`).
pub const WGSL: &str = include_str!("water.wgsl");

/// Generated sheets with no persistent mirror plane can opt into reflecting
/// the water pass's own scene copy, with their cube as the off-screen sky.
pub const SCENE_REFLECTION_LOOK: &str = "generated/scene_reflection";
/// A generated sea with a shallow, breaking edge over the beach.
pub const COAST_LOOK: &str = "generated/coast";
/// A draw-only continuation of the open sea at clear depth.
pub const COAST_BACKDROP_LOOK: &str = "generated/coast_backdrop";

/// The most triangles the tessellated water of a level takes: the level
/// of every surface is the largest that keeps under it ([`level_for`]).
pub const TRIANGLE_BUDGET: usize = 600_000;

/// The most a triangle is split along an edge: retail's tessellation
/// factor's cap (`c254.x`, 15).
pub const MAX_LEVEL: u32 = 15;

/// How far, in world units, a fragment may be from a lake mirror's height
/// and still read it: the waves' reach above and below the plane.
pub const MIRROR_REACH: f32 = 0.5;

/// A vertex as the water's vertex stage reads it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuVertex {
    pub position: [f32; 3],
    pub uv: [f32; 2],
    pub normal: [f32; 3],
    pub tangent: [f32; 3],
    pub binormal: [f32; 3],
    pub lightmap: [f32; 2],
    /// The water's values the shader reads: the wave amplitude, the
    /// depth, the global shape's coordinates ([`Vertex::water`] 0, 1, 6,
    /// 7).
    pub water: [f32; 4],
}

impl GpuVertex {
    fn of(v: &Vertex) -> Self {
        Self {
            position: v.position,
            uv: v.uv,
            normal: v.normal,
            tangent: v.tangent,
            binormal: v.binormal,
            lightmap: v.lightmap,
            water: [v.water[0], v.water[1], v.water[6], v.water[7]],
        }
    }

    fn lerp(a: &Self, b: &Self, t: f32) -> Self {
        fn l<const N: usize>(a: [f32; N], b: [f32; N], t: f32) -> [f32; N] {
            std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
        }
        Self {
            position: l(a.position, b.position, t),
            uv: l(a.uv, b.uv, t),
            normal: l(a.normal, b.normal, t),
            tangent: l(a.tangent, b.tangent, t),
            binormal: l(a.binormal, b.binormal, t),
            lightmap: l(a.lightmap, b.lightmap, t),
            water: l(a.water, b.water, t),
        }
    }
}

/// The split level that keeps `triangles` source triangles under
/// [`TRIANGLE_BUDGET`] once each is split into `level²`, 1 to
/// [`MAX_LEVEL`].
pub fn level_for(triangles: usize) -> u32 {
    if triangles == 0 {
        return 1;
    }
    let l = ((TRIANGLE_BUDGET / triangles) as f64).sqrt().floor() as u32;
    l.clamp(1, MAX_LEVEL)
}

/// `surface` split uniformly: each triangle into `level²`, its points at
/// barycentric steps of `1 / level`. A point on an edge is made from that
/// edge's two vertices in the order of their indices, so the two
/// triangles that share the edge make it bit for bit alike and the
/// displaced surface has no cracks. Vertices are per triangle; the
/// indices are 32-bit.
pub fn tessellate(surface: &Surface, level: u32) -> (Vec<GpuVertex>, Vec<u32>) {
    let n = level.max(1);
    let per_tri = ((n + 1) * (n + 2) / 2) as usize;
    let mut vertices = Vec::with_capacity(surface.triangles.len() * per_tri);
    let mut indices = Vec::with_capacity(surface.triangles.len() * (n * n) as usize * 3);
    let src: Vec<GpuVertex> = surface.vertices.iter().map(GpuVertex::of).collect();
    for t in &surface.triangles {
        let base = vertices.len() as u32;
        // Row i (0..=n) from corner a toward the b-c edge; j along the row.
        for i in 0..=n {
            for j in 0..=(n - i) {
                // i steps toward c, j toward b.
                vertices.push(point(&src, *t, [n - i - j, j, i], n));
            }
        }
        // Row i begins after rows 0..i, which hold n + 1, n, ... points.
        let start = |i: u32| (0..i).map(|r| n + 1 - r).sum::<u32>();
        for i in 0..n {
            for j in 0..(n - i) {
                let p = base + start(i) + j;
                let q = base + start(i) + j + 1;
                let r = base + start(i + 1) + j;
                indices.extend([p, q, r]);
                if j + 1 < n - i {
                    let s = base + start(i + 1) + j + 1;
                    indices.extend([q, s, r]);
                }
            }
        }
    }
    (vertices, indices)
}

/// The point at weights `w` (summing to `n`) of triangle `t` over `src`:
/// a corner as it is, a point on an edge from the edge's two vertices in
/// index order, an inner point from the three.
fn point(src: &[GpuVertex], t: [u32; 3], w: [u32; 3], n: u32) -> GpuVertex {
    let nonzero: Vec<usize> = (0..3).filter(|&k| w[k] > 0).collect();
    match nonzero.as_slice() {
        [k] => src[t[*k] as usize],
        [a, b] => {
            let (a, b) = if t[*a] < t[*b] { (*a, *b) } else { (*b, *a) };
            GpuVertex::lerp(&src[t[a] as usize], &src[t[b] as usize], w[b] as f32 / n as f32)
        }
        _ => {
            let (a, b, c) = (&src[t[0] as usize], &src[t[1] as usize], &src[t[2] as usize]);
            let ab = GpuVertex::lerp(a, b, w[1] as f32 / (w[0] + w[1]) as f32);
            GpuVertex::lerp(&ab, c, w[2] as f32 / n as f32)
        }
    }
}

/// The floats of the look block (`water.wgsl`'s `Look`).
pub const LOOK_FLOATS: usize = 4 * 30;

/// A water view's baked lighting, from the same frame as the atmosphere.
/// The adapters also need the two sun directions for local fog.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Daylight {
    pub authored: [f32; 3],
    pub to_sun: [f32; 3],
    pub ambient: [f32; 3],
    horizon: [f32; 3],
    direct: [f32; 3],
}

impl Daylight {
    /// The held editor view can have the clock and its sky without
    /// cascades. Retail lighting and the authored sun keep the tag values.
    pub fn now() -> Option<Self> {
        if crate::material_look::weight() <= 0.5 {
            return None;
        }
        let sky = crate::atmosphere::noted_tint()?;
        Self::of(&sky, &crate::sun_live::noted_light()?, crate::sun_live::scale(), crate::day_cycle::sky_3d())
    }

    fn of(sky: &crate::atmosphere::SkyTint, light: &crate::day_cycle::Light, scale: f32, sky_3d: bool) -> Option<Self> {
        if sky.to_sun == sky.authored {
            return None;
        }
        Some(Self {
            authored: sky.authored,
            to_sun: sky.to_sun,
            ambient: sky.mean(),
            horizon: if sky_3d { sky.fog([1.0; 3]) } else { sky.haze },
            direct: light.moon.unwrap_or(sky.light).map(|v| v * crate::sun_world::live_arm_strength(light, scale)),
        })
    }

    /// Only the three baked terms take the day's light. The camera,
    /// animated values and the live scene samples stay in their own space.
    pub fn set_look(&self, block: &mut [f32; LOOK_FLOATS]) {
        for (row, rgb) in block[27 * 4..].chunks_exact_mut(4).zip([self.ambient, self.horizon, self.direct]) {
            row[..3].copy_from_slice(&rgb);
        }
    }
}

/// How the frame reflects: the Reflections row (docs/engine/native-render/post/graphics-options.md,
/// "Reflections").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// The look's own cube and Fresnel, as retail.
    Retail = 0,
    /// The lake mirror where the frame draws one at the water's height,
    /// else the cube; the look's Fresnel.
    Planar = 1,
    /// The march, the mirror and the live probe, with the art-directed
    /// Fresnel (`shaders::psh::water_fresnel`) for Halo 3's looks; Halo 2's
    /// keep their ramp.
    Full = 2,
}

impl Mode {
    /// The water's mode under the Reflections row `r`.
    pub fn of(r: crate::options::Reflections) -> Self {
        use crate::options::Reflections as R;
        match r {
            R::Retail => Self::Retail,
            R::Planar => Self::Planar,
            R::Full => Self::Full,
        }
    }
}

/// `look`'s block at `time` seconds: its values, the slope and foam
/// maps' offsets moved by their scrolls (wrapped to 0..1), the wave
/// slices' positions (0..1 through each array), the `exposure` the
/// colour is taken to the screen by, `mode`, the eye, and `flags`: x the
/// colour map's curve (0 linear, 1 gamma 2, 2 sRGB), y the foam maps'.
pub fn look_block(look: &Look, time: f32, exposure: f32, mode: Mode, eye: [f32; 3], curves: [f32; 2]) -> [f32; LOOK_FLOATS] {
    let p = &look.params;
    // A cube-reflecting look has no art-directed Fresnel: Full is Planar
    // for it (its probe, no mirror, no march).
    let mode = if look.options.cube_reflection && mode == Mode::Full { Mode::Planar } else { mode };
    let v = |at: usize, n: usize| -> [f32; 4] { std::array::from_fn(|i| if i < n { p[at + i] } else { 0.0 }) };
    let warp = |period: f32| if period > 0.0 { (time / period).fract() } else { 0.0 };
    let scrolled = |xform: usize, scroll: usize| -> [f32; 4] {
        let mut x = v(xform, 4);
        x[2] = (x[2] + p[scroll] * time).rem_euclid(1.0);
        x[3] = (x[3] + p[scroll + 1] * time).rem_euclid(1.0);
        x
    };
    let o = look.options;
    let scene = if o.cube_reflection && o.reflection == 1 && o.refraction == 1 {
        match look.name.as_str() {
            SCENE_REFLECTION_LOOK => 1.,
            COAST_LOOK => 2.,
            COAST_BACKDROP_LOOK => 3.,
            _ => 0.,
        }
    } else {
        0.
    };
    // The slope layers: weights, then each layer's transform scrolled.
    let layer = |k: usize| param::LAYER + k * param::LAYER_FLOATS;
    // A continuous river uses layered bumps and depth refraction without
    // a displacement field. Keep the fixed-offset pools, cube-only looks
    // and displaced water on their own reflection paths.
    use level_packs::water_pack::{Layout, map};
    let river = o.refraction == 1 && o.reflection == 1 && !o.cube_reflection
        && look.maps[map::DISPLACEMENT].layout == Layout::None
        && look.maps[map::SLOPE].layout == Layout::Array
        && (0..param::LAYERS).any(|k| p[layer(k) + 6] != 0.0);
    let layer_xform = |k: usize| -> [f32; 4] {
        let at = layer(k);
        let w = p[at + 6];
        if w == 0.0 {
            return [1.0, 1.0, 0.0, 0.0];
        }
        [p[at], p[at + 1], (p[at + 2] + p[at + 4] * time).rem_euclid(1.0), (p[at + 3] + p[at + 5] * time).rem_euclid(1.0)]
    };
    let rows: [[f32; 4]; LOOK_FLOATS / 4] = [
        [p[param::SLOPE_RANGE], p[param::SLOPE_RANGE + 1], f32::from(look.paired_normals()), 0.0],
        if look.paired_normals() { scrolled(param::DISPLACEMENT_XFORM, param::NORMAL_SCROLL) } else { scrolled(param::DISPLACEMENT_XFORM, param::DISPLACEMENT_SCROLL) },
        scrolled(param::SLOPE_XFORM, param::SLOPE_SCROLL),
        [p[param::DETAIL_SLOPE_SCALE], p[param::DETAIL_SLOPE_SCALE + 1], p[param::DETAIL_SLOPE_SCALE + 2], p[param::DETAIL_SLOPE_STEEPNESS]],
        [p[param::DISPLACEMENT_RANGE], p[param::DISPLACEMENT_RANGE + 1], p[param::DISPLACEMENT_RANGE + 2], p[param::WAVE_VISUAL_DAMPING_DISTANCE]],
        [p[param::WAVE_HEIGHT], p[param::WAVE_HEIGHT_AUX], p[param::GLOBALSHAPE_INFLUENCE_DEPTH], p[param::MINIMAL_WAVE_DISTURBANCE]],
        [p[param::CHOPPINESS], p[param::CHOPPINESS + 1], p[param::CHOPPINESS + 2], warp(p[param::TIME_WARP_PERIOD])],
        [p[param::WATERCOLOR_COEFFICIENT], p[param::REFLECTION_COEFFICIENT], p[param::SUNSPOT_CUT], p[param::SHADOW_INTENSITY_MARK]],
        [p[param::REFRACTION_TEXCOORD_SHIFT], p[param::WATER_MURKINESS], p[param::REFRACTION_EXTINCT_DISTANCE], p[param::REFRACTION_DEPTH_DOMINANT_RATIO]],
        [p[param::BANKALPHA_INFLUENCE_DEPTH], p[param::FRESNEL_COEFFICIENT], reference::RETAIL_FRESNEL_POWER, warp(p[param::TIME_WARP_AUX_PERIOD])],
        [p[param::WATER_DIFFUSE], p[param::WATER_DIFFUSE + 1], p[param::WATER_DIFFUSE + 2], f32::from(o.global_shape)],
        scrolled(param::FOAM_XFORM, param::FOAM_SCROLL),
        scrolled(param::FOAM_DETAIL_XFORM, param::FOAM_DETAIL_SCROLL),
        [p[param::FOAM_HEIGHT], p[param::FOAM_POW], f32::from(o.foam), f32::from(o.bank_alpha)],
        [exposure, mode as u8 as f32, f32::from(o.refraction), f32::from(o.reflection)],
        [p[param::WATER_COLOR_PURE], p[param::WATER_COLOR_PURE + 1], p[param::WATER_COLOR_PURE + 2], f32::from(o.watercolor)],
        [eye[0], eye[1], eye[2], 1.0],
        [curves[0], curves[1], 0.0, f32::from(o.no_dynamic_lights)],
        [0.0; 4],
        [p[layer(0) + 6], p[layer(1) + 6], p[layer(2) + 6], p[layer(3) + 6]],
        layer_xform(0),
        layer_xform(1),
        layer_xform(2),
        layer_xform(3),
        [f32::from(o.cube_reflection), p[param::SLOPE_LOD_BIAS], f32::from(river), scene],
        v(param::FACING, 4),
        v(param::GRAZING, 4),
        [1.0; 4], // Baked light, static sky and glint until Daylight::set_look.
        [1.0; 4],
        [1.0; 4],
    ];
    let mut out = [0.0; LOOK_FLOATS];
    for (i, f) in rows.iter().flatten().enumerate() {
        out[i] = *f;
    }
    out
}

/// The horizontal planes of a pack's surfaces for the lake mirrors
/// (`crate::frame_graph::lake`): each surface's triangles that are flat
/// within [`crate::world::WATER_FLAT`], grouped by height within
/// `frame_graph::lake::SAME_HEIGHT`, one plane per group with its bounds.
/// A sloped stretch (a river's run down its bed) is none, and so is a
/// surface whose look reflects its cube ([`level_packs::water_pack::Options::cube_reflection`]):
/// no mirror is drawn for it.
pub fn planes(pack: &Pack) -> Vec<crate::world::WaterPlane> {
    let same = crate::frame_graph::lake::SAME_HEIGHT;
    let mut groups: Vec<(f32, crate::world::Aabb)> = Vec::new();
    for s in &pack.surfaces {
        if pack.looks.get(usize::from(s.look)).is_some_and(|l| l.options.cube_reflection) {
            continue;
        }
        for t in &s.triangles {
            let p = t.map(|k| s.vertices[k as usize].position);
            let (lo, hi) = p.iter().fold((f32::MAX, f32::MIN), |(lo, hi), q| (lo.min(q[2]), hi.max(q[2])));
            if hi - lo > crate::world::WATER_FLAT {
                continue;
            }
            let h = 0.5 * (lo + hi);
            let mut b = crate::world::Aabb { min: [f32::MAX; 3], max: [f32::MIN; 3] };
            for q in p {
                for i in 0..3 {
                    b.min[i] = b.min[i].min(q[i]);
                    b.max[i] = b.max[i].max(q[i]);
                }
            }
            match groups.iter_mut().find(|(g, _)| (g - h).abs() <= same) {
                Some((_, gb)) => {
                    for i in 0..3 {
                        gb.min[i] = gb.min[i].min(b.min[i]);
                        gb.max[i] = gb.max[i].max(b.max[i]);
                    }
                }
                None => groups.push((h, b)),
            }
        }
    }
    groups
        .into_iter()
        .filter_map(|(h, mut b)| {
            b.min[2] = h;
            b.max[2] = h;
            (b.max[0] > b.min[0] && b.max[1] > b.min[1]).then_some(crate::world::WaterPlane { height: h, bounds: b })
        })
        .collect()
}

/// The water's whole module for `light`: the family view block, the light,
/// the reflections' declarations, then [`WGSL`].
pub fn source(light: &Light) -> String {
    format!("{}\n{}\n{}\n{}\n{}", crate::family::VIEW, light.wgsl, shaders::psh::ssr::wgsl_water(), ripple::WARP_WGSL, WGSL)
}

/// The installed level's direct source and the shader stage at which
/// the water receives its shadow maps. A level without a source keeps
/// the same bind layout and uses its static lighting.
#[derive(Clone, Copy, Debug)]
pub struct Sun {
    pub irradiance: Option<[f32; 3]>,
    pub per_vertex: bool,
}

impl Sun {
    pub fn new(irradiance: Option<[f32; 3]>, sampled_texture_limit: u32) -> Self {
        // Fragment textures: ripple, seven material maps, adapter page,
        // five reflection textures and two scene copies. A seventeenth
        // slot allows a per-pixel cascade lookup.
        Self { irradiance, per_vertex: sampled_texture_limit < 17 }
    }
}

/// What a surface reads of its game, from the game's adapter: WGSL and the
/// bindings it reads.
///
/// The adapter supplies these functions:
///
/// - `water_vertex_shadow(w, world, geo)` returns the visibility to
///   interpolate, or one when the fragment takes its own sample.
/// - `water_light(v, n, r)` gives the body, foam and glint lighting at
///   the displaced surface. `water_baked` supplies the static response.
/// - `fn water_dynamic(world: vec3<f32>, n: vec3<f32>) -> vec3<f32>`: the
///   irradiance the view's dynamic lights give a unit normal `n` at `world`,
///   before the albedo, in the units [`reference::lit_by`] adds it in.
/// - `fn water_fog(world: vec3<f32>, eye: vec3<f32>) -> WaterFog`: the
///   atmosphere between `eye` and `world` (`WaterFog` is the water's own
///   struct), run in the vertex stage; extinction 1 and inscatter 0 for none.
///
/// Group 1's bindings from [`gpu::LIGHT_BINDING`] on are `entries` (the
/// resources per page come from the adapter). A block of `view_bytes` bytes
/// the adapter writes each draw ([`gpu::Water::encode`]) is bound read-only
/// at group 0 binding [`gpu::VIEW_BINDING`] (a storage buffer, vertex and
/// fragment stages), which the WGSL declares; 0 binds one empty vector.
pub struct Light {
    pub wgsl: String,
    pub entries: Vec<wgpu::BindGroupLayoutEntry>,
    pub view_bytes: u64,
    /// Bind the shared sun in group 0 starting at [`gpu::SUN_BINDING`].
    pub sun: Option<Sun>,
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
