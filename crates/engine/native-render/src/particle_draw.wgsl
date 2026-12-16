// The particle draw (docs/engine/native-render/objects/native-particles.md, "GPU particle
// systems"): one instance a particle, read straight from the system's
// buffer, six vertices a quad. The instance count is the update's, in the
// indirect arguments; no vertex buffer. The structs are
// particle_common.wgsl's, prepended by particle_compute.rs.
//
// The strip draw below (ribbon_draw.rs) shares the view, the sprite, the
// outputs and the W-buffered depth: contrails, effect quads and
// billboards, each one strip of its own vertices.

struct View {
    clip_from_world: mat4x4<f32>,
    right: vec4<f32>,
    up: vec4<f32>,
    w_row: vec4<f32>,
    // (full scale, clip min, clip max, flags: 1 floor, 2 clamp).
    depth: vec4<f32>,
    // The eye's world position (c[7]).
    eye: vec4<f32>,
    // The viewport in target texels (x, y, width, height): where a soft
    // draw finds a particle centre's pixel (`surface_side`).
    viewport: vec4<f32>,
    // The system's origin in xyz, w 1 when it has one: the point
    // `surface_side` tests for all its particles.
    origin: vec4<f32>,
}

@group(0) @binding(0) var<storage, read> particles: array<Particle>;
@group(0) @binding(1) var<uniform> view: View;
@group(0) @binding(2) var sprite: texture_2d<f32>;
@group(0) @binding(3) var sprite_sampler: sampler;
// The system's definition: the draw reads its `look`.
@group(0) @binding(8) var<uniform> definition: Definition;
// The frame as it was before this draw (engine texture 23, target 0x17),
// read only by the distortion fragments, so the other pipelines' layouts
// leave it out. It has the target's extent.
@group(0) @binding(9) var frame_copy: texture_2d<f32>;

struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) next_uv: vec2<f32>,
    @location(2) colour: vec4<f32>,
    @location(3) blend: f32,
    // The W-buffer value (fs_w).
    @location(4) w: f32,
    // The world position, which the lit draws take the sun at
    // (particle_light.rs).
    @location(5) world: vec3<f32>,
    // The soft draw's fade depth in W-buffer units (`soft_k`): a share
    // of the particle's radius. 0 for a strip.
    @location(6) soft: f32,
    // 1 where the particle's centre is on the camera's side of the
    // transparent surfaces at its pixel (`surface_side`): its fragments
    // are hidden by them as by the opaque scene. 0 otherwise.
    @location(7) @interpolate(flat) surface: f32,
}

// The share of a particle's radius over which a soft fragment fades in
// from the surface behind it (native-particles.md, "Soft particles").
const SOFT_SHARE: f32 = 0.5;

// The D3D diagonal: (0,1,2), (0,2,3).
const CORNERS = array<vec2<f32>, 6>(
    vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
    vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 1.0),
);

// The quad's two axes, along which a corner's turned offset (x, y) lays
// it, and the factor on its alpha: program `class + 7` of the `particle`
// vrtx (particle_system.rs `orientation`; docs/engine/native-render/
// objects/native-particles.md, "Orientations"). Each is the program's
// arithmetic: normalising by inverseSqrt as its rsq does.
struct Facing {
    u: vec3<f32>,
    v: vec3<f32>,
    fade: f32,
}

fn facing(p: Particle) -> Facing {
    var f: Facing;
    // Program 7: c[5] and c[4]; its fade term is 1.
    f.u = view.right.xyz;
    f.v = view.up.xyz;
    f.fade = 1.0;
    let orientation = definition.look.orientation;
    if (orientation == 0u) {
        return f;
    }
    let axis = vec3<f32>(p.axis_x, p.axis_y, p.axis_z);
    let n = axis * inverseSqrt(dot(axis, axis));
    let to_centre = p.position - view.eye.xyz;
    let d = abs(dot(to_centre * inverseSqrt(dot(to_centre, to_centre)), n));
    var edge: f32;
    if (orientation == 1u) {
        // Program 8: r6 the axis, r7 = normalize(cross(centre - eye, r6));
        // r10.x = 1 - |d|^4.
        f.u = n;
        let c = cross(to_centre, n);
        f.v = c * inverseSqrt(dot(c, c));
        let d2 = d * d;
        edge = 1.0 - d2 * d2;
    } else {
        // Program 9: r5 the x axis when axis.z^2 >= 0.99 |axis|^2 (c[168]
        // (1, 0, 0.99, 42)), else z; r6 = normalize(cross(axis, r5)),
        // r7 = normalize(cross(axis, r6)); r10.x = 1 - (1 - |d|)^4.
        let r = select(vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(1.0, 0.0, 0.0), axis.z * axis.z >= 0.99 * dot(axis, axis));
        let a = cross(axis, r);
        f.u = a * inverseSqrt(dot(a, a));
        let b = cross(axis, f.u);
        f.v = b * inverseSqrt(dot(b, b));
        let e = 1.0 - d;
        let e2 = e * e;
        edge = 1.0 - e2 * e2;
    }
    // r10.x = v15.w * r10.x + (1 - v15.w), into oD1.w.
    let k = definition.look.edge_fade;
    f.fade = k * edge + (1.0 - k);
    return f;
}

