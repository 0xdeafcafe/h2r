//! The light of the live terrain patches
//! (docs/engine/native-render/objects/native-objects-programs.md, "Terrain
//! patches"): a patch is lit by the level's own lightmap under it, so new
//! ground reads as part of the level.
//!
//! ```text
//! patch corners + centre ──ask──> engine::render::ground_light ──> the object light pass
//!        (5 points)                                               (one ray down a point)
//!   lightmap texel L, base map texel B  <──────answers──────────────┘
//!   blended across the patch a vertex:  own = 2 L        (the level's pass: surface x L x 2)
//!                                       own = 2 L x 2 B  (a detail picture: the level's base x 2)
//!   models.wgsl:  base map x own x (ambient + diffuse x facing / level ground's facing)
//! ```
//!
//! Until a point is answered, and where no ray reaches the level, the
//! patch's other points stand in; with none it draws the default
//! ([`DEFAULT_LIGHT`], the base map whole).

use std::collections::HashMap;

use agent::hot::patches::{Light as Report, Patch};
use engine::render::ground_light::GroundSample;
use native_render::model_gpu::{self, Lighting};
use sim_collision::patches::{CELLS, SAMPLES};

/// The share of a sample's light that does not follow the patch's slope:
/// level ground draws `ambient + diffuse`, a slope facing away the ambient.
pub const AMBIENT_SHARE: f32 = 0.5;
/// The lightmap texel a point with no sample takes, in the page's units:
/// times two it draws the base map whole.
pub const DEFAULT_LIGHT: [f32; 3] = [0.5; 3];
/// The base map texel a point with no sample takes: times two, no tint.
pub const DEFAULT_ALBEDO: [f32; 3] = [0.5; 3];
/// How far under the patch's surface a point's ray starts, so it passes the
/// patch itself and finds the level's ground below.
pub const START_BELOW: f32 = 0.05;
/// A point with no answer is asked again once it has moved this far in z.
const ASK_AGAIN: f32 = 0.5;

/// The grid samples a patch's light is taken at: its four corners (shared
/// with its neighbours, so they agree along an edge), then its centre.
pub const POINTS: [(usize, usize); 5] = [(0, 0), (CELLS, 0), (0, CELLS), (CELLS, CELLS), (CELLS / 2, CELLS / 2)];

/// The world points of [`POINTS`], each [`START_BELOW`] the surface.
pub fn points(p: &Patch) -> [[f32; 3]; 5] {
    POINTS.map(|(c, r)| {
        let at = p.grid.corner(c, r);
        [at[0], at[1], at[2] - START_BELOW]
    })
}

/// What a point's sample is, as far as it is known.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Slot {
    /// Asked at this z, not answered.
    Asked(f32),
    /// Answered for this z.
    Answered(f32, Option<GroundSample>),
}

/// The samples of one map's points, by their x and y.
#[derive(Debug, Default)]
pub struct Samples {
    map: Option<String>,
    at: HashMap<(u32, u32), Slot>,
    rev: u64,
}

fn key(p: [f32; 3]) -> (u32, u32) {
    (p[0].to_bits(), p[1].to_bits())
}

impl Samples {
    /// The samples are `map`'s: another map's are dropped.
    pub fn for_map(&mut self, map: Option<&str>) {
        if self.map.as_deref() != map {
            self.map = map.map(str::to_owned);
            self.at.clear();
            self.rev += 1;
        }
    }

    /// Takes the sampler's answers. An answer for a point never asked is
    /// another map's and is dropped.
    pub fn note(&mut self, answers: &[([f32; 3], Option<GroundSample>)]) {
        for (point, sample) in answers {
            if let Some(slot) = self.at.get_mut(&key(*point)) {
                *slot = Slot::Answered(point[2], *sample);
                self.rev += 1;
            }
        }
    }

    /// The points of `p` to ask for: those never asked, and those answered
    /// with nothing whose z has moved since.
    pub fn wanted(&mut self, p: &Patch) -> Vec<[f32; 3]> {
        let mut out = Vec::new();
        for point in points(p) {
            let ask = match self.at.get(&key(point)) {
                None => true,
                Some(Slot::Answered(z, None)) => (z - point[2]).abs() > ASK_AGAIN,
                Some(_) => false,
            };
            if ask {
                self.at.insert(key(point), Slot::Asked(point[2]));
                out.push(point);
            }
        }
        out
    }

