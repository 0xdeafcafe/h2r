// Clouds (docs/engine/native-render/post/clouds.md): a raymarched layer
// of volumetric cloud over the scene's colour, appended to
// `clouds_noise.wgsl`. Four passes:
//
//   fs_march      one history texel of each 2x2 a frame (`march_phase`, a
//                 Bayer order over four frames): a sixteenth of the pixels
//                 at the default half-size history. Each marched texel
//                 casts the view ray through the layer's slab, to the
//                 farthest surface of its footprint, and writes
//                 the cloud's colour (its light through the exposure,
//                 capped by the painted sky behind it, its luma squeezed
//                 towards the middle tone, blended to the painted tones by
//                 how lit it is, hazed towards the sky cube along the
//                 ray) times its cover, thinned by the haze and, over a
//                 sky with painted cloud layers, faded in over the blend
//                 band (rgb), with the transmittance left (a), and the
//                 view depth of the cloud's front (a second target). The
//                 sky's light, the ground's bounce, the haze and the cap
//                 come from the map's sky cube (`sky`, `sky_cube`); the sun
//                 is the block's (the Dynamic lighting's, else the noted
//                 or the item's), never the cube's. With the item's
//                 `paint_shape` the sky's painted cloud layers (the paint
//                 cube, `paint_cube`), read along the direction from the
//                 map's origin (`paint_at`), are the sheet's mask: they
//                 place the cloud and the noise is its pattern
//                 (`masked_weather`).
//   fs_resolve    the history's size: last frame's result reprojected
//                 through its camera, clamped to the march's 3x3
//                 neighbourhood in YCoCg; a texel marched this frame takes
//                 its own march at the history weight, the rest the march
//                 upsampled at a quarter of that. Writes the history.
//   fs_shaft_source, fs_shafts  the march's size (a quarter of the
//                 history): the sun's shafts, a radial blur of the clear
//                 sky round the sun towards the sun's place on the screen
//                 (one channel).
//   fs_composite  full size, over the scene: the history upsampled, and
//                 zero where the pixel's surface is in front of the cloud,
//                 its opacity carved by the painting's full-resolution
//                 grain (`grained`, the item's `paint_grain`), plus the
//                 shafts in the sun's colour.
//                 The blend state does scene * a + rgb.
//
// Lengths are world units; `t` along a ray is view depth (the ray's
// direction has a unit component along the camera's forward), so it
// compares with the W-buffer's depth * far directly.

struct Params {
    eye: vec4f,       // camera position; the detail's curl
    ray0: vec4f,      // the ray through ndc (0, 0), unit along forward; the stretch along the wind
    ray_x: vec4f,     // the ray's change per ndc x; the wind's direction, radians
    ray_y: vec4f,     // the ray's change per ndc y; the style, 0 cumulus to 1 wispy
    rect: vec4f,      // the view in scene texels: x, y, width, height
    sizes: vec4f,     // march target width, height; scene width, height
    depth: vec4f,     // far, sky depth, max distance, frame
    layer: vec4f,     // base z, top z, coverage, extinction per unit
    scale: vec4f,     // 1 / shape size, 1 / detail size, 1 / weather size, detail
    wind: vec4f,      // wind offset x, y; history weight, history valid
    sun: vec4f,       // to-sun unit vector (the Dynamic lighting's, the noted or the item's); sine of the horizon fade's elevation
    sun_light: vec4f, // the sun's light on the clouds (tint times strength); the layer's cloud type
    ambient: vec4f,   // the sky's light with no sky cube; its share at a cloud's base
    march: vec4f,     // scene texels a march texel spans a side (1, 2 or 3), transmittance floor, shortest fine step, deck
    extra: vec4f,     // the shafts' strength; the sky's tint on the tones by side; 1 when `sun` is the Dynamic lighting's (not read); the sun's strength (not read)
    shape2: vec4f,    // edge erosion, the detail's streak along the wind, thinning, the edge noise's size over the detail's
    light2: vec4f,    // powder, multiple scattering, bounce, the forward lobe's weight
    light3: vec4f,    // the sky's light's strength, the edge's softness, the contrast, the paint grade
    cirrus: vec4f,    // the cirrus's amount, its altitude, 1 / its tile size, its stretch along the wind
    blend: vec4f,     // the blend band's low and high elevation sines; 1 when the cover crossfades with painted layers
    shadow_tone: vec4f, // the painted shadow tone (display); unused
    mid_tone: vec4f,  // the painted middle tone (display); unused
    lit_tone: vec4f,  // the painted lit tone (display); unused
    paint_map: vec4f, // the painted mask's share, the painted value's gain, its fine texture's carving, the top's follow of the painted cover
    paint_form: vec4f, // a typical painted cloud's cover, the cover's spread, the paint cube's texel angle at level 0 (radians), the slant (how much the density follows the elevation's sine)
    paint_look: vec4f, // the painted cloud's clear share, its full share, the painting's grain at the composite; unused
    prev: mat4x4f,    // last frame's world-to-clip for this eye
    shade: vec4f,     // the shadow map (`clouds_over.wgsl`): its middle x, y on the base, its side, the share that falls
    shade_way: vec4f, // the way to the sun x, y for each unit up; the base, the top
    now_up: vec4f,    // what the hour makes of the painted sky (`Now`): overhead; the true sun's way across the ground, x
    now_toward: vec4f, // low towards the sun; the same way, y
    now_away: vec4f,  // low away from it; its brightest place's luma, at most 1
};

// The sky cube's numbers (`clouds_sky.wgsl`, `clouds::light::sky_stats`):
// linear light but for the lumas, which are display values. The march
// reads the ambient, the peak, the bounce and the held flag; the lobe and
// its hue are `render.clouds`'s report only.
struct SkyStats {
    ambient: vec4f,   // the upper hemisphere's mean light; the peak luma
    bounce: vec4f,    // the horizon ring's mean light; 1 when the cube holds a sky
    sun: vec4f,       // the brightest lobe's direction (world, to it); its luma
    sun_hue: vec4f,   // the lobe's light at luma 1; the mean luma
};

// The paint cube's numbers (`clouds_paint.wgsl`): the mean painted value
// over the directions that hold painted cloud, their share, the peak, and
// 1 when any does (0: no painted layer drew; the procedural weather stays);
// and the painting's histogram as a cumulative share per bin (`paint_rank`).
struct PaintStats {
    v: vec4f,
    cdf: array<vec4f, 8>,
};

@group(0) @binding(0) var<uniform> cp: Params;
@group(0) @binding(1) var tile_smp: sampler;
@group(0) @binding(2) var edge_smp: sampler;
@group(0) @binding(3) var shape_tex: texture_3d<f32>;
@group(0) @binding(4) var detail_tex: texture_3d<f32>;
@group(0) @binding(5) var weather_tex: texture_2d<f32>;
@group(0) @binding(6) var scene_depth: texture_depth_2d;
@group(0) @binding(7) var<uniform> sky: SkyStats;
@group(0) @binding(8) var sky_cube: texture_cube<f32>;
// The sky's painted cloud layers alone over black (`clouds::PaintCube`,
// `clouds_paint.wgsl`): their visible light, premultiplied, the faces
// drawn with world z turned as the sky cube's; and its numbers.
@group(0) @binding(9) var paint_cube: texture_cube<f32>;
@group(0) @binding(10) var<uniform> paint: PaintStats;
// The resolve, the shafts and the composite; the march reads nothing of
// the group (it is bound for the layout).
@group(1) @binding(0) var tex_a: texture_2d<f32>;
@group(1) @binding(1) var tex_b: texture_2d<f32>;
@group(1) @binding(2) var dist_tex: texture_2d<f32>;
@group(1) @binding(3) var shaft_tex: texture_2d<f32>;

