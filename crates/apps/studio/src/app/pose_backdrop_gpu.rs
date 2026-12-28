//! The Pose stage's backdrop pass (docs/apps/studio/pose-studio.md,
//! "Background"): the game's frame (its colour and depth) into the stage's
//! picture, the background drawn where the frame's depth is clear. There
//! the frame's colour less its clear is added to the background, so what
//! the frame drew over nothing (a glow, an edge's antialiasing, a
//! translucent part with nothing behind it) stays over the background.
//!
//! ```text
//!  frame colour ─┐
//!  frame depth ──┼─► depth clear?  no ─► the frame's colour
//!  background ───┘                 yes ─► background + (colour − clear)
//!                                          (alpha 1 everywhere)
//! ```
//!
//! The Studio sweep is drawn per pixel from the camera's ray: the floor's
//! colour below the eye's level turning into the backdrop's above it, no
//! horizon; and where the ray meets the floor plane (the character's
//! lowest point), the contact shadow: an ellipse under the feet, pushed
//! and stretched away from the key light.
//!
//! Under the Sky background the backdrop is the sky's own frame (drawn
//! from the same eye with a far plane past the sky,
//! `pose_stage::sky_view`), read texel for texel; with none yet, the
//! frame whole. Under the Level background it is the level's frame
//! (`pose_level::level_view`) and its depth: both frames keep the game's
//! W-buffer depth from the same eye and lens, so per pixel the nearer of
//! the character and the level shows.

use std::sync::Mutex;

use frame_types::RenderCamera;
use scenario_edit::geometry::Camera;

use super::pose_background::{Background, Kind, grid};

