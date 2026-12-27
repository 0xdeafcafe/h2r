//! Pixel shader definition to WGSL.
//!
//! Order of evaluation, as on the NV2A: texture stages 0..3 (later stages can
//! read earlier results), then the general combiners in order, then the
//! final combiner, then alpha test. The body lives in `xps_program`, which
//! returns a colour and a kill flag; `fs_main` discards on the flag, so all
//! texture sampling happens in uniform control flow.

use super::*;
use crate::common;
use std::fmt::Write;

/// `D3DCMPFUNC` for the alpha test, which wgpu does not have in fixed
/// function.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[allow(missing_docs)]
pub enum AlphaFunc {
    Never,
    Less,
    Equal,
    LessEqual,
    Greater,
    NotEqual,
    GreaterEqual,
    Always,
}

impl AlphaFunc {
    pub(crate) fn op(self) -> Option<&'static str> {
        Some(match self {
            Self::Less => "<",
            Self::Equal => "==",
            Self::LessEqual => "<=",
            Self::Greater => ">",
            Self::NotEqual => "!=",
            Self::GreaterEqual => ">=",
            Self::Never | Self::Always => return None,
        })
    }
    /// Evaluates the comparison the way the generated code does.
    pub fn passes(self, alpha_255: f32, reference: f32) -> bool {
        match self {
            Self::Never => false,
            Self::Always => true,
            Self::Less => alpha_255 < reference,
            Self::Equal => alpha_255 == reference,
            Self::LessEqual => alpha_255 <= reference,
            Self::Greater => alpha_255 > reference,
            Self::NotEqual => alpha_255 != reference,
            Self::GreaterEqual => alpha_255 >= reference,
        }
    }
}

/// Per-pipeline state outside the `D3DPIXELSHADERDEF` that changes the code.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PixelOptions {
    /// Dimension of the texture bound to each stage, when known. D3D's
    /// `PS_GLOBALFLAGS_TEXMODE_ADJUST` turns PROJECT2D/PROJECT3D/CUBEMAP
    /// into whichever matches the bound texture; set this to get the same.
    pub texture_dims: [Option<TextureDim>; 4],
    /// `D3DTSS_ALPHAKILL` per stage: kill when the fetched alpha is 0.
    pub alpha_kill: [bool; 4],
    /// `D3DTSS_COLORSIGN` per stage as [`bits::color_sign`] masks
    /// ([`bits::SIGN_R`] ...): the channels the texture unit reads as
    /// signed bytes. The bound texture must store such a channel's
    /// two's-complement byte `s` biased, as the unsigned byte `s + 128`
    /// (`gfx::texture::DecodeOptions::signed`), so that filtering
    /// interpolates signed values; the shader maps the filtered value `v`
    /// to `max(2v - 256/255, -1)`, i.e. `2s/255`, which is what Xbox
    /// captures show (byte 127 reads as 254/255, not 1).
    pub color_sign: [u8; 4],
    /// Per stage, the axes (bit 0 u, 1 v, 2 w) on which the shader, not the
    /// sampler, supplies the border: a 2D or 3D sample whose coordinate is
    /// outside `[0, 1]` on such an axis reads `border[n]` of the uniforms
    /// instead. Used for signed or arbitrary-colour borders and when the
    /// host lacks border addressing; the sampler then clamps to the edge.
    /// Linear filtering across the boundary is approximated. Cube maps are
    /// never bordered.
    pub border: [u8; 4],
    /// Alpha test; `None` disables it.
    pub alpha_test: Option<AlphaFunc>,
    /// Two-sided lighting: back faces read `oB0`/`oB1` as `v0`/`v1`.
    pub two_sided_lighting: bool,
    /// Flat colour interpolation (must match the vertex side).
    pub flat_shading: bool,
    /// Sample mip level 0 with `textureSampleLevel` instead of
    /// `textureSample`, so `xps_program` can run where there are no
    /// derivatives (compute; the GPU tests use this). Textures are then
    /// never minified.
    pub explicit_lod: bool,
    /// Apply the 32 by 32 polygon stipple mask in the fragment shader.
    pub stipple: bool,
    /// Stages whose texture is a shadow map (a depth format): PROJECT2D
    /// and PROJECT3D on a 2D texture compare instead of sampling colour
    /// (see [`super::shadow`]).
    pub shadow: [Option<super::shadow::Shadow>; 4],
    /// W-buffering (`SET_CONTROL0` z-perspective, `D3DZB_USEW`): the
    /// fragment writes its depth as the interpolated w plus the polygon
    /// offset, over the depth full scale (`Uniforms::depth`), as the NV2A
    /// stores it. The vertex stage must clip w (`VertexUniforms::w_clip`).
    #[serde(default)]
    pub w_buffer: bool,
    /// Stages (bit `n` for stage `n`) whose texture is a coverage-
    /// antialiased glyph atlas being magnified (a font cache drawn at a
    /// render scale above 1). A 2D projective fetch on such a stage
    /// rebuilds the edges at the host's resolution ([`GLYPH_WGSL`]); the
    /// guest's filter is ignored there. Needs derivatives, so it is
    /// ignored with [`explicit_lod`](Self::explicit_lod). Zero (the
    /// default) leaves the program as it was, byte for byte.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub glyph: u8,
    /// Stages (bit `n` for stage `n`) whose plain 2D projective fetch is
    /// the lightmap: where `xps.alpha_ref.y` is 1 (the Lightmap Filtering
    /// row's Bicubic) the stage reads [`BICUBIC_WGSL`]'s four bilinear
    /// taps in place of one, the same colours without the texel blocks;
    /// at 0 it is the guest's fetch. Zero (the default) leaves the
    /// program as it was, byte for byte.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub bicubic: u8,
    /// Stages (bit `i` for stage `i`) whose plain 2D or 3D projective
    /// fetch reads the stage's border colour where the coordinate's `w`
    /// is negative: a point behind the projector, which dividing by `w`
    /// would mirror back into the texture. A light's gel and attenuation
    /// stages set it (`native_render::program`, "behind the projector").
    /// Zero (the default) is retail's program, byte for byte, and is left
    /// out of persisted keys.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub behind_clip: u8,
    /// Hard shadows (Vibey lighting, docs/engine/native-render/lighting/vibey-lighting.md, "The edge"):
    /// per shadow stage, the stages that sample the same shadow map, as a
    /// mask (bit `n` for stage `n`). A shadow stage with a non-zero mask
    /// compares once, at the nearest texel, at the mean of those stages'
    /// coordinates: no percentage-closer filter, and taps spread over
    /// stages of one map fall on one point ([`super::shadow`]). Only the
    /// render-scale view sets it. All zero (the default) is retail's
    /// lookup, byte for byte, and is left out of persisted keys.
    #[serde(default, skip_serializing_if = "no_hard_shadow")]
    pub hard_shadow: [u8; 4],
    /// Stages (bit `i` for stage `i`) using the Sharp shadow filter
    /// ([`super::shadow`]). Sharp takes precedence over Hard for a stage.
    /// With explicit LOD the same filter uses a zero-width screen footprint.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub sharp_shadow: u8,
    /// Stages (bit `i` for stage `i`) whose cube fetch is a reflection to
    /// march in screen space before the cube answers ([`super::ssr`]):
    /// `CUBEMAP`, `DOT_RFLCT_SPEC`, `DOT_RFLCT_SPEC_CONST` and
    /// `DOT_STR_CUBE` stages with a cube bound. The module then reads the
    /// resources of [`super::ssr::GROUP`] ([`PixelShader::ssr`]). Zero (the
    /// default) is retail's, byte for byte, and is left out of persisted
    /// keys.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub ssr: u8,
    /// Stages (bit `i` for stage `i`) that fetch the ocean's planar mirror
    /// (target `0x15`, a plain projective 2D fetch). A marked cube
    /// reflection ([`Self::ssr`]) in a program with one takes that fetch,
    /// not the cube, where the march misses ([`super::ssr::WGSL_PLANAR`]).
    /// Zero (the default) is the cube's fallback and is left out of
    /// persisted keys.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub ssr_planar: u8,
    /// The pass is a water surface whose plane the frame graph mirrors (a
    /// lake, not the ocean): its marked cube reflections ([`Self::ssr`])
    /// fall back, where the march misses, to the view's lake mirror at the
    /// fragment's pixel moved by the bump's distortion
    /// ([`super::ssr::WGSL_LAKE`]), and to the cube where the view has no
    /// mirror. The module then also declares the mirrors
    /// ([`super::ssr::LAKE_BINDINGS`]). A program with a planar stage
    /// ([`Self::ssr_planar`]) keeps that one. `false` (the default) is the
    /// program without it, byte for byte, and is left out of persisted
    /// keys.
    #[serde(default, skip_serializing_if = "is_false")]
    pub ssr_mirror: bool,
    /// Stages (bit `i` for stage `i`) that may be a water surface's
    /// reflection image read through the bump (a pool's `water_reflection`
    /// image, the sea's planar target): the first that is a bump-mapped
    /// 2D fetch (`BUMPENVMAP`, `BUMPENVMAP_LUM`) takes the march, then the
    /// view's lake mirror at the fragment's pixel moved by the bump, then
    /// its own image ([`super::ssr::WGSL_POOL`]). The module then reads
    /// [`super::ssr::GROUP`] with the mirrors. Zero (the default) is the
    /// program without it, byte for byte, and is left out of persisted
    /// keys.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub ssr_pool: u8,
    /// The pass is an object's in the marched layer: its marked cube
    /// reflections ([`Self::ssr`]) fall back, where the march misses, to
    /// the live environment probe ([`super::ssr::WGSL_PROBE`]) where the
    /// view has one drawn, and to the cube where it has none. The module
    /// then also declares the probe ([`super::ssr::PROBE_BINDING`]). A
    /// program with a planar stage ([`Self::ssr_planar`]), a lake's
    /// ([`Self::ssr_mirror`]) or a pool's ([`Self::ssr_pool`]) keeps that
    /// one. `false` (the default) is the program without it, byte for
    /// byte, and is left out of persisted keys.
    #[serde(default, skip_serializing_if = "is_false")]
    pub ssr_probe: bool,
    /// The pass is a world surface's (a structure part that is not water)
    /// in the marched layer, which may lie on the view's floor mirror: with
    /// [`Self::ssr_probe`], its marked cube reflections fall back, where
    /// the march misses, to the view's floor mirror where the fragment lies
    /// on its plane ([`super::ssr::Floor`]), then the probe, then the cube
    /// ([`super::ssr::WGSL_FLOOR`]). The module then also declares the
    /// mirrors ([`super::ssr::LAKE_BINDINGS`]) and the floor row. Without
    /// [`Self::ssr_probe`] it is no bit. `false` (the default) is the
    /// program without it, byte for byte, and is left out of persisted
    /// keys.
    #[serde(default, skip_serializing_if = "is_false")]
    pub ssr_floor: bool,
    /// Stages (bit `i` for stage `i`) whose fetch is the ocean's planar
    /// mirror drawn from the view's own camera (Reflections Planar and
    /// Full, [`super::water_fresnel`]): the first marked stage with a
    /// texture reads it at the fragment's pixel moved by the bump, and the
    /// pass's combiners weigh and fog it as they do retail's. The module
    /// then reads [`super::water_fresnel::BINDING`] in group 0.
    /// Zero (the default) is the program without it, byte for byte, and
    /// is left out of persisted keys.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub water_fresnel: u8,
    /// The stage that fetches the world's lightmap, when the pass draws
    /// the live sun (docs/engine/native-render/lighting/dynamic-lighting.md, "The frame"). Its
    /// plain 2D fetch is the indirect page `I`; the program also reads
    /// the direct page `D` and the sun's cascades ([`SUN_BINDINGS`]) and
    /// puts `I + D * S` in its place, `S` the cascade lookup at the
    /// fragment's world position. `None` (the default) is retail's
    /// program, byte for byte, and is left out of persisted keys.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sun_stage: Option<u8>,
    /// The world's lightmap stage draws our own lightmap bundle
    /// (docs/engine/native-render/lighting/gpu-lightmaps.md, "What layer 3
    /// draws"): beside the stage's plain 2D fetch the program samples the
    /// bundle's layers at the same coordinates ([`LIGHTMAP_ARM_BINDINGS`])
    /// and puts [`LIGHTMAP_WGSL`]'s irradiance in the fetch's place,
    /// `ambient_c * (1 + s * dot(vec_c, n - z)) + k_c * max(0, dot(sun, n)) * shade`,
    /// `shade` the sun layer's baked `V`, or the cascades' lit fraction
    /// under Lighting Dynamic, where `sun` is also the live sun turned
    /// into the texel's tangent frame (`xps_lm_live_sun`). The arm's block
    /// ([`LightmapArmBlock`]) carries `k`, `s`, which shade, the bake's sun
    /// and whether the bundle draws;
    /// where it does not the stage's own page is the colour, as retail's.
    /// Takes the place of [`Self::sun_stage`]. `None` (the default) is
    /// retail's program, byte for byte, and is left out of persisted keys.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lightmap_arm: Option<LightmapArm>,
    /// With [`Self::lightmap_arm`], the arm is Lighting Dynamic's own
    /// lightmap stage ([`DYNAMIC_LIGHT_WGSL`]): it reads no lightmap page, no
    /// chart remap, no ambient, vector or sun layer, no roof field and no
    /// blockers. The stage's colour is the hemisphere ambient of the
    /// fragment's cluster, a warm ground bounce, the cluster's lights and
    /// the live sun over `xps_sun_lit`, all from one storage buffer
    /// ([`DYNAMIC_LIGHT_BINDINGS`]). The stage's own page is not bound
    /// (its sampler is). `false` (the default) is the bundle's arm, byte
    /// for byte, and is left out of persisted keys.
    #[serde(default, skip_serializing_if = "is_false")]
    pub dynamic_light: bool,
    /// With [`Self::lightmap_arm`], the arm program also holds Dynamic's own
    /// stage ([`DYNAMIC_LIGHT_WGSL`]) as a branch: where the draw block's
    /// `w` ([`DYNAMIC_BRANCH_BINDINGS`]) is 1 the stage is the cluster's
    /// light on the bumped normal with the map's daylight detail where a
    /// page is present; where it is 0 the bundle's arm is, as
    /// without the option. One program draws every Lighting value, so the
    /// page, its layers and the cluster constants are all bound. `false`
    /// (the default) is left out of persisted keys.
    #[serde(default, skip_serializing_if = "is_false")]
    pub dynamic_branch: bool,
    /// The pass is an object's lit pass that receives the live sun's
    /// shadow (docs/engine/native-render/lighting/dynamic-lighting.md, slice 5): the vertex-lit
    /// diffuse `v0` is scaled by [`sun_receive_wgsl`]'s `xps_sun_receive`
    /// of the object's direct share (`xps.eye.w`). The sun's block,
    /// cascades and sampler are bound as group [`SUN_RECEIVE_GROUP`]. A
    /// draw whose share is zero, or whose block is off, is retail's
    /// colour exactly. `false` (the default) is retail's program, byte
    /// for byte, and is left out of persisted keys.
    #[serde(default, skip_serializing_if = "is_false")]
    pub sun_receive: bool,
    /// A live object pass whose vertex program supplies T2.xy only and
    /// whose combiner multiplies ambient by twice the expanded T2.b.
    #[serde(default, skip_serializing_if = "is_false")]
    pub fitted_ambient_weight: bool,
    /// The pass is a light's receiver (layer 11) in Lighting Dynamic
    /// (docs/engine/native-render/lighting/dynamic-lighting.md, slice 6): each shadow stage
    /// (`shadow[i]`) is [`local_receive_wgsl`]'s `xps_local_receive` of the
    /// light's slot (`xps.eye.w`, the slot plus one, 0 for none) at the
    /// fragment's world position, in place of the depth-map compare. The
    /// sun's block sits in group 1 at [`SUN_BINDINGS`] (the view's rows
    /// rebuild the world position) and the lookup's resources at
    /// [`LOCAL_RECEIVE_BINDINGS`]. `false` (the default) is retail's
    /// program, byte for byte, and is left out of persisted keys.
    #[serde(default, skip_serializing_if = "is_false")]
    pub local_shadow: bool,
    /// Stages (bit `i` for stage `i`) that peek a two-layer target: a plain
    /// 2D projective fetch declared as `texture_2d_array<f32>` and sampled
    /// at layer `xps_eye`, the eye `fs_stereo` takes from
    /// `@builtin(view_index)` (0 in every other entry, so a per-eye
    /// pipeline reads layer 0 of a one-layer array view). The stage's
    /// texture is bound as a `D2Array` view. A stage that is a glyph atlas,
    /// the sun's lightmap, a shadow map or not a plain 2D fetch cannot be
    /// layered: the translation says so. Zero (the default) is retail's
    /// program, byte for byte, and is left out of persisted keys.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub layered: u8,
    /// The pass is a sky part that goes out between two elevations, which no
    /// sky asks for (docs/engine/native-render/post/clouds.md, "One kind at a
    /// time"): the output's alpha is scaled by
    /// [`SKY_FADE_WGSL`]'s `xps_sky_fade` of the fragment's elevation, 1
    /// below the band, 0 above it. The program must not read
    /// `xps.bump_mat` (no `BUMPENVMAP` stage): its rows carry the view's
    /// rays and the band ([`sky_fade_rows`]). `false` (the default) is
    /// retail's program, byte for byte, and is left out of persisted keys.
    #[serde(default, skip_serializing_if = "is_false")]
    pub sky_fade: bool,
    /// The pass draws a world debug view's flat grey
    /// ([`DEBUG_GREY`], docs/apps/studio/inspect.md, "Views"): the output's
    /// colour is the grey, its alpha the program's own, so blends and
    /// alpha tests keep the draw's shape. `false` (the default) is
    /// retail's program, byte for byte, and is left out of persisted keys.
    #[serde(default, skip_serializing_if = "is_false")]
    pub debug_grey: bool,
    /// A material look's gains (docs/engine/native-render/material-look.md):
    /// the final combiner's specular term and the cube reflection stages'
    /// colour are scaled by [`Shine`], weighed by `1 - xps.tex_scale[0].z`
    /// (the frame's weight: 0 where the uniform keeps its default 1, so a
    /// draw that does not set it is retail's colour exactly). `None` (the
    /// default) is retail's program, byte for byte, and is left out of
    /// persisted keys.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shine: Option<Shine>,
}

/// The gains of a [`PixelOptions::shine`] program, in thousandths (1000 is
/// the shader as authored; whole numbers so the options hash).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct Shine {
    /// The specular term: the final combiner's `E * F` product, or the
    /// vertex specular `v1` where the pass has the default final combiner.
    pub specular: u16,
    /// The exponent on the specular product (above 1000 narrows it).
    pub gloss: u16,
    /// The colour a cube reflection stage fetches.
    pub reflection: u16,
}

impl Shine {
    /// Whether the gains change nothing.
    pub fn is_neutral(&self) -> bool {
        self.specular == 1000 && self.gloss == 1000 && self.reflection == 1000
    }

    /// `gain` thousandths as the weighed factor `mix(1.0, g, w)` in WGSL
    /// (`w` is [`SHINE_WEIGHT`]).
    fn factor(gain: u16) -> String {
        format!("mix(1.0, {:.3}, {SHINE_WEIGHT})", f32::from(gain) / 1000.0)
    }
}

/// The grey of a [`PixelOptions::debug_grey`] draw: the level the fixed
/// shaders draw an object's lightmap view with (`models.wgsl`).
pub const DEBUG_GREY: &str = "0.5";

/// The weight of a [`PixelOptions::shine`] draw, as WGSL: 0 at the
/// uniform's default.
pub const SHINE_WEIGHT: &str = "(1.0 - xps.tex_scale[0].z)";

/// The fade of a [`PixelOptions::sky_fade`] program: the elevation sine of
/// the view's ray through the fragment at window position `xy` (host
/// pixels), from the rows [`sky_fade_rows`] puts in `xps.bump_mat`, and the
/// share kept: 1 below the band's low sine, 0 above its high one, a
/// smoothstep between (`sky_clouds::painted_share`).
pub const SKY_FADE_WGSL: &str = r#"
fn xps_sky_fade(xy: vec2f) -> f32 {
    let m = xps.bump_mat;
    let n = vec2f(xy.x * m[3].x + m[3].y, xy.y * m[3].z + m[3].w);
    let d = m[0].xyz * n.x + m[1].xyz * n.y + m[2].xyz;
    let up = d.z / max(length(d), 1e-6);
    return 1.0 - smoothstep(m[0].w, max(m[1].w, m[0].w + 1e-4), up);
}
"#;

/// `xps.bump_mat` for a [`PixelOptions::sky_fade`] draw seen through the
/// clip rows `clip` (`c[0..4]` of a view's constants, over world points),
/// whose window is `scale` and `offset` (`c[10]`, `c[11]`: guest pixels
/// from clip x/w and y/w) in a guest target of `guest` pixels drawn at
/// `host` pixels, fading over the elevation sines `band`. Rows 0 to 2:
/// the world direction through window position (x, y) is
/// `row0 * x' + row1 * y' + row2` (x', y' the clip-space x/w and y/w,
/// `A^-1 (x', y', 1)` of the clip rows x, y and w over directions), with the
/// band's low and high sines in rows 0 and 1's w; row 3: x' and y' from the
/// host pixel, `x' = x * a + b`. `None` when the rows do not invert.
pub fn sky_fade_rows(clip: &[[f32; 4]], scale: [f32; 2], offset: [f32; 2], guest: (u32, u32), host: (u32, u32), band: [f32; 2]) -> Option<[[f32; 4]; 4]> {
    let row = |r: usize| clip.get(r).map(|v| [f64::from(v[0]), f64::from(v[1]), f64::from(v[2])]);
    let (a, b, c) = (row(0)?, row(1)?, row(3)?);
    // The inverse of the 3x3 matrix whose rows are a, b and c: its columns
    // are the cross products over the determinant.
    let cross = |u: [f64; 3], v: [f64; 3]| [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
    let det = a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0]) + a[2] * (b[0] * c[1] - b[1] * c[0]);
    if !det.is_finite() || det.abs() < 1e-12 || scale[0] == 0.0 || scale[1] == 0.0 {
        return None;
    }
    let col = |v: [f64; 3]| v.map(|x| (x / det) as f32);
    let (cx, cy, cw) = (col(cross(b, c)), col(cross(c, a)), col(cross(a, b)));
    let ratio = |g: u32, h: u32| g.max(1) as f32 / h.max(1) as f32;
    let (rx, ry) = (ratio(guest.0, host.0), ratio(guest.1, host.1));
    Some([
        [cx[0], cx[1], cx[2], band[0]],
        [cy[0], cy[1], cy[2], band[1]],
        [cw[0], cw[1], cw[2], 0.0],
        [rx / scale[0], -offset[0] / scale[0], ry / scale[1], -offset[1] / scale[1]],
    ])
}