// A coarse step is COARSE fine ones; at most MAX_STEPS samples a ray. A
// fine step is the item's shortest (`cp.march.z`: a share of the layer's
// thickness, and short enough that a full cloud's optical depth over it
// stays at 0.5) or DT_GROWTH of the distance, whichever is longer, so far
// cloud takes longer steps, up to ACROSS of them through the layer. EMPTY_RUN fine steps without cloud, each
// EMPTY_STEP long, go back to coarse ones. A fine step that finds cloud has
// passed its face: FACE_HALVINGS halvings of what it stepped over find it, and
// the steps grow from there, FACE_STEP of a fine one and each FACE_GROWTH times
// the last, so a rim is a slope and not hit or missed, and a lit face takes its
// light at the face and not half a step in.
const COARSE: f32 = 3.0;
const MAX_STEPS: i32 = 128;
const DT_GROWTH: f32 = 0.048;
// The same in a layer of banks with sky between them, whose thin wisps a
// longer step pits.
const BANK_GROWTH: f32 = 0.035;
// The growth stops where the ray would cross the whole layer in fewer steps
// than ACROSS: a thin sheet high up is a volume and not one sample of it.
const ACROSS: f32 = 14.0;
const EMPTY_RUN: i32 = 9;
const EMPTY_STEP: f32 = 1.3;
const FACE_HALVINGS: i32 = 2;
const FACE_STEP: f32 = 0.6;
const FACE_GROWTH: f32 = 2.0;
// A sample's footprint is the march texel's cone at its distance, or
// FOOT_STEP of the step if that is longer: the volumes' mip levels follow
// the pixel, so the strands stay sharp where the eye resolves them.
const FOOT_STEP: f32 = 0.1;
// A coarse step in clear weather is CLEAR_STRIDE coarse steps long.
const CLEAR_STRIDE: f32 = 2.0;
// Samples of the sun's light march, each LIGHT_GROWTH times the last, so
// the first are short enough for a billow to shade itself and the last
// reach the far side of a deep cloud. Together they span the layer's
// thickness along the sun, whose elevation's sine counts as LIGHT_LOW at
// least. The first FINE_LIGHT take the detail itself; from OWN_WEATHER on
// they read the weather where they are, not the point's own.
const LIGHT_STEPS: i32 = 4;
const LIGHT_GROWTH: f32 = 2.4;
const LIGHT_LOW: f32 = 0.35;
const FINE_LIGHT: i32 = 1;
const OWN_WEATHER: i32 = 3;
// Octaves of the multiple-scattering approximation (Wrenninge; Hillaire,
// "Physically based sky, atmosphere and cloud rendering in Frostbite"):
// each octave's extinction and phase eccentricity are the last's times
// MS_ATTEN and MS_ECC, its contribution the last's times the item's
// `multi` (`cp.light2.y`).
const MS_OCTAVES: i32 = 4;
const MS_ATTEN: f32 = 0.4;
const MS_ECC: f32 = 0.5;
// The last octave is the light spread out through the body: it falls as
// 1 / (1 + DEEP_LOSS d), not e^-d, from DEEP_SHARE at the lit face.
const DEEP_SHARE: f32 = 2.6;
const DEEP_LOSS: f32 = 0.16;
// The same in a layer of towers (`towering`): a heap of cumulus is white
// through and through by day, its base a soft mid grey.
const TOWER_LOSS: f32 = 0.09;
// The phase's two Henyey-Greenstein lobes: a narrow forward one (the
// silver lining and the glow round the sun) of eccentricity G_FORWARD, of
// the item's `silver` weight (`cp.light2.w`), and a broad back one of
// G_BACK.
const G_FORWARD: f32 = 0.85;
const G_BACK: f32 = -0.25;
// The light that comes through a cloud seen against its lamp (`sun_through`).
// A drop throws most of its light on near the way it came, so a sheet is lit
// from behind over far more of the sky than the silver lining, the wider the
// deeper the cloud: the lobe goes from G_THROUGH to G_SPREAD, half way at
// SPREAD_DEPTH. It is THROUGH of the lamp at a thin edge, for the item's
// `silver`, and falls by 1 / (1 + THROUGH_LOSS d).
const G_THROUGH: f32 = 0.7;
const G_SPREAD: f32 = 0.4;
const SPREAD_DEPTH: f32 = 15.0;
const THROUGH: f32 = 0.2;
const THROUGH_LOSS: f32 = 0.11;
// Near the lamp a cloud may be brighter than the sky behind it allows
// (`tone_cap`): as bright as THROUGH_CAP of the lamp's light, to THROUGH_MOST,
// by the THROUGH_FOCUS power of the cosine to it.
const THROUGH_CAP: f32 = 3.0;
const THROUGH_MOST: f32 = 0.75;
const THROUGH_FOCUS: f32 = 24.0;
// The exposure of the cloud's light before it is stored: `1 - e^(-k x)`.
const EXPOSURE: f32 = 1.6;
// The stored colour's luma is held under a cap: TONE_CAP times the painted
// sky's luma behind the cloud, or TONE_FLOOR times the sky cube's peak
// luma if that is more. Where a cloud lit from every side (`white_of`)
// would pass the cap the whole cloud is scaled down to it, so its shading
// keeps its contrast under a dim sky; what is brighter still (the silver
// lining) rolls off from TONE_KNEE of the cap. A lit top may stand out of
// the sky behind it, never glare against it.
const TONE_CAP: f32 = 3.0;
const TONE_FLOOR: f32 = 1.0;
const TONE_KNEE: f32 = 0.85;
// The most of a far cloud's colour the haze takes to the painted sky's
// along the ray, and the share of the march's reach at which it has taken
// 86% of that. Its cover stays: the haze is in front of the cloud,
// and the sun, the ring and the stars are behind it.
const HAZE: f32 = 0.99;
const HAZE_REACH: f32 = 0.4;
// The coverage ends with distance: full to COVER_FADE_START of the march's
// reach (world units across the ground from the eye), none from
// COVER_FADE_END, so a deck breaks up into scattered clouds and stops
// before the reach rather than ending in a lid.
const COVER_FADE_START: f32 = 0.35;
const COVER_FADE_END: f32 = 0.8;
// The sky cube's level the haze and the cap read (8 texels a face of 32:
// the painted sky blurred over about 11 degrees).
const SKY_LEVEL: f32 = 2.0;
// The hour's light is its low sky's up to HOUR_LOW, the square root of the
// sine of 16 degrees (`atmosphere::TINT_ELEVATIONS`), and goes to the
// zenith's from there.
const HOUR_LOW: f32 = 0.5250118;
// The lit share (a point's light over the light it would get with no cloud
// round it) at which the painted ramp starts up from its shadow tone; a
// share of 1 is the lit tone.
// The least cover of a closed deck: where its field has a hole it is thin.
const DECK_THIN: f32 = 0.64;
// How far the weather's broad field gathers the towers: lone cells in its
// clear parts go.
const GATHER: f32 = 0.6;
const RAMP_LOW: f32 = 0.35;
// The detail's erosion at the item's `detail` 1: how far into the cloud
// the detail's pattern can cut.
const DETAIL_GAIN: f32 = 1.5;
// The second, larger shape sample: LARGE times the shape's frequency, at
// LARGE_OFFSET of a tile, scaling the coverage between LARGE_LOW and
// LARGE_HIGH; its Worley octaves curl the shape's own lookup by SHAPE_CURL
// of a tile times the item's `curl`.
const LARGE: f32 = 0.23;
const LARGE_OFFSET: vec3f = vec3f(0.37, 0.71, 0.13);
const LARGE_LOW: f32 = 0.75;
const LARGE_HIGH: f32 = 1.2;
const SHAPE_CURL: f32 = 0.1;
// Beyond DETAIL_REACH of the march's reach the detail is its mean (no
// fetch); it fades to that over the last quarter.
const DETAIL_REACH: f32 = 0.8;
// The sky's light at a point is shaded by the cloud above it: it falls as
// `e^(-SKY_ATTEN d)` of the optical depth `d` up to the cloud's top (it
// comes from the whole sky and scatters on, so far slower than the sun's),
// to SKY_FLOOR of itself, which finds its way in from the sides. The cloud
// AMBIENT_PROBE of the way to the top stands for the way up. A cloud's own
// base takes
// OWN_BASE of the sky's light, rising to all of it at its top; the light
// bounced up from the ground and the lake is BOUNCE of the sky cube's
// horizon ring at the layer's base, none at its top.
const AMBIENT_PROBE: f32 = 0.4;
const SKY_ATTEN: f32 = 0.22;
const SKY_FLOOR: f32 = 0.18;
const OWN_BASE: f32 = 0.6;
// The three in a layer of towers, which have open sky beside them.
const TOWER_ATTEN: f32 = 0.12;
const TOWER_FLOOR: f32 = 0.35;
const TOWER_BASE: f32 = 0.75;
// The painted sky as light is bluer than daylight on a cloud: the share of
// its hue kept where it is cold and where it glows warm, and of its light.
const SKY_HUE_COLD: f32 = 0.5;
const SKY_HUE_WARM: f32 = 0.85;
const SKY_SHARE: f32 = 0.75;
// At sunset (`sunset`) more of the hue is kept, and the sky's light is up by
// SUNSET_SKY and the light from below by SUNSET_GROUND: a low sun lights a
// cloud so little that the glowing sky all round it is most of what it shows.
// SUNSET_GLOW of the hue is the low glow's towards the sun on a cloud there,
// as on the painted clouds beside it, and none of it on one across the sky.
const SUNSET_HUE: f32 = 0.9;
const SUNSET_SKY: f32 = 3.4;
const SUNSET_GROUND: f32 = 1.5;
const SUNSET_GLOW: f32 = 0.42;
// The sky's light on a cloud is LOCAL_SKY of the sky cube's own light
// about the cloud (the cube at LOCAL_LEVEL, 2 texels a face, along the ray
// lifted LOCAL_UP towards the zenith) and the rest the upper hemisphere's
// mean; the light from below is the cube's horizon under the cloud (at
// GROUND_LEVEL, 4 texels a face, GROUND_UP above the horizon at the ray's
// heading) by the same share times how far the ray is from the zenith,
// and the rest the horizon ring's mean.
const LOCAL_LEVEL: f32 = 4.0;
const LOCAL_SKY: f32 = 0.5;
const LOCAL_UP: f32 = 0.5;
const GROUND_LEVEL: f32 = 3.0;
const GROUND_UP: f32 = 0.2;
// The painted mask (`clouds::light`'s twins): a painted value at or under
// PAINT_CLEAR of the typical cloud is clear sky; where the painting is
// thin the sheet's top at the item's `paint_height` 1 is PAINT_LOW_TOP of
// its own; the fullest painted cover is PAINT_MAX; the painting's blurred
// twin is PAINT_BLUR levels down; the cover ramps over PAINT_EDGE of the
// painting's ranks at its clear and full ends, its plateau runs from
// PAINT_PLATEAU_LOW to PAINT_PLATEAU_HIGH times the mean at
// `paint_spread` 1; the histogram's PAINT_BINS bins span 0 to
// PAINT_BIN_TOP times the typical cloud; the elevation's sine the density
// follows is at least PAINT_MIN_SINE.
const PAINT_CLEAR: f32 = 0.01;
const PAINT_LOW_TOP: f32 = 0.3;
const PAINT_MAX: f32 = 0.985;
const PAINT_BLUR: f32 = 2.0;
const PAINT_EDGE: f32 = 0.1;
const PAINT_PLATEAU_LOW: f32 = 0.6;
const PAINT_PLATEAU_HIGH: f32 = 1.5;
const PAINT_BINS: u32 = 32u;
const PAINT_BIN_TOP: f32 = 3.0;
const PAINT_MIN_SINE: f32 = 0.05;
// The painting's grain at the composite: the full-resolution value over
// its blurred twin, each offset by PAINT_GRAIN_FLOOR, held within
// 1 / PAINT_GRAIN_SPAN to PAINT_GRAIN_SPAN.
const PAINT_GRAIN_FLOOR: f32 = 0.02;
const PAINT_GRAIN_SPAN: f32 = 4.0;
// The edge noise (the detail again, `cp.shape2.w` of its size) at
// EDGE_OFFSET of a tile, so its strands are not the detail's.
const EDGE_OFFSET: vec3f = vec3f(0.29, 0.53, 0.81);
// The cirrus: its sheets are the weather map's broad field at CIRRUS_BROAD
// of the cirrus's frequency. The map's two smooth fields bend its streaks by
// CIRRUS_BEND of a tile and the shape's billows hook them by CIRRUS_HOOK.
// Bands of the shape from CIRRUS_LOW up to CIRRUS_HIGH hold the strands,
// two sets of the detail's fibres that cross at a slant, up to
// CIRRUS_STRANDS deep, over a veil CIRRUS_VEIL deep. It hides at most
// CIRRUS_ALPHA of the sky, and gives back CIRRUS_SUN of the sun's light
// whichever way it is seen: ice is white.
const CIRRUS_BROAD: f32 = 0.25;
const CIRRUS_BEND: f32 = 0.2;
const CIRRUS_HOOK: f32 = 0.1;
const CIRRUS_LOW: f32 = 0.24;
const CIRRUS_HIGH: f32 = 0.7;
const CIRRUS_VEIL: f32 = 0.2;
const CIRRUS_STRANDS: f32 = 7.0;
const CIRRUS_ALPHA: f32 = 0.85;
const CIRRUS_SUN: f32 = 1.3;
// The shafts: SHAFT_TAPS taps from the texel SHAFT_SPAN of the way to the
// sun, each SHAFT_DECAY of the last; a clear sky texel's light falls off
// from the sun as `cos^SHAFT_FOCUS`; SHAFT_GAIN of the mean is the result.
const SHAFT_TAPS: i32 = 24;
const SHAFT_SPAN: f32 = 0.6;
const SHAFT_DECAY: f32 = 0.94;
const SHAFT_FOCUS: f32 = 24.0;
const SHAFT_GAIN: f32 = 0.4;
const PI: f32 = 3.14159265;
const FAR: f32 = 1e30;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let v = array(vec2f(-1.0, -1.0), vec2f(3.0, -1.0), vec2f(-1.0, 3.0));
    return vec4f(v[i], 0.0, 1.0);
}

// ---------------------------------------------------------------- lighting
// `clouds::light` holds the same on the CPU, under test.

fn beer(d: f32) -> f32 {
    return exp(-d);
}

fn powder(d: f32) -> f32 {
    return 1.0 - exp(-2.0 * d);
}

fn henyey_greenstein(c: f32, g: f32) -> f32 {
    let g2 = g * g;
    return (1.0 - g2) / (4.0 * PI * pow(max(1.0 + g2 - 2.0 * g * c, 1e-6), 1.5));
}

// Two lobes over the isotropic phase (1 everywhere for isotropic
// scattering), their eccentricity scaled by `k` (1 for single scattering):
// a narrow forward one, the silver lining round a cloud in front of the
// sun, and a broad back one that lights the sunlit side.
fn phase_k(c: f32, k: f32, forward: f32) -> f32 {
    return 4.0 * PI * mix(henyey_greenstein(c, G_BACK * k), henyey_greenstein(c, G_FORWARD * k), forward);
}

// The sun's light a point scatters to the eye, over the sun's, under
// optical depth `d` towards the sun, seen at cosine `cos_sun` to it: the
// sum of MS_OCTAVES octaves of Beer's law and the phase, each octave's
// light going further (less extinction), dimmer, and more evenly spread.
// Deep in a cloud the later octaves are what is left: dark, never black.
// `multi` is each octave's contribution over the last's, `forward` the
// forward lobe's weight; `single` scales the first octave alone (the
// powder: only the light scattered once is missing at a thin edge, the
// multiply scattered light lights the edge through); `tower` is how much of
// a tower the layer is (`towering`).
fn sun_scatter(d: f32, cos_sun: f32, multi: f32, forward: f32, single: f32, tower: f32) -> f32 {
    var sum = 0.0;
    var a = 1.0;
    var b = 1.0;
    var k = 1.0;
    let loss = mix(DEEP_LOSS, TOWER_LOSS, tower);
    for (var i = 0; i < MS_OCTAVES; i++) {
        let through = select(beer(a * d), DEEP_SHARE / (1.0 + loss * d), i == MS_OCTAVES - 1);
        sum += b * through * phase_k(cos_sun, k, forward) * select(1.0, single, i == 0);
        a *= MS_ATTEN;
        b *= multi;
        k *= MS_ECC;
    }
    return sum;
}

// The sun's light through a cloud from behind, over the sun's, at a point
// under optical depth `d` towards it, `forward` the item's `silver`.
fn sun_through(d: f32, cos_sun: f32, forward: f32) -> f32 {
    let g = mix(G_THROUGH, G_SPREAD, d / (d + SPREAD_DEPTH));
    return forward * THROUGH / (1.0 + THROUGH_LOSS * d) * 4.0 * PI * henyey_greenstein(cos_sun, g);
}

// The powder term (Schneider, Horizon Zero Dawn): a point with little cloud
// round it (`c` here, `d` towards the sun) has had little light scattered
// into it, so the cracks between billows are darker, by `amount` (the
// item's `powder`) wherever the view is more than about 45 degrees from
// the sun, fading out towards it. On the single scattering only
// (`sun_scatter`): a sunward edge keeps the multiply scattered light and
// glows rather than going brown.
fn powder_dim(c: f32, d: f32, cos_sun: f32, amount: f32) -> f32 {
    return mix(1.0, powder(c + d), amount * (1.0 - smoothstep(0.7, 1.0, cos_sun)));
}

// The sky's light at a point, over the item's `ambient`: `bottom` of it at
// the layer's base rising to all of it at the top (`hl`, the height in the
// layer), and a cloud's own lower parts shaded by the cloud above them
// (`hn`, the height in its own cloud: OWN_BASE at its base).
fn ambient_share(hl: f32, hn: f32, bottom: f32, tower: f32) -> f32 {
    return mix(bottom, 1.0, clamp(hl, 0.0, 1.0)) * mix(mix(OWN_BASE, TOWER_BASE, tower), 1.0, clamp(hn, 0.0, 1.0));
}

// The share of the sky's light left under optical depth `d` of cloud.
fn sky_occlusion(d: f32, tower: f32) -> f32 {
    return mix(mix(SKY_FLOOR, TOWER_FLOOR, tower), 1.0, exp(-mix(SKY_ATTEN, TOWER_ATTEN, tower) * d));
}

// The light bounced up from the ground, the lake and the lower sky at
// layer height `hl`, over the sky cube's horizon ring: `amount` (the item's
// `bounce`) at the base, none at the top.
fn bounce(hl: f32, amount: f32) -> f32 {
    return amount * (1.0 - clamp(hl, 0.0, 1.0));
}

