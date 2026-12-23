//! The 3D sky's compose: the air over the bodies and the dome
//! (docs/engine/native-render/notes/2026-12-07-3d-sky.md, "3e. The air").
//!
//! ```text
//!  pixel = ( stars + body_in_space ) x T_view  +  inscatter(view, live sun)
//! ```
//!
//! `T_view` is the transmittance LUT along the view ray from the eye
//! ([`crate::atmosphere`]'s `cs_transmittance`), the in-scatter the sky-view
//! LUT's radiance ([`crate::atmosphere::Atmosphere::sky_view`]), both read
//! by `sky_draw.wgsl` (`trans_view`, `inscatter`). The painted sky has the
//! day's air painted into it, so by day the dome is the painted dome times
//! the model's change (the sky tint) and the bodies are as lit; the air
//! takes over as the day's share `w` ([`dome_weight`]) falls to nothing, so
//! at the authored hour nothing here changes a pixel.
//!
//! | Term | By day (`w` 1) | At night (`w` 0) |
//! |---|---|---|
//! | Dome | painted dome x tint ([`dome_k`]) | the dome's own texels less the star cut ([`star_cut`]) x [`STAR_GAIN`] / (1 - cut) x `T_view` |
//! | Air added | none ([`air_add`]) | the LUT's in-scatter plus [`NIGHT_AIR`] of the night's floor |
//! | A body | as lit ([`body_through`]) | x `T_view` (the ring's x `T_view` squared) |
//! | The ring's foot | gone under [`FOOT_DEGREES`] at every hour ([`foot`]) | the same |
//!
//! This file is the CPU mirror of that arithmetic (the tests), and the
//! constants `sky_draw.wgsl` shares ([`wgsl`]).

// The atmosphere model, the GPU blend states and the tint the atmosphere
// notes are the `gpu` feature's; the rest of the arithmetic is pure.
#[cfg(feature = "gpu")]
use crate::atmosphere::model;

/// The dome's share by the sun's brightness over the authored one at the
/// zenith: whole above [`DAY_HIGH`], none under [`DAY_LOW`].
pub const DAY_LOW: f32 = 0.01;
pub const DAY_HIGH: f32 = 0.06;
/// The share of the dome's own texels that stays at night (`T_view` times
/// it): the sky's own stars part, drawn alone at night (the painted
/// gradient and glow parts, `sky_bodies::names_painted_sun`, are left out once the
/// dome's share is 0), so its texels are the stars: bright against the
/// air's blue-black, without blooming. Behind the bodies (laid after).
pub const STAR_GAIN: f32 = 0.4;
/// The share of a starless sky's dome that stays at night (`T_view` times
/// it, no twinkle): a sky with no stars part (`sky_bodies::names_stars`,
/// Zanzibar's) keeps its clouds and gradient in the dome at night, so they
/// stay a faint shape under the air rather than standing at the stars'
/// gain and scintillating cell by cell.
pub const DOME_GAIN: f32 = 0.1;
/// The stars' scintillation: the most a star's brightness moves either way
/// at full air mass (near the horizon). Under 0.5 so no star strobes to dark;
/// two sines of 0.4 s and 0.6 s share a 1.2 s period, so the mean brightness
/// is the steady one.
pub const TWINKLE_AMP: f32 = 0.35;
/// The two periods, seconds.
pub const TWINKLE_PERIODS: [f32; 2] = [0.4, 0.6];
/// The game ticks a second the clock runs at.
pub const TICKS_PER_SECOND: f32 = 30.0;
/// The clock wraps here, seconds (a common multiple of the periods).
pub const CLOCK_WRAP: f32 = 120.0;

/// The game's clock in seconds, wrapped ([`CLOCK_WRAP`]): it pauses with the
/// game because the ticks do.
pub fn clock(tick: u32) -> f32 {
    (tick as f32 / TICKS_PER_SECOND) % CLOCK_WRAP
}

/// A star's phase from its sky direction's cell (stable as the camera
/// turns): `dir` quantised to 1/256, hashed. The shader's `star_phase`.
pub fn star_phase(dir: [f32; 3]) -> f32 {
    cell_phase(dir.map(|v| (v * 256.0).floor() as i32))
}

/// The phase of lattice cell `c` (the cells [`star_phase`] quantises to).
pub fn cell_phase(c: [i32; 3]) -> f32 {
    let c = c.map(|v| v as u32);
    let mut h = c[0].wrapping_mul(73856093) ^ c[1].wrapping_mul(19349663) ^ c[2].wrapping_mul(83492791);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5bd1_e995);
    h ^= h >> 15;
    h as f32 / 4_294_967_296.0 * std::f32::consts::TAU
}

/// The scintillation's strength from the transmittance along the view
/// (`T_view`): the optical depth of the air along it, so none in space
/// (T 1), mild at the zenith and stronger toward the horizon.
pub fn twinkle_strength(t_view: [f32; 3]) -> f32 {
    let mean = ((t_view[0] + t_view[1] + t_view[2]) / 3.0).clamp(1e-4, 1.0);
    TWINKLE_AMP * (-mean.ln() * 3.0).clamp(0.0, 1.0)
}

/// A star's brightness factor at `seconds` ([`clock`]): 1 plus the strength
/// times two sines (per channel, a slight colour shimmer). Mean 1 over a
/// period.
pub fn twinkle(phase: f32, seconds: f32, t_view: [f32; 3]) -> [f32; 3] {
    let s = twinkle_strength(t_view);
    let tau = std::f32::consts::TAU;
    std::array::from_fn(|c| {
        let p = phase + 0.6 * c as f32;
        1.0 + s * 0.5 * ((tau * seconds / TWINKLE_PERIODS[0] + p).sin() + (tau * seconds / TWINKLE_PERIODS[1] + 1.7 * p).sin())
    })
}

/// [`twinkle`] at sky direction `dir`, smooth across the lattice: the eight
/// surrounding cells' twinkles blended by the smoothstep of the position in
/// the cell, so no cell edge is a step. One cell alone (the old per-cell
/// hash) lit the sky in squares and triangles a few pixels across wherever a
/// dome texel was not black. The shader's `star_twinkle`.
pub fn twinkle_smooth(dir: [f32; 3], seconds: f32, t_view: [f32; 3]) -> [f32; 3] {
    let p = dir.map(|v| v * 256.0);
    let base = p.map(f32::floor);
    let f = std::array::from_fn::<f32, 3, _>(|k| {
        let t = p[k] - base[k];
        t * t * (3.0 - 2.0 * t)
    });
    let at = |dx: i32, dy: i32, dz: i32| {
        let c = [base[0] as i32 + dx, base[1] as i32 + dy, base[2] as i32 + dz];
        twinkle(cell_phase(c), seconds, t_view)
    };
    let lerp = |a: [f32; 3], b: [f32; 3], t: f32| std::array::from_fn::<f32, 3, _>(|c| a[c] + (b[c] - a[c]) * t);
    let x = |dy: i32, dz: i32| lerp(at(0, dy, dz), at(1, dy, dz), f[0]);
    let y = |dz: i32| lerp(x(0, dz), x(1, dz), f[1]);
    lerp(y(0), y(1), f[2])
}

/// A solid body's alpha at night: the day paint's see-through veil (a
/// planet's atmosphere haze, a half-alpha interior) is the day's air painted
/// into it; at night a sphere is a solid disc (opaque from [`SOLID_FULL`] of
/// paint alpha), so no star behind it shows through. Whole by day (`w` 1).
pub fn night_solid(alpha: f32, w: f32) -> f32 {
    let solid = smooth(SOLID_LOW, SOLID_FULL, alpha);
    alpha + (1.0 - w.clamp(0.0, 1.0)) * (solid - alpha)
}

/// The paint alpha under which a sphere's pixel is not part of its disc
/// (the card's soft glow or edge), and over which it is solid at night.
pub const SOLID_LOW: f32 = 0.02;
pub const SOLID_FULL: f32 = 0.35;

/// A shared triangle edge is blended once. Retail's triangles are accepted
/// with a tolerance at their edges (so no crack opens), and a ray on the edge
/// between two of a part's triangles lands in both: a hit within
/// [`EDGE_BAND`] (the least barycentric weight) of an edge, in a triangle
/// that [`shares_edge`] with the last triangle blended at an edge, is the same
/// edge again and is not blended. Two triangles that merely overlap at a
/// pixel are two layers and both blend. `hits` are each accepted triangle's
/// `(u, v)` weights in order with its index; `shares(a, b)` says whether
/// triangles `a` and `b` share an edge. The result says which are blended.
/// The shader's `paint_art` and the ring's unroll (`sky_ring::paint_at`) are
/// this rule per primitive.
pub fn edge_blends_with(hits: &[((f32, f32), usize)], shares: impl Fn(usize, usize) -> bool) -> Vec<bool> {
    let mut last_edge: Option<usize> = None;
    hits.iter()
        .map(|&((u, v), id)| {
            let edge = u.min(v).min(1.0 - u - v) < EDGE_BAND;
            let blend = !(edge && last_edge.is_some_and(|last| shares(last, id)));
            if edge && blend {
                last_edge = Some(id);
            }
            blend
        })
        .collect()
}

/// [`edge_blends_with`] for hits that all share their edges (a part whose
/// triangles are one fan or quad).
pub fn edge_blends(hits: &[(f32, f32)]) -> Vec<bool> {
    let hits: Vec<_> = hits.iter().enumerate().map(|(i, &h)| (h, i)).collect();
    edge_blends_with(&hits, |_, _| true)
}