impl PixelOptions {
    pub(super) fn shadow_filter(&self, stage: usize) -> super::shadow::Filter {
        if self.sharp_shadow & (1 << stage) != 0 {
            super::shadow::Filter::Sharp { derivatives: !self.explicit_lod }
        } else if self.hard_shadow[stage] != 0 {
            super::shadow::Filter::Hard(self.hard_shadow[stage])
        } else {
            super::shadow::Filter::Retail
        }
    }
}

/// The group 1 bindings a program with [`PixelOptions::sun_stage`] adds:
/// the direct page `D` (a `texture_2d<f32>`, sampled with the lightmap
/// stage's sampler), the sun block ([`SUN_WGSL`]'s `XpsSun`), the cascades
/// (`texture_depth_2d_array`) and their comparison sampler.
pub const SUN_BINDINGS: [u32; 4] = [8, 9, 10, 11];

/// Where [`PixelOptions::lightmap_arm`] reads its normal and puts its light.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct LightmapArm {
    /// The stage whose plain 2D fetch is the lightmap.
    pub stage: u8,
    /// An earlier stage whose texel is the pass's bump normal in the
    /// tangent frame (signed channels as they are, unsigned ones as
    /// `2t - 1`): the light is evaluated on it. `None` takes the flat
    /// normal `z`, `light(z)`, which is what a retail lightmap colour is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bump: Option<u8>,
    /// The combiner output that dots [`Self::bump`] with the vertex
    /// lighting vector ([`super::arm::bump_dot`]): 1 where the bundle
    /// draws, since `light(n)` already holds the bump's light; retail's
    /// dot where the stage's own page is the colour. With
    /// [`super::arm::ArmDot::offset`], the alpha sum that offsets the page
    /// by the bump from the flat normal ([`super::arm::bump_offset`]): 0
    /// where the bundle draws. `None` leaves every combiner as retail's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dot: Option<super::arm::ArmDot>,
}

/// The group 1 bindings a program with [`PixelOptions::lightmap_arm`] adds,
/// after the stages', the sun's ([`SUN_BINDINGS`], whose direct page the arm
/// does not read) and the local lights' ([`LOCAL_RECEIVE_BINDINGS`]): the
/// bundle page's `ambient` (`Rgb9e5Ufloat`), `red`, `green`, `blue` and
/// `sun0` (`Rgba8Snorm`) layers, each a `texture_2d<f32>` sampled with the
/// lightmap stage's sampler, then the baked `shade` layer (`Rg8Unorm`, the
/// first sun's, over the page's crop: a one-texel layer where the page has
/// none), then the arm's block ([`LightmapArmBlock`]).
pub const LIGHTMAP_ARM_BINDINGS: [u32; 7] = [16, 17, 18, 19, 20, 21, 22];

/// The group 1 binding a program with [`PixelOptions::lightmap_arm`] adds
/// after [`SKY_VISIBILITY_BINDINGS`]: the bundle page's chart remap
/// (`R32Uint`, read with `textureLoad`;
/// `level_packs::lightmap_bundle::packed::remap_texels`). The arm reads
/// every bundle layer at the stage's coordinates through it
/// ([`LIGHTMAP_ARM_WGSL`]'s `xps_lm_packed`), and the stage's own page at
/// the coordinates as they are (docs/engine/native-render/lighting/gpu-lightmaps.md,
/// "Repacked charts").
pub const LIGHTMAP_REMAP_BINDING: u32 = 27;

/// The group 1 bindings a program with [`PixelOptions::lightmap_arm`] adds
/// after [`LIGHTMAP_ARM_BINDINGS`]: the static world's sky visibility
/// field (`R32Uint`, each cell the highest static surface's world z as
/// `f32` bits, read with `textureLoad`) and its block
/// ([`SKY_VISIBILITY_WGSL`]'s `XpsSky`, `native_render::sky_visibility`).
/// Under Dynamic, where the arm's block says so (`a.x`), the arm's ambient
/// is the open sky's light times the share of the field's taps that see
/// the sky.
pub const SKY_VISIBILITY_BINDINGS: [u32; 2] = [25, 26];

/// The live sky term
/// (docs/engine/native-render/lighting/dynamic-live-gi.md, "Before the
/// bounce exists"), at [`SKY_VISIBILITY_BINDINGS`]. The field is the static
/// world seen from straight above: a point is open to the sky where no
/// static surface stands over it. Five taps (the point lifted off its
/// surface by the bias, and four on a cross `info.z` units out) give a
/// soft edge at an eave, a doorway or a wall's foot; under a roof every tap
/// is shut and the point keeps a quarter of the open sky (an overhang's
/// underside is lit rock in Retail, not black).
/// With no field bound (`info.y` 0) the sky is shut. The CPU twin is
/// `native_render::sky_visibility::RoofField::open`.
pub const SKY_VISIBILITY_WGSL: &str = r#"
struct XpsSky {
    // xy: world x, y to the field's cell coordinates, the scale; zw: the
    // offset.
    map: vec4f,
    // x: the field's edge in cells; y: 1 when a field is bound; z: the
    // taps' distance, world units; w: the bias, world units.
    info: vec4f,
    // rgb: the open sky's light in page units.
    sky: vec4f,
}
@group(1) @binding(25) var xps_sky_tops: texture_2d<u32>;
@group(1) @binding(26) var<uniform> xps_sky: XpsSky;

// 1 where no static surface stands over p (higher than p by more than the
// bias), else 0. Open outside the field.
fn xps_sky_roof(p: vec3f) -> f32 {
    let c = p.xy * xps_sky.map.xy + xps_sky.map.zw;
    if any(c < vec2f(0.0)) || any(c >= vec2f(xps_sky.info.x)) {
        return 1.0;
    }
    let top = bitcast<f32>(textureLoad(xps_sky_tops, vec2i(c), 0).r);
    return select(0.0, 1.0, p.z >= top - xps_sky.info.w);
}

// The share of the sky p sees, on unit normal n, never under 0.25 once a
// field is bound.
fn xps_sky_open(p: vec3f, n: vec3f) -> f32 {
    if xps_sky.info.y < 0.5 {
        return 0.0;
    }
    let q = p + n * xps_sky.info.w;
    let r = xps_sky.info.z;
    let x = vec3f(r, 0.0, 0.0);
    let y = vec3f(0.0, r, 0.0);
    let seen = 0.2 * (xps_sky_roof(q) + xps_sky_roof(q + x) + xps_sky_roof(q - x) + xps_sky_roof(q + y) + xps_sky_roof(q - y));
    // sky_visibility::OCCLUDED_SKY: shade is lit rock, not black.
    return 0.25 + 0.75 * seen;
}

// The sky's light at p on the geometric normal `geo` (any length; zero
// for none: straight up), taken on the side `to_eye` sees: the open sky
// times its visibility, a floor all of it, a wall half, a ceiling none.
fn xps_sky_ambient(p: vec3f, geo: vec3f, to_eye: vec3f) -> vec3f {
    var n = vec3f(0.0, 0.0, 1.0);
    let l = length(geo);
    if l > 1e-12 {
        n = geo / l;
        if dot(n, to_eye) < 0.0 {
            n = -n;
        }
    }
    return xps_sky.sky.rgb * (0.5 + 0.5 * n.z) * xps_sky_open(p, n);
}
"#;

/// `SPREAD`: the shade texels on each side of a sun's edge the `shade`
/// layer's distance spans (`level_packs::lightmap_bundle::SHADE_SPREAD`).
pub const SHADE_SPREAD: f32 = 4.0;

/// The uniform block at the last of [`LIGHTMAP_ARM_BINDINGS`] (`XpsLmArm`),
/// one per bundle page: the page's crop is in it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LightmapArmBlock {
    /// `rgb`: `k`, the sky light's colour times its power; `w`: 1 where the
    /// bundle draws, 0 where the stage's own page does.
    pub k: [f32; 4],
    /// `x`: `s`, the vectors' scale (`level_packs::lightmap_bundle::HALO2_VECTOR_SCALE`);
    /// `y`: 1 where the shade is the cascades' lit fraction (Dynamic), 0
    /// where it is the baked `V`; `z`: 1 where the light is drawn to the
    /// power 1 / 2.2 (`level_packs::lightmap_bundle::Transfer::Gamma22`);
    /// `w`: 1 where the `shade` binding holds the page's smooth shading
    /// normals (`Rgba8Snorm`, `(n, 1)`, over the whole page) in place of the
    /// shade layer, which Dynamic does not read: the arm lights the live
    /// sun's facing on them ([`LIGHTMAP_ARM_WGSL`]'s `xps_lm_smooth`).
    pub p: [f32; 4],
    /// `xyz`: the world-space direction towards the sun the bundle's sun
    /// layer was baked with (`level_packs::lightmap_bundle::Sun::direction`);
    /// `w`: 1 when it is known. Under Dynamic the arm turns the live sun
    /// (the sun block's `light`) into each texel's tangent frame through
    /// it ([`LIGHTMAP_ARM_WGSL`]'s `xps_lm_live_sun`), so the sun's facing
    /// follows the live sun; with `w` 0 the layer's baked facing stays.
    pub d: [f32; 4],
    /// `xy`: the scale and `zw` the offset from the lightmap stage's page
    /// coordinates to the `shade` layer's (`uv * scale + offset`, the
    /// crop's rectangle over the page, `[x, y, w, h]` of `pw` by `ph`:
    /// `(pw / w, ph / h)` and `(-x / w, -y / h)`).
    pub c: [f32; 4],
    /// `xy`: the `shade` layer's size in texels at mip 0; `z`: `edge`, the
    /// tier's penumbra multiplier (1 at Retail); `w`: 1 where the page has
    /// a `shade` layer, 0 where the arm draws `sun.w` as the shade.
    pub h: [f32; 4],
    /// `x`: 1 where, under Dynamic (`p.y` 1), the ambient is the live sky
    /// term in place of the `ambient` layer: the open sky's light times
    /// the static world's sky visibility at the fragment
    /// ([`SKY_VISIBILITY_WGSL`]'s `xps_sky_ambient`), for a page without
    /// baked ambient light; `y`: the share of the
    /// no-bake look (the sky term and the live sun at strength `w`, in the
    /// sun's colour) the arm's light is mixed with, 0 for the page alone
    ///  (`xps_lm_nobake`); `z`: the no-bake sky
    /// term's gain where above 0 (the dial), else 1: the ambient's own
    /// where `y` is 0 (the sky groups), the no-bake look's alone while a
    /// fade runs; `w`: the no-bake sun's strength in page units, read
    /// where `y` is above 0.
    pub a: [f32; 4],
    /// `x`: 1 where the arm evaluates the vectors with Hazel's non-linear
    /// L1 ([`LIGHTMAP_WGSL`]'s `xps_lightmap_halo2_soft`; Evolved and
    /// Dynamic), 0 where it is linear (Retail); `y`: 1 where `ambient` is
    /// read with [`BICUBIC_WGSL`]'s four taps (Dynamic, not VR),
    /// 0 where it is one bilinear tap.
    pub s: [f32; 4],
}

impl LightmapArmBlock {
    /// The block's size in bytes.
    pub const SIZE: usize = 112;

    /// The block of a bundle whose sun is `k` (colour times power) and
    /// whose vectors are stored over `s`, shaded by the cascades when
    /// `live` (Lighting Dynamic) and by the baked `V` otherwise.
    pub fn bundle(k: [f32; 3], s: f32, live: bool) -> Self {
        Self {
            k: [k[0], k[1], k[2], 1.0],
            p: [s, if live { 1.0 } else { 0.0 }, 0.0, 0.0],
            d: [0.0; 4],
            c: [1.0, 1.0, 0.0, 0.0],
            h: [1.0, 1.0, 1.0, 0.0],
            a: [0.0; 4],
            s: [0.0; 4],
        }
    }

    /// This block with Hazel's non-linear L1 for the vectors when `soft`
    /// and the smooth four-tap `ambient` when `bicubic`
    /// (`ProgramSet::install_bundle` sets them for Dynamic).
    pub fn with_look(mut self, soft: bool, bicubic: bool) -> Self {
        self.s = [if soft { 1.0 } else { 0.0 }, if bicubic { 1.0 } else { 0.0 }, 0.0, 0.0];
        self
    }

    /// This block with the page's `shade` layer: `size` its mip 0 in texels
    /// and `crop` its rectangle `[x, y, w, h]` in page texels over a page
    /// of `page` texels. Without this the block's page has no layer and
    /// the arm draws `sun.w`.
    pub fn with_shade(mut self, page: [u32; 2], crop: [u32; 4], size: [u32; 2]) -> Self {
        let [x, y, w, h] = crop.map(|v| v as f32);
        let (w, h) = (w.max(1.0), h.max(1.0));
        self.c = [page[0] as f32 / w, page[1] as f32 / h, -x / w, -y / h];
        self.h = [size[0] as f32, size[1] as f32, self.h[2], 1.0];
        self
    }

    /// This block with the tier's penumbra multiplier (1 at Retail).
    pub fn with_edge(mut self, edge: f32) -> Self {
        self.h[2] = edge;
        self
    }

    /// This block with the direction towards the sun the bundle's sun layer
    /// was baked with (`None`: unknown, the baked facing stays).
    pub fn with_baked_sun(mut self, to_sun: Option<[f32; 3]>) -> Self {
        self.d = match to_sun {
            Some([x, y, z]) => [x, y, z, 1.0],
            None => [0.0; 4],
        };
        self
    }

    /// This block with the light drawn to the power 1 / 2.2 when `gamma`:
    /// the bundle's transfer to the retail page's value.
    pub fn with_gamma(mut self, gamma: bool) -> Self {
        self.p[2] = if gamma { 1.0 } else { 0.0 };
        self
    }

    /// This block with the page's smooth normals bound in the `shade`
    /// layer's place when `smooth` is set.
    pub fn with_live_normal(mut self, smooth: bool) -> Self {
        self.p[3] = if smooth { 1.0 } else { 0.0 };
        self
    }

    /// This block with the live sky term as the ambient when `sky`
    /// (Dynamic's arm on a page that has no live ambient).
    pub fn with_sky_ambient(mut self, sky: bool) -> Self {
        self.a[0] = if sky { 1.0 } else { 0.0 };
        self
    }

    /// This block with the live sky term scaled by `gain` (the no-bake
    /// path's sky dial; 0 or less: 1).
    pub fn with_sky_gain(mut self, gain: f32) -> Self {
        self.a[2] = if gain.is_finite() { gain.max(0.0) } else { 0.0 };
        self
    }

    /// This block mixed with `share` (0 to 1) of the no-bake look: the
    /// sky term (at `sky_gain`) and the live sun at `sun` page units in
    /// the block's sun colour. 0 draws the block's own light alone.
    pub fn with_nobake_fade(mut self, share: f32, sky_gain: f32, sun: f32) -> Self {
        let share = if share.is_finite() { share.clamp(0.0, 1.0) } else { 0.0 };
        self.a[1] = share;
        self.a[3] = if share > 0.0 && sun.is_finite() { sun.max(0.0) } else { 0.0 };
        if share > 0.0 {
            self = self.with_sky_gain(sky_gain);
        }
        self
    }

    /// The block under which the arm draws the stage's own page.
    pub fn retail() -> Self {
        Self::default()
    }

    /// The uniform buffer bytes in WGSL member order.
    pub fn to_bytes(&self) -> Vec<u8> {
        self.k.iter().chain(&self.p).chain(&self.d).chain(&self.c).chain(&self.h).chain(&self.a).chain(&self.s).flat_map(|f| f.to_le_bytes()).collect()
    }
}

/// The bump stage Dynamic's stage lights on: stage `b` before `i` with a
/// texture, and whether its texel is signed (as it is) or biased (`2t - 1`).
fn dynamic_bump(
    options: &PixelOptions,
    arm: Option<LightmapArm>,
    i: usize,
    textures: &[Option<TextureDim>; 4],
) -> Option<(usize, bool)> {
    let b = usize::from(arm?.bump?);
    if b >= i || textures[b].is_none() {
        return None;
    }
    let rgb = bits::SIGN_R | bits::SIGN_G | bits::SIGN_B;
    Some((b, options.color_sign[b] & rgb == rgb))
}

