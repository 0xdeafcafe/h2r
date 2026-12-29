//! Halo 1's and Halo 2's water as styles, made here from code and drawn: the
//! simulation has no use for either.

use level_packs::texture_pack::Texture;
use level_packs::water_pack::{Layout, Look, param as q};

use super::cube_direction;
use crate::h2::{self, Bump, H1Water, Reflection, Shader};

/// One sine of a bump: its wave vector in cycles a tile, its height and
/// its phase in table steps.
#[derive(Clone, Copy, Debug)]
pub(super) struct Sine {
    k: [i32; 2],
    height: f32,
    phase: usize,
}

/// A bump of `side` from `sines`: the signed slopes (minus the gradient,
/// over its bound, times `strength`) biased 128 in red and green, as a
/// `V8U8` bump decodes. Each sine has whole cycles across the tile and is
/// read from a table of `side` steps by whole indices, so the bump tiles
/// and is the same bytes on every run.
pub(super) fn bump(side: u32, sines: &[Sine], strength: f32) -> Bump {
    let n = side as usize;
    let table: Vec<f32> = (0..n).map(|i| (i as f32 * std::f32::consts::TAU / n as f32).sin()).collect();
    let bound: f32 = sines.iter().map(|s| s.height * std::f32::consts::TAU * s.k[0].abs().max(s.k[1].abs()) as f32).sum::<f32>() * 0.5;
    let byte = |d: f32| (128.0 + 127.0 * (d * strength).clamp(-1.0, 1.0)).round() as u8;
    let mut rgba = Vec::with_capacity(n * n * 4);
    for y in 0..side as i64 {
        for x in 0..side as i64 {
            let mut g = [0.0f32; 2];
            for s in sines {
                let i = (i64::from(s.k[0]) * x + i64::from(s.k[1]) * y + s.phase as i64).rem_euclid(n as i64) as usize;
                let cos = table[(i + n / 4) % n];
                g[0] += s.height * std::f32::consts::TAU * s.k[0] as f32 * cos;
                g[1] += s.height * std::f32::consts::TAU * s.k[1] as f32 * cos;
            }
            rgba.extend([byte(-g[0] / bound), byte(-g[1] / bound), 128, 255]);
        }
    }
    Bump { side, rgba }
}

/// A sky for a cube: colours linear, the sun's direction (world, z up),
/// how tight its glow is (the cosine where it starts) and its colour.
struct Sky {
    zenith: [f32; 3],
    horizon: [f32; 3],
    ground: [f32; 3],
    sun: [f32; 3],
    glow_from: f32,
    sun_colour: [f32; 3],
}

fn unit(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-6);
    v.map(|c| c / l)
}

/// `sky`'s six faces of `side`, one after another, opaque (the Halo 1 and
/// 2 looks' cut makes all of a cube sky), each texel the square root of
/// its linear colour (the shader squares a cube's).
fn sky_faces(side: u32, sky: &Sky) -> Vec<u8> {
    let sun = unit(sky.sun);
    let mut out = Vec::with_capacity((6 * side * side * 4) as usize);
    for face in 0..6 {
        for y in 0..side {
            for x in 0..side {
                let d = unit(cube_direction(face, x, y, side));
                let mix = |a: [f32; 3], b: [f32; 3], t: f32| -> [f32; 3] { std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t) };
                let c = if d[2] >= 0.0 { mix(sky.horizon, sky.zenith, d[2].powf(0.5)) } else { mix(sky.horizon, sky.ground, (-d[2] * 4.0).min(1.0)) };
                let cos = d[0] * sun[0] + d[1] * sun[1] + d[2] * sun[2];
                let glow = ((cos - sky.glow_from) / (1.0 - sky.glow_from)).clamp(0.0, 1.0).powi(2);
                let c: [f32; 3] = std::array::from_fn(|i| (c[i] + sky.sun_colour[i] * glow).clamp(0.0, 1.0).sqrt());
                out.extend([c[0], c[1], c[2], 1.0].map(|v| (v * 255.0).round() as u8));
            }
        }
    }
    out
}

/// Moves every map `look` names to `first_key + slot`, and the textures
/// with it.
fn rekey(look: &mut Look, textures: &mut [Texture], first_key: u64) {
    let mut moved = Vec::new();
    for (slot, m) in look.maps.iter_mut().enumerate() {
        if m.layout != Layout::None {
            moved.push((m.key, first_key + slot as u64));
            m.key = first_key + slot as u64;
        }
    }
    for t in textures {
        if let Some(&(_, new)) = moved.iter().find(|(old, _)| *old == t.key) {
            t.key = new;
        }
    }
}