/// Whether triangles `a` and `b` (corners as the sky model has them) share an
/// edge: two corners the same to a millionth of their distance (the part's
/// vertices are copied from one buffer, so a shared corner is exact; the
/// tolerance is for a part built from two). The shader's `paint_shares_edge`.
pub fn shares_edge(a: &[[f32; 3]; 3], b: &[[f32; 3]; 3]) -> bool {
    let same = |p: &[f32; 3], q: &[f32; 3]| {
        let d: f32 = (0..3).map(|k| (p[k] - q[k]) * (p[k] - q[k])).sum();
        let n: f32 = p.iter().map(|x| x * x).sum();
        d <= 1e-10 * (1.0 + n)
    };
    a.iter().map(|p| b.iter().filter(|&q| same(p, q)).count()).sum::<usize>() >= 2
}

/// How close to an edge (a barycentric weight) a hit is the edge's.
pub const EDGE_BAND: f32 = 2e-3;

/// The night's floor (a share of the authored sky, `day_cycle::Night`) as
/// displayed air: the blue-black the in-scatter lacks once the sun is
/// well down.
pub const NIGHT_AIR: f32 = 0.5;
/// The night sky's least luminance on the target (about 12 of 255): the
/// night's floor colour (`day_cycle::Night::floor_colour`, blue-white) at
/// this brightness, laid as a max after the air ([`night_floor`],
/// `sky_draw.wgsl`'s `fs_sky_floor`), so a map whose night shows only the
/// air's floor (Sanctuary's, about 4) reads blue-black and a brighter one
/// is left as it is.
pub const NIGHT_FLOOR: f32 = 0.047;

/// The night sky's floor at the dome's share `w`, for the night's floor
/// colour `floor` (its hue only; the moon's blue-white with none).
pub fn night_floor(floor: [f32; 3], w: f32) -> [f32; 3] {
    let l = 0.2126 * floor[0] + 0.7152 * floor[1] + 0.0722 * floor[2];
    let hue = if l > 1e-6 { floor.map(|c| c / l) } else { [0.86, 1.03, 1.39] };
    hue.map(|h| (1.0 - w.clamp(0.0, 1.0)) * NIGHT_FLOOR * h)
}

/// A sky pixel after the floor: the larger of it and [`night_floor`], a
/// channel (the shader's max blend).
pub fn floored(pixel: [f32; 3], floor: [f32; 3], w: f32) -> [f32; 3] {
    let f = night_floor(floor, w);
    std::array::from_fn(|c| pixel[c].max(f[c]))
}

/// The least the dome's multiplier is, so a body drawn divided by it
/// (`sky_draw.wgsl`'s `sky_k`) stays in range.
pub const K_MIN: f32 = 0.03;
/// The ring's foot: under this elevation its band never leaves the air.
pub const FOOT_DEGREES: f32 = 5.0;

