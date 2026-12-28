//! The 3D viewport: the structure BSP and the placement markers, drawn with
//! wgpu into the viewport's own colour and depth textures, which the UI
//! (Dear ImGui) then shows as an image.
//!
//! Rendering offscreen (instead of inside the UI's render pass) keeps the
//! viewport independent of the shell's surface: the UI pass may have no
//! depth buffer and any MSAA count, and a pipeline must match both. No UI
//! toolkit is used here; `h2studio` registers [`Viewport::ui_view`]
//! with `dear-imgui-wgpu`.
use crate::geometry::{Camera, Marker, Tri, Vec3, block_color, marker_triangles_styled};
use crate::layers::{LayerId, Layers};
pub use crate::marker_view::Vertex;
use crate::scene::{Atmosphere, Blend, Scene, SceneVertex, sun_tint};
pub use crate::scene::{LIGHTMAP_FILL, LIGHTMAP_SCALE};
use map::TagId;
/// The section a native world draws for a cluster or a placement
/// ([`Viewport::set_native_section`]).
pub use native_render::world::Owner as SectionOwner;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::sync::{Arc, Mutex};
use wgpu::util::DeviceExt;

/// The map's native worlds, shared with a host that draws them as a stage
/// of a frame it owns ([`Viewport::native_worlds`]).
pub type SharedWorlds = Arc<Mutex<Vec<crate::native_view::NativeWorld>>>;
/// The placed objects' native models, shared the same way.
pub type SharedObjects = Arc<Mutex<Option<crate::native_view::NativeObjects>>>;

/// The shared state's guard; a stage that panicked left it usable.
pub fn lock<T>(shared: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

/// A picture another renderer drew for this viewport, on the same device:
/// the game's frame graph through `level-frame` (docs/apps/studio/editor-scenario.md,
/// "One World"). [`Viewport::render_over`] copies it, GPU to GPU, into its
/// own colour and depth before the glyphs, overlays and edge smoothing.
pub struct HostedBase<'a> {
    /// `Rgba8Unorm`, gamma-space colour, the viewport's size.
    pub colour: &'a wgpu::Texture,
    /// The depth the level wrote, in [`DEPTH_FORMAT`] and the world's depth rule.
    pub depth: &'a wgpu::Texture,
    pub size: [u32; 2],
}

/// The gameplay annotations' batch classes (docs/apps/studio/view-gameplay-objects.md).
mod day_light;
mod gameplay_batches;

pub use day_light::{AMBIENT_SHARE, DayLight, SUN_SHARE, live as day_live, ratio as day_ratio};

pub const COLOR_FORMAT: wgpu::TextureFormat = Shading::Linear.target_format();
/// [`COLOR_FORMAT`] without the sRGB decode: [`Viewport::ui_view`], and
/// the view the native passes draw through ([`Shading::Gamma`]).
pub const UI_FORMAT: wgpu::TextureFormat = Shading::Gamma.target_format();

/// The anisotropy clamp of the viewport's world samplers: the most wgpu
/// takes, so a floor seen at a grazing angle keeps its detail.
pub const SCENE_ANISOTROPY: u16 = 16;

/// The viewport's world sampler: linear magnification, minification and
/// mips (wgpu needs all three linear for anisotropy), `address` on both
/// axes, [`SCENE_ANISOTROPY`].
pub fn scene_sampler(label: &str, address: wgpu::AddressMode) -> wgpu::SamplerDescriptor<'_> {
    wgpu::SamplerDescriptor {
        label: Some(label),
        address_mode_u: address,
        address_mode_v: address,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        anisotropy_clamp: SCENE_ANISOTROPY,
        ..Default::default()
    }
}

/// A linear channel value as its sRGB encoding (for colours written
/// through the plain view, [`Shading::Gamma`]).
pub fn encode_srgb(c: f64) -> f64 {
    let c = c.clamp(0.0, 1.0);
    if c >= 1.0 {
        // The curve's end in f64 rounds a hair under 1.
        return 1.0;
    }
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// The colour space a pass of the viewport shades in, which decides the
/// formats it samples and writes through. Both write the one colour
/// texture, through its sRGB view or its plain one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shading {
    /// The editor's own shaders (the sky, the scene's models, glyphs and
    /// overlays): pictures uploaded sRGB and sampled as linear light,
    /// written through the target's sRGB view, which encodes them.
    Linear,
    /// The native renderer's passes (the level and the placed models): the
    /// game's combiners in gamma space on the bytes as stored (Xbox D3D
    /// has no sRGB; `native_render` uploads `Rgba8Unorm` and `BC*Unorm`,
    /// and the game presents through a plain surface,
    /// `gfx::presenter`). Written through the plain view, as they are:
    /// through the sRGB view they were encoded a second time and every
    /// colour came out pale.
    Gamma,
}

impl Shading {
    /// The format of the colour target view the pass writes.
    pub const fn target_format(self) -> wgpu::TextureFormat {
        match self {
            Self::Linear => wgpu::TextureFormat::Rgba8UnormSrgb,
            Self::Gamma => wgpu::TextureFormat::Rgba8Unorm,
        }
    }

    /// The format a picture the pass samples is uploaded as.
    pub const fn texture_format(self) -> wgpu::TextureFormat {
        self.target_format()
    }
}
pub const DEPTH_FORMAT: wgpu::TextureFormat = native_render::frame_graph::targets::DEPTH_FORMAT;
/// Background colour (linear): Studio's `theme::VIEWPORT_BG`, sRGB
/// 31, 29, 28.
pub const CLEAR: [f64; 3] = [0.0137, 0.0123, 0.0116];
const BACKGROUND: wgpu::Color = wgpu::Color { r: CLEAR[0], g: CLEAR[1], b: CLEAR[2], a: 1.0 };

/// What draws over the level and under the marks ([`Viewport::render_worn`]):
/// on the picture as [`UI_FORMAT`], which holds display levels, and its depth.
pub type Wear<'a> = &'a mut dyn FnMut(&mut wgpu::CommandEncoder, &wgpu::TextureView, &wgpu::TextureView);

/// What the target holds as the viewport's own passes begin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Under {
    Nothing,
    /// The game renderer's frame.
    Frame,
    /// The level's own shape, and all that lies over it.
    Level,
}

/// `light` as the level's shader adds it: `part` of what a lit surface has.
fn share(light: [f32; 3], part: f32) -> [f32; 4] {
    [light[0] * part, light[1] * part, light[2] * part, 0.0]
}

/// One placed copy of a mesh: model-space axes scaled, the translation,
/// and a tint (rgb multiplies; alpha mixes in the selection highlight).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Instance {
    pub x: [f32; 4],
    pub y: [f32; 4],
    pub z: [f32; 4],
    pub t: [f32; 4],
    pub tint: [f32; 4],
}

impl Instance {
    pub const IDENTITY: Self = Self {
        x: [1.0, 0.0, 0.0, 0.0],
        y: [0.0, 1.0, 0.0, 0.0],
        z: [0.0, 0.0, 1.0, 0.0],
        t: [0.0, 0.0, 0.0, 1.0],
        tint: [1.0, 1.0, 1.0, 0.0],
    };

    /// A placement's transform, highlighted when selected.
    pub fn of(m: &Marker, selected: bool) -> Self {
        Self::at(m.position, m.axes, m.scale, selected)
    }

    pub fn at(position: Vec3, axes: [Vec3; 3], s: f32, selected: bool) -> Self {
        let [f, l, u] = axes;
        let col = |v: Vec3| [v[0] * s, v[1] * s, v[2] * s, 0.0];
        Self {
            x: col(f),
            y: col(l),
            z: col(u),
            t: [position[0], position[1], position[2], 1.0],
            tint: if selected {
                [1.0, 1.0, 1.0, 0.45]
            } else {
                [1.0, 1.0, 1.0, 0.0]
            },
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    view_proj: [[f32; 4]; 4],
    eye: [f32; 4],
    /// The camera's right, up and forward axes, and (tan of half the
    /// vertical field of view, aspect, 0, 0): the sky's view rays.
    right: [f32; 4],
    up: [f32; 4],
    forward: [f32; 4],
    lens: [f32; 4],
    /// The map's sun ([`AtmosphereUniforms`]); the sky shader and the
    /// glyph shader read only the fields before it.
    sun: [f32; 4],
    sun_color: [f32; 4],
    fog_color: [f32; 4],
    fog_range: [f32; 4],
    /// The backdrop's colour around the level ([`backdrop`]): linear rgb,
    /// w 1 when set. Read by the backdrop shader only.
    backdrop: [f32; 4],
    /// The light the level is shown in ([`DayLight`]): toward the lamp, w 1
    /// when there is one, the lamp's and the sky's shares of a lit surface.
    lamp: [f32; 4],
    lamp_light: [f32; 4],
    around: [f32; 4],
}

/// The backdrop's colour around the level: the map's fog colour (linear)
/// while it has fog and the Fog layer shows, so the picture around the
/// level is the map's air, not the editor's near-black; else none (w 0).
pub(crate) fn backdrop(atmosphere: &AtmosphereUniforms, fog_shown: bool) -> [f32; 4] {
    if fog_shown && atmosphere.fog_range[2] > 0.5 {
        let c = atmosphere.fog_color;
        [c[0], c[1], c[2], 1.0]
    } else {
        [0.0; 4]
    }
}

/// The scene shader's sun and fog words for an [`Atmosphere`]: the sun's
/// direction (w 1 when the map has one) and hue ([`sun_tint`]), the fog's
/// colour in linear light with its density, and its start, opaque
/// distance and whether there is one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AtmosphereUniforms {
    pub sun: [f32; 4],
    pub sun_color: [f32; 4],
    pub fog_color: [f32; 4],
    pub fog_range: [f32; 4],
    /// The view's fog block the sky gives (`ViewFog::of_sky` of its
    /// `fog_a` and `fog_b`): the native world's translated passes take
    /// their fog ramps `c[12..17]` from it
    /// ([`crate::native_view::NativeWorld::set_view_fog`]).
    pub view_fog: native_render::program::ViewFog,
    /// What the sky gives the screen fog pass (its `fog_a`, `fog_b` and
    /// tint, [`Viewport::render`]); `None` with no sky.
    pub screen_sky: Option<scene_extract::fog_screen::SkyScreen>,
}

impl AtmosphereUniforms {
    /// No sun of the map's and no fog: the editor's own sun, white.
    pub const NONE: Self = Self {
        sun: [0.0, 0.0, 1.0, 0.0],
        sun_color: [1.0, 1.0, 1.0, 0.0],
        fog_color: [0.0; 4],
        fog_range: [0.0; 4],
        view_fog: native_render::program::ViewFog::NONE,
        screen_sky: None,
    };

