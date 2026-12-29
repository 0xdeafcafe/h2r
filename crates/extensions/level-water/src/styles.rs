//! Water presets for placed water (docs/engine/native-render/water.md,
//! "Presets"): a Halo 1, a Halo 2 and a Halo 3 look on the shared water
//! shader, so a level of any game can lay water that reads as each game's.
//! Halo 1's and 2's maps are made here from code. Halo 3's are the player's
//! own, and made in code where they are not imported ([`Pictures`]).
//!
//! | Preset | Look | What sets it apart |
//! |---|---|---|
//! | `halo1` | `h2::look_of` of a Halo 1 shader (the converted `swat`'s path) | four ripple layers scrolling across each other (`h1_render::preset_water_ripples` through `h2::h1_slopes`); no refraction: a tinted body seen through at a fixed alpha (bank alpha by depth over a constant depth), as Halo 1 blends its water; the cube by the look's Fresnel; never a planar mirror |
//! | `halo2` | `h2::look_of` of a Halo 2 pool shader | a clear body: the scene behind moved by the bump (`texbem`, refraction 2), the cube by Halo 2's linear Fresnel ramp; no waves, no colour |
//! | `halo3` | `h3_water::looks::LAST_RESORT` | Last Resort's own settings: displaced, animated waves, slope array main, aux and detail, foam on the crests and at the shore, a body nothing is seen through, the cube with a sun spot |
//!
//! [`make`] keys a preset's maps `first_key + slot` (`water_pack::map`),
//! inside the 16 keys the caller reserves for it, and answers the nine
//! water values every vertex of a placed surface takes.

use h3_water::Pictures;
use h3_water::looks::LAST_RESORT;
use level_packs::texture_pack::Texture;
use level_packs::water_pack::{Layout, Look, param as q};

use crate::h2::{self, Bump, H1Water, Reflection, Shader};

/// The keys a preset may use from its first: one per map slot, at most.
pub const KEYS: u64 = 16;

/// The preset `id` (`halo1`, `halo2`, `halo3`): its look, the textures its
/// maps name (keyed from `first_key`, under `first_key + KEYS`), and the
/// water values of every vertex, with every map made in code. `None` for
/// another id.
pub fn make(id: &str, first_key: u64) -> Option<(Look, Vec<Texture>, [f32; 9])> {
    make_from(id, first_key, &mut Pictures::none())
}

/// [`make`], with Halo 3's maps from `pictures`.
pub fn make_from(id: &str, first_key: u64, pictures: &mut Pictures) -> Option<(Look, Vec<Texture>, [f32; 9])> {
    let made = match id {
        "halo1" => halo1(first_key),
        "halo2" => halo2(first_key, None),
        "halo3" => halo3(first_key, pictures),
        _ => return None,
    };
    debug_assert!(made.0.maps.iter().filter(|m| m.layout != Layout::None).all(|m| m.key.wrapping_sub(first_key) < KEYS));
    Some(made)
}

/// One sine of a bump: its wave vector in cycles a tile, its height and
/// its phase in table steps.
#[derive(Clone, Copy, Debug)]
struct Sine {
    k: [i32; 2],
    height: f32,
    phase: usize,
}