const WGSL: &str = r"
struct U {
    eye: vec4<f32>, forward: vec4<f32>, right: vec4<f32>, up: vec4<f32>,
    // the view-space slope per NDC unit across and up, width, height
    lens: vec4<f32>,
    // kind (0 sweep, 1 colour, 2 checker, 3 sky, 4 level, 5 grid), floor shown
    // (under a sky or a level: its frame bound), shadow, floor z
    kind: vec4<f32>,
    floor: vec4<f32>, wall: vec4<f32>, clear: vec4<f32>,
    // the shadow's middle (x, y), its radius along and across the key
    shadow_at: vec4<f32>,
    // along the key's travel on the ground (x, y); whether the frame drew
    // a shadow on its clear; and the object's shadow exposure gain
    shadow_dir: vec4<f32>,
    // the projection's off-centre shift (dx, dy); under a level, the
    // character's and the level's far planes (their W-buffer depths' scale)
    shift: vec4<f32>,
    // the soles' contacts on the floor: (x, y) of the first and the second
    contact: vec4<f32>,
    // their radius, each one's strength (0: none)
    contact_k: vec4<f32>,
    // step in world units, width in pixels, strength
    fine: vec4<f32>, major: vec4<f32>,
    // floor tint, horizon glow and its falloff
    tint: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var colour: texture_2d<f32>;
@group(0) @binding(2) var depth: texture_depth_2d;
@group(0) @binding(3) var sky: texture_2d<f32>;
@group(0) @binding(4) var level_depth: texture_depth_2d;

@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

// Evaluate line widths before depth-dependent control flow so each quad
// measures the footprint of the same continuous world coordinates.
fn grid_lines(world: vec2<f32>, step: f32, width: f32) -> f32 {
    let uv = world / step;
    let footprint = max(fwidth(uv), vec2<f32>(0.00001));
    let distance = abs(fract(uv + 0.5) - 0.5) / footprint;
    let lines = (1.0 - smoothstep(vec2<f32>(0.0), vec2<f32>(width), distance))
        * (1.0 - smoothstep(vec2<f32>(0.12), vec2<f32>(0.50), footprint));
    return max(lines.x, lines.y);
}

fn grid(px: vec2<f32>) -> vec3<f32> {
    let ndc = vec2<f32>(px.x / u.lens.z * 2.0 - 1.0, 1.0 - px.y / u.lens.w * 2.0);
    let ray = normalize(u.forward.xyz + u.right.xyz * ((ndc.x + u.shift.x) * u.lens.x)
        + u.up.xyz * ((ndc.y + u.shift.y) * u.lens.y));
    let t = (u.eye.z - u.kind.w) / max(-ray.z, 0.00001);
    let p = u.eye.xy + ray.xy * t;
    let fine = grid_lines(p, u.fine.x, u.fine.y);
    let major = grid_lines(p, u.major.x, u.major.y);
    let range = u.contact_k.w;
    let fade = (1.0 - smoothstep(range * 0.18, range, t)) * smoothstep(0.0, 0.10, -ray.z);
    let glow = exp(-abs(ray.z) * u.tint.z) * u.tint.y;
    let sky = u.wall.rgb + glow * u.floor.rgb;
    let q = p - u.shadow_at.xy;
    let along = dot(q, u.shadow_dir.xy);
    let across = dot(q, vec2<f32>(-u.shadow_dir.y, u.shadow_dir.x));
    let r = length(vec2<f32>(along, across) / max(u.shadow_at.zw, vec2<f32>(0.0001)));
    let contact = u.kind.z * (1.0 - smoothstep(0.15, 1.2, r));
    let floor = sky + u.floor.rgb * (u.tint.x + fade * (fine * u.fine.z + major * u.major.z));
    return mix(sky, floor * (1.0 - contact), smoothstep(0.0, 0.045, -ray.z) * select(0.0, 1.0, t > 0.0));
}

fn backdrop(px: vec2<f32>) -> vec3<f32> {
    if (u.kind.x > 1.5) {
        let cell = max(8.0, floor(u.lens.w / 48.0));
        let c = vec2<i32>(floor(px / cell));
        let odd = ((c.x + c.y) & 1) == 1;
        return select(vec3<f32>(0.16, 0.165, 0.18), vec3<f32>(0.24, 0.245, 0.26), odd);
    }
    if (u.kind.x > 0.5 || u.kind.y < 0.5) {
        return u.wall.rgb;
    }
    let ndc = vec2<f32>(px.x / u.lens.z * 2.0 - 1.0, 1.0 - px.y / u.lens.w * 2.0);
    let d = normalize(u.forward.xyz + u.right.xyz * ((ndc.x + u.shift.x) * u.lens.x) + u.up.xyz * ((ndc.y + u.shift.y) * u.lens.y));
    // Floor to wall by the ray's height: level and below is floor, a
    // little above the eye's level is wall; smooth, so no horizon.
    let sweep = smoothstep(-0.5, 0.15, d.z);
    var c = mix(u.floor.rgb, u.wall.rgb, sweep);
    if (d.z < -0.0001) {
        let t = (u.kind.w - u.eye.z) / d.z;
        if (t > 0.0) {
            let q = u.eye.xy + d.xy * t - u.shadow_at.xy;
            let along = dot(q, u.shadow_dir.xy) / max(u.shadow_at.z, 0.0001);
            let across = dot(q, vec2<f32>(-u.shadow_dir.y, u.shadow_dir.x)) / max(u.shadow_at.w, 0.0001);
            let r = length(vec2<f32>(along, across));
            let s = u.kind.z * (1.0 - smoothstep(0.25, 1.0, r)) * (1.0 - sweep);
            // Under each sole, a tight dark contact.
            let p = u.eye.xy + d.xy * t;
            let rad = max(u.contact_k.x, 0.0001);
            let k1 = u.contact_k.y * (1.0 - smoothstep(0.15, 1.0, length(p - u.contact.xy) / rad));
            let k2 = u.contact_k.z * (1.0 - smoothstep(0.15, 1.0, length(p - u.contact.zw) / rad));
            c = c * (1.0 - s) * (1.0 - k1) * (1.0 - k2);
        }
    }
    return c;
}

// Whether the sky's frame drew texel colour `c`: not its clear.
fn sky_drawn(c: vec3<f32>) -> bool {
    return any(abs(c - u.clear.rgb) > vec3<f32>(0.6 / 255.0));
}

fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

// The sky's horizon band in column `x`: the bright drawn texels in the
// rows about the view's horizon (a third up the frame, `sky_view`; a
// seventh of the height either side), averaged, and the rim, the lowest
// row still half as bright. Only these rows, so nothing far from the
// horizon (a sun, a moon high up) colours the ground. w is -1 where the
// column has no band, or one black or near it.
fn sky_band(x: i32, size: vec2<i32>) -> vec4<f32> {
    let h = f32(size.y);
    let top = max(0, i32(h * (2.0 / 3.0 - 1.0 / 7.0)));
    let bottom = min(size.y - 1, i32(h * (2.0 / 3.0 + 1.0 / 7.0)));
    let every = max(1, size.y / 320);
    let col = clamp(x, 0, size.x - 1);
    var most = 0.0;
    for (var y = top; y <= bottom; y = y + every) {
        let c = textureLoad(sky, vec2<i32>(col, y), 0).rgb;
        if (sky_drawn(c)) {
            most = max(most, luma(c));
        }
    }
    if (most < 0.05) {
        return vec4<f32>(0.0, 0.0, 0.0, -1.0);
    }
    var sum = vec3<f32>(0.0);
    var n = 0.0;
    var rim = f32(top);
    for (var y = top; y <= bottom; y = y + every) {
        let c = textureLoad(sky, vec2<i32>(col, y), 0).rgb;
        if (sky_drawn(c)) {
            let l = luma(c);
            if (l >= most * 0.7) {
                sum = sum + c;
                n = n + 1.0;
            }
            if (l >= most * 0.5) {
                rim = f32(y);
            }
        }
    }
    return vec4<f32>(sum / n, rim);
}

// The sky's horizon colour (`u.floor`, its alpha whether the tag gives
// one), else a pale haze.
fn sky_horizon() -> vec3<f32> {
    return select(vec3<f32>(0.55, 0.62, 0.7), u.floor.rgb, u.floor.a > 0.5);
}

// The sky at `at`: its frame's texel where the sky drew. Below the
// horizon band's rim, where the sky drew nothing or something darker than
// a quarter of the band (retail skies leave out or darken what the
// level's ground hides), a hazy ground: the band's own colour (its column
// and one either side) fading toward the frame's foot, never under a
// quarter of it. Other holes take the nearest drawn colours (eight ways
// out, a quarter of the frame at most, nearer weighing more) turning into
// the sky's horizon colour away from them; never the clear.
fn sky_at(at: vec2<i32>) -> vec3<f32> {
    let s = textureLoad(sky, at, 0).rgb;
    let drawn = sky_drawn(s);
    let size = vec2<i32>(textureDimensions(sky));
    let h = f32(size.y);
    if (f32(at.y) > h * (2.0 / 3.0 - 1.0 / 7.0) && !(drawn && luma(s) > 0.3)) {
        let d = max(1, size.x / 48);
        var sum = vec3<f32>(0.0);
        var n = 0.0;
        var rim = 0.0;
        for (var k = -1; k <= 1; k = k + 1) {
            let b = sky_band(at.x + k * d, size);
            if (b.w >= 0.0) {
                sum = sum + b.rgb;
                rim = rim + b.w;
                n = n + 1.0;
            }
        }
        if (n > 0.0) {
            let band = sum / n;
            rim = rim / n;
            if (f32(at.y) > rim && (!drawn || luma(s) < luma(band) * 0.25)) {
                let t = clamp((f32(at.y) - rim) / max(h - rim, 1.0), 0.0, 1.0);
                return band * mix(1.0, 0.35, smoothstep(0.0, 1.0, t));
            }
        }
    }
    if (drawn) {
        return s;
    }
    let reach = f32(max(size.x, size.y));
    let stride = max(2.0, reach / 96.0);
    var sum = vec3<f32>(0.0);
    var weight = 0.0;
    var nearest = reach;
    for (var k = 0; k < 8; k = k + 1) {
        let a = f32(k) * 0.7853982;
        let d = vec2<f32>(cos(a), sin(a));
        for (var i = 1; i < 25; i = i + 1) {
            let p = vec2<i32>(vec2<f32>(at) + d * stride * f32(i));
            if (p.x < 0 || p.y < 0 || p.x >= size.x || p.y >= size.y) {
                break;
            }
            let c = textureLoad(sky, p, 0).rgb;
            if (sky_drawn(c)) {
                let dist = stride * f32(i);
                sum = sum + c / dist;
                weight = weight + 1.0 / dist;
                nearest = min(nearest, dist);
                break;
            }
        }
    }
    let horizon = sky_horizon();
    if (weight <= 0.0) {
        return horizon;
    }
    return mix(sum / weight, horizon, smoothstep(0.0, reach * 0.25, nearest));
}


@fragment fn fs_cutout(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let c = textureLoad(colour, vec2<i32>(pos.xy), 0);
    return vec4<f32>(mix(grid(pos.xy), c.rgb, c.a), 1.0);
}

@fragment fn fs_grid(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(grid(pos.xy), 1.0);
}

// The colour attachment holds display values. Lift the shaded base while
// leaving the brightest channel room below white, with a common RGB gain.
fn lift_object(rgb: vec3<f32>) -> vec3<f32> {
    let headroom = 1.0 - clamp(max(rgb.r, max(rgb.g, rgb.b)), 0.0, 1.0);
    return rgb * (1.0 + u.shadow_dir.w * headroom * headroom);
}

@fragment fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let at = vec2<i32>(pos.xy);
    let f = textureLoad(colour, at, 0).rgb;
    let z = textureLoad(depth, at, 0);
    var grid_colour = vec3<f32>(0.0);
    if (u.kind.x > 4.5) {
        grid_colour = grid(pos.xy);
    }
    // Under a level, whichever of the character and the level is nearer:
    // both frames keep the W-buffer's depth (the view depth over the far
    // plane), from the same eye and lens.
    if (u.kind.x > 3.5 && u.kind.x < 4.5 && u.kind.y > 0.5) {
        let l = textureLoad(sky, at, 0).rgb;
        let lz = textureLoad(level_depth, at, 0);
        if (z < 0.9999999 && z * u.shift.z <= lz * u.shift.w) {
            return vec4<f32>(lift_object(f), 1.0);
        }
        if (z < 0.9999999) {
            return vec4<f32>(l, 1.0);
        }
        return vec4<f32>(clamp(l + f - u.clear.rgb, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
    }
    // The character, or under a sky or a level with none drawn yet the
    // frame whole.
    if (z < 0.9999999) {
        return vec4<f32>(lift_object(f), 1.0);
    }
    if (u.kind.x > 2.5 && u.kind.x < 4.5 && u.kind.y < 0.5) {
        return vec4<f32>(f, 1.0);
    }
    var b = vec3<f32>(0.0);
    if (u.kind.x > 4.5) {
        b = grid_colour;
    } else if (u.kind.x > 2.5) {
        b = sky_at(at);
    } else {
        b = backdrop(pos.xy);
    }
    if (u.shadow_dir.z > 0.5) {
        // Darker than the clear is a shadow: it takes its share of what is
        // behind.
        let share = min(f / max(u.clear.rgb, vec3<f32>(0.001)), vec3<f32>(1.0));
        let over = max(f - u.clear.rgb, vec3<f32>(0.0));
        return vec4<f32>(clamp(b * share + over, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
    }
    return vec4<f32>(clamp(b + f - u.clear.rgb, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}

";

/// The game's view of `camera` on a `size` stage, as the stage draws it.
pub(crate) fn stage_view(camera: &Camera, size: [u32; 2]) -> RenderCamera {
    let mut view = scenario_edit::native_view::render_camera(camera, size);
    view.viewport = [0, 0, 480, 640];
    level_frame::fit_aspect(view, size[0].max(1) as f32 / size[1].max(1) as f32)
}

/// What the pass needs beyond the background: the view the frame was
/// drawn from, the character's posed bounds and the key light's way.
#[derive(Clone, Copy, Debug)]
pub struct Scene {
    pub view: RenderCamera,
    pub bounds: Option<([f32; 3], [f32; 3])>,
    /// Toward the key light.
    pub key: [f32; 3],
    /// Where the soles meet the floor ([`soles`]), up to two.
    pub soles: [Option<[f32; 3]>; 2],
    /// The frame drew what stands in it a shadow, on a floor it cleared to
    /// this colour. None keeps the background's own clear.
    pub floor: Option<[f32; 3]>,
}

/// The uniform block, as the shader reads it.
fn uniforms(background: &Background, scene: &Scene, size: [u32; 2]) -> [[f32; 4]; 17] {
    let view = &scene.view;
    // The view's own basis and lens (`RenderCamera::ray`): the ray through
    // NDC (x, y) is forward + right (x + dx) / xs + up (y + dy) / ys.
    let p = view.projection();
    let (xs, ys, dx, dy) = (p[0][0], p[1][1], p[2][0], p[2][1]);
    let f = unit(view.forward);
    let r = unit(cross(f, view.up));
    let up = cross(r, f);
    let kind = match background.kind {
        Kind::Studio => 0.0,
        Kind::Colour => 1.0,
        Kind::Transparent => 2.0,
        Kind::Sky => 3.0,
        Kind::Level => 4.0,
        Kind::Grid => 5.0,
    };
    let sweep = if background.kind == Kind::Grid { Background::grid_colours() } else { background.sweep };
    let wall = if background.kind == Kind::Colour { background.colour } else { sweep.wall };
    let (shadow_at, shadow_dir, floor_z, strength) = contact_shadow(scene, sweep.shadow);
    let v3 = |v: [f32; 3], w: f32| [v[0], v[1], v[2], w];
    // Each sole's contact: where, and how dark (darker than the soft
    // patch, fading as the foot is held up).
    let dark = (sweep.shadow * 1.5).min(0.9);
    let sole = |i: usize| scene.soles[i].map_or([0.0; 3], |s| [s[0], s[1], dark * (1.0 - 0.7 * s[2].clamp(0.0, 1.0))]);
    [
        v3(view.position, 1.0),
        v3(f, 0.0),
        v3(r, 0.0),
        v3(up, 0.0),
        [1.0 / xs, 1.0 / ys, size[0] as f32, size[1] as f32],
        [kind, if sweep.floor_shown { 1.0 } else { 0.0 }, strength, floor_z],
        v3(sweep.floor, 1.0),
        v3(wall, 1.0),
        v3(scene.floor.unwrap_or(background.clear()), 1.0),
        shadow_at,
        [shadow_dir[0], shadow_dir[1], if scene.floor.is_some() { 1.0 } else { 0.0 }, 0.0],
        [dx, dy, 0.0, 0.0],
        [sole(0)[0], sole(0)[1], sole(1)[0], sole(1)[1]],
        [contact_radius(scene), sole(0)[2], sole(1)[2], (view.far * 0.25).clamp(135.0, 450.0)],
        [grid::FINE.step, grid::FINE.width, grid::FINE.strength, 0.0],
        [grid::MAJOR.step, grid::MAJOR.width, grid::MAJOR.strength, 0.0],
        [grid::FLOOR, grid::GLOW, grid::FALLOFF, 0.0],
    ]
}

/// How wide a sole's contact is: a share of the character's height.
fn contact_radius(scene: &Scene) -> f32 {
    scene.bounds.map_or(0.05, |(lo, hi)| ((hi[2] - lo[2]) * 0.09).max(0.01))
}

/// Where the soles meet the floor: the posed nodes (`nodes`, model space)
/// within a band over the lowest, gathered into spots a sole apart, the
/// two lowest kept; each its middle (x, y) and how much it is held up
/// in the band, 0 on the floor to 1 at its top (a foot lifted out of
/// the band has no contact). The character's height (`bounds`) scales
/// the band and the spots.
pub fn soles(nodes: &[[f32; 3]], bounds: Option<([f32; 3], [f32; 3])>) -> [Option<[f32; 3]>; 2] {
    let Some((lo, hi)) = bounds else { return [None, None] };
    let height = (hi[2] - lo[2]).max(0.01);
    let Some(lowest) = nodes.iter().map(|n| n[2]).min_by(f32::total_cmp) else { return [None, None] };
    let band = height * 0.06;
    let apart = height * 0.12;
    let mut low: Vec<[f32; 3]> = nodes.iter().copied().filter(|n| n[2] <= lowest + band).collect();
    low.sort_by(|a, b| a[2].total_cmp(&b[2]));
    // Each spot: the sum of its nodes' x and y, their count, its lowest z.
    let mut spots: Vec<([f32; 2], f32, f32)> = Vec::new();
    for n in low {
        let near = spots.iter_mut().find(|(sum, count, _)| {
            let (x, y) = (sum[0] / *count, sum[1] / *count);
            ((n[0] - x).powi(2) + (n[1] - y).powi(2)).sqrt() < apart
        });
        match near {
            Some((sum, count, _)) => {
                sum[0] += n[0];
                sum[1] += n[1];
                *count += 1.0;
            }
            None => spots.push(([n[0], n[1]], 1.0, n[2])),
        }
    }
    let spot = |i: usize| spots.get(i).map(|(sum, count, z)| [sum[0] / count, sum[1] / count, (z - lowest) / band]);
    [spot(0), spot(1)]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 1e-8 { v.map(|c| c / l) } else { [1.0, 0.0, 0.0] }
}

/// The contact shadow on the floor: its middle and radii (along, across
/// the key's travel), the way along, the floor's height and the shadow's
/// strength. Under the feet as wide as the character's footprint; a key
/// from low pushes it out and stretches it away; a key below the floor
/// casts none.
pub fn contact_shadow(scene: &Scene, shadow: f32) -> ([f32; 4], [f32; 2], f32, f32) {
    let Some((lo, hi)) = scene.bounds else {
        return ([0.0, 0.0, 1.0, 1.0], [1.0, 0.0], 0.0, 0.0);
    };
    let middle = [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5];
    let height = (hi[2] - lo[2]).max(0.0);
    let foot = ((hi[0] - lo[0]).max(hi[1] - lo[1]) * 0.5).max(height * 0.12);
    let k = scene.key;
    if k[2] <= 0.02 {
        return ([middle[0], middle[1], foot, foot], [1.0, 0.0], lo[2], 0.0);
    }
    let flat = (k[0] * k[0] + k[1] * k[1]).sqrt();
    let way = if flat > 1e-4 { [-k[0] / flat, -k[1] / flat] } else { [1.0, 0.0] };
    // How far the character's middle height falls away along the floor,
    // held to its height so a grazing key does not run off the stage.
    let reach = (height * 0.5 * flat / k[2]).min(height);
    let at = [middle[0] + way[0] * reach * 0.5, middle[1] + way[1] * reach * 0.5, foot + reach * 0.5, foot];
    // A low key spreads the shadow thinner.
    let strength = shadow.clamp(0.0, 1.0) * (0.55 + 0.45 * k[2].clamp(0.0, 1.0));
    (at, way, lo[2], strength)
}

/// Composite the grid over a simpler GPU preview when the game-material
/// stage is still preparing its programs or has refused the model.
pub(crate) fn over_grid(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    colour: &wgpu::Texture,
    depth: &wgpu::Texture,
    camera: &Camera,
    bounds: Option<([f32; 3], [f32; 3])>,
    clear: [f64; 3],
) -> wgpu::Texture {
    let out = grid_target(device, colour.size(), colour.format());
    composite_grid(device, queue, colour, depth, camera, bounds, clear, &out);
    out
}

pub(crate) fn grid_target(device: &wgpu::Device, size: wgpu::Extent3d, format: wgpu::TextureFormat) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Studio grid preview"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn composite_grid(device: &wgpu::Device, queue: &wgpu::Queue, colour: &wgpu::Texture, depth: &wgpu::Texture, camera: &Camera, bounds: Option<([f32; 3], [f32; 3])>, clear: [f64; 3], out: &wgpu::Texture) {
    let size = [colour.width(), colour.height()];
    let background = Background::grid();
    let scene = Scene {
        view: scenario_edit::native_view::render_camera(camera, size), bounds,
        key: [0.0, 0.0, 1.0], soles: [None, None], floor: Some(clear.map(|v| v as f32)),
    };
    let mut encoder = device.create_command_encoder(&Default::default());
    encode(device, &mut encoder, colour, depth, None, &out.create_view(&Default::default()), out.format(), size, &background, &scene);
    queue.submit([encoder.finish()]);
}

/// Each device's pipeline, by target format.
type Pipelines = Vec<(wgpu::Device, wgpu::TextureFormat, &'static str, u32, wgpu::RenderPipeline)>;
static PIPELINES: Mutex<Pipelines> = Mutex::new(Vec::new());

fn pipeline(device: &wgpu::Device, format: wgpu::TextureFormat, entry: &'static str, samples: u32) -> wgpu::RenderPipeline {
    let mut held = PIPELINES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((.., p)) = held.iter().find(|(d, f, e, n, _)| d == device && *f == format && *e == entry && *n == samples) {
        return p.clone();
    }
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("pose backdrop"), source: wgpu::ShaderSource::Wgsl(WGSL.into()) });
    let p = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("pose backdrop"),
        layout: None,
        vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), buffers: &[], compilation_options: Default::default() },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState { count: samples, ..Default::default() },
        multiview_mask: None,
        cache: None,
    });
    held.push((device.clone(), format, entry, samples, p.clone()));
    p
}