    /// The samples of `p`'s points, in [`POINTS`] order.
    pub fn of(&self, p: &Patch) -> [Option<GroundSample>; 5] {
        points(p).map(|point| match self.at.get(&key(point)) {
            Some(Slot::Answered(_, sample)) => *sample,
            _ => None,
        })
    }

    /// Counts every answer and every map change: the patches' models are
    /// built again when it moves.
    pub fn rev(&self) -> u64 {
        self.rev
    }
}

/// A patch's light at its five points, every point filled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PatchLight {
    /// The lightmap texel at each of [`POINTS`], the page's units.
    pub light: [[f32; 3]; 5],
    /// The level's base map texel at each.
    pub albedo: [[f32; 3]; 5],
    /// How many of the five are the level's own; the rest stand in.
    pub samples: usize,
}

fn mean(of: impl Iterator<Item = [f32; 3]>) -> Option<[f32; 3]> {
    let (mut sum, mut n) = ([0.0f32; 3], 0usize);
    for c in of {
        for k in 0..3 {
            sum[k] += c[k];
        }
        n += 1;
    }
    (n > 0).then(|| sum.map(|v| v / n as f32))
}

impl PatchLight {
    /// The light of `samples`: a point with none takes the mean of the
    /// others, and with none at all the default.
    pub fn of(samples: [Option<GroundSample>; 5]) -> Self {
        let light = mean(samples.iter().flatten().map(|s| s.light)).unwrap_or(DEFAULT_LIGHT);
        let albedo = mean(samples.iter().flatten().map(|s| s.albedo)).unwrap_or(DEFAULT_ALBEDO);
        Self {
            light: samples.map(|s| s.map_or(light, |s| s.light)),
            albedo: samples.map(|s| s.map_or(albedo, |s| s.albedo)),
            samples: samples.iter().flatten().count(),
        }
    }

    /// `sample` or `default`.
    pub fn source(&self) -> &'static str {
        if self.samples > 0 { "sample" } else { "default" }
    }

    /// What the patch's own light multiplies its base map by at `(u, v)`
    /// (0 to 1 across the patch): twice the lightmap texel, as the level's
    /// pass draws its surface, and for a `detail` picture twice the level's
    /// base map texel too, as the level's pass tints its detail.
    pub fn own(&self, u: f32, v: f32, detail: bool) -> [f32; 3] {
        let light = blend(&self.light, u, v);
        if !detail {
            return light.map(|l| 2.0 * l);
        }
        let albedo = blend(&self.albedo, u, v);
        std::array::from_fn(|k| 2.0 * light[k] * 2.0 * albedo[k])
    }

    /// What `world.patches` says of the patch under `lighting`, at half
    /// range as an object's lighting record is (0.5 draws the base map
    /// whole): level ground takes `ambient + primary`.
    pub fn report(&self, lighting: &Lighting) -> Report {
        let light = mean(self.light.iter().copied()).unwrap_or(DEFAULT_LIGHT);
        let albedo = mean(self.albedo.iter().copied()).unwrap_or(DEFAULT_ALBEDO);
        Report {
            source: self.source(),
            samples: self.samples,
            light,
            albedo,
            ambient: std::array::from_fn(|k| light[k] * lighting.ambient[k]),
            primary: light.map(|l| l * lighting.diffuse),
            direction: lighting.direction.map(|d| -d),
        }
    }
}

/// The value at `(u, v)` of five points: the corners' bilinear blend, and
/// the centre's difference from it fading to nothing at the edges, so an
/// edge depends on its two corners alone and neighbours meet. Never below 0.
pub fn blend(points: &[[f32; 3]; 5], u: f32, v: f32) -> [f32; 3] {
    let (u, v) = (u.clamp(0.0, 1.0), v.clamp(0.0, 1.0));
    let bump = 16.0 * u * (1.0 - u) * v * (1.0 - v);
    std::array::from_fn(|k| {
        let [a, b, c, d, centre] = points.map(|p| p[k]);
        let flat = (a * (1.0 - u) + b * u) * (1.0 - v) + (c * (1.0 - u) + d * u) * v;
        (flat + (centre - (a + b + c + d) / 4.0) * bump).max(0.0)
    })
}