fn smooth(lo: f32, hi: f32, x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The dome's share `w` for the sky's brightness at the zenith under the
/// live sun over that under the authored one (`day`, 0 to 1): 1 by day,
/// 0 once it is a hundredth of it.
pub fn dome_weight(day: f32) -> f32 {
    smooth(DAY_LOW, DAY_HIGH, day)
}

/// The sun's elevation, degrees, at which the sky's air has lost the sun
/// and the dome is wholly the night's (nautical twilight's end).
pub const TWILIGHT_NIGHT_DEGREES: f32 = -12.0;
/// The sun's elevation, degrees, from which the dome is whole: the air
/// overhead is lit by a sun that has only just set (the ground's
/// horizon is lower than the air's).
pub const TWILIGHT_DAY_DEGREES: f32 = -2.0;

/// The dome's share by the sun's elevation alone: the sky's air is lit
/// from above the horizon, so the sky stays the day's through civil
/// twilight and gives way over nautical twilight. 1 from
/// [`TWILIGHT_DAY_DEGREES`], 0 at and under [`TWILIGHT_NIGHT_DEGREES`],
/// smooth between (0.90 at -4, 0.10 at -10). The dome takes the larger of
/// this and [`dome_weight`] (`atmosphere::sky_tint`): the model's
/// zenith, a linear brightness, is a hundredth of noon's by -4 degrees,
/// which an eye adapted to the dusk reads as a blue sky, not black.
pub fn twilight_dome(elevation_deg: f32) -> f32 {
    smooth(TWILIGHT_NIGHT_DEGREES, TWILIGHT_DAY_DEGREES, elevation_deg)
}

/// The ring's radius, km (`sky_light::sky3d::RING_KM`): a point of the
/// arch seen at elevation `e` stands `2 R sin^2 e` over the floor.
pub const RING_KM: f32 = 5_000.0;

/// How far, degrees, the horizon falls away from a ring point seen at
/// elevation sine `z`: the sun is up for that point until it is this far
/// under the level's horizon. The point's height over the floor is
/// `2 R z^2` ([`RING_KM`]), taken to the top of the air at most
/// (the cloud layers' rule, `atmosphere::sun_at_height`), and the dip is
/// `acos(R_air / (R_air + h))`: 1.8 degrees at 1 degree up the arch,
/// 5.3 at 3, 8.8 at 5, 10.1 from 6 degrees.
#[cfg(feature = "gpu")]
pub fn ring_dip_degrees(z: f32) -> f32 {
    let h = (2.0 * RING_KM * z * z).min(model::TOP - model::BOTTOM);
    (model::BOTTOM / (model::BOTTOM + h)).acos().to_degrees()
}

/// The dome's share seen from the ring at elevation sine `z`, the dome's
/// own `w` and the sun's elevation `sun_deg`: the larger of `w` and the
/// twilight curve at the sun's elevation as the ring point sees it
/// (`sun_deg + ring_dip_degrees(z)`). The band's base loses the sun first
/// and the arch above it later, as the sun sinks. The shader's `ring_dome`.
#[cfg(feature = "gpu")]
pub fn ring_dome(w: f32, sun_deg: f32, z: f32) -> f32 {
    w.max(twilight_dome(sun_deg + ring_dip_degrees(z)))
}

/// The night's share of the dome's own texels: [`STAR_GAIN`] when the sky
/// has a stars part (all that is left of the dome at night), else
/// [`DOME_GAIN`].
///
/// With a stars part the texels under the cut ([`star_cut`], `cut` the
/// live [`star_cut_now`]) are gone, so the gain is raised by what the cut
/// takes off a full star: a star of 1 keeps its [`STAR_GAIN`] of
/// brightness.
pub fn night_gain(stars: bool, cut: f32) -> f32 {
    if stars { STAR_GAIN / (1.0 - cut.clamp(0.0, STAR_CUT_MAX)) } else { DOME_GAIN }
}

/// The night's cut of the stars part's texels: a dome texel under it is
/// background (the stars bitmap's faint blotches), so a full star is the
/// only bright point that stays. **Choice**; `sky.star_cut` sets it live.
pub const STAR_CUT: f32 = 0.35;
/// The most the cut may be (a gain of `STAR_GAIN / (1 - cut)` stays finite).
pub const STAR_CUT_MAX: f32 = 0.9;

static STAR_CUT_LIVE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(STAR_CUT.to_bits());

/// `sky.star_cut`: the live cut, 0 (none) to [`STAR_CUT_MAX`]; a value that
/// is not finite is left out.
pub fn set_star_cut(v: f32) {
    if v.is_finite() {
        STAR_CUT_LIVE.store(v.clamp(0.0, STAR_CUT_MAX).to_bits(), std::sync::atomic::Ordering::Relaxed);
    }
}

/// The live cut (`sky.star_cut`).
pub fn star_cut_now() -> f32 {
    f32::from_bits(STAR_CUT_LIVE.load(std::sync::atomic::Ordering::Relaxed))
}

/// A dome texel after the star cut pass (`sky_draw.wgsl`'s `fs_sky_star_cut`,
/// a reverse-subtract blend on the unorm target): `cut` taken off each
/// channel by the dome's lost share `1 - w`, never under 0. Nothing by day
/// (`w` 1).
pub fn star_cut(texel: [f32; 3], w: f32, cut: f32) -> [f32; 3] {
    let take = (1.0 - w.clamp(0.0, 1.0)) * cut;
    texel.map(|t| (t - take).max(0.0))
}

/// The dome's multiplier at a direction: the painted dome's tint by day,
/// its own texels at the night's gain ([`night_gain`]) through the air at
/// night, never under [`K_MIN`]. Only a sky with a stars part twinkles
/// (`sky_draw.wgsl`'s `sky_k`).
pub fn dome_k(tint: [f32; 3], t_view: [f32; 3], w: f32, stars: bool, cut: f32) -> [f32; 3] {
    std::array::from_fn(|c| (w * tint[c] + (1.0 - w) * night_gain(stars, cut) * t_view[c]).max(K_MIN))
}

/// The air laid over everything, bodies included: the in-scatter and the
/// night's floor, by the share the dome gave up.
pub fn air_add(inscatter: [f32; 3], floor: [f32; 3], w: f32) -> [f32; 3] {
    std::array::from_fn(|c| (1.0 - w) * (inscatter[c] + NIGHT_AIR * floor[c]))
}

/// The composed dome pixel as the shader makes it, before the night's floor
/// (the CPU mirror of `fs_sky_star_cut`, `fs_sky_tint` and `fs_sky_air`; the
/// floor is a max laid after, [`floored`]): the painted texel less the star
/// cut (a sky with a stars part only), times [`dome_k`] of the tint, plus
/// [`air_add`]. `tint` is `SkyTint::at` of the direction, `t_view` the
/// transmittance along it, `inscatter` the sky-view LUT there, `floor` the
/// night's floor colour (its [`NIGHT_AIR`] share rides the air) and `w` the
/// dome's share.
#[allow(clippy::too_many_arguments)]
pub fn dome_pixel(
    paint: [f32; 3],
    tint: [f32; 3],
    t_view: [f32; 3],
    inscatter: [f32; 3],
    floor: [f32; 3],
    w: f32,
    stars: bool,
    cut: f32,
) -> [f32; 3] {
    let texel = if stars { star_cut(paint, w, cut.clamp(0.0, STAR_CUT_MAX)) } else { paint };
    let k = dome_k(tint, t_view, w, stars, cut);
    let add = air_add(inscatter, floor, w);
    std::array::from_fn(|c| texel[c] * k[c] + add[c])
}

/// The ring's through-air factor at an elevation sine `z`: `T_view` squared
/// (a ray to the far floor leaves the air and comes back down into it) and
/// none under [`FOOT_DEGREES`], where it never leaves the air.
pub fn ring_through(t_view: [f32; 3], z: f32) -> [f32; 3] {
    let f = foot(z);
    t_view.map(|t| t * t * f)
}

/// The ring's foot factor at elevation sine `z`: 0 on the horizon, 1 from
/// [`FOOT_DEGREES`] up, smooth between.
pub fn foot(z: f32) -> f32 {
    smooth(0.0, FOOT_DEGREES.to_radians().sin(), z)
}

/// A body's through-air factor: whole by day (its paint has the day's air),
/// `T_view` as the dome gives way; the ring's is `T_view` squared and its
/// foot is gone at every hour ([`foot`]).
pub fn body_through(t_view: [f32; 3], z: f32, ring: bool, w: f32) -> [f32; 3] {
    if ring {
        let f = foot(z);
        return std::array::from_fn(|c| f * (w + (1.0 - w) * (t_view[c] * t_view[c])));
    }
    std::array::from_fn(|c| w + (1.0 - w) * t_view[c])
}

/// The sky pixel the passes make, in their order: the dome `paint` with a
/// body over it (`body` premultiplied rgb and its cover, taken through the
/// air), the tint's multiplier (the dome's, whole where a body covers) and
/// the air laid over all.
pub fn pixel(paint: [f32; 3], body: ([f32; 3], f32), k: [f32; 3], air: [f32; 3]) -> [f32; 3] {
    let (colour, cover) = body;
    std::array::from_fn(|c| (colour[c] + (1.0 - cover) * paint[c] * k[c]) + air[c])
}

/// The transmittance from the eye along elevation sine `z` to the top of
/// the air (`sky_draw.wgsl`'s `trans_view`), from the CPU tables.
#[cfg(feature = "gpu")]
pub fn t_view(tables: &model::Tables, z: f32) -> [f32; 3] {
    tables.trans(model::EYE_ALTITUDE, z)
}

/// A body's value on the 0..1 target after the dome's multiplier `k`: laid
/// before the tint it is divided by `k` (stored clamped) and multiplied back
/// by the tint pass, so a lit side over a small `k` clamps and comes back
/// `k`; laid after the tint (the dusk path) it stands as it is.
pub fn body_on_target(body: f32, k: f32, after_tint: bool) -> f32 {
    if after_tint { body.clamp(0.0, 1.0) } else { (body / k.max(K_MIN)).clamp(0.0, 1.0) * k.max(K_MIN) }
}

/// The night's bodies through the clouds drawn after them
/// (`sky_draw.wgsl`'s `fs_sky_hole`, `fs_sky_bodies_night`; the 3D sky note,
/// "The night's bodies"). One target channel of a sky pixel at the three
/// steps: the body's stage cuts a hole, a part drawn after it blends over,
/// the last stage lays the body.
///
/// ```text
///  hole    rgb = dst x (1 - c)               alpha = c
///  cloud   rgb = dst x (1 - a) + cloud x a   alpha = alpha x (1 - a)
///  body    rgb = dst + alpha x body          (the body unpremultiplied, 0 off it)
/// ```
///
/// The sum is `body x c x (1 - a) + k x (cloud x a + dome x (1 - c) x (1 - a))`
/// for a tint `k` laid between the cloud and the body.
pub fn hole(dst: f32, alpha: f32, cover: f32, first: bool) -> (f32, f32) {
    let alpha = if first { cover } else { cover + alpha * (1.0 - cover) };
    (dst * (1.0 - cover), alpha)
}

/// A part of alpha `a` drawn over the target at night ([`survive_blend`]'s
/// `OneMinusSrcAlpha`): the colour as it blends, and the alpha keeping the
/// body's visibility the part leaves.
pub fn cloud_over(dst: f32, alpha: f32, cloud: f32, a: f32) -> (f32, f32) {
    (dst * (1.0 - a) + cloud * a, alpha * (1.0 - a))
}

/// The body laid last: its unpremultiplied colour added, weighted by the
/// visibility left in alpha (`BlendFactor::DstAlpha`, `One`), on the 0..1
/// target.
pub fn night_body(dst: f32, alpha: f32, body: f32) -> f32 {
    (dst + alpha * body).clamp(0.0, 1.0)
}

/// The blend a sky part draws with while the night's bodies are laid last
/// ([`night_sky_now`]): its colour blend as it was, and an alpha blend that
/// keeps in the target's alpha the share of the bodies' visibility its colour
/// blend leaves of the background: `OneMinusSrcAlpha` as it blends, `Zero` for
/// a replace, `One` for the additive and multiply parts (which leave the
/// background whole). A part that does not write alpha is left as it was.
#[cfg(feature = "gpu")]
pub fn survive_blend(blend: Option<wgpu::BlendState>, writes: wgpu::ColorWrites) -> Option<wgpu::BlendState> {
    use wgpu::BlendFactor as F;
    if !writes.contains(wgpu::ColorWrites::ALPHA) {
        return blend;
    }
    let replace = wgpu::BlendComponent { src_factor: F::One, dst_factor: F::Zero, operation: wgpu::BlendOperation::Add };
    let colour = blend.map_or(replace, |b| b.color);
    let dst = match (colour.operation, colour.dst_factor) {
        (wgpu::BlendOperation::Add, F::Zero) => F::Zero,
        (wgpu::BlendOperation::Add, F::OneMinusSrcAlpha) => F::OneMinusSrcAlpha,
        _ => F::One,
    };
    let alpha = wgpu::BlendComponent { src_factor: F::Zero, dst_factor: dst, operation: wgpu::BlendOperation::Add };
    Some(wgpu::BlendState { color: colour, alpha })
}

/// [`survive_blend`] for a draw's whole state: a part that writes colour but
/// not alpha (an RGB-only cloud) takes the same visibility as one that
/// writes both, so a 50% cloud over a body halves it with or without alpha
/// writes. The write mask gains the alpha channel for it; a draw that writes
/// no colour is left as it was.
#[cfg(feature = "gpu")]
pub fn survive_state(blend: Option<wgpu::BlendState>, writes: wgpu::ColorWrites) -> (Option<wgpu::BlendState>, wgpu::ColorWrites) {
    if !writes.intersects(wgpu::ColorWrites::COLOR) {
        return (blend, writes);
    }
    let writes = writes | wgpu::ColorWrites::ALPHA;
    (survive_blend(blend, writes), writes)
}

static NIGHT_PLANNED: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Notes the decision the sky's planning took ([`night_sky_now`]): the
/// sky's parts were given the night's alpha or they were not. The encoding
/// of the same frame reads it ([`night_planned`]) so the two never disagree
/// over a lighting that moved between them.
pub fn note_night_planned(night: bool) {
    NIGHT_PLANNED.store(if night { 2 } else { 1 }, std::sync::atomic::Ordering::Relaxed);
}

/// The last planning's decision ([`note_night_planned`]); `None` before any.
pub fn night_planned() -> Option<bool> {
    match NIGHT_PLANNED.load(std::sync::atomic::Ordering::Relaxed) {
        0 => None,
        n => Some(n == 2),
    }
}

/// The darkest channel of the painted dome's multiplier anywhere in the sky
/// (`SkyTint`'s zenith, both horizon rows and the glow round the sun, which
/// `sky_draw.wgsl`'s `sky_tint` mixes in by its lobe): what the sky's tint can
/// take off a body laid before it. The shader's luminance-and-hue transform
/// of the mixed colour is a blend of its luminance and its channels, so no
/// channel it gives is under the darkest of these.
#[cfg(feature = "gpu")]
pub fn tint_floor(t: &crate::atmosphere::SkyTint) -> f32 {
    let rows = std::iter::once(t.zenith).chain(t.toward).chain(t.away).chain(std::iter::once(t.glow));
    rows.flatten().fold(f32::INFINITY, f32_min)
}

#[cfg(feature = "gpu")]
fn f32_min(a: f32, b: f32) -> f32 {
    a.min(b)
}

/// The tint under which the sky is whole: its darkest channel at or over this
/// (at the authored hour the tint is 1 everywhere, to a rounding).
pub const TINT_WHOLE: f32 = 0.995;

/// Whether the sky's bodies are composed after the sky's tint, through the
/// coverage the holes leave ([`hole`], [`night_body`]), rather than divided by
/// the tint and tinted back: whenever the tint takes anything off a body, so
/// from the first minute of twilight and not only once the dome gives way. A
/// body (0.9) under a tint of 0.08 stored divided by it clamps to 1 and comes
/// back 0.08; laid after, it stands. Under a tint of [`TINT_WHOLE`] or more
/// the divide is exact, and the sky is the retail sky's own order.
#[cfg(feature = "gpu")]
pub fn bodies_after_tint(t: &crate::atmosphere::SkyTint) -> bool {
    t.dome < 1.0 || tint_floor(t) < TINT_WHOLE
}

/// Whether the sky's parts draw under the night's alpha ([`survive_blend`]):
/// the 3D sky with bodies and a tint that takes anything off them
/// ([`bodies_after_tint`], the condition `SkyDraw::encode_sky` takes for its
/// after-the-tint path: a cut sky, the last stage laying the bodies).
#[cfg(feature = "gpu")]
pub fn night_sky_now() -> bool {
    crate::day_cycle::sky_3d() && !crate::sky_bodies::drawn().is_empty() && plan_tint().is_some_and(|t| bodies_after_tint(&t))
}

/// The tint the sky's planning decides by ([`night_sky_now`],
/// `sky_bodies::painted_sun_off`): the noted one, else the tint for the live
/// sun from the tag's, the one the sky stage and the world stage resolve
/// (`sky_draw::bodies_tint`, `GpuWorld::sun_frame`). The plan runs on the
/// game's thread while the render thread walks a frame, and each walk clears
/// the noted light and tint at its start until its world stage notes them
/// again: a plan that read the notes alone in that window took the divided
/// path at dusk, the bodies clipped red towards the sun and blue away from it,
/// and flickered between the two paths frame to frame.
#[cfg(feature = "gpu")]
pub fn plan_tint() -> Option<crate::atmosphere::SkyTint> {
    plan_tint_of(crate::atmosphere::noted_tint(), crate::sun_live::noted_tag(), crate::sun_live::light)
}

#[cfg(feature = "gpu")]
fn plan_tint_of(
    noted: Option<crate::atmosphere::SkyTint>, tag: Option<[f32; 3]>, light: impl FnOnce([f32; 3]) -> crate::day_cycle::Light,
) -> Option<crate::atmosphere::SkyTint> {
    noted.or_else(|| tag.map(|tag| crate::atmosphere::tint(light(tag).to_sun, tag)))
}

/// What the draw threads saw this frame (`render.environment`'s
/// `compose.seen`): the values the fog and the sky passes read as they ran,
/// not as the call thread reads them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Seen {
    /// [`crate::day_cycle::sky_3d`] where the screen fog was drawn.
    pub sky_3d: Option<bool>,
    /// Whether a tint was noted ([`crate::atmosphere::noted_tint`]) there.
    pub tint: Option<bool>,
    /// The tint's dome share there.
    pub dome: Option<f32>,
    /// The screen fog's constant 0 as the guest made it, then as drawn:
    /// rgb and alpha, 0 to 1.
    pub fog_in: Option<[f32; 4]>,
    pub fog_out: Option<[f32; 4]>,
    /// The last `fog_of` colour (a material's fog).
    pub fog_of: Option<[f32; 4]>,
    /// The other setup's fog ramp's strongest texel (rgba 0 to 1) as the map
    /// has it and as drawn ([`crate::atmosphere::SkyTint::screen_fog_texels`]).
    pub fog_other_in: Option<[f32; 4]>,
    /// Whether the other setup's fan is the weather plate (`0x0003a5c0`,
    /// no ramp: `fog_other_*` are its final constant 0 then).
    pub plate: Option<bool>,
    pub fog_other_drawn: Option<[f32; 4]>,
    /// The sky passes' apply block's row 0 w (`sky_zenith.w`) as last made.
    pub block_w: Option<f32>,
}