fn particle_vertex(v: u32, i: u32) -> Out {
    let p = particles[i];
    var corners = CORNERS;
    let c = corners[v];
    let local = vec2<f32>(mix(p.corners.x, p.corners.z, c.x), mix(p.corners.y, p.corners.w, c.y)) * p.size;
    let s = sin(p.rotation);
    let k = cos(p.rotation);
    let turned = vec2<f32>(local.x * k - local.y * s, local.x * s + local.y * k);
    let f = facing(p);
    let world = p.position + f.u * turned.x + f.v * turned.y;
    var out: Out;
    out.clip = view.clip_from_world * vec4<f32>(world, 1.0);
    out.uv = p.window.xy + c * p.window.zw;
    out.next_uv = p.next_window.xy + c * p.next_window.zw;
    out.colour = unpack4x8unorm(p.colour);
    out.colour.a = out.colour.a * f.fade;
    out.blend = p.blend;
    out.w = dot(view.w_row, vec4<f32>(world, 1.0));
    out.world = world;
    // The radius: the corners' farthest reach, times the size; the W row's
    // length turns world units along the view into W units.
    let reach = max(max(abs(p.corners.x), abs(p.corners.z)), max(abs(p.corners.y), abs(p.corners.w))) * abs(p.size);
    out.soft = SOFT_SHARE * reach * length(view.w_row.xyz);
    return out;
}

