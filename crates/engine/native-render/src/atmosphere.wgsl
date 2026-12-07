// The atmosphere's LUTs (docs/engine/native-render/lighting/dynamic-live-gi.md,
// "Sky light"; Hillaire, EGSR 2020). The CPU reference is
// native_render::atmosphere::model, which the solve's sky SH and the sun's
// colour come from; these passes draw the same model for the passes that
// read it per pixel or per froxel.
//
//   cs_transmittance  256 x 64: the transmittance to the top of the air
//                     from altitude h along cos-zenith mu (u = (mu + 1) / 2,
//                     v = sqrt(h / H)); 0 where the ray meets the ground
//   cs_multi          32 x 32: psi_ms, the multiple scattering's light per
//                     unit scattering at altitude h (v = h / H) under a sun
//                     of cos-zenith mu_s (u = (mu_s + 1) / 2)
//                     (both written with texel i at u = i / (n - 1) and
//                     read through `unit_to_uv`, Bruneton's remap)
//   cs_sky_view       192 x 108: the sky's radiance by world direction
//                     (u: azimuth / 2 pi, v: (1 - cos zenith) / 2) from the
//                     eye's altitude, times the sun's light
//   cs_aerial         32 x 32 x 32: the aerial perspective of the view:
//                     texel (x, y) the view ray through screen uv
//                     ((x + 0.5) / 32, (y + 0.5) / 32), slice z the light
//                     scattered in from the eye to view depth
//                     (z + 1) / 32 * max depth (rgb, times the sun's light)
//                     and the transmittance's mean (a)
//
// Lengths in the air are km; the view's are world units, times
// `radii.w` (atmo.scale) on the way in.

struct Atmo {
    rayleigh: vec4f,  // rgb: scattering per km at the ground; w: scale height, km
    mie: vec4f,       // x: scattering, y: extinction per km at the ground; z: scale height; w: g
    ozone: vec4f,     // rgb: absorption per km at the tent's peak; w: the ground's albedo
    radii: vec4f,     // the ground's and the top's radius, km; the eye's altitude, km; km a world unit
    sun: vec4f,       // xyz: towards the sun; w: 1 when the LUTs are live (Dynamic)
    light: vec4f,     // rgb: the sun's light the radiance is scaled by; w: the aerial LUT's depth, world units
    eye: vec4f,       // xyz: the eye, world; w: the world z the eye's altitude is over
    ray0: vec4f,      // the ray through ndc (0, 0), unit along forward
    ray_x: vec4f,     // the ray's change per ndc x
    ray_y: vec4f,     // the ray's change per ndc y
}

@group(0) @binding(0) var<uniform> atmo: Atmo;
@group(0) @binding(1) var smp: sampler;
@group(0) @binding(2) var transmittance_lut: texture_2d<f32>;
@group(0) @binding(3) var multi_lut: texture_2d<f32>;
@group(0) @binding(4) var out2: texture_storage_2d<rgba16float, write>;
@group(0) @binding(5) var out3: texture_storage_3d<rgba16float, write>;

const PI: f32 = 3.14159265;
const OZONE_CENTRE: f32 = 25.0;
const OZONE_HALF: f32 = 15.0;
const AERIAL: u32 = 32u;

fn height_span() -> f32 {
    return atmo.radii.y - atmo.radii.x;
}

// Scattering (Rayleigh rgb, Mie) and extinction (rgb) at altitude h, km.
struct Air {
    rayleigh: vec3f,
    mie: f32,
    extinction: vec3f,
}

fn air_at(h: f32) -> Air {
    let hh = max(h, 0.0);
    let r = exp(-hh / atmo.rayleigh.w);
    let m = exp(-hh / atmo.mie.z);
    let o = max(1.0 - abs(hh - OZONE_CENTRE) / OZONE_HALF, 0.0);
    var a: Air;
    a.rayleigh = atmo.rayleigh.rgb * r;
    a.mie = atmo.mie.x * m;
    a.extinction = a.rayleigh + vec3f(atmo.mie.y * m) + atmo.ozone.rgb * o;
    return a;
}

// The distance from radius r along cos-zenith mu to the ground, or -1.
fn to_ground(r: f32, mu: f32) -> f32 {
    if mu >= 0.0 {
        return -1.0;
    }
    let d = r * r * (mu * mu - 1.0) + atmo.radii.x * atmo.radii.x;
    if d < 0.0 {
        return -1.0;
    }
    let t = -r * mu - sqrt(d);
    return select(-1.0, t, t > 0.0);
}

// The distance from radius r along mu to the top of the air.
fn to_top(r: f32, mu: f32) -> f32 {
    let d = r * r * (mu * mu - 1.0) + atmo.radii.y * atmo.radii.y;
    return max(-r * mu + sqrt(max(d, 0.0)), 0.0);
}