// Light to the stored colour (the scene's colours are display values): an
// exposure curve, so a sunlit top is light, a shadowed base a dark grey,
// and the silver lining saturates rather than clips.
fn tone(x: vec3f) -> vec3f {
    return 1.0 - exp(-EXPOSURE * max(x, vec3f(0.0)));
}

// A luma `l` held under `cap`: itself up to TONE_KNEE of the cap, then
// rolling off towards the cap.
fn capped_luma(l: f32, cap: f32) -> f32 {
    let k = TONE_KNEE * cap;
    if l <= k {
        return l;
    }
    let room = max(cap - k, 1e-5);
    return k + room * (1.0 - exp(-(l - k) / room));
}

fn luma_of(c: vec3f) -> f32 {
    return dot(c, vec3f(0.2126, 0.7152, 0.0722));
}

// The cap on a cloud's luma seen along `dir`: TONE_CAP times the painted
// sky's luma behind it, at least TONE_FLOOR times the cube's peak luma,
// both as the hour leaves them.
fn tone_cap(dir: vec3f) -> f32 {
    return max(TONE_CAP * luma_of(sky_at(dir)), TONE_FLOOR * sky.ambient.w * cp.now_away.w);
}

// The stored luma of a cloud in the open: the sun's light `sun` (luma)
// through no cloud, spread evenly over its octaves (`multi`), and the
// sky's `open_sky`.
fn white_of(sun: f32, open_sky: f32, multi: f32) -> f32 {
    var octaves = 0.0;
    var b = 1.0;
    for (var i = 0; i < MS_OCTAVES; i++) {
        octaves += b * select(1.0, DEEP_SHARE, i == MS_OCTAVES - 1);
        b *= multi;
    }
    return 1.0 - exp(-EXPOSURE * max(sun * octaves + open_sky, 0.0));
}

// The stored colour of a cloud's light `x` seen along `dir`, whose like in
// the open is `white` (`white_of`), with its luma held under `tone_cap`
// (none with no cube), and by the lamp under the lamp's own light where that
// is more. What the cap rolls off is a rim against the sun: it
// takes the light's own hue, so a low sun's lining is gold and not white.
fn tone_capped(x: vec3f, dir: vec3f, white: f32) -> vec3f {
    let c = tone(x);
    if !sky_valid() {
        return c;
    }
    let behind = tone_cap(dir);
    let lit = min(1.0 - exp(-EXPOSURE * THROUGH_CAP * luma_of(sun_colour())), THROUGH_MOST);
    let cap = mix(behind, max(behind, lit), pow(max(dot(dir, to_sun()), 0.0), THROUGH_FOCUS));
    let scaled = c * min(1.0, cap / max(white, 1e-5));
    let l = luma_of(scaled);
    let held = capped_luma(l, cap);
    let own = hue_of(sqrt(max(x, vec3f(0.0))));
    return mix(scaled / max(l, 1e-5), own, smoothstep(0.6 * cap, cap, l)) * held;
}

// The haze's share of a cloud `dist` world units away, for a march
// reaching `reach`: aerial perspective. It takes that share of the cloud's
// colour to the painted sky's along the ray. It goes by the square of the
// distance: a cloud overhead stays white.
fn haze(dist: f32, reach: f32) -> f32 {
    let x = dist / max(HAZE_REACH * reach, 1.0);
    return HAZE * (1.0 - exp(-2.0 * x * x));
}

// The share of the coverage kept `dist` world units across the ground
// from the eye, for a march reaching `reach`: all of it to
// COVER_FADE_START of the reach, none from COVER_FADE_END.
fn distance_cover(dist: f32, reach: f32) -> f32 {
    return 1.0 - smoothstep(COVER_FADE_START * reach, COVER_FADE_END * reach, dist);
}

// ---------------------------------------------------------------- the sky cube

// Whether the sky cube holds the map's sky: drawn, and not black (a sky
// whose model was not loaded yet). Without it the clouds take the item's
// `ambient` and sun.
fn sky_valid() -> bool {
    return sky.bounce.w > 0.5;
}

// What the hour makes of the painted sky along `dir`: the frame draws it
// times this (`atmosphere::SkyTint`, here at three places of it), and the
// cube holds it as painted. 1 where nothing moves the sun.
fn hour_at(dir: vec3f) -> vec3f {
    let to_sun = vec2f(cp.now_up.w, cp.now_toward.w);
    let side = 0.5 + 0.5 * dot(dir.xy, to_sun) / max(length(dir.xy), 1e-4);
    let low = mix(cp.now_away.rgb, cp.now_toward.rgb, side);
    let up = clamp((sqrt(max(dir.z, 0.0)) - HOUR_LOW) / (1.0 - HOUR_LOW), 0.0, 1.0);
    return mix(low, cp.now_up.rgb, up);
}

// How much of a sunset the hour is, 0 to 1: how far it warms the low sky
// towards the sun (`light::sunset`). 0 by day, by night and where nothing
// moves the sun.
fn sunset() -> f32 {
    let c = cp.now_toward.rgb;
    return smoothstep(0.15, 0.5, (c.r - c.b) / max(c.r, 1e-4));
}

// The hue the hour gives the sky's light along `dir`, at luma 1: at sunset
// the square of what it makes of the painted sky, as light is of a display
// value. How much light it leaves is in the item's strength already
// (`lit_clouds`).
fn hour_hue(dir: vec3f) -> vec3f {
    let h = hour_at(dir);
    return hue_of(mix(h, h * h, sunset()));
}

// The painted sky along world direction `dir` (a display value) at this
// hour, blurred over SKY_LEVEL. The cube's faces are drawn with world z
// turned (`frame_graph::probe::face_camera`).
fn sky_at(dir: vec3f) -> vec3f {
    let painted = textureSampleLevel(sky_cube, edge_smp, vec3f(dir.xy, -dir.z), SKY_LEVEL).rgb;
    return min(painted * hour_at(dir), vec3f(1.0));
}

// Towards the sun: the block's, the Dynamic lighting's when it runs, else
// the noted or the item's. Never the cube's brightest patch: a painted sky
// with no warm pixel has no lobe to find (`render.clouds` reports the
// cube's lobe, for tuning the item's sun).
fn to_sun() -> vec3f {
    return cp.sun.xyz;
}

// The sun's light on the clouds: the item's tint times its strength.
fn sun_colour() -> vec3f {
    return cp.sun_light.rgb;
}

// A light that is `share` the sky cube's own about a cloud (`near_sky`, a
// display value, squared to light) and the rest the cube's `mean` light.
fn local_light(mean: vec3f, near_sky: vec3f, share: f32) -> vec3f {
    return mix(mean, near_sky * near_sky, clamp(share, 0.0, 1.0));
}

// Light `c` with part of its hue gone, its luma kept.
fn whitened(c: vec3f) -> vec3f {
    let l = luma_of(c);
    let warm = smoothstep(0.0, 0.4, (c.r - c.b) / max(l, 1e-4));
    return mix(vec3f(l), c, mix(mix(SKY_HUE_COLD, SKY_HUE_WARM, warm), SUNSET_HUE, sunset()));
}

// Light `c` on a cloud seen along `dir`, with SUNSET_GLOW of its hue that of
// the low sky towards a setting sun, by how far the ray is on the sun's side.
// Its luma is kept.
fn glowing(c: vec3f, dir: vec3f) -> vec3f {
    let to_sun = vec2f(cp.now_up.w, cp.now_toward.w);
    let side = 0.5 + 0.5 * dot(dir.xy, to_sun) / max(length(dir.xy), 1e-4);
    return mix(c, luma_of(c) * hue_of(cp.now_toward.rgb), SUNSET_GLOW * side * sunset());
}

// The sky's `light` (linear) times `gain`, and at least what stores as bright
// as the sky it came from: under a dim sky the exposure would leave a cloud a
// black shape on it.
fn seen_as_sky(light: vec3f, gain: f32) -> vec3f {
    let l = luma_of(light);
    let open = -log(1.0 - min(sqrt(l), 0.9)) / EXPOSURE;
    return light * max(gain, open / max(l, 1e-5));
}

// The sky's light from above on a cloud seen along `dir`: LOCAL_SKY of it
// the sky cube's about the cloud (the ray lifted LOCAL_UP towards the
// zenith, blurred to LOCAL_LEVEL), the rest the upper hemisphere's mean,
// so a cloud by the painted glow is lit by the glow and one across the
// sky by the sky there, in the hour's hue; the item's `ambient` with no
// cube.
fn sky_light_at(dir: vec3f) -> vec3f {
    if !sky_valid() {
        return cp.ambient.rgb;
    }
    let at = normalize(vec3f(dir.xy, max(dir.z, 0.0) + LOCAL_UP));
    let near_sky = textureSampleLevel(sky_cube, edge_smp, vec3f(at.xy, -at.z), LOCAL_LEVEL).rgb;
    let light = glowing(whitened(local_light(sky.ambient.rgb, near_sky, LOCAL_SKY) * hour_hue(at)), dir);
    return seen_as_sky(light, cp.light3.x * SKY_SHARE * mix(1.0, SUNSET_SKY, sunset()));
}

// The light from below on a cloud seen along `dir` (the bounce's): the sky
// cube's horizon under the cloud (GROUND_UP above the horizon at the ray's
// heading, blurred to GROUND_LEVEL) by LOCAL_SKY times how far the ray is
// from the zenith, the rest the horizon ring's mean, so an underside takes
// the colour of the painted horizon it hangs over; the item's `ambient`
// with no cube.
fn ground_light_at(dir: vec3f) -> vec3f {
    if !sky_valid() {
        return cp.ambient.rgb;
    }
    let low = length(dir.xy);
    let at = normalize(vec3f(dir.xy / max(low, 1e-3), GROUND_UP));
    let near_sky = textureSampleLevel(sky_cube, edge_smp, vec3f(at.xy, -at.z), GROUND_LEVEL).rgb;
    let light = glowing(whitened(local_light(sky.bounce.rgb, near_sky, LOCAL_SKY * low) * hour_hue(at)), dir);
    return seen_as_sky(light, cp.light3.x * SKY_SHARE * mix(1.0, SUNSET_GROUND, sunset()));
}

// The haze's colour along `dir` (a display value): the painted sky there,
// or the item's `ambient` as a display value with no cube.
fn haze_colour(dir: vec3f) -> vec3f {
    return select(sqrt(cp.ambient.rgb), sky_at(dir), sky_valid());
}

// The top of a cloud as a share of the layer's thickness, from its type
// `kind` (0 stratus, 0.5 cumulus, 1 cumulonimbus) and the weather map's
// height `height`.
fn cloud_top(kind: f32, height: f32) -> f32 {
    return clamp(mix(0.5, 1.0, kind) * mix(0.4, 0.95, height), 0.1, 1.0);
}

// A deck's top: 20% of the layer to all of it, by the square of the
// weather map's height, so most of a deck is low and a few parts of it
// heave up the layer's whole depth.
fn deck_top(height: f32) -> f32 {
    return mix(0.2, 1.0, height * height);
}

// The cloud type at a point: the layer's, varied by the weather map's.
fn cloud_kind(layer: f32, weather: f32) -> f32 {
    return clamp(layer + (weather - 0.5) * 0.5, 0.0, 1.0);
}

// The profile at layer height `h` (0 base, 1 top) under a cloud whose top
// is `top`, by `style` and `flat` (1 in a deck): cumulus (0) is full
// within 3% of the layer above the base (a flat base), wispy (1) and a
// deck fade in over the lower 40% and 30% of their own cloud (a soft
// base); then `1 - hn²` narrowing to nothing at the top, so above the
// middle only the shape's billows reach, or for a deck `1 - hn^2.5`, full
// further up (a sheet with a billowing top).
fn height_gradient(h: f32, top: f32, style: f32, flat: f32) -> f32 {
    let hn = h / max(top, 1e-3);
    let base = mix(mix(0.03, 0.4 * top, style * style), 0.3 * top, flat);
    return smoothstep(0.0, base, h) * clamp(1.0 - pow(hn, mix(2.0, 2.5, flat)), 0.0, 1.0);
}

// The shape's low-frequency Perlin-Worley remapped by its Worley octaves
// (weighted 0.45, 0.35, 0.2: the finer billows count), then stretched to
// 0..1 from 0.4..1 for towers, so lumps join into one heaped mass, or from 0.5..0.95 for a deck (`flat` 1), a sheet whose lumps
// still read.
fn base_shape(s: vec4f, flat: f32) -> f32 {
    let low = s.g * 0.45 + s.b * 0.35 + s.a * 0.2;
    let raw = clamp(remap(s.r, low - 1.0, 1.0, 0.0, 1.0), 0.0, 1.0);
    return clamp(remap(raw, mix(0.4, 0.5, flat), mix(1.0, 0.95, flat), 0.0, 1.0), 0.0, 1.0);
}