/// The light a vertex of `p`'s model, in the mesh's order (`r * 65 + c`):
/// `light`'s own at each sample, with the tint where the cell at the
/// sample draws a material `detail` says is a detail picture.
pub fn vertex_lights(p: &Patch, light: &PatchLight, detail: &dyn Fn(&str) -> bool) -> Vec<[u8; 4]> {
    let tinted: Vec<bool> = p.materials.iter().take(4).map(|m| detail(m)).collect();
    let mut out = Vec::with_capacity(SAMPLES * SAMPLES);
    for r in 0..SAMPLES {
        for c in 0..SAMPLES {
            let k = p.cell_material(c.min(CELLS - 1), r.min(CELLS - 1));
            let own = light.own(c as f32 / CELLS as f32, r as f32 / CELLS as f32, tinted.get(k).copied().unwrap_or(false));
            out.push(model_gpu::vertex_light(own));
        }
    }
    out
}

/// The group's light: the sample's ambient share, and the rest following
/// the slope under the light that casts (`to_sun`, the model path's
/// default direction where the world has none) at `strength` (the live
/// light's over the level's own sun: 1 but under Lighting Dynamic).
pub fn lighting(to_sun: Option<[f32; 3]>, strength: f32) -> Lighting {
    let strength = if strength.is_finite() { strength.clamp(0.0, 2.0) } else { 1.0 };
    Lighting {
        ambient: [AMBIENT_SHARE; 3],
        direction: to_sun.unwrap_or(Lighting::DEFAULT.direction),
        diffuse: (1.0 - AMBIENT_SHARE) * strength,
    }
}

