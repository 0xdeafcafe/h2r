//! Coverage masks: the alpha test the GPU tracer runs
//! (gpu-lightmaps.md, "The bake", step 1), and the same test on the CPU as
//! a [`Cutout`], so `Bvh::closest` and the tracer answer one question.
//!
//! A material is solid, empty or a mask of `width` by `height` texels that
//! repeats every unit of the material's UV. A hit at `uv` reads texel
//! `(x, y)` with `x = min(floor(fract(u) * width), width - 1)`, nearest,
//! where `fract(u) = u - floor(u)`; `trace.wgsl`'s `covers` is the same
//! arithmetic.
use crate::Cutout;

/// [`Masks::materials`] row `[kind, first bit, width, height]`: covers
/// everywhere.
pub const SOLID: u32 = 0;
/// Covers nowhere: rays always pass.
pub const EMPTY: u32 = 1;
/// Covers where its bit is set.
pub const MASK: u32 = 2;

/// One material's coverage.
#[derive(Clone, Debug, PartialEq)]
pub enum Coverage {
    Solid,
    Empty,
    /// Row-major, `v` rows of `u` texels; `covered.len() == width * height`.
    Mask {
        width: u32,
        height: u32,
        covered: Vec<bool>,
    },
}

impl Coverage {
    /// `f` sampled at each texel's centre of a `width` by `height` grid
    /// over one UV unit. A grid that is all covered or all clear is
    /// [`Coverage::Solid`] or [`Coverage::Empty`].
    pub fn sample(width: u32, height: u32, f: impl Fn([f32; 2]) -> bool) -> Self {
        let (width, height) = (width.max(1), height.max(1));
        let covered: Vec<bool> = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .map(|(x, y)| {
                f([
                    (x as f32 + 0.5) / width as f32,
                    (y as f32 + 0.5) / height as f32,
                ])
            })
            .collect();
        if covered.iter().all(|&c| c) {
            Self::Solid
        } else if !covered.iter().any(|&c| c) {
            Self::Empty
        } else {
            Self::Mask {
                width,
                height,
                covered,
            }
        }
    }
}

/// Every material's coverage packed as the tracer reads it: one
/// `[kind, first bit, width, height]` row per material and the masks'
/// bits, 32 to a word, low bit first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Masks {
    materials: Vec<[u32; 4]>,
    words: Vec<u32>,
}

impl Masks {
    pub fn new(coverage: &[Coverage]) -> Self {
        let mut materials = Vec::with_capacity(coverage.len());
        let mut bits: Vec<bool> = Vec::new();
        for c in coverage {
            materials.push(match c {
                Coverage::Solid => [SOLID, 0, 1, 1],
                Coverage::Empty => [EMPTY, 0, 1, 1],
                Coverage::Mask {
                    width,
                    height,
                    covered,
                } => {
                    assert_eq!(
                        covered.len(),
                        (*width as usize) * (*height as usize),
                        "a mask's texels are width by height"
                    );
                    let first = u32::try_from(bits.len()).expect("masks over 4 G texels");
                    bits.extend_from_slice(covered);
                    [MASK, first, *width, *height]
                }
            });
        }
        let mut words = vec![0u32; bits.len().div_ceil(32)];
        for (i, _) in bits.iter().enumerate().filter(|(_, b)| **b) {
            words[i / 32] |= 1 << (i % 32);
        }
        Self { materials, words }
    }

    /// Every material solid.
    pub fn solid(materials: usize) -> Self {
        Self::new(&vec![Coverage::Solid; materials])
    }

    pub fn materials(&self) -> &[[u32; 4]] {
        &self.materials
    }

    pub fn words(&self) -> &[u32] {
        &self.words
    }
}

/// The texel of `c` on an axis of `size` texels (the module's rule).
pub fn texel(c: f32, size: u32) -> u32 {
    (((c - c.floor()) * size as f32) as u32).min(size - 1)
}

impl Cutout for Masks {
    /// A material outside the table covers nowhere, as a disc material
    /// with no coverage does.
    fn covers(&self, material: u32, uv: [f32; 2]) -> bool {
        let Some(&[kind, first, width, height]) = self.materials.get(material as usize) else {
            return false;
        };
        match kind {
            SOLID => true,
            MASK => {
                let bit = first + texel(uv[1], height) * width + texel(uv[0], width);
                self.words[(bit / 32) as usize] & (1 << (bit % 32)) != 0
            }
            _ => false,
        }
    }

    fn uniform(&self, material: u32) -> Option<bool> {
        match self.materials.get(material as usize).map(|m| m[0]) {
            Some(SOLID) => Some(true),
            Some(MASK) => None,
            _ => Some(false),
        }
    }

    fn sampled(&self, material: u32) -> Option<Coverage> {
        let &[kind, first, width, height] = self.materials.get(material as usize)?;
        Some(match kind {
            SOLID => Coverage::Solid,
            MASK => Coverage::Mask {
                width,
                height,
                covered: (first..first + width * height)
                    .map(|bit| self.words[(bit / 32) as usize] & (1 << (bit % 32)) != 0)
                    .collect(),
            },
            _ => Coverage::Empty,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mask_repeats_every_unit_and_reads_the_nearest_texel() {
        // 2 by 2: covered at (0, 0) and (1, 1).
        let m = Masks::new(&[
            Coverage::Solid,
            Coverage::Mask {
                width: 2,
                height: 2,
                covered: vec![true, false, false, true],
            },
            Coverage::Empty,
        ]);
        assert!(m.covers(0, [7.3, -2.0]));
        assert!(!m.covers(2, [0.1, 0.1]));
        assert!(!m.covers(3, [0.1, 0.1]), "no row: covers nowhere");
        for (uv, covered) in [
            ([0.25, 0.25], true),
            ([0.75, 0.25], false),
            ([0.25, 0.75], false),
            ([0.75, 0.75], true),
            ([3.25, -0.75], true),
            ([-0.25, 0.25], false),
            ([1.0, 1.0], true),
        ] {
            assert_eq!(m.covers(1, uv), covered, "{uv:?}");
        }
    }

    #[test]
    fn a_sampled_grid_that_is_uniform_is_solid_or_empty() {
        assert_eq!(Coverage::sample(4, 4, |_| true), Coverage::Solid);
        assert_eq!(Coverage::sample(4, 4, |_| false), Coverage::Empty);
        let Coverage::Mask { covered, .. } = Coverage::sample(2, 1, |uv| uv[0] < 0.5) else {
            panic!("a half-covered grid is a mask");
        };
        assert_eq!(covered, [true, false]);
    }
}
