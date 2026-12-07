//! Step 6 of the bake (docs/engine/native-render/lighting/gpu-lightmaps.md,
//! "The bake" and "The layout"): the paths' samples of a texel, summed in
//! f32 into the layers a page stores.
//!
//! A sample is radiance `L` along a cosine-distributed direction `w` in
//! the texel's tangent frame, so with `N` samples:
//!
//! - `ambient_c = pi * mean(L_c)`, the irradiance on the flat normal;
//! - `vec_c = g_c / ambient_c`, with `g_c = pi * mean(L_c * w / max(w.z, FLOOR))`,
//!   the gradient of the irradiance in the normal's neighbourhood
//!   (`E(n) = ambient * (1 + dot(vec, n - z))`, the layout's arm). The
//!   `FLOOR` bounds the weight of a grazing ray at a small bias. Stored
//!   `vec / SH_SCALE`, so snorm8 holds `|vec| <= SH_SCALE`; `w` is spare.
//!
//! `N` counts only the valid samples: a sample whose first hit was a back
//! face started inside a solid and is left out of every sum but the count
//! of them (Frostbite's texel validity, GDC 2018; Unity's backface
//! tolerance). A texel with over [`crate::finish::BURIED`] of its samples
//! on back faces is invalid, and `finish` fills it from its neighbours.
//!
//! The luminance of `pi * L` gives the standard error that decides when a
//! texel is done.
use crate::paths::{Sample, frame_of};
use crate::receivers::{NONE, Page};
use crate::{V3, add, dot, luminance, scale, unit};

/// Least samples before a texel can be done.
pub const MIN_SAMPLES: u32 = 4;
/// Bound on `1 / cos` in the gradient's weight.
pub const COSINE_FLOOR: f32 = 0.1;
/// The scale of the stored vectors: the layout's `s`.
pub const SH_SCALE: f32 = 4.0;

/// A texel's samples summed.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Sums {
    /// Samples taken, valid or not.
    n: u32,
    radiance: V3,
    /// `L_c * w / max(w.z, FLOOR)` per channel.
    flux: [V3; 3],
    /// Sum and sum of squares of the irradiance sample's luminance.
    lum: f64,
    lum2: f64,
    /// Samples whose first hit was a back face: in `n` and in no sum.
    back: u32,
}

impl Sums {
    /// The samples the sums hold.
    fn valid(&self) -> u32 {
        self.n - self.back
    }

    /// Over [`crate::finish::BURIED`] of the samples started inside a
    /// solid.
    fn invalid(&self) -> bool {
        self.n > 0 && self.back as f32 > crate::finish::BURIED * self.n as f32
    }
}

/// The bytes one texel's sums hold.
pub(crate) const SUMS_BYTES: usize = std::mem::size_of::<Sums>();

/// A page's texels as the paths come in.
#[derive(Clone, Debug)]
pub struct Accumulator {
    sums: Vec<Sums>,
    /// Per texel its row of `sums`, or [`NONE`]; `None` where every texel
    /// has a row ([`Accumulator::new`]).
    index: Option<Vec<u32>>,
    texels: usize,
}

/// The sun layer's inputs: the direction to it in world space and its
/// baked visibility at every texel, row-major.
#[derive(Clone, Copy, Debug)]
pub struct SunInput<'a> {
    pub direction: V3,
    pub visibility: &'a [f32],
}

/// A page's layers, ready for `level_packs::lightmap_bundle`: `ambient` for
/// `rgb9e5_pack`, `sh` and `sun` for `snorm8_pack`. An uncovered texel
/// is zero.
#[derive(Clone, Debug, PartialEq)]
pub struct BakedPage {
    pub ambient: Vec<[f32; 3]>,
    /// Red, green, blue: `[vec.x, vec.y, vec.z, 0] / SH_SCALE`, in `[-1, 1]`.
    pub sh: [Vec<[f32; 4]>; 3],
    /// The direction to the sun in the tangent frame, and its `V`.
    pub sun: Vec<[f32; 4]>,
    /// The share of each texel's samples whose first hit was a back face.
    pub buried: Vec<f32>,
    /// The variance of each texel's mean irradiance luminance (the square
    /// of [`Accumulator::standard_error`]); negative where it is not known
    /// (under two valid samples). The denoiser's luminance stop reads it
    /// ([`crate::denoise`]).
    pub variance: Vec<f32>,
    /// Samples taken over the page.
    pub samples: u64,
    /// `ambient` and the vectors are already filtered ([`crate::denoise`]):
    /// the GPU's paths filter on the device.
    pub denoised: bool,
}