// The cloud at a point from its shape texel: the coverage times the
// profile is the share of the shape kept, so the cut rises towards the top
// and only a cloud's cores reach it (rounded tops). Inside the cut the
// cloud runs up to 1 at its cores whatever the coverage, so a cloud is a
// solid mass, not a faint copy; a little coverage only shrinks it, and
// where the coverage is 0 there is none.
fn shape_cloud(s: vec4f, cover: f32, top: f32, h: f32, style: f32, flat: f32) -> f32 {
    let kept = cover * height_gradient(h, top, style, flat);
    return clamp(remap(base_shape(s, flat), 1.0 - kept, 1.0, 0.0, 1.0), 0.0, 1.0) * smoothstep(0.0, 0.3, kept);
}

// The coverage's scale from the larger shape sample `big`: LARGE_LOW to
// LARGE_HIGH by its Perlin-Worley, so the shape's tile does not repeat
// across the sky.
fn large_scale(big: vec4f) -> f32 {
    return mix(LARGE_LOW, LARGE_HIGH, smoothstep(0.5, 0.9, big.r));
}

// The mean of a noise's octaves over its whole range.
fn stretched(x: f32) -> f32 {
    return smoothstep(0.3, 0.7, x);
}

// The detail noise eroding a cloud `c` by `strength`, most at its edges
// (a core of 1 keeps its shape), by the item's `style`: cumulus (0) by the
// detail's billows, wispy at the base and billowy above (`hn`, the height in
// its own cloud); wispy (1) by its fibres. It reaches far into the cloud
// (`(1 - c)^0.5`, never under 0.45), so a solid mass is heaped all over and
// frays into strands at its rim.
fn erode(c: f32, d: vec4f, hn: f32, strength: f32, style: f32) -> f32 {
    let billow = stretched(d.r * 0.42 + d.g * 0.34 + d.b * 0.24);
    let fibre = stretched(d.a * 0.5 + d.g * 0.3 + d.b * 0.2);
    let m = mix(mix(billow, 1.0 - billow, clamp(hn * 4.0, 0.0, 1.0)), fibre, style);
    let reach = mix(0.45, 1.0, pow(max(1.0 - c, 0.0), 0.5));
    return clamp(remap(c, DETAIL_GAIN * m * strength * reach, 1.0, 0.0, 1.0), 0.0, 1.0);
}

// The density over the eroded cloud `c`: full from the item's `softness`
// in (`smoothstep(0, softness, c)`). Low (0.3) is a body solid to its
// eroded edge whose strands stand out crisp; high (0.8 to 1) a soft shell
// whose optical depth rises over the whole cloud, the blurred rim of a
// painted veil. Where the cloud is thin the thinning (`thinned`) takes its
// density down. A soft layer's rim (RIM_CRISP to RIM_SOFT of `softness`) is
// thinner again, up to RIM_DEEP of the cloud in, so it ends in a haze with no
// line and no specks; a crisp one is as it is.
const RIM_DEEP: f32 = 1.2;
const RIM_CRISP: f32 = 0.4;
const RIM_SOFT: f32 = 0.9;
fn soften(c: f32) -> f32 {
    let s = max(cp.light3.y, 1e-3);
    let whole = smoothstep(0.0, s, c);
    return whole * mix(1.0, smoothstep(0.0, RIM_DEEP, c), smoothstep(RIM_CRISP, RIM_SOFT, s));
}

// ---------------------------------------------------------------- the paint grade
// `clouds::light` holds the same on the CPU, under test.

// Where along the painted ramp (0 shadow, 0.5 middle, 1 lit) a cloud whose
// light is `lit` of what it would get with no cloud round it sits.
fn ramp_at(lit: f32) -> f32 {
    return smoothstep(RAMP_LOW, 1.0, lit);
}

// The painted ramp at `u` from `shadow` through `middle` to `lit`, linear
// between, as a gradient map.
fn ramp(u: f32, shadow: vec3f, middle: vec3f, lit: vec3f) -> vec3f {
    let v = clamp(u, 0.0, 1.0);
    if v < 0.5 {
        return mix(shadow, middle, 2.0 * v);
    }
    return mix(middle, lit, 2.0 * v - 1.0);
}

// `c` with its luma pulled towards `middle` by `contrast`
// (`L' = middle + contrast (L - middle)`), its hue kept.
fn squeeze(c: vec3f, middle: f32, contrast: f32) -> vec3f {
    let l = luma_of(c);
    if l <= 1e-5 {
        return c;
    }
    return c * (max(middle + contrast * (l - middle), 0.0) / l);
}

// A hue at luma 1; white for black.
fn hue_of(c: vec3f) -> vec3f {
    let l = luma_of(c);
    return select(c / max(l, 1e-4), vec3f(1.0), l <= 1e-4);
}

// A tone tinted by the sky's `hue` (luma 1) by `amount`, held to display
// colours.
fn tinted(tone: vec3f, hue: vec3f, amount: f32) -> vec3f {
    return clamp(tone * mix(vec3f(1.0), hue, amount), vec3f(0.0), vec3f(1.0));
}

// The painted colour of a cloud seen along `dir`, at cosine `cos_sun` to
// the sun, sitting `u` along the ramp: the item's three tones, the lit one
// warmed by the sky's glow (the cube's brightest lobe, else the item's
// sun) on the side facing the sun, the shadow one cooled by the painted
// sky opposite the sun (else the item's `ambient`) on the far side, by the
// item's `side`.
fn painted(u: f32, dir: vec3f, cos_sun: f32) -> vec3f {
    let facing = 0.5 + 0.5 * clamp(cos_sun, -1.0, 1.0);
    let away_dir = normalize(vec3f(-to_sun().xy, 0.0) + vec3f(0.0, 0.0, 0.3));
    let warm = select(hue_of(cp.sun_light.rgb), hue_of(sqrt(sky.sun_hue.rgb)), sky_valid());
    let cool = select(hue_of(sqrt(cp.ambient.rgb)), hue_of(sky_at(away_dir)), sky_valid());
    let lit = tinted(cp.lit_tone.rgb, warm, cp.extra.y * facing);
    let shadow = tinted(cp.shadow_tone.rgb, cool, cp.extra.y * (1.0 - facing));
    return ramp(u, shadow, cp.mid_tone.rgb, lit);
}

// The volumetric layer's share of the sky at elevation sine `up`: with the
// crossfade on, none below the blend band, all above it, as the painted
// layers fade the other way (`sky_clouds::painted_share`, `xps_sky_fade`);
// off, all of it.
fn volume_share(up: f32) -> f32 {
    if cp.blend.z < 0.5 {
        return 1.0;
    }
    return smoothstep(cp.blend.x, max(cp.blend.y, cp.blend.x + 1e-4), up);
}

// The edge erosion: a finer octave of the detail (`e`, the edge noise's
// texel: its billows turned inside out into wisps, and its fibres) eats
// `strength` of a cloud `c` by how thin it is there (`(1 - c)^EDGE_REACH`:
// a rim frays, a core of 1 keeps its shape), and more low in its own
// cloud (`hn`) than at its top, so a base trails wisps and a top keeps
// its billows.
const EDGE_REACH: f32 = 0.5;
fn edge_erode(c: f32, e: vec4f, hn: f32, strength: f32) -> f32 {
    let wisps = 1.0 - stretched(e.r * 0.42 + e.g * 0.34 + e.b * 0.24);
    let fibres = stretched(e.a * 0.5 + e.g * 0.3 + e.b * 0.2);
    let strands = mix(wisps, fibres, 0.4);
    let thin = pow(max(1.0 - c, 0.0), EDGE_REACH);
    let amount = strength * strands * thin * mix(1.0, 0.6, clamp(hn, 0.0, 1.0));
    return clamp(remap(c, amount, 1.0, 0.0, 1.0), 0.0, 1.0);
}

// The density's share by the coverage `kept` (the weather's coverage times
// the profile) for a thinning `thin`: where little is kept (a sheet's rim,
// a small cloud, the top of the profile) the cloud is thinner, so thin
// cloud is see-through and only the fuller banks are solid.
fn thinned(kept: f32, thin: f32) -> f32 {
    return mix(1.0, smoothstep(0.0, 0.9, kept), thin);
}

// World `xy` in the wind's frame (along, across), squeezed along the wind
// by `by`, so the noise is drawn out `by` times along it.
fn along_wind(xy: vec2f, by: f32) -> vec2f {
    let a = vec2f(cos(cp.ray_x.w), sin(cp.ray_x.w));
    return vec2f(dot(xy, a) / by, a.x * xy.y - a.y * xy.x);
}

// The coverage of one weather field, 0 to 1: the field above a threshold
// the layer's `coverage` sets, so about that share of it is cloud, rising
// over `ramp`.
fn coverage(layer: f32, weather: f32, ramp: f32) -> f32 {
    let lo = 1.0 - layer * 1.15;
    // The low end leaves only specks of the shape: it is clear.
    return max(smoothstep(lo, lo + ramp, weather) - 0.2, 0.0) / 0.8;
}

// The decks' coverage, 0 to 1, from the weather's broad field (spread
// about 0.5): full over the share of it the layer's `coverage` names,
// ramping in over 0.2 of the field at the sheets' rims.
fn sheet_coverage(layer: f32, weather: f32) -> f32 {
    let mid = 0.5 + (0.5 - layer) * 0.5;
    return smoothstep(mid - 0.1, mid + 0.1, weather);
}

// The weather at a point for a layer of `coverage` and `deck` (0 towers to
// 1 decks): the coverage (x), the cloud's top (y) and how much of a deck it
// is (z, `flat`). Towers come from the weather's cells (r); a deck from its
// broad field (a), wide sheets with gaps whose rims ramp in slowly, at
// full strength from `deck` 0.5 (a higher `deck` thins the towers). Where
// a deck covers the point it is a deck; in its gaps the towers stand, so
// towers rise where the coverage is low. `mask` is the sky's painted cloud
// layer there: its cover (x) and its weight (y, the item's `paint_shape`
// where the paint cube holds a painting). By that weight the painted
// cover stands in for the sheets' broad field and the towers go, so the
// painting places the cloud and the shape noise is its pattern, as a
// painted layer's mask and tile.
// The towers' field of a weather texel: its cells, gathered by the broad
// field.
fn gathered(w: vec4f) -> f32 {
    return w.r + GATHER * (w.a - 0.5) + 0.06;
}

// How much of a closed, unpainted deck the layer is: an overcast, with a
// body under its noise and no towers in it. 0 for a veil with gaps and for
// a painted sky.
fn closed_deck(layer: f32, deck: f32, k: f32) -> f32 {
    return deck * smoothstep(0.75, 1.0, layer) * (1.0 - k);
}

fn masked_weather(layer: f32, deck: f32, kind: f32, w: vec4f, mask: vec2f) -> vec3f {
    let k = clamp(mask.y, 0.0, 1.0);
    let shut = closed_deck(layer, deck, k);
    let towers = coverage(layer * (1.0 - 0.5 * deck), gathered(w), 0.34) * (1.0 - k) * (1.0 - shut);
    let field = max(sheet_coverage(layer, w.a), DECK_THIN * shut);
    let sheet = mix(field, mask.x, k);
    let cover = max(towers, mix(field * min(2.0 * deck, 1.0), mask.x, k));
    let flat = deck * (1.0 - smoothstep(-0.2, 0.2, towers - sheet));
    let top = mix(cloud_top(cloud_kind(kind, w.g), w.b), mix(deck_top(w.b), 0.55 + 0.45 * w.b, shut), flat);
    return vec3f(cover, top, flat);
}

// The procedural weather alone (`masked_weather` with no painted mask).
fn weather_cloud(layer: f32, deck: f32, kind: f32, w: vec4f) -> vec3f {
    return masked_weather(layer, deck, kind, w, vec2f(0.0));
}

// ---------------------------------------------------------------- the painted mask
// `clouds::light` holds the same on the CPU, under test.

// The painted mask's weight: the item's `paint_shape` where the paint cube
// holds painted cloud, else 0 (the procedural weather places the cloud).
fn paint_weight() -> f32 {
    return cp.paint_map.x * paint.v.w;
}

// The painted value at a point over the painting's `typical` cloud (1 at a
// typical cloud): the painting's light there `m` (premultiplied luma) plus
// `detail` of its fine texture (`m` over its blurred value), times `gain`.
fn paint_value(m: f32, blurred: f32, typical: f32, gain: f32, detail: f32) -> f32 {
    let v = m + detail * (m - blurred);
    return max(gain * v / max(typical, 1e-3), 0.0);
}

// The cumulative share of the painting's histogram (`PaintStats.cdf`) at
// bin `b`.
fn paint_cdf(b: u32) -> f32 {
    return paint.cdf[b / 4u][b % 4u];
}

// The rank of a painted value `r` (over the typical cloud) among the
// painting's cloudy directions, 0 to 1: the histogram's cumulative share,
// linear within a bin.
fn paint_rank(r: f32) -> f32 {
    let x = clamp(r, 0.0, PAINT_BIN_TOP) * f32(PAINT_BINS) / PAINT_BIN_TOP;
    let b = min(u32(x), PAINT_BINS - 1u);
    let below = select(0.0, paint_cdf(max(b, 1u) - 1u), b > 0u);
    return mix(below, paint_cdf(b), clamp(x - f32(b), 0.0, 1.0));
}