/// What stands behind the character, drawn by the game's renderer in a
/// frame of its own (the frame's size).
#[derive(Clone, Copy)]
pub enum Behind<'a> {
    /// The Sky background's frame and its horizon colour.
    Sky(&'a wgpu::Texture, Option<[f32; 3]>),
    /// The Level background's frame, its depth and its far plane.
    Level { colour: &'a wgpu::Texture, depth: &'a wgpu::Texture, far: f32 },
}

/// The pass recorded on `encoder`: `frame_colour` and `frame_depth` (the
/// game's frame) with `background` behind into `target` (`format`, `size`,
/// no bigger than the frame), every texel written, alpha 1. Under the Sky
/// and Level backgrounds `behind` is their frame, the backdrop.
#[allow(clippy::too_many_arguments)]
pub fn encode(
    device: &wgpu::Device,
    encoder: &mut wgpu::CommandEncoder,
    frame_colour: &wgpu::Texture,
    frame_depth: &wgpu::Texture,
    behind: Option<Behind<'_>>,
    target: &wgpu::TextureView,
    format: wgpu::TextureFormat,
    size: [u32; 2],
    background: &Background,
    scene: &Scene,
) {
    encode_object(device, encoder, frame_colour, frame_depth, behind, target, format, size, background, scene, 1.0);
}