/// The statement block of Dynamic's lightmap stage `i` ([`DYNAMIC_LIGHT_WGSL`]):
/// the cluster's light on the geometric normal, turned by the bump stage's
/// texel where there is one (a fragment entry; a compute entry has no
/// derivatives and lights the geometric normal).
fn dynamic_stage_code(i: usize, bump: Option<(usize, bool)>, explicit_lod: bool, page: Option<String>) -> String {
    let normal = if explicit_lod { "vec3f(0.0)" } else { "cross(dpdx(wpos), dpdy(wpos))" };
    // The face's shadow, its terminator following the smooth shading
    // (xps_sun_lit_soft) where there is a smooth normal.
    let shade = if let Some(sample) = page {
        format!(r#"let dl_soft = dot(xps_n, xps_n) > 0.25;
        let dl_lift = select(0.0, xps_sun_lift(dl_g, dl_n, dl_eye), dl_soft);
        let dl_shadow = xps_sun_pair(1.0 / xps_frag.w, wpos, dl_g, select(1.5, 2.5, dl_soft), dl_lift);
        let dl_live = xps_dl_stage(wpos, dl_b, dl_shadow.x);
        let dl_page = {sample};
        let dl_mix = xps_dl_daylight(dl_page.rgb, dl_b, dl_shadow.y);
        dl_detail = dl_mix.w;
        // The page's share hides the live term, the probes' emissive with
        // it; a glowing surface the bake lit less than the trace keeps the
        // trace's light (Dynamic's probe volume, "Emissive past the page").
        let dl_em = xps_dl_emissive_stage(wpos, dl_b);
        t{i} = vec4f(max(mix(dl_live, dl_mix.rgb, dl_detail), dl_em), dl_page.a);"#)
    } else {
        format!("let dl_lit = select(xps_sun_lit(xps_frag, dl_g), xps_sun_lit_soft(xps_frag, dl_g, dl_n, dl_eye), dot(xps_n, xps_n) > 0.25);\n        t{i} = vec4f(xps_dl_stage(wpos, dl_b, dl_lit), 1.0);")
    };
    let turned = match bump {
        Some((b, signed)) if !explicit_lod => {
            let raw = if signed { format!("t{b}.xyz") } else { format!("t{b}.xyz * 2.0 - 1.0") };
            format!(
                "        let dl_b = xps_dl_bump(dl_n, wpos, (i.t{b}.xy / i.t{b}.w) * xps.tex_scale[{b}].xy, {raw});\n"
            )
        }
        _ => "        let dl_b = dl_n;\n".to_string(),
    };
    format!(
        "{{\n        let wpos = xps_sun_world(xps_frag, 1.0 / xps_frag.w);\n        let dl_eye = xps_sun_world(xps_frag, 0.0) - wpos;\n        let dl_g = {normal};\n        let dl_n = xps_dl_smooth(dl_g, xps_n, dl_eye);\n{turned}        {shade}\n    }}"
    )
}

/// The group 1 bindings a program with [`PixelOptions::dynamic_light`] adds
/// after the stages' and the sun's ([`SUN_BINDINGS`]): the draw's block
/// (`XpsDynDraw`, a uniform, `native_render::cluster_light::DrawBlock`) and
/// the cluster constants (a read-only storage buffer of
/// `native_render::cluster_light::GpuCluster`, indexed by the block's
/// cluster). No lightmap page, remap or layer is bound.
pub const DYNAMIC_LIGHT_BINDINGS: [u32; 2] = [22, 28];

/// [`PixelOptions::dynamic_branch`]'s bindings: the cluster constants
/// (28) and the draw block (29, `XpsDynDraw`; its `w` is 1 where Dynamic's
/// stage draws), the block moved off the arm block's binding.
pub const DYNAMIC_BRANCH_BINDINGS: [u32; 2] = [29, 28];

/// The size in bytes of one cluster's record in the storage buffer
/// ([`DYNAMIC_LIGHT_WGSL`]'s `XpsDynCluster`): fourteen `vec4f`.
pub const DYNAMIC_CLUSTER_STRIDE: usize = 224;

/// The probe volume's bindings in group 1, beside either Dynamic variant's
/// (docs/engine/native-render/lighting/dynamic-cluster-light.md, "Probe
/// volume"): the RGBA16F 3D texture (the nine slots of a probe side by
/// side along x) and its filtering sampler.
pub const DYNAMIC_GI_BINDINGS: [u32; 2] = [30, 31];

/// The cluster record that holds the probe volume's header, after the
/// clusters' own and the outdoor record ([`DYNAMIC_CLUSTER_STRIDE`] bytes
/// each): `upper` xyz the atlas size in probes and w 1 where a baked volume
/// is bound; `ground` x the sun bounce's gain, y the emissive's, z the share
/// of the cluster's hemisphere kept as fill, w 1 where `dynamic.gi` is on.
/// A cluster's own grid is in its record's `box0` (origin xyz, spacing w) and
/// `box1` (size in probes xyz, first atlas slice w; zero for no grid).
pub const DYNAMIC_GI_HEADER: usize = 512;

/// Lighting Dynamic's lightmap stage, in place of [`LIGHTMAP_ARM_WGSL`]'s
/// (docs/engine/native-render/lighting/dynamic-lighting.md): the colour a
/// retail lightmap gave the world is, from the fragment's cluster
/// constants,
///
/// `hemisphere(n) + bounce * (0.5 - 0.5 n.z) + sum(light_i diffuse) + sun * max(0, dot(sun, n)) * xps_sun_lit`
///
/// `hemisphere` is the ground colour to the upper colour by `0.5 + 0.5 n.z`.
/// Where the cluster has a probe grid ([`DYNAMIC_GI_BINDINGS`], header at
/// cluster record [`DYNAMIC_GI_HEADER`]) `hemisphere(n)` and `bounce` give
/// way to the grid's sky, sun-bounce and emissive terms at the point.
/// There is no page, chart remap, vector, roof field or blocker; the
/// geometric normal faces the eye. `xps_sun_lit(p: vec4f, n: vec3f) -> f32`
/// is the one shadow call. The CPU twin of the cluster record is
/// `native_render::cluster_light`.
pub const DYNAMIC_LIGHT_WGSL: &str = r#"
struct XpsDynDraw {
    // x: the cluster's index into xps_dl_clusters; y: 1 where the light
    // is drawn to the power 1 / 2.2 (a Gamma22 page's units);
    // z: 1 for a missing page; w: 1 to draw Dynamic.
    c: vec4f,
}
struct XpsDynCluster {
    // rgb: the hemisphere's upper colour (linear, page units); w: openness.
    upper: vec4f,
    // rgb: the hemisphere's lower colour.
    ground: vec4f,
    // rgb: the warm ground bounce; w: the number of lights, 0 to 4.
    bounce: vec4f,
    // rgb: the sun's colour times its power.
    sun: vec4f,
    // Per light: xyz position, w range; then rgb colour.
    lights: array<vec4f, 8>,
    // The cluster's probe grid: xyz origin, w spacing.
    box0: vec4f,
    // xyz size in probes (x 0: no grid), w the grid's first atlas slice.
    box1: vec4f,
}
@group(1) @binding(22) var<uniform> xps_dl: XpsDynDraw;
@group(1) @binding(28) var<storage, read> xps_dl_clusters: array<XpsDynCluster>;
// The probe volume: slot s of probe (x, y, z) is texel (s * dims.x + x, y, z).
@group(1) @binding(30) var xps_gi: texture_3d<f32>;
@group(1) @binding(31) var xps_gi_smp: sampler;

// The shading normal: the vertex's smooth normal `vn` turned to the
// side of the face `geo` the eye sees, so a low-poly cliff shades as one
// surface and not facet by facet; the face's own where there is none.
fn xps_dl_smooth(geo: vec3f, vn: vec3f, to_eye: vec3f) -> vec3f {
    let g = xps_dl_normal(geo, to_eye);
    let l = length(vn);
    if l < 0.5 {
        return g;
    }
    let s = vn / l;
    return select(s, -s, dot(s, g) < 0.0);
}

// The unit normal on the side the eye sees; up for none.
fn xps_dl_normal(geo: vec3f, to_eye: vec3f) -> vec3f {
    let l = length(geo);
    if l < 1e-12 {
        return vec3f(0.0, 0.0, 1.0);
    }
    let n = geo / l;
    return select(n, -n, dot(n, to_eye) < 0.0);
}

// The unit normal `n` (the side the eye sees) turned by the bump texel `tn`
// (tangent frame, any length; zero for none): the frame comes from the
// derivatives of the world position and of the bump stage's coordinates
// `buv`. A fragment shader only.
fn xps_dl_bump(n: vec3f, wpos: vec3f, buv: vec2f, tn: vec3f) -> vec3f {
    // The derivatives come first: WebGPU takes them only in uniform control
    // flow, and the return below depends on a texel.
    let dp1 = dpdx(wpos);
    let dp2 = dpdy(wpos);
    let duv1 = dpdx(buv);
    let duv2 = dpdy(buv);
    let l = length(tn);
    if l < 1e-6 {
        return n;
    }
    let b = tn / l;
    let dp2perp = cross(dp2, n);
    let dp1perp = cross(n, dp1);
    let t = dp2perp * duv1.x + dp1perp * duv2.x;
    let bt = dp2perp * duv1.y + dp1perp * duv2.y;
    let inv = inverseSqrt(max(max(dot(t, t), dot(bt, bt)), 1e-20));
    return normalize(t * inv * b.x + bt * inv * b.y + n * b.z);
}

// The least share of its own ambient a cluster with a probe grid keeps.
const XPS_GI_FLOOR: f32 = 0.5;

// The live sun's colour through the atmosphere over the fitted one, and its
// strength (the sun block's info; 1 at the tag's sun).
fn xps_dl_sun_scale() -> vec3f {
    let tint = vec3f(1.0) + vec3f(xps_sun.info[1].z, xps_sun.info[1].w, xps_sun.info[2].z);
    return tint * (1.0 + xps_sun.info[2].w);
}

fn xps_dl_expose(e: vec3f) -> vec3f {
    let x = e * (1.0 + xps_sun.info[0].z);
    let knee = xps_sun.info[0].w;
    let ceiling = 1.5;
    if knee <= 0.0 || knee >= ceiling {
        return x;
    }
    let room = ceiling - knee;
    let over = max(x - vec3f(knee), vec3f(0.0));
    return select(x, vec3f(knee) + room * (vec3f(1.0) - exp(-over / room)), x > vec3f(knee));
}

// Slot `slot` of a cluster's probe grid (`dims` probes, first atlas slice
// `zoff`) at grid coordinate `g` (probe units, probe 0 at 0) in the atlas of
// `atlas` probes: one filtered fetch, clamped inside the grid so a
// neighbouring grid or slot never bleeds in.
fn xps_gi_slot(g: vec3f, dims: vec3f, zoff: f32, atlas: vec3f, slot: f32) -> vec4f {
    let c = clamp(g + vec3f(0.5), vec3f(0.5), dims - vec3f(0.5));
    let uvw = vec3f((c.x + slot * atlas.x) / (atlas.x * 9.0), c.y / atlas.y, (c.z + zoff) / atlas.z);
    return textureSampleLevel(xps_gi, xps_gi_smp, uvw, 0.0);
}

// The diffuse response of an RGB L1 (coefficients 1, x, y, z) on unit n.
fn xps_gi_lit(c0: vec3f, c1: vec3f, c2: vec3f, c3: vec3f, n: vec3f) -> vec3f {
    return max(c0 * 0.2820948 + (2.0 / 3.0) * 0.4886025 * (c1 * n.x + c2 * n.y + c3 * n.z), vec3f(0.0));
}

// The emissive term of the cluster's probe grid at p on unit normal n,
// times its gain: the light the level's glowing surfaces give p past the
// opaque world (traced, so no wall passes it). Zero where the cluster has
// no grid or `dynamic.gi` is off.
fn xps_dl_emissive(cluster: u32, p: vec3f, n: vec3f) -> vec3f {
    let total = arrayLength(&xps_dl_clusters);
    let k = xps_dl_clusters[min(cluster, total - 1u)];
    if total <= 512u || k.box1.x <= 0.5 {
        return vec3f(0.0);
    }
    let h = xps_dl_clusters[512u];
    if h.upper.w <= 0.5 || h.ground.w <= 0.5 {
        return vec3f(0.0);
    }
    let dims = k.box1.xyz;
    let zoff = k.box1.w;
    let atlas = h.upper.xyz;
    let g = (p + n * (0.5 * k.box0.w) - k.box0.xyz) / k.box0.w;
    return h.ground.y * xps_gi_lit(xps_gi_slot(g, dims, zoff, atlas, 5.0).rgb, xps_gi_slot(g, dims, zoff, atlas, 6.0).rgb, xps_gi_slot(g, dims, zoff, atlas, 7.0).rgb, xps_gi_slot(g, dims, zoff, atlas, 8.0).rgb, n);
}

// The cluster's light at world point p on unit normal n, the sun's lit
// fraction `lit`. Where the cluster has a probe grid the hemisphere and
// bounce give way to it: the sky's visibility times the open sky's colour,
// the sun's bounce times the cluster's sun, and the emissive term, read in
// the cluster's own grid at p lifted half a cell along n; a share of the hemisphere stays as fill
// where the sky is not seen.
fn xps_dl_light(cluster: u32, p: vec3f, n: vec3f, lit: f32) -> vec3f {
    let total = arrayLength(&xps_dl_clusters);
    let k = xps_dl_clusters[min(cluster, total - 1u)];
    var e = mix(k.ground.rgb, k.upper.rgb, 0.5 + 0.5 * n.z);
    // This warm fill is reflected sunlight, stored at the authored sun's
    // power. Let it fade and cool with the same light as the probe bounce.
    let sun_scale = xps_dl_sun_scale();
    e += k.bounce.rgb * sun_scale * max(0.5 - 0.5 * n.z, 0.0);
    if total > 512u && k.box1.x > 0.5 {
        let h = xps_dl_clusters[512u];
        if h.upper.w > 0.5 && h.ground.w > 0.5 {
            let dims = k.box1.xyz;
            let zoff = k.box1.w;
            let atlas = h.upper.xyz;
            let g = (p + n * (0.5 * k.box0.w) - k.box0.xyz) / k.box0.w;
            let s = xps_gi_slot(g, dims, zoff, atlas, 0.0);
            let vis = clamp(max(s.x * 0.2820948 + (2.0 / 3.0) * 0.4886025 * (s.y * n.x + s.z * n.y + s.w * n.z), 0.0), 0.0, 1.0);
            let outdoor = xps_dl_clusters[511u];
            let sun = k.sun.rgb * sun_scale;
            let b = xps_gi_lit(xps_gi_slot(g, dims, zoff, atlas, 1.0).rgb, xps_gi_slot(g, dims, zoff, atlas, 2.0).rgb, xps_gi_slot(g, dims, zoff, atlas, 3.0).rgb, xps_gi_slot(g, dims, zoff, atlas, 4.0).rgb, n);
            // The volume never darkens a cluster under half its own ambient
            // (`XPS_GI_FLOOR`): that record already has its floor and the shut
            // share of the sky, which the fill share alone would cut to a
            // quarter of again, and a room lit by no probe term goes black.
            let probed = e * (h.ground.z * (1.0 - vis)) + vis * outdoor.upper.rgb + h.ground.x * b * sun + xps_dl_emissive(cluster, p, n);
            e = max(probed, e * XPS_GI_FLOOR);
        }
    }
    let count = min(u32(k.bounce.w), 4u);
    for (var i = 0u; i < count; i++) {
        let pos = k.lights[2u * i];
        let col = k.lights[2u * i + 1u];
        let d = pos.xyz - p;
        let r = max(length(d), 1e-3);
        let a = clamp(1.0 - r / max(pos.w, 1e-3), 0.0, 1.0);
        e += col.rgb * (a * a) * max(dot(n, d / r), 0.0);
    }
    e += k.sun.rgb * sun_scale * max(dot(n, xps_sun.light.xyz), 0.0) * lit;
    return e;
}

// The stage's colour: the cluster's light, exposed, in the page's units.
fn xps_dl_stage(p: vec3f, n: vec3f, lit: f32) -> vec3f {
    let e = xps_dl_expose(xps_dl_light(u32(max(xps_dl.c.x, 0.0)), p, n, lit));
    return select(e, pow(max(e, vec3f(0.0)), vec3f(1.0 / 2.2)), xps_dl.c.y > 0.5);
}

// The probe grid's emissive term alone, exposed, in the page's units: the
// least light the page-mixed stage keeps where the bake holds less of the
// level's glowing surfaces than the trace does.
fn xps_dl_emissive_stage(p: vec3f, n: vec3f) -> vec3f {
    let e = xps_dl_expose(xps_dl_emissive(u32(max(xps_dl.c.x, 0.0)), p, n));
    return select(e, pow(max(e, vec3f(0.0)), vec3f(1.0 / 2.2)), xps_dl.c.y > 0.5);
}
"#;

// Only the branch shader has a page. Its values are already exposed.
const DYNAMIC_DAYLIGHT_WGSL: &str = r#"
fn xps_dl_daylight(page: vec3f, n: vec3f, moving: f32) -> vec4f {
    if xps_dl.c.z > 0.5 || arrayLength(&xps_dl_clusters) <= 512u {
        return vec4f(0.0);
    }
    let h = xps_dl_clusters[512u];
    let k = xps_dl_clusters[min(u32(xps_dl.c.x), 511u)];
    let open = k.upper.w;
    // The map already includes static occlusion. Only subtract additional
    // shade from moving casters on the part that can see the sun.
    let direct = k.sun.rgb * xps_dl_sun_scale() * max(dot(n, xps_sun.light.xyz), 0.0);
    let fraction = direct / max(direct + k.upper.rgb, vec3f(0.001));
    let shadow = vec3f(1.0) - moving * fraction;
    // A lamp can light a room white. The share of sky visible from the
    // cluster distinguishes covered rooms from outdoor daylight even
    // when the page contains no colour cue. Keep a stronger coloured
    // spill where the texel provides one.
    let gamma = xps_dl.c.y > 0.5;
    let linear = select(page, pow(max(page, vec3f(0.0)), vec3f(2.2)), gamma);
    let chroma = max(linear.r, max(linear.g, linear.b)) - min(linear.r, min(linear.g, linear.b));
    let spill = (1.0 - open) * smoothstep(0.08, 0.35, chroma);
    let sheltered = 0.8 * (1.0 - smoothstep(0.0, 0.3, open));
    let local = max(spill, sheltered);
    let change = mix(h.bounce.rgb, vec3f(1.0), local) * shadow;
    let scale = select(change, pow(max(change, vec3f(0.0)), vec3f(1.0 / 2.2)), gamma);
    let share = h.sun.y * (1.0 - open * h.sun.x);
    return vec4f(page * scale, share);
}
"#;

/// The arm's resources ([`LIGHTMAP_ARM_BINDINGS`]).
const LIGHTMAP_ARM_WGSL: &str = r#"
struct XpsLmArm {
    // rgb: the sun's colour times its power; w: 1 where the bundle draws.
    k: vec4f,
    // x: the vectors' scale s; y: 1 where the cascades shade the sun;
    // z: 1 where the light is drawn to the power 1 / 2.2; w: 1 where
    // xps_lm_shade holds the page's smooth normals.
    p: vec4f,
    // xyz: the world direction towards the sun the sun layer was baked
    // with; w: 1 when it is known.
    d: vec4f,
    // xy: scale, zw: offset, from page coordinates to the shade layer's.
    c: vec4f,
    // xy: the shade layer's size; z: edge (1 at Retail); w: 1 where the
    // page has a shade layer.
    h: vec4f,
    // x: 1 where Dynamic's ambient is the live sky term (xps_sky_ambient),
    // not the ambient layer; y: the no-bake look's share (xps_lm_nobake);
    // z: the no-bake sky term's gain where above 0 (the ambient's own only
    // where y is 0); w: the no-bake sun's strength.
    a: vec4f,
    // x: 1 where the vectors are Hazel's non-linear L1 (xps_lightmap_halo2_soft);
    // y: 1 where `ambient` is read with xps_bicubic.
    s: vec4f,
}
const XPS_LM_SPREAD: f32 = 4.0;
@group(1) @binding(16) var xps_lm_ambient: texture_2d<f32>;
@group(1) @binding(17) var xps_lm_red: texture_2d<f32>;
@group(1) @binding(18) var xps_lm_green: texture_2d<f32>;
@group(1) @binding(19) var xps_lm_blue: texture_2d<f32>;
@group(1) @binding(20) var xps_lm_sun: texture_2d<f32>;
@group(1) @binding(21) var xps_lm_shade: texture_2d<f32>;
@group(1) @binding(22) var<uniform> xps_lm: XpsLmArm;
@group(1) @binding(27) var xps_lm_remap: texture_2d<u32>;

// Word l of the page's chart remap (row-major, the texture's width a row).
fn xps_lm_word(l: u32) -> u32 {
    let w = textureDimensions(xps_lm_remap, 0).x;
    return textureLoad(xps_lm_remap, vec2u(l % w, l / w), 0).r;
}

// The retail page's coordinates on the bundle page: the entry of the
// retail texel uv falls in (its chart's, or 0, the identity), uv * k + o
// (the CPU reference is level_packs::lightmap_bundle::packed::RemapTexels::remap).
fn xps_lm_packed(uv: vec2f) -> vec2f {
    let rows = xps_lm_word(0u);
    let size = vec2i(i32(xps_lm_word(1u)), i32(xps_lm_word(2u)));
    let t = clamp(vec2i(floor(uv * vec2f(size))), vec2i(0), size - vec2i(1));
    let e = textureLoad(xps_lm_remap, vec2u(u32(t.x), rows + u32(t.y)), 0).r;
    let l = 4u + 4u * e;
    let k = vec2f(bitcast<f32>(xps_lm_word(l)), bitcast<f32>(xps_lm_word(l + 1u)));
    let o = vec2f(bitcast<f32>(xps_lm_word(l + 2u)), bitcast<f32>(xps_lm_word(l + 3u)));
    return uv * k + o;
}

// The sun's shade from a shade texel's [d, p] (the CPU reference is
// level_packs::lightmap_bundle::irradiance::shade_of): sd is the signed
// distance to the edge in shade texels, lit side positive, hw the edge's
// half width, at least `fl`, the screen pixel's half footprint.
fn xps_lm_shade_of(dp: vec2f, fl: f32) -> f32 {
    let sd = (dp.x - 0.5) * 2.0 * XPS_LM_SPREAD;
    let hw = max(dp.y * XPS_LM_SPREAD * xps_lm.h.z, fl);
    if hw > 0.0 {
        return smoothstep(-hw, hw, sd);
    }
    return select(select(0.5, 0.0, sd < 0.0), 1.0, sd > 0.0);
}

// A bump texel's direction, or the flat normal where it has none.
fn xps_lm_normal(v: vec3f) -> vec3f {
    let l = length(v);
    if l < 1e-6 {
        return vec3f(0.0, 0.0, 1.0);
    }
    return v / l;
}

// The live sun in the texel's tangent frame, with the baked V
// (docs/engine/native-render/lighting/live-sun-facing.md; the CPU reference is
// level_packs::lightmap_bundle::irradiance::live_sun). `baked` is the sun
// layer's texel: the bake's sun (xps_lm.d) in the tangent frame, and V.
// `n` is the texel's normal in world space (xps_lm_smooth: the smooth
// shading normal where the page has it, else the fragment's geometric
// normal; or zero), `side` the geometric normal, and `to_eye` points from
// the fragment to the eye: `n` is taken on the side of `side` the eye
// sees (level_packs::lightmap_bundle::irradiance::live_sun_on). The world
// frame (n, the bake's sun along the surface) maps onto the tangent frame
// (z, baked.xy), right-handed, and carries the live sun (xps_sun.light)
// across. With no normal, no known bake direction or no live sun the
// layer's baked facing stays.
fn xps_lm_live_sun(baked: vec4f, n: vec3f, side: vec3f, to_eye: vec3f) -> vec4f {
    let l = xps_sun.light.xyz;
    let d = xps_lm.d.xyz;
    let nl = length(n);
    if xps_lm.d.w < 0.5 || nl < 1e-12 || dot(l, l) < 0.25 {
        return baked;
    }
    var nn = n / nl;
    var s = select(nn, side, dot(side, side) > 0.0);
    if dot(s, to_eye) < 0.0 { s = -s; }
    if dot(nn, s) < 0.0 { nn = -nn; }
    let a = dot(l, nn);
    let pl = l - a * nn;
    let pd = d - dot(d, nn) * nn;
    let st = baked.xy;
    if dot(pd, pd) < 1e-8 || dot(st, st) < 1e-8 {
        // The bake's sun stood on the normal: no azimuth to carry, so the
        // live sun's tilt goes along the tangent's x.
        return vec4f(length(pl), 0.0, a, baked.w);
    }
    let e2 = normalize(pd);
    let e3 = cross(nn, e2);
    let t2 = normalize(st);
    let t3 = vec2f(-t2.y, t2.x);
    let xy = dot(pl, e2) * t2 + dot(pl, e3) * t3;
    return vec4f(xy, a, baked.w);
}

// The normal Dynamic lights the live sun's facing on
// (docs/engine/native-render/lighting/live-sun-facing.md, "The facing"):
// the page's smooth shading normal, `t` its texel (n, 1) where covered, where
// xps_lm.p.w says the shade binding holds them; else `geo`, the fragment's
// geometric normal. Lit on it the facets of a cliff or a field take the sun
// as one smooth surface, never one facing a triangle.
fn xps_lm_smooth(geo: vec3f, t: vec4f) -> vec3f {
    let l = length(t.xyz);
    if xps_lm.p.w < 0.5 || t.w < 0.25 || l < 1e-3 || length(geo) < 1e-12 {
        return geo;
    }
    return t.xyz / l;
}

// The `lightmap.view` param (`xps.alpha_ref.w`; 0 draws `full`, the arm's
// light): 1 the ambient with its vectors, no sun; 2 the sun term alone;
// 3 the drawn shade as grey; 4 the baked `sun.w` as grey; 5 the ambient
// alone. Each is a term of `xps_lightmap_irradiance`'s Halo 2 sum.
fn xps_lm_view(view: f32, full: vec3f, amb: vec3f, r: vec3f, g: vec3f, b: vec3f, n: vec3f, sun: vec4f, k: vec3f, shade: f32, baked_v: f32) -> vec3f {
    if view < 0.5 {
        return full;
    }
    let i = u32(view + 0.5);
    if i == 1u { return xps_lightmap_halo2_look(amb, r, g, b, n, xps_lm.s.x > 0.5); }
    if i == 2u { return xps_lightmap_sun(sun, k, n, shade); }
    if i == 3u { return vec3f(shade); }
    if i == 4u { return vec3f(baked_v); }
    if i == 5u { return amb; }
    return full;
}

// Bright Dynamic's exposure and shoulder on the live arm's light
// (docs/engine/native-render/lighting/dynamic-live-gi.md, "Staying
// bright"): the sun block's info[0].z is the exposure less 1 and
// info[0].w the shoulder's knee, both 0 (the light unchanged) unless the
// pages hold Dynamic's live light. Above the knee each channel rolls off
// towards XPS_LM_CEILING, smooth at the knee.
const XPS_LM_CEILING: f32 = 1.5;
fn xps_lm_expose(e: vec3f) -> vec3f {
    let x = e * (1.0 + xps_sun.info[0].z);
    let knee = xps_sun.info[0].w;
    if knee <= 0.0 || knee >= XPS_LM_CEILING {
        return x;
    }
    let room = XPS_LM_CEILING - knee;
    let over = max(x - vec3f(knee), vec3f(0.0));
    return select(x, vec3f(knee) + room * (vec3f(1.0) - exp(-over / room)), x > vec3f(knee));
}

// The live sun's colour through the atmosphere over the fitted one
// (docs/engine/native-render/lighting/dynamic-live-gi.md, "Sky light":
// k' / k): the sun block's info[1].z, info[1].w and info[2].z, each less 1,
// all 0 (the fitted colour) unless the pages hold Dynamic's live light.
fn xps_lm_sun_tint() -> vec3f {
    return vec3f(1.0) + vec3f(xps_sun.info[1].z, xps_sun.info[1].w, xps_sun.info[2].z);
}

// The live sun's strength on the arm's fitted sun (the sun block's
// info[2].w, less 1; native_render::sun_world::live_arm_strength): the
// light's weight at the live scale, so the moon lights at its share of the
// sun and a set sun at none. 0 (strength 1) at the tag's sun.
fn xps_lm_live_strength() -> f32 {
    return 1.0 + xps_sun.info[2].w;
}

// The bundle's light, linear in page units, as the retail page's value.
fn xps_lm_encode(e: vec3f) -> vec3f {
    return select(e, pow(max(e, vec3f(0.0)), vec3f(1.0 / 2.2)), xps_lm.p.z > 0.5);
}

// The no-bake term mixed with the page by xps_lm.a.y
// (docs/engine/native-render/lighting/dynamic-live-gi.md, "No bake"):
// the sky term (`sky`, at the block's gain) and the live sun at the
// no-bake strength xps_lm.a.w in the colour of `k` (its luma taken out),
// linear in page units as the world with no bundle draws it.
fn xps_lm_nobake(sky: vec3f, sun: vec4f, k: vec3f, n: vec3f, shade: f32) -> vec3f {
    let luma = dot(k, vec3f(0.299, 0.587, 0.114));
    let tint = select(vec3f(1.0), k / luma, luma > 1e-6);
    return sky + xps_lightmap_sun(sun, tint * xps_lm.a.w, n, shade);
}
"#;

/// The slots of [`SUN_WGSL`]'s block for maps: the static map, the moving
/// map and an empty one.
pub const SUN_CASCADES: usize = 3;

/// The bind group index of a program with [`PixelOptions::sun_receive`]:
/// after the uniforms (0), the textures (1) and the march's (2), so a
/// pipeline layout may leave 2 empty.
pub const SUN_RECEIVE_GROUP: u32 = 3;

/// The bindings of [`SUN_RECEIVE_GROUP`]: the sun block, the cascades and
/// their comparison sampler.
pub const SUN_RECEIVE_BINDINGS: [u32; 3] = [0, 1, 2];

/// The factor `xps_sun_receive_n` scales an object's vertex-lit diffuse by:
/// `share` the record's direct share, `facing` the part of it the face
/// holds (0 for a face turned from the sun), `lit` the cascades' lit
/// fraction and `strength` the live sun's scale. The diffuse is ambient
/// plus direct, and only the direct part takes the shadow. A negative
/// share means the fitted key already includes the live strength.
#[cfg(test)]
pub fn sun_receive_factor(share: f32, facing: f32, lit: f32, strength: f32) -> f32 {
    if share == 0.0 {
        return 1.0;
    }
    let strength = if share < 0.0 { 1.0 } else { strength };
    let s = share.abs().clamp(0.0, 1.0);
    let d = s * facing.clamp(0.0, 1.0);
    let held = d / ((1.0 - s) + d).max(1e-6);
    (1.0 - held) + held * lit * strength
}

/// [`SUN_WGSL`]'s lookup with its three resources in
/// [`SUN_RECEIVE_GROUP`] ([`SUN_RECEIVE_BINDINGS`]), and
/// `xps_sun_receive`: the factor an object's vertex-lit diffuse is scaled
/// by at the fragment `p` (`@builtin(position)`), `(1 - share) + share *
/// lit * strength` for `share` the part of the object's lighting record
/// that is direct light (`0..1`), `lit` the cascades' lit fraction there
/// and `strength` the live sun's scale with the Glamour boost (1 is
/// retail's `1 - share * (1 - lit)`). Only the direct part of the diffuse
/// is the sun's to shadow: `share` is scaled by how much the face turns to
/// the sun (the geometric normal, toward the eye, against the sun), so a
/// face the sun does not reach keeps its whole diffuse, its ambient
/// (`sun_receive_factor` is the same arithmetic on the CPU). The
/// derivatives are taken before the early return, so the call may sit in
/// uniform control flow whatever `share` is.
pub fn sun_receive_wgsl() -> String {
    let mut s = SUN_WGSL
        .replace("@group(1) @binding(9)", "@group(3) @binding(0)")
        .replace("@group(1) @binding(10)", "@group(3) @binding(1)")
        .replace("@group(1) @binding(11)", "@group(3) @binding(2)");
    s.push_str(
        r#"
// The factor an object's vertex-lit diffuse is scaled by. The diffuse is
// the ambient plus the direct light on the face, and only the direct part is
// the sun's to shadow: a face the sun does not reach (turned from it, as a
// tree's far side is) holds no direct light, so it keeps its whole diffuse.
// `facing` is how much of the record's direct share the face holds, 0 to 1.
fn xps_sun_receive_n(p: vec4f, n: vec3f, share: f32, facing: f32) -> f32 {
    if share == 0.0 {
        return 1.0;
    }
    let lit = xps_sun_lit(p, n);
    let s = clamp(abs(share), 0.0, 1.0);
    // The direct part's share of the diffuse this face holds.
    let d = s * clamp(facing, 0.0, 1.0);
    let held = d / max((1.0 - s) + d, 1e-6);
    // The world's `I + D * S`: the indirect share stays, the direct share
    // is the lit fraction at the sun's strength (the Glamour boost and the
    // live scale), so a strength of 0 leaves no direct light in the sun or
    // half in shadow.
    // Negative shares carry a fitted live key. Its strength and colour
    // are already in v0, so it needs only the cascade visibility.
    let strength = select((1.0 + xps_sun.light.w) * (1.0 + xps_sun.split.w), 1.0, share < 0.0);
    return (1.0 - held) + held * lit * strength;
}

fn xps_sun_receive(p: vec4f, share: f32) -> f32 {
    let wpos = xps_sun_world(p, 1.0 / p.w);
    // The eye is where clip x, y and w are all 0.
    let eye = xps_sun_world(p, 0.0);
    let n = cross(dpdx(wpos), dpdy(wpos));
    var facing = 1.0;
    let nl = length(n);
    if nl > 1e-12 {
        var g = n / nl;
        if dot(g, eye - wpos) < 0.0 { g = -g; }
        let cosine = dot(g, xps_sun.light.xyz);
        facing = select(smoothstep(-0.2, 0.3, cosine), max(cosine, 0.0), share < 0.0);
    }
    return xps_sun_receive_n(p, n, share, facing);
}
"#,
    );
    s
}

/// The moving map's share of its layer's width, in the depth array's
/// units (`XPS_SUN_MOVING_SCALE`): 512 texels of the layer's 1024.
pub const SUN_MOVING_SCALE: f32 = 0.5;
/// How far towards the sun the lightmap arm lifts the lookup of a face
/// that turns from the sun while its shading normal faces it, in world
/// units (`XPS_SUN_TERMINATOR`).
pub const SUN_TERMINATOR: f32 = 1.0;

/// The live sun's lookup (docs/engine/native-render/lighting/dynamic-lighting.md, "The frame"),
/// added to a program whose [`PixelOptions::sun_stage`] is set.
///
/// The fragment's world position is rebuilt from `position.xy` and `w`
/// (the W-buffer's clip w, `1 / position.w`) by the inverse of the view's
/// clip x, y and w rows: `XpsSun::inv` holds the inverse of their 3 by 3
/// part, `off` their translation terms, and `pix` the map from the host's
/// pixels to clip x, y over w. The lit fraction is the lesser of two
/// maps' (`xps_sun_shadow`): the static world's, in the layer `split.z`
/// names, and the moving casters', in the corner of the last layer. Each
/// is four hardware bilinear compares, looked up 1.5 texels off the
/// surface (2.5 for the lightmap arm) at a bias of one texel of depth
/// plus the receiver's slope, and fades to light over the last of its
/// width. The result fades to light from `split.x` to `split.y`, in clip
/// w; beyond it, or outside a map, the fragment is lit.
pub const SUN_WGSL: &str = r#"
struct XpsSun {
    // Rows of the inverse of the 3 by 3 part of (clip x, clip y, clip w).
    inv: array<vec4f, 3>,
    // xyz: the three rows' translation terms; w: 1 when the sun term is live.
    off: vec4f,
    // clip x, y over w = position.xy * pix.xy + pix.zw.
    pix: vec4f,
    // x, y: the clip w at which the shadow starts to fade and ends; z: the
    // depth-array layer the static map is in; w: the live sun's strength
    // less 1 (0 is retail), apart from the Glamour boost.
    split: vec4f,
    // xyz: unit vector towards the sun; w: the Glamour boost (0 is retail).
    light: vec4f,
    // Per slot (the static map, the moving map, none): x the world size
    // of a texel, y the depth bias.
    info: array<vec4f, 3>,
    // Per slot, four rows: world to (x, y, depth, 1).
    cascade: array<vec4f, 12>,
    // The second eye's (view 1 of a multiview pass) inv, off and pix; the
    // maps, fade and light are the two eyes'.
    inv_r: array<vec4f, 3>,
    off_r: vec4f,
    pix_r: vec4f,
}
// The eye the fragment is drawn for: `fs_stereo` sets it from
// `@builtin(view_index)`, every other entry leaves the first eye's rows.
var<private> xps_eye: u32 = 0u;
@group(1) @binding(9) var<uniform> xps_sun: XpsSun;
@group(1) @binding(10) var xps_sun_map: texture_depth_2d_array;
@group(1) @binding(11) var xps_sun_cmp: sampler_comparison;

fn xps_sun_world(p: vec4f, w: f32) -> vec3f {
    let right = xps_eye == 1u;
    let pix = select(xps_sun.pix, xps_sun.pix_r, right);
    let off = select(xps_sun.off, xps_sun.off_r, right);
    let ndc = p.xy * pix.xy + pix.zw;
    let r = vec3f(ndc.x * w - off.x, ndc.y * w - off.y, w - off.z);
    return vec3f(
        dot(select(xps_sun.inv[0], xps_sun.inv_r[0], right).xyz, r),
        dot(select(xps_sun.inv[1], xps_sun.inv_r[1], right).xyz, r),
        dot(select(xps_sun.inv[2], xps_sun.inv_r[2], right).xyz, r));
}

// The direct page under the Glamour boost `g` (`light.w`): stronger and
// warmer, so a sun-lit surface reads sharper against its shade. 0 is the
// page itself, bit for bit. The live sun's strength (`split.w`, its scale
// less 1) multiplies the page and leaves the warmth to `g`.
fn xps_sun_boost(direct: vec4f) -> vec4f {
    let g = xps_sun.light.w;
    let k = 1.0 + xps_sun.split.w;
    return vec4f(direct.rgb * (1.0 + g) * k * vec3f(1.0, 1.0 - 0.10 * g, 1.0 - 0.30 * g), direct.a);
}

// The live sun's shadow (docs/engine/native-render/lighting/dynamic-lighting.md,
// "The frame"): the lesser of two maps' lit fractions, the static world's
// and the moving casters', each a 2 by 2 spread of hardware bilinear
// compares, with a slope bias and a fade to light over the last of the
// shadow's distance. The constants are shaders::psh's SUN_TERMINATOR and
// SUN_MOVING_SCALE.
const XPS_SUN_MOVING_SCALE: f32 = 0.5;
const XPS_SUN_TERMINATOR: f32 = 1.0;
// The share of a map's width, from its centre, over which its shadow
// fades to light, so no map's edge is a straight line on the ground.
const XPS_SUN_EDGE_FADE: f32 = 0.2;

// Slot `k`'s lit fraction at world point `at`, `n` its unit normal turned
// towards the sun (or zero), offset `offset` texels along it and the
// receiver `lift` world units nearer the sun; `layer` the array layer the
// map is in. The depth bias is a texel of depth plus the receiver's slope.
// 1 outside the map.
fn xps_sun_map_lit(k: i32, layer: i32, at: vec3f, n: vec3f, slope: f32, offset: f32, lift: f32) -> f32 {
    let tap = xps_sun_map_sample(k, layer, at, n, slope, offset, lift);
    return mix(1.0, tap.x, tap.y);
}

// Keep visibility and edge coverage separate. Built terrain fades to its
// own ray visibility outside the moving map, while other surfaces fade to 1.
fn xps_sun_map_sample(k: i32, layer: i32, at: vec3f, n: vec3f, slope: f32, offset: f32, lift: f32) -> vec2f {
    let texel = xps_sun.info[k].x;
    let bias = xps_sun.info[k].y;
    // World units per unit of the map's depth.
    let per_depth = texel / max(bias, 1e-12);
    let q = vec4f(at + n * (offset * texel), 1.0);
    let x = dot(xps_sun.cascade[4 * k], q);
    let y = dot(xps_sun.cascade[4 * k + 1], q);
    let reach = max(abs(x), abs(y));
    if reach >= 1.0 {
        return vec2f(1.0, 0.0);
    }
    let z = clamp(dot(xps_sun.cascade[4 * k + 2], q) - bias * (1.0 + 1.5 * slope) - lift / per_depth, 0.0, 1.0);
    var scale = 1.0;
    if k == 1 { scale = XPS_SUN_MOVING_SCALE; }
    let size = vec2f(textureDimensions(xps_sun_map));
    let uv = vec2f(x * 0.5 + 0.5, 0.5 - y * 0.5) * scale;
    // Half a texel: the four compares' bilinear footprints share their edges.
    let o = 0.5 / size.x;
    var lit = 0.0;
    lit += textureSampleCompareLevel(xps_sun_map, xps_sun_cmp, uv + vec2f(-o, -o), layer, z);
    lit += textureSampleCompareLevel(xps_sun_map, xps_sun_cmp, uv + vec2f(o, -o), layer, z);
    lit += textureSampleCompareLevel(xps_sun_map, xps_sun_cmp, uv + vec2f(-o, o), layer, z);
    lit += textureSampleCompareLevel(xps_sun_map, xps_sun_cmp, uv + vec2f(o, o), layer, z);
    return vec2f(lit * 0.25, clamp((1.0 - reach) / XPS_SUN_EDGE_FADE, 0.0, 1.0));
}

// The lit fraction at world point `at`, `w` its clip w, with geometric
// normal `n` (or zero): the lesser of the static map's and the moving
// map's, faded to light from the shadow's fade start (`split.x`) to its
// end (`split.y`). `offset` is how many texels the lookup is moved along
// the normal and `lift` how many world units towards the sun.
fn xps_sun_shadow_at(w: f32, at: vec3f, n: vec3f, offset: f32, lift: f32) -> f32 {
    return xps_sun_pair(w, at, n, offset, lift).x;
}

// Sun-facing normal and the receiver's slope in texels.
fn xps_sun_receiver(n: vec3f) -> vec4f {
    let l = xps_sun.light.xyz;
    let nl = length(n);
    var unit = vec3f(0.0);
    var slope = 0.0;
    if nl > 1e-12 {
        unit = n / nl;
        if dot(unit, l) < 0.0 { unit = -unit; }
        // The receiver's tangent against the light: a grazing face has a
        // steep depth slope across a texel.
        let c = clamp(dot(unit, l), 0.0, 1.0);
        slope = clamp(sqrt(1.0 - c * c) / max(c, 0.2), 0.0, 4.0);
    }
    return vec4f(unit, slope);
}

// Combined visibility and the additional shade cast by moving objects.
fn xps_sun_pair(w: f32, at: vec3f, n: vec3f, offset: f32, lift: f32) -> vec2f {
    if xps_sun.off.w == 0.0 || w >= xps_sun.split.y {
        return vec2f(1.0, 0.0);
    }
    let receiver = xps_sun_receiver(n);
    let unit = receiver.xyz;
    let slope = receiver.w;
    let fixed_lit = xps_sun_map_lit(0, i32(xps_sun.split.z), at, unit, slope, offset, lift);
    let lit = min(fixed_lit, xps_sun_map_lit(1, 2, at, unit, slope, offset, lift));
    let fade = smoothstep(xps_sun.split.x, xps_sun.split.y, w);
    return vec2f(mix(lit, 1.0, fade), (fixed_lit - lit) * (1.0 - fade));
}

// The lit fraction at fragment `p` (`@builtin(position)`), `n` its
// geometric normal or zero. `floor_texels` is the filter width the soft
// shadow once took, and is unused.
fn xps_sun_shadow(p: vec4f, n: vec3f, offset: f32, floor_texels: f32, lift: f32) -> f32 {
    let w = 1.0 / p.w;
    if xps_sun.off.w == 0.0 || w >= xps_sun.split.y {
        return 1.0;
    }
    return xps_sun_shadow_at(w, xps_sun_world(p, w), n, offset, lift);
}

// The lit fraction of the sun at the fragment `p` (`@builtin(position)`),
// `n` its geometric normal or zero, looked up 1.5 texels off the surface.
fn xps_sun_lit(p: vec4f, n: vec3f) -> f32 {
    return xps_sun_shadow(p, n, 1.5, 1.0, 0.0);
}

// xps_sun_lit for the lightmap arm under Dynamic
// (docs/engine/native-render/lighting/live-sun-facing.md, "The shadow"):
// at least 1.5 texels wide and 2.5 texels off the surface. `shade_n` is
// the normal the arm shades with and `to_eye` points to the eye. Where the
// face the eye sees turns from the sun (or grazes it) but the shading
// normal still faces it, the face's own neighbours shade it whole: the
// lookup is lifted XPS_SUN_TERMINATOR world units towards the sun there,
// so the terminator follows the smooth shading and not the triangles.
fn xps_sun_lit_soft(p: vec4f, n: vec3f, shade_n: vec3f, to_eye: vec3f) -> f32 {
    return xps_sun_shadow(p, n, 2.5, 1.5, xps_sun_lift(n, shade_n, to_eye));
}

fn xps_sun_lift(n: vec3f, shade_n: vec3f, to_eye: vec3f) -> f32 {
    var lift = 0.0;
    let l = xps_sun.light.xyz;
    if length(n) > 1e-12 && length(shade_n) > 1e-12 {
        var g = normalize(n);
        if dot(g, to_eye) < 0.0 { g = -g; }
        var s = normalize(shade_n);
        if dot(s, g) < 0.0 { s = -s; }
        if dot(s, l) > 0.0 {
            lift = XPS_SUN_TERMINATOR * (1.0 - smoothstep(0.0, 0.25, dot(g, l)));
        }
    }
    return lift;
}
"#;

/// The lighting arm's evaluator (docs/engine/native-render/lighting/gpu-lightmaps.md,
/// "The evaluator"): the irradiance a lightmap bundle texel gives a unit
/// normal, in either of the bundle's bases. The arm samples the page's
/// layers and calls `xps_lightmap_irradiance`; the CPU reference is
/// `level_packs::lightmap_bundle::irradiance`, and the two agree
/// (`tests/lightmap.rs`).
///
/// | `basis` | `t0` | `t1`, `t2`, `t3` | `n` |
/// |---|---|---|---|
/// | 0, Halo 2 | `ambient` (`rgb`) | `red`, `green`, `blue` (`xyz`, snorm) | tangent frame |
/// | 1, Halo 3 | `sh0` | `sh1`, `sh2`, `sh3` | world space |
///
/// Halo 2's suns are each `xps_lightmap_sun` of the sun's layer, the
/// scene's colour `k` and the shade (`sun.w` Retail, the cascade lookup
/// Dynamic); `xps_lightmap_irradiance` adds one, and an arm with more
/// suns adds the rest. Halo 3's suns are folded into its SH.
pub const LIGHTMAP_WGSL: &str = r#"
const XPS_LM_HALO2: u32 = 0u;
const XPS_LM_HALO3: u32 = 1u;
// level_packs::lightmap_bundle::HALO2_VECTOR_SCALE
const XPS_LM_VECTOR_SCALE: f32 = 4.0;

// Halo 2: ambient_c (1 + s dot(vec_c, n - z)), z the flat normal.
fn xps_lightmap_halo2(ambient: vec3f, red: vec3f, green: vec3f, blue: vec3f, n: vec3f) -> vec3f {
    let d = n - vec3f(0.0, 0.0, 1.0);
    return ambient * (vec3f(1.0) + XPS_LM_VECTOR_SCALE * vec3f(dot(red, d), dot(green, d), dot(blue, d)));
}

// Hazel's non-linear L1 (docs/engine/native-render/notes/2026-12-07-research-directional-lightmaps.md,
// C6): the linear `r0 + dot(r1, n)` rebuilt as
// r0 (a + (1 - a) (p + 1) q^p), q = (1 + dot(r1hat, n)) / 2, p = 1 + 2 |r1| / r0,
// a = (1 - |r1| / r0) / (1 + |r1| / r0), |r1| / r0 held to 1 (the linear
// form's slope is 2 |r1|, so linear r0 + 2 dot(r1, n)). Never negative;
// its mean over the sphere is r0, the linear form's. The CPU reference is
// level_packs::lightmap_bundle::hazel. A mean at or under zero has no
// ratio: the clamped linear form.
fn xps_lm_hazel(r0: f32, r1: vec3f, n: vec3f) -> f32 {
    let l = length(r1);
    if r0 <= 1e-6 {
        return max(0.0, r0 + 2.0 * dot(r1, n));
    }
    if l < 1e-6 {
        return r0;
    }
    let rho = min(l / r0, 1.0);
    let p = 1.0 + 2.0 * rho;
    let a = (1.0 - rho) / (1.0 + rho);
    let q = clamp(0.5 + 0.5 * dot(r1, n) / l, 0.0, 1.0);
    return r0 * (a + (1.0 - a) * (p + 1.0) * pow(q, p));
}

// Halo 2 with Hazel's evaluator. Each channel's linear form is
// E(n) = A + g . (n - z), g = ambient s vec, so its mean over the sphere is
// r0 = A - g.z and its gradient r1 = g: the bundle's `ambient` is E(z) and
// the vector's z carries the rest, so the format holds no L0 of its own.
// Hazel's r1 is half the linear gradient (his form's slope at |r1| = 0 is
// 2 |r1| cos), so r1 = g / 2: where the linear form stays positive the two
// agree to first order.
fn xps_lightmap_halo2_soft(ambient: vec3f, red: vec3f, green: vec3f, blue: vec3f, n: vec3f) -> vec3f {
    let gr = ambient.r * XPS_LM_VECTOR_SCALE * red;
    let gg = ambient.g * XPS_LM_VECTOR_SCALE * green;
    let gb = ambient.b * XPS_LM_VECTOR_SCALE * blue;
    return vec3f(
        xps_lm_hazel(ambient.r - gr.z, 0.5 * gr, n),
        xps_lm_hazel(ambient.g - gg.z, 0.5 * gg, n),
        xps_lm_hazel(ambient.b - gb.z, 0.5 * gb, n));
}

fn xps_lightmap_halo2_look(ambient: vec3f, red: vec3f, green: vec3f, blue: vec3f, n: vec3f, soft: bool) -> vec3f {
    if soft {
        return xps_lightmap_halo2_soft(ambient, red, green, blue, n);
    }
    return xps_lightmap_halo2(ambient, red, green, blue, n);
}

// A Halo 2 sun: k max(0, dot(sun, n)) shade.
fn xps_lightmap_sun(sun: vec4f, k: vec3f, n: vec3f, shade: f32) -> vec3f {
    return k * max(0.0, dot(sun.xyz, n)) * shade;
}

// Halo 3 (docs/games/h3/lighting.md): linear SH a channel (sh_k.rgb,
// L00, L1-1, L10, L11) with the dominant light (sh0.w, sh1.w, sh2.w)
// folded in. The dominant direction is the luminance's linear part; its
// projection comes out of the SH and returns as a clamped cosine, weighted
// 0.281 after Halo 3's own division by pi.
fn xps_lightmap_halo3(sh0: vec4f, sh1: vec4f, sh2: vec4f, sh3: vec4f, n: vec3f) -> vec3f {
    let lum = vec3f(0.212656, 0.715158, 0.0721856);
    let raw = vec3f(-dot(sh3.rgb, lum), -dot(sh1.rgb, lum), dot(sh2.rgb, lum));
    let len2 = dot(raw, raw);
    var d = vec3f(0.0);
    var dom = vec3f(0.0);
    if len2 > 0.0 {
        d = raw * inverseSqrt(len2);
        dom = vec3f(sh0.w, sh1.w, sh2.w);
    }
    let y1 = 0.4886025;
    let l0 = sh0.rgb - 0.2820948 * dom;
    let l1 = sh1.rgb + y1 * d.y * dom;
    let l2 = sh2.rgb - y1 * d.z * dom;
    let l3 = sh3.rgb + y1 * d.x * dom;
    let band1 = -n.x * l3 - n.y * l1 + n.z * l2;
    return 0.886227 * l0 + 1.023328 * band1 + (3.14159265 * 0.281) * max(0.0, dot(n, d)) * dom;
}

// The irradiance on unit `n`; `sun`, `k` and `shade` are one Halo 2 sun
// (k = 0 for none) and are not read for Halo 3.
// `soft` takes Halo 2's vectors as Hazel's non-linear L1 (Evolved and
// Dynamic), else linear (Retail); not read for Halo 3.
fn xps_lightmap_irradiance(basis: u32, t0: vec4f, t1: vec4f, t2: vec4f, t3: vec4f, n: vec3f, sun: vec4f, k: vec3f, shade: f32, soft: bool) -> vec3f {
    if basis == XPS_LM_HALO3 {
        return xps_lightmap_halo3(t0, t1, t2, t3, n);
    }
    return xps_lightmap_halo2_look(t0.rgb, t1.xyz, t2.xyz, t3.xyz, n, soft) + xps_lightmap_sun(sun, k, n, shade);
}
"#;

/// The bindings of a local-light shadow lookup ([`local_shadow_wgsl`]): the
/// lights, their faces (both read-only storage), the depth array and its
/// comparison sampler.
pub const LOCAL_SHADOW_BINDINGS: [u32; 4] = [0, 1, 2, 3];

/// The group 1 bindings of a light pass's local-light lookup
/// ([`PixelOptions::local_shadow`]): the lights, the faces, the depth array
/// and its comparison sampler, after the stages' (0 to 7) and the sun's
/// ([`SUN_BINDINGS`], 8 to 11).
pub const LOCAL_RECEIVE_BINDINGS: [u32; 4] = [12, 13, 14, 15];

/// The local lights' shadow lookup (docs/engine/native-render/lighting/dynamic-lighting.md,
/// "Slice 6"), as a module fragment whose four resources are in bind group
/// `group` ([`LOCAL_SHADOW_BINDINGS`]). `xps_local_lit(i, world, n)` is the
/// lit fraction, `0..1`, of light `i` at the world point `world`, `n` the
/// surface's geometric normal or zero.
///
/// A light is a sphere (six faces, one per signed axis in the order +x, -x,
/// +y, -y, +z, -z, chosen by the point's largest offset from the light) or a
/// cone (one face). A face is a perspective from the light: its four rows
/// give clip x, y, depth and w, the same rows `cone_shadows::Cone::rows`
/// gives a cone's tile. The lookup is offset along the normal by 1.5 texels
/// and towards the light by one, with the texel taken at the point's depth
/// along the face's axis, then compared once (the sampler's 2 by 2
/// percentage-closer filter). A light with no face (`faces` 0: the array was
/// full), a point past the light's radius or outside its face is lit.
pub const LOCAL_SHADOW_WGSL: &str = r#"
struct XpsLocalLight {
    // xyz: the light's position; w: its radius.
    pos_radius: vec4f,
    // x: first layer of the depth array; y: faces (0, 1 or 6); z: edge in texels.
    info: vec4f,
}
struct XpsLocalFace {
    // World to clip x, y, depth, w.
    rows: array<vec4f, 4>,
    // x: the larger half-extent per unit of depth.
    info: vec4f,
}
@group(LOCAL_GROUP) @binding(LOCAL_B0) var<storage, read> xps_local_lights: array<XpsLocalLight>;
@group(LOCAL_GROUP) @binding(LOCAL_B1) var<storage, read> xps_local_faces: array<XpsLocalFace>;
@group(LOCAL_GROUP) @binding(LOCAL_B2) var xps_local_map: texture_depth_2d_array;
@group(LOCAL_GROUP) @binding(LOCAL_B3) var xps_local_cmp: sampler_comparison;

fn xps_local_cube_face(d: vec3f) -> u32 {
    let a = abs(d);
    if a.x >= a.y && a.x >= a.z {
        return select(1u, 0u, d.x >= 0.0);
    }
    if a.y >= a.z {
        return select(3u, 2u, d.y >= 0.0);
    }
    return select(5u, 4u, d.z >= 0.0);
}

fn xps_local_lit(i: u32, world: vec3f, n: vec3f) -> f32 {
    if i >= arrayLength(&xps_local_lights) {
        return 1.0;
    }
    let light = xps_local_lights[i];
    let faces = u32(light.info.y);
    if faces == 0u {
        return 1.0;
    }
    let to_point = world - light.pos_radius.xyz;
    let dist = length(to_point);
    if dist >= light.pos_radius.w || dist < 1e-4 {
        return 1.0;
    }
    var face = 0u;
    if faces > 1u {
        face = xps_local_cube_face(to_point);
    }
    let first = u32(light.info.x);
    let layer = first + face;
    let f = xps_local_faces[layer];
    let edge = light.info.z;
    // The depth along the face's axis is its w row.
    let depth = dot(f.rows[3], vec4f(world, 1.0));
    let texel = 2.0 * f.info.x * max(depth, 0.0) / edge;
    let towards = -to_point / dist;
    var unit = vec3f(0.0);
    let nl = length(n);
    if nl > 1e-12 {
        unit = n / nl;
        if dot(unit, towards) < 0.0 { unit = -unit; }
    }
    let q = vec4f(world + unit * (1.5 * texel) + towards * texel, 1.0);
    let w = dot(f.rows[3], q);
    if w <= 0.0 {
        return 1.0;
    }
    let x = dot(f.rows[0], q) / w;
    let y = dot(f.rows[1], q) / w;
    let z = dot(f.rows[2], q) / w;
    let uv = vec2f(x * 0.5 + 0.5, 0.5 - y * 0.5);
    if any(uv < vec2f(0.0)) || any(uv > vec2f(1.0)) || z > 1.0 {
        return 1.0;
    }
    return textureSampleCompareLevel(xps_local_map, xps_local_cmp, uv, i32(layer), clamp(z, 0.0, 1.0));
}
"#;

/// [`LOCAL_SHADOW_WGSL`] with its resources in bind group `group`.
pub fn local_shadow_wgsl(group: u32) -> String {
    local_shadow_wgsl_at(group, LOCAL_SHADOW_BINDINGS)
}

/// [`LOCAL_SHADOW_WGSL`] with its resources in bind group `group` at
/// `bindings` (lights, faces, depth array, comparison sampler).
pub fn local_shadow_wgsl_at(group: u32, bindings: [u32; 4]) -> String {
    let mut s = LOCAL_SHADOW_WGSL.replace("LOCAL_GROUP", &group.to_string());
    for (n, b) in bindings.iter().enumerate() {
        s = s.replace(&format!("LOCAL_B{n}"), &b.to_string());
    }
    s
}

/// A light receiver's lookup ([`PixelOptions::local_shadow`]): [`SUN_WGSL`]
/// (the block rebuilds the fragment's world position, `xps_sun_world`),
/// [`LOCAL_SHADOW_WGSL`] in group 1 at [`LOCAL_RECEIVE_BINDINGS`], and
/// `xps_local_receive(p, slot)`, the lit fraction of the light at `slot`
/// (its record's index plus one; 0 is no record) at the fragment `p`
/// (`@builtin(position)`). A slot of 0, or a view whose sun block is not
/// live (`off.w`, written by the world stage when it has the view's rows),
/// is lit. The derivatives are taken before the early return, so the call
/// may sit in uniform control flow whatever `slot` is.
pub fn local_receive_wgsl() -> String {
    let mut s = String::from(SUN_WGSL);
    s.push_str(&local_shadow_wgsl_at(1, LOCAL_RECEIVE_BINDINGS));
    s.push_str(
        r#"
fn xps_local_receive(p: vec4f, slot: f32) -> f32 {
    let wpos = xps_sun_world(p, 1.0 / p.w);
    let n = cross(dpdx(wpos), dpdy(wpos));
    if slot < 0.5 || xps_sun.off.w == 0.0 {
        return 1.0;
    }
    return xps_local_lit(u32(slot - 0.5), wpos, n);
}
"#,
    );
    s
}

/// The fragment entry a W-buffered program ([`PixelOptions::w_buffer`])
/// also has for a pixel-count pass: it writes the depth
/// `fs_main` writes and a colour of 1 in red, so the count tests the depth
/// the draws stored (the interpolated w), not the rasterized z.
pub const COUNT_DEPTH_ENTRY: &str = "fs_count_depth";

/// The cube direction a bump stage (`BUMPENVMAP`, `BUMPENVMAP_LUM`) with
/// a cube bound reads along: the stage's s and t moved by the bump (`uv`,
/// in scope where the fetch is made) and its coordinate `tc`'s own r. The
/// texture unit addresses the bound texture's shape with the stage's s, t
/// and r, as a cube on a `PROJECT2D` stage reads along `tc.xyz`. Delta's
/// `water_pool` program writes `oT1.xy` only (the screen position, 0 to 1:
/// docs/engine/native-render/post/graphics-options.md, "The lake
/// mirrors"), so r is the output's default 0.
pub(crate) fn bump_cube_coordinate(tc: &str) -> String {
    format!("vec3f(uv, {tc}.z)")
}

fn is_zero(v: &u8) -> bool {
    *v == 0
}

fn is_false(v: &bool) -> bool {
    !*v
}

fn no_hard_shadow(v: &[u8; 4]) -> bool {
    *v == [0; 4]
}

/// The smooth lightmap fetch for [`PixelOptions::bicubic`]: a cubic
/// B-spline over the 4x4 texels around the sample, read as four bilinear
/// taps (the weights of each pair of texels folded into one tap between
/// them). The weights sum to 1, so a constant page reads as itself, and a
/// step reads as a smooth ramp over about two texels, not a block edge.
/// [`bicubic_taps`] is the same arithmetic on the CPU.
pub const BICUBIC_WGSL: &str = r#"
fn xps_bicubic(tex: texture_2d<f32>, samp: sampler, uv: vec2f) -> vec4f {
    let size = vec2f(textureDimensions(tex, 0));
    let p = uv * size - 0.5;
    let ip = floor(p);
    let f = p - ip;
    let f2 = f * f;
    let f3 = f2 * f;
    let w0 = (1.0 - f) * (1.0 - f) * (1.0 - f) / 6.0;
    let w1 = (4.0 - 6.0 * f2 + 3.0 * f3) / 6.0;
    let w2 = (1.0 + 3.0 * f + 3.0 * f2 - 3.0 * f3) / 6.0;
    let w3 = f3 / 6.0;
    let g0 = w0 + w1;
    let g1 = w2 + w3;
    let a = (ip - 0.5 + w1 / g0) / size;
    let b = (ip + 1.5 + w3 / g1) / size;
    let t00 = textureSampleLevel(tex, samp, vec2f(a.x, a.y), 0.0);
    let t10 = textureSampleLevel(tex, samp, vec2f(b.x, a.y), 0.0);
    let t01 = textureSampleLevel(tex, samp, vec2f(a.x, b.y), 0.0);
    let t11 = textureSampleLevel(tex, samp, vec2f(b.x, b.y), 0.0);
    return g0.y * (g0.x * t00 + g1.x * t10) + g1.y * (g0.x * t01 + g1.x * t11);
}
"#;

/// One axis of [`BICUBIC_WGSL`]'s taps for the fractional texel position
/// `f` (0 to 1): the two taps' offsets from the texel `floor(p)`'s centre,
/// in texels, and their weights. The weights sum to 1.
pub fn bicubic_taps(f: f32) -> ([f32; 2], [f32; 2]) {
    let (f2, f3) = (f * f, f * f * f);
    let w0 = (1.0 - f) * (1.0 - f) * (1.0 - f) / 6.0;
    let w1 = (4.0 - 6.0 * f2 + 3.0 * f3) / 6.0;
    let w2 = (1.0 + 3.0 * f + 3.0 * f2 - 3.0 * f3) / 6.0;
    let w3 = f3 / 6.0;
    let (g0, g1) = (w0 + w1, w2 + w3);
    // `ip - 0.5 + w1 / g0` and `ip + 1.5 + w3 / g1` are in texel-edge
    // coordinates; from the centre of texel `ip` (at `ip + 0.5`) they are
    // these.
    ([-1.0 + w1 / g0, 1.0 + w3 / g1], [g0, g1])
}

/// The glyph filter for [`PixelOptions::glyph`].
///
/// A glyph cache holds text rasterised once at the guest's size, with the
/// edges antialiased into a few alpha levels. Magnified with the guest's
/// own filter it is soft (bilinear) or stair-stepped (point). Here the
/// alpha is read as coverage, which across an edge rises about linearly
/// with the distance to it, crossing one half on the edge:
///
/// - `a`, a cubic B-spline through the 4x4 texels around the sample: a
///   smooth surface that reproduces such ramps exactly, so straight edges
///   stay where they were, and that smooths the 3-bit steps of the
///   coverage instead of following them (an interpolating cubic wobbles);
/// - `m`, the same spline through each texel's brightest neighbour (3x3):
///   the full alpha of the stroke the sample is near, 1 for solid text,
///   lower for a thin stroke that never covered a whole texel;
/// - the edge is put back where `a` crosses `m / 2`, with a ramp `k` times
///   steeper than the texel grid (`k` = host pixels per texel, from the
///   derivatives), so it is about one host pixel wide, and drawn at alpha
///   `m`. Faint strokes keep their weight instead of vanishing under a
///   fixed threshold, and the faint texels along a solid edge are not
///   mistaken for strokes of their own.
///
/// Colour is the alpha-weighted bilinear colour of the four nearest texels
/// (button icons carry per-texel colour; the transparent texels around a
/// glyph hold white). Where a texel covers at most a host pixel and a
/// quarter (`k <= 1.25`, text drawn at or below its size) the guest's own
/// sample is returned unchanged. 36 texel loads per fragment, on text only.
pub const GLYPH_WGSL: &str = r#"
fn xps_glyph_bspline(t: f32) -> vec4f {
    let u = 1.0 - t;
    let t2 = t * t;
    let t3 = t2 * t;
    return vec4f(u * u * u, 3.0 * t3 - 6.0 * t2 + 4.0, -3.0 * t3 + 3.0 * t2 + 3.0 * t + 1.0, t3) / 6.0;
}
fn xps_glyph(tex: texture_2d<f32>, guest: vec4f, uv: vec2f, k: f32) -> vec4f {
    let size = vec2i(textureDimensions(tex, 0));
    let p = uv * vec2f(size) - 0.5;
    let base = vec2i(floor(p));
    let f = p - floor(p);
    let wx = xps_glyph_bspline(f.x);
    let wy = xps_glyph_bspline(f.y);
    // Alpha of the 6x6 texels around the 4x4 the spline reads.
    var t: array<f32, 36>;
    var rgb = vec3f(0.0);
    var wa = 0.0;
    for (var y = 0; y < 6; y++) {
        for (var x = 0; x < 6; x++) {
            let c = clamp(base + vec2i(x - 2, y - 2), vec2i(0), size - 1);
            let s = textureLoad(tex, c, 0);
            t[y * 6 + x] = s.a;
            if (x == 2 || x == 3) && (y == 2 || y == 3) {
                let wb = select(1.0 - f.x, f.x, x == 3) * select(1.0 - f.y, f.y, y == 3) * s.a;
                rgb += wb * s.rgb;
                wa += wb;
            }
        }
    }
    // a: the coverage, smoothed. m: the same spline through each texel's
    // brightest neighbour (3x3), the local stroke's full alpha.
    var a = 0.0;
    var m = 0.0;
    for (var y = 0; y < 4; y++) {
        for (var x = 0; x < 4; x++) {
            let w = wx[x] * wy[y];
            let i = (y + 1) * 6 + x + 1;
            a += w * t[i];
            let top = max(max(t[i - 7], t[i - 6]), t[i - 5]);
            let mid = max(max(t[i - 1], t[i]), t[i + 1]);
            let bottom = max(max(t[i + 5], t[i + 6]), t[i + 7]);
            m += w * max(max(top, mid), bottom);
        }
    }
    let n = clamp(a / max(m, 1e-4), 0.0, 1.0);
    let alpha = m * clamp((n - 0.5) * k + 0.5, 0.0, 1.0);
    let color = select(guest.rgb, rgb / wa, wa > 1e-4);
    return select(guest, vec4f(color, alpha), k > 1.25);
}
"#;

/// A translated pixel pipeline.
#[derive(Clone, Debug)]
pub struct PixelShader {
    /// Declarations and functions without the shared varyings struct.
    pub body: String,
    /// Texture bound at group 1, binding `2n` (sampler at `2n + 1`).
    pub textures: [Option<TextureDim>; 4],
    /// Whether [`PixelOptions::flat_shading`] was set.
    pub flat_shading: bool,
    /// Whether the module reads the varyings' world normal `n` (Dynamic's
    /// stage: [`PixelOptions::dynamic_light`] or
    /// [`PixelOptions::dynamic_branch`]); [`crate::link`] then declares it.
    pub world_normal: bool,
    /// Whether `fs_main` can discard: a kill source (clip-plane texture
    /// mode, alpha kill on a bound stage, an alpha test that can fail) or
    /// the polygon stipple. A program with nothing to kill has no
    /// `discard` at all.
    pub discards: bool,
    /// Whether the module reads the screen-space reflection resources in
    /// [`super::ssr::GROUP`] ([`PixelOptions::ssr`] marked a cube fetch,
    /// or [`PixelOptions::ssr_pool`] a bump-mapped reflection image).
    pub ssr: bool,
    /// Things that were approximated or dropped (unsupported modes, invalid
    /// registers). Empty for a faithful translation.
    pub warnings: Vec<String>,
}

impl PixelShader {
    /// A standalone module (varyings struct included).
    pub fn module(&self) -> String {
        format!(
            "{}{}",
            common::varyings_struct(self.flat_shading, self.world_normal),
            self.body
        )
    }
}

pub(crate) const PRELUDE: &str = r#"
struct XpsUniforms {
    // Combiner constants per stage; index 8 is the final combiner's.
    c0: array<vec4f, 9>,
    c1: array<vec4f, 9>,
    fog_color: vec4f,
    // The NV2A fog unit (psh::fog): x: 0 = off, 1 linear, 2 exp, 3 exp2,
    // 4..6 the same on |coordinate|; y: bias, z: scale (SET_FOG_PARAMS).
    fog: vec4f,
    // D3DTSS_BUMPENVMAT00, 01, 10, 11 per stage.
    bump_mat: array<vec4f, 4>,
    // x: D3DTSS_BUMPENVLSCALE, y: D3DTSS_BUMPENVLOFFSET per stage.
    bump_lum: array<vec4f, 4>,
    // xy multiplies 2D coordinates (texel-addressed linear textures).
    tex_scale: array<vec4f, 4>,
    // Eye vector for DOT_RFLCT_SPEC_CONST.
    eye: vec4f,
    // x: alpha reference, 0..255. y: 1 where the lightmap fetch is bicubic
    // (PixelOptions::bicubic).
    alpha_ref: vec4f,
    // The texture unit's border value per stage (PixelOptions::border).
    border: array<vec4f, 4>,
    lod_bias: vec4f,
    stipple: array<vec4u, 8>,
    // W-buffering (PixelOptions::w_buffer): x the depth full scale, y the
    // polygon offset in depth units, z its slope factor, w 1 for an
    // integer depth format (the stored w is truncated, as the NV2A does).
    depth: vec4f,
    // x, y: the range the stored w is clamped to (CLIP_MIN, CLIP_MAX).
    depth_range: vec2f,
    stipple_scale: vec2u,
}
@group(0) @binding(1) var<uniform> xps: XpsUniforms;

struct XpsInputs {
    d0: vec4f, d1: vec4f, b0: vec4f, b1: vec4f,
    t0: vec4f, t1: vec4f, t2: vec4f, t3: vec4f,
    fog: f32,
    front: bool,
}
struct XpsResult { color: vec4f, kill: bool, }

// Dot-product input mappings, for unsigned 8-bit texture data.
fn xps_sign_d3d(x: vec3f) -> vec3f { return (x * 255.0 - 128.0) / 127.0; }
fn xps_sign_gl(x: vec3f) -> vec3f {
    let b = x * 255.0;
    return select((b + 0.5) / 127.5, (b - 255.5) / 127.5, b >= vec3f(128.0));
}
fn xps_sign_nv(x: vec3f) -> vec3f {
    let b = x * 255.0;
    return select(b / 127.0, (b - 256.0) / 127.0, b >= vec3f(128.0));
}
// COLORSIGN channels: the host texture holds the signed byte s as s + 128
// (so filtering is linear in s); the texture unit delivers 2s/255.
fn xps_signed(v: vec4f, m: vec4<bool>) -> vec4f {
    return select(v, max(2.0 * v - 256.0 / 255.0, vec4f(-1.0)), m);
}
// Outside [0, 1] on one of the axes in m (PixelOptions::border).
fn xps_outside(c: vec3f, m: vec3<bool>) -> bool {
    return any(m & ((c < vec3f(0.0)) | (c > vec3f(1.0))));
}
fn xps_mux_lsb(a: f32) -> bool { return (u32(a * 255.0) & 1u) == 1u; }
"#;

/// HILO dot mappings. The source texel is read as one 32-bit word, laid out
/// the way an `A8R8G8B8` texture samples it (a = bits 31..24, r = 23..16,
/// g = 15..8, b = 7..0, so xemu's `dotmap_hilo_1` split): hi = bits 31..16,
/// lo = bits 15..0. The hemisphere variants read the halves as signed, by
/// analogy with the 8-bit mappings, and complete the vector to unit length.
pub(crate) const HILO_PRELUDE: &str = r#"
fn xps_hilo(c: vec4f) -> vec2f {
    let b = round(clamp(c, vec4f(0.0), vec4f(1.0)) * 255.0);
    return vec2f(b.a * 256.0 + b.r, b.g * 256.0 + b.b);
}
fn xps_hilo_twos(h: vec2f) -> vec2f { return select(h, h - 65536.0, h >= vec2f(32768.0)); }
fn xps_hemisphere(v: vec2f) -> vec3f { return vec3f(v, sqrt(max(1.0 - dot(v, v), 0.0))); }
fn xps_hilo_1(c: vec4f) -> vec3f { return vec3f(xps_hilo(c) / 65535.0, 1.0); }
fn xps_hilo_hemi_d3d(c: vec4f) -> vec3f { return xps_hemisphere((xps_hilo(c) - 32768.0) / 32767.0); }
fn xps_hilo_hemi_gl(c: vec4f) -> vec3f { return xps_hemisphere((2.0 * xps_hilo_twos(xps_hilo(c)) + 1.0) / 65535.0); }
fn xps_hilo_hemi_nv(c: vec4f) -> vec3f { return xps_hemisphere(xps_hilo_twos(xps_hilo(c)) / 32767.0); }
"#;

fn ty(alpha_portion: bool) -> &'static str {
    if alpha_portion { "f32" } else { "vec3f" }
}