/// A bump of `side` from `sines`: the signed slopes (minus the gradient,
/// over its bound, times `strength`) biased 128 in red and green, as a
/// `V8U8` bump decodes. Each sine has whole cycles across the tile and is
/// read from a table of `side` steps by whole indices, so the bump tiles
/// and is the same bytes on every run.
fn bump(side: u32, sines: &[Sine], strength: f32) -> Bump {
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

/// The direction of cube face `face` (+x -x +y -y +z -z) at texel `(x, y)`.
pub(crate) fn cube_direction(face: usize, x: u32, y: u32, side: u32) -> [f32; 3] {
    let s = 2.0 * (x as f32 + 0.5) / side as f32 - 1.0;
    let t = 2.0 * (y as f32 + 0.5) / side as f32 - 1.0;
    match face {
        0 => [1.0, -t, -s],
        1 => [-1.0, -t, s],
        2 => [s, 1.0, t],
        3 => [s, -1.0, -t],
        4 => [s, -t, 1.0],
        _ => [-s, -t, -1.0],
    }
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
const H1_SINES: [Sine; 6] = [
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
const H1_COVER: f32 = 0.62;
const H1_DEPTH: f32 = 1.0;

fn halo1(first_key: u64) -> (Look, Vec<Texture>, [f32; 9]) {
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
const H2_SINES: [Sine; 8] = [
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

fn halo3(first_key: u64, pictures: &mut Pictures) -> (Look, Vec<Texture>, [f32; 9]) {
    let mut placed = LAST_RESORT.placed(first_key, pictures);
    placed.look.name = "halo3".to_owned();
    (placed.look, placed.textures, placed.water)
}

#[cfg(test)]
mod tests {
    use super::*;
    use level_packs::texture_pack::{self, Curve};
    use level_packs::water_pack;

    /// The curve every preset map is stored in (the shader squares the cube
    /// itself; the rest are linear).
    const CURVE: Curve = Curve::Linear;

    const IDS: [&str; 3] = ["halo1", "halo2", "halo3"];

    fn all(first_key: u64) -> Vec<(Look, Vec<Texture>, [f32; 9])> {
        IDS.iter().map(|id| make(id, first_key).unwrap()).collect()
    }

    #[test]
    fn only_the_three_games_have_a_preset() {
        assert!(make("halo4", 0).is_none());
        assert!(make("", 0).is_none());
        assert_eq!(all(0).iter().map(|(l, ..)| l.name.as_str()).collect::<Vec<_>>(), IDS);
    }

    /// Every map a look names is one of its textures under the reserved
    /// keys, every texture is named, and the textures are whole levels a
    /// texture pack writes and reads back.
    #[test]
    fn the_maps_are_the_textures_under_the_reserved_keys() {
        let first = u64::MAX - KEYS + 1;
        for (look, textures, water) in all(first) {
            assert!(water.iter().all(|v| v.is_finite()));
            assert!(look.params.iter().all(|v| v.is_finite()), "{}", look.name);
            let named: Vec<u64> = look.maps.iter().filter(|m| m.layout != Layout::None).map(|m| m.key).collect();
            assert!(!named.is_empty());
            for k in &named {
                assert!(k.wrapping_sub(first) < KEYS, "{}: key {k:#x}", look.name);
                assert_eq!(textures.iter().filter(|t| t.key == *k).count(), 1, "{}: key {k:#x}", look.name);
            }
            for t in &textures {
                assert!(named.contains(&t.key), "{}: texture {:#x} unnamed", look.name, t.key);
                assert_eq!(t.height % t.width, 0);
                assert_eq!(t.levels[0].len(), (t.width * t.height * 4) as usize);
                assert_eq!(t.levels.len(), t.width.trailing_zeros() as usize + 1, "mips down to a texel a slice");
                assert_eq!(t.curve, CURVE);
            }
            for (slot, m) in look.maps.iter().enumerate() {
                let t = textures.iter().find(|t| t.key == m.key);
                match m.layout {
                    Layout::Cube => assert_eq!(t.map(|t| t.height / t.width), Some(6), "slot {slot}"),
                    Layout::Flat => assert_eq!(t.map(|t| t.height / t.width), Some(1), "slot {slot}"),
                    _ => {}
                }
            }
            texture_pack::Pack { structure_checksum: 1, textures: textures.clone() }.check().unwrap();
            let water_pack = water_pack::Pack { looks: vec![look.clone()], ..Default::default() };
            assert_eq!(water_pack::Pack::parse(&water_pack.to_bytes().unwrap()).unwrap(), water_pack);
        }
    }

    /// The same key gives the same bytes; another key moves only the keys.
    #[test]
    fn the_presets_are_deterministic() {
        assert_eq!(all(32), all(32));
        for ((a, ta, _), (b, tb, _)) in all(0).iter().zip(all(16).iter()) {
            assert_eq!(a.params, b.params);
            assert_eq!(ta.iter().map(|t| &t.levels).collect::<Vec<_>>(), tb.iter().map(|t| &t.levels).collect::<Vec<_>>());
            assert!(tb.iter().all(|t| t.key >= 16));
        }
    }

    /// Each preset draws through what is its game's: Halo 1 crossing ripple
    /// layers, a cube only, a blended body; Halo 2 the fixed bump offset on
    /// a clear still body; Halo 3 displaced waves, foam and the depth-lost
    /// refraction.
    #[test]
    fn each_preset_uses_its_games_features() {
        let looks = all(0);
        let (h1, h2, h3) = (&looks[0], &looks[1], &looks[2]);
        let weights = |l: &Look| (0..q::LAYERS).filter(|k| l.params[q::LAYER + k * q::LAYER_FLOATS + 6] > 0.0).count();
        let scrolls: Vec<[f32; 2]> = (0..q::LAYERS).map(|k| {
            let at = q::LAYER + k * q::LAYER_FLOATS + 4;
            [h1.0.params[at], h1.0.params[at + 1]]
        }).collect();

        assert!(h1.0.options.cube_reflection && h1.0.options.refraction == 0 && h1.0.options.bank_alpha == 1);
        assert_eq!(weights(&h1.0), 4, "four ripple layers");
        assert!(scrolls.windows(2).all(|w| w[0] != w[1]), "the layers scroll apart");
        let cover = h1.2[1] / h1.0.params[q::BANKALPHA_INFLUENCE_DEPTH];
        assert!((cover - H1_COVER).abs() < 1e-5 && cover < 1.0, "the body is seen through");
        assert_eq!(h1.2[0], 0.0, "no waves displace");

        assert!(!h2.0.options.cube_reflection && h2.0.options.refraction == h2::REFRACTION_FIXED);
        assert_eq!(weights(&h2.0), 0);
        assert_eq!(h2.0.params[q::WATERCOLOR_COEFFICIENT], 0.0, "a clear body");
        assert_eq!(h2.2, [0.0; 9]);
        assert_eq!(h2.0.maps[water_pack::map::DISPLACEMENT].layout, Layout::None);

        assert_eq!((h3.0.options.refraction, h3.0.options.foam), (1, 3));
        assert!(h3.2[0] > 0.0 && h3.0.params[q::TIME_WARP_PERIOD] > 0.0, "waves displace and move");
        assert_eq!(h3.0.maps[water_pack::map::DISPLACEMENT].layout, Layout::Array);
        assert!(h3.0.params[q::WATER_MURKINESS] > 0.0);

        for (i, a) in looks.iter().enumerate() {
            for b in &looks[i + 1..] {
                assert_ne!(a.0.options, b.0.options, "{} and {}", a.0.name, b.0.name);
                assert_ne!(a.0.params, b.0.params);
            }
        }
    }

    /// The bumps are not flat and tile: across the seam the slope changes no
    /// more than between any two neighbours inside.
    #[test]
    fn the_bumps_tile_and_carry_ripples() {
        for (sines, side) in [(&H1_SINES[..], 128u32), (&H2_SINES[..], 256)] {
            let b = bump(side, sines, 1.0);
            let at = |x: u32, y: u32, c: usize| i32::from(b.rgba[((y * side + x) * 4) as usize + c]);
            let mut inside = 0;
            let mut seam = 0;
            for y in 0..side {
                for c in 0..2 {
                    seam = seam.max((at(side - 1, y, c) - at(0, y, c)).abs()).max((at(y, side - 1, c) - at(y, 0, c)).abs());
                    for x in 1..side {
                        inside = inside.max((at(x, y, c) - at(x - 1, y, c)).abs()).max((at(y, x, c) - at(y, x - 1, c)).abs());
                    }
                }
            }
            assert!(seam <= inside, "seam {seam} inside {inside}");
            let reds: Vec<u8> = b.rgba.chunks_exact(4).map(|t| t[0]).collect();
            assert!(reds.iter().max().unwrap() - reds.iter().min().unwrap() > 150, "the slopes fill the range");
        }
    }

    /// The skies differ: Halo 2's horizon is warm, Halo 1's cool, and every
    /// cube texel is opaque (all sky, no sun spot, for the looks' cut of 1).
    #[test]
    fn the_skies_are_each_games() {
        let looks = all(0);
        let horizon = |l: &(Look, Vec<Texture>, [f32; 9])| -> [u8; 4] {
            let t = l.1.iter().find(|t| t.key == l.0.maps[water_pack::map::ENVIRONMENT].key).unwrap();
            // Face +x, its middle: the horizon.
            let at = ((t.width / 2) * t.width + t.width / 2) as usize * 4;
            [t.levels[0][at], t.levels[0][at + 1], t.levels[0][at + 2], t.levels[0][at + 3]]
        };
        let (h1, h2) = (horizon(&looks[0]), horizon(&looks[1]));
        assert!(h2[0] > h2[2], "Halo 2's horizon is warm: {h2:?}");
        assert!(h1[2] >= h1[0], "Halo 1's horizon is cool: {h1:?}");
        for l in &looks[..2] {
            let t = l.1.iter().find(|t| t.key == l.0.maps[water_pack::map::ENVIRONMENT].key).unwrap();
            assert!(t.levels[0].chunks_exact(4).all(|p| p[3] == 255));
            assert_eq!(l.0.params[q::SUNSPOT_CUT], 1.0);
        }
    }
}
