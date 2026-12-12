//! A moon painted with a phase, made whole
//! (docs/engine/native-render/notes/2026-12-07-3d-sky.md, "3d. Light in
//! space"). The retail moon is a picture of a half-lit disc; under the 3D
//! sky the live sun lights it, so the picture is turned into its albedo once
//! at load:
//!
//! | Step | What | Where |
//! |---|---|---|
//! | Disc | Each texel of the card is a point of the disc: its normal, from the part's own triangles ([`Card::to_rho`]) | [`Card`] |
//! | The painted terminator | The sun the picture was lit by is the direction whose soft light ([`crate::sky_bodies::soft_lit`] and the floor) best explains the disc's brightness: a coarse search of the sphere, refined. A body whose disc has an unlit share of at least [`MIN_UNLIT`] that is dark against its lit side is a *painted phase*; a full disc is lit like the planet | [`fit_sun`], [`build`] |
//! | Divide out the light | The albedo is the picture over its painted light (never over less than [`crate::sky_bodies::L_MIN`]) | [`build`] |
//! | Mirror | The unlit side takes the albedo of the lit side across the terminator plane: the point's normal reflected through it | [`build`] |
//!
//! The shader (`sky_draw.wgsl` `paint_layer`) then lights the albedo with the
//! live sun like the planet, and the noon residual keeps 12:00 on the
//! painted picture (`sky_bodies::gain`).

use crate::sky_bodies::{L_MIN, Placed, SHINE_FLOOR, soft_lit};

/// The albedo of a painted-phase moon: the picture's size, RGBA8 straight
/// (rgb the albedo, alpha the disc's, whole where the picture was lit on one
/// side only).
#[derive(Clone, Debug, PartialEq)]
pub struct Phase {
    pub albedo: Vec<u8>,
    /// The sun the picture was lit by, in the card's frame: right, up, and
    /// towards the eye.
    pub sun: [f32; 3],
}

/// The least share of the disc that is unlit for a picture to be a phase.
pub const MIN_UNLIT: f32 = 0.08;

/// The part's triangles: corners and base map coordinates.
pub type Triangles<'a> = &'a [([[f32; 3]; 3], [[f32; 2]; 3])];

/// The card of a sphere's part: its triangles and its frame, mapping a base
/// map coordinate to a point of the disc (`rho`, in disc radii, right and
/// up) and back.
pub struct Card<'a> {
    triangles: Triangles<'a>,
    right: [f32; 3],
    up: [f32; 3],
    towards: [f32; 3],
    /// The gnomonic half-extent of the disc ([`crate::sky_paint::sphere_extent`]).
    extent: f32,
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn unit(v: [f32; 3]) -> [f32; 3] {
    let l = dot(v, v).sqrt();
    if l > 0.0 { [v[0] / l, v[1] / l, v[2] / l] } else { v }
}

fn luma(c: [f32; 3]) -> f32 {
    0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2]
}

impl<'a> Card<'a> {
    /// The card of `body` (a sphere placed as its part was painted) with its
    /// part's `triangles`.
    pub fn new(body: &Placed, triangles: Triangles<'a>) -> Self {
        let [right, up] = body.frame;
        Self { triangles, right, up, towards: unit(body.centre), extent: crate::sky_paint::sphere_extent(body, 1.0).max(1e-9) }
    }

    /// The point of the disc, in radii, base map coordinate `st` is painted
    /// on; `None` off the card.
    pub fn to_rho(&self, st: [f32; 2]) -> Option<[f32; 2]> {
        for (p, s) in self.triangles {
            let (e1, e2) = ([s[1][0] - s[0][0], s[1][1] - s[0][1]], [s[2][0] - s[0][0], s[2][1] - s[0][1]]);
            let det = e1[0] * e2[1] - e1[1] * e2[0];
            if det.abs() < 1e-12 {
                continue;
            }
            let q = [st[0] - s[0][0], st[1] - s[0][1]];
            let a = (q[0] * e2[1] - q[1] * e2[0]) / det;
            let b = (e1[0] * q[1] - e1[1] * q[0]) / det;
            let c = 1.0 - a - b;
            if a < -1e-4 || b < -1e-4 || c < -1e-4 {
                continue;
            }
            let point = [0, 1, 2].map(|k| p[0][k] * c + p[1][k] * a + p[2][k] * b);
            let z = dot(point, self.towards);
            if z <= 1e-6 {
                continue;
            }
            return Some([dot(point, self.right) / z / self.extent, dot(point, self.up) / z / self.extent]);
        }
        None
    }