struct Gen<'a> {
    c: &'a Combiners,
    warnings: Vec<String>,
}

impl Gen<'_> {
    fn reg(&mut self, r: Reg, stage: Option<usize>) -> String {
        let const_index = |unique: bool| match stage {
            None => 8,
            Some(s) if unique => s,
            Some(_) => 0,
        };
        match r {
            Reg::Zero => "vec4f(0.0)".into(),
            Reg::C0 => format!("xps.c0[{}]", const_index(self.c.unique_c0)),
            Reg::C1 => format!("xps.c1[{}]", const_index(self.c.unique_c1)),
            Reg::Fog => "fogr".into(),
            Reg::V0 => "v0".into(),
            Reg::V1 => "v1".into(),
            Reg::T(n) => format!("t{n}"),
            Reg::R0 => "r0".into(),
            Reg::R1 => "r1".into(),
            Reg::V1R0Sum | Reg::EfProd if stage.is_none() => {
                if r == Reg::V1R0Sum {
                    "fc_sum".into()
                } else {
                    "fc_prod".into()
                }
            }
            other => {
                self.warnings.push(format!(
                    "register {} read where it is not valid; reads zero",
                    other.name()
                ));
                "vec4f(0.0)".into()
            }
        }
    }

    /// An input expression of type vec3f (RGB portion) or f32 (alpha).
    fn input(&mut self, i: &Input, alpha_portion: bool, stage: Option<usize>) -> String {
        let base = self.reg(i.reg, stage);
        let ch = match (alpha_portion, i.alpha) {
            (false, false) => format!("{base}.rgb"),
            (false, true) => format!("vec3f({base}.a)"),
            (true, false) => format!("{base}.b"),
            (true, true) => format!("{base}.a"),
        };
        let t = ty(alpha_portion);
        match i.map {
            InputMap::UnsignedIdentity => format!("max({ch}, {t}(0.0))"),
            InputMap::UnsignedInvert => format!("(1.0 - clamp({ch}, {t}(0.0), {t}(1.0)))"),
            InputMap::ExpandNormal => format!("(2.0 * max({ch}, {t}(0.0)) - 1.0)"),
            InputMap::ExpandNegate => format!("(1.0 - 2.0 * max({ch}, {t}(0.0)))"),
            InputMap::HalfBiasNormal => format!("(max({ch}, {t}(0.0)) - 0.5)"),
            InputMap::HalfBiasNegate => format!("(0.5 - max({ch}, {t}(0.0)))"),
            InputMap::SignedIdentity => ch,
            InputMap::SignedNegate => format!("(-{ch})"),
        }
    }

    fn dest(&mut self, r: Reg) -> Option<&'static str> {
        match r {
            Reg::Zero => None,
            Reg::V0 => Some("v0"),
            Reg::V1 => Some("v1"),
            Reg::T(0) => Some("t0"),
            Reg::T(1) => Some("t1"),
            Reg::T(2) => Some("t2"),
            Reg::T(3) => Some("t3"),
            Reg::R0 => Some("r0"),
            Reg::R1 => Some("r1"),
            other => {
                self.warnings.push(format!(
                    "write to read-only register {}; dropped",
                    other.name()
                ));
                None
            }
        }
    }
}

