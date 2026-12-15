//! Screen-space reflections for cube fetches (docs/engine/native-render/post/graphics-options.md,
//! "Reflections", the Full value).
//!
//! [`super::PixelOptions::ssr`] marks the stages whose cube fetch is a
//! reflection. For such a stage the fragment marches the view's depth copy
//! along the reflection vector `R` first and reads the view's colour copy
//! where the ray meets a surface; the material's own cube is the answer
//! only where the ray leaves the screen, runs behind nothing, or points at
//! the camera. The fetch is replaced and nothing after it, so the pass's
//! tint, mask and Fresnel combiners still weigh the result.
//!
//! The program gains three resources in [`GROUP`], declared only when a
//! marked stage is a cube fetch ([`super::PixelShader::ssr`]):
//!
//! | binding | resource |
//! |---|---|
//! | [`COLOUR_BINDING`] | `texture_2d<f32>`, the view's colour before the pass |
//! | [`DEPTH_BINDING`] | `texture_depth_2d`, the view's depth before the pass (the W-buffer: a texel times [`View::depth_scale`] is the view-space depth) |
//! | [`VIEW_BINDING`] | uniform, [`View`] |
//! | [`LAKE_BINDINGS`] | two `texture_2d<f32>`, the view's lake mirrors, read only by a program with [`super::PixelOptions::ssr_mirror`] or [`super::PixelOptions::ssr_pool`] |
//! | [`FLOOR_ROW`] | the twelfth row of the uniform, [`Floor`], read only by a program with [`super::PixelOptions::ssr_floor`] (the mirror it names is one of [`LAKE_BINDINGS`]) |
//! | [`PROBE_BINDING`] | `texture_cube<f32>`, the live environment probe, read only by a program with [`super::PixelOptions::ssr_probe`] |
//! | [`PROBE_SAMPLER_BINDING`] | the probe's filtering sampler |
//!
//! `R` is the direction the cube is addressed with. [`View::basis`] takes
//! it to the view's space (x right, y up, z forward); the host fills it
//! with the camera's basis, since the game's cubes are world-aligned.
//!
//! The march is a screen-space walk of the ray with a perspective-correct
//! `1/z`: [`March::steps`] steps at most, each at least [`March::stride`]
//! pixels long, then [`March::refine`] bisections of the step that crossed
//! a surface. A ray behind a surface by more than [`March::thickness`] has
//! passed behind it and goes on. The steps and the stride are the march's
//! cost and resolution: nothing else in the shader depends on them.

/// The bind group the resources are in.
pub const GROUP: u32 = 2;
/// The colour copy's binding in [`GROUP`].
pub const COLOUR_BINDING: u32 = 0;
/// The depth copy's binding in [`GROUP`].
pub const DEPTH_BINDING: u32 = 1;
/// The [`View`] uniform's binding in [`GROUP`].
pub const VIEW_BINDING: u32 = 2;
/// The two lake mirrors' bindings in [`GROUP`] ([`Lakes`]): the view's
/// planar reflections of the water planes it shows, each the size of the
/// view's target, at the view's own pixels.
pub const LAKE_BINDINGS: [u32; 2] = [3, 4];
/// The most lake mirrors a view has ([`LAKE_BINDINGS`]).
pub const LAKES: usize = 2;
/// The live environment probe's binding in [`GROUP`] ([`Probe`],
/// [`WGSL_PROBE`]): a cube of the world and sky around a point near the
/// camera, whose faces are drawn z-turned ([`probe_direction`]).
pub const PROBE_BINDING: u32 = 5;
/// The probe's sampler's binding in [`GROUP`]: linear, mipmapped.
pub const PROBE_SAMPLER_BINDING: u32 = 6;

/// The live environment probe a view's objects read
/// (`PixelOptions::ssr_probe`, [`WGSL_PROBE`]): where the march misses, a
/// marked cube reflection reads the probe along `R`, moved onto the
/// probe's sphere, in place of the material's cube. `drawn` false (the
/// default) keeps the cube.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Probe {
    /// The camera's world position, from which a fragment's own is found.
    pub eye: [f32; 3],
    /// The probe is drawn for this view this frame.
    pub drawn: bool,
    /// The point the probe is drawn from, world units.
    pub centre: [f32; 3],
    /// The radius of the sphere a fragment's ray is moved onto (the
    /// parallax correction); 0 reads the probe along `R` alone.
    pub radius: f32,
}

/// The direction a probe's texel holds the world along `d`: the faces are
/// drawn with right-handed cameras looking along the cube's axes with z
/// turned, so the cube is read at `d` with its z turned
/// (docs/engine/native-render/post/graphics-options.md, "The probe").
pub fn probe_direction(d: [f32; 3]) -> [f32; 3] {
    [d[0], d[1], -d[2]]
}

/// The row of [`VIEW_BINDING`]'s uniform that holds the [`Floor`] (the
/// twelfth, after the probe's).
pub const FLOOR_ROW: usize = 11;

/// How far a fragment's world height may be from a floor mirror's plane,
/// in world units, and still read the mirror ([`Floor::tolerance`]).
pub const FLOOR_TOLERANCE: f32 = 0.03;

/// The view's floor mirror (`PixelOptions::ssr_floor`, [`WGSL_FLOOR`]): one
/// planar reflection of the horizontal plane at `height` that a view's
/// non-water reflective passes (a metal or tiled floor) read where their
/// fragment lies on that plane. It is drawn into one of [`LAKE_BINDINGS`]
/// (`slot`, the one after the view's water mirrors), at the view's own
/// pixels, like a lake's. `on` false (the default) keeps the march, the
/// probe and the cube.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Floor {
    /// The plane's world height.
    pub height: f32,
    /// Which of [`LAKE_BINDINGS`] holds the mirror.
    pub slot: u32,
    /// The mirror is drawn for this view this frame.
    pub on: bool,
    /// How far from `height` a fragment still lies on the plane.
    pub tolerance: f32,
}

/// A view's lake mirrors (`PixelOptions::ssr_mirror`, [`WGSL_LAKE`]): the
/// planar reflections of the water planes it shows, drawn this frame
/// before its layer 8. Zero mirrors (the default) keeps the material's
/// cube.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lakes {
    /// Each mirror's water height, world z; the first `count` are drawn.
    pub heights: [f32; LAKES],
    /// How many mirrors are drawn, 0 to [`LAKES`].
    pub count: u32,
    /// The camera's world height: a fragment's plane is the mirror whose
    /// height is nearest its own (the camera's plus its view point's rise).
    pub eye_z: f32,
    /// How far the lookup moves per unit the surface's reflection vector
    /// leans from the flat water's, in half viewports: the bump's
    /// distortion.
    pub distortion: f32,
}