// The painted cover at rank `rank` in its painting: clear below the
// `clear` share (times `spread`), rising over PAINT_EDGE of the ranks to
// the plateau's low end, `mean` at the median, the plateau's high end
// PAINT_EDGE short of the `opaque` share (times `spread`), and PAINT_MAX
// over it. The plateau runs PAINT_PLATEAU_LOW to PAINT_PLATEAU_HIGH times
// the mean at `spread` 1 and is the mean alone at 0; so most of the
// painted cloud is near the mean whatever the painting's own histogram,
// with patches from full to clear.
fn paint_opacity(rank: f32, mean: f32, spread: f32, clear: f32, opaque: f32) -> f32 {
    let s = clamp(spread, 0.0, 1.0);
    let m = clamp(mean, 0.02, 0.95);
    let c = clamp(clear, 0.0, 0.3) * s;
    let o = clamp(opaque, 0.0, 0.3) * s;
    let lo = m * mix(1.0, PAINT_PLATEAU_LOW, s);
    let hi = min(m * mix(1.0, PAINT_PLATEAU_HIGH, s), PAINT_MAX);
    let top = mix(hi, PAINT_MAX, s);
    let f = clamp(rank, 0.0, 1.0);
    if f <= c {
        return 0.0;
    }
    if f >= 1.0 - o {
        return top;
    }
    if f < c + PAINT_EDGE {
        return lo * smoothstep(c, c + PAINT_EDGE, f);
    }
    if f < 0.5 {
        return mix(lo, m, (f - c - PAINT_EDGE) / max(0.5 - c - PAINT_EDGE, 1e-4));
    }
    let knee = 1.0 - o - PAINT_EDGE;
    if f < knee {
        return mix(m, hi, (f - 0.5) / max(knee - 0.5, 1e-4));
    }
    return mix(hi, top, smoothstep(knee, 1.0 - o, f));
}

// A painted value's cover (`paint_value`, `paint_rank`, `paint_opacity`):
// none at or under PAINT_CLEAR of the typical cloud, so clear sky stays
// clear and the march strides over it.
fn paint_alpha(r: f32) -> f32 {
    if r <= PAINT_CLEAR {
        return 0.0;
    }
    return paint_opacity(paint_rank(r), cp.paint_form.x, cp.paint_form.y, cp.paint_look.x, cp.paint_look.y);
}

// The share of its own top the sheet keeps under the painted mask, by the
// blurred painting's cover `alpha`: with `height` 1, PAINT_LOW_TOP where
// the painting is thin and all of it where it is full (0.6 and over), so
// the sheet is deepest in a painted bank's middle; with `height` 0 all of
// it everywhere.
fn paint_top(alpha: f32, height: f32) -> f32 {
    return mix(1.0, mix(PAINT_LOW_TOP, 1.0, smoothstep(0.0, 0.6, alpha)), height);
}

// The density's scale by the elevation's sine `up` from the map's origin,
// with the item's slant `slant`: at 1 a ray from the origin through the
// slab at any elevation meets the painted column's optical depth (the
// slab's `1 / sin` length taken out), so the painting's opacity holds from
// the zenith to the horizon; at 0 the slab's own physical depth.
fn paint_slant(up: f32, slant: f32) -> f32 {
    return mix(1.0, max(up, PAINT_MIN_SINE), clamp(slant, 0.0, 1.0));
}

// The painted mask at world point `w` for a footprint of `foot` world
// units: its cover (x), the blurred painting's cover (y, the sheet's top)
// and the density's scale (z, `paint_slant`). The paint cube is read along
// the direction from the map's origin to `w` itself, so the mask stands
// where the sky paints it at every height and elevation; at the cube's
// level for the footprint, carved by the painting's fine texture
// (`paint_value`, `paint_alpha`). 0 where there is no mask.
fn paint_at(w: vec3f, foot: f32) -> vec4f {
    if paint_weight() <= 0.0 {
        return vec4f(0.0);
    }
    let len = max(length(w), 1.0);
    let dir = w / len;
    if dir.z <= 0.0 {
        return vec4f(0.0);
    }
    let lod = max(log2(max(foot / (len * max(cp.paint_form.z, 1e-6)), 1e-4)), 0.0);
    let at = vec3f(dir.xy, -dir.z);
    let m = luma_of(textureSampleLevel(paint_cube, edge_smp, at, lod).rgb);
    let blurred = luma_of(textureSampleLevel(paint_cube, edge_smp, at, lod + PAINT_BLUR).rgb);
    let alpha = paint_alpha(paint_value(m, blurred, paint.v.x, cp.paint_map.y, cp.paint_map.z));
    if alpha <= 0.0 {
        return vec4f(0.0);
    }
    let broad = paint_alpha(paint_value(blurred, blurred, paint.v.x, cp.paint_map.y, 0.0));
    return vec4f(alpha, broad, paint_slant(dir.z, cp.paint_form.w), 0.0);
}

// ---------------------------------------------------------------- march

fn height_of(z: f32) -> f32 {
    return (z - cp.layer.x) / max(cp.layer.y - cp.layer.x, 1e-3);
}

// The angle a march texel spans, radians: a ray's footprint grows by it
// per unit of distance.
fn cone() -> f32 {
    return length(cp.ray_y.xyz) * 2.0 * cp.march.x / max(cp.rect.w, 1.0);
}

// The mip level of a volume of `texels` a side tiling every `1 / inv_size`
// world units for a footprint of `foot` world units.
fn lod_of(foot: f32, inv_size: f32, texels: f32) -> f32 {
    return max(log2(max(foot * inv_size * texels, 1e-4)), 0.0);
}

// How much of the cloud `cloud_in` builds: the shape alone (SHAPE, the
// coarse steps' test: never zero where the eroded cloud is not), the shape
// eroded by the detail's mean (SHADE, the light's march), or by the detail
// itself (FINE).
const SHAPE: i32 = 0;
const SHADE: i32 = 1;
const FINE: i32 = 2;
// FINE and the edge noise: the view's own samples.
const EDGE_FINE: i32 = 3;

// The most a cloud's own base stands over the layer's, a share of the layer.
const BASES: f32 = 0.22;
// The light left at a point the detail has cut down to, well inside the
// uncut lump: a crevice.
const CREVICE: f32 = 0.62;
// The same in a layer of towers, and HOLLOW's.
const TOWER_CREVICE: f32 = 0.8;
const TOWER_HOLLOW: f32 = 0.72;
// Below BASE_SHARE of its own height a tower is about its slice there drawn
// straight down, so the base cuts it wide and not to a point.
const BASE_SHARE: f32 = 0.14;
// A base hangs in lumps: HANG is the most the broad ones lift it, RAG the
// small ones (shares of the cloud's height), FRAY what the detail eats of it.
// A hollow between lumps keeps HOLLOW of the light.
const HANG: f32 = 0.11;
const RAG: f32 = 0.05;
const FRAY: f32 = 0.55;
const HOLLOW: f32 = 0.5;
// What a lump that hangs out of a tower's base has more of the light from
// below than the hollows beside it, in the sun's hue: the ground it sees all
// round is lit by the sun. So an underside is no flat grey. A layer of banks
// has none (`towering`): its form is the shade under it.
const HUNG_LIGHT: f32 = 1.2;
// The same under a roll or a patch with sky beside it, whose base is flat:
// its relief is the light's alone, the more the thicker it is (SHEET_THICK of
// the optical depth over the point). A thin sheet has none.
const SHEET_HOLLOW: f32 = 0.35;
const SHEET_THICK: f32 = 0.3;
// How far the shape leans a tower's thin rim, so it is no upright wall.
const LEAN: f32 = 0.5;
// How much faster the shape goes by upwards than across in a layer of towers
// (`towering`). Such a cloud is less than one lump of the shape high, so
// without it a lump goes through it from the base to the top as an upright
// column. A low, long or flat bank is broad and soft: its shape goes by alike.
const UPRIGHT: f32 = 2.4;
// The weather is looked up so far aside (shape tiles), one way and the other,
// as the shape at CELL_FINE of its scale and level CELL_MIP says, so that no
// cell of it has a straight side: BANK_ in a layer of banks, CELL_ in one of
// towers.
const BANK_PUSH: f32 = 0.18;
const BANK_FINE: f32 = 1.1;
const CELL_PUSH: f32 = 0.28;
const CELL_FINE: f32 = 2.0;
const CELL_MIP: f32 = 1.0;
// The sun's light over the sky's.
const SUNLIT: f32 = 2.0;
// A closed deck: its body under the noise, the light under its rolls and its
// thin places, and how far its light is the sun's hue alone.
const DECK_BODY: f32 = 0.65;
const ROLL_DARK: f32 = 0.62;
const ROLL_LIGHT: f32 = 1.3;
const DECK_WHITE: f32 = 0.85;

// How much the layer is one of towers, 0 to 1: deep for its shape's size, of a
// heaped type and not drawn out along the wind (`light::towering`). 0 is a
// layer of low, long or flat banks.
fn towering() -> f32 {
    let deep = smoothstep(0.35, 0.45, (cp.layer.y - cp.layer.x) * cp.scale.x);
    let heaped = smoothstep(0.5, 0.55, cp.sun_light.w);
    return deep * heaped * (1.0 - smoothstep(1.25, 1.75, cp.ray0.w));
}

fn footed(hn: f32) -> f32 {
    let d = hn - BASE_SHARE;
    return 0.5 * (hn + BASE_SHARE + sqrt(d * d + 0.003));
}

// How far up its lumps a base is at a larger sample: 0 hangs lowest, 1 is a
// hollow.
fn hang(big: vec4f) -> f32 {
    return smoothstep(0.35, 0.65, big.g * 0.3 + big.b * 0.4 + big.a * 0.3);
}

// How much of a closed deck this layer is.
fn closed() -> f32 {
    return closed_deck(cp.layer.z, cp.march.w, paint_weight());
}

// The larger sample a coarse step takes in place of a fetch: the most
// coverage and no curl.
const NO_LARGE: vec4f = vec4f(1.0, 0.5, 0.5, 0.5);

// The weather at a point: its coverage, the cloud's top and how much of a
// deck it is (`c`, `masked_weather`), and the density's scale there (`s`:
// 1, or the painted mask's slant, `paint_slant`), and its own base over the
// layer's (`base`, a share of the layer).
struct Weather {
    c: vec3f,
    s: f32,
    base: f32,
};

// The share of its top a cloud keeps under coverage `cover`: little cover
// is a low cloud, not a thin tall one, so its rims round off.
fn rim_top(cover: f32, flat: f32) -> f32 {
    return mix(mix(0.3, 1.0, smoothstep(0.3, 1.0, cover)), 1.0, flat);
}

// How far a cloud's own base stands over the layer's, by the weather's type.
fn base_of(kind: f32, flat: f32) -> f32 {
    return BASES * smoothstep(0.35, 0.65, kind) * (1.0 - flat);
}

// The weather at world point `w` for a footprint of `foot` world units:
// the procedural weather under the painted mask (`masked_weather`,
// `paint_at`), its top lowered where the painting is thin (`paint_top`),
// ending with the distance across the ground from the eye
// (`distance_cover`). Clear, with no weather fetch, past that distance
// and where a whole mask (`paint_shape` 1) paints no cloud.
fn weather_at(w: vec3f, foot: f32) -> Weather {
    let fade = distance_cover(length(w.xy - cp.eye.xy), cp.depth.z);
    let k = paint_weight();
    var p = vec4f(0.0);
    if k > 0.0 && fade > 0.0 {
        p = paint_at(w, foot);
    }
    if fade <= 0.0 || (k >= 1.0 && p.x <= 0.0) {
        return Weather(vec3f(0.0, 1.0, 0.0), 1.0, 0.0);
    }
    let place = along_wind(w.xy + cp.wind.xy, cp.ray0.w);
    var push = vec2f(0.0);
    // Sheets and whole masks have no upright sides to break.
    if cp.march.w < 1.0 && k < 1.0 {
        push = textureSampleLevel(shape_tex, tile_smp, vec3f(place, w.z) * cp.scale.x * mix(BANK_FINE, CELL_FINE, towering()), CELL_MIP).gb - 0.5;
    }
    let weather = textureSampleLevel(weather_tex, tile_smp, place * cp.scale.z + push * mix(BANK_PUSH, CELL_PUSH, towering()) * cp.scale.z / cp.scale.x, 0.0);
    let c = masked_weather(cp.layer.z, cp.march.w, cp.sun_light.w, weather, vec2f(p.x, k));
    let base = base_of(weather.g, c.z);
    let top = min(c.y * rim_top(c.x, c.z), 1.0 - base) * mix(1.0, paint_top(p.y, cp.paint_map.w), k);
    let scale = select(1.0, mix(1.0, p.z, k), p.x > 0.0);
    return Weather(vec3f(c.x * fade, top, c.z), scale, base);
}

// World point `w` in the shape's tiles (in the wind's frame).
fn shape_pos(w: vec3f) -> vec3f {
    return vec3f(along_wind(w.xy + cp.wind.xy, cp.ray0.w), w.z) * cp.scale.x;
}