static SEEN: std::sync::Mutex<Seen> = std::sync::Mutex::new(Seen {
    sky_3d: None,
    tint: None,
    dome: None,
    fog_in: None,
    fog_out: None,
    fog_of: None,
    fog_other_in: None,
    plate: None,
    fog_other_drawn: None,
    block_w: None,
});

/// Notes what a draw thread saw.
pub fn note(f: impl FnOnce(&mut Seen)) {
    f(&mut SEEN.lock().unwrap_or_else(|e| e.into_inner()));
}

/// What the draw threads last noted.
pub fn seen() -> Seen {
    *SEEN.lock().unwrap_or_else(|e| e.into_inner())
}

/// `render.environment`'s `compose` object: the values in force now (read
/// on the calling thread), the LUTs' builders and what the draws saw.
/// `null` outside the live light, where no tint is noted.
#[cfg(feature = "gpu")]
pub fn report() -> serde_json::Value {
    use serde_json::json;
    let seen = seen();
    let built = crate::atmosphere::built();
    let tint = crate::atmosphere::noted_tint();
    let sky_3d = crate::day_cycle::sky_3d();
    let tint_json = tint.map(|t| {
        let ratio = if t.zenith_lum[1] > 1e-9 { t.zenith_lum[0] / t.zenith_lum[1] } else { 1.0 };
        json!({
            "dome": t.dome,
            "w": if sky_3d { t.dome } else { 1.0 },
            "zenith_now": t.zenith_lum[0],
            "zenith_authored": t.zenith_lum[1],
            "zenith_ratio": ratio,
            "to_sun": t.to_sun,
            "authored_sun": t.authored,
            "haze": t.haze,
            "hue": t.hue,
        })
    });
    json!({
        "sky_3d": sky_3d,
        "tint": tint_json,
        "luts": {
            "by": built.by,
            "sky_frames": built.sky,
        },
        "seen": {
            "sky_3d": seen.sky_3d,
            "tint": seen.tint,
            "dome": seen.dome,
            "block_w": seen.block_w,
            "screen_fog_in": seen.fog_in,
            "screen_fog_drawn": seen.fog_out,
            "fog_of": seen.fog_of,
            "plate": seen.plate,
            "fog_other_in": seen.fog_other_in,
            "fog_other_drawn": seen.fog_other_drawn,
        },
    })
}

/// The constants `sky_draw.wgsl` shares, as WGSL.
#[cfg(feature = "gpu")]
pub fn wgsl() -> String {
    format!(
        "const AIR_BOTTOM: f32 = {:?};\nconst AIR_SPAN: f32 = {:?};\nconst AIR_EYE: f32 = {:?};\n\
         const TWINKLE_AMP: f32 = {:?};\nconst TWINKLE_P0: f32 = {:?};\nconst TWINKLE_P1: f32 = {:?};\n\
         const STAR_GAIN: f32 = {:?};\nconst DOME_GAIN: f32 = {:?};\nconst NIGHT_FLOOR: f32 = {:?};\nconst NIGHT_AIR: f32 = {:?};\nconst K_MIN: f32 = {:?};\nconst FOOT_Z: f32 = {:?};\nconst SOLID_LOW: f32 = {:?};\nconst SOLID_FULL: f32 = {:?};\nconst EDGE_BAND: f32 = {:?};\nconst TWILIGHT_NIGHT: f32 = {:?};\nconst TWILIGHT_DAY: f32 = {:?};\nconst RING_KM: f32 = {:?};\n",
        model::BOTTOM,
        model::TOP - model::BOTTOM,
        model::EYE_ALTITUDE,
        TWINKLE_AMP,
        TWINKLE_PERIODS[0],
        TWINKLE_PERIODS[1],
        STAR_GAIN,
        DOME_GAIN,
        NIGHT_FLOOR,
        NIGHT_AIR,
        K_MIN,
        FOOT_DEGREES.to_radians().sin(),
        SOLID_LOW,
        SOLID_FULL,
        EDGE_BAND,
        TWILIGHT_NIGHT_DEGREES,
        TWILIGHT_DAY_DEGREES,
        RING_KM,
    )
}

#[cfg(all(test, feature = "gpu"))]
mod tests {
    use super::*;
    use crate::atmosphere::Look;

    fn lum(c: [f32; 3]) -> f32 {
        0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
    }

    fn tables() -> model::Tables {
        model::Tables::new(model::Air::of(&Look::default()))
    }

    /// By day nothing changes: the dome is the tint's, the bodies are as lit
    /// and no air is added, so the pixel is what the passes made before.
    #[test]
    fn by_day_the_compose_changes_nothing() {
        let t = tables();
        let tv = t_view(&t, 0.5);
        let w = dome_weight(1.0);
        assert_eq!(w, 1.0);
        let tint = [0.8, 0.9, 1.1];
        assert_eq!(dome_k(tint, tv, w, true, 0.0), tint);
        assert_eq!(body_through(tv, 0.5, true, w), [1.0; 3]);
        assert_eq!(body_through(tv, 0.5, false, w), [1.0; 3]);
        assert_eq!(air_add([0.3; 3], [0.02; 3], w), [0.0; 3]);
        let p = pixel([0.4, 0.5, 0.6], ([0.0; 3], 0.0), dome_k(tint, tv, w, true, 0.0), air_add([0.3; 3], [0.0; 3], w));
        assert_eq!(p, [0.4 * 0.8, 0.5 * 0.9, 0.6 * 1.1]);
    }