impl Accumulator {
    pub fn new(texels: usize) -> Self {
        Self {
            sums: vec![Sums::default(); texels],
            index: None,
            texels,
        }
    }

    /// Sums for `page`'s covered texels only: the paths add to no other,
    /// and an uncovered texel reads as one with no samples.
    pub fn covered(page: &Page) -> Self {
        let mut rows = 0u32;
        let index: Vec<u32> = page
            .texels
            .iter()
            .map(|t| {
                if t.covered() {
                    rows += 1;
                    rows - 1
                } else {
                    NONE
                }
            })
            .collect();
        Self {
            sums: vec![Sums::default(); rows as usize],
            index: Some(index),
            texels: page.texels.len(),
        }
    }

    /// The bytes [`Accumulator::covered`] holds for a page of `texels`
    /// texels, `covered` of them covered.
    pub fn covered_bytes(texels: usize, covered: usize) -> usize {
        texels * 4 + covered * SUMS_BYTES
    }

    fn row(&self, i: usize) -> Option<usize> {
        match &self.index {
            None => Some(i),
            Some(index) => (index[i] != NONE).then_some(index[i] as usize),
        }
    }

    fn sum(&self, i: usize) -> Sums {
        self.row(i).map_or_else(Sums::default, |r| self.sums[r])
    }

    pub fn add(&mut self, i: usize, s: &Sample) {
        let r = self.row(i).expect("samples only for a texel with sums");
        add_to(&mut self.sums[r], s);
    }

    /// The rows of sums: with [`Accumulator::covered`], the covered
    /// texels' in page order.
    pub(crate) fn rows_mut(&mut self) -> &mut [Sums] {
        &mut self.sums
    }

    /// Samples taken, valid or not.
    pub fn count(&self, i: usize) -> u32 {
        self.sum(i).n
    }

    /// The irradiance on the flat normal so far, over the valid samples.
    pub fn ambient(&self, i: usize) -> V3 {
        let a = self.sum(i);
        if a.valid() == 0 {
            return [0.0; 3];
        }
        scale(a.radiance, std::f32::consts::PI / a.valid() as f32)
    }

    /// The share of the texel's samples that started inside a solid.
    pub fn buried(&self, i: usize) -> f32 {
        let a = self.sum(i);
        if a.n == 0 { 0.0 } else { a.back as f32 / a.n as f32 }
    }

    /// The standard error of the irradiance's luminance over the valid
    /// samples; infinite before two.
    pub fn standard_error(&self, i: usize) -> f32 {
        let a = self.sum(i);
        if a.valid() < 2 {
            return f32::INFINITY;
        }
        let n = a.valid() as f64;
        let mean = a.lum / n;
        let var = ((a.lum2 / n - mean * mean) * n / (n - 1.0)).max(0.0);
        (var / n).sqrt() as f32
    }

    /// The variance of the mean irradiance luminance: the standard error
    /// squared, negative where it is not known (under two valid samples).
    pub fn variance(&self, i: usize) -> f32 {
        let e = self.standard_error(i);
        if e.is_finite() { e * e } else { -1.0 }
    }

    /// The texel has [`MIN_SAMPLES`] and its standard error is within
    /// `bar`, or it has them and is invalid (`finish` fills it, so more
    /// samples change nothing). A negative bar is never met.
    pub fn done(&self, i: usize, bar: f32) -> bool {
        let a = self.sum(i);
        a.n >= MIN_SAMPLES && (a.invalid() || self.standard_error(i) <= bar)
    }