/// The live light's strength over the level's own sun: under Lighting
/// Dynamic the light that casts now (the sun's disc fade, or the moon's
/// share) at the live scale, as the world's sun arm takes it
/// (`sun_world::live_arm_strength`,
/// docs/engine/native-render/lighting/day-night.md); 1 under every other
/// lighting and where no light is noted.
pub fn live_strength() -> f32 {
    if !native_render::sun_world::receive_enabled() {
        return 1.0;
    }
    native_render::sun_live::noted_light()
        .map_or(1.0, |l| native_render::sun_world::live_arm_strength(&l, native_render::sun_live::scale()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    use sim_collision::patches::Grid;

    fn patch(at: [i32; 2], heights: Vec<u16>, materials: &[&str]) -> Patch {
        Patch {
            id: "p".into(),
            grid: Arc::new(Grid::new(at, 0, heights, [0; 64]).unwrap()),
            materials: materials.iter().map(|m| (*m).to_owned()).collect(),
            weights: None,
            solid: true,
            reveal: 1.0,
        }
    }

    fn flat() -> Patch {
        patch([0, 0], vec![0; SAMPLES * SAMPLES], &["a"])
    }

    fn sample(light: [f32; 3], albedo: [f32; 3]) -> GroundSample {
        GroundSample { normal: [0.0, 0.0, 1.0], albedo, light }
    }

    fn near(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5)
    }

    #[test]
    fn a_flat_patch_under_a_known_sample_draws_the_levels_lit_colour() {
        // The level's pass draws its surface times the lightmap texel times
        // two; a flat patch's base map takes the same factor.
        let l = [0.44, 0.42, 0.31];
        let light = PatchLight::of([Some(sample(l, [0.9, 0.8, 0.7])); 5]);
        assert_eq!((light.samples, light.source()), (5, "sample"));
        let sun = [0.5, 0.3, 0.812];
        let lighting = lighting(Some(sun), 1.0);
        for (u, v) in [(0.0, 0.0), (0.5, 0.5), (0.3, 0.9), (1.0, 1.0)] {
            let drawn = model_gpu::lit(&lighting, [0.0, 0.0, 1.0], Some(light.own(u, v, false)));
            assert!(near(drawn, l.map(|c| 2.0 * c)), "({u}, {v}): {drawn:?}");
        }
        // A detail picture takes the level's base map texel times two as
        // well: the level's own tint of its detail.
        let tinted = model_gpu::lit(&lighting, [0.0, 0.0, 1.0], Some(light.own(0.5, 0.5, true)));
        assert!(near(tinted, [2.0 * 0.44 * 1.8, 2.0 * 0.42 * 1.6, 2.0 * 0.31 * 1.4]), "{tinted:?}");
        // The stream holds it at half range: what the GPU decodes is within
        // a step of 255.
        let stored = model_gpu::vertex_light(light.own(0.5, 0.5, false));
        assert_eq!(stored, [112, 107, 79, 255]);
    }

    #[test]
    fn a_slope_facing_the_sun_is_brighter_than_one_facing_away() {
        let light = PatchLight::of([Some(sample([0.4; 3], [0.5; 3])); 5]);
        let lighting = lighting(Some([0.6, 0.0, 0.8]), 1.0);
        let s = std::f32::consts::FRAC_1_SQRT_2;
        let own = light.own(0.5, 0.5, false);
        let level = model_gpu::lit(&lighting, [0.0, 0.0, 1.0], Some(own))[0];
        let towards = model_gpu::lit(&lighting, [s, 0.0, s], Some(own))[0];
        let away = model_gpu::lit(&lighting, [-s, 0.0, s], Some(own))[0];
        assert!(towards > level && level > away, "{towards} {level} {away}");
        assert!(away >= 2.0 * 0.4 * AMBIENT_SHARE - 1e-6, "never under the ambient share");
    }

    #[test]
    fn a_patch_with_no_sample_draws_the_default_and_a_missing_point_takes_the_others() {
        let none = PatchLight::of([None; 5]);
        assert_eq!((none.samples, none.source()), (0, "default"));
        assert!(near(none.own(0.2, 0.7, false), [1.0; 3]), "the base map whole");
        assert!(near(none.own(0.2, 0.7, true), [1.0; 3]), "and no tint");
        let a = sample([0.2; 3], [0.5; 3]);
        let b = sample([0.6; 3], [0.5; 3]);
        let some = PatchLight::of([Some(a), None, Some(b), None, None]);
        assert_eq!(some.samples, 2);
        for (got, want) in some.light.iter().zip([0.2, 0.4, 0.6, 0.4, 0.4]) {
            assert!(near(*got, [want; 3]), "{:?}", some.light);
        }
    }

    #[test]
    fn the_blend_is_the_corners_along_an_edge_and_the_centre_in_the_middle() {
        let p = [[0.0; 3], [1.0; 3], [2.0; 3], [3.0; 3], [9.0; 3]];
        assert!(near(blend(&p, 0.0, 0.0), [0.0; 3]) && near(blend(&p, 1.0, 0.0), [1.0; 3]));
        assert!(near(blend(&p, 0.0, 1.0), [2.0; 3]) && near(blend(&p, 1.0, 1.0), [3.0; 3]));
        assert!(near(blend(&p, 0.5, 0.5), [9.0; 3]), "the centre's own");
        assert!(near(blend(&p, 0.25, 0.0), [0.25; 3]), "an edge is its two corners alone");
        assert!(near(blend(&p, 1.0, 0.5), [2.0; 3]));
        let dark = [[0.0; 3], [0.0; 3], [0.0; 3], [0.0; 3], [-1.0; 3]];
        assert_eq!(blend(&dark, 0.5, 0.5), [0.0; 3], "never below 0");
    }

    #[test]
    fn neighbours_share_their_corner_points_and_ask_each_once() {
        let (west, east) = (flat(), patch([1, 0], vec![0; SAMPLES * SAMPLES], &["a"]));
        assert_eq!(points(&west)[1], points(&east)[0], "the shared corner");
        assert_eq!(points(&west)[4], [16.0, 16.0, -START_BELOW]);
        let mut s = Samples::default();
        s.for_map(Some("coagulation"));
        assert_eq!(s.wanted(&west).len(), 5);
        assert_eq!(s.wanted(&east).len(), 3, "two corners are the neighbour's");
        assert!(s.wanted(&west).is_empty(), "asked once");
        assert_eq!(s.of(&west), [None; 5]);
        let rev = s.rev();
        let lit = sample([0.3; 3], [0.5; 3]);
        s.note(&[(points(&west)[1], Some(lit)), (points(&west)[4], None), ([999.0, 0.0, 0.0], Some(lit))]);
        assert_eq!(s.rev(), rev + 2, "an answer for a point never asked is dropped");
        assert_eq!(s.of(&west)[1], Some(lit));
        assert_eq!(s.of(&east)[0], Some(lit), "the neighbour reads the same sample");
        assert!(s.wanted(&west).is_empty(), "a point with no light is not asked again where it stands");
        // Raised, the point with no light is asked again; a lit one is kept.
        let raised = patch([0, 0], vec![1024; SAMPLES * SAMPLES], &["a"]);
        assert_eq!(s.wanted(&raised), [points(&raised)[4]]);
        assert_eq!(s.of(&raised)[1], Some(lit));
        s.for_map(Some("lockout"));
        assert_eq!(s.of(&west), [None; 5], "another map's samples are dropped");
    }

    #[test]
    fn a_vertex_takes_its_cells_tint_and_the_stream_is_one_a_sample() {
        let mut p = patch([0, 0], vec![0; SAMPLES * SAMPLES], &["rock", "grass"]);
        let mut w = vec![0u8; CELLS * CELLS * 4];
        for r in 0..CELLS {
            for c in 0..CELLS {
                w[(r * CELLS + c) * 4 + usize::from(c >= 32)] = 255;
            }
        }
        p.weights = Some(Arc::new(w));
        let light = PatchLight::of([Some(sample([0.25; 3], [0.75, 0.5, 0.25])); 5]);
        let lights = vertex_lights(&p, &light, &|m| m == "grass");
        assert_eq!(lights.len(), SAMPLES * SAMPLES);
        assert_eq!(lights[0], [64, 64, 64, 255], "rock: twice the texel, at half range");
        assert_eq!(lights[SAMPLES - 1], [96, 64, 32, 255], "grass: the level's base map texel times two as well");
        assert_eq!(lights[SAMPLES * SAMPLES - 1], [96, 64, 32, 255], "the far edge takes the last cell's");
    }

    #[test]
    fn the_group_light_sums_to_one_on_level_ground_and_follows_the_live_strength() {
        let day = lighting(Some([0.0, 0.6, 0.8]), 1.0);
        assert_eq!(day.direction, [0.0, 0.6, 0.8]);
        assert!((day.ambient[0] + day.diffuse - 1.0).abs() < 1e-6);
        let night = lighting(Some([0.0, 0.6, 0.8]), 0.0);
        assert_eq!((night.ambient, night.diffuse), ([AMBIENT_SHARE; 3], 0.0), "the ambient share stays");
        assert_eq!(lighting(None, f32::NAN), lighting(None, 1.0));
        assert_eq!(lighting(None, 1.0).direction, Lighting::DEFAULT.direction);
        assert_eq!(lighting(None, 9.0).diffuse, (1.0 - AMBIENT_SHARE) * 2.0, "held to twice the sun");
    }

    #[test]
    fn the_report_is_at_half_range_and_names_the_way_the_light_travels() {
        let light = PatchLight::of([Some(sample([0.4, 0.3, 0.2], [0.6; 3])); 5]);
        let r = light.report(&lighting(Some([0.0, 0.6, 0.8]), 1.0));
        assert_eq!((r.source, r.samples), ("sample", 5));
        assert!(near(r.light, [0.4, 0.3, 0.2]) && near(r.albedo, [0.6; 3]));
        assert!(near(r.ambient, [0.2, 0.15, 0.1]) && near(r.primary, [0.2, 0.15, 0.1]));
        assert_eq!(r.direction, [0.0, -0.6, -0.8], "from the light to the ground, as an object's record has it");
        let none = PatchLight::of([None; 5]).report(&lighting(None, 1.0));
        assert_eq!((none.source, none.samples, none.light), ("default", 0, DEFAULT_LIGHT));
    }
}