// The larger shape sample at world point `w` for a footprint of `foot`
// world units (`cloud_in`'s `big`).
fn large_at(w: vec3f, foot: f32) -> vec4f {
    let lod = lod_of(foot, cp.scale.x * LARGE, f32(textureDimensions(shape_tex).x));
    return textureSampleLevel(shape_tex, tile_smp, shape_pos(w) * LARGE + LARGE_OFFSET, lod);
}

// The cloud at world point `w` (x) and the point's height in its own cloud
// (y, 0 base, 1 top), with the uncut lump (z) and how deep in a hollow of
// its base the point is (w), under the weather `wc` (`weather_at`) and the larger
// shape sample `big` (`large_at`), built to `detail`, for a footprint of
// `foot` world units (the volumes' mip levels); `near` is the detail's
// share (0 beyond DETAIL_REACH of the reach: its mean, no fetch): the
// shaped cloud (`shaped_cloud`) at the weather's density scale. Zero
// outside the layer and in clear sky.
fn cloud_in(w: vec3f, wc: Weather, big: vec4f, detail: i32, foot: f32, near: f32) -> vec4f {
    let c = shaped_cloud(w - vec3f(0.0, 0.0, wc.base * (cp.layer.y - cp.layer.x)), wc.c, big, detail, foot, near);
    return vec4f(c.x * wc.s, c.yzw);
}

// The cloud at world point `w` (`cloud_in`) under the weather `wc`
// (coverage, top, deck): the shape noise cut by the coverage, eroded by
// the detail.
fn shaped_cloud(w: vec3f, wc: vec3f, big: vec4f, detail: i32, foot: f32, near: f32) -> vec4f {
    let whole = height_of(w.z);
    let cover = wc.x;
    let shut_layer = closed();
    // A veil with gaps keeps its even base.
    let hangs = 1.0 - wc.z * (1.0 - shut_layer);
    // A coarse step sees the lowest base there may be.
    let hung = select(hang(big), 0.0, detail == SHAPE);
    let lift = HANG * hangs * hung * wc.y;
    let h = whole - lift;
    let top = wc.y - lift;
    if cover <= 0.0 || h <= 0.0 || h >= top {
        return vec4f(0.0);
    }
    let hn = h / top;
    let own = mix(footed(hn) * mix(1.0, UPRIGHT, towering()), hn, wc.z);
    let p = shape_pos(vec3f(w.xy, cp.layer.x + (cp.layer.y - cp.layer.x) * top * own));
    let curl = vec3f(big.g - 0.5, big.b - 0.5, 0.0) * cp.eye.w * SHAPE_CURL;
    let shape_lod = lod_of(foot, cp.scale.x, f32(textureDimensions(shape_tex).x));
    let s = textureSampleLevel(shape_tex, tile_smp, p + curl, shape_lod);
    let rag = select(stretched(s.b * 0.55 + s.a * 0.45), 0.0, detail == SHAPE);
    let hb = max(h - RAG * hangs * rag * top * (1.0 - hn), 0.0);
    let hollow = (0.6 * hung + 0.4 * rag) * mix(1.0 - smoothstep(0.1, 0.5, hn), 1.0, wc.z);
    let shut = shut_layer * wc.z * smoothstep(0.1, 0.7, cover - 0.45 * stretched(s.g * 0.6 + s.b * 0.4) * (1.0 - cover));
    let lean = 1.0 - LEAN * stretched(s.g * 0.5 + s.b * 0.5) * (1.0 - cover) * (1.0 - wc.z);
    let scaled = cover * lean * mix(large_scale(big), 1.0, shut);
    let veil = mix(1.0, smoothstep(0.0, 0.9, cover) * mix(0.35, 1.0, shut), wc.z * shut_layer);
    let thin = veil * thinned(scaled * height_gradient(hb, top, cp.ray_y.w, wc.z), cp.shape2.z);
    var c = shape_cloud(s, scaled, top, hb, cp.ray_y.w, wc.z);
    c = max(c, shut * DECK_BODY * (0.8 + 0.4 * s.g) * height_gradient(hb, top, cp.ray_y.w, wc.z));
    if detail == SHAPE || c <= 0.0 {
        return vec4f(soften(c) * thin, hn, c, hollow);
    }
    let lump = c;
    var d = vec4f(0.5);
    if detail >= FINE && near > 0.0 {
        // The detail, drawn out along the wind by the item's `streak` and
        // curled by the shape's Worley octaves, so the frayed edges swirl
        // into strands streaming downwind; past DETAIL_REACH its mean.
        let fine_curl = vec3f(s.g - 0.5, s.b - 0.5, 0.0) * cp.eye.w;
        let pd = vec3f(along_wind(w.xy + cp.wind.xy * 1.5, cp.shape2.y), w.z) * cp.scale.y + fine_curl;
        let detail_lod = lod_of(foot, cp.scale.y, f32(textureDimensions(detail_tex).x));
        d = mix(vec4f(0.5), textureSampleLevel(detail_tex, tile_smp, pd, detail_lod), near);
    }
    // SHADE: the detail's mean in place of its texel, so the light sees the
    // eroded cloud's extent and a rim the detail has thinned is lit through
    // (the silver lining), without a fetch.
    let fray = stretched(d.r * 0.4 + d.g * 0.35 + d.b * 0.25);
    let low = 1.0 - smoothstep(0.05, 0.3, hn);
    c = clamp(remap(c, FRAY * hangs * fray * low * (1.0 - 0.7 * wc.z), 1.0, 0.0, 1.0), 0.0, 1.0);
    let pit = min(hollow + 0.5 * fray * low, 1.0);
    c = erode(c, d, hn, cp.scale.w * (1.0 - 0.6 * shut), cp.ray_y.w);
    if detail == EDGE_FINE && near > 0.0 && c > 0.0 && cp.shape2.x > 0.0 {
        // The edge noise: the detail again at `cp.shape2.w` of its size,
        // drawn out and curled as the detail, eating the thin parts.
        let inv = cp.scale.y / max(cp.shape2.w, 0.05);
        let pe = vec3f(along_wind(w.xy + cp.wind.xy * 2.0, cp.shape2.y), w.z) * inv + vec3f(d.g - 0.5, d.b - 0.5, 0.0) * 0.3 + EDGE_OFFSET;
        let edge_lod = lod_of(foot, inv, f32(textureDimensions(detail_tex).x));
        let e = mix(vec4f(0.5), textureSampleLevel(detail_tex, tile_smp, pe, edge_lod), near);
        c = edge_erode(c, e, hn, cp.shape2.x * near * (1.0 - 0.6 * shut));
    }
    return vec4f(soften(c) * thin, hn, lump, pit);
}

// How far the light march goes: the layer's thickness along a sun of
// elevation sine `up` (from below as from above).
fn light_reach(thickness: f32, up: f32) -> f32 {
    return thickness / clamp(abs(up), LIGHT_LOW, 1.0);
}

// The optical depth from `w` towards the sun `sun`, at the full extinction
// (the multiple-scattering octaves stand in for the light that gets
// through): LIGHT_STEPS samples over `light_reach`, each LIGHT_GROWTH
// times the last, so a cloud shades its own base and the far side of its
// billows whatever its depth. The first FINE_LIGHT are the cloud with its
// detail (at the detail's share `near`), so the strands the eye sees shade
// themselves; the rest the shape eroded by the detail's mean. The near
// samples take the weather `wc` of the point itself; from OWN_WEATHER on
// they span more than a cloud under a low sun and read their own. All take
// the larger sample `big` of the point.
fn light_depth(w: vec3f, sun: vec3f, wc: Weather, big: vec4f, foot: f32, near: f32) -> f32 {
    let reach = light_reach(cp.layer.y - cp.layer.x, sun.z);
    var len = reach * (LIGHT_GROWTH - 1.0) / (pow(LIGHT_GROWTH, f32(LIGHT_STEPS)) - 1.0);
    var od = 0.0;
    var at = 0.0;
    for (var i = 0; i < LIGHT_STEPS; i++) {
        let p = w + sun * (at + 0.5 * len);
        // Past the layer there is no more cloud.
        if p.z >= cp.layer.y || p.z <= cp.layer.x {
            break;
        }
        let detail = select(SHADE, FINE, i < FINE_LIGHT);
        let wide = max(foot, 0.5 * len);
        var weather = wc;
        if i >= OWN_WEATHER {
            weather = weather_at(p, wide);
        }
        od += cloud_in(p, weather, big, detail, wide, near).x * len;
        at += len;
        len *= LIGHT_GROWTH;
    }
    return od * cp.layer.w;
}

// The ray (unit along forward) through scene texel position `px`.
fn ray_at(px: vec2f) -> vec3f {
    let ndc = vec2f(2.0 * (px.x - cp.rect.x) / cp.rect.z - 1.0, 1.0 - 2.0 * (px.y - cp.rect.y) / cp.rect.w);
    return cp.ray0.xyz + ndc.x * cp.ray_x.xyz + ndc.y * cp.ray_y.xyz;
}

// The view depth of the surface a stored depth holds; sky is unbounded.
fn surface_t(stored: f32) -> f32 {
    if stored >= cp.depth.y {
        return FAR;
    }
    return stored * cp.depth.x;
}

// The `t` range of the ray from `z` with slope `dz` inside the slab
// between `bottom` and `top`; empty (x >= y) when it misses.
fn slab(z: f32, dz: f32, bottom: f32, top: f32) -> vec2f {
    if abs(dz) < 1e-6 {
        if z >= bottom && z <= top {
            return vec2f(0.0, FAR);
        }
        return vec2f(1.0, 0.0);
    }
    let a = (bottom - z) / dz;
    let b = (top - z) / dz;
    return vec2f(max(min(a, b), 0.0), max(a, b));
}

// The hash in 0..1 of the ray's world direction, in cells of a march
// texel's angle (`cone`): each march texel its own value, and both eyes
// see one cloud point along almost one direction, so they get one value.
fn direction_hash(dir: vec3f, seed: u32) -> f32 {
    let cell = vec3i(floor(dir / max(cone(), 1e-5)));
    return unit(hash3(bitcast<vec3u>(cell), seed));
}

// The march's dither in 0..1: a lattice over the ray's world direction in
// cells of a march texel's angle, so texels side by side start evenly apart
// and the resolve's tent adds them up, moved on by the golden ratio each time
// the texel is marched (every fourth frame).
fn dither(dir: vec3f) -> f32 {
    let cell = fract(floor(dir / max(cone(), 1e-5)) * DITHER);
    return fract(cell.x + cell.y + cell.z + floor(cp.depth.w * 0.25) * 0.61803398875);
}

// The steps of a lattice that fills three dimensions evenly.
const DITHER: vec3f = vec3f(0.8191725, 0.6710436, 0.5497005);

struct Marched {
    @location(0) colour: vec4f,
    @location(1) front: f32,
};

fn nothing() -> Marched {
    return Marched(vec4f(0.0, 0.0, 0.0, 1.0), FAR);
}