    /// The page's layers. `sun` is `None` for a page the sun does not
    /// light; its layer is then zero.
    pub fn finish(&self, page: &Page, sun: Option<SunInput>) -> BakedPage {
        let n = self.texels;
        let mut out = BakedPage {
            ambient: vec![[0.0; 3]; n],
            sh: std::array::from_fn(|_| vec![[0.0; 4]; n]),
            sun: vec![[0.0; 4]; n],
            buried: (0..n).map(|i| self.buried(i)).collect(),
            variance: (0..n).map(|i| self.variance(i)).collect(),
            samples: self.sums.iter().map(|s| u64::from(s.n)).sum(),
            denoised: false,
        };
        for i in 0..n {
            let texel = &page.texels[i];
            if !texel.covered() {
                continue;
            }
            let a = self.sum(i);
            let ambient = self.ambient(i);
            out.ambient[i] = ambient;
            for c in 0..3 {
                if a.valid() == 0 || !(ambient[c] > 1e-6) {
                    continue;
                }
                let g = scale(a.flux[c], std::f32::consts::PI / a.valid() as f32);
                let v = scale(g, 1.0 / (ambient[c] * SH_SCALE));
                out.sh[c][i] = [
                    v[0].clamp(-1.0, 1.0),
                    v[1].clamp(-1.0, 1.0),
                    v[2].clamp(-1.0, 1.0),
                    0.0,
                ];
            }
        }
        if let Some(s) = sun {
            out.sun = sun_layer(page, s);
        }
        out
    }
}

/// A sun's layer over `page`: its direction in each covered texel's
/// tangent frame and its visibility there; an uncovered texel is zero.
pub fn sun_layer(page: &Page, s: SunInput) -> Vec<[f32; 4]> {
    let d = unit(s.direction).unwrap_or([0.0, 0.0, 1.0]);
    page.texels
        .iter()
        .enumerate()
        .map(|(i, texel)| {
            if !texel.covered() {
                return [0.0; 4];
            }
            let (t, b, nrm) = frame_of(texel);
            let vis = s.visibility.get(i).copied().unwrap_or(0.0);
            [dot(d, t), dot(d, b), dot(d, nrm), vis]
        })
        .collect()
}

/// Adds sample `s` to sums `a`: [`Accumulator::add`]'s step.
pub(crate) fn add_to(a: &mut Sums, s: &Sample) {
    a.n += 1;
    if s.buried {
        a.back += 1;
        return;
    }
    a.radiance = add(a.radiance, s.radiance);
    let w = scale(s.dir, 1.0 / s.dir[2].max(COSINE_FLOOR));
    for c in 0..3 {
        a.flux[c] = add(a.flux[c], scale(w, s.radiance[c]));
    }
    let e = (std::f32::consts::PI * luminance(s.radiance)) as f64;
    a.lum += e;
    a.lum2 += e * e;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(radiance: f32, buried: bool) -> Sample {
        Sample {
            dir: [0.0, 0.0, 1.0],
            radiance: [radiance; 3],
            buried,
        }
    }

    /// Texel validity: a texel two of whose five samples started inside a
    /// wall keeps the mean of the other three, not a mean darkened by two
    /// zeros; one with three of five is invalid, and done.
    #[test]
    fn back_face_samples_are_left_out_of_the_mean() {
        let mut acc = Accumulator::new(2);
        for k in 0..5 {
            acc.add(0, &sample(1.0, k < 2));
            acc.add(1, &sample(1.0, k < 3));
        }
        let pi = std::f32::consts::PI;
        assert_eq!(acc.count(0), 5);
        assert!((acc.ambient(0)[0] - pi).abs() < 1e-5, "{:?}", acc.ambient(0));
        assert!((acc.buried(0) - 0.4).abs() < 1e-6);
        assert!(acc.buried(0) <= crate::finish::BURIED);
        assert!(acc.buried(1) > crate::finish::BURIED);
        // The valid samples agree exactly: no error.
        assert!(acc.standard_error(0) < 1e-6);
        assert!(acc.done(1, -1.0), "an invalid texel takes no more samples");
        assert!(!acc.done(0, -1.0));
    }
}