    /// At night the in-scatter is near nothing and the bodies are opaque:
    /// a body hides the dome's stars, and the sky is the air's floor with
    /// the stars at their gain.
    #[test]
    fn at_night_the_bodies_are_opaque_over_the_stars_and_the_sky_is_dark() {
        let t = tables();
        let night = t.radiance([0.0, 0.0, 1.0], [0.0, 0.0, -1.0]);
        let day = t.radiance([0.0, 0.0, 1.0], [0.0, 0.0, 1.0]);
        assert!(lum(night) < 1e-3 * lum(day), "the sun straight down gives the sky no in-scatter: {night:?} against {day:?}");
        let w = dome_weight(0.0);
        assert_eq!(w, 0.0);
        let tv = t_view(&t, 0.8);
        let floor = [0.02, 0.025, 0.035];
        let air = air_add(night, floor, w);
        let k = dome_k([1.0; 3], tv, w, true, 0.0);
        let star = [1.0, 1.0, 1.0];
        let sky = pixel(star, ([0.0; 3], 0.0), k, air);
        let empty_sky = pixel([0.0; 3], ([0.0; 3], 0.0), k, air);
        assert!(lum(sky) < 0.5 && lum(sky) > 10.0 * lum(empty_sky), "a star reads over a dark sky: {sky:?} over {empty_sky:?}");
        // A lit body (0.6) in front: opaque, the star behind it gone.
        let lit = [0.6, 0.6, 0.6];
        let through = body_through(tv, 0.8, false, w);
        let body = [lit[0] * through[0], lit[1] * through[1], lit[2] * through[2]];
        let with_star = pixel(star, (body, 1.0), k, air);
        let without = pixel([0.0; 3], (body, 1.0), k, air);
        assert_eq!(with_star, without, "a star behind a body does not show");
        let empty = pixel([0.0; 3], ([0.0; 3], 0.0), k, air);
        assert!(lum(with_star) / lum(empty) >= 20.0, "lit body to sky: {} over {}", lum(with_star), lum(empty));
    }

    /// The 20:1 of the plan is measured on the final image, the night's floor
    /// included (`fs_sky_floor` lifts the empty sky to [`NIGHT_FLOOR`] after
    /// the air, so the sky under a body is never the air's few thousandths):
    /// a body at its noon colour through the air clears it, one at 0.6 does
    /// not, and the floor is what sets the sky's side of the ratio.
    #[test]
    fn the_twenty_to_one_is_measured_on_the_final_image() {
        let t = tables();
        let z = 0.8;
        let tv = t_view(&t, z);
        let night = t.radiance([0.0, 0.0, 1.0], [0.0, 0.0, -1.0]);
        let w = dome_weight(0.0);
        let floor = crate::day_cycle::Night::default().floor_colour();
        let k = dome_k([1.0; 3], tv, w, true, 0.0);
        let air = air_add(night, floor, w);
        let through = body_through(tv, z, false, w);
        let final_of = |lit: f32| {
            let body = [lit * through[0], lit * through[1], lit * through[2]];
            let p = floored(pixel([0.0; 3], (body, 1.0), k, air), floor, w);
            let sky = floored(pixel([0.0; 3], ([0.0; 3], 0.0), k, air), floor, w);
            lum(p) / lum(sky)
        };
        let sky_lum = lum(floored(pixel([0.0; 3], ([0.0; 3], 0.0), k, air), floor, w));
        assert!((sky_lum - NIGHT_FLOOR).abs() < 0.3 * NIGHT_FLOOR, "the empty sky is the floor: {sky_lum}");
        assert!(final_of(0.6) < 20.0, "the floor is the limit for a dim body: {}", final_of(0.6));
        // The lit luminance 20:1 needs: twenty floors less the air's own
        // light, over the body's share through the air (about 0.94 over T).
        let need = (20.0 * sky_lum - lum(air)) / lum(through);
        assert!(need > 0.6, "a body at 0.6 cannot: {need}");
        assert!(final_of(need * 1.01) >= 20.0 && final_of(need * 0.99) < 20.0, "need {need}");
    }

    /// Bodies are composed after the tint whenever it takes anything off
    /// them, so a bright body is never clipped in twilight; under a whole
    /// tint the divide is exact and the retail order stands.
    #[test]
    fn a_bright_body_is_composed_after_any_tint_that_would_clip_it() {
        use crate::atmosphere::SkyTint;
        assert!(!bodies_after_tint(&SkyTint::NONE), "the authored hour keeps the retail order");
        assert!(!bodies_after_tint(&SkyTint { zenith: [0.9999; 3], ..SkyTint::NONE }));
        assert!(bodies_after_tint(&SkyTint { dome: 0.5, ..SkyTint::NONE }), "the dome giving way");
        // A dim glow at bright rows: a bright patch through the sun's lobe
        // would clip if the bound ignored it.
        let dim_glow = SkyTint { glow: [0.02, 0.5, 0.5], ..SkyTint::NONE };
        assert!(tint_floor(&dim_glow) < 0.05, "{}", tint_floor(&dim_glow));
        assert!(bodies_after_tint(&dim_glow), "the glow is in the bound");
        // Sweep the darkest channel through the old 6% boundary region and up.
        for k in [1.5f32, 1.0, 0.995, 0.99, 0.9, 0.5, 0.2, 0.08, 0.03, 0.0] {
            let tint = SkyTint { toward: [[1.0; 3], [k, 1.0, 1.0], [1.0; 3]], ..SkyTint::NONE };
            let after = bodies_after_tint(&tint);
            assert_eq!(after, k < TINT_WHOLE, "k {k}");
            let body = 0.9;
            if after {
                assert_eq!(body_on_target(body, 1.0, true), body, "laid after the tint it stands: k {k}");
            } else {
                assert!(body / k.max(K_MIN) <= 1.0, "no clip where the divide is kept: k {k}");
                assert!((body_on_target(body, k, false) - body).abs() < 1e-3 || k > 1.0, "k {k}");
            }
        }
        // The old path lost it: the divide at k 0.08 gave back 0.08.
        assert!(body_on_target(0.9, 0.08, false) < 0.1);
        // A tint of 0 in a channel is guarded by K_MIN on the divide.
        assert_eq!(body_on_target(0.9, 0.0, false), K_MIN);
    }

    /// The scintillation has no cell edges: its value changes by a small step
    /// across a lattice boundary, where the per-cell hash jumped by the whole
    /// amplitude, and its mean is still the steady brightness.
    #[test]
    fn the_twinkle_is_smooth_across_cell_edges() {
        let t = tables();
        let tv = t_view(&t, 0.15);
        let at = |x: f32| twinkle_smooth([x, 0.5, 0.8], 0.31, tv)[1];
        let mut worst = 0.0f32;
        let mut a = at(0.1);
        for i in 1..=2000 {
            let b = at(0.1 + i as f32 * 0.00005);
            worst = worst.max((b - a).abs());
            a = b;
        }
        // The old hash: neighbouring cells' values.
        let cell = |x: i32| twinkle(cell_phase([x, 128, 205]), 0.31, tv)[1];
        let jump = (20..120).map(|x| (cell(x) - cell(x + 1)).abs()).fold(0.0f32, f32::max);
        assert!(jump > 0.1, "the cells differ ({jump}): the old step");
        assert!(worst < 0.05, "no step across a lattice edge: {worst}");
        assert_eq!(twinkle_smooth([0.3, 0.5, 0.8], 0.7, [1.0; 3]), [1.0; 3], "none in space");
        let n = 1200;
        let mean: f32 = (0..n).map(|i| twinkle_smooth([0.3, 0.5, 0.8], i as f32 * 0.001, tv)[1]).sum::<f32>() / n as f32;
        assert!((mean - 1.0).abs() < 0.06, "{mean}");
        // At a cell's corner it is that cell's own twinkle.
        let corner = [64.0 / 256.0, 128.0 / 256.0, 200.0 / 256.0];
        let want = twinkle(cell_phase([64, 128, 200]), 0.31, tv);
        let got = twinkle_smooth(corner, 0.31, tv);
        assert!((0..3).all(|c| (want[c] - got[c]).abs() < 0.02), "{want:?} {got:?}");
    }

    /// A solid body is opaque at night, translucent by day, and its soft rim
    /// (alpha under the least) is not made a disc.
    #[test]
    fn a_sphere_is_solid_at_night_and_the_day_veil_stays_by_day() {
        assert_eq!(night_solid(0.5, 1.0), 0.5, "by day as painted");
        assert_eq!(night_solid(0.0, 0.0), 0.0);
        assert!(night_solid(SOLID_LOW * 0.5, 0.0) < SOLID_LOW, "the glow at the rim stays out");
        assert_eq!(night_solid(0.5, 0.0), 1.0, "a half-alpha interior is opaque: no star behind it");
        let mut last = 0.0;
        for i in 0..=100 {
            let a = night_solid(i as f32 / 100.0, 0.0);
            assert!(a >= last - 1e-6 && (0.0..=1.0).contains(&a), "monotone");
            last = a;
        }
        let half = night_solid(0.5, 0.5);
        assert!(half > 0.5 && half < 1.0, "between: {half}");
    }

    /// The sky's air is laid once and the compose is linear in the dome's
    /// share: a pixel at any share is the mix of the two complete endpoints
    /// (the day's painted pixel and the night's, air included), each body
    /// term as lit by day and through the air at night. No grid aerial slice
    /// acts on the sky (the froxel pass is gone), so no second attenuation
    /// stands over the first at twilight.
    #[test]
    fn twilight_is_the_mix_of_the_two_complete_endpoints() {
        let t = tables();
        let (z, tint) = (0.3f32, [0.55, 0.7, 0.9]);
        let tv = t_view(&t, z);
        let (inscatter, floor) = ([0.02, 0.03, 0.06], [0.01, 0.012, 0.02]);
        let (paint, lit, cover) = ([0.4, 0.5, 0.6], [0.9, 0.8, 0.7], 0.5f32);
        let at = |w: f32, ring: bool| {
            let through = body_through(tv, z, ring, w);
            let body = (std::array::from_fn(|c| lit[c] * cover * through[c]), cover);
            pixel(paint, body, dome_k(tint, tv, w, false, 0.0), air_add(inscatter, floor, w))
        };
        for ring in [false, true] {
            let (day, night) = (at(1.0, ring), at(0.0, ring));
            let through = body_through(tv, z, ring, 1.0);
            for c in 0..3 {
                let want_day = lit[c] * cover * through[c] + (1.0 - cover) * paint[c] * tint[c];
                assert!((day[c] - want_day).abs() < 1e-6, "day: the painted dome times the tint and the body as lit");
            }
            for w in [0.1f32, 0.25, 0.5, 0.75, 0.9] {
                let mid = at(w, ring);
                for c in 0..3 {
                    let want = w * day[c] + (1.0 - w) * night[c];
                    assert!((mid[c] - want).abs() < 1e-5, "ring {ring} w {w} channel {c}: {} against {want}", mid[c]);
                }
            }
        }
    }