// The volumetric layer along the ray through scene texel `px`.
fn march_layer(px: vec2f, stored: f32) -> Marched {
    let d = ray_at(px);
    let len = length(d);
    let dir = d / len;
    let reach = cp.depth.z;
    var r = slab(cp.eye.z, d.z, cp.layer.x, cp.layer.y);
    // The coverage is gone COVER_FADE_END of the reach across the ground
    // (`distance_cover`): the march ends there, behind the last cloud.
    let across = max(length(d.xy), 1e-6);
    r.y = min(r.y, min(surface_t(stored), min(reach / len, COVER_FADE_END * reach / across)));
    if r.x >= r.y {
        return nothing();
    }
    // Fine steps where there is cloud, COARSE times longer in clear sky:
    // a coarse step that lands in cloud backs up one and goes on fine, and
    // EMPTY_RUN fine steps without cloud go back to coarse. A step is the
    // item's shortest or `growth` of the distance, whichever is longer, and
    // the growth stops at an ACROSS'th of the ray's way through the layer.
    // Nothing goes back over ground searched already (`done`).
    let dt0 = cp.march.z / len;
    let spread = cone();
    let sun_dir = to_sun();
    let cos_sun = dot(dir, sun_dir);
    // The sun's light on this ray's clouds, from one direction whatever
    // the painted sky behind them; the sky's light from above and the
    // light from below, each the sky cube's about this ray's clouds.
    let sun_light = sun_colour();
    let sky_lit = sky_light_at(dir);
    let ground = ground_light_at(dir);
    // The light a point of this ray gets with no cloud round it: the sun
    // through no depth, the whole sky from above. A step's light over it
    // (plus the step's own bounce) is how lit the step is, which picks
    // its place on the painted ramp.
    let tower = towering();
    let open_sun = luma_of(sun_light) * sun_scatter(0.0, cos_sun, cp.light2.y, cp.light2.w, 1.0, tower);
    let open_sky = luma_of(sky_lit);
    let ground_luma = luma_of(ground);
    let overcast = closed();
    let sun_hue = sqrt(hue_of(sun_light));
    let detail_reach = DETAIL_REACH * reach;
    let widest = (r.y - r.x) / ACROSS;
    let growth = mix(BANK_GROWTH, DT_GROWTH, max(tower, overcast));
    var t = r.x + max(dt0, min(r.x * growth, widest)) * COARSE * dither(dir);
    var coarse = true;
    var empty = 0;
    var trans = 1.0;
    var light = vec3f(0.0);
    var lit = 0.0;
    var front = 0.0;
    var done = r.x;
    // The step's share of a fine one, 0 in clear sky; the halvings left to
    // the face between `clear` and `solid`.
    var part = 0.0;
    var seek = 0;
    var clear = 0.0;
    var solid = 0.0;
    for (var i = 0; i < MAX_STEPS; i++) {
        if trans <= cp.march.y * 1.001 || t >= r.y {
            break;
        }
        let dt = max(dt0, min(t * growth, widest));
        let w = cp.eye.xyz + d * t;
        let dist = t * len;
        let foot = max(dist * spread, FOOT_STEP * dt * len);
        let wc = weather_at(w, foot);
        if coarse {
            let big = dt * COARSE;
            if wc.c.x <= 0.0 {
                // Clear weather: it changes slowly, so a longer stride.
                t += big * CLEAR_STRIDE;
            } else if cloud_in(w, wc, NO_LARGE, SHAPE, foot, 0.0).x > 0.0 {
                coarse = false;
                empty = 0;
                part = 0.0;
                // At ground searched already the fine steps start as the ray's
                // own dither says, or every ray of a row would start alike.
                t = select(t - big, done + dt * dither(dir), t - big < done);
            } else {
                t += big;
            }
            continue;
        }
        let large = large_at(w, foot);
        let near = 1.0 - smoothstep(0.75 * detail_reach, detail_reach, dist);
        let c = cloud_in(w, wc, large, EDGE_FINE, foot, near);
        if part <= 0.0 && (seek > 0 || c.x > 0.0) {
            if seek == 0 {
                seek = FACE_HALVINGS + 1;
                clear = done;
            }
            if c.x > 0.0 {
                solid = t;
            } else {
                clear = t;
            }
            seek -= 1;
            t = select(solid, 0.5 * (clear + solid), seek > 0);
            part = select(0.0, FACE_STEP, seek == 0);
            continue;
        }
        if c.x > 0.0 {
            empty = 0;
            let step = dt * part;
            part = min(part * FACE_GROWTH, 1.0);
            let sigma = c.x * cp.layer.w;
            let od = light_depth(w, sun_dir, wc, large, foot, near);
            let sun = sun_scatter(od, cos_sun, cp.light2.y, cp.light2.w, powder_dim(c.x, od, cos_sun, cp.light2.x), tower) + sun_through(od, cos_sun, cp.light2.w);
            // The sky's light, darker low in the layer, in a cloud's base
            // and under the cloud above; and the ground's bounce from below.
            let hl = height_of(w.z);
            // The way up to this cloud's top, and how full it is.
            let rise = (1.0 - c.y) * wc.c.y * (cp.layer.y - cp.layer.x);
            let above = cloud_in(w + vec3f(0.0, 0.0, AMBIENT_PROBE * rise), wc, large, SHADE, max(foot, 0.25 * rise), 0.0).x;
            let roof = 0.5 * (c.x + above) * rise * cp.layer.w;
            let lift = bounce(hl, cp.light2.z);
            let hung = tower * HUNG_LIGHT * (1.0 - smoothstep(0.05, 0.7, c.w)) * (1.0 - wc.c.z);
            let ambient = sky_lit * ambient_share(hl, c.y, cp.ambient.w, tower) * sky_occlusion(roof, tower) + (ground + ground_luma * sun_hue * hung) * lift;
            // Towers and thick rolls are darker in the hollows of their
            // base, a closed deck under its rolls.
            let even = wc.c.z * mix(1.0, overcast, 1.0 - exp(-SHEET_THICK * roof));
            let uneven = mix(1.0, mix(mix(HOLLOW, TOWER_HOLLOW, tower), SHEET_HOLLOW, wc.c.z), smoothstep(0.1, 0.9, c.w) * (1.0 - even)) * mix(1.0, mix(ROLL_DARK, ROLL_LIGHT, c.w), overcast * wc.c.z);
            let open = mix(1.0, mix(CREVICE, TOWER_CREVICE, tower), smoothstep(0.15, 0.75, c.z) * (1.0 - wc.c.z));
            let s = (SUNLIT * sun_light * sun + ambient) * open * uneven;
            // What comes through an overcast is the sun's, spread out.
            let shown = mix(s, luma_of(s) * sun_hue, DECK_WHITE * overcast * wc.c.z);
            let open_light = open_sun + open_sky + ground_luma * lift * (1.0 + hung);
            // Never below the floor: a wisp stays see-through.
            let tr = max(exp(-sigma * step * len), cp.march.y / trans);
            // Energy-conserving: what one step scatters, as the step's
            // own extinction lets it (albedo 1).
            light += trans * shown * (1.0 - tr);
            lit += trans * clamp(luma_of(s) / max(open_light, 1e-5), 0.0, 1.0) * (1.0 - tr);
            front += t * trans * (1.0 - tr);
            trans *= tr;
            t += step;
            done = t;
        } else {
            done = t;
            t += dt * EMPTY_STEP;
            part = 0.0;
            empty += 1;
            if empty >= EMPTY_RUN {
                coarse = true;
            }
        }
    }
    let white = white_of(luma_of(sun_light), open_sky, cp.light2.y);
    return marched(light, lit, front, trans, dir, len, cos_sun, white);
}

// The march's result from what it gathered along the ray `dir` (`len`
// long per unit of view depth, at cosine `cos_sun` to the sun): the light
// scattered to the eye, its lit share and its front's view depth (each
// summed by the cover it came with), and the transmittance left.
fn marched(light: vec3f, lit: f32, front: f32, trans: f32, dir: vec3f, len: f32, cos_sun: f32, white: f32) -> Marched {
    if trans >= 1.0 {
        return nothing();
    }
    let reach = cp.depth.z;
    // What the ray gathered, and the cover: whole where the march stopped at
    // its floor, so nothing behind a thick cloud shows through it.
    let gathered = max(1.0 - trans, 1e-4);
    let cover = min(gathered / (1.0 - cp.march.y), 1.0);
    let front_t = front / gathered;
    let dist = front_t * len;
    // The cloud's own colour (the light over its cover) through the
    // exposure and under the painted sky's cap, its luma squeezed towards
    // the middle tone's by the item's `contrast`; blended by the item's
    // `paint` to the painted tones at its place on the ramp. The haze takes
    // its share of that colour to the painted sky along the ray.
    let h = haze(dist, reach);
    let volumetric = squeeze(tone_capped(light / gathered, dir, white), luma_of(cp.mid_tone.rgb), cp.light3.z);
    let graded = mix(volumetric, painted(ramp_at(lit / gathered), dir, cos_sun), cp.light3.w);
    let colour = mix(graded, haze_colour(dir), h);
    // The cover also fades below the fade's elevation at the horizon, so
    // the painted horizon (its haze and mountains) stays, and over a sky
    // with painted cloud layers below the blend band, where they draw.
    let alpha = cover * smoothstep(0.0, max(cp.sun.w, 1e-3), abs(dir.z)) * volume_share(dir.z);
    if alpha <= 1e-4 {
        return nothing();
    }
    return Marched(vec4f(colour * alpha, 1.0 - alpha), front_t);
}

// The cirrus along a ray: its display colour, its alpha and its view depth.
struct Cirrus {
    colour: vec3f,
    alpha: f32,
    t: f32,
};

// The cirrus: a thin sheet of ice cloud at the item's `cirrus_altitude`,
// above the layer, where the ray `d` (unit along forward) crosses it
// before `stop` (the scene's surface). Its sheets are the weather map's
// broad field at CIRRUS_BROAD of its frequency, about the item's `cirrus`
// share of the sky; its streaks are the detail's fibres drawn out
// `cirrus_stretch` times along the wind, bent and hooked by the broader
// noises. Lit as a thin cloud: the sun evenly and through the phase (bright
// towards the sun) and the sky's light about it (`sky_light_at`), hazed and
// faded at the horizon as the layer is. It reaches twice the march's reach,
// being higher.
fn cirrus(d: vec3f, stop: f32) -> Cirrus {
    let none = Cirrus(vec3f(0.0), 0.0, FAR);
    let amount = cp.cirrus.x;
    let dz = cp.cirrus.y - cp.eye.z;
    if amount <= 0.0 || abs(d.z) < 1e-6 || d.z * dz <= 0.0 {
        return none;
    }
    let t = dz / d.z;
    if t >= stop {
        return none;
    }
    let len = length(d);
    let dir = d / len;
    let w = cp.eye.xyz + d * t;
    let dist = t * len;
    let reach = 2.0 * cp.depth.z;
    let across = length(w.xy - cp.eye.xy);
    let fade = (1.0 - smoothstep(0.5 * reach, reach, across)) * smoothstep(0.0, max(cp.sun.w, 1e-3), abs(dir.z)) * volume_share(dir.z);
    if fade <= 0.0 {
        return none;
    }
    let q = along_wind(w.xy + cp.wind.xy * 3.0, cp.cirrus.w) * cp.cirrus.z;
    let broad = textureSampleLevel(weather_tex, tile_smp, q * CIRRUS_BROAD + vec2f(0.61, 0.27), 0.0);
    let sheet = smoothstep(1.0 - amount, min(1.0 - amount + 0.45, 1.0), broad.a);
    if sheet <= 0.0 {
        return none;
    }
    let foot = dist * cone();
    let bent = vec2f(q.x, q.y + (broad.b + broad.g - 1.0) * CIRRUS_BEND);
    let a = textureSampleLevel(shape_tex, tile_smp, vec3f(bent * vec2f(1.7, 1.3), 0.37), lod_of(foot, cp.cirrus.z * 2.0, f32(textureDimensions(shape_tex).x)));
    let hook = vec2f(0.0, (a.g - 0.5 + (a.b - 0.5) * 0.4) * CIRRUS_HOOK);
    // The broad strands, then the fine ones across them.
    let fine_lod = lod_of(foot, cp.cirrus.z * 11.0, f32(textureDimensions(detail_tex).x));
    let wide = textureSampleLevel(detail_tex, tile_smp, vec3f(bent * vec2f(1.3, 3.0) + hook * 3.0, 0.71), max(fine_lod - 1.5, 0.0));
    let slant = vec2f(bent.x * 1.1 + bent.y * 0.5, bent.y * 11.0 - bent.x * 0.9);
    let fine = textureSampleLevel(detail_tex, tile_smp, vec3f(slant + hook * 11.0, 0.23), fine_lod);
    let bands = smoothstep(CIRRUS_LOW, CIRRUS_HIGH, a.r * 0.6 + wide.r * 0.4);
    let strands = smoothstep(0.25, 0.85, wide.b * 0.4 + fine.g * 0.25 + fine.a * 0.35);
    let deep = sheet * (CIRRUS_VEIL * sheet + bands * (0.25 + CIRRUS_STRANDS * strands * strands));
    let alpha = CIRRUS_ALPHA * (1.0 - exp(-deep)) * fade;
    if alpha <= 1e-4 {
        return none;
    }
    let cos_sun = dot(dir, to_sun());
    let sky_lit = sky_light_at(dir);
    let light = sun_colour() * (CIRRUS_SUN + phase_k(cos_sun, 0.7, cp.light2.w)) + sky_lit + ground_light_at(dir) * 0.2;
    // One octave: a thin sheet scatters the sun's light once.
    let white = white_of(luma_of(sun_colour()), luma_of(sky_lit), 0.0);
    let h = haze(dist, reach);
    let colour = mix(tone_capped(light, dir, white), haze_colour(dir), h);
    return Cirrus(colour, alpha, t);
}

// The layer along the ray through scene texel `px`, over the cirrus
// above it: the layer's light, then the cirrus's through what the layer
// lets by.
fn march(px: vec2f, stored: f32) -> Marched {
    let layer = march_layer(px, stored);
    let ci = cirrus(ray_at(px), surface_t(stored));
    if ci.alpha <= 0.0 {
        return layer;
    }
    let rgb = layer.colour.rgb + layer.colour.a * ci.colour * ci.alpha;
    let front = select(layer.front, ci.t, layer.front >= FAR);
    return Marched(vec4f(rgb, layer.colour.a * (1.0 - ci.alpha)), front);
}

// The history texel of each 2x2 this frame marches: (0,0), (1,1), (1,0),
// (0,1) over four frames, the same in both eyes (the frame is the eye
// draw's, `Clock`).
fn march_phase() -> vec2i {
    let f = u32(cp.depth.w) % 4u;
    return vec2i(i32(f == 1u || f == 2u), i32(f == 1u || f == 3u));
}

// A history texel's place in the march target's texels (its marched
// texel's centre is that texel's centre), from its history coordinate `h`.
fn sparse_of(h: vec2f) -> vec2f {
    return (h + 1.0 - vec2f(march_phase())) * 0.5;
}