/// The distortion a lake mirror's lookup takes ([`Lakes::distortion`]).
pub const LAKE_DISTORTION: f32 = 0.25;

/// The march's cost and tolerances, one value per view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct March {
    /// The most steps along the ray.
    pub steps: u32,
    /// Bisections of the step that crossed a surface.
    pub refine: u32,
    /// The least a step advances, in target pixels (at least 1).
    pub stride: f32,
    /// How far behind a surface, in view-space depth, a ray still hits it.
    pub thickness: f32,
    /// How far the ray reaches, in view-space depth.
    pub distance: f32,
    /// The hit fades to the cube over this many pixels at the viewport's
    /// edge.
    pub edge_fade: f32,
    /// Glamour's glass boost (`reach.z`): the fetched reflection is scaled
    /// by `1 + glass * F`, `F` Schlick's Fresnel term of the surface's
    /// angle to the eye ([`WGSL`]'s `xps_ssr_fresnel`). 0 is retail's.
    pub glass: f32,
    /// Whether a program's planar mirror ([`super::PixelOptions::ssr_planar`])
    /// answers where the march finds nothing (`reach.w`): true only where
    /// the view has a mirror drawn for it this frame before the pass
    /// (Reflections Full). False keeps the cube the material authored,
    /// whatever the march does.
    pub planar: bool,
}

impl Default for March {
    fn default() -> Self {
        Self { steps: 32, refine: 4, stride: 2.0, thickness: 1.0, distance: 64.0, edge_fade: 16.0, glass: 0.0, planar: false }
    }
}

/// The view a march runs in: [`VIEW_BINDING`]'s bytes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// The rows that take a cube direction to view space.
    pub basis: [[f32; 3]; 3],
    /// The tangents of the half field of view, x then y.
    pub tangent: [f32; 2],
    /// The projection's off-centre terms (`RenderCamera::projection_xy`'s
    /// last two): clip x over w is `x / (depth * tangent.x) - centre.x`.
    pub centre: [f32; 2],
    /// A depth texel's value times this is the view-space depth.
    pub depth_scale: f32,
    /// The view's viewport on the copies, in texels: x, y, width, height.
    pub rect: [f32; 4],
    /// The nearest view-space depth the ray may reach.
    pub near: f32,
    pub march: March,
}

impl View {
    /// [`VIEW_BINDING`]'s bytes ([`UNIFORM_SIZE`], std140), with no lake
    /// mirrors ([`View::to_bytes_with`]).
    pub fn to_bytes(&self) -> [u8; UNIFORM_SIZE] {
        self.to_bytes_with(&Lakes::default())
    }

    /// [`VIEW_BINDING`]'s bytes with the view's lake mirrors and no probe
    /// ([`View::to_bytes_all`]). The first
    /// eight rows are [`WGSL`]'s `XpsSsr`; `centre.z` is the camera's
    /// height and the ninth row the heights, the count and the
    /// distortion, which only [`wgsl_lake`]'s struct declares.
    pub fn to_bytes_with(&self, lakes: &Lakes) -> [u8; UNIFORM_SIZE] {
        self.to_bytes_all(lakes, &Probe::default())
    }

    /// [`VIEW_BINDING`]'s bytes with the view's lake mirrors and its
    /// probe: [`View::to_bytes_with`]'s nine rows, then the camera's
    /// position with whether the probe is drawn, and the probe's centre
    /// and radius, which only [`wgsl_probe`]'s struct declares.
    pub fn to_bytes_all(&self, lakes: &Lakes, probe: &Probe) -> [u8; UNIFORM_SIZE] {
        self.to_bytes_full(lakes, probe, &Floor::default())
    }

    /// [`View::to_bytes_all`]'s rows, then the view's floor mirror
    /// ([`FLOOR_ROW`]: its height, its slot, whether it is drawn and its
    /// tolerance), which only [`wgsl_floor`]'s struct declares.
    pub fn to_bytes_full(&self, lakes: &Lakes, probe: &Probe, floor: &Floor) -> [u8; UNIFORM_SIZE] {
        let m = &self.march;
        let p = probe;
        let rows: [[f32; 4]; 12] = [
            [self.basis[0][0], self.basis[0][1], self.basis[0][2], 0.0],
            [self.basis[1][0], self.basis[1][1], self.basis[1][2], 0.0],
            [self.basis[2][0], self.basis[2][1], self.basis[2][2], 0.0],
            [self.tangent[0], self.tangent[1], self.depth_scale, self.near],
            self.rect,
            [m.steps as f32, m.refine as f32, m.stride.max(1.0), m.thickness],
            [m.distance, m.edge_fade, m.glass, if m.planar { 1.0 } else { 0.0 }],
            [self.centre[0], self.centre[1], lakes.eye_z, 0.0],
            [lakes.heights[0], lakes.heights[1], lakes.count.min(LAKES as u32) as f32, lakes.distortion],
            [p.eye[0], p.eye[1], p.eye[2], if p.drawn { 1.0 } else { 0.0 }],
            [p.centre[0], p.centre[1], p.centre[2], p.radius.max(0.0)],
            [floor.height, floor.slot.min(LAKES as u32 - 1) as f32, if floor.on { 1.0 } else { 0.0 }, floor.tolerance.max(0.0)],
        ];
        let mut out = [0u8; UNIFORM_SIZE];
        for (i, v) in rows.iter().flatten().enumerate() {
            out[4 * i..4 * i + 4].copy_from_slice(&v.to_le_bytes());
        }
        out
    }
}

/// Whether a stage in `mode` with `dim` bound fetches a reflection from a
/// cube: the fetches [`super::PixelOptions::ssr`] replaces.
pub(crate) fn is_reflection(mode: super::TexMode, dim: Option<super::TextureDim>) -> bool {
    use super::TexMode::*;
    dim == Some(super::TextureDim::Cube)
        && matches!(mode, Project2d | Project3d | Cubemap | DotRflctSpec | DotRflctSpecConst | DotStrCube)
}