fn rayleigh_phase(c: f32) -> f32 {
    return 3.0 / (16.0 * PI) * (1.0 + c * c);
}

// Cornette-Shanks.
fn mie_phase(c: f32) -> f32 {
    let g = atmo.mie.w;
    let k = 3.0 / (8.0 * PI) * (1.0 - g * g) / (2.0 + g * g);
    return k * (1.0 + c * c) / pow(max(1.0 + g * g - 2.0 * g * c, 1e-4), 1.5);
}

// Bruneton's unit-range remap: the LUT passes write texel i at x =
// i / (n - 1), so x 0 and 1 are the end texels' centres, half a texel in
// from the edges (atmosphere::model's `bilinear` reads the same way).
fn unit_to_uv(x: vec2f, n: vec2u) -> vec2f {
    let size = vec2f(n);
    return 0.5 / size + x * (1.0 - 1.0 / size);
}

fn transmittance_at(h: f32, mu: f32) -> vec3f {
    let x = vec2f((clamp(mu, -1.0, 1.0) + 1.0) * 0.5, sqrt(clamp(h / height_span(), 0.0, 1.0)));
    return textureSampleLevel(transmittance_lut, smp, unit_to_uv(x, textureDimensions(transmittance_lut)), 0.0).rgb;
}

fn multi_at(h: f32, mu_s: f32) -> vec3f {
    let x = vec2f((clamp(mu_s, -1.0, 1.0) + 1.0) * 0.5, clamp(h / height_span(), 0.0, 1.0));
    return textureSampleLevel(multi_lut, smp, unit_to_uv(x, textureDimensions(multi_lut)), 0.0).rgb;
}

@compute @workgroup_size(8, 8)
fn cs_transmittance(@builtin(global_invocation_id) id: vec3u) {
    let size = textureDimensions(out2);
    if id.x >= size.x || id.y >= size.y {
        return;
    }
    let mu = 2.0 * f32(id.x) / f32(size.x - 1u) - 1.0;
    let v = f32(id.y) / f32(size.y - 1u);
    let r = atmo.radii.x + height_span() * v * v;
    if to_ground(r, mu) > 0.0 {
        textureStore(out2, id.xy, vec4f(0.0, 0.0, 0.0, 1.0));
        return;
    }
    let len = to_top(r, mu);
    let n = 40;
    let dt = len / f32(n);
    var od = vec3f(0.0);
    for (var i = 0; i < n; i++) {
        let t = (f32(i) + 0.5) * dt;
        let h = sqrt(r * r + t * t + 2.0 * r * mu * t) - atmo.radii.x;
        od += air_at(h).extinction * dt;
    }
    textureStore(out2, id.xy, vec4f(exp(-od), 1.0));
}

@compute @workgroup_size(8, 8)
fn cs_multi(@builtin(global_invocation_id) id: vec3u) {
    let size = textureDimensions(out2);
    if id.x >= size.x || id.y >= size.y {
        return;
    }
    let mu_s = 2.0 * f32(id.x) / f32(size.x - 1u) - 1.0;
    let r = atmo.radii.x + height_span() * f32(id.y) / f32(size.y - 1u);
    let sun = vec3f(sqrt(max(1.0 - mu_s * mu_s, 0.0)), 0.0, mu_s);
    let pos = vec3f(0.0, 0.0, r);
    var sum_l = vec3f(0.0);
    var sum_f = vec3f(0.0);
    for (var i = 0; i < 8; i++) {
        let z = 1.0 - 2.0 * (f32(i) + 0.5) / 8.0;
        let s = sqrt(max(1.0 - z * z, 0.0));
        for (var j = 0; j < 8; j++) {
            let phi = 2.0 * PI * (f32(j) + 0.5) / 8.0;
            let dir = vec3f(s * cos(phi), s * sin(phi), z);
            let ground = to_ground(r, z);
            let t_max = select(to_top(r, z), ground, ground > 0.0);
            let n = 16;
            let dt = t_max / f32(n);
            var through = vec3f(1.0);
            var l = vec3f(0.0);
            var f = vec3f(0.0);
            for (var k = 0; k < n; k++) {
                let p = pos + dir * ((f32(k) + 0.5) * dt);
                let rp = length(p);
                let a = air_at(rp - atmo.radii.x);
                let scatter = a.rayleigh + vec3f(a.mie);
                let ts = transmittance_at(rp - atmo.radii.x, dot(p, sun) / rp);
                let fall = exp(-a.extinction * dt);
                let kept = (vec3f(1.0) - fall) / max(a.extinction, vec3f(1e-9));
                l += through * scatter * ts * (1.0 / (4.0 * PI)) * kept;
                f += through * scatter * kept;
                through *= fall;
            }
            if ground > 0.0 {
                let pg = pos + dir * ground;
                let mu_g = dot(normalize(pg), sun);
                l += through * transmittance_at(0.0, mu_g) * max(mu_g, 0.0) * atmo.ozone.w / PI;
            }
            sum_l += l;
            sum_f += f;
        }
    }
    let l2 = sum_l / 64.0;
    let fms = min(sum_f / 64.0, vec3f(0.99));
    textureStore(out2, id.xy, vec4f(l2 / (vec3f(1.0) - fms), 1.0));
}