    /// The base map coordinate at the disc point `rho` (in radii): the ray
    /// to it met with the part's triangles in order; `None` off the card.
    pub fn to_st(&self, rho: [f32; 2]) -> Option<[f32; 2]> {
        let d = unit([0, 1, 2].map(|k| self.towards[k] + self.right[k] * rho[0] * self.extent + self.up[k] * rho[1] * self.extent));
        self.triangles.iter().find_map(|(p, s)| {
            let (a, c) = crate::sky_paint::through(d, p[0], p[1], p[2])?;
            Some([0, 1].map(|k| s[0][k] * (1.0 - a - c) + s[1][k] * a + s[2][k] * c))
        })
    }
}

/// The unit normal at disc point `rho` (clamped to the disc), in the card's
/// frame: right, up, towards the eye.
pub fn normal_at(rho: [f32; 2]) -> [f32; 3] {
    let r2 = rho[0] * rho[0] + rho[1] * rho[1];
    if r2 > 1.0 {
        let k = 1.0 / r2.sqrt();
        return [rho[0] * k, rho[1] * k, 0.0];
    }
    [rho[0], rho[1], (1.0 - r2).sqrt()]
}

/// What the picture's light looks like for a normal `n` and a sun `s` (both
/// in the card's frame): the body's own light function, scalar.
fn shape(n: [f32; 3], s: [f32; 3]) -> f32 {
    soft_lit(dot(n, s)) + SHINE_FLOOR
}

/// The sun (in the card's frame) whose light best explains the samples
/// `(normal, brightness)`: the least squares over a coarse search of the
/// sphere (6 degrees), refined (1.5 degrees round the best). `None` for
/// fewer than 64 samples or no light at all.
pub fn fit_sun(samples: &[([f32; 3], f32)]) -> Option<[f32; 3]> {
    if samples.len() < 64 {
        return None;
    }
    let cost = |s: [f32; 3]| -> f32 {
        let (mut fy, mut ff, mut yy) = (0.0f32, 0.0f32, 0.0f32);
        for (n, y) in samples {
            let f = shape(*n, s);
            fy += f * y;
            ff += f * f;
            yy += y * y;
        }
        // The best amplitude's residual: yy - fy^2 / ff.
        yy - fy * fy / ff.max(1e-9)
    };
    let from = |yaw: f32, pitch: f32| [pitch.cos() * yaw.cos(), pitch.cos() * yaw.sin(), pitch.sin()];
    let (mut best, mut best_cost) = ([0.0, 0.0, 1.0], f32::MAX);
    let step = 6.0f32.to_radians();
    let mut yaw = 0.0f32;
    while yaw < std::f32::consts::TAU {
        let mut pitch = -std::f32::consts::FRAC_PI_2;
        while pitch <= std::f32::consts::FRAC_PI_2 + 1e-4 {
            let s = from(yaw, pitch);
            let c = cost(s);
            if c < best_cost {
                (best, best_cost) = (s, c);
            }
            pitch += step;
        }
        yaw += step;
    }
    let (by, bp) = (best[1].atan2(best[0]), best[2].clamp(-1.0, 1.0).asin());
    let fine = 1.5f32.to_radians();
    for i in -4..=4 {
        for j in -4..=4 {
            let s = from(by + i as f32 * fine, (bp + j as f32 * fine).clamp(-std::f32::consts::FRAC_PI_2, std::f32::consts::FRAC_PI_2));
            let c = cost(s);
            if c < best_cost {
                (best, best_cost) = (s, c);
            }
        }
    }
    let energy: f32 = samples.iter().map(|(_, y)| y * y).sum();
    (energy > 1e-6).then_some(best)
}