/// The stages of `def` that fetch a reflection from a cube, given the
/// shape of the texture bound at each stage, as the mask
/// [`super::PixelOptions::ssr`] takes to march all of them.
pub fn reflection_stages(def: &super::PixelShaderDef, dims: [Option<super::TextureDim>; 4]) -> u8 {
    let c = def.decode();
    (0..4).filter(|&i| is_reflection(c.texture_modes[i], dims[i])).fold(0, |mask, i| mask | 1 << i)
}

/// Of the stages in `candidates` (bit `i` for stage `i`), the first that
/// reads its image through the bump (`BUMPENVMAP`, `BUMPENVMAP_LUM`, a 2D
/// image or a cube bound, [`WGSL_POOL_CUBE`]), as the mask [`super::PixelOptions::ssr_pool`] takes; 0
/// where none does.
pub fn pool_stage(def: &super::PixelShaderDef, dims: [Option<super::TextureDim>; 4], candidates: u8) -> u8 {
    use super::TexMode::{BumpEnvMap, BumpEnvMapLum};
    let c = def.decode();
    (0..4)
        .find(|&i| {
            candidates & (1 << i) != 0
                && matches!(c.texture_modes[i], BumpEnvMap | BumpEnvMapLum)
                && matches!(dims[i], Some(super::TextureDim::D2 | super::TextureDim::Cube))
        })
        .map_or(0, |i| 1 << i)
}

/// The size of [`VIEW_BINDING`]'s uniform, in bytes: twelve rows.
/// [`WGSL`]'s struct declares the first eight, [`wgsl_lake`]'s nine,
/// [`wgsl_probe`]'s and [`wgsl_water`]'s eleven, [`wgsl_floor`]'s all
/// twelve.
pub const UNIFORM_SIZE: usize = 192;

/// The declarations and the march, once per module that has a marked cube
/// stage. `xps_frag` is the fragment's `@builtin(position)`, which
/// `fs_main` stores before `xps_program` runs: `xy` the target pixel, `w`
/// the reciprocal of the clip w, which is the view-space depth in W-buffer
/// units (`xps.depth.x / `[`View::depth_scale`] a unit of depth;
/// `xps_ssr_frag_depth` converts).
pub(crate) const WGSL: &str = r#"
struct XpsSsr {
    basis: array<vec4f, 3>,
    proj: vec4f,
    rect: vec4f,
    march: vec4f,
    reach: vec4f,
    centre: vec4f,
}
@group(2) @binding(0) var xps_ssr_colour: texture_2d<f32>;
@group(2) @binding(1) var xps_ssr_depth: texture_depth_2d;
@group(2) @binding(2) var<uniform> xps_ssr: XpsSsr;

fn xps_ssr_pixel(p: vec3f) -> vec2f {
    let ndc = vec2f(p.x / (p.z * xps_ssr.proj.x), p.y / (p.z * xps_ssr.proj.y)) - xps_ssr.centre.xy;
    return vec2f(
        xps_ssr.rect.x + (ndc.x * 0.5 + 0.5) * xps_ssr.rect.z,
        xps_ssr.rect.y + (0.5 - ndc.y * 0.5) * xps_ssr.rect.w);
}

// The view-space depth the copy holds under pixel `s`; a far texel is far.
fn xps_ssr_scene(s: vec2f) -> f32 {
    let size = vec2i(textureDimensions(xps_ssr_depth, 0));
    let at = clamp(vec2i(floor(s)), vec2i(0), size - 1);
    return textureLoad(xps_ssr_depth, at, 0) * xps_ssr.proj.z;
}

// The fragment's view-space depth, in the units of the depth copy's
// texels times `proj.z`. The clip w of a W-buffered pass is the depth in
// W-buffer units (depth * zs / far, `zs` the depth full scale
// `xps.depth.x`), `@builtin(position).w` its reciprocal; the copy holds
// w / zs, so the depth is w / zs * far, as `xps_ssr_scene` reads it.
fn xps_ssr_frag_depth() -> f32 {
    let w = 1.0 / xps_frag.w;
    let zs = xps.depth.x;
    return select(w, w / zs * xps_ssr.proj.z, zs > 0.0);
}

// The ray `r` marched through the copies: rgb the colour where it meets a
// surface, a the weight of the hit (0 on a miss).
fn xps_ssr_trace(r: vec3f) -> vec4f {
    if (xps_ssr.march.x < 1.0) { return vec4f(0.0); }
    let rect = xps_ssr.rect;
    let w0 = xps_ssr_frag_depth();
    let ndc = vec2f((xps_frag.x - rect.x) / rect.z * 2.0 - 1.0, 1.0 - (xps_frag.y - rect.y) / rect.w * 2.0);
    let c = ndc + xps_ssr.centre.xy;
    let p0 = vec3f(c.x * xps_ssr.proj.x * w0, c.y * xps_ssr.proj.y * w0, w0);
    var d = vec3f(dot(xps_ssr.basis[0].xyz, r), dot(xps_ssr.basis[1].xyz, r), dot(xps_ssr.basis[2].xyz, r));
    let len = length(d);
    if (len < 1e-5 || w0 <= xps_ssr.proj.w) { return vec4f(0.0); }
    d = d / len;
    var reach = xps_ssr.reach.x;
    if (d.z < 0.0) { reach = min(reach, (p0.z - xps_ssr.proj.w) / -d.z); }
    if (reach <= 0.0) { return vec4f(0.0); }
    let p1 = p0 + d * reach;
    let s0 = xps_frag.xy;
    let s1 = xps_ssr_pixel(p1);
    let k0 = 1.0 / p0.z;
    let k1 = 1.0 / p1.z;
    let span = s1 - s0;
    let stride = xps_ssr.march.z;
    // The part of the ray the viewport holds, as a fraction of the segment.
    let far_edge = select(rect.xy, rect.xy + rect.zw, span >= vec2f(0.0));
    let leave = (far_edge - s0) / select(span, vec2f(1.0), abs(span) < vec2f(1e-6));
    let tmax = min(1.0, min(select(leave.x, 1.0, abs(span.x) < 1e-6), select(leave.y, 1.0, abs(span.y) < 1e-6)));
    let count = clamp(ceil(max(abs(span.x), abs(span.y)) * tmax / stride), 1.0, xps_ssr.march.x);
    let thickness = xps_ssr.march.w;
    var lo = 0.0;
    var front = true;
    var z_prev = p0.z;
    for (var i = 1.0; i <= count; i += 1.0) {
        let t = tmax * i / count;
        let s = s0 + span * t;
        if (s.x < rect.x || s.y < rect.y || s.x >= rect.x + rect.z || s.y >= rect.y + rect.w) {
            return vec4f(0.0);
        }
        let z = 1.0 / (k0 + (k1 - k0) * t);
        let behind = z - xps_ssr_scene(s);
        // A ray that was in front of the surface and is now behind it
        // crossed it within the step; one already behind it hits only a
        // surface it is close to.
        let reach_behind = select(thickness, max(thickness, abs(z - z_prev)), front);
        if (behind > 0.01 + 0.001 * z && behind < reach_behind) {
            var a = lo;
            var b = t;
            for (var j = 0.0; j < xps_ssr.march.y; j += 1.0) {
                let m = 0.5 * (a + b);
                let zm = 1.0 / (k0 + (k1 - k0) * m);
                if (zm - xps_ssr_scene(s0 + span * m) > 0.0) { b = m; } else { a = m; }
            }
            let hit = s0 + span * b;
            let edge = min(min(hit.x - rect.x, rect.x + rect.z - hit.x), min(hit.y - rect.y, rect.y + rect.w - hit.y));
            let size = vec2i(textureDimensions(xps_ssr_colour, 0));
            let c = textureLoad(xps_ssr_colour, clamp(vec2i(floor(hit)), vec2i(0), size - 1), 0);
            return vec4f(c.rgb, clamp(edge / max(xps_ssr.reach.y, 1.0), 0.0, 1.0));
        }
        front = behind <= 0.0;
        if (front) { lo = t; }
        z_prev = z;
    }
    return vec4f(0.0);
}