    /// The tint's lower bound holds in every direction, the glow's lobe and
    /// the luminance-and-hue transform included, so a body left to the
    /// divided path (a bound at or over [`TINT_WHOLE`]) is never clipped
    /// anywhere on the sky, and a bright patch swept through the sun's lobe
    /// and over the dusk threshold takes the composed-after path before any
    /// pixel could clip it.
    #[test]
    fn no_direction_takes_a_tint_under_the_bound_that_decides_the_path() {
        use crate::atmosphere::SkyTint;
        let sun = [0.6f32, 0.0, 0.8];
        for dusk in [0.0f32, 0.3, 0.7, 0.95, 1.0] {
            let low = |k: f32| 1.0 - dusk * (1.0 - k);
            for repaint in [0.0f32, 0.5, 1.0] {
                for glow in [[1.0, 1.0, 1.0], [0.05, 0.9, 0.9], [2.5, 1.4, 0.6]] {
                    let tint = SkyTint {
                        zenith: [low(0.8), low(0.5), low(0.3)],
                        toward: [[low(0.02), low(0.3), low(0.9)], [low(0.2), low(0.5), low(1.0)], [1.0, low(0.9), low(0.8)]],
                        away: [[low(0.9), low(0.9), low(0.9)], [low(0.3), low(0.4), low(0.8)], [1.0; 3]],
                        glow: glow.map(|g| 1.0 + (g - 1.0) * dusk),
                        to_sun: sun,
                        repaint,
                        ..SkyTint::NONE
                    };
                    let floor = tint_floor(&tint);
                    for az in 0..48 {
                        for el in -4..=18 {
                            let (a, e) = (az as f32 * 7.5f32.to_radians(), (el as f32 * 5.0).to_radians());
                            let v = tint.at([e.cos() * a.cos(), e.cos() * a.sin(), e.sin()]);
                            assert!(v.iter().all(|&c| c >= floor - 1e-4), "dusk {dusk} repaint {repaint}: {v:?} under {floor}");
                        }
                    }
                    // Right at the sun, in the lobe's core.
                    let v = tint.at(sun);
                    assert!(v.iter().all(|&c| c >= floor - 1e-4), "{v:?} under {floor}");
                    if !bodies_after_tint(&tint) {
                        assert!(floor >= TINT_WHOLE, "the divided path only where the bound is whole");
                    }
                }
            }
        }
    }

    fn alpha_blend() -> Option<wgpu::BlendState> {
        use wgpu::BlendFactor as F;
        let c = wgpu::BlendComponent { src_factor: F::SrcAlpha, dst_factor: F::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add };
        Some(wgpu::BlendState { color: c, alpha: c })
    }

    /// A cloud that writes colour alone takes the visibility an alpha
    /// writing one does: the same alpha blend, so a 50% cloud halves a body
    /// either way, an opaque one hides it, and a part that writes no colour
    /// is left alone.
    #[test]
    fn a_colour_only_cloud_takes_the_bodies_visibility_too() {
        use wgpu::ColorWrites as W;
        let (with_alpha, w_all) = survive_state(alpha_blend(), W::ALL);
        let (colour_only, w_rgb) = survive_state(alpha_blend(), W::COLOR);
        assert_eq!(with_alpha, colour_only, "the same visibility blend");
        assert_eq!(w_all, W::ALL);
        assert_eq!(w_rgb, W::ALL, "alpha is written for it");
        let a = colour_only.expect("a blend").alpha;
        assert_eq!((a.src_factor, a.dst_factor), (wgpu::BlendFactor::Zero, wgpu::BlendFactor::OneMinusSrcAlpha));
        // A replace takes the visibility to nothing, additive and multiply
        // leave it, and a depth-only draw is not touched.
        let (replace, _) = survive_state(None, W::COLOR);
        assert_eq!(replace.expect("a blend").alpha.dst_factor, wgpu::BlendFactor::Zero);
        let add = Some(wgpu::BlendState {
            color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
            alpha: wgpu::BlendComponent::REPLACE,
        });
        assert_eq!(survive_state(add, W::COLOR).0.expect("a blend").alpha.dst_factor, wgpu::BlendFactor::One);
        assert_eq!(survive_state(alpha_blend(), W::empty()), (alpha_blend(), W::empty()));
        assert_eq!(survive_state(alpha_blend(), W::ALPHA), (alpha_blend(), W::ALPHA), "alpha alone is no colour");
        // The model: a body of 1 under a 50% cloud with the cloud's colour
        // 0.2 lands at half, with or without alpha writes (the one blend),
        // and under an opaque cloud at nothing.
        let (dst, alpha) = hole(0.6, 0.0, 1.0, true);
        let (dst, alpha) = cloud_over(dst, alpha, 0.2, 0.5);
        assert!((night_body(dst, alpha, 1.0) - (0.2 * 0.5 + 0.5)).abs() < 1e-6);
        let (dst, alpha) = hole(0.6, 0.0, 1.0, true);
        let (dst, alpha) = cloud_over(dst, alpha, 0.2, 1.0);
        assert!((night_body(dst, alpha, 1.0) - 0.2).abs() < 1e-6, "an opaque cloud: the cloud alone");
    }

    /// Two bodies that do not overlap, a cloud between their stages: the
    /// earlier is behind it, the later in front, in either order of their
    /// stages, and a cloud that is not over a body leaves the other's pixel
    /// as the stage made it.
    #[test]
    fn a_cloud_between_two_bodies_stages_hides_the_earlier_and_not_the_later() {
        // Body A's pixel: its stage (hole), then the cloud, then B's stage
        // (which does not cover this pixel).
        let (dst, alpha) = hole(0.5, 0.0, 1.0, true);
        let (dst, alpha) = cloud_over(dst, alpha, 0.1, 1.0);
        let (dst, alpha) = hole(dst, alpha, 0.0, false);
        assert_eq!(night_body(dst, alpha, 1.0), 0.1, "A is behind the opaque cloud");
        // B's pixel: A's stage covers nothing here, the cloud, then B's stage.
        let (dst, alpha) = hole(0.5, 0.0, 0.0, true);
        let (dst, alpha) = cloud_over(dst, alpha, 0.1, 1.0);
        let (dst, alpha) = hole(dst, alpha, 1.0, false);
        assert!((night_body(dst, alpha, 1.0) - 1.0).abs() < 1e-6, "B is in front of it");
        // A half cloud between: A's pixel is the cloud's half and A's half.
        let (dst, alpha) = hole(0.5, 0.0, 1.0, true);
        let (dst, alpha) = cloud_over(dst, alpha, 0.1, 0.5);
        let (dst, alpha) = hole(dst, alpha, 0.0, false);
        assert!((night_body(dst, alpha, 1.0) - (0.1 * 0.5 + 0.5)).abs() < 1e-6);
    }

    /// The night decision planning took is the one encoding reads.
    #[test]
    fn the_night_decision_is_frozen_with_the_plan() {
        note_night_planned(true);
        assert_eq!(night_planned(), Some(true));
        note_night_planned(false);
        assert_eq!(night_planned(), Some(false));
    }

    /// A plan made while the walk has cleared its notes (the start of a walk,
    /// before its world stage notes the sun) decides as a plan made after
    /// them: at dusk both lay the bodies after the tint, so the path never
    /// flips frame to frame and a body is never divided by a dusk tint.
    #[test]
    fn the_plan_decides_dusk_whether_or_not_the_walk_has_noted_its_tint() {
        use crate::day_cycle::Light;
        let tag = [0.5, 0.0, 0.866_025_4];
        for elevation in [6.0f32, 4.0, 2.0, 0.5, 0.0, -1.0, -4.0, -10.0] {
            let (s, c) = elevation.to_radians().sin_cos();
            let dusk = [c * 0.6, c * 0.8, s];
            let noted = crate::atmosphere::tint(dusk, tag);
            let walked = plan_tint_of(Some(noted), Some(tag), |_| unreachable!("a noted tint is taken as it is"));
            let cleared = plan_tint_of(None, Some(tag), |t| {
                assert_eq!(t, tag);
                Light::sun(dusk)
            });
            assert_eq!(walked, cleared, "{elevation} degrees");
            let t = cleared.expect("a tag gives a tint");
            assert!(bodies_after_tint(&t), "{elevation} degrees: the dusk tint takes something off a body");
            let rows = std::iter::once(t.zenith).chain(t.toward).chain(t.away).chain(std::iter::once(t.glow));
            assert!(rows.flatten().all(|v| v.is_finite() && v >= 0.0), "{elevation} degrees: {t:?}");
        }
        assert_eq!(plan_tint_of(None, None, |_| unreachable!()), None, "no sun noted ever: no tint");
    }