/// The backdrop pass with a highlight-preserving gain on the object.
#[allow(clippy::too_many_arguments)]
pub(crate) fn encode_object(
    device: &wgpu::Device,
    encoder: &mut wgpu::CommandEncoder,
    frame_colour: &wgpu::Texture,
    frame_depth: &wgpu::Texture,
    behind: Option<Behind<'_>>,
    target: &wgpu::TextureView,
    format: wgpu::TextureFormat,
    size: [u32; 2],
    background: &Background,
    scene: &Scene,
    gain: f32,
) {
    use wgpu::util::DeviceExt;
    let mut block = uniforms(background, scene, size);
    block[10][3] = gain - 1.0;
    let (mut colour_behind, mut depth_behind) = (frame_colour, frame_depth);
    match (background.kind, behind) {
        (Kind::Sky, Some(Behind::Sky(sky, horizon))) => {
            block[5][1] = 1.0;
            colour_behind = sky;
            // Under a sky the floor's slot holds the sky's horizon colour, its
            // alpha whether the sky's tag gave one.
            block[6] = horizon.map_or([0.0; 4], |h| [h[0], h[1], h[2], 1.0]);
        }
        (Kind::Level, Some(Behind::Level { colour, depth, far })) => {
            block[5][1] = 1.0;
            (colour_behind, depth_behind) = (colour, depth);
            block[11][2] = scene.view.far;
            block[11][3] = far;
        }
        (Kind::Sky | Kind::Level, _) => {
            block[5][1] = 0.0;
            block[6] = [0.0; 4];
        }
        _ => {}
    }
    let bytes: Vec<u8> = block.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
    let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("pose backdrop"), contents: &bytes, usage: wgpu::BufferUsages::UNIFORM });
    let colour = frame_colour.create_view(&Default::default());
    let behind = colour_behind.create_view(&Default::default());
    let depth_view = |t: &wgpu::Texture| t.create_view(&wgpu::TextureViewDescriptor { aspect: wgpu::TextureAspect::DepthOnly, ..Default::default() });
    let (depth, level_depth) = (depth_view(frame_depth), depth_view(depth_behind));
    let pipeline = pipeline(device, format, "fs", 1);
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("pose backdrop"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&colour) },
            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&depth) },
            wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&behind) },
            wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&level_depth) },
        ],
    });

    paint(encoder, target, size, &pipeline, &group);
}