    pub fn of(a: &Atmosphere) -> Self {
        let mut out = Self::NONE;
        if let Some(sun) = &a.sun {
            let d = sun.direction;
            out.sun = [d[0], d[1], d[2], 1.0];
            let t = sun_tint(sun.color);
            out.sun_color = [t[0], t[1], t[2], 0.0];
        }
        if let Some(f) = &a.fog {
            let lin = f.color.map(|c| c.max(0.0).powf(2.2));
            out.fog_color = [lin[0], lin[1], lin[2], f.density];
            out.fog_range = [f.start, f.opaque, 1.0, 0.0];
        }
        let sky = |f: Option<crate::scene::Fog>| {
            f.map(|f| native_render::program::SkyFog {
                colour: f.color,
                density: f.density,
                start: f.start,
                opaque: f.opaque,
            })
        };
        out.view_fog = native_render::program::ViewFog::of_sky(sky(a.sky_fog[0]), sky(a.sky_fog[1]));
        out.screen_sky = a.sky.is_some().then(|| scene_extract::fog_screen::SkyScreen {
            fog_a: sky(a.sky_fog[0]),
            fog_b: sky(a.sky_fog[1]),
            tint: a.sky_tint.map(|[r, g, b, scalar]| scene_extract::fog_screen::SkyTint { colour: [r, g, b], scalar }),
        });
        out
    }
}

const SHADER: &str = r#"
struct U {
    view_proj: mat4x4<f32>, eye: vec4<f32>,
    right: vec4<f32>, up: vec4<f32>, forward: vec4<f32>, lens: vec4<f32>,
    sun: vec4<f32>, sun_color: vec4<f32>, fog_color: vec4<f32>, fog_range: vec4<f32>,
    backdrop: vec4<f32>,
    // Toward the lamp (w 1 with one), its light, and the light all round.
    lamp: vec4<f32>, lamp_light: vec4<f32>, around: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: U;
// The depth the native world pass writes (native_view::DEPTH_RULE): view
// depth over the far plane floored to D24's step (the W-buffer's, as the
// translated base look stores it), so this pass's depth test agrees with
// the level's. lens.z is 1 / far, and lens.w 1 to write it (the sky's own
// pass keeps the rasterised depth).
// Interpolate vertex clip.w as a varying to get perspective-correct depth.
// The DX12 backend exposes a different fragment position.w (wgpu #4963).
const D24: f32 = 16777215.0;
struct O { @location(0) c: vec4<f32>, @builtin(frag_depth) d: f32 };
struct V {
    @builtin(position) clip: vec4<f32>,
    @location(0) n: vec3<f32>,
    @location(1) c: vec4<f32>,
    @location(2) at: vec3<f32>,
    @location(3) view_depth: f32,
};
fn depth_out(v: V) -> f32 {
    if (u.lens.w < 0.5) { return v.clip.z; }
    return clamp(floor(v.view_depth * (D24 * u.lens.z)) / D24, 0.0, 1.0);
}
@vertex fn vs(@location(0) p: vec3<f32>, @location(1) n: vec3<f32>, @location(2) c: vec4<f32>, @location(3) center: vec3<f32>) -> V {
    var o: V;
    let s = max(1.0, length(center - u.eye.xyz) / GLYPH_DISTANCE);
    o.at = center + (p - center) * s;
    o.clip = u.view_proj * vec4<f32>(o.at, 1.0);
    o.view_depth = o.clip.w;
    o.n = n;
    o.c = c;
    return o;
}
// Glyph, overlay and grey-world colours are display (sRGB-encoded)
// values, as the UI's legend shows them (the studio's theme); the target's
// sRGB view encodes linear light, so they are decoded first.
fn decoded(c: vec3<f32>) -> vec3<f32> {
    let x = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    return select(pow((x + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4)), x / 12.92, x <= vec3<f32>(0.04045));
}
fn shaded(v: V) -> vec3<f32> {
    let l = normalize(vec3<f32>(0.4, 0.3, 0.85));
    let d = abs(dot(normalize(v.n), l));
    return decoded(v.c.rgb * (0.3 + 0.7 * d));
}
@fragment fn fs(v: V) -> O {
    return O(vec4<f32>(shaded(v), 1.0), depth_out(v));
}
// The level and its ground, in the light they are shown in when there is one.
@fragment fn fs_level(v: V) -> O {
    if (u.lamp.w < 0.5) { return O(vec4<f32>(shaded(v), 1.0), depth_out(v)); }
    // Of the two sides of a face, the one that is seen.
    let n = normalize(v.n);
    let facing = select(-n, n, dot(n, u.eye.xyz - v.at) >= 0.0);
    let lit = u.around.rgb + u.lamp_light.rgb * max(dot(facing, u.lamp.xyz), 0.0);
    return O(vec4<f32>(clamp(decoded(v.c.rgb) * lit, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0), depth_out(v));
}
// That light on what the frame under the level shows of the same surface,
// halved: its pass doubles it. The surface was drawn by another pipeline, so
// it is taken a hair nearer, and written there: a second face in the same
// place is not lit twice.
@fragment fn fs_based(v: V) -> O {
    let n = normalize(v.n);
    let facing = select(-n, n, dot(n, u.eye.xyz - v.at) >= 0.0);
    let lit = u.around.rgb + u.lamp_light.rgb * max(dot(facing, u.lamp.xyz), 0.0);
    let bias = (0.002 + 0.00002 * v.view_depth) * u.lens.z;
    return O(vec4<f32>(clamp(lit * 0.5, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0), max(0.0, depth_out(v) - bias));
}
@fragment fn fs_overlay(v: V) -> O {
    return O(vec4<f32>(decoded(v.c.rgb), v.c.a), depth_out(v));
}
@fragment fn fs_blockout_edge(v: V) -> O {
    // A one-pixel line and its adjoining faces can cover different points
    // in the same pixel. Nudge the guide forward in view depth so it draws
    // continuously along the join.
    let bias = 0.06 * u.lens.z;
    return O(vec4<f32>(decoded(v.c.rgb), v.c.a), max(0.0, depth_out(v) - bias));
}
@fragment fn fs_overlay_hidden(v: V) -> O {
    return O(vec4<f32>(decoded(v.c.rgb), v.c.a * 0.25), depth_out(v));
}
"#;

/// Textured meshes: placed per instance, lit by their lightmap page or by
/// the map's sun, fogged by the map's fog, blended as their shader says.
const SCENE_SHADER: &str = r#"
struct U {
    view_proj: mat4x4<f32>, eye: vec4<f32>,
    right: vec4<f32>, up: vec4<f32>, forward: vec4<f32>, lens: vec4<f32>,
    // xyz toward the map's sun, w 1 when the map has one.
    sun: vec4<f32>,
    // rgb the sun's hue (brightest channel 1).
    sun_color: vec4<f32>,
    // rgb the fog colour (linear), a its density.
    fog_color: vec4<f32>,
    // start, opaque distance, 1 when there is fog.
    fog_range: vec4<f32>,
};
struct P {
    lift: f32, lit: f32, details: f32, textured: f32,
    base_scale: vec2<f32>, detail0_scale: vec2<f32>, detail1_scale: vec2<f32>,
    emissive: f32, masked: f32, mask_scale: vec2<f32>, pad: vec2<f32>,
};
@group(0) @binding(0) var<uniform> u: U;
// The depth the native world pass writes (native_view::DEPTH_RULE): view
// depth over the far plane floored to D24's step (the W-buffer's, as the
// translated base look stores it), so this pass's depth test agrees with
// the level's. As in the untextured shader, view depth is an interpolated
// varying. lens.z is 1 / far, and lens.w 1 to write it (the sky's own pass
// keeps the rasterised depth).
const D24: f32 = 16777215.0;
struct O { @location(0) c: vec4<f32>, @builtin(frag_depth) d: f32 };
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;
@group(1) @binding(2) var lm: texture_2d<f32>;
@group(1) @binding(3) var<uniform> p: P;
@group(1) @binding(4) var detail0: texture_2d<f32>;
@group(1) @binding(5) var detail1: texture_2d<f32>;
@group(1) @binding(6) var detail_samp: sampler;
@group(1) @binding(7) var mask_map: texture_2d<f32>;
struct V {
    @builtin(position) clip: vec4<f32>,
    @location(0) n: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) tint: vec4<f32>,
    @location(3) luv: vec2<f32>,
    @location(4) world: vec3<f32>,
    @location(5) view_depth: f32,
};
fn depth_out(v: V) -> f32 {
    if (u.lens.w < 0.5) { return v.clip.z; }
    return clamp(floor(v.view_depth * (D24 * u.lens.z)) / D24, 0.0, 1.0);
}
@vertex fn vs(
    @location(0) pos: vec3<f32>, @location(1) n: vec3<f32>, @location(2) uv: vec2<f32>,
    @location(8) luv: vec2<f32>,
    @location(3) x: vec4<f32>, @location(4) y: vec4<f32>, @location(5) z: vec4<f32>,
    @location(6) t: vec4<f32>, @location(7) tint: vec4<f32>,
) -> V {
    var o: V;
    let m = mat4x4<f32>(x, y, z, t);
    let world = m * vec4<f32>(pos, 1.0);
    o.clip = u.view_proj * world;
    o.view_depth = o.clip.w;
    o.n = (m * vec4<f32>(n, 0.0)).xyz;
    o.uv = uv;
    o.luv = luv;
    o.tint = tint;
    o.world = world.xyz;
    return o;
}
// Roll off highlights (snow, sand) instead of clipping them.
fn roll(lin: vec3<f32>) -> vec3<f32> {
    return lin / (vec3<f32>(1.0) + max(lin - vec3<f32>(0.7), vec3<f32>(0.0)));
}
// How much of the map's fog covers this point (0 without fog).
fn fog_amount(v: V) -> f32 {
    if (u.fog_range.z < 0.5) { return 0.0; }
    let d = length(v.world - u.eye.xyz);
    let t = clamp((d - u.fog_range.x) / max(u.fog_range.y - u.fog_range.x, 1.0), 0.0, 1.0);
    return u.fog_color.a * t;
}
fn fogged(v: V, c: vec3<f32>) -> vec3<f32> {
    return mix(c, u.fog_color.rgb, fog_amount(v));
}
fn lit(v: V, albedo: vec3<f32>) -> vec3<f32> {
    if (p.emissive > 0.5) {
        // Self-illuminated: the picture is its own light.
        return mix(albedo, vec3<f32>(1.0, 0.78, 0.25), v.tint.a);
    }
    var light: vec3<f32>;
    if (p.lit > 0.5) {
        // The baked lightmap, as the game draws it: albedo × light × 2
        // in gamma space (LIGHTMAP_SCALE).
        // A faint fill light keeps the few truly unlit texels from
        // going pure black.
        light = textureSample(lm, samp, v.luv).rgb * LIGHTMAP_SCALE + vec3<f32>(LIGHTMAP_FILL);
    } else {
        // The map's sun (else one of the editor's) and the sky; dark base
        // maps are lifted (`p.lift`) because the game would draw them
        // under detail maps and light.
        let n = normalize(v.n + vec3<f32>(0.0, 0.0, 1e-5));
        var sun = normalize(vec3<f32>(0.45, 0.3, 0.84));
        if (u.sun.w > 0.5) { sun = u.sun.xyz; }
        let d = max(dot(n, sun), 0.0);
        let sky = 0.5 + 0.5 * n.z;
        light = (0.36 + 0.14 * sky + 0.5 * d * u.sun_color.rgb) * 1.4 * p.lift;
    }
    let c = roll(albedo * light * v.tint.rgb);
    return mix(c, vec3<f32>(1.0, 0.78, 0.25), v.tint.a);
}
// A detail map multiplied in doubled, as the game's `t0 * t1 x2` does in
// gamma space, on linear samples.
fn times_detail(c: vec3<f32>, d: vec3<f32>) -> vec3<f32> {
    let g = vec3<f32>(1.0 / 2.2);
    return c * pow(2.0 * pow(max(d, vec3<f32>(0.0)), g), vec3<f32>(2.2));
}
// The base map at its scale, times the batch's detail maps at theirs.
fn albedo(v: V) -> vec4<f32> {
    var c = textureSample(tex, samp, v.uv * p.base_scale);
    let d0 = textureSample(detail0, detail_samp, v.uv * p.detail0_scale).rgb;
    let d1 = textureSample(detail1, detail_samp, v.uv * p.detail1_scale).rgb;
    if (p.details > 0.5) { c = vec4<f32>(times_detail(c.rgb, d0), c.a); }
    if (p.details > 1.5) { c = vec4<f32>(times_detail(c.rgb, d1), c.a); }
    // A coverage mask multiplies colour and alpha (the cloud passes'
    // `t1 * t2`; in linear light the product is the gamma one's).
    let m = textureSample(mask_map, detail_samp, v.uv * p.mask_scale);
    if (p.masked > 0.5) { c = c * m; }
    return c;
}
@fragment fn fs_opaque(v: V) -> O {
    return O(vec4<f32>(fogged(v, lit(v, albedo(v).rgb)), 1.0), depth_out(v));
}
@fragment fn fs_mask(v: V) -> O {
    let c = albedo(v);
    if (c.a < 0.5) { discard; }
    return O(vec4<f32>(fogged(v, lit(v, c.rgb)), 1.0), depth_out(v));
}
// Water and see-through surfaces of unknown blend: a fixed opacity.
@fragment fn fs_translucent(v: V) -> O {
    let c = albedo(v);
    return O(vec4<f32>(fogged(v, c.rgb * (0.6 + 0.4 * v.tint.rgb)), 0.3), depth_out(v));
}
// Blended by the picture's alpha, lit as a solid surface is.
@fragment fn fs_alpha(v: V) -> O {
    let c = albedo(v);
    return O(vec4<f32>(fogged(v, lit(v, c.rgb)), c.a), depth_out(v));
}
// Added to what is behind it, unshaded (lights, shafts, glows); faded by
// the fog. Without a picture it adds nothing.
@fragment fn fs_additive(v: V) -> O {
    if (p.textured < 0.5) { discard; }
    let c = albedo(v).rgb * (1.0 - fog_amount(v));
    return O(vec4<f32>(c, 1.0), depth_out(v));
}
// Times what is behind it; the fog fades it to white (no change).
@fragment fn fs_multiply(v: V) -> O {
    if (p.textured < 0.5) { discard; }
    let c = mix(albedo(v).rgb, vec3<f32>(1.0), fog_amount(v));
    return O(vec4<f32>(c, 1.0), depth_out(v));
}
// Twice the picture times what is behind it, in gamma space as the game
// does: the blend doubles, the factor 2^1.2 makes the rest of 2^2.2 in
// linear light (mid-grey leaves the surface as it is). Fogged to neutral.
@fragment fn fs_double(v: V) -> O {
    if (p.textured < 0.5) { discard; }
    let c = min(albedo(v).rgb * DOUBLE_SCALE, vec3<f32>(1.0));
    return O(vec4<f32>(mix(c, vec3<f32>(0.5), fog_amount(v)), 1.0), depth_out(v));
}
// The sky: its base maps as they are, unlit (the sky is its own light).
@fragment fn fs_sky(v: V) -> O {
    return O(vec4<f32>(albedo(v).rgb, 1.0), depth_out(v));
}
@fragment fn fs_sky_mask(v: V) -> O {
    let c = albedo(v);
    if (c.a < 0.5) { discard; }
    return O(vec4<f32>(c.rgb, 1.0), depth_out(v));
}
@fragment fn fs_sky_blend(v: V) -> O {
    return O(albedo(v), depth_out(v));
}
// An added sky layer (blend one, one): black adds nothing.
@fragment fn fs_sky_add(v: V) -> O {
    return O(vec4<f32>(albedo(v).rgb, 0.0), depth_out(v));
}
"#;

/// What a [`Blend::Double`] surface's linear picture is scaled by before
/// the blend doubles it: `2^2.2 / 2`, so the product is the game's
/// doubled modulation in gamma space.
pub const DOUBLE_SCALE: f32 = 2.297;

/// BSP triangles as vertices, shaded by slope: floors light, walls darker.
pub fn world_vertices(tris: &[Tri]) -> Vec<Vertex> {
    let mut out = Vec::with_capacity(tris.len() * 3);
    for t in tris {
        let up = t.n[2].abs();
        let color = [0.35 + 0.25 * up, 0.37 + 0.25 * up, 0.4 + 0.2 * up];
        for p in t.p {
            out.push(Vertex {
                position: p,
                normal: t.n,
                color,
                alpha: 1.0,
                center: p,
            });
        }
    }
    out
}

/// Opacity of overlay faces. Their wire edges use full opacity.
pub const OVERLAY_ALPHA: f64 = 0.35;

/// Triangles in one flat colour, lit by slope, for the overlay (a
/// conversion's source drawn over the converted map).
pub fn overlay_vertices(tris: &[Tri], color: [f32; 3]) -> Vec<Vertex> {
    let mut out = world_vertices(tris);
    for v in &mut out {
        let shade = 0.6 + 0.4 * v.normal[2].abs();
        v.color = color.map(|c| c * shade);
        v.alpha = OVERLAY_ALPHA as f32;
    }
    out
}

/// Marker vertices; the selected marker is drawn white and larger.
pub fn marker_vertices(markers: &[Marker], selected: &[(crate::BlockKind, usize)]) -> Vec<Vertex> {
    glyph_vertices(markers, selected, |_| false)
}

/// Glyph vertices for the placements `modelled` says have no model, and
/// for the selection whatever it is (white and larger).
pub fn glyph_vertices(
    markers: &[Marker],
    selected: &[(crate::BlockKind, usize)],
    modelled: impl Fn(&Marker) -> bool,
) -> Vec<Vertex> {
    glyph_vertices_styled(markers, selected, modelled, |m| (block_color(m.block), None))
}

/// Build glyphs in their layer/team colours and with their authored flag types.
pub fn glyph_vertices_styled(
    markers: &[Marker],
    selected: &[(crate::BlockKind, usize)],
    modelled: impl Fn(&Marker) -> bool,
    style: impl Fn(&Marker) -> (Vec3, Option<i64>),
) -> Vec<Vertex> {
    let mut out = Vec::new();
    for m in markers {
        let is_sel = selected.contains(&(m.block, m.index));
        if !is_sel && modelled(m) {
            continue;
        }
        let (color, flag_type) = style(m);
        let mut m = *m;
        if is_sel {
            m.axes = m.axes.map(|a| crate::geometry::scale(a, 1.6));
        }
        let color = if is_sel { [1.0; 3] } else { color };
        for t in marker_triangles_styled(&m, flag_type) {
            let n = crate::geometry::normalize(crate::geometry::cross(
                crate::geometry::sub(t[1], t[0]),
                crate::geometry::sub(t[2], t[0]),
            ));
            for p in t {
                out.push(Vertex {
                    position: p,
                    normal: n,
                    color,
                    alpha: 1.0,
                    center: m.position,
                });
            }
        }
    }
    out
}

/// The tint of an object standing on a lightmapped floor whose light is
/// `light` ([`Scene::light_at`]): the floor's light over the unlit
/// shading's mean (about 1), kept between a twentieth and three, so the
/// object is as bright and as coloured as the floor it stands on.
pub fn object_light(light: [f32; 3]) -> [f32; 3] {
    light.map(|c| if c.is_finite() { c.clamp(0.05, 3.0) } else { 1.0 })
}

/// Each model's placements as instances, grouped by model: the instances
/// and, per model, its range in them.
pub fn placement_instances(
    scene: &Scene,
    markers: &[Marker],
    selected: &[(crate::BlockKind, usize)],
) -> (Vec<Instance>, Vec<(usize, Range<u32>)>) {
    marker_instances(scene, markers.iter(), selected)
}

fn marker_instances<'a>(
    scene: &Scene,
    markers: impl Iterator<Item = &'a Marker>,
    selected: &[(crate::BlockKind, usize)],
) -> (Vec<Instance>, Vec<(usize, Range<u32>)>) {
    let placed = markers
        .filter_map(|m| {
            let model = scene.model_of(m)?;
            let mut instance = Instance::of(m, selected.contains(&(m.block, m.index)));
            if let Some(light) = scene.light_at(m.position) {
                let t = object_light(light);
                instance.tint = [t[0], t[1], t[2], instance.tint[3]];
            }
            Some((model, instance))
        })
        .collect();
    grouped_instances(placed)
}

fn grouped_instances(
    mut placed: Vec<(usize, Instance)>,
) -> (Vec<Instance>, Vec<(usize, Range<u32>)>) {
    placed.sort_by_key(|(model, _)| *model);
    let mut ranges: Vec<(usize, Range<u32>)> = Vec::new();
    for (i, (model, _)) in placed.iter().enumerate() {
        let i = i as u32;
        match ranges.last_mut() {
            Some((m, r)) if m == model => r.end = i + 1,
            _ => ranges.push((*model, i..i + 1)),
        }
    }
    (placed.into_iter().map(|(_, i)| i).collect(), ranges)
}

struct Target {
    size: [u32; 2],
    color: wgpu::Texture,
    color_view: wgpu::TextureView,
    /// The same pixels viewed as plain `Rgba8Unorm` ([`UI_FORMAT`]):
    /// [`Viewport::ui_view`], and the native passes' target
    /// ([`Shading::Gamma`]).
    ui_view: wgpu::TextureView,
    depth: wgpu::Texture,
    depth_view: wgpu::TextureView,
}

/// A mesh on the GPU: one vertex and index buffer, drawn batch by batch.
struct GpuMesh {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    /// Index range, its textures and parameters, blend.
    batches: Vec<(Range<u32>, wgpu::BindGroup, Blend)>,
}

/// Per-batch shading parameters (`P` in the scene shader).
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct BatchParams {
    lift: f32,
    lit: f32,
    /// How many detail maps multiply the base map (0..=2).
    details: f32,
    /// 1 when the batch has its own picture.
    textured: f32,
    /// Texture-coordinate scales: the base map's, then each detail map's.
    base_scale: [f32; 2],
    detail_scales: [[f32; 2]; 2],
    /// 1 for a self-illuminated batch ([`crate::scene::Look::emissive`]).
    emissive: f32,
    /// 1 when a coverage mask multiplies the picture
    /// ([`crate::scene::Look::mask`]), sampled at `mask_scale`.
    masked: f32,
    mask_scale: [f32; 2],
    pad: [f32; 2],
}

/// A [`Scene`] uploaded: the world and the models, each batch bound to its
/// textures.
struct GpuScene {
    /// Whether the scene has a sky model (the game's renderer draws none
    /// in Studio: a named gap).
    sky: bool,
    models: Vec<Option<GpuMesh>>,
    /// Streamed definitions mapped to bare meshes. An absent model is
    /// cached too, so effect-only objects cost no repeated map reads.
    live_models: HashMap<TagId, Option<usize>>,
    live_instances: Option<wgpu::Buffer>,
    live_ranges: Vec<(usize, Range<u32>)>,
    instances: Option<wgpu::Buffer>,
    ranges: Vec<(usize, Range<u32>)>,
}

/// What uploading a mesh needs: the scene's texture views and lifts.
struct MeshContext<'a> {
    device: &'a wgpu::Device,
    layout: &'a wgpu::BindGroupLayout,
    sampler: &'a wgpu::Sampler,
    /// For textures whose shader clamps them ([`crate::scene::Scene::clamped`]).
    clamp_sampler: &'a wgpu::Sampler,
    clamped: &'a std::collections::HashSet<usize>,
    views: &'a [wgpu::TextureView],
    lifts: &'a [f32],
    grey: &'a wgpu::TextureView,
    white: &'a wgpu::TextureView,
}

impl MeshContext<'_> {
    fn bind(&self, b: &crate::scene::Batch) -> wgpu::BindGroup {
        let base = b.texture.and_then(|t| self.views.get(t));
        let lightmap = b.lightmap.and_then(|t| self.views.get(t));
        // Detail maps in order; a missing one ends the list.
        let details: Vec<(&wgpu::TextureView, [f32; 2])> = b
            .details
            .iter()
            .map_while(|d| d.and_then(|d| Some((self.views.get(d.texture)?, d.scale))))
            .collect();
        let detail = |k: usize| details.get(k).map_or(self.white, |d| d.0);
        let mask = b
            .mask
            .and_then(|m| Some((self.views.get(m.texture)?, m.scale)))
            .filter(|_| base.is_some());
        let params = BatchParams {
            lift: b
                .texture
                .and_then(|t| self.lifts.get(t).copied())
                .unwrap_or(1.0),
            lit: if lightmap.is_some() { 1.0 } else { 0.0 },
            details: if base.is_some() {
                details.len() as f32
            } else {
                0.0
            },
            textured: if base.is_some() { 1.0 } else { 0.0 },
            base_scale: b.scale,
            detail_scales: std::array::from_fn(|k| details.get(k).map_or([1.0; 2], |d| d.1)),
            emissive: if b.emissive { 1.0 } else { 0.0 },
            masked: if mask.is_some() { 1.0 } else { 0.0 },
            mask_scale: mask.map_or([1.0; 2], |m| m.1),
            pad: [0.0; 2],
        };
        let buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("scenario viewport batch"),
                contents: bytemuck::bytes_of(&params),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(base.unwrap_or(self.grey)),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(
                        if b.texture.is_some_and(|t| self.clamped.contains(&t)) {
                            self.clamp_sampler
                        } else {
                            self.sampler
                        },
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(lightmap.unwrap_or(self.white)),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(detail(0)),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(detail(1)),
                },
                // Detail maps always repeat, whatever the base map does.
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::Sampler(self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: wgpu::BindingResource::TextureView(mask.map_or(self.white, |m| m.0)),
                },
            ],
        })
    }

    fn mesh(&self, mesh: &crate::scene::Mesh) -> Option<GpuMesh> {
        let mut vertices: Vec<SceneVertex> = Vec::new();
        let mut indices: Vec<u32> = Vec::new();
        let mut batches = Vec::new();
        // Solid first, then cut-outs, then see-through in part order.
        for b in mesh.draw_sequence() {
            let base = vertices.len() as u32;
            let start = indices.len() as u32;
            vertices.extend_from_slice(&b.vertices);
            indices.extend(b.indices.iter().map(|i| i + base));
            batches.push((start..indices.len() as u32, self.bind(b), b.blend));
        }
        if indices.is_empty() {
            return None;
        }
        let buffer = |contents: &[u8], usage| {
            self.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("scenario viewport mesh"),
                    contents,
                    usage,
                })
        };
        Some(GpuMesh {
            vertices: buffer(bytemuck::cast_slice(&vertices), wgpu::BufferUsages::VERTEX),
            indices: buffer(bytemuck::cast_slice(&indices), wgpu::BufferUsages::INDEX),
            batches,
        })
    }
}

