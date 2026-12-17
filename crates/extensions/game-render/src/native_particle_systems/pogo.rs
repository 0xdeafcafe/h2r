//! A sealed frame mirrors live particles, with no survivors from the last
//! seal. Evaluate the same trajectories at the tick's age for every view.

use std::sync::{Arc, OnceLock};

use game_core::bounce_model::landing::GRAVITY;
use game_core::mode_hooks::{PogoImpact, PogoStyle};
use native_render::gpu::Image;
use native_render::particle_compute::Blend;
use native_render::particle_set::{Origin, SpriteBitmap, System};
use native_render::particle_system::{
    CURVE, Definition, GRADIENT, Held, Input, Property, Spawn, flag, orientation,
};

type Point = [f32; 3];

fn bitmap() -> Arc<SpriteBitmap> {
    static SOFT: OnceLock<Arc<SpriteBitmap>> = OnceLock::new();
    Arc::clone(SOFT.get_or_init(|| {
        const N: u32 = 48;
        let mut rgba = Vec::with_capacity((N * N * 4) as usize);
        for y in 0..N {
            for x in 0..N {
                let [u, v] = [x, y].map(|k| (2 * k + 1) as f32 / N as f32 - 1.0);
                let a = (1.0 - u * u - v * v).max(0.0).powi(3);
                rgba.extend([255, 255, 255, (255.0 * a).round() as u8]);
            }
        }
        Arc::new(SpriteBitmap {
            tag: 0,
            image: Image::from_rgba(N, N, rgba, vec![]),
        })
    }))
}

fn layer(style: PogoStyle, name: &str, blend: Blend, axis: bool, births: Vec<Spawn>) -> System {
    soft_layer(format!(r"fx\pogo\{}\{name}", style.id()), blend, axis, births)
}

pub(super) fn soft_layer(path: String, blend: Blend, axis: bool, births: Vec<Spawn>) -> System {
    let mut d = Definition::blank();
    d.flags = flag::FIXED_WINDOW | flag::PARTICLE_TINT;
    d.fixed_window = [0.0, 1.0, 0.0, 1.0];
    // Program 8 lays the long side along the instantaneous velocity.
    d.fixed_corners = if axis {
        [-1.0, -0.16, 1.0, 0.16]
    } else {
        [-1.0, -1.0, 1.0, 1.0]
    };
    d.look.orientation = if axis {
        orientation::AXIS
    } else {
        orientation::VIEW
    };
    d.look.edge_fade = if axis { 0.8 } else { 0.0 };
    d.held = Held::default();
    d.tint = [1.0; 4];
    d.colour.gradient = [[1.0; 4]; GRADIENT];
    // These two per-birth lanes carry world radius and opacity, both 0..1.
    let linear = std::array::from_fn(|i| i as f32 / (CURVE - 1) as f32);
    d.size = Property::curve(Input::Random0, linear);
    d.size_scale = 1.0;
    d.alpha = Property::curve(Input::Random1, linear);
    System {
        origin: Origin {
            tag: 0,
            path: Some(path),
            template: if blend == Blend::Alpha {
                "particle_alpha_blend"
            } else {
                "particle_additive"
            },
        },
        bitmap: bitmap(),
        definition: d,
        sprites: vec![],
        blend,
        births,
        first_person: None,
        born: None,
    }
}

fn sprite(
    id: u32,
    position: Point,
    age: f32,
    lifetime: f32,
    radius: f32,
    alpha: f32,
    [r, g, b]: [u8; 3],
) -> Spawn {
    Spawn {
        id,
        position,
        age,
        lifetime,
        tint: u32::from_le_bytes([r, g, b, 255]),
        random: [radius, alpha, 0.0, 0.0],
        ..Spawn::default()
    }
}

// Independent per-particle samples, so removing an expired mote never
// changes a survivor's trajectory.
fn noise(seed: u32, lane: u32) -> f32 {
    let mut x = seed.wrapping_add(lane.wrapping_mul(0x9e37_79b9));
    x = (x ^ (x >> 16)).wrapping_mul(0x7feb_352d);
    x = (x ^ (x >> 15)).wrapping_mul(0x846c_a68b);
    (x ^ (x >> 16)) as f32 / u32::MAX as f32
}