fn out_map(e: &str, m: OutMap) -> String {
    match m {
        OutMap::Identity => e.to_string(),
        OutMap::Bias => format!("({e} - 0.5)"),
        OutMap::Shl1 => format!("({e} * 2.0)"),
        OutMap::Shl1Bias => format!("(({e} - 0.5) * 2.0)"),
        OutMap::Shl2 => format!("({e} * 4.0)"),
        OutMap::Shl2Bias => format!("(({e} - 0.5) * 4.0)"),
        OutMap::Shr1 => format!("({e} * 0.5)"),
        OutMap::Shr1Bias => format!("(({e} - 0.5) * 0.5)"),
    }
}

fn dot_map_fn(m: DotMap, warnings: &mut Vec<String>, stage: usize) -> &'static str {
    match m {
        DotMap::ZeroToOne | DotMap::Unused => "",
        DotMap::Minus1To1D3d => "xps_sign_d3d",
        DotMap::Minus1To1Gl => "xps_sign_gl",
        DotMap::Minus1To1 => "xps_sign_nv",
        DotMap::Hilo1 => "xps_hilo_1",
        DotMap::HiloHemisphereD3d => "xps_hilo_hemi_d3d",
        DotMap::HiloHemisphereGl => "xps_hilo_hemi_gl",
        DotMap::HiloHemisphere => "xps_hilo_hemi_nv",
        other => {
            warnings.push(format!(
                "stage {stage}: dot mapping {other:?} unsupported; using zero_to_one"
            ));
            ""
        }
    }
}