// What a stretch of air gives the eye: the light scattered in and the
// transmittance through it.
struct Scattered {
    light: vec3f,
    through: vec3f,
}

fn scatter_along(r: f32, dir: vec3f, len: f32, n: i32) -> Scattered {
    return scatter_along_from(vec3f(0.0, 0.0, r), dir, len, n);
}

@compute @workgroup_size(8, 8)
fn cs_sky_view(@builtin(global_invocation_id) id: vec3u) {
    let size = textureDimensions(out2);
    if id.x >= size.x || id.y >= size.y {
        return;
    }
    let phi = 2.0 * PI * (f32(id.x) + 0.5) / f32(size.x);
    let mu = 1.0 - 2.0 * (f32(id.y) + 0.5) / f32(size.y);
    let s = sqrt(max(1.0 - mu * mu, 0.0));
    let dir = vec3f(s * cos(phi), s * sin(phi), mu);
    let r = atmo.radii.x + atmo.radii.z;
    let ground = to_ground(r, mu);
    let len = select(to_top(r, mu), ground, ground > 0.0);
    let sc = scatter_along(r, dir, len, 24);
    textureStore(out2, id.xy, vec4f(sc.light * atmo.light.rgb, 1.0));
}

@compute @workgroup_size(8, 8)
fn cs_aerial(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= AERIAL || id.y >= AERIAL {
        return;
    }
    let uv = (vec2f(id.xy) + 0.5) / f32(AERIAL);
    let ndc = vec2f(2.0 * uv.x - 1.0, 1.0 - 2.0 * uv.y);
    let ray = atmo.ray0.xyz + ndc.x * atmo.ray_x.xyz + ndc.y * atmo.ray_y.xyz;
    // View depth t is along the forward-unit ray: the distance is t * |ray|.
    let stretch = length(ray);
    let dir = ray / max(stretch, 1e-6);
    let km = atmo.radii.w;
    let r = atmo.radii.x + atmo.radii.z + max(atmo.eye.z - atmo.eye.w, 0.0) * km;
    var light = vec3f(0.0);
    var through = vec3f(1.0);
    var at = 0.0;
    for (var z = 0u; z < AERIAL; z++) {
        let depth = f32(z + 1u) / f32(AERIAL) * atmo.light.w;
        let to = depth * stretch * km;
        // The slab from the last slice to this one, from where it starts.
        let sc = scatter_along_from(vec3f(0.0, 0.0, r) + dir * at, dir, to - at, 2);
        light += through * sc.light;
        through *= sc.through;
        at = to;
        let lit = select(vec4f(0.0, 0.0, 0.0, 1.0), vec4f(light * atmo.light.rgb, dot(through, vec3f(1.0 / 3.0))), atmo.sun.w > 0.5);
        textureStore(out3, vec3u(id.xy, z), lit);
    }
}

// The light scattered back along `dir` over `len` km from the point
// `start` (planet frame, km), and the transmittance along it, in `n` steps.
fn scatter_along_from(start: vec3f, dir: vec3f, len: f32, n: i32) -> Scattered {
    let sun = atmo.sun.xyz;
    let c = dot(dir, sun);
    let pr = rayleigh_phase(c);
    let pm = mie_phase(c);
    let dt = len / f32(n);
    var acc: Scattered;
    acc.light = vec3f(0.0);
    acc.through = vec3f(1.0);
    for (var k = 0; k < n; k++) {
        let p = start + dir * ((f32(k) + 0.5) * dt);
        let rp = length(p);
        let h = rp - atmo.radii.x;
        let mu_s = dot(p, sun) / rp;
        let a = air_at(h);
        let ts = transmittance_at(h, mu_s);
        let s = a.rayleigh * pr * ts + vec3f(a.mie * pm) * ts + (a.rayleigh + vec3f(a.mie)) * multi_at(h, mu_s);
        let fall = exp(-a.extinction * dt);
        acc.light += acc.through * s * (vec3f(1.0) - fall) / max(a.extinction, vec3f(1e-9));
        acc.through *= fall;
    }
    return acc;
}
