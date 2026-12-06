// Clouds (docs/rewrites/native-render/post/clouds.md): a raymarched layer
// of volumetric cloud over the scene's colour, appended to
// `clouds_noise.wgsl`. Four passes:
//
//   fs_march      quarter of the pixels (half width, half height): each
//                 texel marches the view ray through the layer's slab, to
//                 the farthest surface of its 2x2 footprint, and writes
//                 the cloud's colour (its light through the exposure,
//                 capped by the painted sky's brightness, hazed towards
//                 the sky cube along the ray) times its cover, thinned by
//                 the haze (rgb), with the transmittance left (a), and the
//                 view depth of the cloud's front (a second target). The
//                 sky's light, the ground's bounce, the haze, the sun's
//                 gate and (when the frame has no Dynamic sun) the sun
//                 come from the map's sky cube (`sky`, `sky_cube`).
//   fs_resolve    the same size: the march blended with last frame's
//                 result reprojected through its camera, clamped to the
//                 march's 3x3 neighbourhood in YCoCg. Writes the history.
//   fs_shafts     the same size: the sun's shafts, a radial blur of the
//                 clear sky round the sun towards the sun's place on the
//                 screen (one channel).
//   fs_composite  full size, over the scene: the history upsampled, and
//                 zero where the pixel's surface is in front of the cloud,
//                 plus the shafts in the sun's colour.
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
    sun: vec4f,       // to-sun unit vector (the frame's or the item's); sine of the horizon fade's elevation
    sun_light: vec4f, // the sun's light on the clouds (tint times strength); the layer's cloud type
    ambient: vec4f,   // the sky's light with no sky cube; its share at a cloud's base
    march: vec4f,     // scene texels a march texel spans a side (1 or 2), transmittance floor, shortest fine step, deck
    extra: vec4f,     // the shafts' strength; unused; 1 when `sun` is the Dynamic lighting's; the sun's strength
    prev: mat4x4f,    // last frame's world-to-clip for this eye
};