fn offset([x, y, z]: Point, angle: f32, radius: f32, lift: f32) -> Point {
    let (sin, cos) = angle.sin_cos();
    [x + cos * radius, y + sin * radius, z + lift]
}

pub(super) fn append(out: &mut Vec<System>, hit: PogoImpact) {
    let PogoImpact {
        style,
        floor,
        piston,
        strength,
        seed,
        age: t,
    } = hit;
    let scale = 0.78 + 0.32 * strength;
    let (core, halo, flash_life) = match style {
        PogoStyle::Unsc => ([255, 252, 236], [255, 166, 70], 0.105),
        PogoStyle::Covenant => ([188, 183, 255], [150, 48, 255], 0.22),
        PogoStyle::Forerunner => ([183, 251, 255], [50, 213, 244], 0.14),
    };
    let mut glow = Vec::new();
    if t < flash_life {
        let f = 1.0 - t / flash_life;
        let at = offset(floor, 0.0, 0.0, 0.045);
        glow.push(sprite(
            0,
            at,
            t,
            flash_life,
            0.36 * scale,
            0.60 * f * f,
            halo,
        ));
        glow.push(sprite(1, at, t, flash_life, 0.13 * scale * f, f, core));
    }
    if let Some(foot) = piston.filter(|_| t < 0.1) {
        let f = 1.0 - t / 0.1;
        for i in 0..5 {
            let s = i as f32 / 5.0;
            let at = offset(foot, 0.0, 0.0, -0.012 - 0.21 * s * f);
            if at[2] > floor[2] {
                glow.push(sprite(
                    2 + i,
                    at,
                    t,
                    0.1,
                    (0.078 - 0.046 * s) * scale,
                    f * (1.0 - s),
                    if i < 2 { core } else { halo },
                ));
            }
        }
    }

    let phase = noise(seed, 1) * std::f32::consts::TAU;
    match style {
        PogoStyle::Unsc => {
            let mut sparks = Vec::new();
            let mut dust = Vec::new();
            for i in 0..24 {
                let rand = |k: u32| noise(seed, 8 * i + k);
                let a = phase + i as f32 * 2.4 + 0.5 * rand(2);
                let speed = (0.68 + 1.75 * rand(3)) * scale;
                let up = 0.43 + 1.45 * rand(4);
                let life = 0.16 + 0.24 * rand(5);
                let z = 0.026 + up * t - 0.5 * GRAVITY * t * t;
                if t < life && z > 0.0 {
                    let f = 1.0 - t / life;
                    let at = offset(floor, a, 0.045 + speed * t, z);
                    let velocity = offset([0.0; 3], a, speed, up - GRAVITY * t);
                    let mut spark = sprite(
                        10 + i,
                        at,
                        t,
                        life,
                        (0.045 + 0.059 * rand(6)) * f.sqrt(),
                        f.sqrt(),
                        [255, (74.0 + 158.0 * f) as u8, (16.0 + 118.0 * f * f) as u8],
                    );
                    spark.axis = velocity;
                    spark.velocity = velocity;
                    sparks.push(spark);
                }
                // Dust creeps out under the fast metal, expanding as it loses opacity.
                if i < 9 && t < 0.5 {
                    let at = offset(
                        floor,
                        a,
                        0.05 + (0.22 + 0.23 * rand(7)) * (1.0 - (-5.0 * t).exp()),
                        0.026 + 0.17 * t,
                    );
                    dust.push(sprite(
                        40 + i,
                        at,
                        t,
                        0.5,
                        0.09 + 0.43 * t,
                        0.29 * (1.0 - 2.0 * t),
                        [177, 151, 118],
                    ));
                }
            }
            if !dust.is_empty() {
                out.push(layer(style, "dust", Blend::Alpha, false, dust));
            }
            if !sparks.is_empty() {
                out.push(layer(style, "sparks", Blend::Additive, true, sparks));
            }
        }
        PogoStyle::Covenant => {
            // Soft pockets of plasma peel upward and curl as they dissipate.
            for i in 0..14 {
                let d = noise(seed, 10 + i);
                let life = 0.26 + 0.22 * d;
                if t < life {
                    let u = t / life;
                    let a = phase + i as f32 * 2.4 + u * (1.1 - d);
                    let at = offset(
                        floor,
                        a,
                        (0.045 + (0.22 + 0.26 * d) * u.sqrt()) * scale,
                        0.05 + (0.09 + 0.32 * d) * u * u,
                    );
                    glow.push(sprite(
                        10 + i,
                        at,
                        t,
                        life,
                        0.095 + 0.10 * u,
                        0.49 * (1.0 - u),
                        if i % 4 == 0 { [84, 136, 255] } else { halo },
                    ));
                }
            }
        }
        PogoStyle::Forerunner => {
            // Six aligned triples. A tight cyan point leads each smaller echo.
            for i in 0..18 {
                let j = (i % 3) as f32;
                let life = 0.43 - 0.055 * j;
                if t < life {
                    let u = t / life;
                    let a = phase + (i / 3) as f32 * std::f32::consts::FRAC_PI_3;
                    let r = (0.08 + 0.42 * (1.0 - (1.0 - u).powi(3))) * (1.0 - 0.22 * j);
                    let at = offset(floor, a, r * scale, 0.034 + (0.22 - 0.068 * j) * u * u);
                    glow.push(sprite(
                        10 + i,
                        at,
                        t,
                        life,
                        0.042 - 0.008 * j,
                        0.97 * (1.0 - u * u),
                        if j == 0.0 { core } else { halo },
                    ));
                }
            }
        }
    }
    if !glow.is_empty() {
        out.push(layer(style, "impact", Blend::Additive, false, glow));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_render::particle_ranges::ranges;

    fn frame(style: PogoStyle, age: f32) -> Vec<System> {
        let mut out = super::super::retail(Vec::new(), 1);
        append(
            &mut out,
            PogoImpact {
                style,
                age,
                seed: 159,
                floor: [2., 3., 4.],
                strength: 0.8,
                piston: Some([2.4, 3., 5.]),
            },
        );
        out
    }

    #[test]
    fn empty_retail_frames_show_one_deterministic_burst_in_particle_ranges() {
        for style in PogoStyle::ALL {
            let first = frame(style, 0.);
            let repeated = frame(style, 0.);
            assert_eq!(first.len(), if style == PogoStyle::Unsc { 3 } else { 1 });
            assert_eq!(first.len(), repeated.len());
            for (a, b) in first.iter().zip(repeated.iter()) {
                assert_eq!(a.births, b.births);
                assert!(Arc::ptr_eq(&a.bitmap, &b.bitmap));
                assert!(a.first_person.is_none());
                assert!(
                    a.origin
                        .path
                        .as_ref()
                        .unwrap()
                        .starts_with(&format!(r"fx\pogo\{}\", style.id()))
                );
                let r = ranges(a, None);
                assert_eq!(r.invisible, 0);
                assert!(r.size.min > 0. && r.alpha.min > 0. && r.alpha.max <= 1.);
                assert_eq!(r.age.max, 0.);
                assert!(r.bbox[0][2] >= 4.);
            }
            let flash = first.last().unwrap();
            assert_eq!(flash.blend, Blend::Additive);
            assert!(ranges(flash, None).bbox[1][2] > 4.9, "posed exhaust");
            let later = frame(style, 0.15);
            assert!(!later.is_empty());
            for s in later {
                assert!(s.births.iter().all(|b| b.age > 0. && b.age < b.lifetime));
                assert!(
                    ranges(&s, None).bbox[1][2] < 4.5,
                    "only the floor burst remains"
                );
            }
            assert!(frame(style, 0.5).is_empty());
        }
    }

    #[test]
    fn hot_sparks_fall_cool_and_leave_only_dust() {
        let sparks = |t| {
            frame(PogoStyle::Unsc, t)
                .into_iter()
                .find(|s| s.definition.look.orientation == orientation::AXIS)
                .unwrap()
        };
        let first = sparks(0.);
        let later = sparks(0.12);
        for b in &later.births {
            let a = first.births.iter().find(|a| a.id == b.id).unwrap();
            assert!(b.axis[2] < a.axis[2]);
            assert_eq!(b.velocity, b.axis);
            let expected = a.position[2] + a.velocity[2] * b.age - 0.5 * GRAVITY * b.age * b.age;
            assert!((b.position[2] - expected).abs() < 1e-5);
            assert!(b.tint.to_le_bytes()[1] < a.tint.to_le_bytes()[1]);
        }
        let tail = frame(PogoStyle::Unsc, 0.43);
        assert_eq!(tail.len(), 1);
        assert_eq!(tail[0].blend, Blend::Alpha);
    }
}