/// The grid on an empty target before blended material or particle draws.
pub(crate) fn paint_grid(device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, format: wgpu::TextureFormat, size: [u32; 2], view: RenderCamera, bounds: Option<([f32; 3], [f32; 3])>, samples: u32) {
    let scene = Scene { view, bounds, key: [0.0, 0.0, 1.0], soles: [None, None], floor: None };
    paint_grid_layer(device, encoder, target, format, size, scene, None, samples);
}

fn paint_grid_layer(device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, format: wgpu::TextureFormat, size: [u32; 2], scene: Scene, cutout: Option<&wgpu::TextureView>, samples: u32) {
    use wgpu::util::DeviceExt;
    let block = uniforms(&Background::grid(), &scene, size);
    let bytes: Vec<_> = block.into_iter().flatten().flat_map(f32::to_le_bytes).collect();
    let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("preview grid"), contents: &bytes, usage: wgpu::BufferUsages::UNIFORM });
    let pipeline = pipeline(device, format, if cutout.is_some() { "fs_cutout" } else { "fs_grid" }, samples);
    let mut entries = vec![wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() }];
    if let Some(view) = cutout {
        entries.push(wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(view) });
    }
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("preview grid"), layout: &pipeline.get_bind_group_layout(0),
        entries: &entries,
    });
    paint(encoder, target, size, &pipeline, &group);
}