// The Fresnel term (Schlick, F0 a quarter, for a boost that reads from the
// front too) of the surface the reflection `r` came off. The surface's
// normal lies along `i - R` (`i` the unit view ray, `R` the unit
// reflection, both in view space), so cos(angle to the eye) is
// sqrt((1 - R.i) / 2) and no normal is needed.
fn xps_ssr_fresnel(r: vec3f) -> f32 {
    let rect = xps_ssr.rect;
    let ndc = vec2f((xps_frag.x - rect.x) / rect.z * 2.0 - 1.0, 1.0 - (xps_frag.y - rect.y) / rect.w * 2.0);
    let c = ndc + xps_ssr.centre.xy;
    let i = normalize(vec3f(c.x * xps_ssr.proj.x, c.y * xps_ssr.proj.y, 1.0));
    let d = vec3f(dot(xps_ssr.basis[0].xyz, r), dot(xps_ssr.basis[1].xyz, r), dot(xps_ssr.basis[2].xyz, r));
    let rr = d / max(length(d), 1e-5);
    let cos_t = sqrt(clamp((1.0 - dot(rr, i)) * 0.5, 0.0, 1.0));
    let m = 1.0 - cos_t;
    let m2 = m * m;
    return 0.25 + 0.75 * m2 * m2 * m;
}

// The cube's colour, or the march's where it hit: the fetch's result.
// Glamour's glass boost (`reach.z`, 0 is retail) scales it by its Fresnel.
fn xps_ssr_fetch(cube: vec4f, r: vec3f) -> vec4f {
    let h = xps_ssr_trace(r);
    var c = mix(cube.rgb, h.rgb, h.a);
    if (xps_ssr.reach.z > 0.0) { c = c * (1.0 + xps_ssr.reach.z * xps_ssr_fresnel(r)); }
    return vec4f(c, cube.a);
}
"#;

/// [`WGSL`]'s fetch for a program that also fetches the ocean's planar
/// mirror (`PixelOptions::ssr_planar`): where the march finds nothing (off
/// screen, a miss, a ray at the camera) the answer is the mirror's colour
/// when the view has one ([`March::planar`], `reach.w`), else the
/// material's own cube; the cube's alpha stays. The caller samples both
/// textures in uniform control flow, and a hit is [`WGSL`]'s.
pub(crate) const WGSL_PLANAR: &str = r#"
fn xps_ssr_fetch_planar(cube: vec4f, planar: vec4f, r: vec3f) -> vec4f {
    let h = xps_ssr_trace(r);
    var c = mix(select(cube.rgb, planar.rgb, xps_ssr.reach.w > 0.5), h.rgb, h.a);
    if (xps_ssr.reach.z > 0.0) { c = c * (1.0 + xps_ssr.reach.z * xps_ssr_fresnel(r)); }
    return vec4f(c, cube.a);
}
"#;

/// [`WGSL`] for a program whose marked reflections fall back to the
/// view's lake mirrors (`PixelOptions::ssr_mirror`): the struct with its
/// lake row, the two mirrors' declarations, and [`WGSL_LAKE`]'s fetch.
/// [`WGSL`] is left as it is, so a program without the bit is the text it
/// always was.
pub(crate) fn wgsl_lake() -> String {
    let with_row = WGSL.replacen("    centre: vec4f,\n}", "    centre: vec4f,\n    lake: vec4f,\n}", 1);
    let declared = with_row.replacen(
        "@group(2) @binding(2) var<uniform> xps_ssr: XpsSsr;\n",
        "@group(2) @binding(2) var<uniform> xps_ssr: XpsSsr;\n@group(2) @binding(3) var xps_ssr_lake0: texture_2d<f32>;\n@group(2) @binding(4) var xps_ssr_lake1: texture_2d<f32>;\n",
        1,
    );
    debug_assert!(declared.contains("    lake: vec4f,") && declared.contains("xps_ssr_lake1"), "the lake row and mirrors are declared");
    declared + WGSL_LAKE
}

/// [`WGSL`] for a program whose marked reflections fall back to the live
/// environment probe (`PixelOptions::ssr_probe`, an object's layer-8
/// pass): the struct with the lake row and the probe's two rows, the
/// probe's cube and sampler, and [`WGSL_PROBE`]'s fetch. [`WGSL`] is left
/// as it is, so a program without the bit is the text it always was.
pub(crate) fn wgsl_probe() -> String {
    let with_rows = WGSL.replacen("    centre: vec4f,\n}", "    centre: vec4f,\n    lake: vec4f,\n    eye: vec4f,\n    probe: vec4f,\n}", 1);
    let declared = with_rows.replacen(
        "@group(2) @binding(2) var<uniform> xps_ssr: XpsSsr;\n",
        "@group(2) @binding(2) var<uniform> xps_ssr: XpsSsr;\n@group(2) @binding(5) var xps_ssr_probe: texture_cube<f32>;\n@group(2) @binding(6) var xps_ssr_probe_samp: sampler;\n",
        1,
    );
    debug_assert!(declared.contains("    probe: vec4f,") && declared.contains("xps_ssr_probe_samp"), "the probe rows and cube are declared");
    declared + WGSL_PROBE
}

