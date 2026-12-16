//! The light a Halo 2 object pass draws with on a Halo 3 level
//! (docs/games/h3/materials.md, "Halo 2 and Halo 1 objects"): the
//! engine's level-light seam (`engine::render::level_light`) answered from
//! the probe a Halo 3 part of the same object would be lit by.
//!
//! A converted Halo 3 level's `ltmp` names no lightmap bitmap, so Halo
//! 2's sample under an object counts the structure unlit and the record's
//! light has nothing to do with the level's: a converted Halo 1 weapon or
//! a Halo 2 object drew near white in one place and near black in
//! another, beside Halo 3 parts lit by their probe. Here the record takes
//! the probe ([`crate::probe::Probes::at_sphere`] of the body's sphere) at
//! the exposure the level's Halo 3 materials draw with.
//!
//! The fit (**S**, not retail: retail has no Halo 2 object on a Halo 3
//! level). The target is what a Halo 3 part shows for a white albedo
//! facing `n`, `D(n) = to_screen(E(n) / pi × exposure)` per channel
//! ([`probe_irradiance`], [`to_screen`]). Halo 2's
//! object pass draws `2 × base × (ambient + primary max(0, n·−p) +
//! secondary max(0, n·−s))`, `p`, `s` the ways the two lights travel. With
//! `d` the probe's dominant direction (towards the light), the record is
//! fitted at `n = d`, `n = −d` and the mean of four normals square to `d`:
//!
//! ```text
//! ambient   = D(side) / 2
//! primary   = max(D(d) − D(side), 0) / 2     travelling −d
//! secondary = max(D(−d) − D(side), 0) / 2    travelling  d
//! ```
//!
//! A gamma-2 base map times that light is the Halo 3 colour of the same
//! linear albedo where the tone curve is near its slope at black.

use engine::render::level_light::{LevelObjectLight, LiveObjects, ObjectLight};

use crate::probe::Probe;
use crate::reference::{LUMINANCE, probe_irradiance, to_screen};
use crate::world::Camera;

/// The installed Halo 3 level's probes as the Halo 2 object passes' light.
pub struct ProbeLight;

impl LevelObjectLight for ProbeLight {
    fn name(&self) -> &'static str {
        "h3-render: a Halo 3 level's object probes"
    }

    fn claims(&self) -> bool {
        crate::objects::level().is_some()
    }

    fn light(&self, centre: [f32; 3], radius: f32) -> Option<ObjectLight> {
        let level = crate::objects::level()?;
        Some(level_light(&level, centre, radius))
    }

    fn live_objects(&self) -> Option<LiveObjects> {
        let level = crate::objects::level()?;
        let bundle = level.bundle.as_deref()?;
        let sun = bundle.manifest.sky_sun?;
        let day = crate::day::Day::now(false)?;
        let light = native_render::sun_live::noted_light()?;
        let tint = light.moon.or_else(|| native_render::atmosphere::noted_tint().map(|t| t.light)).unwrap_or([1.0; 3]);
        let scale = native_render::sun_world::live_arm_strength(&light, native_render::sun_live::scale());
        let camera = crate::world::current_camera().unwrap_or_else(|| Camera::of(Some(bundle)));
        let fit = LiveFit {
            exposure: camera.exposure,
            from: day.from,
            ambient: day.tint,
            direct: sun.colour,
            to_light: light.to_light,
            tint: tint.map(|v| v * scale),
        };
        let pick = crate::bundles::now(level.ours.is_some());
        Some(Box::new(move |centre, radius| fit.sample(&level.probes_of(pick).at_sphere(centre, radius))))
    }
}

/// Same linear terms as the live sky shader for a probe. Take the positive
/// display increment of the live ray as the primary, keeping the
/// opposite fill and the unshadowed front's ambient out of the PCF key.
struct LiveFit {
    exposure: f32,
    from: [f32; 3],
    ambient: [f32; 3],
    direct: [f32; 3],
    to_light: [f32; 3],
    tint: [f32; 3],
}