/// The albedo texel that stands for the unlit point of normal `n`, taken
/// from the lit side and only from a texel the picture shows (on the visible
/// hemisphere and lit by the fitted `sun`; `own` is the disc's albedo,
/// `size` the picture's).
///
/// The first choice is the point's mirror image across the terminator
/// plane. It is used when it faces the eye and the sun (the picture painted
/// it lit); when the reflection falls behind the visible hemisphere (a sun
/// from the side or behind the moon puts the mirror image of a limb point
/// round the back) or lands on a point the sun leaves dark (the visible
/// point with the same image position), no texel stands for it. The source is
/// then the nearest lit texel of the picture along the terminator's normal in
/// the image, the sun's direction on the card: a texel the picture shows,
/// never one read off the unseen side. `None` when no lit texel lies that
/// way, the texel keeping its own albedo.
fn lit_source(card: &Card<'_>, own: &[[f32; 4]], (w, h): (usize, usize), n: [f32; 3], sun: [f32; 3]) -> Option<[f32; 4]> {
    // A source is a texel the picture draws: one the art leaves clear (the
    // limb's faded rim) is no lit side to copy.
    let texel_at = |rho: [f32; 2]| -> Option<[f32; 4]> {
        let st = card.to_st(rho)?;
        let (sx, sy) = (((st[0] * w as f32) as usize).min(w - 1), ((st[1] * h as f32) as usize).min(h - 1));
        Some(own[sy * w + sx]).filter(|t| t[3] >= 0.5)
    };
    let c = dot(n, sun);
    let mirrored = [0, 1, 2].map(|k| n[k] - 2.0 * c * sun[k]);
    if mirrored[2] > 0.05 {
        let rho = [mirrored[0], mirrored[1]];
        if dot(normal_at(rho), sun) > -0.05
            && let Some(t) = texel_at(rho)
        {
            return Some(t);
        }
    }
    // Along the sun's image direction from the point, in 0.02 radii steps.
    let along = [sun[0], sun[1]];
    let l = (along[0] * along[0] + along[1] * along[1]).sqrt();
    if l < 1e-3 {
        return None;
    }
    let (ux, uy) = (along[0] / l, along[1] / l);
    let from = [n[0], n[1]];
    for step in 1..=150 {
        let t = step as f32 * 0.02;
        let rho = [from[0] + ux * t, from[1] + uy * t];
        let r2 = rho[0] * rho[0] + rho[1] * rho[1];
        if r2 > 0.98 * 0.98 {
            return None;
        }
        if dot(normal_at(rho), sun) >= 0.3
            && let Some(t) = texel_at(rho)
        {
            return Some(t);
        }
    }
    None
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The albedo of the sphere part with `triangles`, painted on `body`,
/// from its picture `level0` (RGBA8 straight, `size`): `None` when the
/// picture is no painted phase (the disc is whole, or the fit finds no
/// unlit side that is dark).
pub fn build(body: &Placed, triangles: Triangles<'_>, level0: &[u8], size: (u32, u32)) -> Option<Phase> {
    let (w, h) = (size.0 as usize, size.1 as usize);
    if body.ring || w == 0 || h == 0 || level0.len() < w * h * 4 {
        return None;
    }
    let card = Card::new(body, triangles);
    let st_of = |x: usize, y: usize| [(x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32];
    let texel = |x: usize, y: usize| -> [f32; 4] { std::array::from_fn(|c| f32::from(level0[(y * w + x) * 4 + c]) / 255.0) };
    // The disc's samples, a fiftieth of the texels.
    let stride = ((w * h) as f32 / 4096.0).sqrt().ceil().max(1.0) as usize;
    let mut samples: Vec<([f32; 3], f32)> = Vec::new();
    for y in (0..h).step_by(stride) {
        for x in (0..w).step_by(stride) {
            let t = texel(x, y);
            let Some(rho) = card.to_rho(st_of(x, y)) else { continue };
            if rho[0] * rho[0] + rho[1] * rho[1] > 0.85 * 0.85 {
                continue;
            }
            // A transparent texel of the disc is dark.
            samples.push((normal_at(rho), luma([t[0], t[1], t[2]]) * t[3]));
        }
    }
    let sun = fit_sun(&samples)?;
    // A painted phase: a share of the disc unlit by the fit that is dark
    // against its lit side.
    let (mut unlit, mut lit) = ((0.0f32, 0usize), (0.0f32, 0usize));
    for (n, y) in &samples {
        let c = dot(*n, sun);
        if c < -0.1 {
            unlit = (unlit.0 + y, unlit.1 + 1);
        } else if c > 0.3 {
            lit = (lit.0 + y, lit.1 + 1);
        }
    }
    if lit.1 == 0 || (unlit.1 as f32) < MIN_UNLIT * samples.len() as f32 {
        return None;
    }
    if unlit.0 / unlit.1 as f32 > 0.5 * lit.0 / lit.1 as f32 {
        return None;
    }
    // Pass 1: each disc texel's own albedo, the picture over its painted light.
    let mut own = vec![[0.0f32; 4]; w * h];
    let mut inside = vec![false; w * h];
    let mut at_disc = vec![[0.0f32; 2]; w * h];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let t = texel(x, y);
            own[i] = t;
            let Some(rho) = card.to_rho(st_of(x, y)) else { continue };
            if rho[0] * rho[0] + rho[1] * rho[1] > 1.0 {
                continue;
            }
            inside[i] = true;
            at_disc[i] = rho;
            let l = shape(normal_at(rho), sun).max(L_MIN);
            own[i] = [(t[0] / l).min(1.0), (t[1] / l).min(1.0), (t[2] / l).min(1.0), t[3]];
        }
    }
    // Pass 2: the unlit side takes the lit side's albedo across the
    // terminator plane.
    let mut out = own.clone();
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if !inside[i] {
                continue;
            }
            let n = normal_at(at_disc[i]);
            let c = dot(n, sun);
            let lit = smooth(-0.05, 0.25, c);
            if lit >= 1.0 {
                continue;
            }
            let Some(src) = lit_source(&card, &own, (w, h), n, sun) else { continue };
            for k in 0..3 {
                out[i][k] = src[k] * (1.0 - lit) + own[i][k] * lit;
            }
            // Alpha is the disc's shape, not the art's: whole inside the
            // disc, so a texel mirrored from near the far limb does not
            // carry that limb's soft edge in; the limb keeps the picture's.
            let rho = at_disc[i];
            let inner = 1.0 - 2.0 / w.max(h) as f32;
            out[i][3] = if rho[0] * rho[0] + rho[1] * rho[1] < inner * inner { 1.0 } else { own[i][3].max(src[3]) };
        }
    }
    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    let albedo = out.iter().flat_map(|t| [q(t[0]), q(t[1]), q(t[2]), q(t[3])]).collect();
    Some(Phase { albedo, sun })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sphere part placed 30 radii out along +y, its card's
    /// right +x and up +z.
    fn moon() -> Placed {
        Placed {
            ring: false,
            centre: [0.0, 30.0, 0.0],
            radius: 1.0,
            axis: [0.0, 0.0, 1.0],
            half_width: 0.0,
            colour: [1.0; 3],
            frame: [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
            reach: 30.0,
            turn: [0.0; 4],
            moon: false,
        }
    }

    /// One quad card, `1.25` radii each way, its base map the whole picture.
    fn card_quad(b: &Placed) -> Vec<([[f32; 3]; 3], [[f32; 2]; 3])> {
        let extent = crate::sky_paint::sphere_extent(b, 1.0) * 1.25;
        let corner = |x: f32, y: f32| unit([x * extent, 1.0, y * extent]);
        let (a, bb, c, d) = (corner(-1.0, 1.0), corner(1.0, 1.0), corner(-1.0, -1.0), corner(1.0, -1.0));
        vec![([a, bb, c], [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]), ([bb, d, c], [[1.0, 0.0], [1.0, 1.0], [0.0, 1.0]])]
    }

    /// A picture of the disc as its own light paints it: uniform albedo
    /// `albedo` lit from `sun` (the card's frame).
    fn paint(b: &Placed, quad: &[([[f32; 3]; 3], [[f32; 2]; 3])], size: usize, albedo: f32, sun: [f32; 3]) -> Vec<u8> {
        let card = Card::new(b, quad);
        let mut out = vec![0u8; size * size * 4];
        for y in 0..size {
            for x in 0..size {
                let st = [(x as f32 + 0.5) / size as f32, (y as f32 + 0.5) / size as f32];
                let Some(rho) = card.to_rho(st) else { continue };
                if rho[0] * rho[0] + rho[1] * rho[1] > 1.0 {
                    continue;
                }
                let v = (albedo * shape(normal_at(rho), sun)).clamp(0.0, 1.0);
                let q = (v * 255.0 + 0.5) as u8;
                // Its dark side is the picture's transparent.
                let a = if q < 8 { 0 } else { 255 };
                out[(y * size + x) * 4..][..4].copy_from_slice(&[q, q, q, a]);
            }
        }
        out
    }

    /// The card maps a base map coordinate to its disc point and back, and
    /// the disc point is where the part's own triangles put it.
    #[test]
    fn the_card_maps_the_picture_to_the_disc_and_back() {
        let b = moon();
        let quad = card_quad(&b);
        let card = Card::new(&b, &quad);
        let middle = card.to_rho([0.5, 0.5]).expect("the middle of the card");
        assert!(middle[0].abs() < 1e-3 && middle[1].abs() < 1e-3, "{middle:?}");
        for st in [[0.3, 0.4], [0.7, 0.6], [0.5, 0.1], [0.9, 0.5]] {
            let rho = card.to_rho(st).unwrap();
            let back = card.to_st(rho).unwrap();
            assert!((back[0] - st[0]).abs() < 1e-3 && (back[1] - st[1]).abs() < 1e-3, "{st:?} {rho:?} {back:?}");
        }
        // The card's right is the disc's right, and its top the disc's up.
        assert!(card.to_rho([0.9, 0.5]).unwrap()[0] > 0.5);
        assert!(card.to_rho([0.5, 0.1]).unwrap()[1] > 0.5, "base map rows run down");
        assert!(card.to_rho([2.0, 2.0]).is_none());
    }

    /// The fit finds the sun a half-lit disc was painted under.
    #[test]
    fn the_painted_terminator_is_found() {
        let b = moon();
        let quad = card_quad(&b);
        let sun = unit([-0.95, 0.15, 0.1]);
        let size = 96;
        let rgba = paint(&b, &quad, size, 0.6, sun);
        let card = Card::new(&b, &quad);
        let mut samples = Vec::new();
        for y in (0..size).step_by(2) {
            for x in (0..size).step_by(2) {
                let t = &rgba[(y * size + x) * 4..][..4];
                if t[3] < 128 {
                    continue;
                }
                let rho = card.to_rho([(x as f32 + 0.5) / size as f32, (y as f32 + 0.5) / size as f32]).unwrap();
                if rho[0] * rho[0] + rho[1] * rho[1] <= 0.7 {
                    samples.push((normal_at(rho), f32::from(t[0]) / 255.0));
                }
            }
        }
        let found = fit_sun(&samples).expect("a sun");
        let angle = dot(found, sun).clamp(-1.0, 1.0).acos().to_degrees();
        assert!(angle < 6.0, "{angle} degrees off: {found:?}");
    }

    /// A half-lit disc comes out whole and even: the lit side keeps its
    /// albedo, the dark side takes the lit side's across the terminator,
    /// the disc is opaque all over, and the picture outside it is as it was.
    #[test]
    fn a_half_lit_disc_comes_out_whole_and_even() {
        let b = moon();
        let quad = card_quad(&b);
        let sun = unit([-0.95, 0.15, 0.1]);
        let size = 128;
        let rgba = paint(&b, &quad, size, 0.6, sun);
        let phase = build(&b, &quad, &rgba, (size as u32, size as u32)).expect("a painted phase");
        let card = Card::new(&b, &quad);
        let (mut lit, mut dark) = (Vec::new(), Vec::new());
        for y in 0..size {
            for x in 0..size {
                let t = &phase.albedo[(y * size + x) * 4..][..4];
                let rho = card.to_rho([(x as f32 + 0.5) / size as f32, (y as f32 + 0.5) / size as f32]).unwrap();
                let r2 = rho[0] * rho[0] + rho[1] * rho[1];
                if r2 > 0.9 * 0.9 {
                    continue;
                }
                assert!(t[3] >= 250, "the disc is whole at {rho:?}: alpha {}", t[3]);
                let c = dot(normal_at(rho), sun);
                if c > 0.35 {
                    lit.push(f32::from(t[0]) / 255.0);
                } else if c < -0.35 {
                    dark.push(f32::from(t[0]) / 255.0);
                }
            }
        }
        assert!(lit.len() > 500 && dark.len() > 500, "{} {}", lit.len(), dark.len());
        let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
        let spread = |v: &[f32]| (v.iter().map(|x| (x - mean(v)).powi(2)).sum::<f32>() / v.len() as f32).sqrt();
        assert!((mean(&lit) - 0.6).abs() < 0.03, "lit {}", mean(&lit));
        assert!((mean(&dark) - mean(&lit)).abs() < 0.04, "the dark side matches the lit: {} {}", mean(&dark), mean(&lit));
        assert!(spread(&lit) < 0.04 && spread(&dark) < 0.04, "even: {} {}", spread(&lit), spread(&dark));
        assert_eq!(phase.albedo.len(), rgba.len());
        let found = dot(phase.sun, sun).clamp(-1.0, 1.0).acos().to_degrees();
        assert!(found < 6.0, "{found}");
    }

    /// A picture whose texel at disc point `rho` holds `rho` itself (red and
    /// green, 0 to 1), so a sampled texel says where it was taken from.
    fn addressed(card: &Card<'_>, size: usize) -> Vec<[f32; 4]> {
        let mut own = vec![[0.0f32; 4]; size * size];
        for y in 0..size {
            for x in 0..size {
                if let Some(rho) = card.to_rho([(x as f32 + 0.5) / size as f32, (y as f32 + 0.5) / size as f32]) {
                    own[y * size + x] = [rho[0] * 0.5 + 0.5, rho[1] * 0.5 + 0.5, 0.0, 1.0];
                }
            }
        }
        own
    }

    /// The unlit side takes only a texel the picture shows, lit: with a sun
    /// from the side and behind the moon (the fitted sun of a crescent) the
    /// mirror image of a limb point is round the back, and the visible point
    /// at the same image position is itself dark. That texel is no source;
    /// the nearest lit one along the terminator's normal is.
    #[test]
    fn an_unseen_reflection_takes_a_lit_texel_the_picture_shows() {
        let b = moon();
        let quad = card_quad(&b);
        let card = Card::new(&b, &quad);
        let size = 128;
        let own = addressed(&card, size);
        let sun = unit([0.8, 0.0, -0.6]);
        let at = |rho: [f32; 2]| lit_source(&card, &own, (size, size), normal_at(rho), sun);
        // The left limb: the reflection is behind the visible hemisphere.
        let limb = normal_at([-0.97, 0.0]);
        assert!(limb[2] - 2.0 * dot(limb, sun) * sun[2] < 0.0, "its mirror image is unseen");
        let old = card.to_st([limb[0] - 2.0 * dot(limb, sun) * sun[0], 0.0]).expect("the old way took this texel");
        let old_rho = card.to_rho(old).unwrap();
        assert!(dot(normal_at(old_rho), sun) < 0.0, "which is dark: {old_rho:?}");
        let got = at([-0.97, 0.0]).expect("a lit texel");
        let (gx, gy) = ((got[0] - 0.5) * 2.0, (got[1] - 0.5) * 2.0);
        assert!(dot(normal_at([gx, gy]), sun) >= 0.25 && gx > 0.6, "taken from a lit texel at ({gx}, {gy})");
        // The middle of the disc: its mirror image faces the eye and is lit,
        // so it is the source.
        let middle = at([0.0, 0.0]).expect("the mirror image");
        assert!(((middle[0] - 0.5) * 2.0 - 0.96).abs() < 0.03, "{middle:?}");
        // No lit texel that way (the sun straight behind, no image
        // direction): none, and the texel keeps its own.
        assert!(lit_source(&card, &own, (size, size), normal_at([-0.5, 0.0]), unit([0.0, 0.0, -1.0])).is_none());
    }

    /// A moon lit from the side and behind has no dark patch: every disc
    /// texel with a lit texel to stand for it holds the lit albedo.
    #[test]
    fn a_sideways_lit_disc_has_no_dark_patch_left() {
        let b = moon();
        let quad = card_quad(&b);
        let sun = unit([0.9, 0.0, -0.3]);
        let size = 128;
        let rgba = paint(&b, &quad, size, 0.6, sun);
        let phase = build(&b, &quad, &rgba, (size as u32, size as u32)).expect("a painted phase");
        let card = Card::new(&b, &quad);
        let mut worst = 1.0f32;
        let mut n = 0;
        for y in 0..size {
            for x in 0..size {
                let rho = card.to_rho([(x as f32 + 0.5) / size as f32, (y as f32 + 0.5) / size as f32]).unwrap();
                if rho[0] * rho[0] + rho[1] * rho[1] > 0.75 * 0.75 || rho[1].abs() > 0.5 {
                    continue;
                }
                if dot(normal_at(rho), sun) < -0.35 {
                    worst = worst.min(f32::from(phase.albedo[(y * size + x) * 4]) / 255.0);
                    n += 1;
                }
            }
        }
        assert!(n > 300, "{n} dark texels");
        assert!(worst > 0.4, "the darkest unlit texel holds albedo {worst}");
    }

    /// A full disc, lit from the eye, is no painted phase: it is lit like the
    /// planet; and a picture of nothing is none.
    #[test]
    fn a_full_disc_is_no_painted_phase() {
        let b = moon();
        let quad = card_quad(&b);
        let size = 96;
        let rgba = paint(&b, &quad, size, 0.6, [0.0, 0.0, 1.0]);
        assert!(build(&b, &quad, &rgba, (size as u32, size as u32)).is_none());
        assert!(build(&b, &quad, &vec![0u8; size * size * 4], (size as u32, size as u32)).is_none());
    }
}