/// [`WGSL`] for a world pass whose marked reflections fall back to the
/// view's floor mirror, then the live probe (`PixelOptions::ssr_floor`):
/// the struct with the lake, probe and floor rows, the two mirrors, the
/// probe's cube and sampler, then [`WGSL_PROBE`]'s `xps_ssr_probe_dir` and
/// [`WGSL_FLOOR`]'s fetch. [`WGSL`] is left as it is, so a program without
/// the bit is the text it always was.
pub(crate) fn wgsl_floor() -> String {
    let with_rows = WGSL.replacen("    centre: vec4f,\n}", "    centre: vec4f,\n    lake: vec4f,\n    eye: vec4f,\n    probe: vec4f,\n    plane: vec4f,\n}", 1);
    let declared = with_rows.replacen(
        "@group(2) @binding(2) var<uniform> xps_ssr: XpsSsr;\n",
        "@group(2) @binding(2) var<uniform> xps_ssr: XpsSsr;\n@group(2) @binding(3) var xps_ssr_lake0: texture_2d<f32>;\n@group(2) @binding(4) var xps_ssr_lake1: texture_2d<f32>;\n@group(2) @binding(5) var xps_ssr_probe: texture_cube<f32>;\n@group(2) @binding(6) var xps_ssr_probe_samp: sampler;\n",
        1,
    );
    debug_assert!(declared.contains("    plane: vec4f,") && declared.contains("xps_ssr_lake1") && declared.contains("xps_ssr_probe_samp"), "the rows, mirrors and probe are declared");
    declared + WGSL_PROBE + WGSL_FLOOR
}

/// [`WGSL`] for a native water pass (`native_render::water`): the struct
/// with the lake row and the probe's two rows, the two mirrors, the
/// probe's cube and sampler, then [`WGSL_PROBE`]'s and [`WGSL_LAKE`]'s
/// fetches. The pass declares `xps_frag` and an `xps` with `depth` and
/// binds the frame's group ([`GROUP`]) as every marching program does.
pub fn wgsl_water() -> String {
    let with_rows = WGSL.replacen("    centre: vec4f,\n}", "    centre: vec4f,\n    lake: vec4f,\n    eye: vec4f,\n    probe: vec4f,\n}", 1);
    let declared = with_rows.replacen(
        "@group(2) @binding(2) var<uniform> xps_ssr: XpsSsr;\n",
        "@group(2) @binding(2) var<uniform> xps_ssr: XpsSsr;\n@group(2) @binding(3) var xps_ssr_lake0: texture_2d<f32>;\n@group(2) @binding(4) var xps_ssr_lake1: texture_2d<f32>;\n@group(2) @binding(5) var xps_ssr_probe: texture_cube<f32>;\n@group(2) @binding(6) var xps_ssr_probe_samp: sampler;\n",
        1,
    );
    debug_assert!(declared.contains("    probe: vec4f,") && declared.contains("xps_ssr_lake1") && declared.contains("xps_ssr_probe_samp"), "the rows, mirrors and probe are declared");
    declared + WGSL_PROBE + WGSL_LAKE + WGSL_WATER_MIRROR
}

/// The fetch of an object's marked cube reflection with the live
/// environment probe behind the march (docs/engine/native-render/post/graphics-options.md,
/// "Reflections", the probe): the march first; where it misses, the probe
/// where the view has one drawn (`eye.w`), else the material's cube. The
/// cube's alpha stays, and the pass's combiners weigh the result as they
/// weigh the cube (the visor's tint, its Fresnel).
///
/// `xps_ssr_probe_dir` is where the caller reads the probe, in the same
/// control flow as the cube's own fetch: the fragment's world position
/// (the camera's, `eye.xyz`, plus its view-space point taken back through
/// the basis) moved along `R` onto the probe's sphere (`probe.xyz`, radius
/// `probe.w`), the direction from the probe's centre to that point, z
/// turned as the faces are drawn ([`probe_direction`]). A fragment outside
/// the sphere, or a radius of 0, reads along `R` alone.
pub(crate) const WGSL_PROBE: &str = r#"
fn xps_ssr_probe_dir(r: vec3f) -> vec3f {
    let rn = r / max(length(r), 1e-5);
    let rect = xps_ssr.rect;
    let ndc = vec2f((xps_frag.x - rect.x) / max(rect.z, 1.0) * 2.0 - 1.0, 1.0 - (xps_frag.y - rect.y) / max(rect.w, 1.0) * 2.0);
    let k = ndc + xps_ssr.centre.xy;
    let w0 = xps_ssr_frag_depth();
    let p = vec3f(k.x * xps_ssr.proj.x * w0, k.y * xps_ssr.proj.y * w0, w0);
    let x = xps_ssr.eye.xyz + p.x * xps_ssr.basis[0].xyz + p.y * xps_ssr.basis[1].xyz + p.z * xps_ssr.basis[2].xyz;
    let o = x - xps_ssr.probe.xyz;
    let b = dot(o, rn);
    let q = b * b - dot(o, o) + xps_ssr.probe.w * xps_ssr.probe.w;
    let t = -b + sqrt(max(q, 0.0));
    let d = select(rn, o + t * rn, xps_ssr.probe.w > 0.0 && q > 0.0 && t > 0.0);
    return vec3f(d.x, d.y, -d.z);
}

fn xps_ssr_fetch_probe(cube: vec4f, probe: vec4f, r: vec3f) -> vec4f {
    let h = xps_ssr_trace(r);
    var c = mix(select(cube.rgb, probe.rgb, xps_ssr.eye.w > 0.5), h.rgb, h.a);
    if (xps_ssr.reach.z > 0.0) { c = c * (1.0 + xps_ssr.reach.z * xps_ssr_fresnel(r)); }
    return vec4f(c, cube.a);
}
"#;

