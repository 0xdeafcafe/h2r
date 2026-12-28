//! Pictures: read from the game, dyed, and made a size the game takes.

use h1_assets::bitmaps::picture::{LARGEST_SIDE, SMALLEST_SIDE};
use tags::repo::{TagKey, TagSource};

use crate::record::read;
use crate::{Result, bad, of};

/// RGBA8, rows from the top, as the game's textures are: not linear light.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// What of a sky is painted: a picture all round with no cloud in it, and the
/// clouds over its top half, which hide it by their alpha.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paint {
    pub sky: Picture,
    pub clouds: Option<Picture>,
}

impl From<Picture> for Paint {
    /// One with no clouds.
    fn from(sky: Picture) -> Paint {
        Paint { sky, clouds: None }
    }
}

impl Paint {
    /// What `now` paints, in so many rows, a power of two.
    pub fn of(now: &sky_edit::Now<'_>, rows: usize) -> Result<Paint> {
        let (sky, clouds) = now.layered(rows).map_err(|e| bad(e.to_string()))?;
        let sky = Picture { width: sky.width() as u32, height: sky.height() as u32, rgba: sky.to_rgba8() };
        let clouds = clouds.map(|c| Picture { width: c.width as u32, height: c.height as u32, rgba: c.rgba });
        Ok(Paint { sky, clouds })
    }
}

/// A tint and a strength, in linear light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dye {
    pub tint: [f32; 3],
    pub strength: f32,
}

impl Dye {
    pub const NONE: Dye = Dye { tint: [1.0; 3], strength: 1.0 };
}

impl Picture {
    /// The first image of a `bitm` tag.
    pub fn read(src: &mut dyn TagSource, bitmap: &TagKey) -> Result<Picture> {
        let rec = read(src, bitmap)?;
        let fetched = assets::loose::image_rgba(&rec, 0, &mut |r| src.raw(r).map_err(|e| e.to_string()));
        let (width, height, rgba) = fetched.map_err(of(bitmap))?;
        Ok(Picture { width: width as u32, height: height as u32, rgba })
    }

    /// One colour all over.
    pub fn plain(rgba: [u8; 4]) -> Picture {
        Picture {
            width: SMALLEST_SIDE,
            height: SMALLEST_SIDE,
            rgba: rgba.repeat((SMALLEST_SIDE * SMALLEST_SIDE) as usize),
        }
    }

    fn texel(&self, x: i64, y: i64) -> [u8; 4] {
        // The pictures of a sky repeat.
        let (x, y) = (x.rem_euclid(i64::from(self.width)) as usize, y.rem_euclid(i64::from(self.height)) as usize);
        let at = (y * self.width as usize + x) * 4;
        [self.rgba[at], self.rgba[at + 1], self.rgba[at + 2], self.rgba[at + 3]]
    }

    /// The colour at a place on it, 0 to 1 from its top left and repeating,
    /// each part 0 to 1.
    pub fn sample(&self, [u, v]: [f32; 2]) -> [f32; 4] {
        if self.width == 0 || self.height == 0 || !u.is_finite() || !v.is_finite() {
            return [0.0; 4];
        }
        let (x, y) = (u.rem_euclid(1.0) * self.width as f32 - 0.5, v.rem_euclid(1.0) * self.height as f32 - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let (tx, ty) = (x - x0, y - y0);
        let (x0, y0) = (x0 as i64, y0 as i64);
        let [a, b, c, d] = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(dx, dy)| self.texel(x0 + dx, y0 + dy));
        std::array::from_fn(|i| {
            let [a, b, c, d] = [a, b, c, d].map(|t| f32::from(t[i]) / 255.0);
            let (top, bottom) = (a + (b - a) * tx, c + (d - c) * tx);
            top + (bottom - top) * ty
        })
    }

    /// [`Picture::sample`] of one that goes round and does not repeat up and
    /// down.
    pub(crate) fn sample_clamped(&self, [u, v]: [f32; 2]) -> [f32; 4] {
        let half = 0.5 / self.height.max(1) as f32;
        self.sample([u, v.clamp(half, 1.0 - half)])
    }

    /// Its mean colour, each part 0 to 1.
    pub(crate) fn mean(&self) -> [f32; 3] {
        let texels = (self.rgba.len() / 4).max(1) as f64;
        let sums = self.rgba.chunks_exact(4).fold([0u64; 3], |s, p| std::array::from_fn(|i| s[i] + u64::from(p[i])));
        sums.map(|s| (s as f64 / texels / 255.0) as f32)
    }