/// The Halo 1 preset's ripple bump: broad, soft, crossing swells; the
/// four layers add the fine motion.
pub(super) const H1_SINES: [Sine; 6] = [
    Sine { k: [1, 2], height: 1.0, phase: 0 },
    Sine { k: [3, -1], height: 0.7, phase: 40 },
    Sine { k: [-2, 3], height: 0.55, phase: 77 },
    Sine { k: [4, 3], height: 0.35, phase: 12 },
    Sine { k: [-5, 2], height: 0.25, phase: 101 },
    Sine { k: [6, -5], height: 0.15, phase: 63 },
];
/// The Halo 1 tint seen through the water, linear (**S**: the swat's
/// base map is a tint over a teal lake).
const H1_TINT: [f32; 3] = [0.05, 0.14, 0.15];
/// How much of the water covers what is behind it (the bank alpha over a
/// constant depth of [`H1_DEPTH`]).
pub(super) const H1_COVER: f32 = 0.62;
const H1_DEPTH: f32 = 1.0;

pub(super) fn halo1(first_key: u64) -> (Look, Vec<Texture>, [f32; 9]) {
    let preset = h1_render::preset_water_ripples();
    let [angle, velocity, scale] = preset.root;
    let shader = Shader {
        name: "halo1".to_owned(),
        h1: Some(H1Water {
            root: Some([angle, velocity, scale]),
            ripples: preset.ripples,
            ..H1Water::default()
        }),
        tile: [scale, scale],
        bump: Some(bump(128, &H1_SINES, 0.8)),
        reflection: Some(Reflection::Cube {
            side: 32,
            faces: sky_faces(32, &Sky { zenith: [0.16, 0.28, 0.46], horizon: [0.55, 0.68, 0.72], ground: [0.12, 0.13, 0.11], sun: [-0.4, 0.55, 0.73], glow_from: 0.9, sun_colour: [0.35, 0.33, 0.28] }),
        }),
    };
    let mut look = h2::look_of(&shader, 0);
    let mut textures = h2::textures_of(&shader, 0);
    // Halo 1 blends its water over the scene; it bends nothing.
    look.options.refraction = 0;
    look.options.bank_alpha = 1;
    let p = &mut look.params;
    p[q::SLOPE_RANGE..q::SLOPE_RANGE + 2].copy_from_slice(&[1.4, 1.4]);
    p[q::WATER_COLOR_PURE..q::WATER_COLOR_PURE + 3].copy_from_slice(&H1_TINT);
    p[q::WATERCOLOR_COEFFICIENT] = 1.0;
    p[q::REFLECTION_COEFFICIENT] = 0.85;
    p[q::FRESNEL_COEFFICIENT] = 0.3;
    p[q::BANKALPHA_INFLUENCE_DEPTH] = H1_DEPTH / H1_COVER;
    rekey(&mut look, &mut textures, first_key);
    (look, textures, [0.0, H1_DEPTH, 0.0, 0.0, 0.0, 0.0, 0.5, 0.5, 0.0])
}

/// The Halo 2 preset's bump: tighter, crossing pool ripples.
pub(super) const H2_SINES: [Sine; 8] = [
    Sine { k: [3, 1], height: 1.0, phase: 0 },
    Sine { k: [-2, 4], height: 0.9, phase: 91 },
    Sine { k: [5, -3], height: 0.6, phase: 170 },
    Sine { k: [1, -6], height: 0.55, phase: 33 },
    Sine { k: [7, 4], height: 0.4, phase: 211 },
    Sine { k: [-8, 3], height: 0.3, phase: 57 },
    Sine { k: [10, -7], height: 0.2, phase: 140 },
    Sine { k: [-4, -11], height: 0.15, phase: 9 },
];

pub fn halo2(first_key: u64, slopes: Option<Bump>) -> (Look, Vec<Texture>, [f32; 9]) {
    let shader = Shader {
        name: "halo2".to_owned(),
        h1: None,
        tile: [2.5, 2.5],
        bump: Some(slopes.unwrap_or_else(|| bump(256, &H2_SINES, 0.45))),
        reflection: Some(Reflection::Cube {
            side: 32,
            faces: sky_faces(32, &Sky { zenith: [0.18, 0.27, 0.45], horizon: [0.80, 0.66, 0.50], ground: [0.16, 0.12, 0.09], sun: [0.7, -0.3, 0.25], glow_from: 0.85, sun_colour: [0.6, 0.45, 0.25] }),
        }),
    };
    let mut look = h2::look_of(&shader, 0);
    let mut textures = h2::textures_of(&shader, 0);
    rekey(&mut look, &mut textures, first_key);
    (look, textures, [0.0; 9])
}