impl LiveFit {
    fn sample(&self, probe: &Probe) -> ObjectLight {
        let indirect = |n| -> [f32; 3] {
            let e = probe_irradiance(*probe, n);
            let stored = crate::lights::bounded_stored_sun(probe, n, self.from, true, self.direct);
            std::array::from_fn(|k| (e[k] - stored[k]) * self.ambient[k])
        };
        let screen = |e: f32| to_screen(e / std::f32::consts::PI * self.exposure);
        let away = self.to_light.map(|x| -x);
        let front = indirect(self.to_light);
        let back = indirect(away);
        let ambient = front.map(|e| screen(e) * 0.5);
        let over = |k: usize, e: f32| (screen(e) * 0.5 - ambient[k]).max(0.0);
        ObjectLight {
            ambient,
            primary: std::array::from_fn(|k| over(k, front[k] + self.direct[k] * self.tint[k])),
            primary_direction: away,
            secondary: std::array::from_fn(|k| over(k, back[k])),
            secondary_direction: self.to_light,
        }
    }
}

fn level_light(level: &crate::objects::Level, centre: [f32; 3], radius: f32) -> ObjectLight {
    let probe = level.probes().at_sphere(centre, radius);
    let camera = crate::world::current_camera().unwrap_or_else(|| Camera::of(level.bundle.as_deref()));
    of_probe(&probe, camera.exposure)
}

/// The projected shadow uses the same cached sphere probe and display
/// exposure as the object. Without probe data keep the host's own light.
pub fn tile_direct_share(centre: [f32; 3], radius: f32) -> Option<f32> {
    let level = crate::objects::level()?;
    level.bundle.as_ref()?;
    Some(direct_share(&level_light(&level, centre, radius)))
}

/// Facing the key the opposite fill contributes zero, so the fitted
/// display luminance is ambient plus primary. Only primary is occluded.
/// The receiver applies its own cosine and the caster its own fade.
fn direct_share(light: &ObjectLight) -> f32 {
    let lum = |rgb: [f32; 3]| (0..3).map(|k| rgb[k] * LUMINANCE[k]).sum::<f32>();
    let key = lum(light.primary);
    let total = key + lum(light.ambient);
    if total > 0.0 && total.is_finite() { (key / total).clamp(0.0, 1.0) } else { 0.0 }
}

/// What a Halo 3 part shows for a white albedo facing unit `n`, lit by
/// `probe` at `exposure`: the target of [`of_probe`].
pub fn display(probe: &Probe, exposure: f32, n: [f32; 3]) -> [f32; 3] {
    probe_irradiance(*probe, n).map(|e| to_screen(e / std::f32::consts::PI * exposure))
}

/// The probe's dominant direction, towards the light: the luminance of
/// `(−L11, −L1-1, L10)` normalised, as retail makes it; up when the probe
/// has no band 1.
pub fn dominant(probe: &Probe) -> [f32; 3] {
    let lum = |k: usize| (0..3).map(|c| probe[k][c] * LUMINANCE[c]).sum::<f32>();
    let raw = [-lum(3), -lum(1), lum(2)];
    let len = (raw[0] * raw[0] + raw[1] * raw[1] + raw[2] * raw[2]).sqrt();
    if len.is_finite() && len > 1e-6 { raw.map(|v| v / len) } else { [0.0, 0.0, 1.0] }
}

/// Halo 2's record light for `probe` at `exposure` (the module's fit).
pub fn of_probe(probe: &Probe, exposure: f32) -> ObjectLight {
    let d = dominant(probe);
    let away = d.map(|v| -v);
    let (u, v) = square_to(d);
    let sides = [u, v, u.map(|x| -x), v.map(|x| -x)].map(|n| display(probe, exposure, n));
    let side: [f32; 3] = std::array::from_fn(|c| sides.iter().map(|s| s[c]).sum::<f32>() / 4.0);
    let bright = display(probe, exposure, d);
    let dark = display(probe, exposure, away);
    let over = |a: [f32; 3]| -> [f32; 3] { std::array::from_fn(|c| 0.5 * (a[c] - side[c]).max(0.0)) };
    ObjectLight {
        ambient: side.map(|x| 0.5 * x),
        primary: over(bright),
        primary_direction: away,
        secondary: over(dark),
        secondary_direction: d,
    }
}

