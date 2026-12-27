//! Where a pixel of the picture is on the model. A mirrored model has one
//! picture for both its sides, and a bolt that is on it eight times has one
//! place there: paint on one of them is on all.

use super::{Face, MeshHit, MeshMap, V3, along, dot, sub};

/// The picture is cut into this many squares each way, to find the faces
/// that can be at a place.
const SQUARES: i64 = 32;
/// With more faces to the squares than this together the model is ground
/// that a picture repeats over, where every pixel is everywhere.
const MOST_LISTED: usize = 1 << 20;
/// Places of one pixel that are counted.
const MOST_PLACES: usize = 64;

/// Where `at`, in pixels of a picture of `size`, is on `faces`: `most` of
/// its places, each once.
fn places<'a>(
    faces: impl Iterator<Item = (u32, &'a Face)>,
    size: [f64; 2],
    at: [f64; 2],
    most: usize,
) -> Vec<(V3, MeshHit)> {
    let mut out: Vec<(V3, MeshHit)> = Vec::new();
    for (n, f) in faces {
        if out.len() >= most {
            break;
        }
        let (lo, hi) = f.pixels();
        // Each time round of the picture that the face reaches.
        let round = |c: usize| {
            let first = ((lo[c] as f64 - at[c]) / size[c]).ceil() as i64;
            let last = ((hi[c] as f64 - at[c]) / size[c]).floor() as i64;
            (first..=last).map(move |k| at[c] + k as f64 * size[c])
        };
        for q in round(1).flat_map(|y| round(0).map(move |x| [x, y])) {
            if out.len() >= most || !f.share(q).iter().all(|v| *v >= -1e-9) {
                continue;
            }
            let on = along(f.p[0], f.across, q[0] - f.t[0][0]);
            let on = along(on, f.down, q[1] - f.t[0][1]);
            // The edge of two faces is on both and is one place.
            let near = 0.5 / f.scale;
            let new = out.iter().all(|(other, _)| {
                let way = sub(*other, on);
                dot(way, way) > near * near
            });
            if new {
                out.push((on, f.hit(n, q, 1.0)));
            }
        }
    }
    out
}

impl MeshMap {
    /// The first face that lies on the place `at` of the picture, in
    /// pixels, and where on it that is.
    pub fn hit_at(&self, at: [f32; 2]) -> Option<MeshHit> {
        self.hits_at(at, 1).pop()
    }

    /// Everywhere on the model that the place `at` of the picture is, in
    /// pixels: `most` of them, the first faces first.
    pub fn hits_at(&self, at: [f32; 2], most: usize) -> Vec<MeshHit> {
        let size = [self.width, self.height].map(f64::from);
        let found = places(self.laid(), size, at.map(f64::from), most);
        found.into_iter().map(|(_, hit)| hit).collect()
    }

    /// For each face how many places of the model wear what is painted in
    /// the middle of it: 1 is that face alone, and 0 one with no place on
    /// the picture. `None` for ground a picture repeats over.
    pub fn worn(&self) -> Option<Vec<u32>> {
        let size = [self.width, self.height].map(f64::from);
        let mut squares: Vec<Vec<u32>> = vec![Vec::new(); (SQUARES * SQUARES) as usize];
        let mut listed = 0;
        let square = |c: usize, v: f64| (v / size[c] * SQUARES as f64).floor() as i64;
        for (n, f) in self.laid() {
            let (lo, hi) = f.pixels();
            let across = |c: usize| {
                let first = square(c, lo[c] as f64);
                // Once round has all of them.
                first..=square(c, hi[c] as f64).min(first + SQUARES - 1)
            };
            for y in across(1) {
                for x in across(0) {
                    let at = y.rem_euclid(SQUARES) * SQUARES + x.rem_euclid(SQUARES);
                    squares[at as usize].push(n);
                    listed += 1;
                }
            }
            if listed > MOST_LISTED {
                return None;
            }
        }
        let count = |f: &Option<Face>| {
            let Some(f) = f else { return 0 };
            let middle = [0, 1].map(|c| (f.t[0][c] + f.t[1][c] + f.t[2][c]) / 3.0);
            let [x, y] = [0, 1].map(|c| square(c, middle[c]).rem_euclid(SQUARES));
            let near = squares[(y * SQUARES + x) as usize].iter();
            let near = near.filter_map(|n| Some((*n, self.faces[*n as usize].as_ref()?)));
            places(near, size, middle, MOST_PLACES).len() as u32
        };
        Some(self.faces.iter().map(count).collect())
    }
}