struct OverlayGeometry {
    triangles: Option<(wgpu::Buffer, u32)>,
    lines: Option<(wgpu::Buffer, u32)>,
}

struct OverlayPipelines {
    visible: wgpu::RenderPipeline,
    occluded: wgpu::RenderPipeline,
}

/// Offscreen renderer for the viewport.
pub struct Viewport {
    pipeline: wgpu::RenderPipeline,
    /// The level's shape and its ground, in the light of a [`DayLight`].
    level_pipeline: wgpu::RenderPipeline,
    /// That light over a frame's own surface.
    based_pipeline: wgpu::RenderPipeline,
    overlay_faces: OverlayPipelines,
    overlay_lines: OverlayPipelines,
    blockout_lines: wgpu::RenderPipeline,
    opaque: wgpu::RenderPipeline,
    mask: wgpu::RenderPipeline,
    translucent: wgpu::RenderPipeline,
    alpha: wgpu::RenderPipeline,
    additive: wgpu::RenderPipeline,
    multiply: wgpu::RenderPipeline,
    double: wgpu::RenderPipeline,
    /// The scene's sun and fog, written into the uniforms each frame.
    atmosphere: AtmosphereUniforms,
    texture_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    clamp_sampler: wgpu::Sampler,
    /// The texture of untextured batches and the lightmap of unlit ones
    /// (made with the first scene).
    grey: Option<(wgpu::TextureView, wgpu::TextureView)>,
    identity: wgpu::Buffer,
    uniforms: wgpu::Buffer,
    bind: wgpu::BindGroup,
    world: Option<(wgpu::Buffer, u32)>,
    /// What stands in place of the parts of the world that are edited
    /// ([`Self::set_edited`]).
    edited: Option<(wgpu::Buffer, u32)>,
    /// What the frame under the level shows, to be lit
    /// ([`Self::set_based_surface`]).
    based_surface: Option<(wgpu::Buffer, u32)>,
    /// The blocks of a ground sheet, each by its cell ([`Self::set_ground`]).
    ground: BTreeMap<[i32; 2], (wgpu::Buffer, u32)>,
    markers: Option<(wgpu::Buffer, u32)>,
    construction_grid: Option<(wgpu::Buffer, u32)>,
    overlays: BTreeMap<LayerId, OverlayGeometry>,
    /// The gameplay annotations in their three classes
    /// ([`Self::set_gameplay`]), drawn after the layer overlays.
    gameplay: gameplay_batches::GameplayBatches,
    /// The block-out's built structure drawn with real surfaces
    /// ([`Self::set_brushed`]), through the scene's batch pipelines.
    brushed: Option<GpuMesh>,
    layers: Layers,
    scene: Option<GpuScene>,
    /// Each BSP of the open map on the game's renderer
    /// ([`crate::native_view`]), shared with the host that draws them as
    /// stages of the game's frame ([`Self::native_shared`]).
    native: SharedWorlds,
    lighting: crate::native_view::Lighting,
    /// The placed objects' models on the game's model pass, shared with the
    /// host the same way. A placement with no model is not drawn.
    native_models: std::sync::Arc<crate::native_view::NativeModels>,
    native_objects: SharedObjects,
    /// The uploaded world's bounds (`Scene::world`), for the frame's cloud
    /// shadow map ([`Self::world_bounds`]).
    world_bounds: Option<[[f32; 3]; 2]>,
    /// The placements last uploaded and the selection among them, to place
    /// again when the models are uploaded again (another Lighting mode).
    native_placed: Vec<Marker>,
    native_selected: Vec<(crate::BlockKind, usize)>,
    edge_antialiasing: Option<native_render::smaa::Smaa>,
    target: Option<Target>,
    /// The time of day Studio previews ([`Self::set_day`]); `None`: the
    /// bake's own light. The game's frame draws it; the block-out's
    /// brushes are shaded by its sun.
    day: Option<DayLight>,
    /// The hills' retail strips' pass with the open map's hill look
    /// ([`Self::set_hill_look`]); none draws no strips, and the hills keep
    /// their plain look.
    hill: Option<native_render::markers_hill::HillPass>,
    /// The clock the strips scroll and animate by.
    hill_clock: timeline::host_clock::Instant,
    /// Whether the editor's glyphs, brushes and overlays are drawn
    /// ([`Self::set_overlays`]): Studio's edit view, not its render view.
    overlays_on: bool,
}