/// Light imported parts from the same record as the host object's other
/// parts when the loaded world has no directional lightmap probes.
pub fn record_probe(record: Option<&frame_scene::Lighting>) -> Probe {
    let Some(record) = record else { return crate::probe::white() };
    let rgb = |at| record.vector(at).map(f32::from_bits);
    let light = ObjectLight {
        ambient: rgb(0x10),
        primary: rgb(0x30),
        primary_direction: rgb(0x3c),
        secondary: rgb(0x48),
        secondary_direction: rgb(0x54),
    };
    fit_record(light).unwrap_or_else(crate::probe::white)
}

// Convert the record's half-range display colours back through the object
// camera's tone curve. For y = 1.5 x - 0.5 x³, x = 2 sin(asin(y) / 3).
// Approximate each clamped cosine by (t + t²) / 2. The first band keeps
// both directions. The shader reconstructs band two along their dominant
// direction, so the fit is closest for a single key and a dim fill.
fn fit_record(light: ObjectLight) -> Option<Probe> {
    let exposure = Camera::of(None).exposure;
    let energy = |c: f32| {
        let y = (2.0 * c).clamp(0.0, 1.0).powi(2);
        2.0 * (y.asin() / 3.0).sin() * std::f32::consts::PI / exposure
    };
    let valid = |rgb: [f32; 3]| rgb.iter().all(|v| v.is_finite() && *v >= 0.0);
    if !valid(light.ambient) || !valid(light.primary) || !valid(light.secondary)
        || [light.ambient, light.primary, light.secondary].into_iter().flatten().all(|c| c == 0.0)
    {
        return None;
    }
    let mut sh = [[0.0; 4]; 4];
    for (k, ambient) in light.ambient.into_iter().enumerate() {
        sh[0][k] = energy(ambient) / 0.886_227;
    }
    for (rgb, travel) in [(light.primary, light.primary_direction), (light.secondary, light.secondary_direction)] {
        let length = travel.iter().map(|v| v * v).sum::<f32>().sqrt();
        if !length.is_finite() || length < 1e-5 { continue; }
        let [x, y, z] = travel.map(|v| -v / length);
        for k in 0..3 {
            let delta = energy(light.ambient[k] + rgb[k]) - energy(light.ambient[k]);
            sh[0][k] += delta / (6.0 * 0.886_227);
            let first = delta / (2.0 * 1.023_328);
            sh[1][k] -= y * first;
            sh[2][k] += z * first;
            sh[3][k] -= x * first;
            sh[k][3] += delta / (3.0 * 0.3125);
        }
    }
    Some(sh)
}

