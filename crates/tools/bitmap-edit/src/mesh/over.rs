//! Paint taken from one model to another of the same thing: the small model
//! that stands for it from far away, which has a picture of its own.
//!
//! Neither the faces nor how they lie on their pictures are the same, so a
//! pixel is found by its place: each pixel of the other picture has what is
//! painted on the nearest part of this model that looks its way.

use super::{Face, MeshMap, NONE, V3, along, dot, pixel, sub};
use crate::error::Error;

/// How many places of a pixel are looked at, across and down, at most.
const MOST: usize = 8;

/// The best of the paint a pixel has yet: how much, and its colour.
type Best = (f64, [f64; 3]);

impl MeshMap {
    /// `paint`, RGBA and as large as this map's picture, taken to the picture
    /// of `to`: another model of the same thing in the same place. Its alpha
    /// is how much of a pixel is painted. A pixel of `to` has the mean of the
    /// paint it lies over, one that several faces share has the most painted
    /// of them, and the padding round a piece has what is beside it.
    pub fn taken_to(&self, paint: &[u8], to: &MeshMap) -> Result<Vec<u8>, Error> {
        let want = self.width as usize * self.height as usize * 4;
        if paint.len() != want {
            let got = paint.len();
            return Err(Error::Params(format!("{got} bytes of paint, not {want}")));
        }
        let size = to.width as usize * to.height as usize;
        let mut best: Vec<Best> = vec![(0.0, [0.0; 3]); size];
        for face in to.faces.iter().flatten() {
            let near = self.near(face);
            if near.is_empty() {
                continue;
            }
            // As many places as this picture has pixels in one of the other's.
            let many = (self.scale / face.scale).ceil().clamp(1.0, MOST as f64) as usize;
            let ([x0, y0], [x1, y1]) = face.pixels();
            for y in y0..y1 {
                for x in x0..x1 {
                    if !face.holds(x, y) {
                        continue;
                    }
                    let got = self.mean(paint, &near, face, [x, y], many);
                    let at = pixel(to.width, to.height, x, y) as usize;
                    if got.0 > best[at].0 {
                        best[at] = got;
                    }
                }
            }
        }
        let texel = |home: &u32| {
            let (alpha, colour) = match *home {
                NONE => return [0; 4],
                home => best[home as usize],
            };
            let [r, g, b] = colour.map(|c| byte(c / alpha.max(1e-9)));
            [r, g, b, byte(alpha)]
        };
        Ok(to.home.iter().flat_map(texel).collect())
    }

    /// The faces one of which is the nearest to any place of `face`, of those
    /// that look its way; of all when none does.
    fn near(&self, face: &Face) -> Vec<&Face> {
        let mid = [0, 1, 2].map(|k| (face.lo[k] + face.hi[k]) * 0.5);
        let half = sub(face.hi, mid);
        // A pixel's middle is on the face, its corners may be past it.
        let reach = dot(half, half).sqrt() + 1.0 / face.scale;
        let of = |any: bool| -> Vec<&Face> {
            let all = self.faces.iter().flatten();
            let all = all.filter(|f| any || dot(f.normal, face.normal) > 0.0);
            let all: Vec<&Face> = all.collect();
            let far = |f: &&Face| {
                let way = sub(f.nearest(mid), mid);
                dot(way, way).sqrt()
            };
            let nearest = all.iter().map(far).fold(f64::INFINITY, f64::min);
            let most = nearest + 2.0 * reach;
            let near = all.into_iter().filter(|f| f.box_apart(mid).sqrt() <= most);
            near.collect()
        };
        let its_way = of(false);
        if its_way.is_empty() {
            of(true)
        } else {
            its_way
        }
    }

    /// The mean of `paint` on what of `near` is under the pixel `x`, `y` of
    /// `face`, looked at in `many` by `many` places: how much is painted, and
    /// the colour times that.
    fn mean(
        &self,
        paint: &[u8],
        near: &[&Face],
        face: &Face,
        [x, y]: [i64; 2],
        many: usize,
    ) -> Best {
        let mut all = (0.0, [0.0; 3]);
        let step = 1.0 / many as f64;
        let middle = face.place(x, y);
        for n in 0..many * many {
            let off = |k: usize| (k as f64 + 0.5) * step - 0.5;
            let at = along(
                along(middle, face.across, off(n % many)),
                face.down,
                off(n / many),
            );
            let Some(texel) = self.under(near, at) else {
                continue;
            };
            let texel = &paint[texel * 4..texel * 4 + 4];
            let alpha = f64::from(texel[3]) / 255.0;
            all.0 += alpha;
            for (sum, c) in all.1.iter_mut().zip(texel) {
                *sum += f64::from(*c) / 255.0 * alpha;
            }
        }
        let each = step * step;
        (all.0 * each, all.1.map(|c| c * each))
    }

    /// The pixel at the place of `near` that is nearest to `at`.
    fn under(&self, near: &[&Face], at: V3) -> Option<usize> {
        let mut best: Option<(f64, &Face, V3)> = None;
        for face in near {
            if best.is_some_and(|b| face.box_apart(at) >= b.0) {
                continue;
            }
            let on = face.nearest(at);
            let way = sub(on, at);
            let far = dot(way, way);
            if best.is_none_or(|b| far < b.0) {
                best = Some((far, face, on));
            }
        }
        let (_, face, on) = best?;
        let from = sub(on, face.p[0]);
        let x = (face.t[0][0] + dot(face.gx, from)).floor() as i64;
        let y = (face.t[0][1] + dot(face.gy, from)).floor() as i64;
        Some(pixel(self.width, self.height, x, y) as usize)
    }
}

fn byte(share: f64) -> u8 {
    (share * 255.0).round().clamp(0.0, 255.0) as u8
}