    /// A shared triangle edge is blended once: a 50% texel on a quad's
    /// diagonal stays 50%, not 75%, and a hit inside a triangle always blends.
    #[test]
    fn a_shared_edge_is_blended_once() {
        let blend = |alpha: f32, hits: &[(f32, f32)]| edge_blends(hits).into_iter().fold(0.0, |a, b| if b { a + (1.0 - a) * alpha } else { a });
        // The diagonal of a quad: both triangles accept it.
        let diagonal = [(0.4, 0.6 - 1e-5), (0.6, 0.0)];
        assert_eq!(edge_blends(&diagonal), [true, false]);
        assert!((blend(0.5, &diagonal) - 0.5).abs() < 1e-6, "{}", blend(0.5, &diagonal));
        // Two overlapping layers, each well inside: both blend.
        let layers = [(0.3, 0.3), (0.2, 0.5)];
        assert_eq!(edge_blends(&layers), [true, true]);
        assert!((blend(0.5, &layers) - 0.75).abs() < 1e-6);
        // A hit on an edge after an interior hit is a layer of its own.
        assert_eq!(edge_blends(&[(0.3, 0.3), (0.5, 0.0)]), [true, true]);
        // A vertex (two edges at once) is still the one edge.
        assert_eq!(edge_blends(&[(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)]), [true, false, false]);
    }

    /// Only triangles that share an edge are one edge: two layers that
    /// merely overlap on an edge at a pixel both blend.
    #[test]
    fn two_unrelated_layers_on_an_edge_both_blend() {
        let quad = ([[0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [0.0, 1.0, 1.0]], [[1.0, 0.0, 1.0], [1.0, 1.0, 1.0], [0.0, 1.0, 1.0]]);
        let other = [[5.0, 5.0, 1.0], [6.0, 5.0, 1.0], [5.0, 6.0, 1.0]];
        assert!(shares_edge(&quad.0, &quad.1), "the diagonal's two triangles");
        assert!(!shares_edge(&quad.0, &other));
        let tris = [quad.0, quad.1, other];
        let shares = |a: usize, b: usize| shares_edge(&tris[a], &tris[b]);
        // The diagonal twice, then an unrelated layer also on its own edge.
        let hits = [((0.4, 0.6 - 1e-5), 0), ((0.6, 0.0), 1), ((0.0, 0.5), 2)];
        assert_eq!(edge_blends_with(&hits, shares), [true, false, true]);
        // One corner alone is no shared edge.
        let corner = [[0.0, 0.0, 1.0], [9.0, 9.0, 1.0], [8.0, 7.0, 1.0]];
        assert!(!shares_edge(&quad.0, &corner));
    }

    /// The day's share goes from whole to none as the zenith's brightness
    /// falls from a sixteenth to a hundredth of the authored one.
    #[test]
    fn the_domes_share_follows_the_zeniths_brightness() {
        assert_eq!(dome_weight(1.0), 1.0);
        assert_eq!(dome_weight(DAY_HIGH), 1.0);
        assert_eq!(dome_weight(DAY_LOW), 0.0);
        assert_eq!(dome_weight(0.0), 0.0);
        let mid = dome_weight(0.5 * (DAY_LOW + DAY_HIGH));
        assert!((mid - 0.5).abs() < 1e-5, "{mid}");
        let mut last = 0.0;
        for i in 0..=100 {
            let w = dome_weight(i as f32 / 100.0);
            assert!(w >= last, "monotone");
            last = w;
        }
    }

    /// The dome stays whole through civil twilight and is the night's by
    /// -12 degrees, whatever the zenith's linear brightness.
    #[test]
    fn the_dome_keeps_the_twilights_sky_to_minus_twelve() {
        assert_eq!(twilight_dome(6.0), 1.0);
        let at = |e: f32| twilight_dome(e);
        assert!((at(-4.0) - 0.896).abs() < 1e-3, "{}", at(-4.0));
        assert!((at(-10.0) - 0.104).abs() < 1e-3, "{}", at(-10.0));
        assert_eq!(at(-18.0), 0.0);
        assert_eq!(at(-12.0), 0.0);
        let mut last = 0.0;
        for i in -40..=20 {
            let w = at(i as f32);
            assert!(w >= last, "monotone at {i}");
            last = w;
        }
    }

    /// The ring's band loses the sun from its base upwards: a point high up
    /// the arch sees the sun for longer than one near the horizon.
    #[test]
    fn the_rings_base_loses_the_sun_before_its_arch() {
        let sin = |deg: f32| deg.to_radians().sin();
        assert!(ring_dip_degrees(sin(1.0)) < 2.0);
        assert!((ring_dip_degrees(sin(5.0)) - 8.8).abs() < 0.3, "{}", ring_dip_degrees(sin(5.0)));
        assert!((ring_dip_degrees(sin(40.0)) - 10.1).abs() < 0.2, "{}", ring_dip_degrees(sin(40.0)));
        // Sun at -10: the base (1 degree up) is in the night, the arch (30
        // degrees up) still has the twilight.
        let (base, arch) = (ring_dome(0.0, -10.0, sin(1.0)), ring_dome(0.0, -10.0, sin(30.0)));
        assert!(base < 0.4 && arch > 0.99, "{base} {arch}");
        // At +6 every part is whole; at -18 the arch goes too (-18 + 10 = -8).
        assert_eq!(ring_dome(1.0, 6.0, sin(1.0)), 1.0);
        assert!(ring_dome(0.0, -18.0, sin(1.0)) < 1e-3);
        assert!(ring_dome(0.0, -18.0, sin(30.0)) < 0.4);
        // The dome's own share is never taken away.
        assert_eq!(ring_dome(0.7, -30.0, sin(30.0)), 0.7);
    }

    /// The ring's through-air factor is `T_view` squared, and under five
    /// degrees nothing of it is left: its foot is the haze, with no line
    /// and no fan, whatever the air.
    #[test]
    fn the_rings_light_goes_through_the_air_twice_and_is_gone_at_its_foot() {
        let t = tables();
        let z = 15f32.to_radians().sin();
        let tv = t_view(&t, z);
        let ring = ring_through(tv, z);
        for c in 0..3 {
            assert!((ring[c] - tv[c] * tv[c]).abs() < 1e-7, "squared at 15 degrees");
            assert!(ring[c] <= tv[c] + 1e-7);
        }
        assert_eq!(body_through(tv, z, true, 0.0), ring);
        // Under the foot: the thinnest air still leaves it nothing.
        let clear = model::Tables::new(model::Air::of(&Look { rayleigh: 0.01, mie: 0.01, ..Look::default() }));
        for deg in [0.0, 1.0, 2.5, 4.9] {
            let z = f32::to_radians(deg).sin();
            let r = ring_through(t_view(&clear, z), z);
            let full = t_view(&clear, z);
            assert!(r.iter().zip(full).all(|(r, f)| *r < f * f + 1e-7), "at {deg} degrees: {r:?}");
        }
        assert_eq!(ring_through([1.0; 3], 0.0), [0.0; 3], "on the horizon: gone");
        let s5 = FOOT_DEGREES.to_radians().sin();
        assert_eq!(ring_through([1.0; 3], s5), [1.0; 3], "from five degrees: the squared T alone");
        // Smooth: no step across the foot.
        let mut last = 0.0;
        for i in 0..=50 {
            let z = s5 * i as f32 / 50.0;
            let v = ring_through([1.0; 3], z)[0];
            assert!(v >= last && v - last < 0.1, "no line at {i}: {v} after {last}");
            last = v;
        }
    }

    /// The lit side of a body at 00:15 comes out at its noon value times
    /// `T_view`: divided by the night's small multiplier and stored on the
    /// 0..1 target it came back a tenth of it; laid after the tint it stands.
    #[test]
    fn the_lit_side_at_night_is_not_lost_to_the_targets_range() {
        let t = tables();
        let tv = t_view(&t, 0.55);
        let w = dome_weight(0.0);
        let k = dome_k([1.0; 3], tv, w, true, 0.0);
        let noon_lit = 0.9;
        let night_lit = noon_lit * body_through(tv, 0.55, false, w)[1];
        let old = body_on_target(night_lit, k[1], false);
        let new = body_on_target(night_lit, k[1], true);
        assert!(old < 0.5 * night_lit, "the divide overflows: {old} of {night_lit}");
        assert!(new >= 0.8 * noon_lit * tv[1], "the lit side stands: {new} for noon {noon_lit}");
        let day = body_on_target(noon_lit, 1.0, false);
        assert_eq!(day, noon_lit, "by day the divide is exact");
    }

    /// The night's floor lifts a sky that shows only the air's floor
    /// (Sanctuary's, about 4 of 255) to a readable blue-black of 10 to 15,
    /// leaves a brighter one (a star, a lit dome) as it is, and is nothing
    /// by day.
    #[test]
    fn the_night_sky_never_falls_under_a_readable_blue_black() {
        let floor = crate::day_cycle::Night::default().floor_colour();
        let air_only = air_add([0.0; 3], floor, 0.0);
        let lum255 = |c: [f32; 3]| 255.0 * (0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]);
        assert!(lum255(air_only) < 6.0, "the air alone is about 4: {}", lum255(air_only));
        let lifted = floored(air_only, floor, 0.0);
        assert!((10.0..=15.0).contains(&lum255(lifted)), "{}", lum255(lifted));
        assert!(lifted[2] > lifted[1] && lifted[1] > lifted[0], "blue-black: {lifted:?}");
        let star = [0.4, 0.42, 0.45];
        assert_eq!(floored(star, floor, 0.0), star, "a brighter pixel is left as it is");
        assert_eq!(floored([0.0; 3], floor, 1.0), [0.0; 3], "nothing by day");
    }