    /// It with at least `side` texels a side, where it is to have more in it
    /// than its own.
    pub(crate) fn at_least(self, side: u32) -> Picture {
        let (w, h) = (self.width.max(side), self.height.max(side));
        if (w, h) == (self.width, self.height) {
            return self;
        }
        let place = |k: u32| [((k % w) as f32 + 0.5) / w as f32, ((k / w) as f32 + 0.5) / h as f32];
        let rgba = (0..w * h).flat_map(|k| self.sample(place(k)).map(|v| (v * 255.0).round() as u8)).collect();
        Picture { width: w, height: h, rgba }
    }

    /// It with sides the game takes: powers of two, each the nearest to its
    /// own, and no larger than the largest.
    pub fn fitted(self) -> Result<Picture> {
        if self.width == 0 || self.height == 0 || self.rgba.len() != (self.width * self.height * 4) as usize {
            return Err(bad(format!("a picture of {}x{} has {} bytes", self.width, self.height, self.rgba.len())));
        }
        let side = |s: u32| {
            let up = s.next_power_of_two();
            let near = if up - s <= s - up / 2 { up } else { up / 2 };
            near.clamp(SMALLEST_SIDE, LARGEST_SIDE)
        };
        let (w, h) = (side(self.width), side(self.height));
        if (w, h) == (self.width, self.height) {
            return Ok(self);
        }
        // As many samples a side as it shrinks by, so nothing is stepped over.
        let steps = |from: u32, to: u32| from.div_ceil(to).max(1);
        let (nx, ny) = (steps(self.width, w), steps(self.height, h));
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let mut sum = [0.0f32; 4];
                for j in 0..ny {
                    for i in 0..nx {
                        let u = (x as f32 + (i as f32 + 0.5) / nx as f32) / w as f32;
                        let v = (y as f32 + (j as f32 + 0.5) / ny as f32) / h as f32;
                        let s = self.sample([u, v]);
                        sum = std::array::from_fn(|k| sum[k] + s[k]);
                    }
                }
                rgba.extend(sum.map(|s| (s / (nx * ny) as f32 * 255.0).round() as u8));
            }
        }
        Ok(Picture { width: w, height: h, rgba })
    }

    /// It with `dye` in it. `adds` for a picture that is light: it takes the
    /// strength as light, and one that covers takes what is under 1 as its
    /// cover. `among` pictures are multiplied when it is drawn, each dyed the
    /// same, so each takes its share.
    pub fn dyed(mut self, dye: Dye, adds: bool, among: usize) -> Picture {
        let share = 1.0 / among.max(1) as f32;
        let (light, cover) = if adds { (dye.strength, 1.0) } else { (dye.strength.max(1.0), dye.strength.min(1.0)) };
        // The game multiplies bytes, which are not linear.
        let by = dye.tint.map(|t| (t * light).max(0.0).powf(share / 2.2));
        let cover = cover.max(0.0).powf(share);
        let known: Vec<[u8; 4]> = (0..=255u8)
            .map(|v| {
                let of = |k: f32| (f32::from(v) * k).round().clamp(0.0, 255.0) as u8;
                [of(by[0]), of(by[1]), of(by[2]), of(cover)]
            })
            .collect();
        for p in self.rgba.chunks_exact_mut(4) {
            for (i, v) in p.iter_mut().enumerate() {
                *v = known[usize::from(*v)][i];
            }
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_takes_its_strength_as_light_and_a_cover_as_cover() {
        let grey = Picture::plain([100, 100, 100, 200]);
        let dye = Dye { tint: [1.0, 0.0, 1.0], strength: 0.25 };
        let quarter = (100.0 * 0.25f32.powf(1.0 / 2.2)).round() as u8;
        assert_eq!(grey.clone().dyed(dye, true, 1).rgba[..4], [quarter, 0, quarter, 200]);
        assert_eq!(grey.clone().dyed(dye, false, 1).rgba[..4], [100, 0, 100, 50]);
        assert_eq!(grey.clone().dyed(Dye::NONE, false, 3), grey);
        // Two that are multiplied come to what one alone would.
        let half = Dye { tint: [1.0; 3], strength: 0.25 };
        assert_eq!(grey.dyed(half, false, 2).rgba[3], 100);
    }

    #[test]
    fn a_picture_is_made_a_size_the_game_takes() {
        let odd = Picture { width: 5, height: 3, rgba: [10, 20, 30, 255].repeat(15) };
        let fitted = odd.fitted().expect("a picture");
        assert_eq!((fitted.width, fitted.height), (4, 4));
        assert!(fitted.rgba.chunks_exact(4).all(|p| p == [10, 20, 30, 255]));
        let long = Picture { width: 100, height: 48, rgba: vec![9; 100 * 48 * 4] }.fitted().expect("a picture");
        assert_eq!((long.width, long.height), (128, 64));
        assert!(Picture { width: 4, height: 4, rgba: vec![0; 5] }.fitted().is_err());
    }
}
