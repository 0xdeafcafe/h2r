// The particle draw (docs/rewrites/native-render/objects/native-particles.md, "GPU particle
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
}

// The D3D diagonal: (0,1,2), (0,2,3).
const CORNERS = array<vec2<f32>, 6>(
    vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
    vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 1.0),
);

// The quad's two axes, along which a corner's turned offset (x, y) lays
// it, and the factor on its alpha: program `class + 7` of the `particle`
// vrtx (particle_system.rs `orientation`; docs/rewrites/native-render/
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

// The strip draw (docs/rewrites/native-render/objects/native-particles.md, "Contrails and effect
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
    out.uv = uv;
    out.next_uv = uv;
    out.colour = colour;
    out.blend = 0.0;
    out.w = dot(view.w_row, vec4<f32>(position, 1.0));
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
    return w_stored(in, strip_combined(in));
}

// The weather plate (ribbon_draw.rs `PLATE_STRIDE`; docs/rewrites/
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
