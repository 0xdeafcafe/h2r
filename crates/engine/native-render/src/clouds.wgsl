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
//                 `paint_shape` the cloud's shape is the sky's painted
//                 cloud layers (the paint cube, `paint_cube`) read along
//                 the direction from the map's origin and stood up the
//                 slab (`paint_at`, `painted_cloud`), marched in
//                 PAINT_STEPS jittered steps (`march_painted`).
//   fs_resolve    the history's size: last frame's result reprojected
//                 through its camera, clamped to the march's 3x3
//                 neighbourhood in YCoCg; a texel marched this frame takes
//                 its own march at the history weight, the rest the march
//                 upsampled at a quarter of that. Writes the history.
//   fs_shaft_source, fs_shafts  the march's size (a quarter of the
//                 history): the sun's shafts, a radial blur of the clear
//                 sky round the sun towards the sun's place on the screen
//                 (one channel). Not drawn where Dynamic's froxel grid drew
//                 the view: its sun term is the shafts there.
//   fs_composite  full size, over the scene: the history upsampled, and
//                 zero where the pixel's surface is in front of the cloud,
//                 its opacity carved by the painting's full-resolution
//                 grain (`grained`, the item's `paint_grain`), plus the
//                 shafts in the sun's colour.
//                 The blend state does scene * a + rgb.
//   fs_cloud_shadow  one band of the cloud shadow map (Dynamic,
//                 `cloud_shadow`): each texel the layer's optical depth
//                 along the sun from the layer's base over its place on
//                 the BSP, in 12 steps.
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
    march: vec4f,     // scene texels a march texel spans a side (1 or 2), transmittance floor, shortest fine step, deck
    extra: vec4f,     // the shafts' strength; the sky's tint on the tones by side; 1 when `sun` is the Dynamic lighting's (not read); the sun's strength (not read)
    shape2: vec4f,    // edge erosion, the detail's streak along the wind, thinning, the edge noise's size over the detail's
    light2: vec4f,    // powder, multiple scattering, bounce, the forward lobe's weight
    light3: vec4f,    // the sky's light's strength, the edge's softness, the contrast, the paint grade
    cirrus: vec4f,    // the cirrus's amount, its altitude, 1 / its tile size, its stretch along the wind
    blend: vec4f,     // the blend band's low and high elevation sines; 1 when the cover crossfades with painted layers; 1 when the froxel grid drew this view (the shafts then light sky pixels alone)
    shadow_tone: vec4f, // the painted shadow tone (display); unused
    mid_tone: vec4f,  // the painted middle tone (display); unused
    lit_tone: vec4f,  // the painted lit tone (display); unused
    paint_map: vec4f, // the painted shape's share, the painted value's gain, its fine texture's carving, the top's follow of the opacity
    paint_form: vec4f, // a typical painted cloud's opacity, the opacity's spread, the paint cube's texel angle at level 0 (radians), the slant (how much the density follows the elevation's sine)
    paint_look: vec4f, // the painted cloud's clear share, its opaque share, the painting's grain at the composite; unused
    prev: mat4x4f,    // last frame's world-to-clip for this eye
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
// fs_cloud_shadow's block (`cloud_shadow::DrawBlock`), in a group of its own.
struct ShadowDraw {
    map: vec4f,   // xy: the map's world x, y at texel (0, 0)'s corner; zw: its world size
    sun: vec4f,   // xyz: towards the sun; w: the map's plane (the layer's base)
    info: vec4f,  // x: the map's edge in texels
};
@group(1) @binding(4) var<uniform> shadow_draw: ShadowDraw;