/// The fetch of a water pass whose plane the frame graph mirrors
/// (docs/engine/native-render/post/graphics-options.md, "Reflections",
/// the lake mirrors): the march first; where it misses, the view's lake
/// mirror at the fragment's own pixel moved by the bump's distortion;
/// where the view has none (`lake.z` 0), the material's cube. The cube's
/// alpha stays.
///
/// The mirror is drawn under the view's camera reflected about the
/// plane, into a target of the view's size, so the water's reflection of
/// what is above it is at the fragment's own pixel. The surface's
/// reflection vector `r` leans from the flat water's (the view ray with
/// its world z turned) as the bump map tilts the normal; that lean, in
/// view space, times `lake.w` half viewports moves the lookup. The mirror
/// is the one whose height is nearest the fragment's world z (the
/// camera's, `centre.z`, plus the rise of its view-space point).
pub(crate) const WGSL_LAKE: &str = r#"
fn xps_ssr_fetch_lake(cube: vec4f, r: vec3f) -> vec4f {
    let h = xps_ssr_trace(r);
    let lake = xps_ssr.lake;
    var c = cube.rgb;
    // The mirror is read only where it can show: a view that has one, and
    // a march that did not hit outright (a hit of weight 1 is the mix's
    // whole answer). Only the mirror the fragment's height picks is loaded.
    if (lake.z > 0.5 && h.a < 1.0) {
        let rect = xps_ssr.rect;
        let ndc = vec2f((xps_frag.x - rect.x) / rect.z * 2.0 - 1.0, 1.0 - (xps_frag.y - rect.y) / rect.w * 2.0);
        let k = ndc + xps_ssr.centre.xy;
        let w0 = xps_ssr_frag_depth();
        let p = vec3f(k.x * xps_ssr.proj.x * w0, k.y * xps_ssr.proj.y * w0, w0);
        // World up in view space: the basis' third column.
        let up = vec3f(xps_ssr.basis[0].z, xps_ssr.basis[1].z, xps_ssr.basis[2].z);
        let z = xps_ssr.centre.z + dot(up, p);
        let second = lake.z > 1.5 && abs(z - lake.y) < abs(z - lake.x);
        let i = normalize(vec3f(k.x * xps_ssr.proj.x, k.y * xps_ssr.proj.y, 1.0));
        let flat_r = i - 2.0 * dot(i, up) * up;
        let d = vec3f(dot(xps_ssr.basis[0].xyz, r), dot(xps_ssr.basis[1].xyz, r), dot(xps_ssr.basis[2].xyz, r));
        let lean = d / max(length(d), 1e-5) - flat_r;
        let s = xps_frag.xy + vec2f(lean.x, -lean.y) * lake.w * rect.zw * 0.5;
        let lo = vec2i(rect.xy);
        let hi = max(lo, vec2i(rect.xy + rect.zw) - 1);
        let at = clamp(vec2i(floor(s)), lo, hi);
        if (second) {
            c = textureLoad(xps_ssr_lake1, clamp(at, vec2i(0), vec2i(textureDimensions(xps_ssr_lake1, 0)) - 1), 0).rgb;
        } else {
            c = textureLoad(xps_ssr_lake0, clamp(at, vec2i(0), vec2i(textureDimensions(xps_ssr_lake0, 0)) - 1), 0).rgb;
        }
    }
    c = mix(c, h.rgb, h.a);
    if (xps_ssr.reach.z > 0.0) { c = c * (1.0 + xps_ssr.reach.z * xps_ssr_fresnel(r)); }
    return vec4f(c, cube.a);
}
"#;

/// The fetch of a world pass's marked cube reflection with the view's
/// floor mirror ahead of the probe (docs/engine/native-render/post/graphics-options.md,
/// "The floor mirror"): the march first; where it misses, the floor
/// mirror where the view has one (`floor.z`) and the fragment lies on its
/// plane, within `floor.w` of `floor.x` in world height (the camera's,
/// `centre.z`, plus the rise of its view-space point); else the live probe
/// where the view has one drawn (`eye.w`), else the material's cube. The
/// cube's alpha stays and the pass's combiners weigh the result.
///
/// The mirror is drawn at the view's own pixels under the camera reflected
/// about the plane, so the lookup is the lake's: the fragment's pixel,
/// moved by the lean of the surface's reflection from the flat plane's
/// times `lake.w` half viewports. Only the mirror `floor.y` names is
/// loaded, and only on the plane.
pub(crate) const WGSL_FLOOR: &str = r#"
fn xps_ssr_fetch_floor(cube: vec4f, probe: vec4f, r: vec3f) -> vec4f {
    let h = xps_ssr_trace(r);
    let fl = xps_ssr.plane;
    var c = select(cube.rgb, probe.rgb, xps_ssr.eye.w > 0.5);
    // The mirror is read only where it can show: a view that has one, a
    // march that did not hit outright, and a fragment on its plane.
    if (fl.z > 0.5 && h.a < 1.0) {
        let rect = xps_ssr.rect;
        let ndc = vec2f((xps_frag.x - rect.x) / rect.z * 2.0 - 1.0, 1.0 - (xps_frag.y - rect.y) / rect.w * 2.0);
        let k = ndc + xps_ssr.centre.xy;
        let w0 = xps_ssr_frag_depth();
        let p = vec3f(k.x * xps_ssr.proj.x * w0, k.y * xps_ssr.proj.y * w0, w0);
        // World up in view space: the basis' third column.
        let up = vec3f(xps_ssr.basis[0].z, xps_ssr.basis[1].z, xps_ssr.basis[2].z);
        let z = xps_ssr.centre.z + dot(up, p);
        if (abs(z - fl.x) < fl.w) {
            let i = normalize(vec3f(k.x * xps_ssr.proj.x, k.y * xps_ssr.proj.y, 1.0));
            let flat_r = i - 2.0 * dot(i, up) * up;
            let d = vec3f(dot(xps_ssr.basis[0].xyz, r), dot(xps_ssr.basis[1].xyz, r), dot(xps_ssr.basis[2].xyz, r));
            let lean = d / max(length(d), 1e-5) - flat_r;
            let s = xps_frag.xy + vec2f(lean.x, -lean.y) * xps_ssr.lake.w * rect.zw * 0.5;
            let lo = vec2i(rect.xy);
            let hi = max(lo, vec2i(rect.xy + rect.zw) - 1);
            let at = clamp(vec2i(floor(s)), lo, hi);
            if (fl.y > 0.5) {
                c = textureLoad(xps_ssr_lake1, clamp(at, vec2i(0), vec2i(textureDimensions(xps_ssr_lake1, 0)) - 1), 0).rgb;
            } else {
                c = textureLoad(xps_ssr_lake0, clamp(at, vec2i(0), vec2i(textureDimensions(xps_ssr_lake0, 0)) - 1), 0).rgb;
            }
        }
    }
    c = mix(c, h.rgb, h.a);
    if (xps_ssr.reach.z > 0.0) { c = c * (1.0 + xps_ssr.reach.z * xps_ssr_fresnel(r)); }
    return vec4f(c, cube.a);
}
"#;