@vertex
fn vs(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> Out {
    return particle_vertex(v, i);
}

// The depth-test-only draw of a camera-facing quad
// (particle_system.rs `early_depth`): the quad lies in one plane of
// constant W, so the W-buffer value `w_depth` stores is one value for all
// its pixels and is the vertices' clip z over clip w, which the hardware
// tests before the fragment shader runs. The matrix's own clip of z (what
// the rasteriser did before the fragment wrote its own depth) and the W
// clip range cull the whole quad by sending every vertex outside.
@vertex
fn vs_early(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> Out {
    return early_vertex(v, i);
}

fn early_vertex(v: u32, i: u32) -> Out {
    var out = particle_vertex(v, i);
    let d = w_depth(out.w);
    if (d.y == 0.0 || out.clip.z < 0.0 || out.clip.z > out.clip.w) {
        out.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    } else {
        out.clip.z = d.x * out.clip.w;
    }
    return out;
}

fn sprite_colour(in: Out) -> vec4<f32> {
    let a = textureSample(sprite, sprite_sampler, in.uv);
    let b = textureSample(sprite, sprite_sampler, in.next_uv);
    return mix(a, b, in.blend) * in.colour;
}

// The final combiner of each particle pass (particle_compute.rs
// `Program`): 0 the sprite times the colour, 1 its rgb times the colour's
// alpha, 2 its rgb times its own alpha.
fn shaded(in: Out, program: u32) -> vec4<f32> {
    let s = sprite_colour(in);
    if (program == 1u) {
        return vec4<f32>(s.rgb * in.colour.a, s.a);
    }
    if (program == 2u) {
        return vec4<f32>(s.rgb * s.a, s.a);
    }
    return s;
}

// D3D's alpha test, ALPHAFUNC greater than `reference` (ALPHAREF), on
// the 8-bit alpha.
fn alpha_over(c: vec4<f32>, reference: f32) -> vec4<f32> {
    if (round(clamp(c.a, 0.0, 1.0) * 255.0) <= reference) {
        discard;
    }
    return c;
}

// As the blended passes set it: ALPHAREF 1.
fn alpha_tested(c: vec4<f32>) -> vec4<f32> {
    return alpha_over(c, 1.0);
}

// particle_alphatest leaves ALPHAREF as the last pass restored it: 0
// (particle_compute.rs `Blend::AlphaTest`).
fn alpha_tested_zero(c: vec4<f32>) -> vec4<f32> {
    return alpha_over(c, 0.0);
}

// particle_additive_tint's combiner (effect_shader_additive_tint,
// implementation 0): t the sprite pair mixed by the frame blend (stage
// 0), v the colour; r0 = (1 - v.rgb) t^4 + v.rgb t (stages 1 to 3); the
// final combiner c0.a (t v) + (1 - c0.a) r0, alpha t.a v.a; `m` is c0.a.
// particle_alpha_blend_tint's (effect_shader_alphablend_tint) has the same
// four stages and the final combiner r0 alone: `m` 0, whatever the look's
// `tint_mix` (its template binds no c0).
fn tint_mixed(in: Out, m: f32) -> vec4<f32> {
    let a = textureSample(sprite, sprite_sampler, in.uv);
    let b = textureSample(sprite, sprite_sampler, in.next_uv);
    let t = mix(a, b, in.blend);
    let v = in.colour;
    let t2 = t.rgb * t.rgb;
    let r0 = (vec3<f32>(1.0) - v.rgb) * (t2 * t2) + v.rgb * t.rgb;
    let rgb = clamp(m * (t.rgb * v.rgb) + (1.0 - m) * r0, vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(rgb, t.a * v.a);
}

// particle_alpha_blend_distortion's pass (effect_shader_alphablend_
// distortion, implementation 0, vertex program particle_distortion): stage
// 0 the sprite pair mixed by the frame blend; stage 1 BUMPENVMAP of the
// frame at oT1, the corner's screen pixel (the fragment's own position
// here, the target's texels), offset by the bump matrix times t0.rg mapped
// to -1..1 (D3D: du = m00 s + m10 t, dv = m01 s + m11 t, in guest pixels,
// so times the render scale); final t1.rgb v1.rgb, alpha v1.a. The frame is
// sampled before any discard.
fn distorted(in: Out) -> vec4<f32> {
    let a = textureSample(sprite, sprite_sampler, in.uv);
    let b = textureSample(sprite, sprite_sampler, in.next_uv);
    let t = mix(a, b, in.blend);
    let s = t.rg * 2.0 - vec2<f32>(1.0);
    let m = definition.look.bump;
    let offset = vec2<f32>(m.x * s.x + m.z * s.y, m.y * s.x + m.w * s.y) * view.eye.w;
    let size = vec2<f32>(textureDimensions(frame_copy));
    let frame = textureSampleLevel(frame_copy, sprite_sampler, (in.clip.xy + offset) / size, 0.0);
    return vec4<f32>(frame.rgb * in.colour.rgb, in.colour.a);
}

@fragment
fn fs_distortion(in: Out) -> @location(0) vec4<f32> {
    return alpha_tested_zero(distorted(in));
}

@fragment
fn fs(in: Out) -> @location(0) vec4<f32> {
    return shaded(in, 0u);
}

@fragment
fn fs_additive_tint(in: Out) -> @location(0) vec4<f32> {
    return tint_mixed(in, definition.look.tint_mix);
}

@fragment
fn fs_tested(in: Out) -> @location(0) vec4<f32> {
    return alpha_tested(shaded(in, 0u));
}

@fragment
fn fs_colour_alpha_tested(in: Out) -> @location(0) vec4<f32> {
    return alpha_tested(shaded(in, 1u));
}

@fragment
fn fs_own_alpha(in: Out) -> @location(0) vec4<f32> {
    return shaded(in, 2u);
}

@fragment
fn fs_own_alpha_tested_zero(in: Out) -> @location(0) vec4<f32> {
    return alpha_tested_zero(shaded(in, 2u));
}

@fragment
fn fs_tint_tested(in: Out) -> @location(0) vec4<f32> {
    return alpha_tested(tint_mixed(in, 0.0));
}

struct Stored {
    @location(0) colour: vec4<f32>,
    @builtin(frag_depth) depth: f32,
}

// The W-buffered draw: the depth tested is the guest's W-buffer value, as
// its programs store it (cull_gpu.rs `DepthModel::program`): W held to
// the clip range (out of it culled, or clamped), floored for an integer
// format, over the full scale. `x` is the depth, `y` 0 for a culled W.
fn w_depth(w_in: f32) -> vec2<f32> {
    let flags = u32(view.depth.w);
    var w = w_in;
    if (w < view.depth.y || w > view.depth.z) {
        if ((flags & 2u) == 0u) {
            return vec2<f32>(0.0, 0.0);
        }
        w = clamp(w, view.depth.y, view.depth.z);
    }
    if ((flags & 1u) != 0u) {
        w = floor(w);
    }
    return vec2<f32>(clamp(w / view.depth.x, 0.0, 1.0), 1.0);
}

// `colour` is sampled first, in uniform control flow.
fn w_stored(in: Out, colour: vec4<f32>) -> Stored {
    let d = w_depth(in.w);
    if (d.y == 0.0) {
        discard;
    }
    var out: Stored;
    out.colour = colour;
    out.depth = d.x;
    return out;
}

@fragment
fn fs_w(in: Out) -> Stored {
    return w_stored(in, shaded(in, 0u));
}

@fragment
fn fs_w_tested(in: Out) -> Stored {
    return w_stored(in, alpha_tested(shaded(in, 0u)));
}

@fragment
fn fs_w_colour_alpha_tested(in: Out) -> Stored {
    return w_stored(in, alpha_tested(shaded(in, 1u)));
}

@fragment
fn fs_w_own_alpha(in: Out) -> Stored {
    return w_stored(in, shaded(in, 2u));
}

@fragment
fn fs_w_additive_tint(in: Out) -> Stored {
    return w_stored(in, tint_mixed(in, definition.look.tint_mix));
}

@fragment
fn fs_w_distortion(in: Out) -> Stored {
    return w_stored(in, alpha_tested_zero(distorted(in)));
}

@fragment
fn fs_w_own_alpha_tested_zero(in: Out) -> Stored {
    return w_stored(in, alpha_tested_zero(shaded(in, 2u)));
}

@fragment
fn fs_w_tint_tested(in: Out) -> Stored {
    return w_stored(in, alpha_tested(tint_mixed(in, 0.0)));
}

// The strip draw (docs/engine/native-render/objects/native-particles.md, "Contrails and effect
// quads"): world-space vertices of a strip, the bitmap times the vertex
// colour, combined as the setup's blend mode builds the combiner
// (contrail_material.rs `material`) or as the flare pass builds it, and
// the depth tested the guest's W-buffer value (`w_stored`).
struct StripDraw {
    // x: the blend mode; y: 1 for the three-stage combiner; z: 1 for the
    // lens-flare pass's combiner.
    mode: vec4<u32>,
    // x: the flare combiner's register 8 (its V1 alpha).
    values: vec4<f32>,
}

@group(0) @binding(4) var<uniform> strip: StripDraw;

fn strip_out(position: vec3<f32>, uv: vec2<f32>, colour: vec4<f32>) -> Out {
    var out: Out;
    out.clip = view.clip_from_world * vec4<f32>(position, 1.0);
    // Held inside the far plane: a sprite at the sky's distance (a lens
    // flare's reflection, a few units short of far) is faced at the
    // sealed scene's camera, not the drawn one, so a corner can lean past
    // far and the clipper cut a wedge out of it. The W-buffer value
    // (`w_depth`, from `out.w`) still decides what is drawn.
    if (out.clip.w > 0.0) {
        out.clip.z = min(out.clip.z, out.clip.w);
    }
    out.uv = uv;
    out.next_uv = uv;
    out.colour = colour;
    out.blend = 0.0;
    out.w = dot(view.w_row, vec4<f32>(position, 1.0));
    out.world = position;
    out.soft = 0.0;
    return out;
}

// A contrail's or billboard's vertex: position, texture coordinates, a
// D3DCOLOR.
@vertex
fn vs_strip(
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) colour: vec4<f32>,
) -> Out {
    return strip_out(position, uv, colour);
}

// An effect quad's vertex: position and texture coordinates; the colour
// is white.
@vertex
fn vs_strip_plain(@location(0) position: vec3<f32>, @location(1) uv: vec2<f32>) -> Out {
    return strip_out(position, uv, vec4<f32>(1.0));
}

// The combiner the blend mode builds. Stage 0 is the bitmap times the
// vertex colour for rgb, and the bitmap's alpha for alpha. The mode adds
// a stage: 0 and 7 times the vertex alpha into alpha; 1, 5 fade the rgb
// to white by the vertex alpha, 2 to grey; 3, 4, 6 and 7 times it into
// rgb. The others (8 to 11) add an empty stage.
fn strip_combined(in: Out) -> vec4<f32> {
    let t = textureSample(sprite, sprite_sampler, in.uv);
    let c = t * in.colour;
    let mode = strip.mode.x;
    var rgb = c.rgb;
    var alpha = t.a;
    if (strip.mode.y != 0u) {
        // Three stages (material block flag bit 1): the bitmap squared,
        // squared again, then blended to the bitmap by the vertex colour:
        // (1 - v) * t^4 + v * t.
        let t2 = t.rgb * t.rgb;
        rgb = (vec3<f32>(1.0) - in.colour.rgb) * (t2 * t2) + in.colour.rgb * t.rgb;
    }
    if (strip.mode.z != 0u) {
        // The flare pass (0x0002e11f..0x0002e15b): V1 = s (1 - v), R0 =
        // t^2, R1 = R0^2, V0 = v t; the final combiner V1 R0 R1 + V0, its
        // alpha the vertex alpha.
        let t2 = t.rgb * t.rgb;
        let v1 = strip.values.x * (vec3<f32>(1.0) - in.colour.rgb);
        rgb = clamp(v1 * (t2 * t2 * t2) + in.colour.rgb * t.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
        alpha = in.colour.a;
    }
    if (mode == 0u || mode == 7u) {
        alpha = c.a;
    }
    if (mode == 1u || mode == 5u) {
        rgb = rgb * in.colour.a + (1.0 - in.colour.a);
    }
    if (mode == 2u) {
        rgb = rgb * in.colour.a + 0.5 * (1.0 - in.colour.a);
    }
    if (mode == 3u || mode == 4u || mode == 6u || mode == 7u) {
        rgb = rgb * in.colour.a;
    }
    return vec4<f32>(rgb, alpha);
}

@fragment
fn fs_strip_w(in: Out) -> Stored {
    let colour = strip_combined(in);
    if (strip.mode.z != 0u) {
        // A lens flare's reflection stands at the sky's distance, a few
        // units inside the far plane, in the view's plane: a fragment of a
        // large sprite a hair past it must not be dropped (a quarter of
        // the sprite went missing), so its W is held inside the clip range,
        // under the stored depth of the sky (`sky_depth`, 0.999).
        var out: Stored;
        out.colour = colour;
        let held = clamp(in.w, view.depth.y, view.depth.z * 0.9985);
        out.depth = clamp(select(held, floor(held), (u32(view.depth.w) & 1u) != 0u) / view.depth.x, 0.0, 1.0);
        return out;
    }
    return w_stored(in, colour);
}

// The weather plate (ribbon_draw.rs `PLATE_STRIDE`; docs/engine/
// native-render/objects/native-particles.md, "Weather"): a view-sized
// sheet of four vertices in guest pixels. The guest binds the scene's
// depth (its target 3) to stage 0 and the layers' bitmaps to stages 1 to 3
// (here `sprite`, `plate_layer1`, `plate_layer2`), and runs the combiner
// `weather_place::kind3` defines (weather_fade.rs, which runs it on the
// CPU): a fade from the sheet's near end over the scene's depth word,
// times the layers' tinted alphas laid over one another, in the plate's
// fill colour. The sheet's depth is one W-buffer value, at the near end.
//
// The guest's layer coordinates are affine over the sheet (corners `-size`
// to `size`, scrolled), so a fragment computes them, and their gradient,
// from its place in the viewport (weather_scene.rs `layer`). Nothing is
// interpolated or differentiated per 2x2 quad: interpolated coordinates
// sampled another mip in 2-pixel stripes along Apple's 32-pixel tiles.
struct PlateDraw {
    // The sheet's window edges in guest pixels: left, top, right, bottom.
    window: vec4<f32>,
    // Each layer's scrolled coordinates at the sheet's centre in xy, in
    // [0, 1); half the sheet's span of them in zw.
    layers: array<vec4<f32>, 3>,
    // Each layer's tint in rgb (a byte over 255), the sheet's W-buffer
    // value in w.
    tint: vec4<f32>,
    // The viewport in target pixels: x, y, width, height.
    viewport: vec4<f32>,
    // The final combiner's c0, the plate's colour, in rgb.
    fill: vec4<f32>,
    // The near end's low and high bytes, stage 6's `hi` and `lo`.
    near: vec4<f32>,
    // The multipliers of `r1.a` in stages 4, 5 and 6.
    scale: vec4<f32>,
}

@group(0) @binding(5) var<uniform> plate: PlateDraw;
@group(0) @binding(6) var plate_layer1: texture_2d<f32>;
@group(0) @binding(7) var plate_layer2: texture_2d<f32>;
// The scene's depth as target 3: `a` depth bits 23..16, `r` 15..8.
@group(0) @binding(10) var plate_depth: texture_2d<f32>;

@vertex
fn vs_strip_plate(@location(0) pixel: vec2<f32>) -> @builtin(position) vec4<f32> {
    let unit = (pixel - plate.window.xy) / (plate.window.zw - plate.window.xy);
    return vec4<f32>(unit.x * 2.0 - 1.0, 1.0 - unit.y * 2.0, 0.0, 1.0);
}

// Layer `l` of `bitmap` at `unit` (0 to 1 across the sheet), its gradient
// one target pixel's step: the same mip at every pixel of the sheet.
fn plate_sample(bitmap: texture_2d<f32>, l: vec4<f32>, unit: vec2<f32>) -> vec4<f32> {
    let uv = l.xy + l.zw * (unit * 2.0 - 1.0);
    let px = l.zw * (2.0 / plate.viewport.zw);
    return textureSampleGrad(bitmap, sprite_sampler, uv, vec2<f32>(px.x, 0.0), vec2<f32>(0.0, px.y));
}

// A combiner register's range.
fn plate_held(x: f32) -> f32 {
    return clamp(x, -1.0, 1.0);
}

// Stages 0 to 6's `r1.a` at the scene's depth word `d`, as the final
// combiner reads it (weather_fade.rs `PlateCombiner::fade`): the top 16
// bits less the near end's, with the borrow across the bytes, scaled by
// the far end's slope.
fn plate_fade(d: vec4<f32>) -> f32 {
    let low_byte = plate.near.x;
    // Stage 2's mux: no borrow while the middle byte is not below the
    // near end's low byte.
    let carry = round(d.r * 255.0) >= round(low_byte * 255.0);
    let borrow = select(1.0, 0.0, carry);
    let low = plate_held(plate_held(d.r - low_byte) + borrow);
    var high = plate_held(plate_held(d.a - plate.near.y) - borrow / 255.0);
    high = plate_held(high * plate.scale.x);
    high = plate_held(high * plate.scale.y);
    return clamp((high * plate.near.z + low * plate.near.w) * plate.scale.z, 0.0, 1.0);
}

@fragment
fn fs_strip_plate(@builtin(position) frag: vec4<f32>) -> Stored {
    let unit = (frag.xy - plate.viewport.xy) / plate.viewport.zw;
    let t1 = plate_sample(sprite, plate.layers[0], unit);
    let t2 = plate_sample(plate_layer1, plate.layers[1], unit);
    let t3 = plate_sample(plate_layer2, plate.layers[2], unit);
    let lit = clamp(vec3<f32>(t1.a, t2.a, t3.a) * plate.tint.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    let cover = 1.0 - (1.0 - lit.x) * (1.0 - lit.y) * (1.0 - lit.z);
    let alpha = clamp(plate_fade(textureLoad(plate_depth, vec2<i32>(frag.xy), 0)) * cover, 0.0, 1.0);
    // The alpha test, GREATER 0.
    if alpha <= 0.0 {
        discard;
    }
    var out: Stored;
    // Premultiplied, for the ONE / INVSRCALPHA blend.
    out.colour = vec4<f32>(plate.fill.rgb * alpha, alpha);
    out.depth = clamp(plate.tint.w / view.depth.x, 0.0, 1.0);
    return out;
}

// The live sun on blended particles and the shadow smoke casts
// (docs/engine/native-render/objects/native-particles.md, "Sun and smoke
// shadows"; particle_light.rs). Under Lighting Dynamic the alpha-blended
// templates draw with the `fs_lit_*` entries: retail's program with its
// colour times `particle_lit`. The opacity map is the blended particles
// seen from the sun (`vs_smoke`, `fs_smoke`): the product of their
// transmittance and the nearest one's depth along the sun. `fs_smoke_shade`
// multiplies the scene under the smoke before the particles draw. The sun
// lookup is shaders::psh::SUN_WGSL's block and cascades, moved to group 0
// at bindings 11 to 13 (particle_light::sun_wgsl, prepended).

struct ParticleLight {
    // xyz: the opacity map's centre (the eye); w: its half width, world units.
    centre: vec4<f32>,
    // x: the sun's share of a particle's light (`particle.sun`); y: the
    // map's half depth along the sun; z: the opacity gain
    // (`particle.shadow`); w: 1 when the map was drawn this frame.
    params: vec4<f32>,
    // The view's rectangle in the target's texels: x, y, width, height.
    rect: vec4<f32>,
}

@group(0) @binding(14) var<uniform> particle_light: ParticleLight;
@group(0) @binding(15) var smoke_through: texture_2d<f32>;
@group(0) @binding(16) var smoke_near: texture_2d<f32>;
@group(0) @binding(17) var scene_depth: texture_depth_2d;
// The transparent surfaces' depth (surface_depth.rs), read by the soft
// draws where the view drew one (`View.depth.w` has SURFACES).
@group(0) @binding(18) var surface_depth: texture_depth_2d;

// particle_light::EDGE
const SMOKE_EDGE: f32 = 1024.0;

// The sun's axes (sun_world::light_axes): u and v across the map, w away
// from the sun.
fn smoke_axes() -> array<vec3<f32>, 3> {
    var w = vec3<f32>(0.0, 0.0, -1.0);
    let l = length(xps_sun.light.xyz);
    if (l > 1e-6) {
        w = -xps_sun.light.xyz / l;
    }
    let r = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), abs(w.z) < 0.9);
    let u = normalize(cross(r, w));
    return array<vec3<f32>, 3>(u, cross(w, u), w);
}

// World `p` on the opacity map: xy its texture coordinates (y down), z its
// depth along the sun, 0 the sun's end. The centre is snapped to the map's
// texels across, so the shadow does not crawl as the eye moves.
fn smoke_map(p: vec3<f32>) -> vec3<f32> {
    let a = smoke_axes();
    let hw = particle_light.centre.w;
    let texel = 2.0 * hw / SMOKE_EDGE;
    let c = particle_light.centre.xyz;
    let cu = floor(dot(a[0], c) / texel) * texel;
    let cv = floor(dot(a[1], c) / texel) * texel;
    let x = (dot(a[0], p) - cu) / hw;
    let y = (dot(a[1], p) - cv) / hw;
    let d = particle_light.params.y;
    let z = (dot(a[2], p) - dot(a[2], c) + d) / (2.0 * d);
    return vec3<f32>(x * 0.5 + 0.5, 0.5 - y * 0.5, z);
}

// The smoke's transmittance towards the sun at world `p`: 1 with no map,
// off it, or nearer the sun than the nearest smoke there (faded in over one
// world unit past it).
fn smoke_through_at(p: vec3<f32>) -> f32 {
    if (particle_light.params.w < 0.5) {
        return 1.0;
    }
    let m = smoke_map(p);
    if (any(m.xy < vec2<f32>(0.0)) || any(m.xy > vec2<f32>(1.0)) || m.z < 0.0 || m.z > 1.0) {
        return 1.0;
    }
    let t = textureSampleLevel(smoke_through, sprite_sampler, m.xy, 0.0).r;
    let nearest = textureSampleLevel(smoke_near, sprite_sampler, m.xy, 0.0).r;
    let fade = 1.0 / (2.0 * particle_light.params.y);
    let past = smoothstep(nearest, nearest + fade, m.z);
    return mix(1.0, clamp(t, 0.0, 1.0), past);
}

// The sun maps' lit fraction at world `p`, offset 1.5 texels towards the
// sun: the lesser of the static map's and the moving map's, four 2x2
// compares a texel apart each, light off a map or with the sun term off.
// The same lookup as shaders::psh's `xps_sun_map_lit`, without the
// receiver's slope.
fn particle_map_lit(k: i32, layer: i32, p: vec3<f32>) -> f32 {
    let to_sun = xps_sun.light.xyz;
    let q = vec4<f32>(p + to_sun * (1.5 * xps_sun.info[k].x), 1.0);
    let x = dot(xps_sun.cascade[4 * k], q);
    let y = dot(xps_sun.cascade[4 * k + 1], q);
    let z = dot(xps_sun.cascade[4 * k + 2], q);
    let reach = max(abs(x), abs(y));
    if (reach >= 1.0 || z < 0.0 || z > 1.0) {
        return 1.0;
    }
    var scale = 1.0;
    if (k == 1) { scale = 0.5; }
    let uv = vec2<f32>(x * 0.5 + 0.5, 0.5 - y * 0.5) * scale;
    // Half a texel (sun_world::EDGE, 1024).
    let o = 0.5 / 1024.0;
    let ref_z = clamp(z - xps_sun.info[k].y, 0.0, 1.0);
    var sum = 0.0;
    sum += textureSampleCompareLevel(xps_sun_map, xps_sun_cmp, uv + vec2<f32>(-o, -o), layer, ref_z);
    sum += textureSampleCompareLevel(xps_sun_map, xps_sun_cmp, uv + vec2<f32>(o, -o), layer, ref_z);
    sum += textureSampleCompareLevel(xps_sun_map, xps_sun_cmp, uv + vec2<f32>(-o, o), layer, ref_z);
    sum += textureSampleCompareLevel(xps_sun_map, xps_sun_cmp, uv + vec2<f32>(o, o), layer, ref_z);
    return mix(1.0, sum * 0.25, clamp((1.0 - reach) / 0.2, 0.0, 1.0));
}

fn particle_sun_lit(p: vec3<f32>) -> f32 {
    if (xps_sun.off.w == 0.0) {
        return 1.0;
    }
    return min(particle_map_lit(0, i32(xps_sun.split.z), p), particle_map_lit(1, 2, p));
}

// The live sun's strength with the Glamour boost (shaders::psh
// `xps_sun_receive`'s).
fn particle_sun_strength() -> f32 {
    return (1.0 + xps_sun.light.w) * (1.0 + xps_sun.split.w);
}

// A blended particle's colour under the sun (particle_light::particle_factor):
// `(1 - s) + s * lit * strength`, `lit` the cascades at the particle times
// the smoke between it and the sun. A share of 0 or the sun term off is
// the colour itself.
fn particle_lit(c: vec4<f32>, p: vec3<f32>) -> vec4<f32> {
    let s = clamp(particle_light.params.x, 0.0, 1.0);
    if (s <= 0.0 || xps_sun.off.w == 0.0) {
        return c;
    }
    let lit = particle_sun_lit(p) * smoke_through_at(p);
    let k = (1.0 - s) + s * lit * particle_sun_strength();
    return vec4<f32>(c.rgb * k, c.a);
}

@fragment
fn fs_lit_tested(in: Out) -> @location(0) vec4<f32> {
    return alpha_tested(particle_lit(shaded(in, 0u), in.world));
}

@fragment
fn fs_w_lit_tested(in: Out) -> Stored {
    return w_stored(in, alpha_tested(particle_lit(shaded(in, 0u), in.world)));
}

@fragment
fn fs_lit_colour_alpha_tested(in: Out) -> @location(0) vec4<f32> {
    return alpha_tested(particle_lit(shaded(in, 1u), in.world));
}

@fragment
fn fs_w_lit_colour_alpha_tested(in: Out) -> Stored {
    return w_stored(in, alpha_tested(particle_lit(shaded(in, 1u), in.world)));
}

@fragment
fn fs_lit_tint_tested(in: Out) -> @location(0) vec4<f32> {
    return alpha_tested(particle_lit(tint_mixed(in, 0.0), in.world));
}

@fragment
fn fs_w_lit_tint_tested(in: Out) -> Stored {
    return w_stored(in, alpha_tested(particle_lit(tint_mixed(in, 0.0), in.world)));
}

// Soft particles (docs/engine/native-render/objects/native-particles.md,
// "Soft particles"; the Soft Particles row). The pass holds the scene's
// depth read-only (`scene_depth`, the depth attachment's own texture, no
// copy), so a fragment reads the W-buffer value of the surface behind it.
// The draw's W-buffer value is its own as `w_depth` makes it: out of the
// clip range it is dropped, as the hard draw drops it. The fragment's
// contribution is scaled by `soft_k`: 0 at or behind the surface (the hard
// test's discard), rising to 1 over `in.soft` W units in front of it.
// Halo 2 had no such fade: Off draws `fs_w_*` and its hard test.
//
// Each `*_soft` entry is the non-W entry of the same name with the fade
// last, drawn by `vs_soft` or `vs_early_soft`; the pipeline tests depth on
// the attachment only for a camera-facing quad (`vs_early_soft`, its W in
// the clip z), and otherwise tests nothing and leaves it to the fade
// (particle_compute.rs `ParticleDraw::build`).

// The fade at the fragment: 0 behind the scene's surface, 1 at `soft` W
// units in front of it, smooth between; 0 or 1 alone where `soft` is 0.
// A particle on the camera's side of the transparent surfaces
// (`in.surface`) takes the nearer of the opaque scene and the surfaces
// as what hides it, for the cut and the fade alike.
fn soft_k(in: Out) -> f32 {
    let d = w_depth(in.w);
    if (d.y == 0.0) {
        discard;
    }
    let at = vec2<i32>(in.clip.xy);
    var scene = textureLoad(scene_depth, at, 0);
    if (in.surface > 0.5) {
        scene = min(scene, textureLoad(surface_depth, at, 0));
    }
    let gap = (scene - d.x) * view.depth.x;
    if (gap < 0.0) {
        discard;
    }
    if (in.soft <= 0.0) {
        return 1.0;
    }
    return smoothstep(0.0, 1.0, clamp(gap / in.soft, 0.0, 1.0));
}

// particle_system.rs `depth::SURFACES`.
const SURFACES: u32 = 4u;
// particle_system.rs `depth::SURFACE_BIAS`: world units the tested point
// moves towards the eye, so an effect born on the glass is in front.
const SURFACE_BIAS: f32 = 0.05;

// The side of the transparent surfaces a system's particles are on, one
// answer for the whole particle (a per-pixel compare cannot tell: a floor
// is nearer than the centre at the bottom of the screen). The tested point
// is the system's origin (`view.origin`, `w` 1: where its effect or emitter
// was born, the same for all its particles, so a detonation that scatters
// its centres below a glass floor is still on the camera's side), else the
// particle's centre, either moved `SURFACE_BIAS` towards the eye. 1 where
// that point is nearer than the surfaces' depth at its own pixel, with no
// surface there, or off screen; 0 where it is behind a surface (an
// explosion seen through a window, which the opaque scene alone hides),
// and 0 where the view drew no surfaces.
fn surface_side(centre: vec3<f32>) -> f32 {
    if ((u32(view.depth.w) & SURFACES) == 0u) {
        return 0.0;
    }
    let born = select(centre, view.origin.xyz, view.origin.w > 0.5);
    let to_eye = view.eye.xyz - born;
    let reach = length(to_eye);
    let position = born + to_eye * (min(SURFACE_BIAS, reach) / max(reach, 1e-6));
    let c = view.clip_from_world * vec4<f32>(position, 1.0);
    let d = w_depth(dot(view.w_row, vec4<f32>(position, 1.0)));
    if (c.w <= 0.0 || d.y == 0.0) {
        return 1.0;
    }
    let ndc = c.xy / c.w;
    if (abs(ndc.x) > 1.0 || abs(ndc.y) > 1.0) {
        return 1.0;
    }
    let pixel = view.viewport.xy + vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5) * view.viewport.zw;
    let size = vec2<i32>(textureDimensions(surface_depth));
    let at = clamp(vec2<i32>(floor(pixel)), vec2<i32>(0, 0), size - vec2<i32>(1, 1));
    return select(0.0, 1.0, d.x < textureLoad(surface_depth, at, 0));
}

// The soft draws' vertices: `vs` and `vs_early` with the particle's side
// of the surfaces.
@vertex
fn vs_soft(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> Out {
    var out = particle_vertex(v, i);
    out.surface = surface_side(particles[i].position);
    return out;
}

@vertex
fn vs_early_soft(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> Out {
    var out = early_vertex(v, i);
    out.surface = surface_side(particles[i].position);
    return out;
}

// A blend that weighs the colour by its alpha (SRCALPHA): the alpha fades.
fn soft_alpha(in: Out, c: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(c.rgb, c.a * soft_k(in));
}

// A blend that adds the colour as it is (ONE, INVSRCALPHA): all of it fades.
fn soft_whole(in: Out, c: vec4<f32>) -> vec4<f32> {
    return c * soft_k(in);
}

@fragment
fn fs_soft(in: Out) -> @location(0) vec4<f32> {
    return soft_alpha(in, shaded(in, 0u));
}

@fragment
fn fs_tested_soft(in: Out) -> @location(0) vec4<f32> {
    return soft_alpha(in, alpha_tested(shaded(in, 0u)));
}

@fragment
fn fs_colour_alpha_tested_soft(in: Out) -> @location(0) vec4<f32> {
    return soft_whole(in, alpha_tested(shaded(in, 1u)));
}

@fragment
fn fs_own_alpha_soft(in: Out) -> @location(0) vec4<f32> {
    return soft_whole(in, shaded(in, 2u));
}

@fragment
fn fs_additive_tint_soft(in: Out) -> @location(0) vec4<f32> {
    return soft_alpha(in, tint_mixed(in, definition.look.tint_mix));
}

@fragment
fn fs_tint_tested_soft(in: Out) -> @location(0) vec4<f32> {
    return soft_alpha(in, alpha_tested(tint_mixed(in, 0.0)));
}

@fragment
fn fs_distortion_soft(in: Out) -> @location(0) vec4<f32> {
    return soft_alpha(in, alpha_tested_zero(distorted(in)));
}

@fragment
fn fs_lit_tested_soft(in: Out) -> @location(0) vec4<f32> {
    return soft_alpha(in, alpha_tested(particle_lit(shaded(in, 0u), in.world)));
}

@fragment
fn fs_lit_colour_alpha_tested_soft(in: Out) -> @location(0) vec4<f32> {
    return soft_whole(in, alpha_tested(particle_lit(shaded(in, 1u), in.world)));
}

@fragment
fn fs_lit_tint_tested_soft(in: Out) -> @location(0) vec4<f32> {
    return soft_alpha(in, alpha_tested(particle_lit(tint_mixed(in, 0.0), in.world)));
}

struct SmokeOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) next_uv: vec2<f32>,
    @location(2) colour: vec4<f32>,
    @location(3) blend: f32,
    // Depth along the sun on the map (smoke_map's z).
    @location(4) depth: f32,
}

// A particle's quad seen from the sun: the same corners, size and turn as
// its draw, laid across the sun's axes, on the opacity map.
@vertex
fn vs_smoke(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> SmokeOut {
    let p = particles[i];
    var corners = CORNERS;
    let c = corners[v];
    let local = vec2<f32>(mix(p.corners.x, p.corners.z, c.x), mix(p.corners.y, p.corners.w, c.y)) * p.size;
    let s = sin(p.rotation);
    let k = cos(p.rotation);
    let turned = vec2<f32>(local.x * k - local.y * s, local.x * s + local.y * k);
    let a = smoke_axes();
    let world = p.position + a[0] * turned.x + a[1] * turned.y;
    let m = smoke_map(world);
    var out: SmokeOut;
    out.clip = vec4<f32>(m.x * 2.0 - 1.0, 1.0 - m.y * 2.0, 0.5, 1.0);
    out.uv = p.window.xy + c * p.window.zw;
    out.next_uv = p.next_window.xy + c * p.next_window.zw;
    out.colour = unpack4x8unorm(p.colour);
    out.blend = p.blend;
    out.depth = m.z;
    return out;
}

struct SmokeTargets {
    // Multiplied in: what of the sun passes.
    @location(0) through: vec4<f32>,
    // The least kept: the nearest smoke's depth.
    @location(1) nearest: vec4<f32>,
}

@fragment
fn fs_smoke(in: SmokeOut) -> SmokeTargets {
    let a = textureSample(sprite, sprite_sampler, in.uv);
    let b = textureSample(sprite, sprite_sampler, in.next_uv);
    let t = mix(a, b, in.blend);
    let opacity = clamp(t.a * in.colour.a * particle_light.params.z, 0.0, 1.0);
    var out: SmokeTargets;
    out.through = vec4<f32>(1.0 - opacity, 0.0, 0.0, 1.0);
    out.nearest = vec4<f32>(select(1.0, clamp(in.depth, 0.0, 1.0), opacity > 1.0 / 255.0), 0.0, 0.0, 1.0);
    return out;
}

@vertex
fn vs_smoke_shade(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

// The world position of the scene's surface at target texel `px` whose
// W-buffer value is `w`: the two clip rows that give the pixel's x and y
// over clip w, and the W row, solved for the point.
fn smoke_world(px: vec2<f32>, w: f32) -> vec3<f32> {
    let r = particle_light.rect;
    let ndc = vec2<f32>(2.0 * (px.x - r.x) / r.z - 1.0, 1.0 - 2.0 * (px.y - r.y) / r.w);
    let m = view.clip_from_world;
    let r0 = vec4<f32>(m[0].x, m[1].x, m[2].x, m[3].x);
    let r1 = vec4<f32>(m[0].y, m[1].y, m[2].y, m[3].y);
    let r3 = vec4<f32>(m[0].w, m[1].w, m[2].w, m[3].w);
    let ra = r0 - ndc.x * r3;
    let rb = r1 - ndc.y * r3;
    let rc = view.w_row;
    let bc = cross(rb.xyz, rc.xyz);
    let det = dot(ra.xyz, bc);
    if (abs(det) < 1e-20) {
        return vec3<f32>(0.0);
    }
    let rhs = vec3<f32>(-ra.w, -rb.w, w - rc.w);
    return (rhs.x * bc + rhs.y * cross(rc.xyz, ra.xyz) + rhs.z * cross(ra.xyz, rb.xyz)) / det;
}

// The scene under smoke in the sun (particle_light::ground_factor):
// `1 - s * min(lit * strength, 1) * (1 - T)`, multiplied into the colour.
@fragment
fn fs_smoke_shade(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let r = particle_light.rect;
    let s = clamp(particle_light.params.x, 0.0, 1.0);
    let d = textureLoad(scene_depth, vec2<i32>(frag.xy), 0);
    if (s <= 0.0 || xps_sun.off.w == 0.0 || d >= 1.0 || frag.x < r.x || frag.y < r.y || frag.x >= r.x + r.z || frag.y >= r.y + r.w) {
        return vec4<f32>(1.0);
    }
    let p = smoke_world(frag.xy, d * view.depth.x);
    let t = smoke_through_at(p);
    if (t >= 1.0) {
        return vec4<f32>(1.0);
    }
    let sun = min(particle_sun_lit(p) * particle_sun_strength(), 1.0);
    let k = 1.0 - s * sun * (1.0 - t);
    return vec4<f32>(k, k, k, 1.0);
}