// The sky cube's numbers (`clouds_sky.wgsl`, `clouds::light::sky_stats`):
// linear light but for the lumas, which are display values.
struct SkyStats {
    ambient: vec4f,   // the upper hemisphere's mean light; the peak luma
    bounce: vec4f,    // the horizon ring's mean light; 1 when the cube holds a sky
    sun: vec4f,       // the brightest lobe's direction (world, to it); its luma
    sun_hue: vec4f,   // the lobe's light at luma 1; the mean luma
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
// cloud takes longer steps. EMPTY_RUN fine steps without cloud go back to
// coarse ones.
const COARSE: f32 = 3.0;
const MAX_STEPS: i32 = 192;
const DT_GROWTH: f32 = 0.01;
const EMPTY_RUN: i32 = 6;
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
// each octave's extinction, contribution and phase eccentricity are the
// last's times MS_ATTEN, MS_CONTRIB and MS_ECC.
const MS_OCTAVES: i32 = 4;
const MS_ATTEN: f32 = 0.4;
const MS_CONTRIB: f32 = 0.5;
const MS_ECC: f32 = 0.5;
// The phase's two Henyey-Greenstein lobes: a narrow forward one (the
// silver lining and the glow round the sun) of eccentricity G_FORWARD and
// weight FORWARD, and a broad back one of G_BACK.
const G_FORWARD: f32 = 0.85;
const G_BACK: f32 = -0.25;
const FORWARD: f32 = 0.5;
// The most the powder term takes off a thin edge seen away from the sun.
const POWDER: f32 = 0.85;
// The exposure of the cloud's light before it is stored: `1 - e^(-k x)`.
const EXPOSURE: f32 = 1.3;
// The stored colour's luma is held under TONE_CAP times the sky cube's
// peak luma, rolling off from TONE_KNEE of that cap: a cloud is never
// brighter than the painted sky's glow by more than a little.
const TONE_CAP: f32 = 1.2;
const TONE_KNEE: f32 = 0.6;
// The most of a far cloud the haze takes, and the share of the march's
// reach at which it has taken 63% of that: that share of its colour goes
// to the sky cube's along the ray, and of its cover to the painted sky.
const HAZE: f32 = 0.9;
const HAZE_REACH: f32 = 0.35;
// The coverage ends with distance: full to COVER_FADE_START of the march's
// reach (world units across the ground from the eye), none from
// COVER_FADE_END, so a deck breaks up into scattered clouds and stops
// before the reach rather than ending in a lid.
const COVER_FADE_START: f32 = 0.35;
const COVER_FADE_END: f32 = 0.8;
// The sun's gate (`sun_gate`): a cloud seen against the painted sky's
// darkest takes SUN_FLOOR of the sun, against its glow all of it, rising
// between GATE_LO and GATE_HI of the cube's peak luma; the same again for
// the sky towards the sun.
const SUN_FLOOR: f32 = 0.25;
const GATE_LO: f32 = 0.3;
const GATE_HI: f32 = 0.9;
// The sky cube's level the haze and the gate read (8 texels a face of 32:
// the painted sky blurred over about 11 degrees).
const SKY_LEVEL: f32 = 2.0;
// The cloud's density over its eroded shape: `c * smoothstep(0, EDGE, c)`,
// so a rim's optical depth rises slowly and the edge dissolves.
const EDGE: f32 = 0.25;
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
const DETAIL_REACH: f32 = 0.5;
// The sky's light at a point is shaded by the cloud AMBIENT_PROBE world
// units above it, by `e^(-AMBIENT_OCC c)`; the light bounced up from the
// ground and the lake is BOUNCE of the sky cube's horizon ring at the
// layer's base, none at its top.
const AMBIENT_PROBE: f32 = 150.0;
const AMBIENT_OCC: f32 = 0.8;
const BOUNCE: f32 = 0.3;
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
fn phase_k(c: f32, k: f32) -> f32 {
    return 4.0 * PI * mix(henyey_greenstein(c, G_BACK * k), henyey_greenstein(c, G_FORWARD * k), FORWARD);
}

// The sun's light a point scatters to the eye, over the sun's, under
// optical depth `d` towards the sun, seen at cosine `cos_sun` to it: the
// sum of MS_OCTAVES octaves of Beer's law and the phase, each octave's
// light going further (less extinction), dimmer, and more evenly spread.
// Deep in a cloud the later octaves are what is left: dark, never black.
fn sun_scatter(d: f32, cos_sun: f32) -> f32 {
    var sum = 0.0;
    var a = 1.0;
    var b = 1.0;
    var k = 1.0;
    for (var i = 0; i < MS_OCTAVES; i++) {
        sum += b * beer(a * d) * phase_k(cos_sun, k);
        a *= MS_ATTEN;
        b *= MS_CONTRIB;
        k *= MS_ECC;
    }
    return sum;
}

// The powder term (Schneider, Horizon Zero Dawn): a point with little cloud
// round it (`c` here, `d` towards the sun) has had little light scattered
// into it, so a cloud's thin edges and the cracks between its billows are
// darker, by POWDER wherever the view is more than 60 degrees from the
// sun, fading out towards it.
fn powder_dim(c: f32, d: f32, cos_sun: f32) -> f32 {
    return mix(1.0, powder(3.0 * c + d), POWDER * (1.0 - smoothstep(0.5, 1.0, cos_sun)));
}

// The sky's light at a point, over the item's `ambient`: `bottom` of it at
// the layer's base rising to all of it at the top (`hl`, the height in the
// layer), and a cloud's own lower parts shaded by the cloud above them
// (`hn`, the height in its own cloud).
fn ambient_share(hl: f32, hn: f32, bottom: f32) -> f32 {
    return mix(bottom, 1.0, clamp(hl, 0.0, 1.0)) * mix(0.55, 1.0, clamp(hn, 0.0, 1.0));
}

// The light bounced up from the ground and the lake at layer height `hl`,
// over the item's `ambient`: BOUNCE at the base, none at the top.
fn bounce(hl: f32) -> f32 {
    return BOUNCE * (1.0 - clamp(hl, 0.0, 1.0));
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

// The stored colour `c` with its luma held under TONE_CAP times the sky
// cube's peak luma (none with no cube), its hue kept.
fn tone_capped(c: vec3f) -> vec3f {
    if !sky_valid() {
        return c;
    }
    let l = luma_of(c);
    return c * (capped_luma(l, TONE_CAP * sky.ambient.w) / max(l, 1e-5));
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

// Towards the sun: the Dynamic lighting's when it runs, else the sky
// cube's brightest lobe, else the item's (or the frame's noted) sun.
fn to_sun() -> vec3f {
    if cp.extra.z > 0.5 || !sky_valid() {
        return cp.sun.xyz;
    }
    return sky.sun.xyz;
}

// The sun's light on the clouds: the item's tint times its strength for
// the Dynamic lighting's sun or with no cube, else the cube's lobe's hue
// times the strength.
fn sun_colour() -> vec3f {
    if cp.extra.z > 0.5 || !sky_valid() {
        return cp.sun_light.rgb;
    }
    return sky.sun_hue.rgb * cp.extra.w;
}

// The sun's share on a cloud seen along `dir`: SUN_FLOOR against the
// painted sky's dark side rising to all of it against its glow (the
// cube's luma there over its peak), times the same towards the sun, so
// a cloud warms only on the glow side. All of it with no cube.
fn sun_gate(dir: vec3f) -> f32 {
    if !sky_valid() {
        return 1.0;
    }
    let peak = max(sky.ambient.w, 1e-3);
    let behind = luma_of(sky_at(dir)) / peak;
    let toward = luma_of(sky_at(to_sun())) / peak;
    return mix(SUN_FLOOR, 1.0, smoothstep(GATE_LO, GATE_HI, behind)) * mix(SUN_FLOOR, 1.0, smoothstep(GATE_LO, GATE_HI, toward));
}

// The sky's light on the clouds from above: the cube's upper hemisphere,
// or the item's `ambient` with no cube.
fn sky_light() -> vec3f {
    return select(cp.ambient.rgb, sky.ambient.rgb, sky_valid());
}

// The ground's light the bounce lifts: the cube's horizon ring (the
// painted haze and mountains), or the item's `ambient` with no cube.
fn ground_light() -> vec3f {
    return select(cp.ambient.rgb, sky.bounce.rgb, sky_valid());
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
    return clamp(remap(c, m * strength * reach, 1.0, 0.0, 1.0), 0.0, 1.0);
}

// The density over the eroded cloud `c`: the faint parts thinned further
// (`c * smoothstep(0, EDGE, c)`), so a rim's optical depth rises slowly
// over its eroded strands and the edge dissolves into the sky rather than
// ending in an outline. A core (`c` at EDGE or more) is unchanged.
fn soften(c: f32) -> f32 {
    return c * smoothstep(0.0, EDGE, c);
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

// The larger sample a coarse step takes in place of a fetch: the most
// coverage and no curl.
const NO_LARGE: vec4f = vec4f(1.0, 0.5, 0.5, 0.5);

// The weather at world point `w` (`weather_cloud`: coverage, top, deck),
// its coverage ending with the distance across the ground from the eye
// (`distance_cover`).
fn weather_at(w: vec3f) -> vec3f {
    let weather = textureSampleLevel(weather_tex, tile_smp, along_wind(w.xy + cp.wind.xy, cp.ray0.w) * cp.scale.z, 0.0);
    let wc = weather_cloud(cp.layer.z, cp.march.w, cp.sun_light.w, weather);
    return vec3f(wc.x * distance_cover(length(w.xy - cp.eye.xy), cp.depth.z), wc.yz);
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
// share (0 beyond DETAIL_REACH of the reach: its mean, no fetch). Zero
// outside the layer and in clear sky.
fn cloud_in(w: vec3f, wc: vec3f, big: vec4f, detail: i32, foot: f32, near: f32) -> vec2f {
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
    var c = shape_cloud(s, cover * large_scale(big), top, h, cp.ray_y.w, wc.z);
    if detail == SHAPE || c <= 0.0 {
        return vec2f(soften(c), hn);
    }
    var d = vec4f(0.5);
    if detail == FINE && near > 0.0 {
        // The detail, drawn out by the square root of the stretch and curled
        // by the shape's Worley octaves, so the frayed edges swirl into
        // strands; past DETAIL_REACH its mean.
        let fine_curl = vec3f(s.g - 0.5, s.b - 0.5, 0.0) * cp.eye.w;
        let pd = vec3f(along_wind(w.xy + cp.wind.xy * 1.5, sqrt(cp.ray0.w)), w.z) * cp.scale.y + fine_curl;
        let detail_lod = lod_of(foot, cp.scale.y, f32(textureDimensions(detail_tex).x));
        d = mix(vec4f(0.5), textureSampleLevel(detail_tex, tile_smp, pd, detail_lod), near);
    }
    // SHADE: the detail's mean in place of its texel, so the light sees the
    // eroded cloud's extent and a rim the detail has thinned is lit through
    // (the silver lining), without a fetch.
    c = erode(c, d, hn, cp.scale.w, cp.ray_y.w);
    return vec2f(soften(c), hn);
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
// sample.
fn light_depth(w: vec3f, sun: vec3f, wc: vec3f, big: vec4f, foot: f32, near: f32) -> f32 {
    let n = f32(LIGHT_STEPS);
    let stride = LIGHT_REACH / (n * (n + 3.0) * 0.25);
    var od = 0.0;
    var at = 0.0;
    for (var i = 0; i < LIGHT_STEPS; i++) {
        let len = stride * (1.0 + f32(i) * 0.5);
        at += len;
        let detail = select(SHADE, FINE, i < FINE_LIGHT);
        od += cloud_in(w + sun * (at - 0.5 * len), wc, big, detail, max(foot, 0.5 * len), near).x * len;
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

fn march(px: vec2f, stored: f32) -> Marched {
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
    // item's shortest or DT_GROWTH of the distance, whichever is longer.
    let dt0 = cp.march.z / len;
    let spread = cone();
    let sun_dir = to_sun();
    let cos_sun = dot(dir, sun_dir);
    // The sun's light on this ray's clouds, gated by the painted sky behind
    // them; the sky's light from above and the ground's from below.
    let sun_light = sun_colour() * sun_gate(dir);
    let sky_lit = sky_light();
    let ground = ground_light();
    let detail_reach = DETAIL_REACH * reach;
    var t = r.x + max(dt0, r.x * DT_GROWTH) * COARSE * dither(dir);
    var coarse = true;
    var empty = 0;
    var trans = 1.0;
    var light = vec3f(0.0);
    var front = 0.0;
    for (var i = 0; i < MAX_STEPS; i++) {
        if trans <= cp.march.y * 1.001 || t >= r.y {
            break;
        }
        let dt = max(dt0, t * DT_GROWTH);
        let w = cp.eye.xyz + d * t;
        let dist = t * len;
        let foot = max(dist * spread, 0.5 * dt * len);
        let wc = weather_at(w);
        if coarse {
            let big = dt * COARSE;
            if wc.x <= 0.0 {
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
        let c = cloud_in(w, wc, large, FINE, foot, near);
        if c.x > 0.0 {
            empty = 0;
            let sigma = c.x * cp.layer.w;
            let od = light_depth(w, sun_dir, wc, large, foot, near);
            let sun = sun_scatter(od, cos_sun) * powder_dim(c.x, od, cos_sun);
            // The sky's light, darker low in the layer, in a cloud's base
            // and under the cloud above; and the ground's bounce from below.
            let hl = height_of(w.z);
            let above = cloud_in(w + vec3f(0.0, 0.0, AMBIENT_PROBE), wc, large, SHAPE, 4.0 * foot, 0.0).x;
            let ambient = sky_lit * ambient_share(hl, c.y, cp.ambient.w) * exp(-AMBIENT_OCC * above) + ground * bounce(hl);
            let s = sun_light * sun + ambient;
            // Never below the floor: a wisp stays see-through.
            let tr = max(exp(-sigma * dt * len), cp.march.y / trans);
            // Energy-conserving: what one step scatters, as the step's
            // own extinction lets it (albedo 1).
            light += trans * s * (1.0 - tr);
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
    if trans >= 1.0 {
        return nothing();
    }
    let cover = 1.0 - trans;
    let front_t = front / max(cover, 1e-4);
    let dist = front_t * len;
    // The cloud's own colour (the light over its cover) through the
    // exposure and under the painted sky's cap; the haze takes its share of
    // that colour to the painted sky along the ray and of its cover away,
    // so a far cloud thins into the sky behind it.
    let h = haze(dist, reach);
    let colour = mix(tone_capped(tone(light / max(cover, 1e-4))), haze_colour(dir), h);
    // The cover also fades below the fade's elevation at the horizon, so
    // the painted horizon (its haze and mountains) stays.
    let alpha = cover * (1.0 - h) * smoothstep(0.0, max(cp.sun.w, 1e-3), abs(dir.z));
    if alpha <= 1e-4 {
        return nothing();
    }
    return Marched(vec4f(colour * alpha, 1.0 - alpha), front_t);
}

@fragment
fn fs_march(@builtin(position) pos: vec4f) -> Marched {
    let k = i32(cp.march.x);
    let origin = vec2i(floor(pos.xy)) * k;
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
    let current = textureLoad(tex_a, q, 0);
    if cp.wind.w < 0.5 {
        return current;
    }
    let last = vec2i(textureDimensions(tex_a)) - 1;
    let here = vec4f(ycocg(current.rgb), current.a);
    var lo = here;
    var hi = here;
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let s = textureLoad(tex_a, clamp(q + vec2i(i, j), vec2i(0), last), 0);
            let y = vec4f(ycocg(s.rgb), s.a);
            lo = min(lo, y);
            hi = max(hi, y);
        }
    }
    // Where this texel's cloud (or, with none, the march's far end) was on
    // last frame's screen.
    let d = ray_at(vec2f(q * i32(cp.march.x)) + 0.5 * cp.march.x);
    let reach = cp.depth.z / length(d);
    let world = cp.eye.xyz + d * min(textureLoad(dist_tex, q, 0).r, reach);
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
    return mix(previous, current, cp.wind.z);
}

// ---------------------------------------------------------------- shafts

// The sun's shafts at a march texel (Mitchell, "Volumetric light
// scattering as a post-process", GPU Gems 3): the clear sky round the sun
// (the resolved transmittance over sky texels, brightest at the sun)
// blurred along the line to the sun's place on the screen, so the gaps of
// a deck and the notches of a ridge throw rays of light. `tex_a` is the
// resolved history. None when the sun is behind the eye or below the
// horizon, or the item's `shafts` is 0. The sun is `to_sun`'s.
@fragment
fn fs_shafts(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let q = vec2i(floor(pos.xy));
    let px = vec2f(q) * cp.march.x + 0.5 * cp.march.x;
    let forward = cp.ray0.xyz / max(length(cp.ray0.xyz), 1e-6);
    let sun_dir = to_sun();
    let facing = dot(sun_dir, forward);
    let fade = smoothstep(0.1, 0.5, facing) * smoothstep(-0.02, 0.06, sun_dir.z) * cp.extra.x;
    if fade <= 0.0 {
        return vec4f(0.0);
    }
    // The sun's place: its direction scaled to a unit component along
    // forward, less the centre ray, in ndc along the per-ndc rays.
    let s = sun_dir / facing - cp.ray0.xyz;
    let ndc = vec2f(dot(s, cp.ray_x.xyz) / dot(cp.ray_x.xyz, cp.ray_x.xyz), dot(s, cp.ray_y.xyz) / dot(cp.ray_y.xyz, cp.ray_y.xyz));
    let sun_px = vec2f(cp.rect.x + (ndc.x * 0.5 + 0.5) * cp.rect.z, cp.rect.y + (0.5 - ndc.y * 0.5) * cp.rect.w);
    let step = (sun_px - px) * (SHAFT_SPAN / f32(SHAFT_TAPS));
    let last = vec2i(textureDimensions(scene_depth)) - 1;
    let lo = cp.rect.xy;
    let hi = cp.rect.xy + cp.rect.zw - 1.0;
    // A fixed dither of the first tap: no banding, and nothing to flicker.
    var at = px + step * direction_hash(normalize(ray_at(px)), 11u);
    var sum = 0.0;
    var weight = 1.0;
    for (var i = 0; i < SHAFT_TAPS; i++) {
        let p = clamp(at, lo, hi);
        let clear = textureSampleLevel(tex_a, edge_smp, p / (cp.march.x * cp.sizes.xy), 0.0).a;
        let open = select(0.0, 1.0, textureLoad(scene_depth, clamp(vec2i(p), vec2i(0), last), 0) >= cp.depth.y);
        let glow = pow(max(dot(normalize(ray_at(p)), sun_dir), 0.0), SHAFT_FOCUS);
        sum += clear * open * glow * weight;
        weight *= SHAFT_DECAY;
        at += step;
    }
    return vec4f(sum / f32(SHAFT_TAPS) * SHAFT_GAIN * fade, 0.0, 0.0, 0.0);
}

// ---------------------------------------------------------------- composite

@fragment
fn fs_composite(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let uv = pos.xy / (cp.march.x * cp.sizes.xy);
    let c = textureSampleLevel(tex_a, edge_smp, uv, 0.0);
    let q = min(vec2i(floor(pos.xy / cp.march.x)), vec2i(cp.sizes.xy) - 1);
    let front = textureLoad(dist_tex, q, 0).r;
    let surface = surface_t(textureLoad(scene_depth, vec2i(floor(pos.xy)), 0));
    // 0 where the pixel's surface stands in front of the cloud.
    let shown = smoothstep(front * 0.9, front, surface);
    // The shafts light the air in front of whatever is there, in the sun's
    // colour as the painted sky towards it lets it through.
    let sun_dir = to_sun();
    let shafts = textureSampleLevel(shaft_tex, edge_smp, uv, 0.0).r * sun_colour() * sun_gate(sun_dir);
    return vec4f(c.rgb * shown + shafts, mix(1.0, c.a, shown));
}