impl Viewport {
    /// The interactive editor smooths the composited 3D image before adding UI.
    pub fn antialiased(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let mut viewport = Self::new(device);
        viewport.edge_antialiasing = Some(native_render::smaa::Smaa::new(device, queue));
        viewport
    }

    pub fn new(device: &wgpu::Device) -> Self {
        let glyph = format!("{:.1}", crate::geometry::GLYPH_NATIVE_DISTANCE);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("scenario viewport"),
            source: wgpu::ShaderSource::Wgsl(SHADER.replace("GLYPH_DISTANCE", &glyph).into()),
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let depth = |write: bool| {
            Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(write),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            })
        };
        let attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x4, 3 => Float32x3];
        let solid = |fragment, blend| device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("scenario viewport"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attrs,
                })],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: depth(true),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(fragment),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: COLOR_FORMAT, blend, write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let (pipeline, level_pipeline) = (solid("fs", None), solid("fs_level", None));
        // Twice what it draws times what is there.
        let doubled = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Dst,
                dst_factor: wgpu::BlendFactor::Src,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let based_pipeline = solid("fs_based", Some(doubled));

        let overlay_pipeline = |topology, compare, fragment| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("scenario viewport overlay"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<Vertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &attrs,
                    })],
                },
                primitive: wgpu::PrimitiveState {
                    topology,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(compare),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: COLOR_FORMAT,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };

        let overlays = |topology| OverlayPipelines {
            visible: overlay_pipeline(topology, wgpu::CompareFunction::LessEqual, "fs_overlay"),
            occluded: overlay_pipeline(topology, wgpu::CompareFunction::Greater, "fs_overlay_hidden"),
        };

        // Textured meshes.
        let scene_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("scenario viewport scene"),
            source: wgpu::ShaderSource::Wgsl(
                SCENE_SHADER
                    .replace("LIGHTMAP_SCALE", &format!("{LIGHTMAP_SCALE:.3}"))
                    .replace("LIGHTMAP_FILL", &format!("{LIGHTMAP_FILL:.3}"))
                    .replace("DOUBLE_SCALE", &format!("{DOUBLE_SCALE:.3}"))
                    .into(),
            ),
        });
        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scenario viewport texture"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 7,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let scene_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&bgl), Some(&texture_layout)],
            immediate_size: 0,
        });
        let vertex_attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 8 => Float32x2];
        let instance_attrs = wgpu::vertex_attr_array![3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4];
        // Solid surfaces are one-sided as in the game (front faces wind
        // counter-clockwise: their normals agree with the vertex normals),
        // so the camera sees into a level through the backs of the walls
        // and cliffs around it. Cut-outs and see-through surfaces are
        // drawn from both sides.
        let scene_pipeline = |entry: &str, blend: Option<wgpu::BlendState>, write: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("scenario viewport scene"),
                layout: Some(&scene_layout),
                vertex: wgpu::VertexState {
                    module: &scene_module,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[
                        Some(wgpu::VertexBufferLayout {
                            array_stride: std::mem::size_of::<SceneVertex>() as u64,
                            step_mode: wgpu::VertexStepMode::Vertex,
                            attributes: &vertex_attrs,
                        }),
                        Some(wgpu::VertexBufferLayout {
                            array_stride: std::mem::size_of::<Instance>() as u64,
                            step_mode: wgpu::VertexStepMode::Instance,
                            attributes: &instance_attrs,
                        }),
                    ],
                },
                primitive: wgpu::PrimitiveState {
                    cull_mode: (entry == "fs_opaque").then_some(wgpu::Face::Back),
                    ..Default::default()
                },
                depth_stencil: depth(write),
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &scene_module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: COLOR_FORMAT,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let opaque = scene_pipeline("fs_opaque", None, true);
        let mask = scene_pipeline("fs_mask", None, true);
        let translucent = scene_pipeline(
            "fs_translucent",
            Some(wgpu::BlendState::ALPHA_BLENDING),
            false,
        );
        // The target's alpha is kept: the window shows the viewport's
        // texture as an image and would see through it.
        let keep_alpha = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Zero,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let colour = |src, dst| {
            Some(wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: src,
                    dst_factor: dst,
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: keep_alpha,
            })
        };
        use wgpu::BlendFactor as F;
        let alpha = scene_pipeline("fs_alpha", colour(F::SrcAlpha, F::OneMinusSrcAlpha), false);
        let additive = scene_pipeline("fs_additive", colour(F::One, F::One), false);
        let multiply = scene_pipeline("fs_multiply", colour(F::Dst, F::Zero), false);
        let double = scene_pipeline("fs_double", colour(F::Dst, F::Src), false);
        let sampler = device.create_sampler(&scene_sampler("scenario viewport", wgpu::AddressMode::Repeat));
        // The sky's horizon gradients are drawn clamped (their template
        // says so): repeated, their solid edge covers the whole dome.
        let clamp_sampler =
            device.create_sampler(&scene_sampler("scenario viewport clamped", wgpu::AddressMode::ClampToEdge));

        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: std::mem::size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniforms.as_entire_binding(),
            }],
        });
        let identity = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("scenario viewport identity"),
            contents: bytemuck::bytes_of(&Instance::IDENTITY),
            usage: wgpu::BufferUsages::VERTEX,
        });
        Self {
            pipeline,
            level_pipeline,
            based_pipeline,
            overlay_faces: overlays(wgpu::PrimitiveTopology::TriangleList),
            overlay_lines: overlays(wgpu::PrimitiveTopology::LineList),
            blockout_lines: overlay_pipeline(wgpu::PrimitiveTopology::LineList, wgpu::CompareFunction::LessEqual, "fs_blockout_edge"),
            opaque,
            mask,
            translucent,
            alpha,
            additive,
            multiply,
            double,
            atmosphere: AtmosphereUniforms::NONE,
            texture_layout,
            sampler,
            clamp_sampler,
            grey: None,
            identity,
            uniforms,
            bind,
            world: None,
            edited: None,
            based_surface: None,
            ground: BTreeMap::new(),
            markers: None,
            construction_grid: None,
            overlays: BTreeMap::new(),
            gameplay: gameplay_batches::GameplayBatches::new(device, &bgl),
            brushed: None,
            layers: Layers::default(),
            scene: None,
            native: Default::default(),
            lighting: crate::native_view::Lighting::default(),
            native_models: Default::default(),
            native_objects: Default::default(),
            world_bounds: None,
            native_placed: Vec::new(),
            native_selected: Vec::new(),
            edge_antialiasing: None,
            target: None,
            day: None,
            hill: None,
            hill_clock: timeline::host_clock::Instant::now(),
            overlays_on: true,
        }
    }

    /// A texture with its mip chain.
    fn texture(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        image: crate::scene::Image,
        mipmaps: bool,
    ) -> wgpu::TextureView {
        let chain = if mipmaps { image.mip_chain() } else { vec![image] };
        let size = wgpu::Extent3d {
            width: chain[0].width,
            height: chain[0].height,
            depth_or_array_layers: 1,
        };
        let desc = wgpu::TextureDescriptor {
            label: Some("scenario viewport texture"),
            size,
            mip_level_count: chain.len() as u32,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: Shading::Linear.texture_format(),
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        };
        let texture = device.create_texture(&desc);
        for (level, img) in chain.iter().enumerate() {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: level as u32,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &img.rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(img.width * 4),
                    rows_per_image: Some(img.height),
                },
                wgpu::Extent3d {
                    width: img.width,
                    height: img.height,
                    depth_or_array_layers: 1,
                },
            );
        }
        texture.create_view(&Default::default())
    }

    fn upload(device: &wgpu::Device, v: &[Vertex]) -> Option<(wgpu::Buffer, u32)> {
        (!v.is_empty()).then(|| {
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: bytemuck::cast_slice(v),
                usage: wgpu::BufferUsages::VERTEX,
            });
            (buffer, v.len() as u32)
        })
    }
    /// The level's worlds for the game's renderer: one world per load, in
    /// the current Lighting look ([`Self::native_shared`] hands them to the
    /// host's frame). An empty list draws no level.
    pub fn set_native(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        loads: &[crate::native_view::NativeLoad],
    ) {
        *lock(&self.native) = loads
            .iter()
            .map(|l| crate::native_view::NativeWorld::new(device, queue, l, self.lighting))
            .collect();
    }

    /// Draws `dressed`, more of a BSP by its materials' own programs, and
    /// `rest` in place of the sketch there was of it
    /// ([`crate::native_view::materials`]).
    pub fn dress_native(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        rest: &crate::native_view::NativeLoad,
        dressed: &crate::native_view::NativeLoad,
    ) {
        let world = |load: &crate::native_view::NativeLoad| crate::native_view::NativeWorld::new(device, queue, load, self.lighting);
        let mut worlds = lock(&self.native);
        if let Some(sketch) = worlds.iter_mut().find(|w| w.is_sketch() && w.bsp() == rest.bsp) {
            *sketch = world(rest);
        }
        worlds.push(world(dressed));
    }

    /// Draws the parts of `live`, the game's world of a BSP, in the live light
    /// over the worlds there are of it ([`crate::native_view::live`]).
    pub fn light_native(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, live: &crate::native_view::NativeLoad) {
        let world = crate::native_view::NativeWorld::new(device, queue, live, self.lighting);
        lock(&self.native).push(world);
    }

    /// Whether the game's world of some BSP is among the native worlds.
    pub fn has_live(&self) -> bool {
        lock(&self.native).iter().any(|w| w.is_live())
    }

    /// Gives the parts the live worlds drew in the last frame to them, and the
    /// rest back to the materials' own passes: a material whose program the
    /// device refuses keeps its baked light. For each frame. Returns why a live
    /// world drew nothing.
    pub fn settle_live(&mut self) -> Vec<String> {
        let mut worlds = lock(&self.native);
        // Most frames draw what the last one did.
        let live = worlds.iter_mut().filter(|w| w.is_live());
        let relit: Vec<_> = live.filter_map(|w| w.relit().then(|| (w.bsp(), w.lit_parts()))).collect();
        for (bsp, parts) in relit {
            worlds.iter_mut().filter(|w| !w.is_live() && w.bsp() == bsp).for_each(|w| w.leave_lit(&parts));
        }
        worlds.iter().filter_map(|w| w.undrawn().filter(|_| w.is_live() && w.gap().is_some()).map(str::to_owned)).collect()
    }

    /// The Lighting look the native worlds draw in.
    pub fn lighting(&self) -> crate::native_view::Lighting {
        self.lighting
    }

    /// Change the Lighting look: the worlds draw it from the next frame,
    /// with nothing uploaded again (one upload serves every look,
    /// [`crate::native_view::NativeWorld::set_lighting`]). The host sets
    /// the frame's debug mode to [`crate::native_view::Lighting::debug_mode`].
    pub fn set_lighting(&mut self, lighting: crate::native_view::Lighting) {
        self.lighting = lighting;
        for world in lock(&self.native).iter_mut() {
            world.set_lighting(lighting);
        }
    }

    /// Move the vertices of one section of BSP `bsp`'s native world, in
    /// the section's own space (the Modeling tool's live preview of an
    /// in-place edit; docs/tools/mesh-edit/modeling.md). Returns whether a world
    /// drew that section.
    pub fn set_native_section(
        &mut self,
        queue: &wgpu::Queue,
        bsp: map::TagId,
        owner: native_render::world::Owner,
        positions: &[[f32; 3]],
        normals: Option<&[[f32; 3]]>,
        uvs: Option<&[[f32; 2]]>,
    ) -> bool {
        // Every matching world takes the vertices: no short-circuit.
        let mut done = false;
        for w in lock(&self.native).iter_mut().filter(|w| w.bsp() == bsp) {
            done |= w.set_section_vertices(queue, owner, positions, normals, uvs);
        }
        done
    }

    /// The native worlds draw no section of `gone`, each by its BSP's tag, and
    /// every other ([`crate::native_view::NativeWorld::leave_sections`]).
    pub fn leave_native_sections(
        &mut self,
        queue: &wgpu::Queue,
        gone: &std::collections::HashSet<(map::TagId, native_render::world::Owner)>,
    ) {
        for world in lock(&self.native).iter_mut() {
            let of = world.bsp();
            world.leave_sections(queue, &gone.iter().filter(|(bsp, _)| *bsp == of).map(|(_, owner)| *owner).collect());
        }
    }

    /// With `out`, the native worlds draw no part whose shader `with` takes by
    /// its tag path, and without it they do again
    /// ([`crate::native_view::NativeWorld::leave_out`]).
    pub fn leave_native_out(&self, queue: &wgpu::Queue, with: &dyn Fn(&str) -> bool, out: bool) {
        for world in lock(&self.native).iter_mut() {
            world.leave_out(queue, with, out);
        }
    }

    /// Redraw bitmap `bitmap`'s image 0 (`width` by `height`, `rgba`) as
    /// the base map of every native world's material that took it: the
    /// Textures tool's painted pixels in the level
    /// ([`crate::native_view::NativeWorld::repaint_base`]). Returns how
    /// many textures were written.
    pub fn set_native_base_map(
        &mut self,
        queue: &wgpu::Queue,
        bitmap: map::TagId,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> usize {
        lock(&self.native).iter().map(|w| w.repaint_base(queue, bitmap, width, height, rgba)).sum()
    }

    /// Whether the level draws through the native renderer.
    pub fn has_native(&self) -> bool {
        !lock(&self.native).is_empty()
    }

    /// The placed objects for the game's model pass while there is a
    /// native world ([`Self::set_native`]): `models` holds each object
    /// tag's model. Call it before the placements are uploaded.
    pub fn set_native_models(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        models: std::sync::Arc<crate::native_view::NativeModels>,
    ) {
        *lock(&self.native_objects) = (!models.is_empty()).then(|| {
            let mut objects =
                crate::native_view::NativeObjects::new(device, queue, &models);
            objects.place(&models, &self.native_placed, &self.native_selected);
            objects
        });
        self.native_models = models;
    }

    /// How many placements draw through the native renderer.
    pub fn native_object_count(&self) -> usize {
        lock(&self.native_objects).as_ref().map_or(0, |o| o.placed())
    }

    /// How many of those are highlighted as selected.
    pub fn native_selected_count(&self) -> usize {
        lock(&self.native_objects).as_ref().map_or(0, |o| o.highlighted())
    }

    /// Whether the native renderer draws `m`'s model (so the scene does
    /// not).
    fn draws_natively(&self, m: &Marker) -> bool {
        !lock(&self.native).is_empty()
            && lock(&self.native_objects).is_some()
            && m.object.is_some_and(|o| self.native_models.of(o).is_some())
    }

    /// A tool picture's geometry as grey slope-shaded triangles (no
    /// scene): a marker sheet's floor. Not the level, which is the game
    /// renderer's; an empty list draws none.
    pub fn set_world(&mut self, device: &wgpu::Device, tris: &[Tri]) {
        self.world = Self::upload(device, &world_vertices(tris));
        self.scene = None;
        self.atmosphere = AtmosphereUniforms::NONE;
    }
    /// The world as vertices that carry their own colour, lit as the
    /// world is (`blockout.render`: a piece's faces in their families'
    /// colours).
    pub fn set_world_vertices(&mut self, device: &wgpu::Device, vertices: &[Vertex]) {
        self.world = Self::upload(device, vertices);
        self.scene = None;
        self.atmosphere = AtmosphereUniforms::NONE;
    }
    /// The parts of the level that are edited, as they are, beside a world
    /// that has not got them. An empty list takes them away.
    pub fn set_edited(&mut self, device: &wgpu::Device, tris: &[Tri]) {
        self.edited = Self::upload(device, &world_vertices(tris));
    }
    /// The surface of the frame the level is drawn over ([`HostedBase`]), so
    /// a [`DayLight`] lights it: the frame then holds the surface's plain
    /// colours. An empty list, or no day, leaves the frame as it is.
    pub fn set_based_surface(&mut self, device: &wgpu::Device, tris: &[Tri]) {
        self.based_surface = Self::upload(device, &world_vertices(tris));
    }
    /// One block of the ground sheet that lies over the level, in vertices
    /// that carry their own colour, in place of the one that was at `at`. An
    /// empty list takes it away.
    pub fn set_ground(&mut self, device: &wgpu::Device, at: [i32; 2], vertices: &[Vertex]) {
        match Self::upload(device, vertices) {
            Some(block) => self.ground.insert(at, block),
            None => self.ground.remove(&at),
        };
    }
    /// Takes away the blocks of the ground sheet that are not in `cells`.
    pub fn keep_ground(&mut self, cells: &BTreeSet<[i32; 2]>) {
        self.ground.retain(|at, _| cells.contains(at));
    }
    pub fn set_markers(&mut self, device: &wgpu::Device, v: &[Vertex]) {
        self.markers = Self::upload(device, v);
    }
    pub fn set_layers(&mut self, layers: &Layers) {
        self.layers.clone_from(layers);
    }

    pub fn set_construction_grid(&mut self, device: &wgpu::Device, lines: &[Vertex]) {
        self.construction_grid = Self::upload(device, lines);
    }

    /// Replace one layer's triangle list and line list. Their geometry
    /// stays resident across visibility changes. Empty slices remove it.
    pub fn set_layer_overlay(
        &mut self,
        device: &wgpu::Device,
        id: LayerId,
        triangles: &[Vertex],
        lines: &[Vertex],
    ) {
        if triangles.is_empty() && lines.is_empty() {
            self.overlays.remove(&id);
        } else {
            self.overlays.insert(
                id,
                OverlayGeometry {
                    triangles: Self::upload(device, triangles),
                    lines: Self::upload(device, lines),
                },
            );
        }
    }

    /// Upload a map's scene: its bounds, atmosphere and models (replacing
    /// the grey world and any earlier scene); the level itself is the game
    /// renderer's. Placements are set with
    /// [`Self::set_placements`].
    pub fn set_scene(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, scene: &Scene) {
        let b = scene.world.bounds;
        self.world_bounds = (b.min.iter().chain(b.max.iter()).all(|v| v.is_finite()) && (0..3).all(|i| b.min[i] <= b.max[i])).then_some([b.min, b.max]);
        let models = self.with_textures(device, queue, scene, false, |ctx| scene.models.iter().map(|m| ctx.mesh(m)).collect());
        self.world = None;
        self.atmosphere = AtmosphereUniforms::of(&scene.atmosphere);
        self.scene = Some(GpuScene {
            sky: scene.sky.is_some(),
            models,
            live_models: scene.objects.iter()
                .filter(|(tag, _)| !scene.composite_objects.contains(*tag))
                .map(|(&tag, &index)| (tag, Some(index)))
                .collect(),
            live_instances: None,
            live_ranges: Vec::new(),
            instances: None,
            ranges: Vec::new(),
        });
    }

    /// Draw `scene`'s world as the block-out's structure (the
    /// [`LayerId::Blockout`] layer), over whatever else is drawn; `None`
    /// takes it away. Its batches draw as a retail level's do, so a
    /// textured, detailed or lightmapped look is the same pipeline.
    pub fn set_brushed(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, scene: Option<&Scene>) {
        self.brushed = scene.and_then(|scene| {
            self.with_textures(device, queue, scene, true, |ctx| ctx.mesh(&scene.world))
        });
    }

    fn with_textures<T>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: &Scene,
        preview_atlas: bool,
        upload: impl FnOnce(MeshContext<'_>) -> T,
    ) -> T {
        // The preview atlas puts independent faces side by side. Averaging
        // across charts in a mip pulls the empty gutter into the light.
        let preview_pages: BTreeSet<_> = if preview_atlas {
            scene.world.batches.iter().filter_map(|batch| batch.lightmap).collect()
        } else {
            BTreeSet::new()
        };
        let views: Vec<wgpu::TextureView> = scene
            .textures
            .iter()
            .enumerate()
            .map(|(index, img)| Self::texture(device, queue, img.clone(), !preview_pages.contains(&index)))
            .collect();
        let pixel = |rgba: [u8; 4]| crate::scene::Image {
            width: 1,
            height: 1,
            rgba: rgba.to_vec(),
        };
        let (grey, white) = self
            .grey
            .get_or_insert_with(|| {
                (
                    Self::texture(device, queue, pixel([150, 152, 158, 255]), false),
                    Self::texture(device, queue, pixel([255; 4]), false),
                )
            })
            .clone();
        let ctx = MeshContext {
            device,
            layout: &self.texture_layout,
            sampler: &self.sampler,
            clamp_sampler: &self.clamp_sampler,
            clamped: &scene.clamped,
            views: &views,
            lifts: &scene.lifts,
            grey: &grey,
            white: &white,
        };
        upload(ctx)
    }

    /// Load definitions when they first appear, then update only the
    /// transforms. The scene's original meshes and textures stay resident.
    pub fn set_live_instances(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        source: Option<&crate::MapSource>,
        instances: &[(TagId, Instance)],
    ) {
        let Some(gpu) = self.scene.as_mut() else { return };
        if instances.is_empty() {
            gpu.live_ranges.clear();
            return;
        }
        let mut missing = Vec::new();
        for (id, _) in instances {
            if let std::collections::hash_map::Entry::Vacant(entry) = gpu.live_models.entry(*id) {
                entry.insert(None);
                missing.push(*id);
            }
        }
        if !missing.is_empty()
            && let Some(source) = source
            && let Ok(extra) = crate::scene::streamed_models(source, missing)
        {
            let meshes: Vec<_> = self.with_textures(device, queue, &extra, false, |ctx| {
                extra.models.iter().map(|m| ctx.mesh(m)).collect()
            });
            let gpu = self.scene.as_mut().expect("scene is loaded");
            let base = gpu.models.len();
            gpu.models.extend(meshes);
            for (id, index) in extra.objects {
                gpu.live_models.insert(id, Some(base + index));
            }
        }
        let gpu = self.scene.as_mut().expect("scene is loaded");
        let (instances, ranges) = grouped_instances(instances.iter().filter_map(|(tag, instance)| {
            Some((gpu.live_models.get(tag).copied().flatten()?, *instance))
        }).collect());
        gpu.live_ranges = ranges;
        if !instances.is_empty() {
            let bytes: &[u8] = bytemuck::cast_slice(&instances);
            let len = bytes.len() as u64;
            if gpu.live_instances.as_ref().is_none_or(|b| b.size() < len) {
                gpu.live_instances = Some(device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("scenario viewport live instances"),
                    size: len.next_power_of_two(),
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
            }
            queue.write_buffer(gpu.live_instances.as_ref().unwrap(), 0, bytes);
        }
    }

    /// The placed models and the glyphs of placements without one.
    pub fn set_placements(
        &mut self,
        device: &wgpu::Device,
        scene: &Scene,
        markers: &[Marker],
        selected: &[(crate::BlockKind, usize)],
    ) {
        self.set_linked_placements(device, scene, markers, selected, &BTreeSet::new());
    }

    /// A placement represented by a live model keeps its authoring glyph
    /// at its original position. Its mesh is supplied by the stream.
    pub fn set_linked_placements(
        &mut self,
        device: &wgpu::Device,
        scene: &Scene,
        markers: &[Marker],
        selected: &[(crate::BlockKind, usize)],
        linked: &BTreeSet<(crate::BlockKind, usize)>,
    ) {
        self.set_linked_placements_styled(device, scene, markers, selected, linked, |m| {
            (block_color(m.block), None)
        });
    }

    /// Upload authoring glyphs with the caller's team colours and flag types.
    pub fn set_linked_placements_styled(
        &mut self,
        device: &wgpu::Device,
        scene: &Scene,
        markers: &[Marker],
        selected: &[(crate::BlockKind, usize)],
        linked: &BTreeSet<(crate::BlockKind, usize)>,
        style: impl Fn(&Marker) -> (Vec3, Option<i64>),
    ) {
        let shown = |m: &Marker| !linked.contains(&(m.block, m.index));
        self.markers = Self::upload(
            device,
            &glyph_vertices_styled(
                markers,
                selected,
                |m| shown(m) && (self.draws_natively(m) || scene.model_of(m).is_some()),
                style,
            ),
        );
        self.set_linked_models(device, scene, markers, selected, linked);
    }

    /// Upload the models independently of the glyphs, so a placed item can
    /// draw a shared marker pad and its actual model.
    pub fn set_linked_models(
        &mut self,
        device: &wgpu::Device,
        scene: &Scene,
        markers: &[Marker],
        selected: &[(crate::BlockKind, usize)],
        linked: &BTreeSet<(crate::BlockKind, usize)>,
    ) {
        let shown = |m: &Marker| !linked.contains(&(m.block, m.index));
        // The native renderer draws the placements it has a model for;
        // the scene draws the rest.
        self.native_placed = markers.iter().copied().filter(|m| shown(m)).collect();
        self.native_selected = selected.to_vec();
        if let Some(objects) = &mut *lock(&self.native_objects) {
            objects.place(&self.native_models, &self.native_placed, selected);
        }
        let scene_drawn: Vec<Marker> = self
            .native_placed
            .iter()
            .copied()
            .filter(|m| !self.draws_natively(m))
            .collect();
        if let Some(gpu) = &mut self.scene {
            let (instances, ranges) = marker_instances(scene, scene_drawn.iter(), selected);
            gpu.instances = (!instances.is_empty()).then(|| {
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("scenario viewport placements"),
                    contents: bytemuck::cast_slice(&instances),
                    usage: wgpu::BufferUsages::VERTEX,
                })
            });
            gpu.ranges = ranges;
        }
    }

    fn ensure_target(&mut self, device: &wgpu::Device, size: [u32; 2]) -> bool {
        let size = [size[0].clamp(1, 8192), size[1].clamp(1, 8192)];
        if self.target.as_ref().is_some_and(|t| t.size == size) {
            return false;
        }
        let extent = wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        };
        let make = |format, usage, view_formats: &[wgpu::TextureFormat]| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("scenario viewport"),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats,
            })
        };
        let color = make(
            COLOR_FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            &[UI_FORMAT],
        );
        // Bound as a texture too: the screen fog's strip reads it as the
        // guest's depth words (`fog_quad::DepthWords`).
        let depth = make(
            DEPTH_FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST,
            &[],
        );
        self.target = Some(Target {
            size,
            color_view: color.create_view(&Default::default()),
            ui_view: color.create_view(&wgpu::TextureViewDescriptor {
                format: Some(UI_FORMAT),
                ..Default::default()
            }),
            depth_view: depth.create_view(&Default::default()),
            depth,
            color,
        });
        true
    }

    /// Draw the editor's glyphs and overlays into the offscreen target
    /// (resized to `size`) over the background, with no level: the level
    /// is the game renderer's ([`Self::render_over`]). Returns whether
    /// the target was recreated (its UI texture registration must be
    /// refreshed with the new [`Self::color_view`]).
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        camera: &Camera,
        size: [u32; 2],
    ) -> bool {
        self.render_over(device, queue, camera, size, None)
    }

    /// The size the target takes for a requested `size` (clamped), which a
    /// [`HostedBase`] must have.
    pub fn target_size(size: [u32; 2]) -> [u32; 2] {
        [size[0].clamp(1, 8192), size[1].clamp(1, 8192)]
    }

    /// [`Self::render`] over the game's frame ([`HostedBase`]: the level,
    /// its sky, objects, fog, time of day and post, drawn by the game's
    /// renderer): the glyphs, markers, block-out brushes, overlays and edge
    /// smoothing go over it. Without a base (or one of another size than
    /// the target) they go over the background, and no level is drawn.
    pub fn render_over(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        camera: &Camera,
        size: [u32; 2],
        base: Option<&HostedBase<'_>>,
    ) -> bool {
        self.render_worn(device, queue, camera, size, base, None)
    }

    /// [`Self::render_over`], with what `wear` draws over the level and its
    /// ground and under every mark: the map's own sky, fog and water
    /// (`level_picture::dress`).
    pub fn render_worn(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        camera: &Camera,
        size: [u32; 2],
        base: Option<&HostedBase<'_>>,
        wear: Option<Wear<'_>>,
    ) -> bool {
        let resized = self.ensure_target(device, size);
        let target = self.target.as_ref().expect("just ensured");
        let base = base.filter(|b| b.size == target.size);
        let aspect = target.size[0] as f32 / target.size[1] as f32;
        self.write_uniforms(queue, camera, aspect);
        let target = self.target.as_ref().expect("just ensured");
        let mut enc = device.create_command_encoder(&Default::default());
        if let Some(base) = base {
            let extent = wgpu::Extent3d { width: base.size[0], height: base.size[1], depth_or_array_layers: 1 };
            enc.copy_texture_to_texture(base.colour.as_image_copy(), target.color.as_image_copy(), extent);
            enc.copy_texture_to_texture(base.depth.as_image_copy(), target.depth.as_image_copy(), extent);
            self.light_base(&mut enc, target);
        }
        let mut under = if base.is_some() { Under::Frame } else { Under::Nothing };
        if let Some(wear) = wear {
            self.level_pass(&mut enc, target, base.is_some());
            wear(&mut enc, &target.ui_view, &target.depth_view);
            under = Under::Level;
        }
        self.passes(device, queue, camera, aspect, enc, resized, under)
    }

    /// The day's light on the frame's own surface ([`Self::set_based_surface`]).
    fn light_base(&self, enc: &mut wgpu::CommandEncoder, target: &Target) {
        let Some((buffer, count)) = &self.based_surface else { return };
        if self.day.is_none() || !self.layers.visible(LayerId::Structure) {
            return;
        }
        let keep = wgpu::StoreOp::Store;
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("scenario viewport base light"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target.color_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: keep },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &target.depth_view,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: keep }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, &self.bind, &[]);
        pass.set_pipeline(&self.based_pipeline);
        pass.set_vertex_buffer(0, buffer.slice(..));
        pass.draw(0..*count, 0..1);
    }

    /// The level's shape and its ground alone, for what lies over them.
    fn level_pass(&self, enc: &mut wgpu::CommandEncoder, target: &Target, based: bool) {
        let color = if based { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(BACKGROUND) };
        let depth = if based { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(1.0) };
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("scenario viewport level"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target.color_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: color, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &target.depth_view,
                depth_ops: Some(wgpu::Operations { load: depth, store: wgpu::StoreOp::Store }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, &self.bind, &[]);
        if self.overlays_on {
            self.draw_level(&mut pass);
        }
    }

    /// A tool picture's own geometry ([`Self::set_world_vertices`]: a
    /// block-out piece, a marker sheet's floor) or the level's shape, and the
    /// ground sheet over it.
    fn draw_level(&self, pass: &mut wgpu::RenderPass<'_>) {
        if !self.layers.visible(LayerId::Structure) {
            return;
        }
        pass.set_pipeline(&self.level_pipeline);
        for (buffer, count) in self.world.iter().chain(&self.edited).chain(self.ground.values()) {
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..*count, 0..1);
        }
    }

    /// Writes the scene's and the sky's uniforms for `camera`.
    fn write_uniforms(&self, queue: &wgpu::Queue, camera: &Camera, aspect: f32) {
        let [f, r, u] = camera.basis();
        let w = |v: Vec3| [v[0], v[1], v[2], 0.0];
        queue.write_buffer(
            &self.uniforms,
            0,
            bytemuck::bytes_of(&Uniforms {
                view_proj: camera.view_proj(aspect),
                eye: {
                    let e = camera.eye();
                    [e[0], e[1], e[2], 1.0]
                },
                right: w(r),
                up: w(u),
                forward: w(f),
                // 1 / far and 1: write the native depth rule.
                lens: [(camera.fov_y * 0.5).tan(), aspect, 1.0 / camera.near_far().1, 1.0],
                // A previewed time of day: its light, in the editor's
                // own sun term for what the native world does not draw.
                sun: match &self.day {
                    Some(d) => [d.to_light[0], d.to_light[1], d.to_light[2], 1.0],
                    None => self.atmosphere.sun,
                },
                sun_color: match &self.day {
                    Some(d) => {
                        let s = self.atmosphere.sun_color;
                        [(s[0] * d.light[0]).min(1.0), (s[1] * d.light[1]).min(1.0), (s[2] * d.light[2]).min(1.0), 0.0]
                    }
                    None => self.atmosphere.sun_color,
                },
                fog_color: self.atmosphere.fog_color,
                fog_range: if self.layers.visible(LayerId::Fog) {
                    self.atmosphere.fog_range
                } else {
                    AtmosphereUniforms::NONE.fog_range
                },
                backdrop: backdrop(&self.atmosphere, self.layers.visible(LayerId::Fog)),
                lamp: self.day.map_or([0.0; 4], |d| [d.to_light[0], d.to_light[1], d.to_light[2], 1.0]),
                lamp_light: self.day.map_or([0.0; 4], |d| share(d.light, SUN_SHARE)),
                around: self.day.map_or([0.0; 4], |d| share(d.ambient, AMBIENT_SHARE)),
            }),
        );
    }

    /// The viewport's passes over the target, on `enc` (which holds what
    /// `under` says is drawn already): the editor's glyphs, the
    /// block-out's brushes and the overlays, over the game's frame or, with
    /// none, over the background. The level itself is the game renderer's
    /// alone (docs/apps/studio/frame.md, "One World"): nothing here draws
    /// it.
    fn passes(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        camera: &Camera,
        aspect: f32,
        mut enc: wgpu::CommandEncoder,
        resized: bool,
        under: Under,
    ) -> bool {
        let based = under != Under::Nothing;
        let target = self.target.as_ref().expect("just ensured");
        let background = wgpu::LoadOp::Clear(BACKGROUND);
        let color_attachment = |load| {
            [Some(wgpu::RenderPassColorAttachment {
                view: &target.color_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load,
                    store: wgpu::StoreOp::Store,
                },
            })]
        };
        let depth_attachment = |load, store| {
            Some(wgpu::RenderPassDepthStencilAttachment {
                view: &target.depth_view,
                depth_ops: Some(wgpu::Operations { load, store }),
                stencil_ops: None,
            })
        };
        let grid = self.construction_grid.as_ref().filter(|_| self.layers.construction_grid);
        // The hills' retail strips, by the native depth rule the overlays
        // write (`lens.z` 1 / far).
        let hill = self.hill.as_ref().and_then(|pass| {
            let frame = native_render::markers_hill::HillFrame {
                matrix: camera.view_proj(aspect),
                depth: native_render::markers_hill::HillDepth::Reciprocal {
                    far: camera.near_far().1,
                    scale: 16_777_215.0,
                },
                time: Some(self.hill_clock.elapsed().as_secs_f64()),
                srgb: true,
            };
            pass.prepare(device, &frame, self.gameplay.hill())
        });
        let has_overlays = self.overlays_on
            && (grid.is_some()
                || self.overlays.keys().any(|&id| self.layers.visible(id))
                || self.gameplay.drawable()
                || hill.is_some());
        self.gameplay.prepare(queue, target.size, self.layers.xray);
        {
            let color = color_attachment(if based { wgpu::LoadOp::Load } else { background });
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scenario viewport"),
                color_attachments: &color,
                depth_stencil_attachment: depth_attachment(
                    if based {
                        wgpu::LoadOp::Load
                    } else {
                        wgpu::LoadOp::Clear(1.0)
                    },
                    if has_overlays {
                        wgpu::StoreOp::Store
                    } else {
                        wgpu::StoreOp::Discard
                    },
                ),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.bind, &[]);
            // The block-out's solid and cut-out brushes, then the glyphs,
            // then its see-through brushes over them.
            if self.overlays_on {
                self.draw_brushes(&mut pass, false);
                if under != Under::Level {
                    self.draw_level(&mut pass);
                }
                pass.set_pipeline(&self.pipeline);
                if let Some((buffer, count)) = self.markers.as_ref().filter(|_| self.layers.visible(LayerId::Markers)) {
                    pass.set_vertex_buffer(0, buffer.slice(..));
                    pass.draw(0..*count, 0..1);
                }
                if self.layers.transparent_geometry {
                    self.draw_brushes(&mut pass, true);
                }
            }
        }
        if has_overlays {
            let color = color_attachment(wgpu::LoadOp::Load);
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scenario viewport overlays"),
                color_attachments: &color,
                depth_stencil_attachment: depth_attachment(
                    wgpu::LoadOp::Load,
                    wgpu::StoreOp::Discard,
                ),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.bind, &[]);
            if let Some((lines, count)) = grid {
                pass.set_pipeline(&self.overlay_lines.visible);
                pass.set_vertex_buffer(0, lines.slice(..));
                pass.draw(0..*count, 0..1);
            }
            self.draw_overlays(&mut pass);
            self.gameplay.draw(&mut pass, &self.overlay_faces, self.layers.xray);
            // Last: the strip binds its own group 0, which the gameplay
            // draws take from the overlays; it is additive and writes no
            // depth, so the order changes nothing else.
            if let Some(hill) = &hill {
                hill.draw(&mut pass);
            }
        }
        if let Some(edge_antialiasing) = &mut self.edge_antialiasing {
            edge_antialiasing.apply_to(device, &mut enc, &target.color, &target.ui_view);
        }
        if based {
            // Retail materials use framebuffer alpha as data (lightmap_env
            // writes zero; an object's pixels hold under 1), in every
            // Lighting look the game's frame draws, its debug views too.
            // ImGui and PNG readers use it as opacity.
            native_render::masked_clear::encode(
                device, &mut enc, &target.ui_view, UI_FORMAT,
                wgpu::ColorWrites::ALPHA, [0.0, 0.0, 0.0, 1.0], None,
            );
        }
        queue.submit([enc.finish()]);
        resized
    }

    fn draw_overlays(&self, pass: &mut wgpu::RenderPass<'_>) {
        // All layers' fills first, so a later fill never covers a wire edge.
        // The depth comparisons partition the fragments without changing
        // picture depth, even where multiple overlays overlap.
        for (lines, pipelines) in [(false, &self.overlay_faces), (true, &self.overlay_lines)] {
            for (hidden, pipeline) in [(true, &pipelines.occluded), (false, &pipelines.visible)] {
                if hidden && !self.layers.xray {
                    continue;
                }
                for (&id, geometry) in &self.overlays {
                    if !self.layers.visible(id) {
                        continue;
                    }
                    let blockout_edge = id == LayerId::Blockout && lines;
                    if blockout_edge && (hidden || !self.layers.blockout_edges) {
                        continue;
                    }
                    let vertices = if lines {
                        &geometry.lines
                    } else {
                        &geometry.triangles
                    };
                    if let Some((buffer, count)) = vertices {
                        pass.set_pipeline(if blockout_edge { &self.blockout_lines } else { pipeline });
                        pass.set_vertex_buffer(0, buffer.slice(..));
                        pass.draw(0..*count, 0..1);
                    }
                }
            }
        }
    }

    /// The block-out's built brushes ([`Self::set_brushed`]): solid and
    /// cut-out batches, or the see-through ones. An edit overlay of the
    /// block-out being built, not the level: the level is the game
    /// renderer's.
    fn draw_brushes(&self, pass: &mut wgpu::RenderPass<'_>, translucent: bool) {
        let Some(brushed) = self.brushed.as_ref().filter(|_| self.layers.visible(LayerId::Blockout)) else {
            return;
        };
        pass.set_vertex_buffer(0, brushed.vertices.slice(..));
        pass.set_vertex_buffer(1, self.identity.slice(..));
        pass.set_index_buffer(brushed.indices.slice(..), wgpu::IndexFormat::Uint32);
        for (indices, bind, blend) in &brushed.batches {
            if blend.see_through() != translucent {
                continue;
            }
            pass.set_pipeline(match blend {
                Blend::Opaque => &self.opaque,
                Blend::Mask => &self.mask,
                Blend::Translucent => &self.translucent,
                Blend::Alpha => &self.alpha,
                Blend::Additive => &self.additive,
                Blend::Multiply => &self.multiply,
                Blend::Double => &self.double,
            });
            pass.set_bind_group(1, bind, &[]);
            pass.draw_indexed(indices.clone(), 0, 0..1);
        }
    }

    /// The map's native worlds and the placed objects' models, shared with
    /// a host that draws them as stages of a frame it owns.
    pub fn native_shared(&self) -> (SharedWorlds, SharedObjects) {
        (Arc::clone(&self.native), Arc::clone(&self.native_objects))
    }

    /// The uploaded world's bounds, `[min, max]`; none before a scene or for
    /// an empty world.
    pub fn world_bounds(&self) -> Option<[[f32; 3]; 2]> {
        self.world_bounds
    }

    /// The colour the sky model is drawn over (the viewport's clear, as the
    /// native passes write it: gamma-encoded).
    pub fn background() -> [f32; 4] {
        let c = CLEAR.map(encode_srgb);
        [c[0] as f32, c[1] as f32, c[2] as f32, 1.0]
    }

    /// The colour texture (for readback in tests).
    pub fn color_texture(&self) -> Option<&wgpu::Texture> {
        self.target.as_ref().map(|t| &t.color)
    }

    /// The depth target ([`DEPTH_FORMAT`], the native world's depth rule):
    /// what a pass drawn over the picture (the clouds) tests against.
    pub fn depth_texture(&self) -> Option<&wgpu::Texture> {
        self.target.as_ref().map(|t| &t.depth)
    }

    /// The colour target's view (sRGB: sampling it decodes to linear).
    pub fn color_view(&self) -> Option<&wgpu::TextureView> {
        self.target.as_ref().map(|t| &t.color_view)
    }

    /// The colour target viewed as [`UI_FORMAT`], to register with a UI
    /// renderer that treats sampled texels as sRGB-encoded (dear imgui: its
    /// shader raises them to the power 2.2 before an sRGB framebuffer
    /// encodes them again). Through [`Self::color_view`] it would get the
    /// linear values instead, and draw every surface as if its linear value
    /// were its encoded one: a linear 0.05 (a dim wall, sRGB 63) shows as 13.
    pub fn ui_view(&self) -> Option<&wgpu::TextureView> {
        self.target.as_ref().map(|t| &t.ui_view)
    }

    /// Draw with another sun and fog than the scene was built with: a
    /// `sky ` edited after the map opened (its sun direction, colour or
    /// fog). Nothing is re-uploaded; the next frame reads the new words.
    pub fn set_atmosphere(&mut self, atmosphere: &Atmosphere) {
        if self.scene.is_some() {
            self.atmosphere = AtmosphereUniforms::of(atmosphere);
        }
    }

    /// Previews a time of day over the level (`None`: the bake's own
    /// light). Nothing is uploaded; the next frame draws it.
    pub fn set_day(&mut self, day: Option<DayLight>) {
        self.day = day;
    }

    /// Draw the editor's glyphs, brushes and overlays over the picture
    /// (the edit view, the default), or nothing over it (the render view:
    /// the game's frame alone).
    pub fn set_overlays(&mut self, on: bool) {
        self.overlays_on = on;
    }

    /// The time of day previewed.
    pub fn day(&self) -> Option<DayLight> {
        self.day
    }

    /// The sun and fog words the scene shader draws with.
    pub fn atmosphere(&self) -> AtmosphereUniforms {
        self.atmosphere
    }

    /// Whether the scene uploaded has a sky model to draw.
    pub fn has_sky(&self) -> bool {
        self.scene.as_ref().is_some_and(|s| s.sky)
    }

    /// The current target size in pixels.
    pub fn size(&self) -> Option<[u32; 2]> {
        self.target.as_ref().map(|t| t.size)
    }
}