/// The water's own read of a lake mirror (`wgsl_water` only, so the
/// programs of `WGSL_LAKE` keep their text): the mirror's colour for a
/// surface at the mirror's height, with no march and no glass boost.
///
/// The mirror covers the same viewport, so the answer needs no
/// search: the same lookup as `xps_ssr_fetch_lake`'s, the surface's
/// reflection moved by the bump's lean. The four filtered reads spread
/// with distance as the wave normals lose detail. Clamp their centres to
/// this view so neither the footprint nor the linear sampler can cross a
/// split-screen seam. The water applies Fresnel once.
pub(crate) const WGSL_WATER_MIRROR: &str = r#"
fn xps_ssr_mirror_tap(t: texture_2d<f32>, p: vec2f, lo: vec2i, hi: vec2i, radius: f32) -> vec3f {
    let texel = 1.0 / vec2f(textureDimensions(t, 0));
    let low = vec2f(lo) + 0.5;
    let high = vec2f(hi) + 0.5;
    // Rotated grid, centred on the displaced ray. At the eye all four
    // taps coincide, giving the original bilinear sample.
    let a = vec2f(1.0, 0.5) * radius;
    let b = vec2f(-a.y, a.x);
    let c0 = textureSampleLevel(t, xps_ssr_probe_samp, clamp(p - a, low, high) * texel, 0.0).rgb;
    let c1 = textureSampleLevel(t, xps_ssr_probe_samp, clamp(p + a, low, high) * texel, 0.0).rgb;
    let c2 = textureSampleLevel(t, xps_ssr_probe_samp, clamp(p - b, low, high) * texel, 0.0).rgb;
    let c3 = textureSampleLevel(t, xps_ssr_probe_samp, clamp(p + b, low, high) * texel, 0.0).rgb;
    return (c0 + c1 + c2 + c3) * 0.25;
}

fn xps_ssr_water_mirror(r: vec3f, scene_size: vec2f, range: f32) -> vec3f {
    let lake = xps_ssr.lake;
    let rect = xps_ssr.rect;
    let ndc = vec2f((xps_frag.x - rect.x) / rect.z * 2.0 - 1.0, 1.0 - (xps_frag.y - rect.y) / rect.w * 2.0);
    let k = ndc + xps_ssr.centre.xy;
    let w0 = xps_ssr_frag_depth();
    let p = vec3f(k.x * xps_ssr.proj.x * w0, k.y * xps_ssr.proj.y * w0, w0);
    let up = vec3f(xps_ssr.basis[0].z, xps_ssr.basis[1].z, xps_ssr.basis[2].z);
    let z = xps_ssr.centre.z + dot(up, p);
    let second = lake.z > 1.5 && abs(z - lake.y) < abs(z - lake.x);
    let i = normalize(vec3f(k.x * xps_ssr.proj.x, k.y * xps_ssr.proj.y, 1.0));
    let flat_r = i - 2.0 * dot(i, up) * up;
    let d = vec3f(dot(xps_ssr.basis[0].xyz, r), dot(xps_ssr.basis[1].xyz, r), dot(xps_ssr.basis[2].xyz, r));
    let lean = d / max(length(d), 1e-5) - flat_r;
    // Both mirrors share an extent. Scale the ripple and the viewport
    // together. Restore part of the ripple lost to distance damping.
    let rough = smoothstep(6.0, 36.0, range);
    let scale = vec2f(textureDimensions(xps_ssr_lake0, 0)) / scene_size;
    let radius = rough * min(1.5, rect.w * scale.y / 480.0);
    let s = (xps_frag.xy + vec2f(lean.x, -lean.y) * lake.w * rect.zw * (0.5 + 0.35 * rough)) * scale;
    let lo = vec2i(round(rect.xy * scale));
    let hi = max(lo, vec2i(round((rect.xy + rect.zw) * scale)) - 1);
    if (second) {
        return xps_ssr_mirror_tap(xps_ssr_lake1, s, lo, hi, radius);
    }
    return xps_ssr_mirror_tap(xps_ssr_lake0, s, lo, hi, radius);
}
"#;

/// The fetch of a water surface's reflection image read through the bump
/// (`PixelOptions::ssr_pool`: a pool's `water_reflection` image, the sea's
/// planar target), after [`wgsl_lake`]'s declarations: the march along the
/// flat water's reflection of the view ray first; where it misses, the
/// view's lake mirror at the fragment's pixel moved by the bump's offset
/// (`bump`, in the image's coordinates, times `lake.w` viewports); where
/// the view has no mirror (`lake.z` 0), the image itself, as retail reads
/// it. The image's alpha stays.
///
/// The stage has no reflection vector of its own: the flat water's is the
/// view ray with its world z turned, taken back to world space by the
/// transposed basis (its rows are orthonormal). The mirror is the one
/// whose height is nearest the fragment's world z, as
/// [`WGSL_LAKE`]'s.
pub(crate) const WGSL_POOL: &str = r#"
fn xps_ssr_fetch_pool(image: vec4f, bump: vec2f) -> vec4f {
    let rect = xps_ssr.rect;
    let lake = xps_ssr.lake;
    let ndc = vec2f((xps_frag.x - rect.x) / rect.z * 2.0 - 1.0, 1.0 - (xps_frag.y - rect.y) / rect.w * 2.0);
    let k = ndc + xps_ssr.centre.xy;
    let w0 = xps_ssr_frag_depth();
    let p = vec3f(k.x * xps_ssr.proj.x * w0, k.y * xps_ssr.proj.y * w0, w0);
    let up = vec3f(xps_ssr.basis[0].z, xps_ssr.basis[1].z, xps_ssr.basis[2].z);
    let z = xps_ssr.centre.z + dot(up, p);
    let second = lake.z > 1.5 && abs(z - lake.y) < abs(z - lake.x);
    let i = normalize(vec3f(k.x * xps_ssr.proj.x, k.y * xps_ssr.proj.y, 1.0));
    let flat_v = i - 2.0 * dot(i, up) * up;
    let r = flat_v.x * xps_ssr.basis[0].xyz + flat_v.y * xps_ssr.basis[1].xyz + flat_v.z * xps_ssr.basis[2].xyz;
    let h = xps_ssr_trace(r);
    var c = image.rgb;
    // The mirror is read only where it can show (see `xps_ssr_fetch_lake`).
    if (lake.z > 0.5 && h.a < 1.0) {
        let s = xps_frag.xy + bump * lake.w * rect.zw;
        let lo = vec2i(rect.xy);
        let hi = max(lo, vec2i(rect.xy + rect.zw) - 1);
        let at = clamp(vec2i(floor(s)), lo, hi);
        if (second) {
            c = textureLoad(xps_ssr_lake1, clamp(at, vec2i(0), vec2i(textureDimensions(xps_ssr_lake1, 0)) - 1), 0).rgb;
        } else {
            c = textureLoad(xps_ssr_lake0, clamp(at, vec2i(0), vec2i(textureDimensions(xps_ssr_lake0, 0)) - 1), 0).rgb;
        }
    }
    c = mix(c, h.rgb, h.a);
    if (xps_ssr.reach.z > 0.0) { c = c * (1.0 + xps_ssr.reach.z * xps_ssr_fresnel(r)); }
    return vec4f(c, image.a);
}
"#;