/// CPU paint and wireframe modes use the grid shader too, via an alpha mask.
pub(crate) fn over_canvas(device: &wgpu::Device, queue: &wgpu::Queue, canvas: &super::model_view::raster::Canvas, camera: &Camera, bounds: ([f32; 3], [f32; 3])) -> wgpu::Texture {
    let size = [canvas.width, canvas.height];
    let extent = wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 };
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let src = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Studio preview cutout"), size: extent, mip_level_count: 1, sample_count: 1,
        dimension: wgpu::TextureDimension::D2, format, view_formats: &[],
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
    });
    let pixels = canvas.cutout(super::model_view::BACKGROUND);
    queue.write_texture(src.as_image_copy(), &pixels, wgpu::TexelCopyBufferLayout {
        offset: 0, bytes_per_row: Some(size[0] * 4), rows_per_image: Some(size[1]),
    }, extent);
    let out = grid_target(device, extent, format);
    let view = scenario_edit::native_view::render_camera(camera, size);
    let scene = Scene { view, bounds: Some(bounds), key: [0.0, 0.0, 1.0], soles: [None, None], floor: None };
    let mut encoder = device.create_command_encoder(&Default::default());
    paint_grid_layer(device, &mut encoder, &out.create_view(&Default::default()), format, size, scene, Some(&src.create_view(&Default::default())), 1);
    queue.submit([encoder.finish()]);
    out
}