/// The register stage `i` reads as its source; an out-of-range selector
/// reads zero (with a warning).
fn source_texture(c: &Combiners, i: usize, warnings: &mut Vec<String>) -> String {
    match c.input_stage(i) {
        Some(s) => format!("t{s}"),
        None => {
            warnings.push(format!(
                "stage {i}: input texture {} is not an earlier stage; reads zero",
                c.input_texture[i]
            ));
            "vec4f(0.0)".into()
        }
    }
}

/// `src.rgb` through the stage's dot mapping.
fn mapped(src: &str, m: DotMap, warnings: &mut Vec<String>, stage: usize) -> String {
    let f = dot_map_fn(m, warnings, stage);
    if f.is_empty() {
        format!("{src}.rgb")
    } else if f.starts_with("xps_hilo") {
        // HILO reads the whole texel (both halves of the word).
        format!("{f}({src})")
    } else {
        format!("{f}({src}.rgb)")
    }
}

/// Translates a pixel shader definition.
pub fn translate(def: &PixelShaderDef, options: &PixelOptions) -> PixelShader {
    translate_program(def, options, false)
}

/// Supply the D3D default final combiner when the definition has none.
/// Native callers supply the fog unit and the specular-enable bit in
/// `fog.w` without building a pipeline for each combination.
pub fn translate_with_default_final_uniform(def: &PixelShaderDef, options: &PixelOptions) -> PixelShader {
    translate_program(def, options, true)
}