// A coarse step is COARSE fine ones; at most MAX_STEPS samples a ray. A
// fine step is the item's shortest (`cp.march.z`: a share of the layer's
// thickness, and short enough that a full cloud's optical depth over it
// stays at 0.5) or DT_GROWTH of the distance, whichever is longer, so far
// cloud takes longer steps. EMPTY_RUN fine steps without cloud go back to
// coarse ones.
const COARSE: f32 = 3.0;
const MAX_STEPS: i32 = 192;
const DT_GROWTH: f32 = 0.01;
const EMPTY_RUN: i32 = 6;
// A sample's footprint is the march texel's cone at its distance, or
// FOOT_STEP of the step if that is longer: the volumes' mip levels follow
// the pixel, so the strands stay sharp where the eye resolves them.
const FOOT_STEP: f32 = 0.1;
// A coarse step in clear weather is CLEAR_STRIDE coarse steps long.
const CLEAR_STRIDE: f32 = 2.0;
// Samples of the sun's light march, each longer than the last, reaching
// LIGHT_REACH world units; the first FINE_LIGHT take the detail itself, so
// a billow's near side is shaded by its own strands.
const LIGHT_STEPS: i32 = 6;
const LIGHT_REACH: f32 = 400.0;
const FINE_LIGHT: i32 = 2;
// Octaves of the multiple-scattering approximation (Wrenninge; Hillaire,
// "Physically based sky, atmosphere and cloud rendering in Frostbite"):
// each octave's extinction and phase eccentricity are the last's times
// MS_ATTEN and MS_ECC, its contribution the last's times the item's
// `multi` (`cp.light2.y`).
const MS_OCTAVES: i32 = 4;
const MS_ATTEN: f32 = 0.4;
const MS_ECC: f32 = 0.5;
// The phase's two Henyey-Greenstein lobes: a narrow forward one (the
// silver lining and the glow round the sun) of eccentricity G_FORWARD, of
// the item's `silver` weight (`cp.light2.w`), and a broad back one of
// G_BACK.
const G_FORWARD: f32 = 0.85;
const G_BACK: f32 = -0.25;
// The exposure of the cloud's light before it is stored: `1 - e^(-k x)`.
const EXPOSURE: f32 = 1.3;
// The stored colour's luma is held under TONE_CAP times the painted sky's
// luma behind the cloud, or TONE_FLOOR times the sky cube's peak luma if
// that is more, rolling off from TONE_KNEE of that cap: a lit top may
// stand out of the sky behind it, never glare against it.
const TONE_CAP: f32 = 2.2;
const TONE_FLOOR: f32 = 0.8;
const TONE_KNEE: f32 = 0.75;
// The most of a far cloud the haze takes, and the share of the march's
// reach at which it has taken 63% of that: that share of its colour goes
// to the sky cube's along the ray, and of its cover to the painted sky.
const HAZE: f32 = 0.9;
const HAZE_REACH: f32 = 0.6;
// The coverage ends with distance: full to COVER_FADE_START of the march's
// reach (world units across the ground from the eye), none from
// COVER_FADE_END, so a deck breaks up into scattered clouds and stops
// before the reach rather than ending in a lid.
const COVER_FADE_START: f32 = 0.35;
const COVER_FADE_END: f32 = 0.8;
// The sky cube's level the haze and the cap read (8 texels a face of 32:
// the painted sky blurred over about 11 degrees).
const SKY_LEVEL: f32 = 2.0;
// The lit share (a point's light over the light it would get with no cloud
// round it) at which the painted ramp starts up from its shadow tone; a
// share of 1 is the lit tone.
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
const LARGE_LOW: f32 = 0.55;
const LARGE_HIGH: f32 = 1.2;
const SHAPE_CURL: f32 = 0.1;
// Beyond DETAIL_REACH of the march's reach the detail is its mean (no
// fetch); it fades to that over the last quarter.
const DETAIL_REACH: f32 = 0.8;
// The sky's light at a point is shaded by the cloud AMBIENT_PROBE world
// units above it, by `e^(-AMBIENT_OCC c)`; a cloud's own base takes
// OWN_BASE of the sky's light, rising to all of it at its top; the light
// bounced up from the ground and the lake is BOUNCE of the sky cube's
// horizon ring at the layer's base, none at its top.
const AMBIENT_PROBE: f32 = 150.0;
const AMBIENT_OCC: f32 = 0.8;
const OWN_BASE: f32 = 0.6;
// The painted shape (`clouds::light`'s twins): a column's profile rises
// over its lower PAINT_BASE and fades from PAINT_CORE to its top, its
// integral PAINT_PROFILE; a thin column's top at the item's
// `paint_height` 1 is PAINT_LOW_TOP of the slab and its base PAINT_LIFT
// of it; the densest column's opacity is PAINT_MAX; the painting's
// blurred twin is PAINT_BLUR levels down; the opacity ramps over PAINT_EDGE
// of the painting's ranks at its clear and opaque ends, its plateau
// runs from PAINT_PLATEAU_LOW to PAINT_PLATEAU_HIGH times the mean at
// `paint_spread` 1; the sun's slant through a column is at most PAINT_SLANT; a painted value at
// or under PAINT_CLEAR of the typical cloud is clear sky; the histogram's
// PAINT_BINS bins span 0 to PAINT_BIN_TOP times the typical cloud; the
// elevation's sine the density follows is at least PAINT_MIN_SINE.
const PAINT_CLEAR: f32 = 0.01;
const PAINT_BASE: f32 = 0.2;
const PAINT_CORE: f32 = 0.45;
const PAINT_PROFILE: f32 = 0.625;
const PAINT_LOW_TOP: f32 = 0.3;
const PAINT_LIFT: f32 = 0.15;
const PAINT_MAX: f32 = 0.985;
const PAINT_BLUR: f32 = 2.0;
const PAINT_EDGE: f32 = 0.1;
const PAINT_PLATEAU_LOW: f32 = 0.6;
const PAINT_PLATEAU_HIGH: f32 = 1.5;
const PAINT_SLANT: f32 = 4.0;
const PAINT_BINS: u32 = 32u;
const PAINT_BIN_TOP: f32 = 3.0;
const PAINT_MIN_SINE: f32 = 0.05;
// The painted march (`march_painted`): PAINT_STEPS jittered steps across
// the slab; PAINT_LIGHT_STEPS light samples out to PAINT_LIGHT_REACH of the
// slab's thickness, the column beyond them analytic; PAINT_OCTAVES
// octaves; the phase's eccentricity from PAINT_G_DEEP (deep in shadow) to
// PAINT_G_OPEN (lit and seen through clear air) (Patry, Ghost of
// Tsushima).
const PAINT_STEPS: i32 = 16;
const PAINT_LIGHT_STEPS: i32 = 2;
const PAINT_LIGHT_REACH: f32 = 0.25;
const PAINT_OCTAVES: i32 = 2;
const PAINT_G_DEEP: f32 = -0.15;
const PAINT_G_OPEN: f32 = 0.85;
// The painting's grain at the composite: the full-resolution value over
// its blurred twin, each offset by PAINT_GRAIN_FLOOR, held within
// 1 / PAINT_GRAIN_SPAN to PAINT_GRAIN_SPAN.
const PAINT_GRAIN_FLOOR: f32 = 0.02;
const PAINT_GRAIN_SPAN: f32 = 4.0;
// The edge noise (the detail again, `cp.shape2.w` of its size) at
// EDGE_OFFSET of a tile, so its strands are not the detail's.
const EDGE_OFFSET: vec3f = vec3f(0.29, 0.53, 0.81);
// The cirrus: the broad field that places its sheets is the weather map at
// CIRRUS_BROAD of the cirrus's frequency; its streaks are the detail's
// fibres; the most of the sky a full cirrus hides is CIRRUS_ALPHA.
const CIRRUS_BROAD: f32 = 0.25;
const CIRRUS_ALPHA: f32 = 0.7;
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
// multiply scattered light lights the edge through).
fn sun_scatter(d: f32, cos_sun: f32, multi: f32, forward: f32, single: f32) -> f32 {
    var sum = 0.0;
    var a = 1.0;
    var b = 1.0;
    var k = 1.0;
    for (var i = 0; i < MS_OCTAVES; i++) {
        sum += b * beer(a * d) * phase_k(cos_sun, k, forward) * select(1.0, single, i == 0);
        a *= MS_ATTEN;
        b *= multi;
        k *= MS_ECC;
    }
    return sum;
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
fn ambient_share(hl: f32, hn: f32, bottom: f32) -> f32 {
    return mix(bottom, 1.0, clamp(hl, 0.0, 1.0)) * mix(OWN_BASE, 1.0, clamp(hn, 0.0, 1.0));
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
// sky's luma behind it, at least TONE_FLOOR times the cube's peak luma.
fn tone_cap(dir: vec3f) -> f32 {
    return max(TONE_CAP * luma_of(sky_at(dir)), TONE_FLOOR * sky.ambient.w);
}

// The stored colour `c` of a cloud seen along `dir` with its luma held
// under `tone_cap` (none with no cube), its hue kept.
fn tone_capped(c: vec3f, dir: vec3f) -> vec3f {
    if !sky_valid() {
        return c;
    }
    let l = luma_of(c);
    return c * (capped_luma(l, tone_cap(dir)) / max(l, 1e-5));
}

// The haze's share of a cloud `dist` world units away, for a march
// reaching `reach`: aerial perspective. It takes that share of the cloud's
// colour to the sky cube's along the ray, and that share of its cover
// away, so a far cloud thins into the painted sky behind it.
fn haze(dist: f32, reach: f32) -> f32 {
    return HAZE * (1.0 - exp(-dist / max(HAZE_REACH * reach, 1.0)));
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

// The painted sky along world direction `dir` (a display value), blurred
// over SKY_LEVEL. The cube's faces are drawn with world z turned
// (`frame_graph::probe::face_camera`).
fn sky_at(dir: vec3f) -> vec3f {
    return textureSampleLevel(sky_cube, edge_smp, vec3f(dir.xy, -dir.z), SKY_LEVEL).rgb;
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

// The sky's light on the clouds from above: the cube's upper hemisphere,
// or the item's `ambient` with no cube.
fn sky_light() -> vec3f {
    return select(cp.ambient.rgb, sky.ambient.rgb * cp.light3.x, sky_valid());
}

// The ground's light the bounce lifts: the cube's horizon ring (the
// painted haze and mountains), or the item's `ambient` with no cube.
fn ground_light() -> vec3f {
    return select(cp.ambient.rgb, sky.bounce.rgb * cp.light3.x, sky_valid());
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
    return clamp(mix(0.5, 1.0, kind) * mix(0.7, 1.0, height), 0.1, 1.0);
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
// within 4% of the layer above the base (a flat base), wispy (1) and a
// deck fade in over the lower 40% and 30% of their own cloud (a soft
// base); then `1 - hn²` narrowing to nothing at the top, so above the
// middle only the shape's billows reach, or for a deck `1 - hn^2.5`, full
// further up (a sheet with a billowing top).
fn height_gradient(h: f32, top: f32, style: f32, flat: f32) -> f32 {
    let hn = h / max(top, 1e-3);
    let base = mix(mix(0.04, 0.4 * top, style), 0.3 * top, flat);
    return smoothstep(0.0, base, h) * clamp(1.0 - pow(hn, mix(2.0, 2.5, flat)), 0.0, 1.0);
}

// The shape's low-frequency Perlin-Worley remapped by its Worley octaves
// (weighted 0.45, 0.35, 0.2: the finer billows count), then stretched to
// 0..1 from 0.65..0.95 for towers, so the billows (the Worley balls) stand
// out, or from 0.5..0.95 for a deck (`flat` 1), a sheet whose lumps
// still read.
fn base_shape(s: vec4f, flat: f32) -> f32 {
    let low = s.g * 0.45 + s.b * 0.35 + s.a * 0.2;
    let raw = clamp(remap(s.r, low - 1.0, 1.0, 0.0, 1.0), 0.0, 1.0);
    return clamp(remap(raw, mix(0.65, 0.5, flat), 0.95, 0.0, 1.0), 0.0, 1.0);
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

// The detail noise eroding a cloud `c` by `strength`, at its edges only
// (a core of 1 keeps its shape), by the item's `style`: cumulus (0) by the
// detail's billows, wispy at the base and billowy above (`hn`, the height in
// its own cloud); wispy (1) by its fibres. It reaches far into the cloud
// (`(1 - c)^0.35`), so a solid mass frays into strands at its rim.
fn erode(c: f32, d: vec4f, hn: f32, strength: f32, style: f32) -> f32 {
    let billow = d.r * 0.625 + d.g * 0.25 + d.b * 0.125;
    let fibre = d.a * 0.5 + d.g * 0.3 + d.b * 0.2;
    let m = mix(mix(billow, 1.0 - billow, clamp(hn * 4.0, 0.0, 1.0)), fibre, style);
    let reach = pow(max(1.0 - c, 0.0), 0.35);
    return clamp(remap(c, DETAIL_GAIN * m * strength * reach, 1.0, 0.0, 1.0), 0.0, 1.0);
}

// The density over the eroded cloud `c`: full from the item's `softness`
// in (`smoothstep(0, softness, c)`). Low (0.3) is a body solid to its
// eroded edge whose strands stand out crisp; high (0.8 to 1) a soft shell
// whose optical depth rises over the whole cloud, the blurred rim of a
// painted veil. Where the cloud is thin the thinning (`thinned`) takes its
// density down.
fn soften(c: f32) -> f32 {
    return smoothstep(0.0, max(cp.light3.y, 1e-3), c);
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
    let wisps = 1.0 - (e.r * 0.625 + e.g * 0.25 + e.b * 0.125);
    let fibres = e.a * 0.5 + e.g * 0.3 + e.b * 0.2;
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
    return smoothstep(lo, lo + ramp, weather);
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
// towers rise where the coverage is low.
fn weather_cloud(layer: f32, deck: f32, kind: f32, w: vec4f) -> vec3f {
    let towers = coverage(layer * (1.0 - 0.5 * deck), w.r, 0.3);
    let sheet = sheet_coverage(layer, w.a);
    let cover = max(towers, sheet * min(2.0 * deck, 1.0));
    let flat = deck * (1.0 - smoothstep(-0.2, 0.2, towers - sheet));
    let top = mix(cloud_top(cloud_kind(kind, w.g), w.b), deck_top(w.b), flat);
    return vec3f(cover, top, flat);
}

// ---------------------------------------------------------------- the painted shape
// `clouds::light` holds the same on the CPU, under test.

// The painted shape's share of the cloud: the item's `paint_shape` where
// the paint cube holds painted cloud, else 0 (the procedural weather).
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

// A painted column's opacity at rank `rank` in its painting: clear below
// the `clear` share (times `spread`), rising over PAINT_EDGE of the ranks
// to the plateau's low end, `mean` at the median, the plateau's high end
// PAINT_EDGE short of the `opaque` share (times `spread`), and PAINT_MAX
// over it. The plateau runs PAINT_PLATEAU_LOW to PAINT_PLATEAU_HIGH times
// the mean at `spread` 1 and is the mean alone at 0; so most of the painted cloud is
// near the mean whatever the painting's own histogram, with patches from
// opaque to clear.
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

// A painted value's opacity (`paint_value`, `paint_rank`,
// `paint_opacity`): none at or under PAINT_CLEAR of the typical cloud, so
// clear sky stays clear and the march strides over it.
fn paint_alpha(r: f32) -> f32 {
    if r <= PAINT_CLEAR {
        return 0.0;
    }
    return paint_opacity(paint_rank(r), cp.paint_form.x, cp.paint_form.y, cp.paint_look.x, cp.paint_look.y);
}

// A painted column's top as a share of the slab, by the opacity of the
// blurred painting `alpha`: with `height` 1 a thin one rises to
// PAINT_LOW_TOP and a dense one (0.6 and over) the whole slab; with
// `height` 0 every column fills it.
fn paint_top(alpha: f32, height: f32) -> f32 {
    return mix(1.0, mix(PAINT_LOW_TOP, 1.0, smoothstep(0.0, 0.6, alpha)), height);
}

// A painted column's base and top as shares of the slab, by the blurred
// painting's opacity `alpha`: a thin column's base lifted PAINT_LIFT of the
// slab, a dense one's at the slab's floor, so a bank is domed above and
// below by its broad shape, never by its fine texture.
fn paint_column(alpha: f32, height: f32) -> vec2f {
    let a = clamp(alpha, 0.0, 1.0);
    return vec2f(PAINT_LIFT * (1.0 - a) * height, paint_top(a, height));
}

// The profile up a painted column at `hn` (0 its base, 1 its top): a soft
// base over PAINT_BASE, a full core, a soft top from PAINT_CORE.
fn paint_profile(hn: f32) -> f32 {
    return smoothstep(0.0, PAINT_BASE, hn) * (1.0 - smoothstep(PAINT_CORE, 1.0, hn));
}

// The smoothstep's integral from 0 to `t` (0 to 1): `t^3 - t^4 / 2`.
fn smooth_below(t: f32) -> f32 {
    let x = clamp(t, 0.0, 1.0);
    return x * x * x - 0.5 * x * x * x * x;
}

// The profile's integral from the base to `hn`: PAINT_PROFILE at the top.
fn paint_profile_below(hn: f32) -> f32 {
    let h = clamp(hn, 0.0, 1.0);
    if h < PAINT_BASE {
        return PAINT_BASE * smooth_below(h / PAINT_BASE);
    }
    if h < PAINT_CORE {
        return 0.5 * PAINT_BASE + h - PAINT_BASE;
    }
    let t = (h - PAINT_CORE) / (1.0 - PAINT_CORE);
    return 0.5 * PAINT_BASE + PAINT_CORE - PAINT_BASE + (1.0 - PAINT_CORE) * (t - smooth_below(t));
}

// The optical depth of a whole painted column of opacity `alpha`.
fn paint_tau(alpha: f32) -> f32 {
    return -log(1.0 - clamp(alpha, 0.0, PAINT_MAX));
}

// The extinction per world unit at a painted column's fullest, for
// opacity `alpha`, its height `span` (a share of the slab) and the slab's
// `thickness`: the column's profile then holds `paint_tau(alpha)`.
fn paint_sigma(alpha: f32, span: f32, thickness: f32) -> f32 {
    return paint_tau(alpha) / max(thickness * span * PAINT_PROFILE, 1e-3);
}

// The optical depth from `hn` up a painted column of opacity `alpha` to
// its top, slanted towards a sun at `sun_z` (at most PAINT_SLANT times):
// the column's own shadow, so a bank's top is lit and its underside
// shaded whatever its depth.
fn paint_light_depth(alpha: f32, hn: f32, sun_z: f32) -> f32 {
    let left = max(1.0 - paint_profile_below(hn) / PAINT_PROFILE, 0.0);
    return paint_tau(alpha) * left / max(sun_z, 1.0 / PAINT_SLANT);
}

// The density's scale by the elevation's sine `up` from the map's origin,
// with the item's slant `slant`: at 1 a ray from the origin through the
// slab at any elevation meets the painted column's optical depth (the
// slab's `1 / sin` length taken out), so the painting's opacity holds from
// the zenith to the horizon; at 0 the slab's own physical depth.
fn paint_slant(up: f32, slant: f32) -> f32 {
    return mix(1.0, max(up, PAINT_MIN_SINE), clamp(slant, 0.0, 1.0));
}

// The painted column at world point `w` for a footprint of `foot` world
// units: its opacity (x), the blurred painting's opacity (y, its base and
// top), and its density's scale (z, `paint_slant`). The paint cube is read
// along the direction from the map's origin to `w` itself, so every
// sample of a ray from the origin reads one painted texel and the
// painting's fine texture stays where it is painted at every thickness
// and elevation; at the cube's level for the footprint, carved by the
// painting's fine texture (`paint_value`, `paint_alpha`). 0 where the
// shape is not painted.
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

// The painted cloud at layer height `h` in the column `p` (`paint_at`):
// its density as the march's share of `cp.layer.w` (x, so a step's
// extinction is `x * cp.layer.w`), and the height in the column (y); the
// column's base and top frayed by the detail `d` (the item's `detail` and
// `style`), weighted by the painted shape's share.
fn painted_cloud(h: f32, p: vec4f, d: vec4f) -> vec2f {
    if p.x <= 0.0 || h <= 0.0 {
        return vec2f(0.0);
    }
    let col = paint_column(p.y, cp.paint_map.w);
    let span = col.y - col.x;
    let hn = (h - col.x) / max(span, 1e-3);
    if hn <= 0.0 || hn >= 1.0 {
        return vec2f(0.0);
    }
    let pr = erode(paint_profile(hn), d, hn, cp.scale.w, cp.ray_y.w);
    let sigma = paint_sigma(p.x, span, cp.layer.y - cp.layer.x) * p.z;
    return vec2f(paint_weight() * sigma * pr / max(cp.layer.w, 1e-6), hn);
}

// The height in its own painted column `p` of layer height `h`.
fn painted_height(h: f32, p: vec4f) -> f32 {
    let col = paint_column(p.y, cp.paint_map.w);
    return (h - col.x) / max(col.y - col.x, 1e-3);
}

// The detail at world point `w` for a footprint of `foot` world units,
// drawn out along the wind by the item's `streak`, at its share `near`
// (past DETAIL_REACH its mean, no fetch).
fn painted_detail(w: vec3f, foot: f32, near: f32) -> vec4f {
    if near <= 0.0 {
        return vec4f(0.5);
    }
    let pd = vec3f(along_wind(w.xy + cp.wind.xy * 1.5, cp.shape2.y), w.z) * cp.scale.y;
    let detail_lod = lod_of(foot, cp.scale.y, f32(textureDimensions(detail_tex).x));
    return mix(vec4f(0.5), textureSampleLevel(detail_tex, tile_smp, pd, detail_lod), near);
}

// The sun's light a painted point scatters to the eye, over the sun's,
// under optical depth `d` towards the sun, at cosine `cos_sun` to it, with
// `seen` of the view ray's light left in front of it (Patry, "Real-Time
// Samurai Cinema"): one Henyey-Greenstein lobe whose eccentricity runs
// from PAINT_G_OPEN where the point is lit and seen through clear air
// (the silver lining) to PAINT_G_DEEP deep in shadow (dark edges, the
// light turned back); PAINT_OCTAVES octaves (`multi` each over the last)
// for the light scattered more than once. No powder: a thin veil is lit
// through.
fn painted_scatter(d: f32, cos_sun: f32, seen: f32, multi: f32) -> f32 {
    let through = beer(d) * clamp(seen, 0.0, 1.0);
    let g = mix(PAINT_G_DEEP, PAINT_G_OPEN, through);
    var sum = 0.0;
    var a = 1.0;
    var b = 1.0;
    var k = 1.0;
    for (var i = 0; i < PAINT_OCTAVES; i++) {
        sum += b * beer(a * d) * 4.0 * PI * henyey_greenstein(cos_sun, g * k);
        a *= MS_ATTEN;
        b *= multi;
        k *= MS_ECC;
    }
    return sum;
}

// The optical depth from painted point `w` (column `p`) towards the sun
// `sun`: PAINT_LIGHT_STEPS samples out to PAINT_LIGHT_REACH of the slab
// (the neighbours' columns and the eroded rim, at the detail's mean), then
// the point's own column above where they end (`paint_light_depth`), so
// nothing is counted twice and the deep shadow costs no samples.
fn painted_light(w: vec3f, sun: vec3f, p: vec4f, foot: f32) -> f32 {
    let reach = PAINT_LIGHT_REACH * (cp.layer.y - cp.layer.x);
    var od = 0.0;
    var at = 0.0;
    for (var i = 0; i < PAINT_LIGHT_STEPS; i++) {
        // A third of the reach, then the rest.
        let len = reach * select(2.0 / 3.0, 1.0 / 3.0, i == 0);
        let q = w + sun * (at + 0.5 * len);
        at += len;
        od += painted_cloud(height_of(q.z), paint_at(q, max(foot, 0.5 * len)), vec4f(0.5)).x * len;
    }
    let end = w + sun * reach;
    let beyond = paint_light_depth(p.x, painted_height(height_of(end.z), p), sun.z) * p.z;
    return od * cp.layer.w + paint_weight() * beyond;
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

// The larger sample a coarse step takes in place of a fetch: the most
// coverage and no curl.
const NO_LARGE: vec4f = vec4f(1.0, 0.5, 0.5, 0.5);

// The weather at a point: the procedural weather (`c`: coverage, top,
// deck) and the painted column (`p`, `paint_at`: opacity, the blurred
// painting's opacity, the density's scale).
struct Weather {
    c: vec3f,
    p: vec4f,
};

// The weather at world point `w` for a footprint of `foot` world units:
// the procedural weather (`weather_cloud`), its coverage taken down by the
// painted shape's share, and the painted column (`paint_at`); both
// ending with the distance across the ground from the eye
// (`distance_cover`).
fn weather_at(w: vec3f, foot: f32) -> Weather {
    let fade = distance_cover(length(w.xy - cp.eye.xy), cp.depth.z);
    let k = paint_weight();
    var wc = Weather(vec3f(0.0, 1.0, 0.0), vec4f(0.0));
    if k < 1.0 {
        let weather = textureSampleLevel(weather_tex, tile_smp, along_wind(w.xy + cp.wind.xy, cp.ray0.w) * cp.scale.z, 0.0);
        let c = weather_cloud(cp.layer.z, cp.march.w, cp.sun_light.w, weather);
        wc.c = vec3f(c.x * fade * (1.0 - k), c.yz);
    }
    if k > 0.0 && fade > 0.0 {
        let p = paint_at(w, foot);
        wc.p = vec4f(p.x * fade, p.yzw);
    }
    return wc;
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
// (y, 0 base, 1 top), under the weather `wc` (`weather_at`) and the larger
// shape sample `big` (`large_at`), built to `detail`, for a footprint of
// `foot` world units (the volumes' mip levels); `near` is the detail's
// share (0 beyond DETAIL_REACH of the reach: its mean, no fetch): the
// procedural cloud (`shaped_cloud`) and the painted one (`painted_cloud`)
// together. Zero outside the layer and in clear sky.
fn cloud_in(w: vec3f, wc: Weather, big: vec4f, detail: i32, foot: f32, near: f32) -> vec2f {
    let shaped = shaped_cloud(w, wc.c, big, detail, foot, near);
    if wc.p.x <= 0.0 {
        return shaped;
    }
    // The detail frays the painted column's base and top, drawn out along
    // the wind by the item's `streak`; past DETAIL_REACH its mean.
    let d = painted_detail(w, foot, select(0.0, near, detail >= FINE));
    let pc = painted_cloud(height_of(w.z), wc.p, d);
    return vec2f(shaped.x + pc.x, select(shaped.y, pc.y, pc.x > shaped.x));
}

// The procedural cloud at world point `w` (`cloud_in`) under the
// procedural weather `wc` (coverage, top, deck).
fn shaped_cloud(w: vec3f, wc: vec3f, big: vec4f, detail: i32, foot: f32, near: f32) -> vec2f {
    let h = height_of(w.z);
    let cover = wc.x;
    let top = wc.y;
    if cover <= 0.0 || h <= 0.0 || h >= top {
        return vec2f(0.0);
    }
    let hn = h / top;
    let p = shape_pos(w);
    let curl = vec3f(big.g - 0.5, big.b - 0.5, 0.0) * cp.eye.w * SHAPE_CURL;
    let shape_lod = lod_of(foot, cp.scale.x, f32(textureDimensions(shape_tex).x));
    let s = textureSampleLevel(shape_tex, tile_smp, p + curl, shape_lod);
    let scaled = cover * large_scale(big);
    let thin = thinned(scaled * height_gradient(h, top, cp.ray_y.w, wc.z), cp.shape2.z);
    var c = shape_cloud(s, scaled, top, h, cp.ray_y.w, wc.z);
    if detail == SHAPE || c <= 0.0 {
        return vec2f(soften(c) * thin, hn);
    }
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
    c = erode(c, d, hn, cp.scale.w, cp.ray_y.w);
    if detail == EDGE_FINE && near > 0.0 && c > 0.0 && cp.shape2.x > 0.0 {
        // The edge noise: the detail again at `cp.shape2.w` of its size,
        // drawn out and curled as the detail, eating the thin parts.
        let inv = cp.scale.y / max(cp.shape2.w, 0.05);
        let pe = vec3f(along_wind(w.xy + cp.wind.xy * 2.0, cp.shape2.y), w.z) * inv + vec3f(d.g - 0.5, d.b - 0.5, 0.0) * 0.3 + EDGE_OFFSET;
        let edge_lod = lod_of(foot, inv, f32(textureDimensions(detail_tex).x));
        let e = mix(vec4f(0.5), textureSampleLevel(detail_tex, tile_smp, pe, edge_lod), near);
        c = edge_erode(c, e, hn, cp.shape2.x * near);
    }
    return vec2f(soften(c) * thin, hn);
}

// The optical depth from `w` towards the sun `sun`, at the full extinction
// (the multiple-scattering octaves stand in for the light that gets
// through): LIGHT_STEPS samples, each longer than the last, out to
// LIGHT_REACH world units, so a cloud shades its own base and the far
// side of its billows. The first FINE_LIGHT are the cloud with its detail
// (at the detail's share `near`), so the strands the eye sees shade
// themselves; the rest the shape eroded by the detail's mean. The samples
// take the weather `wc` and the larger sample `big` of the point itself:
// both span far more than a light march, and it saves two fetches a
// sample. A painted column shades itself whole (`paint_light_depth`), not
// by samples: it is deeper than the light march reaches.
fn light_depth(w: vec3f, sun: vec3f, wc: Weather, big: vec4f, foot: f32, near: f32) -> f32 {
    let n = f32(LIGHT_STEPS);
    let stride = LIGHT_REACH / (n * (n + 3.0) * 0.25);
    let shaped = Weather(wc.c, vec4f(0.0));
    var od = 0.0;
    var at = 0.0;
    if wc.c.x > 0.0 {
        for (var i = 0; i < LIGHT_STEPS; i++) {
            let len = stride * (1.0 + f32(i) * 0.5);
            at += len;
            let detail = select(SHADE, FINE, i < FINE_LIGHT);
            od += cloud_in(w + sun * (at - 0.5 * len), shaped, big, detail, max(foot, 0.5 * len), near).x * len;
        }
    }
    var own = 0.0;
    if wc.p.x > 0.0 {
        let hn = painted_height(height_of(w.z), wc.p);
        own = paint_weight() * paint_light_depth(wc.p.x, hn, sun.z) * wc.p.z;
    }
    return od * cp.layer.w + own;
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

// The march's dither in 0..1: the direction's hash, moved on by the golden
// ratio each frame so the history averages the steps.
fn dither(dir: vec3f) -> f32 {
    return fract(direction_hash(dir, 7u) + cp.depth.w * 0.61803398875);
}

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
    if paint_weight() >= 1.0 {
        return march_painted(d, r);
    }
    // Fine steps where there is cloud, COARSE times longer in clear sky:
    // a coarse step that lands in cloud backs up one and goes on fine, and
    // EMPTY_RUN fine steps without cloud go back to coarse. A step is the
    // item's shortest or DT_GROWTH of the distance, whichever is longer.
    let dt0 = cp.march.z / len;
    let spread = cone();
    let sun_dir = to_sun();
    let cos_sun = dot(dir, sun_dir);
    // The sun's light on this ray's clouds, from one direction whatever
    // the painted sky behind them; the sky's light from above and the
    // ground's from below.
    let sun_light = sun_colour();
    let sky_lit = sky_light();
    let ground = ground_light();
    // The light a point of this ray gets with no cloud round it: the sun
    // through no depth, the whole sky from above. A step's light over it
    // (plus the step's own bounce) is how lit the step is, which picks
    // its place on the painted ramp.
    let open_sun = luma_of(sun_light) * sun_scatter(0.0, cos_sun, cp.light2.y, cp.light2.w, 1.0);
    let open_sky = luma_of(sky_lit);
    let ground_luma = luma_of(ground);
    let detail_reach = DETAIL_REACH * reach;
    var t = r.x + max(dt0, r.x * DT_GROWTH) * COARSE * dither(dir);
    var coarse = true;
    var empty = 0;
    var trans = 1.0;
    var light = vec3f(0.0);
    var lit = 0.0;
    var front = 0.0;
    for (var i = 0; i < MAX_STEPS; i++) {
        if trans <= cp.march.y * 1.001 || t >= r.y {
            break;
        }
        let dt = max(dt0, t * DT_GROWTH);
        let w = cp.eye.xyz + d * t;
        let dist = t * len;
        let foot = max(dist * spread, FOOT_STEP * dt * len);
        let wc = weather_at(w, foot);
        if coarse {
            let big = dt * COARSE;
            if wc.c.x <= 0.0 && wc.p.x <= 0.0 {
                // Clear weather: it changes slowly, so a longer stride.
                t += big * CLEAR_STRIDE;
            } else if cloud_in(w, wc, NO_LARGE, SHAPE, foot, 0.0).x > 0.0 {
                coarse = false;
                empty = 0;
                t = max(t - big, r.x);
            } else {
                t += big;
            }
            continue;
        }
        let large = large_at(w, foot);
        let near = 1.0 - smoothstep(0.75 * detail_reach, detail_reach, dist);
        let c = cloud_in(w, wc, large, EDGE_FINE, foot, near);
        if c.x > 0.0 {
            empty = 0;
            let sigma = c.x * cp.layer.w;
            let od = light_depth(w, sun_dir, wc, large, foot, near);
            let sun = sun_scatter(od, cos_sun, cp.light2.y, cp.light2.w, powder_dim(c.x, od, cos_sun, cp.light2.x));
            // The sky's light, darker low in the layer, in a cloud's base
            // and under the cloud above; and the ground's bounce from below.
            let hl = height_of(w.z);
            let above = cloud_in(w + vec3f(0.0, 0.0, AMBIENT_PROBE), wc, large, SHAPE, 4.0 * foot, 0.0).x;
            let lift = bounce(hl, cp.light2.z);
            let ambient = sky_lit * ambient_share(hl, c.y, cp.ambient.w) * exp(-AMBIENT_OCC * min(above, 1.0)) + ground * lift;
            let s = sun_light * sun + ambient;
            let open_light = open_sun + open_sky + ground_luma * lift;
            // Never below the floor: a wisp stays see-through.
            let tr = max(exp(-sigma * dt * len), cp.march.y / trans);
            // Energy-conserving: what one step scatters, as the step's
            // own extinction lets it (albedo 1).
            light += trans * s * (1.0 - tr);
            lit += trans * clamp(luma_of(s) / max(open_light, 1e-5), 0.0, 1.0) * (1.0 - tr);
            front += t * trans * (1.0 - tr);
            trans *= tr;
        } else {
            empty += 1;
            if empty >= EMPTY_RUN {
                coarse = true;
            }
        }
        t += dt;
    }
    return marched(light, lit, front, trans, dir, len, cos_sun);
}

// The march's result from what it gathered along the ray `dir` (`len`
// long per unit of view depth, at cosine `cos_sun` to the sun): the light
// scattered to the eye, its lit share and its front's view depth (each
// summed by the cover it came with), and the transmittance left.
fn marched(light: vec3f, lit: f32, front: f32, trans: f32, dir: vec3f, len: f32, cos_sun: f32) -> Marched {
    if trans >= 1.0 {
        return nothing();
    }
    let reach = cp.depth.z;
    let cover = 1.0 - trans;
    let front_t = front / max(cover, 1e-4);
    let dist = front_t * len;
    // The cloud's own colour (the light over its cover) through the
    // exposure and under the painted sky's cap, its luma squeezed towards
    // the middle tone's by the item's `contrast`; blended by the item's
    // `paint` to the painted tones at its place on the ramp. The haze takes
    // its share of that colour to the painted sky along the ray and of its
    // cover away, so a far cloud thins into the sky behind it.
    let h = haze(dist, reach);
    let volumetric = squeeze(tone_capped(tone(light / max(cover, 1e-4)), dir), luma_of(cp.mid_tone.rgb), cp.light3.z);
    let graded = mix(volumetric, painted(ramp_at(lit / max(cover, 1e-4)), dir, cos_sun), cp.light3.w);
    let colour = mix(graded, haze_colour(dir), h);
    // The cover also fades below the fade's elevation at the horizon, so
    // the painted horizon (its haze and mountains) stays, and over a sky
    // with painted cloud layers below the blend band, where they draw.
    let alpha = cover * (1.0 - h) * smoothstep(0.0, max(cp.sun.w, 1e-3), abs(dir.z)) * volume_share(dir.z);
    if alpha <= 1e-4 {
        return nothing();
    }
    return Marched(vec4f(colour * alpha, 1.0 - alpha), front_t);
}

// The painted layer alone (`paint_shape` 1) along the ray `d` (unit along
// forward) over its slab span `r` (view depths): PAINT_STEPS steps evenly
// across the span, the first jittered by the march's dither so the history
// averages them (Hillaire; Toft, Bowles, Zimmermann). A painted veil is
// soft and its columns' density low, so a few long steps hold it; the
// radial lookup (`paint_at`) keeps a ray from the map's origin in one
// painted texel however long the step. The sun's light through
// `painted_light` (two samples and the column's own shadow), the phase
// `painted_scatter`'s, the sky's light under the column above
// (`paint_light_depth` straight up), no probe fetch.
fn march_painted(d: vec3f, r: vec2f) -> Marched {
    let len = length(d);
    let dir = d / len;
    let reach = cp.depth.z;
    let spread = cone();
    let sun_dir = to_sun();
    let cos_sun = dot(dir, sun_dir);
    let sun_light = sun_colour();
    let sky_lit = sky_light();
    let ground = ground_light();
    let multi = cp.light2.y;
    let open_sun = luma_of(sun_light) * painted_scatter(0.0, cos_sun, 1.0, multi);
    let open_sky = luma_of(sky_lit);
    let ground_luma = luma_of(ground);
    let detail_reach = DETAIL_REACH * reach;
    let dt = (r.y - r.x) / f32(PAINT_STEPS);
    var t = r.x + dt * dither(dir);
    var trans = 1.0;
    var light = vec3f(0.0);
    var lit = 0.0;
    var front = 0.0;
    for (var i = 0; i < PAINT_STEPS; i++) {
        if trans <= cp.march.y * 1.001 || t >= r.y {
            break;
        }
        let w = cp.eye.xyz + d * t;
        let dist = t * len;
        let foot = max(dist * spread, FOOT_STEP * dt * len);
        let wc = weather_at(w, foot);
        if wc.p.x > 0.0 {
            let near = 1.0 - smoothstep(0.75 * detail_reach, detail_reach, dist);
            let hl = height_of(w.z);
            let c = painted_cloud(hl, wc.p, painted_detail(w, foot, near));
            if c.x > 0.0 {
                let sigma = c.x * cp.layer.w;
                let od = painted_light(w, sun_dir, wc.p, foot);
                let sun = painted_scatter(od, cos_sun, trans, multi);
                // The sky's light, darker low in the layer and under the
                // column above; the ground's bounce from below.
                let above = paint_weight() * paint_light_depth(wc.p.x, c.y, 1.0) * wc.p.z;
                let lift = bounce(hl, cp.light2.z);
                let ambient = sky_lit * ambient_share(hl, c.y, cp.ambient.w) * exp(-AMBIENT_OCC * min(above, 1.0)) + ground * lift;
                let s = sun_light * sun + ambient;
                let open_light = open_sun + open_sky + ground_luma * lift;
                let tr = max(exp(-sigma * dt * len), cp.march.y / trans);
                light += trans * s * (1.0 - tr);
                lit += trans * clamp(luma_of(s) / max(open_light, 1e-5), 0.0, 1.0) * (1.0 - tr);
                front += t * trans * (1.0 - tr);
                trans *= tr;
            }
        }
        t += dt;
    }
    return marched(light, lit, front, trans, dir, len, cos_sun);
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
// `cirrus_stretch` times along the wind. Lit as a thin cloud: the sun
// through the phase (bright towards the sun) and the sky's light, hazed
// and faded at the horizon as the layer is. It reaches twice the march's
// reach, being higher.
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
    let broad = textureSampleLevel(weather_tex, tile_smp, q * CIRRUS_BROAD + vec2f(0.61, 0.27), 0.0).a;
    let sheet = smoothstep(1.0 - amount, min(1.0 - amount + 0.4, 1.0), broad);
    if sheet <= 0.0 {
        return none;
    }
    // Bands: the shape's Perlin-Worley in one slice, drawn out further
    // along the wind; fibres in them: the detail's finer octaves, curled
    // by the bands.
    let foot = dist * cone();
    let band_at = q;
    let a = textureSampleLevel(shape_tex, tile_smp, vec3f(band_at, 0.37), lod_of(foot, cp.cirrus.z * 2.0, f32(textureDimensions(shape_tex).x)));
    let fibre_at = vec2f(q.x * 2.0, q.y * 6.0) + vec2f(a.g - 0.5, a.b - 0.5) * 0.6;
    let b = textureSampleLevel(detail_tex, tile_smp, vec3f(fibre_at, 0.71), lod_of(foot, cp.cirrus.z * 10.0, f32(textureDimensions(detail_tex).x)));
    let bands = smoothstep(0.35, 0.75, a.r);
    let streak = bands * mix(0.5, 1.0, smoothstep(0.3, 0.8, b.g * 0.5 + b.a * 0.5));
    var alpha = CIRRUS_ALPHA * sheet * streak * fade;
    if alpha <= 1e-4 {
        return none;
    }
    let cos_sun = dot(dir, to_sun());
    let light = sun_colour() * phase_k(cos_sun, 0.7, cp.light2.w) + sky_light() + ground_light() * 0.2;
    let h = haze(dist, reach);
    let colour = mix(tone_capped(tone(light), dir), haze_colour(dir), h);
    alpha *= 1.0 - h;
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

@fragment
fn fs_resolve(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let q = vec2i(floor(pos.xy));
    // `tex_a` is the march: one texel of each 2x2 of the history.
    let dims = vec2i(textureDimensions(tex_a));
    let last = dims - 1;
    let s = sparse_of(vec2f(q));
    let m = clamp(vec2i(floor(s)), vec2i(0), last);
    let fresh = all(q == m * 2 + march_phase());
    let up = textureSampleLevel(tex_a, edge_smp, s / vec2f(dims), 0.0);
    let current = select(up, textureLoad(tex_a, m, 0), fresh);
    if cp.wind.w < 0.5 {
        return current;
    }
    let here = vec4f(ycocg(current.rgb), current.a);
    var lo = here;
    var hi = here;
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let n = textureLoad(tex_a, clamp(m + vec2i(i, j), vec2i(0), last), 0);
            let y = vec4f(ycocg(n.rgb), n.a);
            lo = min(lo, y);
            hi = max(hi, y);
        }
    }
    // Where this texel's cloud (or, with none, the march's far end) was on
    // last frame's screen.
    let d = ray_at(vec2f(q * i32(cp.march.x)) + 0.5 * cp.march.x);
    let reach = cp.depth.z / length(d);
    let world = cp.eye.xyz + d * min(textureLoad(dist_tex, m, 0).r, reach);
    let clip = cp.prev * vec4f(world, 1.0);
    if clip.w <= 1e-4 {
        return current;
    }
    let ndc = clip.xy / clip.w;
    let px = vec2f(cp.rect.x + (ndc.x * 0.5 + 0.5) * cp.rect.z, cp.rect.y + (0.5 - ndc.y * 0.5) * cp.rect.w);
    let uv = px / (cp.march.x * cp.sizes.xy);
    if any(uv < vec2f(0.0)) || any(uv > vec2f(1.0)) {
        return current;
    }
    let h = textureSampleLevel(tex_b, edge_smp, uv, 0.0);
    let held = clamp(vec4f(ycocg(h.rgb), h.a), lo, hi);
    let previous = vec4f(max(rgb_of(held.xyz), vec3f(0.0)), held.w);
    // A texel marched this frame takes its march at the history weight
    // (`cp.wind.z`); the rest the march upsampled at a quarter of it, so the
    // history follows the cloud between a texel's marches.
    return mix(previous, current, select(0.25 * cp.wind.z, cp.wind.z, fresh));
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
    // colour. When Dynamic's froxel grid drew this view it lights the air in
    // front of surfaces in true depth, so the screen shafts keep to the sky.
    // Where the grid drew the view its sun term is the shafts, sky too; the
    // screen shafts are not drawn then.
    let froxels = cp.blend.w > 0.5;
    let shaft_uv = pos.xy / (2.0 * cp.march.x * vec2f(textureDimensions(shaft_tex)));
    let shafts = select(textureSampleLevel(shaft_tex, edge_smp, shaft_uv, 0.0).r * sun_colour(), vec3f(0.0), froxels);
    return vec4f(c.rgb * shown + shafts, mix(1.0, c.a, shown));
}

// ---------------------------------------------------------------- cloud shadow

const SHADOW_STEPS: i32 = 12;

@fragment
fn fs_cloud_shadow(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let uv = pos.xy / shadow_draw.info.x;
    let start = vec3f(shadow_draw.map.xy + uv * shadow_draw.map.zw, shadow_draw.sun.w);
    let s = shadow_draw.sun.xyz;
    let span = slab(start.z, s.z, cp.layer.x, cp.layer.y);
    if s.z <= 0.0 || span.x >= span.y {
        return vec4f(0.0);
    }
    let len = (span.y - span.x) / f32(SHADOW_STEPS);
    var od = 0.0;
    for (var i = 0; i < SHADOW_STEPS; i++) {
        let w = start + s * (span.x + (f32(i) + 0.5) * len);
        od += cloud_in(w, weather_at(w, len), large_at(w, len), SHADE, len, 0.0).x * len;
    }
    return vec4f(od * cp.layer.w, 0.0, 0.0, 0.0);
}