    /// A sky with no stars part keeps its dome at night at the low gain,
    /// under the stars' gain, and never under the floor.
    #[test]
    fn a_starless_skys_dome_stays_faint_at_night() {
        let tv = t_view(&tables(), 0.5);
        let starless = dome_k([1.0; 3], tv, 0.0, false, 0.0);
        let starred = dome_k([1.0; 3], tv, 0.0, true, 0.0);
        assert!(starless[1] < 0.3 * starred[1], "{starless:?} against {starred:?}");
        assert!(starless.iter().all(|k| *k >= K_MIN));
        assert_eq!(dome_k([0.7; 3], tv, 1.0, false, 0.0), dome_k([0.7; 3], tv, 1.0, true, 0.0), "by day the same");
    }

    /// At night the star cut takes the stars bitmap's faint background to 0,
    /// a full star keeps its old night brightness through the raised gain,
    /// and by day (the dome's share 1) nothing changes.
    #[test]
    fn the_star_cut_keeps_only_the_bright_points() {
        let tv = t_view(&tables(), 0.8);
        let cut = STAR_CUT;
        let old = |texel: f32| texel * dome_k([1.0; 3], tv, 0.0, true, 0.0)[1];
        let new = |texel: f32| star_cut([texel; 3], 0.0, cut)[1] * dome_k([1.0; 3], tv, 0.0, true, cut)[1];
        assert_eq!(new(0.2), 0.0, "a faint background texel under the cut is gone");
        assert_eq!(new(cut), 0.0);
        assert!(old(0.2) > 0.0);
        let (full, was) = (new(1.0), old(1.0));
        assert!((full - was).abs() < 1e-6, "a full star keeps its brightness: {full} against {was}");
        assert!(new(0.9) < old(0.9), "a dimmer star is dimmer than it was");
        // By day the cut is nothing, and the dome's multiplier is the tint's.
        for texel in [0.0, 0.2, 0.7, 1.0] {
            assert_eq!(star_cut([texel; 3], 1.0, cut), [texel; 3]);
        }
        assert_eq!(dome_k([0.8; 3], tv, 1.0, true, cut), dome_k([0.8; 3], tv, 1.0, true, 0.0));
        // A sky with no stars part has no gain raised.
        assert_eq!(night_gain(false, cut), DOME_GAIN);
        // Half the dome's share gone takes half the cut.
        assert!((star_cut([1.0; 3], 0.5, cut)[0] - (1.0 - 0.5 * cut)).abs() < 1e-6);
    }

    /// No air, no twinkle; more at 20 degrees than overhead; the mean over a
    /// period is the steady brightness.
    #[test]
    fn the_stars_twinkle_through_air_and_not_in_space() {
        let t = tables();
        let dir = [0.3, 0.5, 0.8];
        let phase = star_phase(dir);
        assert_eq!(phase, star_phase([0.3001, 0.5001, 0.8001]), "stable within a cell");
        let spread = |tv: [f32; 3]| {
            let v: Vec<f32> = (0..120).map(|i| twinkle(phase, i as f32 * 0.01, tv)[1]).collect();
            v.iter().cloned().fold(0.0, f32::max) - v.iter().cloned().fold(9.0, f32::min)
        };
        assert_eq!(spread([1.0; 3]), 0.0, "in space: none");
        let low = spread(t_view(&t, 20f32.to_radians().sin()));
        let top = spread(t_view(&t, 1.0));
        assert!(low > top && top > 0.0, "{low} at 20 degrees, {top} overhead");
        assert!(low < 2.0 * TWINKLE_AMP + 1e-4 && 1.0 - 0.5 * low > 0.0, "no strobe to dark");
        for c in 0..3 {
            let n = 1200;
            let mean: f32 = (0..n).map(|i| twinkle(phase, i as f32 * 0.001, t_view(&t, 0.34))[c]).sum::<f32>() / n as f32;
            assert!((mean - 1.0).abs() < 0.05, "channel {c}: {mean}");
        }
        assert!(clock(30 * 121) < 1.0 + 1e-3, "the clock wraps");
    }

    /// The dome's multiplier never falls under the least a body can be
    /// divided by.
    #[test]
    fn the_domes_multiplier_has_a_floor() {
        let k = dome_k([0.0; 3], [0.0; 3], 0.0, true, 0.0);
        assert_eq!(k, [K_MIN; 3]);
    }

    /// The report names every value the owner reads, null where nothing is
    /// noted, and carries the dome and the zenith's brightness when a tint
    /// is.
    #[test]
    fn the_report_names_what_is_in_force() {
        let r = report();
        for k in ["sky_3d", "tint", "luts", "seen"] {
            assert!(r.get(k).is_some(), "{k} in {r}");
        }
        for k in ["by", "sky_frames"] {
            assert!(r["luts"].get(k).is_some(), "luts.{k}");
        }
        for k in ["sky_3d", "tint", "dome", "block_w", "screen_fog_in", "screen_fog_drawn", "fog_of", "fog_other_in", "fog_other_drawn", "plate"] {
            assert!(r["seen"].get(k).is_some(), "seen.{k}");
        }
        crate::atmosphere::note_tint(Some(crate::atmosphere::SkyTint { dome: 0.25, zenith_lum: [0.1, 0.8], ..crate::atmosphere::SkyTint::NONE }));
        let r = report();
        assert_eq!(r["tint"]["dome"], 0.25);
        assert_eq!(r["tint"]["zenith_now"].as_f64().unwrap() as f32, 0.1);
        assert!((r["tint"]["zenith_ratio"].as_f64().unwrap() - 0.125).abs() < 1e-6);
        crate::atmosphere::note_tint(None);
        assert!(report()["tint"].is_null());
    }

    /// The shared constants are the model's, in WGSL.
    #[test]
    fn the_wgsl_constants_are_the_models() {
        let s = wgsl();
        assert!(s.contains(&format!("const AIR_BOTTOM: f32 = {:?};", model::BOTTOM)));
        assert!(s.contains(&format!("const AIR_EYE: f32 = {:?};", model::EYE_ALTITUDE)));
        assert!(s.contains("const AIR_SPAN: f32 = 100.0;"));
    }

    /// A cloud over a lit body at night leaves the body's share the cloud does
    /// not cover plus the cloud at the dome's multiplier; none leaves it whole;
    /// every step stays on the 0..1 target.
    #[test]
    fn a_cloud_after_a_body_lies_over_it_at_night() {
        let (k, dome, cloud, body) = (0.08f32, 0.6f32, 0.9f32, 0.8f32);
        for (c, a) in [(1.0f32, 0.0f32), (1.0, 0.5), (1.0, 1.0), (0.5, 0.5), (0.0, 0.7)] {
            // The sky so far, a hole at the body, the cloud, the tint, the body.
            let (rgb, alpha) = hole(dome, 0.37, c, true);
            let (rgb, alpha) = cloud_over(rgb, alpha, cloud, a);
            let out = night_body(rgb * k, alpha, body);
            let want = body * c * (1.0 - a) + k * (cloud * a + dome * (1.0 - c) * (1.0 - a));
            assert!((out - want).abs() < 1e-6, "c {c} a {a}: {out} vs {want}");
            assert!((0.0..=1.0).contains(&out) && (0.0..=1.0).contains(&alpha) && (0.0..=1.0).contains(&rgb));
        }
        let (rgb, alpha) = hole(0.5, 0.9, 1.0, true);
        let (rgb, alpha) = cloud_over(rgb, alpha, cloud, 0.0);
        assert_eq!(night_body(rgb * k, alpha, body), body, "no cloud: the body whole");
        let (rgb, alpha) = hole(0.5, 0.9, 1.0, true);
        let (rgb, alpha) = cloud_over(rgb, alpha, cloud, 1.0);
        assert!((night_body(rgb * k, alpha, body) - k * cloud).abs() < 1e-6, "an opaque cloud hides it");
    }

    /// A second body's hole unions its cover with the visibility the first
    /// left after the cloud between them.
    #[test]
    fn a_later_hole_unions_with_the_first() {
        let (_, a1) = hole(0.5, 0.0, 0.6, true);
        let (_, a1) = cloud_over(0.0, a1, 0.9, 0.5);
        let (_, a2) = hole(0.0, a1, 0.3, false);
        assert!((a2 - (0.3 + 0.3 * 0.7)).abs() < 1e-6, "{a2}");
    }

    /// The part blends keep the background's share in alpha.
    #[test]
    fn a_part_blend_keeps_the_backgrounds_share_in_alpha() {
        use wgpu::{BlendComponent as C, BlendFactor as F, BlendState as B};
        let over = B { color: C { src_factor: F::SrcAlpha, dst_factor: F::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add }, alpha: C::REPLACE };
        let add = B { color: C { src_factor: F::One, dst_factor: F::One, operation: wgpu::BlendOperation::Add }, alpha: C::REPLACE };
        let multiply = B { color: C { src_factor: F::Zero, dst_factor: F::Src, operation: wgpu::BlendOperation::Add }, alpha: C::REPLACE };
        let all = wgpu::ColorWrites::ALL;
        let factors = |b| {
            let a = survive_blend(b, all).unwrap().alpha;
            (a.src_factor, a.dst_factor)
        };
        assert_eq!(factors(Some(over)), (F::Zero, F::OneMinusSrcAlpha));
        assert_eq!(factors(Some(add)), (F::Zero, F::One));
        assert_eq!(factors(Some(multiply)), (F::Zero, F::One));
        assert_eq!(factors(None), (F::Zero, F::Zero), "a replace hides the body");
        assert_eq!(survive_blend(Some(over), all).unwrap().color, over.color, "the colour blend is as it was");
        assert_eq!(survive_blend(Some(over), wgpu::ColorWrites::COLOR), Some(over), "no alpha write: left as it was");
    }
}