fn translate_program(def: &PixelShaderDef, options: &PixelOptions, default_final_uniform: bool) -> PixelShader {
    let c = def.decode();
    let mut g = Gen {
        c: &c,
        warnings: Vec::new(),
    };
    let mut s = String::new();
    s.push_str(PRELUDE);
    s.push_str(super::fog::WGSL);
    s.push_str(HILO_PRELUDE);
    if options.shadow.iter().any(Option::is_some) {
        s.push_str(super::shadow::WGSL_HELPERS);
    }
    let glyph = if options.explicit_lod { 0 } else { options.glyph & 0xF };
    if glyph != 0 {
        s.push_str(GLYPH_WGSL);
    }
    let bicubic = options.bicubic & 0xF;
    if bicubic != 0 || (options.lightmap_arm.is_some() && !options.dynamic_light) {
        s.push_str(BICUBIC_WGSL);
    }
    // A sun stage must be a plain 2D lightmap fetch, or the program is the
    // retail one and says so.
    // The bundle's arm likewise, and it takes the sun stage's place.
    let arm = options.lightmap_arm.filter(|a| a.stage < 4);
    if options.lightmap_arm.is_some() && arm.is_none() {
        g.warnings.push(format!("lightmap arm stage {:?} is not a texture stage", options.lightmap_arm));
    }
    let arm_stage = arm.map(|a| usize::from(a.stage));
    let sun_stage = if arm.is_some() { None } else { options.sun_stage.map(usize::from).filter(|&i| i < 4) };
    if arm.is_none() && options.sun_stage.is_some() && sun_stage.is_none() {
        g.warnings.push(format!("sun stage {:?} is not a texture stage", options.sun_stage));
    }
    if sun_stage.is_some() || arm.is_some() {
        s.push_str(SUN_WGSL);
        if arm.is_some() && options.dynamic_light {
            s.push_str(DYNAMIC_LIGHT_WGSL);
        } else if arm.is_some() {
            if options.dynamic_branch {
                s.push_str(&DYNAMIC_LIGHT_WGSL.replace("@group(1) @binding(22) var<uniform> xps_dl", "@group(1) @binding(29) var<uniform> xps_dl"));
                s.push_str(DYNAMIC_DAYLIGHT_WGSL);
            }
            s.push_str(LIGHTMAP_WGSL);
            s.push_str(LIGHTMAP_ARM_WGSL);
            s.push_str(SKY_VISIBILITY_WGSL);
        }
    } else if options.sun_receive {
        s.push_str(&sun_receive_wgsl());
    } else if options.local_shadow {
        s.push_str(&local_receive_wgsl());
    }
    let sun_frag = sun_stage.is_some() || arm.is_some() || options.sun_receive || options.local_shadow;

    // Texture bindings.
    let mut textures = [None; 4];
    let mut layered = [false; 4];
    // `i` is the stage number: it indexes several per-stage arrays and names.
    for i in 0..4 {
        let mode = c.texture_modes[i];
        let Some(default) = mode.texture_dim() else {
            continue;
        };
        let dim = match mode {
            TexMode::Project2d | TexMode::Project3d | TexMode::Cubemap => {
                options.texture_dims[i].unwrap_or(default)
            }
            // A cube on a bump stage (Delta's `temple_pool_water` on
            // `cubemap_temple`): the texture unit addresses the bound
            // texture's own shape with the stage's s, t and r, the bumped
            // s and t and the coordinate's r (`bump_cube_coordinate`), so
            // the cube is bound as it is.
            TexMode::BumpEnvMap | TexMode::BumpEnvMapLum
                if options.texture_dims[i] == Some(TextureDim::Cube) =>
            {
                TextureDim::Cube
            }
            _ => {
                if let Some(d) = options.texture_dims[i].filter(|d| *d != default) {
                    g.warnings.push(format!(
                        "stage {i}: {} needs a {default:?} texture, bound {d:?}",
                        mode.name()
                    ));
                }
                default
            }
        };
        textures[i] = Some(dim);
        if options.layered & (1 << i) != 0 {
            let plain = dim == TextureDim::D2
                && options.shadow[i].is_none()
                && sun_stage != Some(i)
                && arm_stage != Some(i)
                && glyph & (1 << i) == 0;
            if plain {
                layered[i] = true;
            } else {
                g.warnings.push(format!("stage {i}: {} on a {dim:?} texture cannot be layered", mode.name()));
            }
        }
        let t = match dim {
            TextureDim::D2 if layered[i] => "texture_2d_array<f32>",
            TextureDim::D2 => "texture_2d<f32>",
            TextureDim::D3 => "texture_3d<f32>",
            TextureDim::Cube => "texture_cube<f32>",
        };
        // Dynamic's lightmap stage reads no page: its texture is not declared.
        if !(options.dynamic_light && arm_stage == Some(i)) {
            let _ = writeln!(s, "@group(1) @binding({}) var xps_tex{i}: {t};", 2 * i);
        }
        let _ = writeln!(
            s,
            "@group(1) @binding({}) var xps_samp{i}: sampler;",
            2 * i + 1
        );
        if sun_stage == Some(i) {
            let _ = writeln!(
                s,
                "@group(1) @binding({}) var xps_sun_d: texture_2d<f32>;",
                SUN_BINDINGS[0]
            );
        }
    }

    // A layered stage reads the layer of the eye the fragment is drawn for
    // (every sun text, the stage's, an object's and a light's receiver,
    // declares the same variable).
    if layered.contains(&true) && !sun_frag {
        s.push_str("var<private> xps_eye: u32 = 0u;\n");
    }

    // The marked stages that fetch a reflection from a cube.
    let ssr_stage = |i: usize| {
        options.ssr & (1 << i) != 0 && super::ssr::is_reflection(c.texture_modes[i], textures[i])
    };
    let ssr_used = (0..4).any(ssr_stage);
    // The planar mirror a miss falls back to: the first marked stage that
    // is a plain projective 2D fetch.
    let ssr_planar = (0..4).find(|&i| {
        options.ssr_planar & (1 << i) != 0
            && c.texture_modes[i] == TexMode::Project2d
            && textures[i] == Some(TextureDim::D2)
    });
    let ssr_planar = if ssr_used { ssr_planar } else { None };
    // A water pass the frame graph mirrors falls back to the view's lake
    // mirror; the ocean's planar stage, where there is one, keeps its own.
    let ssr_lake = ssr_used && ssr_planar.is_none() && options.ssr_mirror;
    // A water surface's reflection image read through the bump: the first
    // marked stage that is a bump-mapped 2D fetch.
    let pool = (0..4).find(|&i| {
        options.ssr_pool & (1 << i) != 0
            && matches!(c.texture_modes[i], TexMode::BumpEnvMap | TexMode::BumpEnvMapLum)
            && matches!(textures[i], Some(TextureDim::D2 | TextureDim::Cube))
    });
    // A cube on the bump stage (Delta's temple pools) is read along the
    // view's reflection off the water, rebuilt from the fresnel stage's
    // coordinate ([`super::ssr::WGSL_POOL_CUBE`]).
    let pool_cube = pool.is_some_and(|i| textures[i] == Some(TextureDim::Cube));
    // An object's marked cube falls back to the live environment probe;
    // a water pass keeps its own mirror.
    let ssr_probe = ssr_used && ssr_planar.is_none() && !ssr_lake && pool.is_none() && options.ssr_probe;
    // A world surface's also reads the view's floor mirror first.
    let ssr_floor = ssr_probe && options.ssr_floor;
    // The module reads the march's group: a marked cube or a pool stage.
    let ssr_group = ssr_used || pool.is_some();
    if ssr_group {
        if ssr_lake || pool.is_some() {
            s.push_str(&super::ssr::wgsl_lake());
        } else if ssr_floor {
            s.push_str(&super::ssr::wgsl_floor());
        } else if ssr_probe {
            s.push_str(&super::ssr::wgsl_probe());
        } else {
            s.push_str(super::ssr::WGSL);
        }
        if ssr_planar.is_some() {
            s.push_str(super::ssr::WGSL_PLANAR);
        }
        if pool.is_some() {
            s.push_str(super::ssr::WGSL_POOL);
        }
        if pool_cube {
            s.push_str(super::ssr::WGSL_POOL_CUBE);
        }
    }
    // The ocean's projected mirror: the first marked stage with a texture.
    let fresnel = (0..4).find(|&i| options.water_fresnel & (1 << i) != 0 && textures[i].is_some());
    if fresnel.is_some() {
        s.push_str(super::water_fresnel::WGSL);
    }
    // The fragment's position, which the sun lookup, the march and the
    // ocean's mirror read.
    if ssr_group || sun_frag || fresnel.is_some() {
        s.push_str("var<private> xps_frag: vec4f;\n");
    }
    // The vertex's smooth world normal, Dynamic's shading normal (zero:
    // none, the stage falls back to the face's).
    let world_normal = options.dynamic_light || options.dynamic_branch;
    if world_normal {
        s.push_str("var<private> xps_n: vec3f;\n");
    }

    s.push_str("\nfn xps_program(i: XpsInputs) -> XpsResult {\n    var kill = false;\n");
    if options.dynamic_branch {
        s.push_str("    var dl_detail = 0.0;\n");
    }
    let mut kills = false;
    if options.two_sided_lighting {
        s.push_str("    var v0 = clamp(select(i.b0, i.d0, i.front), vec4f(0.0), vec4f(1.0));\n");
        s.push_str("    var v1 = clamp(select(i.b1, i.d1, i.front), vec4f(0.0), vec4f(1.0));\n");
    } else {
        s.push_str("    var v0 = clamp(i.d0, vec4f(0.0), vec4f(1.0));\n");
        s.push_str("    var v1 = clamp(i.d1, vec4f(0.0), vec4f(1.0));\n");
    }
    s.push_str("    let fogr = vec4f(xps.fog_color.rgb, xps_fog_factor(i.fog));\n");
    if options.sun_receive && sun_stage.is_none() && arm.is_none() {
        // The object's direct share rides in `eye.w`, which no stage reads.
        s.push_str("    v0 = vec4f(v0.rgb * xps_sun_receive(xps_frag, xps.eye.w), v0.a);\n");
    }
    s.push_str("    var t0 = vec4f(0.0, 0.0, 0.0, 1.0);\n    var t1 = t0;\n    var t2 = t0;\n    var t3 = t0;\n");
    s.push_str("    var dot1 = 0.0;\n    var dot2 = 0.0;\n    var dot3 = 0.0;\n");

    // Texture stages (`i` indexes several per-stage arrays and names).
    for i in 0..4 {
        let mode = c.texture_modes[i];
        let tc = format!("i.t{i}");
        let (func, lod) = if options.explicit_lod {
            ("textureSampleLevel", ", 0.0".to_string())
        } else {
            (
                "textureSampleBias",
                format!(", clamp(xps.lod_bias[{i}], -16.0, 15.99)"),
            )
        };
        // Signed channels are converted as the texel leaves the texture
        // unit, before anything else in the stage uses it. The host
        // texture stores them biased, so this runs after filtering.
        let sign = options.color_sign[i] & 0xF;
        let signed = |e: String| {
            if sign == 0 || textures[i].is_none() {
                return e;
            }
            let b = |m: u8| sign & m != 0;
            format!(
                "xps_signed({e}, vec4<bool>({}, {}, {}, {}))",
                b(bits::SIGN_R),
                b(bits::SIGN_G),
                b(bits::SIGN_B),
                b(bits::SIGN_A)
            )
        };
        // Shader-supplied border (PixelOptions::border).
        let axes = options.border[i] & 7;
        let bordered = |e: String, c: String| {
            if axes == 0 || textures[i].is_none() {
                return e;
            }
            let b = |m: u8| axes & m != 0;
            format!(
                "select({e}, xps.border[{i}], xps_outside({c}, vec3<bool>({}, {}, {})))",
                b(1),
                b(2),
                b(4)
            )
        };
        let sample2 = |uv: &str| {
            let mut c = format!("({uv}) * xps.tex_scale[{i}].xy");
            if fresnel == Some(i) {
                // The ocean's authored coordinates address the retail sky.
                // Carry only its bump offset into the live scene mirror.
                let shift = if matches!(mode, TexMode::BumpEnvMap | TexMode::BumpEnvMapLum) {
                    format!("({uv} - {tc}.xy) * xps.tex_scale[{i}].xy")
                } else {
                    "vec2f(0.0)".to_string()
                };
                c = format!("xps_mirror_uv(xps_frag.xy, {shift}, {c})");
            }
            let layer = if layered[i] { ", xps_eye" } else { "" };
            bordered(
                signed(format!("{func}(xps_tex{i}, xps_samp{i}, {c}{layer}{lod})")),
                format!("vec3f({c}, 0.5)"),
            )
        };
        let sample = |coord: &str| {
            let e = signed(format!("{func}(xps_tex{i}, xps_samp{i}, {coord}{lod})"));
            match textures[i] {
                Some(TextureDim::D3) => bordered(e, format!("vec3f({coord})")),
                _ => e,
            }
        };
        // A reflection the screen is marched for first (`PixelOptions::ssr`).
        let reflect = |i: usize, cube: String, r: &str| match (ssr_stage(i), ssr_planar) {
            (false, _) => cube,
            (true, None) if ssr_lake => format!("xps_ssr_fetch_lake({cube}, {r})"),
            // The probe read where the cube is, in the same control flow,
            // at the level its footprint picks.
            (true, None) if ssr_probe => {
                let at = format!("xps_ssr_probe_dir({r})");
                let probe = if options.explicit_lod {
                    format!("textureSampleLevel(xps_ssr_probe, xps_ssr_probe_samp, {at}, 0.0)")
                } else {
                    format!("textureSampleBias(xps_ssr_probe, xps_ssr_probe_samp, {at}, 0.0)")
                };
                let fetch = if ssr_floor { "xps_ssr_fetch_floor" } else { "xps_ssr_fetch_probe" };
                format!("{fetch}({cube}, {probe}, {r})")
            }
            (true, None) => format!("xps_ssr_fetch({cube}, {r})"),
            // The mirror's fetch as its own stage makes it: a miss shows
            // the planar reflection, not the cube.
            (true, Some(j)) => {
                let layer = if layered[j] { ", xps_eye" } else { "" };
                let bias = if options.explicit_lod {
                    ", 0.0".to_string()
                } else {
                    format!(", clamp(xps.lod_bias[{j}], -16.0, 15.99)")
                };
                let planar = format!(
                    "{func}(xps_tex{j}, xps_samp{j}, (i.t{j}.xy / i.t{j}.w) * xps.tex_scale[{j}].xy{layer}{bias})"
                );
                format!("xps_ssr_fetch_planar({cube}, {planar}, {r})")
            }
        };
        let _ = writeln!(s, "    // texture stage {i}: {}", mode.name());
        let valid_stage = match mode {
            TexMode::BumpEnvMap
            | TexMode::BumpEnvMapLum
            | TexMode::DependentAr
            | TexMode::DependentGb => i >= 1,
            TexMode::DotProduct => i == 1 || i == 2,
            TexMode::DotSt | TexMode::DotZw | TexMode::Brdf => i >= 2,
            TexMode::DotRflctDiff => i == 2,
            TexMode::DotRflctSpec
            | TexMode::DotStr3d
            | TexMode::DotStrCube
            | TexMode::DotRflctSpecConst => i == 3,
            _ => true,
        };
        if !valid_stage {
            g.warnings.push(format!(
                "stage {i}: {} is not valid in this stage; skipped",
                mode.name()
            ));
            continue;
        }
        // The source stage and its dot mapping only matter to modes that
        // read them (an unused selector or mapping may hold anything).
        let src = if mode.reads_input_texture() {
            source_texture(&c, i, &mut g.warnings)
        } else {
            String::new()
        };
        let mapped_src = if mode.is_dot() {
            mapped(&src, c.dot_mapping[i], &mut g.warnings, i)
        } else {
            String::new()
        };
        let line = match mode {
            TexMode::None => String::new(),
            // A light's receiver in Dynamic: the local lookup stands in for
            // the map's compare.
            TexMode::Project2d | TexMode::Project3d
                if options.local_shadow
                    && options.shadow[i].is_some()
                    && textures[i] == Some(TextureDim::D2) =>
            {
                format!("t{i} = vec4f(xps_local_receive(xps_frag, xps.eye.w));")
            }
            TexMode::Project2d | TexMode::Project3d
                if options.shadow[i].is_some() && textures[i] == Some(TextureDim::D2) =>
            {
                super::shadow::wgsl_stage(
                    i,
                    &options.shadow[i].unwrap(),
                    mode == TexMode::Project3d,
                    options.shadow_filter(i),
                )
            }
            TexMode::Project2d | TexMode::Project3d | TexMode::Cubemap => {
                if options.shadow[i].is_some() {
                    g.warnings.push(format!(
                        "stage {i}: shadow map bound as {:?}; sampled as colour",
                        textures[i].unwrap()
                    ));
                }
                let glyph_stage = glyph & (1 << i) != 0 && sign == 0 && axes == 0;
                // A point behind the projector (`w < 0`) reads the border
                // colour, not the mirror image the divide would give.
                let behind = |line: String| {
                    if options.behind_clip & (1 << i) == 0 {
                        return line;
                    }
                    let (head, fetch) = line.split_once(" = ").unwrap();
                    format!("{head} = select({}, xps.border[{i}], {tc}.w < 0.0);", fetch.trim_end_matches(';'))
                };
                match textures[i].unwrap() {
                    TextureDim::D2 if glyph_stage && mode == TexMode::Project2d => format!(
                        "{{\n        let guest = {};\n        let uv = ({tc}.xy / {tc}.w) * xps.tex_scale[{i}].xy;\n        let px = uv * vec2f(textureDimensions(xps_tex{i}, 0));\n        let k = 1.0 / max(max(length(dpdx(px)), length(dpdy(px))), 1e-6);\n        t{i} = xps_glyph(xps_tex{i}, guest, uv, k);\n    }}",
                        sample2(&format!("{tc}.xy / {tc}.w"))
                    ),
                    TextureDim::D2 if options.dynamic_light && arm_stage == Some(i) && mode == TexMode::Project2d => {
                        // Dynamic's own light where the page's colour was:
                        // no fetch, no page (DYNAMIC_LIGHT_WGSL).
                        dynamic_stage_code(i, dynamic_bump(options, arm, i, &textures), options.explicit_lod, None)
                    }
                    TextureDim::D2 if arm_stage == Some(i) && mode == TexMode::Project2d => {
                        // Our bundle's light where the page's colour was:
                        // the layers at the page's coordinates, on the bump
                        // normal or the flat one.
                        let normal = if options.explicit_lod {
                            "vec3f(0.0)"
                        } else {
                            "cross(dpdx(wpos), dpdy(wpos))"
                        };
                        let bump = arm.and_then(|a| a.bump).map(usize::from);
                        let n = match bump {
                            Some(b) if b < i && textures[b].is_some() => {
                                let rgb = bits::SIGN_R | bits::SIGN_G | bits::SIGN_B;
                                if options.color_sign[b] & rgb == rgb {
                                    format!("xps_lm_normal(t{b}.xyz)")
                                } else {
                                    format!("xps_lm_normal(t{b}.xyz * 2.0 - 1.0)")
                                }
                            }
                            Some(b) => {
                                g.warnings.push(format!(
                                    "lightmap arm: bump stage {b} is not a sampled stage before {i}; lit on the flat normal"
                                ));
                                "vec3f(0.0, 0.0, 1.0)".to_string()
                            }
                            None => "vec3f(0.0, 0.0, 1.0)".to_string(),
                        };
                        // Every bundle layer at the bundle page's coordinates.
                        let layer = |t: &str| format!("{func}({t}, xps_samp{i}, luv{lod})");
                        // The edge is never narrower than a screen pixel
                        // (a compute entry has no derivatives: no floor).
                        let floor = if options.explicit_lod {
                            "        let lm_fl = 0.0;\n"
                        } else {
                            "        let lm_fw = fwidth(cuv * xps_lm.h.xy);\n        let lm_fl = 0.5 * max(lm_fw.x, lm_fw.y);\n"
                        };
                        let existing = format!(
                            "{{\n        let suv = ({tc}.xy / {tc}.w) * xps.tex_scale[{i}].xy;\n        let luv = xps_lm_packed(suv);\n        let page = {};\n        var lm_a: vec4f;\n        if xps_lm.s.y > 0.5 {{\n            lm_a = xps_bicubic(xps_lm_ambient, xps_samp{i}, luv);\n        }} else {{\n            lm_a = {};\n        }}\n        let lm_r = {};\n        let lm_g = {};\n        let lm_b = {};\n        let lm_baked = {};\n        let cuv = luv * xps_lm.c.xy + xps_lm.c.zw;\n        let lm_dp = {func}(xps_lm_shade, xps_samp{i}, cuv{lod}).rg;\n{floor}        let wpos = xps_sun_world(xps_frag, 1.0 / xps_frag.w);\n        let lm_n = {normal};\n        let lm_sn = xps_lm_smooth(lm_n, {func}(xps_lm_shade, xps_samp{i}, luv{lod}));\n        let live = xps_lm.p.y > 0.5;\n        let lm_sv = xps_sky_ambient(wpos, lm_n, xps_sun_world(xps_frag, 0.0) - wpos);\n        let lm_sg = select(1.0, xps_lm.a.z, xps_lm.a.z > 0.0);\n        let lm_am = select(lm_a, vec4f(lm_sv * select(lm_sg, 1.0, xps_lm.a.y > 0.0), 1.0), live && xps_lm.a.x > 0.5);\n        var lit = 1.0;\n        if live {{\n            lit = xps_sun_lit_soft(xps_frag, lm_n, lm_sn, xps_sun_world(xps_frag, 0.0) - wpos);\n        }}\n        let shade = select(select(lm_baked.w, xps_lm_shade_of(lm_dp, lm_fl), xps_lm.h.w > 0.5), lit, live);\n        let lm_k = xps_lm.k.rgb * select(vec3f(1.0), xps_lm_sun_tint() * xps_lm_live_strength(), live);\n        let lm_s = select(lm_baked, xps_lm_live_sun(lm_baked, lm_sn, lm_n, xps_sun_world(xps_frag, 0.0) - wpos), live);\n        let lm_v = xps_lm.p.x / XPS_LM_VECTOR_SCALE;\n        let e_full = xps_lightmap_irradiance(XPS_LM_HALO2, lm_am, lm_r * lm_v, lm_g * lm_v, lm_b * lm_v, {n}, lm_s, lm_k, shade, xps_lm.s.x > 0.5);\n        let e = xps_lm_view(xps.alpha_ref.w, e_full, lm_am.rgb, lm_r.xyz * lm_v, lm_g.xyz * lm_v, lm_b.xyz * lm_v, {n}, lm_s, lm_k, shade, lm_baked.w);\n        var lm_out = xps_lm_encode(select(e, xps_lm_expose(e), live));\n        if live && xps_lm.a.y > 0.0 {{\n            lm_out = mix(lm_out, xps_lm_expose(xps_lm_nobake(lm_sv * lm_sg, lm_s, lm_k, {n}, shade)), min(xps_lm.a.y, 1.0));\n        }}\n        t{i} = select(page, vec4f(lm_out, page.a), xps_lm.k.w > 0.5);\n    }}",
                            sample2(&format!("{tc}.xy / {tc}.w")),
                            layer("xps_lm_ambient"),
                            layer("xps_lm_red"),
                            layer("xps_lm_green"),
                            layer("xps_lm_blue"),
                            layer("xps_lm_sun"),
                        );
                        if options.dynamic_branch {
                            let page = sample2(&format!("{tc}.xy / {tc}.w"));
                            let dynamic = dynamic_stage_code(i, dynamic_bump(options, arm, i, &textures), options.explicit_lod, Some(page));
                            format!("if xps_dl.c.w > 0.5 {dynamic} else {existing}")
                        } else {
                            existing
                        }
                    }
                    TextureDim::D2 if sun_stage == Some(i) && mode == TexMode::Project2d => {
                        // I + D * S: the indirect page, plus the direct page
                        // under the cascades' lit fraction.
                        let normal = if options.explicit_lod {
                            "vec3f(0.0)"
                        } else {
                            "cross(dpdx(wpos), dpdy(wpos))"
                        };
                        // The selected filter reads both pages: the row's
                        // bicubic (a uniform branch, as the plain stage's)
                        // smooths the indirect page and the direct page alike.
                        let smooth = bicubic & (1 << i) != 0 && sign == 0 && axes == 0;
                        let (indirect, direct) = if smooth {
                            (
                                format!(
                                    "var indirect: vec4f;\n        var direct_page: vec4f;\n        if xps.alpha_ref.y > 0.5 {{\n            indirect = xps_bicubic(xps_tex{i}, xps_samp{i}, suv);\n            direct_page = xps_bicubic(xps_sun_d, xps_samp{i}, suv);\n        }} else {{\n            indirect = {};\n            direct_page = {func}(xps_sun_d, xps_samp{i}, suv{lod});\n        }}",
                                    sample2(&format!("{tc}.xy / {tc}.w"))
                                ),
                                "xps_sun_boost(direct_page)".to_string(),
                            )
                        } else {
                            (
                                format!("let indirect = {};", sample2(&format!("{tc}.xy / {tc}.w"))),
                                format!("xps_sun_boost({func}(xps_sun_d, xps_samp{i}, suv{lod}))"),
                            )
                        };
                        format!(
                            "{{\n        let suv = ({tc}.xy / {tc}.w) * xps.tex_scale[{i}].xy;\n        {indirect}\n        let direct = {direct};\n        let wpos = xps_sun_world(xps_frag, 1.0 / xps_frag.w);\n        let lit = xps_sun_lit(xps_frag, {normal});\n        t{i} = vec4f(indirect.rgb + direct.rgb * lit, indirect.a);\n    }}"
                        )
                    }
                    // The lightmap, smoothed where the row says so
                    // (`xps.alpha_ref.y`, a uniform branch).
                    TextureDim::D2
                        if bicubic & (1 << i) != 0
                            && mode == TexMode::Project2d
                            && sign == 0
                            && axes == 0
                            && !layered[i] =>
                    {
                        let uv = format!("(({tc}.xy / {tc}.w) * xps.tex_scale[{i}].xy)");
                        format!(
                            "if xps.alpha_ref.y > 0.5 {{\n        t{i} = xps_bicubic(xps_tex{i}, xps_samp{i}, {uv});\n    }} else {{\n        t{i} = {};\n    }}",
                            sample2(&format!("{tc}.xy / {tc}.w"))
                        )
                    }
                    TextureDim::D2 => {
                        behind(format!("t{i} = {};", sample2(&format!("{tc}.xy / {tc}.w"))))
                    }
                    TextureDim::D3 => {
                        behind(format!("t{i} = {};", sample(&format!("{tc}.xyz / {tc}.w"))))
                    }
                    TextureDim::Cube => {
                        let r = format!("{tc}.xyz");
                        format!("t{i} = {};", reflect(i, sample(&r), &r))
                    }
                }
            }
            // Fitted probes mark the direct share with a sign bit, including
            // negative zero in full shade. 2 * (2 * 0.75 - 1) gives unit gain.
            TexMode::Passthru if i == 2 && options.fitted_ambient_weight => format!(
                "t2 = clamp({tc}, vec4f(0.0), vec4f(1.0));\n    if (bitcast<i32>(xps.eye.w) < 0) {{ t2.z = 0.75; }}"
            ),
            TexMode::Passthru => format!("t{i} = clamp({tc}, vec4f(0.0), vec4f(1.0));"),
            TexMode::ClipPlane => {
                let mut l = format!("t{i} = vec4f(0.0);");
                for (j, comp) in "xyzw".chars().enumerate() {
                    let op = if c.compare_mode[i] & (1 << j) != 0 {
                        ">="
                    } else {
                        "<"
                    };
                    let _ = write!(l, "\n    kill = kill || ({tc}.{comp} {op} 0.0);");
                    kills = true;
                }
                l
            }
            TexMode::BumpEnvMap | TexMode::BumpEnvMapLum if pool == Some(i) => {
                // The water's reflection: the march, the lake mirror, then
                // the image at the bumped coordinates.
                let fetch = if textures[i] == Some(TextureDim::Cube) {
                    format!(
                        "let r = xps_ssr_pool_r(i.t{}, bump);\n        t{i} = xps_ssr_fetch_pool_cube({}, r);",
                        super::ssr::POOL_VIEW_COORD,
                        sample("r")
                    )
                } else {
                    format!("t{i} = xps_ssr_fetch_pool({}, bump);", sample2("uv"))
                };
                let mut l = format!(
                    "{{\n        let m = xps.bump_mat[{i}];\n        let d = {src}.rg;\n        let bump = vec2f(m.x * d.x + m.z * d.y, m.y * d.x + m.w * d.y);\n        let uv = {tc}.xy + bump;\n        {fetch}"
                );
                if mode == TexMode::BumpEnvMapLum {
                    let _ = write!(
                        l,
                        "\n        t{i} = t{i} * clamp(xps.bump_lum[{i}].x * {src}.b + xps.bump_lum[{i}].y, 0.0, 1.0);"
                    );
                }
                l.push_str("\n    }");
                l
            }
            TexMode::BumpEnvMap | TexMode::BumpEnvMapLum => {
                let fetch = if textures[i] == Some(TextureDim::Cube) {
                    sample(&bump_cube_coordinate(&tc))
                } else {
                    sample2("uv")
                };
                let mut l = format!(
                    "{{\n        let m = xps.bump_mat[{i}];\n        let d = {src}.rg;\n        let uv = {tc}.xy + vec2f(m.x * d.x + m.z * d.y, m.y * d.x + m.w * d.y);\n        t{i} = {fetch};"
                );
                if mode == TexMode::BumpEnvMapLum {
                    let _ = write!(
                        l,
                        "\n        t{i} = t{i} * clamp(xps.bump_lum[{i}].x * {src}.b + xps.bump_lum[{i}].y, 0.0, 1.0);"
                    );
                }
                l.push_str("\n    }");
                l
            }
            TexMode::DotProduct => {
                format!("dot{i} = dot({tc}.xyz, {mapped_src});\n    t{i} = vec4f(0.0);")
            }
            TexMode::DotSt => format!(
                "dot{i} = dot({tc}.xyz, {mapped_src});\n    t{i} = {};",
                sample2(&format!("vec2f(dot{}, dot{i})", i - 1))
            ),
            TexMode::DotZw => {
                g.warnings.push(format!(
                    "stage {i}: dot_zw depth replacement unsupported; depth unchanged"
                ));
                format!("dot{i} = dot({tc}.xyz, {mapped_src});\n    t{i} = vec4f(0.0);")
            }
            TexMode::DotRflctDiff => {
                // Stage 2 also needs stage 3's dot product for the normal.
                let src3 = source_texture(&c, 3, &mut g.warnings);
                let m3 = mapped(&src3, c.dot_mapping[3], &mut g.warnings, 3);
                format!(
                    "dot{i} = dot({tc}.xyz, {mapped_src});\n    t{i} = {};",
                    sample(&format!("vec3f(dot1, dot2, dot(i.t3.xyz, {m3}))"))
                )
            }
            TexMode::DotRflctSpec | TexMode::DotRflctSpecConst => {
                let eye = if mode == TexMode::DotRflctSpec {
                    "vec3f(i.t1.w, i.t2.w, i.t3.w)"
                } else {
                    "xps.eye.xyz"
                };
                format!(
                    "dot{i} = dot({tc}.xyz, {mapped_src});\n    {{\n        let n = vec3f(dot1, dot2, dot3);\n        let e = {eye};\n        let r = 2.0 * n * dot(n, e) / dot(n, n) - e;\n        t{i} = {};\n    }}",
                    reflect(i, sample("r"), "r")
                )
            }
            TexMode::DotStr3d | TexMode::DotStrCube => {
                format!(
                    "dot{i} = dot({tc}.xyz, {mapped_src});\n    t{i} = {};",
                    reflect(i, sample("vec3f(dot1, dot2, dot3)"), "vec3f(dot1, dot2, dot3)")
                )
            }
            TexMode::DependentAr => format!("t{i} = {};", sample2(&format!("{src}.ar"))),
            TexMode::DependentGb => format!("t{i} = {};", sample2(&format!("{src}.gb"))),
            TexMode::Brdf => {
                g.warnings
                    .push(format!("stage {i}: brdf unsupported; reads zero"));
                format!("t{i} = vec4f(0.0);")
            }
            TexMode::Reserved(n) => {
                g.warnings.push(format!(
                    "stage {i}: reserved texture mode {n:#x}; reads zero"
                ));
                format!("t{i} = vec4f(0.0);")
            }
        };
        if options.shadow[i].is_some()
            && !matches!(
                mode,
                TexMode::Project2d | TexMode::Project3d | TexMode::Cubemap
            )
            && textures[i].is_some()
        {
            g.warnings.push(format!(
                "stage {i}: shadow map sampled by {}; no comparison, sampled as colour",
                mode.name()
            ));
        }
        if !line.is_empty() {
            let _ = writeln!(s, "    {line}");
        }
        // The world's lightmap stage (the sun stage, the arm's, or the
        // marked plain fetch) is scaled by the frame's live multiplier,
        // `1 + xps.alpha_ref.z` (`native_render::options::lightmap_scale`):
        // z is 0 by default, so the factor is exactly 1.
        if mode == TexMode::Project2d
            && textures[i] == Some(TextureDim::D2)
            && options.shadow[i].is_none()
            && !layered[i]
            && (sun_stage == Some(i) || arm_stage == Some(i) || bicubic & (1 << i) != 0)
        {
            let _ = writeln!(s, "    t{i} = vec4f(t{i}.rgb * (1.0 + xps.alpha_ref.z), t{i}.a);");
        }
        if let Some(shine) = options.shine.filter(|k| k.reflection != 1000) {
            if super::ssr::is_reflection(mode, textures[i]) {
                let _ = writeln!(s, "    t{i} = vec4f(t{i}.rgb * {}, t{i}.a);", Shine::factor(shine.reflection));
            }
        }
        if options.alpha_kill[i] && textures[i].is_some() {
            let _ = writeln!(s, "    kill = kill || (t{i}.a == 0.0);");
            kills = true;
        }
    }

    // r0.a starts as texture 0's alpha.
    if c.texture_modes[0] == TexMode::None {
        s.push_str("    var r0 = vec4f(0.0, 0.0, 0.0, 1.0);\n");
    } else {
        s.push_str("    var r0 = vec4f(0.0, 0.0, 0.0, t0.a);\n");
    }
    s.push_str("    var r1 = vec4f(0.0);\n");

    if let Some(d) = arm.and_then(|a| a.dot)
        && usize::from(d.combiner) >= c.stages.len()
    {
        g.warnings.push(format!("lightmap arm: dot combiner {} is not a combiner stage", d.combiner));
    }
    for (n, st) in c.stages.iter().enumerate() {
        let _ = writeln!(s, "    // combiner stage {n}\n    {{");
        if c.mux_msb {
            s.push_str("        let mux = r0.a >= 0.5;\n");
        } else {
            s.push_str("        let mux = xps_mux_lsb(r0.a);\n");
        }
        let mut writes = String::new();
        for (alpha, portion) in [(false, &st.rgb), (true, &st.alpha)] {
            let p = if alpha { "al" } else { "rgb" };
            let t = ty(alpha);
            let [a, b, cc, d] = portion.inputs;
            let ea = g.input(&a, alpha, Some(n));
            let eb = g.input(&b, alpha, Some(n));
            let ec = g.input(&cc, alpha, Some(n));
            let ed = g.input(&d, alpha, Some(n));
            let o = &portion.output;
            if alpha && (o.ab_dot || o.cd_dot || o.ab_blue_to_alpha || o.cd_blue_to_alpha) {
                g.warnings.push(format!(
                    "stage {n}: RGB-only output flags on the alpha portion; ignored"
                ));
            }
            let ab = if o.ab_dot && !alpha {
                format!("vec3f(dot({ea}, {eb}))")
            } else {
                format!("{ea} * {eb}")
            };
            let cd = if o.cd_dot && !alpha {
                format!("vec3f(dot({ec}, {ed}))")
            } else {
                format!("{ec} * {ed}")
            };
            let _ = writeln!(s, "        let {p}_ab: {t} = {ab};");
            let _ = writeln!(s, "        let {p}_cd: {t} = {cd};");
            if o.mux {
                let _ = writeln!(s, "        let {p}_s: {t} = select({p}_ab, {p}_cd, mux);");
            } else {
                let _ = writeln!(s, "        let {p}_s: {t} = {p}_ab + {p}_cd;");
            }
            // The arm's dot of the bump with the lighting vector: 1 where
            // the bundle draws; or the bump's offset from the flat normal,
            // 0 there ([`LightmapArm::dot`]).
            let arm_dot = arm.and_then(|a| a.dot).filter(|d| alpha == d.offset && usize::from(d.combiner) == n);
            for (which, reg) in [("ab", o.ab), ("cd", o.cd), ("s", o.sum)] {
                let Some(dst) = g.dest(reg) else { continue };
                let mut val = format!(
                    "clamp({}, {t}(-1.0), {t}(1.0))",
                    out_map(&format!("{p}_{which}"), o.map)
                );
                let neutral = match arm_dot {
                    Some(d) if d.offset && which == "s" => Some("0.0"),
                    Some(d) if !d.offset && which == if d.cd { "cd" } else { "ab" } => Some("vec3f(1.0)"),
                    _ => None,
                };
                if let Some(neutral) = neutral {
                    // The analytic stage already turned its normal. Restore
                    // the combiner's own bump only for the page's share.
                    let active = if options.dynamic_branch {
                        format!("mix({neutral}, {val}, dl_detail)")
                    } else {
                        neutral.to_owned()
                    };
                    val = format!("select({val}, {active}, xps_lm.k.w > 0.5)");
                }
                if alpha {
                    let _ = writeln!(writes, "        {dst}.a = {val};");
                } else {
                    let _ = writeln!(writes, "        {dst} = vec4f({val}, {dst}.a);");
                    let bta = match which {
                        "ab" => o.ab_blue_to_alpha,
                        "cd" => o.cd_blue_to_alpha,
                        _ => false,
                    };
                    if bta {
                        let _ = writeln!(writes, "        {dst}.a = {dst}.b;");
                    }
                }
            }
        }
        s.push_str(&writes);
        s.push_str("    }\n");
    }

    if let Some(f) = &c.final_combiner {
        s.push_str("    // final combiner\n    var color: vec4f;\n    {\n");
        // Each operand is unsigned-mapped (clamped to [0, 1], inverted when
        // complemented) before the add: NV_register_combiners, and the
        // V1R0_SUM cases in nxdk_pgraph_tests (see docs/formats/shaders/shaders.md).
        let un = |reg: &str, invert: bool| {
            let x = format!("clamp({reg}.rgb, vec3f(0.0), vec3f(1.0))");
            if invert { format!("(1.0 - {x})") } else { x }
        };
        let v1 = un("v1", f.complement_v1);
        let r0 = un("r0", f.complement_r0);
        let sum = if f.clamp_sum {
            format!("clamp({v1} + {r0}, vec3f(0.0), vec3f(1.0))")
        } else {
            format!("{v1} + {r0}")
        };
        let _ = writeln!(s, "        let fc_sum = vec4f({sum}, 0.0);");
        let e = g.input(&f.e, false, None);
        let ff = g.input(&f.f, false, None);
        let prod = match options.shine {
            Some(k) if k.gloss != 1000 => format!(
                "pow(max({e} * {ff}, vec3f(0.0)), vec3f(mix(1.0, {:.3}, {SHINE_WEIGHT}))) * {}",
                f32::from(k.gloss) / 1000.0,
                Shine::factor(k.specular)
            ),
            Some(k) if k.specular != 1000 => format!("({e} * {ff}) * {}", Shine::factor(k.specular)),
            _ => format!("{e} * {ff}"),
        };
        let _ = writeln!(s, "        let fc_prod = vec4f({prod}, 0.0);");
        let a = g.input(&f.a, false, None);
        let b = g.input(&f.b, false, None);
        let cc = g.input(&f.c, false, None);
        let d = g.input(&f.d, false, None);
        let gg = g.input(&f.g, true, None);
        let _ = writeln!(
            s,
            "        let a = {a};\n        let b = {b};\n        let c = {cc};\n        let d = {d};"
        );
        let _ = writeln!(
            s,
            "        color = vec4f(clamp(a * b + (1.0 - a) * c + d, vec3f(0.0), vec3f(1.0)), clamp({gg}, 0.0, 1.0));"
        );
        s.push_str("    }\n");
    } else if default_final_uniform {
        let v1_gain = match options.shine {
            Some(k) if k.specular != 1000 => format!(" * {}", Shine::factor(k.specular)),
            _ => String::new(),
        };
        let _ = writeln!(s, "    let base = clamp(r0, vec4f(0.0), vec4f(1.0));\n    let specular = clamp(v1.rgb{v1_gain} + base.rgb, vec3f(0.0), vec3f(1.0));");
        s.push_str(r#"    let rgb = select(base.rgb, specular, xps.fog.w != 0.0);
    let fogged = clamp(fogr.a * rgb + (1.0 - fogr.a) * fogr.rgb, vec3f(0.0), vec3f(1.0));
    let color = vec4f(select(rgb, fogged, xps.fog.x != 0.0), base.a);
"#);
    } else {
        s.push_str("    let color = clamp(r0, vec4f(0.0), vec4f(1.0));\n");
    }

    match options.alpha_test {
        Some(AlphaFunc::Never) => {
            s.push_str("    kill = true;\n");
            kills = true;
        }
        Some(f) => {
            if let Some(op) = f.op() {
                kills = true;
                let _ = writeln!(
                    s,
                    "    kill = kill || !(round(color.a * 255.0) {op} xps.alpha_ref.x);"
                );
            }
        }
        None => {}
    }
    s.push_str("    return XpsResult(color, kill);\n}\n");

    if options.w_buffer {
        // position.w is 1/w interpolated linearly in screen space, so its
        // reciprocal is the perspective-correct w the NV2A stores
        // (xemu's z-perspective path in glsl/psh.c does the same). The
        // slope comes before any discard, in uniform control flow.
        //
        // `fs_count_depth` (COUNT_DEPTH_ENTRY) is the pixel-count pass's
        // fragment for this program: the same depth, and 1 per fragment.
        // Without it the count pass tests the rasterized z, which under
        // W-buffering is not what the draws stored.
        s.push_str(
            r#"
struct XpsOut {
    @location(0) color: vec4f,
    @builtin(frag_depth) depth: f32,
}

fn xps_w_depth(position: vec4f) -> f32 {
    let zw = 1.0 / position.w;
    let slope = max(abs(dpdx(zw)), abs(dpdy(zw)));
    let zc = clamp(zw + xps.depth.y + xps.depth.z * slope, xps.depth_range.x, xps.depth_range.y);
    let zq = select(zc, floor(zc), xps.depth.w != 0.0);
    return clamp(zq / xps.depth.x, 0.0, 1.0);
}

@fragment
fn fs_count_depth(@builtin(position) position: vec4f) -> XpsOut {
    return XpsOut(vec4f(1.0, 0.0, 0.0, 0.0), xps_w_depth(position));
}

@fragment
fn fs_main(v: XboxVaryings, @builtin(front_facing) front: bool) -> XpsOut {
    let depth = xps_w_depth(v.position);
"#,
        );
        if ssr_group {
            s.push_str("    xps_frag = v.position;\n");
        }
        s.push_str(
            r#"    SUN_FRAG
    let r = xps_program(XpsInputs(v.d0, v.d1, v.b0, v.b1, v.t0, v.t1, v.t2, v.t3, v.fog, front));
"#,
        );
    } else {
        s.push_str(
            r#"
@fragment
fn fs_main(v: XboxVaryings, @builtin(front_facing) front: bool) -> @location(0) vec4f {
"#,
        );
        if ssr_group {
            s.push_str("    xps_frag = v.position;\n");
        }
        s.push_str(
            r#"    SUN_FRAG
    let r = xps_program(XpsInputs(v.d0, v.d1, v.b0, v.b1, v.t0, v.t1, v.t2, v.t3, v.fog, front));
"#,
        );
    }
    if options.stipple {
        s.push_str(
            r#"    // Invert floor(guest_edge * host / guest + 0.5) exactly. A host
    // pixel whose centre falls on a guest edge belongs to the lower cell.
    let guest = xps.stipple_scale & vec2u(65535u);
    let host = xps.stipple_scale >> vec2u(16u);
    let cell = ((2u * vec2u(v.position.xy) + vec2u(1u)) * guest - vec2u(1u)) / (2u * host);
    let xy = cell & vec2u(31u);
    let y = 31u - xy.y;
    let row = xps.stipple[y / 4u][y % 4u];
    if ((row & (1u << (xy.x ^ 7u))) == 0u) { discard; }
"#,
        );
    }
    // A `discard` the program can never take still changes how Apple GPUs
    // shade the draw's edges when it shares a render pass with earlier
    // draws (docs/platform/gfx/graphics.md, "Merged passes"), so none is emitted.
    if kills {
        s.push_str("    if (r.kill) { discard; }\n");
    }
    let mut colour = if options.sky_fade {
        s.push_str("    let faded = vec4f(r.color.rgb, r.color.a * xps_sky_fade(v.position.xy));\n");
        "faded"
    } else {
        "r.color"
    };
    if options.debug_grey {
        let _ = writeln!(s, "    let grey = vec4f(vec3f({DEBUG_GREY}), {colour}.a);");
        colour = "grey";
    }
    if options.w_buffer {
        let _ = writeln!(s, "    return XpsOut({colour}, depth);\n}}");
    } else {
        let _ = writeln!(s, "    return {colour};\n}}");
    }
    if options.sky_fade {
        s.push_str(SKY_FADE_WGSL);
    }
    let mut warnings = g.warnings;
    warnings.dedup();
    // The fragment's position, for the sun lookup.
    let frag = if (sun_frag || fresnel.is_some()) && !ssr_group { "    xps_frag = v.position;\n" } else { "" };
    let body = s.replace(
        "    SUN_FRAG\n",
        &format!("{frag}{}", if world_normal { "    xps_n = v.n;\n" } else { "" }),
    );
    PixelShader {
        body,
        textures,
        flat_shading: options.flat_shading,
        world_normal,
        discards: kills || options.stipple,
        ssr: ssr_group,
        warnings,
    }
}

#[cfg(test)]
mod tests {
    /// A cluster with a probe grid never draws under half its own ambient:
    /// the stage takes the larger of the probe terms and the floor share.
    #[test]
    fn the_probe_volume_keeps_a_floor_under_the_clusters_ambient() {
        assert!(super::DYNAMIC_LIGHT_WGSL.contains("const XPS_GI_FLOOR: f32 = 0.5;"));
        assert!(super::DYNAMIC_LIGHT_WGSL.contains("e = max(probed, e * XPS_GI_FLOOR);"));
    }

    #[test]
    fn fitted_live_keys_take_visibility_once_and_native_keys_keep_their_boost() {
        for strength in [0.0, 0.4, 1.35] {
            assert_eq!(sun_receive_factor(-0.75, 1.0, 1.0, strength), 1.0);
            assert_eq!(sun_receive_factor(-0.75, 1.0, 0.0, strength), 0.25);
            assert_eq!(sun_receive_factor(-0.75, 1.0, 0.5, strength), 0.625);
            assert_eq!(sun_receive_factor(-0.75, 0.0, 0.0, strength), 1.0);
            assert_eq!(sun_receive_factor(-0.0, 1.0, 0.0, strength), 1.0);
            assert_eq!(sun_receive_factor(0.75, 1.0, 1.0, strength), 0.25 + 0.75 * strength);
        }
    }

    /// An object in shade under Dynamic keeps its ambient. The diffuse is
    /// `A + D * g` (`g` the face's turn to the sun); the receiver leaves
    /// `A + D * g * lit`, whatever the face: a back face (g 0) is not
    /// dimmed by a share that is not on it, a face in shade drops to the
    /// ambient, and in the sun it is retail's colour.
    #[test]
    fn a_receiver_in_shade_keeps_its_ambient() {
        let (a, d) = (0.2_f32, 0.8_f32);
        let share = d / (a + d);
        for g in [0.0_f32, 0.3, 1.0] {
            let diffuse = a + d * g;
            let shade = diffuse * sun_receive_factor(share, g, 0.0, 1.0);
            assert!((shade - a).abs() < 1e-5, "g {g}: in shade {shade} is the ambient {a}");
            let sun = diffuse * sun_receive_factor(share, g, 1.0, 1.0);
            assert!((sun - diffuse).abs() < 1e-5, "g {g}: in the sun {sun} is retail's {diffuse}");
        }
        // The share alone dimmed a back face's ambient to a fifth.
        assert!(a * (1.0 - share) < 0.3 * a);
        assert_eq!(sun_receive_factor(share, 0.0, 0.0, 1.0), 1.0, "a face the sun does not reach takes no shadow");
        assert_eq!(sun_receive_factor(0.0, 1.0, 0.0, 1.0), 1.0);
    }

    use super::*;

    /// The sky fade's rows rebuild the view's ray through a window pixel:
    /// a camera level along +x with a 90 degree view (rows over world
    /// points, z up) sees the horizon at the window's middle row and 45
    /// degrees up at its top. Under a 15 to 30 degree band the middle keeps
    /// the painted layer, the top drops it; a host target twice the guest's
    /// reads the same.
    #[test]
    fn the_sky_fade_rows_rebuild_the_views_rays() {
        let clip = [[0.0, -1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [1.0, 0.0, 0.0, -1.0], [1.0, 0.0, 0.0, 0.0]];
        let band = [15f32.to_radians().sin(), 30f32.to_radians().sin()];
        let (w, h) = (640.0f32, 480.0f32);
        let fade = |m: [[f32; 4]; 4], xy: [f32; 2]| {
            let n = [xy[0] * m[3][0] + m[3][1], xy[1] * m[3][2] + m[3][3]];
            let d: [f32; 3] = std::array::from_fn(|k| m[0][k] * n[0] + m[1][k] * n[1] + m[2][k]);
            let up = d[2] / (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            let t = ((up - m[0][3]) / (m[1][3] - m[0][3])).clamp(0.0, 1.0);
            (up, 1.0 - t * t * (3.0 - 2.0 * t))
        };
        for host in [(640u32, 480u32), (1280, 960)] {
            let k = host.0 as f32 / w;
            let m = sky_fade_rows(&clip, [w / 2.0, -h / 2.0], [w / 2.0, h / 2.0], (640, 480), host, band).unwrap();
            let (up, kept) = fade(m, [k * w / 2.0, k * h / 2.0]);
            assert!(up.abs() < 1e-5 && kept == 1.0, "the horizon: {up} {kept}");
            let (up, kept) = fade(m, [k * w / 2.0, 0.0]);
            assert!((up - 0.5f32.sqrt()).abs() < 1e-4 && kept == 0.0, "45 degrees up: {up} {kept}");
            let (up, _) = fade(m, [k * w / 2.0, k * h]);
            assert!(up < -0.7, "45 degrees down: {up}");
        }
        assert!(sky_fade_rows(&[[0.0; 4]; 4], [1.0, 1.0], [0.0, 0.0], (1, 1), (1, 1), band).is_none(), "rows that do not invert");
        assert!(sky_fade_rows(&clip[..2], [1.0, 1.0], [0.0, 0.0], (1, 1), (1, 1), band).is_none(), "too few rows");
    }

    #[test]
    fn uniform_fog_and_specular_apply_only_to_an_implicit_final_combiner() {
        let options = PixelOptions::default();
        let implicit = PixelShaderDef::default();
        let guest = translate(&implicit, &options);
        let native = translate_with_default_final_uniform(&implicit, &options);
        assert!(guest.warnings.is_empty());
        assert!(native.warnings.is_empty());
        assert!(native.body.contains("xps.fog.w != 0.0"));
        assert!(native.body.contains("vec4f(select(rgb, fogged, xps.fog.x != 0.0), base.a)"));

        let explicit = implicit.with_default_final_combiner(true, true);
        assert_eq!(
            translate_with_default_final_uniform(&explicit, &options).body,
            translate(&explicit, &options).body
        );
    }

    #[test]
    fn a_shine_scales_the_specular_term_by_the_frames_weight_and_none_is_retails_program() {
        let plain = PixelOptions::default();
        let shine = |specular, gloss, reflection| PixelOptions { shine: Some(Shine { specular, gloss, reflection }), ..plain };
        let implicit = PixelShaderDef::default();
        let retail = translate_with_default_final_uniform(&implicit, &plain).body;
        assert!(!retail.contains("tex_scale[0].z"), "no shine, no read of the weight lane");
        let lit = translate_with_default_final_uniform(&implicit, &shine(1500, 1000, 1000)).body;
        assert!(lit.contains("v1.rgb * mix(1.0, 1.500, (1.0 - xps.tex_scale[0].z))"), "{lit}");
        let neutral = translate_with_default_final_uniform(&implicit, &shine(1000, 1000, 1000)).body;
        assert_eq!(neutral, retail, "a neutral shine is retail's program");

        let explicit = implicit.with_default_final_combiner(true, true);
        let retail = translate(&explicit, &plain).body;
        let lit = translate(&explicit, &shine(1500, 1000, 1000)).body;
        assert!(lit.contains("let fc_prod = vec4f(("), "{lit}");
        assert!(lit.contains("mix(1.0, 1.500,"));
        let glossy = translate(&explicit, &shine(1500, 1200, 1000)).body;
        assert!(glossy.contains("pow(max("), "{glossy}");
        assert!(glossy.contains("mix(1.0, 1.200,"));
        assert_ne!(lit, retail);
        assert_eq!(translate(&explicit, &shine(1000, 1000, 1000)).body, retail);
    }

    #[test]
    fn shine_is_left_out_of_a_persisted_key_until_set() {
        let none = serde_json::to_string(&PixelOptions::default()).unwrap();
        assert!(!none.contains("shine"));
        let some = serde_json::to_string(&PixelOptions { shine: Some(Shine { specular: 1500, gloss: 1000, reflection: 1300 }), ..Default::default() }).unwrap();
        assert!(some.contains("shine"));
        assert!(Shine { specular: 1000, gloss: 1000, reflection: 1000 }.is_neutral());
    }
}