@fragment
fn fs_march(@builtin(position) pos: vec4f) -> Marched {
    let k = i32(cp.march.x);
    // This frame's texel of the 2x2 of history texels the march texel holds.
    let h = vec2i(floor(pos.xy)) * 2 + march_phase();
    if any(h >= vec2i(cp.sizes.xy)) {
        return nothing();
    }
    let origin = h * k;
    let centre = vec2f(origin) + 0.5 * cp.march.x;
    if centre.x < cp.rect.x || centre.y < cp.rect.y || centre.x > cp.rect.x + cp.rect.z || centre.y > cp.rect.y + cp.rect.w {
        return nothing();
    }
    // The farthest surface of the footprint: a tower's edge does not cut
    // the cloud behind it short; the composite hides it per pixel.
    let last = vec2i(textureDimensions(scene_depth)) - 1;
    var stored = 0.0;
    for (var j = 0; j < k; j++) {
        for (var i = 0; i < k; i++) {
            stored = max(stored, textureLoad(scene_depth, min(origin + vec2i(i, j), last), 0));
        }
    }
    return march(centre, stored);
}

// ---------------------------------------------------------------- resolve

// YCoCg: luma and two chroma axes, so the history's clamp keeps its hue
// (a per-channel RGB box lets a clamped colour drift green or magenta).
fn ycocg(c: vec3f) -> vec3f {
    return vec3f(dot(c, vec3f(0.25, 0.5, 0.25)), dot(c, vec3f(0.5, 0.0, -0.5)), dot(c, vec3f(-0.25, 0.5, -0.25)));
}

fn rgb_of(y: vec3f) -> vec3f {
    let t = y.x - y.z;
    return vec3f(t + y.y, y.x + y.z, t - y.y);
}

// How fast the tent over the march's texels falls with the square of their
// distance, and how far from its value towards their extremes the history may
// stand: a lone bright texel does not stay.
const TENT: f32 = 1.0;
const HELD: f32 = 0.6;
// Where the cloud stands still on the screen the history gathers many
// marches: it may stand STILL_ROOM further out of the texels about it (a thin
// rim one march meets and the next misses keeps its mean, and what came out
// from behind a tower does not), and each march counts for STILL_SHARE of its
// weight. All of it goes as the cloud moves from STILL to MOVING scene pixels a
// frame, and where the ray comes to the layer STILL_NEAR to STILL_FAR of the
// reach away: a march seldom meets the small cloud there, and one that does
// would stay as a speck.
const STILL: f32 = 0.5;
const MOVING: f32 = 2.0;
const STILL_ROOM: f32 = 0.35;
const STILL_SHARE: f32 = 0.45;
const STILL_NEAR: f32 = 0.2;
const STILL_FAR: f32 = 0.35;

@fragment
fn fs_resolve(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let q = vec2i(floor(pos.xy));
    // `tex_a` is the march: one texel of each 2x2 of the history.
    let dims = vec2i(textureDimensions(tex_a));
    let last = dims - 1;
    let s = sparse_of(vec2f(q));
    let m = clamp(vec2i(floor(s)), vec2i(0), last);
    let fresh = all(q == m * 2 + march_phase());
    // Where this texel's cloud (or, with none, the march's far end) was on
    // last frame's screen.
    let mine = vec2f(q * i32(cp.march.x)) + 0.5 * cp.march.x;
    let d = ray_at(mine);
    let world = cp.eye.xyz + d * min(textureLoad(dist_tex, m, 0).r, cp.depth.z / length(d));
    let clip = cp.prev * vec4f(world, 1.0);
    let ndc = clip.xy / max(clip.w, 1e-4);
    let px = vec2f(cp.rect.x + (ndc.x * 0.5 + 0.5) * cp.rect.z, cp.rect.y + (0.5 - ndc.y * 0.5) * cp.rect.w);
    let uv = px / (cp.march.x * cp.sizes.xy);
    let old = cp.wind.w >= 0.5 && clip.w > 1e-4 && all(uv >= vec2f(0.0)) && all(uv <= vec2f(1.0));
    let away = slab(cp.eye.z, d.z, cp.layer.x, cp.layer.y).x * length(d) / cp.depth.z;
    let still = select(0.0, (1.0 - smoothstep(STILL, MOVING, length(px - mine))) * (1.0 - smoothstep(STILL_NEAR, STILL_FAR, away)), old);
    // The march about this texel under a tent: its texels start their steps
    // evenly apart (`dither`), so their mean is a march of finer steps.
    var sum = vec4f(0.0);
    var weight = 0.0;
    var lo = vec4f(1e4);
    var hi = vec4f(-1e4);
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let n = textureLoad(tex_a, clamp(m + vec2i(i, j), vec2i(0), last), 0);
            let y = vec4f(ycocg(n.rgb), n.a);
            lo = min(lo, y);
            hi = max(hi, y);
            let off = vec2f(m + vec2i(i, j)) - s;
            let k = exp(-TENT * dot(off, off));
            sum += n * k;
            weight += k;
        }
    }
    let current = sum / weight;
    if !old {
        return current;
    }
    let here = vec4f(ycocg(current.rgb), current.a);
    let h = textureSampleLevel(tex_b, edge_smp, uv, 0.0);
    let was = vec4f(ycocg(h.rgb), h.a);
    let low = mix(here, lo, HELD);
    let high = mix(here, hi, HELD);
    // The two holds are mixed and not their boxes: a box between them would
    // hold a wisp's light and its cover apart, as a pale outline.
    let held = mix(clamp(was, low, high), clamp(was, low - STILL_ROOM, high + STILL_ROOM), still);
    let previous = vec4f(max(rgb_of(held.xyz), vec3f(0.0)), held.w);
    // A texel marched this frame takes the march at the history weight
    // (`cp.wind.z`); the rest at a quarter of it, so the history follows the
    // cloud between a texel's marches.
    let share = cp.wind.z * mix(1.0, STILL_SHARE, still);
    return mix(previous, current, select(0.25 * share, share, fresh));
}

// ---------------------------------------------------------------- shafts

// Where the sun's shafts are on the screen, from the march texel's centre
// toward the sun: the fade, the step between taps and the first tap. A
// zero fade: none.
struct ShaftLine {
    fade: f32,
    sun_dir: vec3f,
    sun_px: vec2f,
}

fn shaft_line() -> ShaftLine {
    let forward = cp.ray0.xyz / max(length(cp.ray0.xyz), 1e-6);
    let sun_dir = to_sun();
    let facing = dot(sun_dir, forward);
    let fade = smoothstep(0.1, 0.5, facing) * smoothstep(-0.02, 0.06, sun_dir.z) * cp.extra.x;
    if fade <= 0.0 {
        return ShaftLine(0.0, sun_dir, vec2f(0.0));
    }
    // The sun's place: its direction scaled to a unit component along
    // forward, less the centre ray, in ndc along the per-ndc rays.
    let s = sun_dir / facing - cp.ray0.xyz;
    let ndc = vec2f(dot(s, cp.ray_x.xyz) / dot(cp.ray_x.xyz, cp.ray_x.xyz), dot(s, cp.ray_y.xyz) / dot(cp.ray_y.xyz, cp.ray_y.xyz));
    let sun_px = vec2f(cp.rect.x + (ndc.x * 0.5 + 0.5) * cp.rect.z, cp.rect.y + (0.5 - ndc.y * 0.5) * cp.rect.w);
    return ShaftLine(fade, sun_dir, sun_px);
}

// The shafts' source at a march texel, once (into the march's colour,
// free after the resolve): the clear sky (the resolved transmittance) by
// the share of the texel's scene pixels that are sky, by the glow round
// the sun. The shafts' taps read it filtered, one fetch each, rather than
// the history, a full-resolution depth and the glow at every tap
// (docs/engine/native-render/post/clouds.md, "Shafts").
@fragment
fn fs_shaft_source(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let line = shaft_line();
    if line.fade <= 0.0 {
        return vec4f(0.0);
    }
    // A texel of the march's size spans 2x2 history texels.
    let q = vec2i(floor(pos.xy));
    let k = cp.march.x;
    let px = (vec2f(q) * 2.0 + 1.0) * k;
    let clear = textureSampleLevel(tex_a, edge_smp, px / (k * cp.sizes.xy), 0.0).a;
    let last = vec2i(textureDimensions(scene_depth)) - 1;
    var open = 0.0;
    for (var j = 0; j < 2; j++) {
        for (var i = 0; i < 2; i++) {
            let at = vec2i((vec2f(q * 2 + vec2i(i, j)) + 0.5) * k);
            open += select(0.0, 1.0, textureLoad(scene_depth, min(at, last), 0) >= cp.depth.y);
        }
    }
    open *= 0.25;
    let glow = pow(max(dot(normalize(ray_at(px)), line.sun_dir), 0.0), SHAFT_FOCUS);
    return vec4f(clear * open * glow, 0.0, 0.0, 0.0);
}

// The sun's shafts at a march texel (Mitchell, "Volumetric light
// scattering as a post-process", GPU Gems 3): the clear sky round the sun
// (the resolved transmittance over sky texels, brightest at the sun)
// blurred along the line to the sun's place on the screen, so the gaps of
// a deck and the notches of a ridge throw rays of light. `shaft_tex` is
// the source (`fs_shaft_source`: clear sky by sky pixels by glow). None
// when the sun is behind the eye or below the horizon, or the item's
// `shafts` is 0. The sun is `to_sun`'s.
@fragment
fn fs_shafts(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let line = shaft_line();
    if line.fade <= 0.0 {
        return vec4f(0.0);
    }
    // The march's size: a texel spans 2x2 history texels.
    let q = vec2i(floor(pos.xy));
    let px = (vec2f(q) * 2.0 + 1.0) * cp.march.x;
    let step = (line.sun_px - px) * (SHAFT_SPAN / f32(SHAFT_TAPS));
    let lo = cp.rect.xy;
    let hi = cp.rect.xy + cp.rect.zw - 1.0;
    let to_uv = 1.0 / (2.0 * cp.march.x * vec2f(textureDimensions(shaft_tex)));
    // A fixed dither of the first tap: no banding, and nothing to flicker.
    var at = px + step * direction_hash(normalize(ray_at(px)), 11u);
    var sum = 0.0;
    var weight = 1.0;
    for (var i = 0; i < SHAFT_TAPS; i++) {
        sum += textureSampleLevel(shaft_tex, edge_smp, clamp(at, lo, hi) * to_uv, 0.0).r * weight;
        weight *= SHAFT_DECAY;
        at += step;
    }
    return vec4f(sum / f32(SHAFT_TAPS) * SHAFT_GAIN * line.fade, 0.0, 0.0, 0.0);
}

// ---------------------------------------------------------------- composite

// The painting's grain over the half-resolution cloud `c` (premultiplied,
// transmittance in a) at the full-resolution ray `d` (unit along forward)
// whose cloud's front is at view depth `front`: its opacity times the
// painting's value over its blurred twin there (`(m / m_blur)^k`, `k` the
// item's `paint_grain`), read along the direction from the map's origin
// as the march reads it (`paint_at`), so the painted tile's texture is
// sharp over a soft body (Sea of Thieves's full-resolution detail).
fn grained(c: vec4f, d: vec3f, front: f32) -> vec4f {
    let k = cp.paint_look.z;
    let alpha = 1.0 - c.a;
    if k <= 0.0 || paint_weight() <= 0.0 || alpha <= 1e-3 || front >= 0.5 * FAR {
        return c;
    }
    let w = cp.eye.xyz + d * front;
    let len = max(length(w), 1.0);
    let dir = w / len;
    if dir.z <= 0.0 {
        return c;
    }
    let foot = front * length(d) * cone() / max(cp.march.x, 1.0);
    let lod = max(log2(max(foot / (len * max(cp.paint_form.z, 1e-6)), 1e-4)), 0.0);
    let at = vec3f(dir.xy, -dir.z);
    let m = luma_of(textureSampleLevel(paint_cube, edge_smp, at, lod).rgb);
    let blurred = luma_of(textureSampleLevel(paint_cube, edge_smp, at, lod + PAINT_BLUR).rgb);
    let ratio = clamp((m + PAINT_GRAIN_FLOOR) / (blurred + PAINT_GRAIN_FLOOR), 1.0 / PAINT_GRAIN_SPAN, PAINT_GRAIN_SPAN);
    let a = clamp(alpha * pow(ratio, k * paint_weight()), 0.0, 1.0);
    return vec4f(c.rgb * (a / alpha), 1.0 - a);
}

@fragment
fn fs_composite(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let uv = pos.xy / (cp.march.x * cp.sizes.xy);
    // The front is the march's (a quarter of the history's texels).
    let m = clamp(vec2i(floor(sparse_of(floor(pos.xy / cp.march.x)))), vec2i(0), vec2i(textureDimensions(dist_tex)) - 1);
    let front = textureLoad(dist_tex, m, 0).r;
    let c = grained(textureSampleLevel(tex_a, edge_smp, uv, 0.0), ray_at(pos.xy), front);
    let surface = surface_t(textureLoad(scene_depth, vec2i(floor(pos.xy)), 0));
    // 0 where the pixel's surface stands in front of the cloud.
    let shown = smoothstep(front * 0.9, front, surface);
    // The shafts light the air in front of whatever is there, in the sun's
    // colour.
    let shaft_uv = pos.xy / (2.0 * cp.march.x * vec2f(textureDimensions(shaft_tex)));
    let shafts = textureSampleLevel(shaft_tex, edge_smp, shaft_uv, 0.0).r * sun_colour();
    return vec4f(c.rgb * shown + shafts, mix(1.0, c.a, shown));
}