#[cfg(test)]
mod backdrop_tests {
    use super::{AtmosphereUniforms, backdrop};

    /// The picture around the level is the map's fog colour while it has
    /// fog and the Fog layer shows, and the editor's own backdrop else.
    #[test]
    fn the_backdrop_is_the_maps_fog_colour() {
        let fogged = AtmosphereUniforms {
            fog_color: [0.2, 0.3, 0.4, 0.5],
            fog_range: [10.0, 100.0, 1.0, 0.0],
            ..AtmosphereUniforms::NONE
        };
        assert_eq!(backdrop(&fogged, true), [0.2, 0.3, 0.4, 1.0]);
        assert_eq!(backdrop(&fogged, false)[3], 0.0, "the Fog layer hidden");
        assert_eq!(backdrop(&AtmosphereUniforms::NONE, true)[3], 0.0, "no fog");
    }
}

#[cfg(test)]
mod depth_tests {
    /// The overlay shaders floor their depth to the step the world's
    /// depth rule floors to (`native_view::DEPTH_RULE`).
    #[test]
    fn the_overlay_shaders_floor_depth_as_the_world_does() {
        const { assert!(crate::native_view::DEPTH_RULE.floor) };
        let d24 = format!("const D24: f32 = {:.1};", crate::native_view::DEPTH_RULE.full_scale);
        for shader in [super::SHADER, super::SCENE_SHADER] {
            assert!(shader.contains(&d24), "{d24}");
            assert!(shader.contains("o.view_depth = o.clip.w;"));
            assert!(shader.contains("floor(v.view_depth * (D24 * u.lens.z)) / D24"));
        }
    }
}

#[cfg(test)]
mod sampler_tests {
    use super::*;

    /// The world samplers are anisotropic, with the linear filters wgpu
    /// requires for it, repeating or clamped as asked.
    #[test]
    fn the_scene_sampler_is_anisotropic_and_linear() {
        for mode in [wgpu::AddressMode::Repeat, wgpu::AddressMode::ClampToEdge] {
            let d = scene_sampler("t", mode);
            assert_eq!(d.anisotropy_clamp, 16);
            assert_eq!(d.mag_filter, wgpu::FilterMode::Linear);
            assert_eq!(d.min_filter, wgpu::FilterMode::Linear);
            assert_eq!(d.mipmap_filter, wgpu::MipmapFilterMode::Linear);
            assert_eq!((d.address_mode_u, d.address_mode_v), (mode, mode));
        }
    }
}