fn paint(encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, size: [u32; 2], pipeline: &wgpu::RenderPipeline, group: &wgpu::BindGroup) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("pose backdrop"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
        })],
        ..Default::default()
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, group, &[]);
    pass.set_viewport(0.0, 0.0, size[0] as f32, size[1] as f32, 0.0, 1.0);
    pass.draw(0..3, 0..1);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pass's shader parses and validates (the sky's fill loops too).
    #[test]
    fn the_backdrop_shader_validates() {
        let module = wgpu::naga::front::wgsl::parse_str(WGSL).unwrap_or_else(|e| panic!("{}", e.emit_to_string(WGSL)));
        wgpu::naga::valid::Validator::new(wgpu::naga::valid::ValidationFlags::all(), wgpu::naga::valid::Capabilities::all())
            .validate(&module)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(WGSL)));
    }

    fn scene(key: [f32; 3]) -> Scene {
        let view = scenario_edit::native_view::render_camera(&scenario_edit::geometry::Camera::default(), [640, 480]);
        Scene { view, bounds: Some(([-0.2, -0.2, 0.0], [0.2, 0.2, 0.7])), key, soles: [None, None], floor: None }
    }

    #[test]
    fn the_contact_shadow_sits_under_a_high_key_and_runs_away_from_a_low_one() {
        let (at, _, z, s) = contact_shadow(&scene([0.0, 0.0, 1.0]), 0.6);
        assert_eq!(z, 0.0);
        assert!(at[0].abs() < 1e-5 && at[1].abs() < 1e-5 && (at[2] - at[3]).abs() < 1e-5, "{at:?}");
        assert!((s - 0.6).abs() < 1e-5);
        // A key from +x, 30 degrees up: the shadow runs toward -x, longer
        // along than across, and fainter.
        let k = [0.866, 0.0, 0.5];
        let (at, way, _, s) = contact_shadow(&scene(k), 0.6);
        assert!(way[0] < -0.99 && at[0] < 0.0 && at[2] > at[3], "{at:?} {way:?}");
        assert!(s < 0.6 && s > 0.3, "{s}");
        // A key below the floor casts none.
        assert_eq!(contact_shadow(&scene([0.0, 0.6, -0.8]), 0.6).3, 0.0);
    }

    #[test]
    fn the_soles_are_the_two_lowest_spots_and_a_lifted_foot_has_none() {
        let bounds = Some(([-0.2, -0.2, 0.0], [0.2, 0.2, 0.7]));
        // Two feet (ankle and toe each), a knee and a head.
        let stand = [[0.0, 0.1, 0.08], [0.05, 0.1, 0.06], [0.0, -0.1, 0.08], [0.05, -0.1, 0.06], [0.0, 0.1, 0.3], [0.0, 0.0, 0.65]];
        let [a, b] = soles(&stand, bounds);
        let (a, b) = (a.expect("a sole"), b.expect("two soles"));
        assert!((a[0] - 0.025).abs() < 1e-5 && (a[1].abs() - 0.1).abs() < 1e-5, "{a:?}");
        assert!((b[1] + a[1]).abs() < 1e-5, "one sole each side: {a:?} {b:?}");
        // The right foot lifted: one contact.
        let lifted = [[0.0, 0.1, 0.08], [0.05, 0.1, 0.06], [0.0, -0.1, 0.25], [0.05, -0.1, 0.23], [0.0, 0.0, 0.65]];
        assert_eq!(soles(&lifted, bounds)[1], None);
        assert_eq!(soles(&[], bounds), [None, None]);
    }

    #[test]
    fn the_uniform_block_carries_the_kind_and_the_clear() {
        let s = scene([0.0, 0.0, 1.0]);
        let colour = Background::colour([0.0, 0.69, 0.25]);
        let u = uniforms(&colour, &s, [640, 480]);
        assert_eq!(u[5][0], 1.0);
        assert_eq!(&u[7][..3], &[0.0, 0.69, 0.25]);
        assert_eq!(&u[8][..3], &[0.0, 0.69, 0.25]);
        let studio = Background::default();
        let u = uniforms(&studio, &s, [640, 480]);
        assert_eq!((u[5][0], u[5][1]), (0.0, 1.0));
        assert_eq!(&u[8][..3], &studio.sweep.wall);
        assert!((u[4][0] / u[4][1] - 640.0 / 480.0).abs() < 1e-4);
    }
}