/// The texture coordinate a pool whose bump stage holds a cube takes its
/// view from: `water_pool`'s `oT3`, the fresnel stage's, which the vertex
/// program writes as `0.5 + 0.5 * normalize(eye - p).xy` (`c[7]` the eye,
/// `c[5].w` one half; both classifications, world and rigid). Its `oT1`,
/// the stage the cube is bound to, is the screen position, not a direction
/// (docs/engine/native-render/post/graphics-options.md, "The lake
/// mirrors").
pub const POOL_VIEW_COORD: usize = 3;

/// The reflection a pool's cube on a bump stage is read along
/// (`PixelOptions::ssr_pool` on a stage with a cube bound: Delta's
/// `temple_pool_water` and `grotto_water`, `cubemap_temple` and
/// `cubemap_grotto` on `water_pool`'s 2D bump stage), in world space: the
/// view's reflection off the flat water, leaned by the bump's offset
/// (`bump`, the stage's du and dv, along world x and y), as
/// [`pool_reflection`] computes it on the CPU. The view `v` (towards the
/// eye) is rebuilt from its horizontal part in [`POOL_VIEW_COORD`]: z is
/// what keeps it a unit vector, positive for an eye above the water.
///
/// The fetch is then `xps_ssr_fetch_pool_cube`: the march along that
/// reflection where it hits (Reflections Full), else the cube. The lake
/// mirror is not read: the cube is the reflection the pool's author
/// captured at it, the temple's canopy and walls included, which a mirror
/// cannot show (its objects are the view's planned ones only), so a mirror
/// there drew the sky over most of the pool. A frame with no copies binds
/// the group of all zeros (Retail and Planar): no march, the cube alone.
pub(crate) const WGSL_POOL_CUBE: &str = r#"
fn xps_ssr_pool_r(view: vec4f, bump: vec2f) -> vec3f {
    let v = view.xy * 2.0 - 1.0;
    let vz = sqrt(max(1.0 - dot(v, v), 0.0));
    return normalize(vec3f(bump - v, vz));
}

fn xps_ssr_fetch_pool_cube(cube: vec4f, r: vec3f) -> vec4f {
    let h = xps_ssr_trace(r);
    var c = mix(cube.rgb, h.rgb, h.a);
    if (xps_ssr.reach.z > 0.0) { c = c * (1.0 + xps_ssr.reach.z * xps_ssr_fresnel(r)); }
    return vec4f(c, cube.a);
}
"#;

/// [`WGSL_POOL_CUBE`]'s `xps_ssr_pool_r` on the CPU: the world direction a
/// pool's cube is read along for the view coordinate `view` (the
/// interpolated [`POOL_VIEW_COORD`], `0.5 + 0.5 * v.xy`) and the bump
/// offset `bump`.
pub fn pool_reflection(view: [f32; 2], bump: [f32; 2]) -> [f32; 3] {
    let v = [view[0] * 2.0 - 1.0, view[1] * 2.0 - 1.0];
    let vz = (1.0 - v[0] * v[0] - v[1] * v[1]).max(0.0).sqrt();
    let r = [bump[0] - v[0], bump[1] - v[1], vz];
    let len = (r[0] * r[0] + r[1] * r[1] + r[2] * r[2]).sqrt().max(1e-6);
    r.map(|c| c / len)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A mirror fetch loads the lake texture only where the mirror can
    /// show (a view with one, a march that did not hit outright) and only
    /// the one the fragment's height picks: the picture is the old
    /// two-load `select`'s.
    #[test]
    fn the_mirror_fetches_load_one_mirror_where_it_shows() {
        for (name, src) in [("lake", WGSL_LAKE), ("pool", WGSL_POOL)] {
            assert!(src.contains("if (lake.z > 0.5 && h.a < 1.0)"), "{name}: guarded");
            assert_eq!(src.matches("textureLoad(xps_ssr_lake0").count(), 1, "{name}: one load of mirror 0");
            assert_eq!(src.matches("textureLoad(xps_ssr_lake1").count(), 1, "{name}: one load of mirror 1");
            assert!(src.contains("if (second) {"), "{name}: the picked mirror alone");
            assert!(src.contains("c = mix(c, h.rgb, h.a);"), "{name}: the march's weight");
            assert!(!src.contains("select(m0, m1, second)"), "{name}: no unconditional pair of loads");
        }
    }

    /// The water's mirror read is a filtered lookup with no march and no
    /// glass boost, and only the water's module holds it.
    #[test]
    fn the_water_reads_its_mirror_filtered_with_no_march_or_boost() {
        let m = WGSL_WATER_MIRROR;
        assert!(!m.contains("xps_ssr_trace") && !m.contains("reach.z") && !m.contains("xps_ssr_fresnel"), "{m}");
        assert_eq!(m.matches("textureSampleLevel(t,").count(), 4);
        assert_eq!(m.matches("low, high) * texel").count(), 4, "each tap stays inside the view");
        assert!(m.contains("smoothstep(6.0, 36.0, range)") && m.contains("let radius = rough * min(1.5,"));
        assert!(m.contains("xps_ssr_mirror_tap(xps_ssr_lake0") && m.contains("xps_ssr_mirror_tap(xps_ssr_lake1"));
        assert!(wgsl_water().contains("fn xps_ssr_water_mirror("));
        assert!(!wgsl_lake().contains("xps_ssr_water_mirror"), "the object programs keep their text");
    }
}