/// Two unit vectors square to unit `d` and to each other.
fn square_to(d: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let a = if d[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
    let cross = |p: [f32; 3], q: [f32; 3]| [p[1] * q[2] - p[2] * q[1], p[2] * q[0] - p[0] * q[2], p[0] * q[1] - p[1] * q[0]];
    let u = cross(d, a);
    let len = (u[0] * u[0] + u[1] * u[1] + u[2] * u[2]).sqrt();
    let u = u.map(|x| x / len);
    (u, cross(d, u))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The light the record draws on a white base at `n`: Halo 2's pass,
    /// `2 × (ambient + primary max(0, n·−p) + secondary max(0, n·−s))`.
    fn drawn(l: &ObjectLight, n: [f32; 3]) -> [f32; 3] {
        let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let p = dot(n, l.primary_direction.map(|x| -x)).max(0.0);
        let s = dot(n, l.secondary_direction.map(|x| -x)).max(0.0);
        std::array::from_fn(|c| 2.0 * (l.ambient[c] + l.primary[c] * p + l.secondary[c] * s))
    }

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4)
    }

    #[test]
    fn record_probe_matches_the_host_on_lit_side_and_back_faces() {
        let mut light = ObjectLight {
            ambient: [0.09, 0.12, 0.14],
            primary: [0.24, 0.21, 0.18],
            primary_direction: [0.0, 0.0, -1.0],
            secondary: [0.03, 0.05, 0.07],
            secondary_direction: [0.0, 0.0, 1.0],
        };
        let probe = fit_record(light).unwrap();
        for n in [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0]] {
            let shown = display(&probe, Camera::of(None).exposure, n);
            assert!(shown.into_iter().zip(drawn(&light, n)).all(|(a,b)| (a-b).abs() < 0.001));
        }
        light.ambient[0] = f32::NAN;
        assert!(fit_record(light).is_none());
        assert_eq!(record_probe(None), crate::probe::white());
    }

    /// A probe lit from above (positive `L10`) over a dim fill.
    fn from_above() -> Probe {
        [[0.6, 0.55, 0.5, 0.0], [0.0; 4], [0.4, 0.38, 0.35, 0.0], [0.0; 4]]
    }

    #[test]
    fn a_probe_lit_from_above_gives_a_primary_travelling_down_that_draws_its_top_and_sides() {
        let probe = from_above();
        let l = of_probe(&probe, 1.0);
        assert!(close(l.primary_direction, [0.0, 0.0, -1.0]), "{:?}", l.primary_direction);
        assert!(close(l.secondary_direction, [0.0, 0.0, 1.0]));
        let up = [0.0, 0.0, 1.0];
        let down = [0.0, 0.0, -1.0];
        assert!(close(drawn(&l, up), display(&probe, 1.0, up)), "the top: {:?} against {:?}", drawn(&l, up), display(&probe, 1.0, up));
        assert!(close(drawn(&l, [1.0, 0.0, 0.0]), display(&probe, 1.0, [1.0, 0.0, 0.0])), "a side");
        // The underside is darker than the side, so no secondary: the
        // pass draws it at the ambient, at least what Halo 3 shows.
        assert_eq!(l.secondary, [0.0; 3]);
        assert!((0..3).all(|c| drawn(&l, down)[c] >= display(&probe, 1.0, down)[c] - 1e-4));
        assert!(l.primary.iter().all(|&c| c > 0.0));
    }

    /// The blown-out weapon: whatever the probe, no channel of the light
    /// the pass draws passes what a white Halo 3 part shows, which the
    /// tone curve keeps at or under 1.
    #[test]
    #[allow(clippy::approx_constant)] // 0.7071 is a hand-written test normal, not the constant
    fn the_drawn_light_never_passes_white() {
        for exposure in [0.25, 1.0, 4.0, 64.0] {
            let l = of_probe(&from_above(), exposure);
            for n in [[0.0, 0.0, 1.0], [0.0, 0.0, -1.0], [1.0, 0.0, 0.0], [0.0, 0.7071, 0.7071]] {
                assert!(drawn(&l, n).iter().all(|&c| c <= 1.0 + 1e-4), "exposure {exposure}, n {n:?}: {:?}", drawn(&l, n));
            }
        }
    }

    /// A probe of band 0 alone lights every side alike: the ambient only.
    #[test]
    fn a_probe_with_no_direction_is_ambient_alone() {
        let probe = crate::probe::white();
        let l = of_probe(&probe, 1.0);
        assert_eq!(dominant(&probe), [0.0, 0.0, 1.0]);
        assert_eq!(direct_share(&l), 0.0, "a fallback axis is not a light");
        assert!(close(l.primary, [0.0; 3]), "{:?}", l.primary);
        assert!(close(l.secondary, [0.0; 3]), "{:?}", l.secondary);
        let expected = display(&probe, 1.0, [0.0, 0.0, 1.0]).map(|x| 0.5 * x);
        assert!(close(l.ambient, expected), "{:?} against {expected:?}", l.ambient);
    }

    #[test]
    fn live_key_replaces_the_projected_ray_and_follows_the_casting_light() {
        // A +Z unit ray in all three SH bands over a flat indirect term.
        let mut probe = [[0.0; 4]; 4];
        probe[0] = [0.5 + 0.2820948; 4];
        probe[2] = [0.4886025; 4];
        for row in &mut probe[..3] {
            row[3] = 1.0;
        }
        let x = [1.0, 0.0, 0.0];
        let z = [0.0, 0.0, 1.0];
        let mut fit = LiveFit {
            exposure: 1.0,
            from: z,
            ambient: [0.5; 3],
            direct: [1.0; 3],
            to_light: x,
            tint: [0.25, 0.125, 0.0],
        };
        let shown = |e: f32| to_screen(e / std::f32::consts::PI);
        let fill = 0.886227 * 0.5 * 0.5;
        for n in [x, z] {
            fit.to_light = n;
            let record = fit.sample(&probe);
            assert_eq!(record.primary_direction, n.map(|v| -v));
            assert!(close(drawn(&record, n), fit.tint.map(|c| shown(fill + c))));
            assert!(close(drawn(&record, n.map(|v| -v)), [shown(fill); 3]));
            assert!(close(record.ambient.map(|c| c * 2.0), [shown(fill); 3]));
            assert!(direct_share(&record) > 0.0);
        }
        fit.tint = [0.0; 3];
        let dark = fit.sample(&probe);
        assert_eq!(direct_share(&dark), 0.0);
        assert!(close(drawn(&dark, z), [shown(fill); 3]));
    }

    #[test]
    fn a_flat_probe_accepts_direct_light_without_losing_its_indirect_term() {
        let probe = crate::probe::white();
        let n = [0.0, 0.0, -1.0];
        let fit = LiveFit {
            exposure: 0.25,
            from: [0.0, 0.0, 1.0],
            ambient: [1.0; 3],
            direct: [0.75; 3],
            to_light: n,
            tint: [1.0; 3],
        };
        let record = fit.sample(&probe);
        assert!(close(record.ambient, of_probe(&probe, fit.exposure).ambient));
        assert!(record.primary.iter().all(|&x| x > 0.0));
        assert!(close(record.secondary, [0.0; 3]));
    }

    #[test]
    fn full_shadow_preserves_the_fitted_ambient_luminance() {
        let light = of_probe(&from_above(), 1.0);
        let share = direct_share(&light);
        assert!(share > 0.0 && share < 1.0);
        let luma = |v: [f32; 3]| (0..3).map(|k| v[k] * LUMINANCE[k]).sum::<f32>();
        let lit = luma(drawn(&light, [0.0, 0.0, 1.0]));
        let side = luma(drawn(&light, [1.0, 0.0, 0.0]));
        assert!((lit * (1.0 - share) - side).abs() < 1e-5);
        assert_eq!(direct_share(&of_probe(&[[0.0; 4]; 4], 1.0)), 0.0);
    }

    /// The light follows the level's exposure: a darker camera draws the
    /// object darker, as it draws the level's own parts.
    #[test]
    fn a_lower_exposure_draws_the_object_darker() {
        let bright = of_probe(&from_above(), 1.0);
        let dim = of_probe(&from_above(), 0.25);
        let up = [0.0, 0.0, 1.0];
        assert!((0..3).all(|c| drawn(&dim, up)[c] < drawn(&bright, up)[c]));
    }

    /// Light from the side: the dominant direction follows band 1's
    /// luminance (`−L11` is +x).
    #[test]
    fn the_dominant_direction_is_band_ones_luminance() {
        let probe = [[0.5, 0.5, 0.5, 0.0], [0.0; 4], [0.0; 4], [-0.3, -0.3, -0.3, 0.0]];
        assert!(close(dominant(&probe), [1.0, 0.0, 0.0]));
        assert!(close(of_probe(&probe, 1.0).primary_direction, [-1.0, 0.0, 0.0]));
    }
}
