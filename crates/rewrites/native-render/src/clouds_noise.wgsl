// Clouds (docs/rewrites/native-render/post/clouds.md, "The noise"): the
// tileable noise both cloud modules share. No bindings: `clouds_make.wgsl`
// and `clouds.wgsl` are each appended to this text. `clouds::noise` holds
// the same functions on the CPU, and the GPU test compares the two.

// An integer hash (lowbias32): every bit of the input reaches every bit out.
fn hash_u32(v: u32) -> u32 {
    var x = v;
    x ^= x >> 16u;
    x *= 0x7feb352du;
    x ^= x >> 15u;
    x *= 0x846ca68bu;
    x ^= x >> 16u;
    return x;
}

fn hash3(c: vec3u, seed: u32) -> u32 {
    return hash_u32(c.x ^ hash_u32(c.y ^ hash_u32(c.z ^ seed)));
}

// The top 24 bits as a number in 0..1.
fn unit(h: u32) -> f32 {
    return f32(h >> 8u) / 16777216.0;
}

// A lattice cell wrapped into a tile of `cells` a side.
fn wrap_cell(c: vec3i, cells: i32) -> vec3u {
    return vec3u(((c % cells) + cells) % cells);
}

// Worley (cellular) noise, inverted: 1 at a feature point, 0 a cell away.
// One feature point a cell; tileable over a tile of `cells` a side.
fn worley(p: vec3f, cells: u32, seed: u32) -> f32 {
    let n = i32(cells);
    let q = p * f32(cells);
    let id = vec3i(floor(q));
    let f = q - floor(q);
    var best = 1e9;
    for (var z = -1; z <= 1; z++) {
        for (var y = -1; y <= 1; y++) {
            for (var x = -1; x <= 1; x++) {
                let d = vec3i(x, y, z);
                let h = hash3(wrap_cell(id + d, n), seed);
                let h2 = hash_u32(h);
                let h3 = hash_u32(h2);
                let v = vec3f(d) + vec3f(unit(h), unit(h2), unit(h3)) - f;
                best = min(best, dot(v, v));
            }
        }
    }
    return 1.0 - clamp(sqrt(best), 0.0, 1.0);
}

fn fade3(t: vec3f) -> vec3f {
    return t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
}

// The dot of one of Perlin's twelve edge gradients with `v`.
fn grad(h: u32, v: vec3f) -> f32 {
    var r = 0.0;
    switch h % 12u {
        case 0u: { r = v.x + v.y; }
        case 1u: { r = -v.x + v.y; }
        case 2u: { r = v.x - v.y; }
        case 3u: { r = -v.x - v.y; }
        case 4u: { r = v.x + v.z; }
        case 5u: { r = -v.x + v.z; }
        case 6u: { r = v.x - v.z; }
        case 7u: { r = -v.x - v.z; }
        case 8u: { r = v.y + v.z; }
        case 9u: { r = -v.y + v.z; }
        case 10u: { r = v.y - v.z; }
        default: { r = -v.y - v.z; }
    }
    return r;
}

fn corner(i: vec3i, c: vec3i, f: vec3f, n: i32, seed: u32) -> f32 {
    return grad(hash3(wrap_cell(i + c, n), seed), f - vec3f(c));
}

// Gradient (Perlin) noise, about -1..1, tileable over `cells` a side.
fn perlin(p: vec3f, cells: u32, seed: u32) -> f32 {
    let n = i32(cells);
    let q = p * f32(cells);
    let i = vec3i(floor(q));
    let f = q - floor(q);
    let u = fade3(f);
    let x00 = mix(corner(i, vec3i(0, 0, 0), f, n, seed), corner(i, vec3i(1, 0, 0), f, n, seed), u.x);
    let x10 = mix(corner(i, vec3i(0, 1, 0), f, n, seed), corner(i, vec3i(1, 1, 0), f, n, seed), u.x);
    let x01 = mix(corner(i, vec3i(0, 0, 1), f, n, seed), corner(i, vec3i(1, 0, 1), f, n, seed), u.x);
    let x11 = mix(corner(i, vec3i(0, 1, 1), f, n, seed), corner(i, vec3i(1, 1, 1), f, n, seed), u.x);
    return mix(mix(x00, x10, u.y), mix(x01, x11, u.y), u.z);
}

// `octaves` of gradient noise from `cells`, each twice the last's
// frequency at half its weight, mapped to 0..1.
fn perlin_fbm(p: vec3f, cells: u32, octaves: u32, seed: u32) -> f32 {
    var sum = 0.0;
    var total = 0.0;
    var amp = 1.0;
    var c = cells;
    for (var o = 0u; o < octaves; o++) {
        sum += amp * perlin(p, c, seed + o);
        total += amp;
        amp *= 0.5;
        c *= 2u;
    }
    return clamp(sum / total * 0.5 + 0.5, 0.0, 1.0);
}

// Three octaves of Worley noise, weighted 0.625, 0.25 and 0.125.
fn worley_fbm(p: vec3f, cells: u32, seed: u32) -> f32 {
    return worley(p, cells, seed) * 0.625 + worley(p, cells * 2u, seed + 1u) * 0.25
        + worley(p, cells * 4u, seed + 2u) * 0.125;
}

fn remap(x: f32, a: f32, b: f32, c: f32, d: f32) -> f32 {
    return c + (x - a) / max(b - a, 1e-6) * (d - c);
}

// A texel of the shape volume at `p` (0..1 a side): Perlin-Worley in r,
// Worley octaves of rising frequency in g, b and a.
fn shape_texel(p: vec3f) -> vec4f {
    let pf = perlin_fbm(p, 4u, 4u, 1u);
    let wf = worley_fbm(p, 4u, 10u);
    let r = clamp(remap(pf, 0.0, 1.0, wf, 1.0), 0.0, 1.0);
    return vec4f(r, worley_fbm(p, 4u, 20u), worley_fbm(p, 8u, 30u), worley_fbm(p, 16u, 40u));
}

// The detail's finest octave: Worley from 16 and 32 cells, the fibres of
// a wisp's edge.
fn fibres(p: vec3f) -> f32 {
    return worley(p, 16u, 80u) * 0.7 + worley(p, 32u, 81u) * 0.3;
}

// A texel of the detail volume: Worley octaves at three frequencies, and
// the fibres in a.
fn detail_texel(p: vec3f) -> vec4f {
    return vec4f(worley_fbm(p, 2u, 50u), worley_fbm(p, 4u, 60u), worley_fbm(p, 8u, 70u), fibres(p));
}

// A texel of the weather map at `uv`: coverage in r (Worley cells from 12 for
// distinct clouds over gradient noise for regions of more and fewer,
// stretched to fill 0..1), cloud type in g, cloud height in b, and the
// decks' coverage in a (five octaves of gradient noise from 3 cells: broad
// sheets torn by smaller gaps, stretched to fill 0..1).
fn weather_texel(uv: vec2f) -> vec4f {
    let p = vec3f(uv, 0.0);
    let raw = perlin_fbm(p, 4u, 3u, 80u) * 0.35 + worley_fbm(p, 12u, 90u) * 0.65;
    let cover = clamp(remap(raw, 0.3, 0.62, 0.0, 1.0), 0.0, 1.0);
    let kind = clamp(remap(perlin_fbm(p, 2u, 2u, 100u), 0.35, 0.65, 0.0, 1.0), 0.0, 1.0);
    let height = clamp(remap(perlin_fbm(p, 8u, 2u, 110u), 0.35, 0.65, 0.0, 1.0), 0.0, 1.0);
    let sheet = clamp(remap(perlin_fbm(p, 3u, 5u, 120u), 0.3, 0.7, 0.0, 1.0), 0.0, 1.0);
    return vec4f(cover, kind, height, sheet);
}
