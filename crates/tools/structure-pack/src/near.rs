//! How far a place is from the nearest of many triangles, up to a reach.

use std::collections::HashMap;

use mesh_edit::closest_on_triangle;
use mesh_edit::math::{Vec3, cross, dot, length, normalize, scale, sub};

use crate::level::{EMPTY, grow};

/// How far apart the places are that stand for a face.
const APART: f32 = 1.0;
/// The most of them along a face's side.
const MOST: usize = 12;

pub(crate) struct Near {
    reach: f32,
    faces: Vec<[Vec3; 3]>,
    /// By cell, each `reach` wide.
    cells: HashMap<[i32; 3], Vec<u32>>,
}

impl Near {
    pub fn new(reach: f32, faces: impl IntoIterator<Item = [Vec3; 3]>) -> Near {
        let mut out = Near {
            reach,
            faces: Vec::new(),
            cells: HashMap::new(),
        };
        for p in faces {
            let index = out.faces.len() as u32;
            let mut bounds = EMPTY;
            p.into_iter().for_each(|p| grow(&mut bounds, p));
            let [low, high] = bounds.map(|p| out.cell(p));
            let normal = normalize(cross(sub(p[1], p[0]), sub(p[2], p[0])));
            // A cell the face's plane misses has none of the face.
            let across = 0.5 * reach * normal.iter().map(|n| n.abs()).sum::<f32>() + 1e-3;
            for x in low[0]..=high[0] {
                for y in low[1]..=high[1] {
                    for z in low[2]..=high[2] {
                        let middle = [x, y, z].map(|c| (c as f32 + 0.5) * reach);
                        if dot(normal, sub(middle, p[0])).abs() <= across {
                            out.cells.entry([x, y, z]).or_default().push(index);
                        }
                    }
                }
            }
            out.faces.push(p);
        }
        out
    }

    fn cell(&self, p: Vec3) -> [i32; 3] {
        p.map(|x| (x / self.reach).floor() as i32)
    }

    /// How far the nearest face is, or `None` past the reach.
    pub fn to(&self, p: Vec3) -> Option<f32> {
        let [x, y, z] = self.cell(p);
        let mut best = self.reach;
        let mut found = false;
        for n in 0..27 {
            let cell = [x + n % 3 - 1, y + n / 3 % 3 - 1, z + n / 9 - 1];
            for i in self.cells.get(&cell).into_iter().flatten() {
                let far = length(sub(closest_on_triangle(p, self.faces[*i as usize]).0, p));
                if far <= best {
                    (best, found) = (far, true);
                }
            }
        }
        found.then_some(best)
    }
}

/// Places spread over a triangle, each standing for as much of it.
pub(crate) fn places(p: [Vec3; 3]) -> Vec<Vec3> {
    let [along, up] = [sub(p[1], p[0]), sub(p[2], p[0])];
    let longest = [length(along), length(up), length(sub(p[2], p[1]))];
    let longest = longest.into_iter().fold(0.0, f32::max);
    let n = ((longest / APART).ceil() as usize).clamp(1, MOST);
    let mut out = Vec::with_capacity(n * n);
    let third = 1.0 / (3.0 * n as f32);
    for i in 0..n {
        for j in 0..n - i {
            // The middle of each small triangle, and of the one beside it
            // that points the other way.
            let mut at = |a: usize, b: usize| {
                let [a, b] = [a, b].map(|x| x as f32 * third);
                let [s, t] = [scale(along, a), scale(up, b)];
                out.push(std::array::from_fn(|k| p[0][k] + s[k] + t[k]));
            };
            at(3 * i + 1, 3 * j + 1);
            if i + j + 1 < n {
                at(3 * i + 2, 3 * j + 2);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_as_far_as_the_nearest_face() {
        let flat = |z: f32| [[0.0, 0.0, z], [30.0, 0.0, z], [0.0, 30.0, z]];
        let near = Near::new(0.5, [flat(0.0), flat(0.7)]);
        assert!((near.to([4.0, 5.0, 0.3]).unwrap() - 0.3).abs() < 1e-5);
        assert!((near.to([4.0, 5.0, 0.6]).unwrap() - 0.1).abs() < 1e-5);
        assert!((near.to([-0.3, 5.0, 0.0]).unwrap() - 0.3).abs() < 1e-5);
        assert_eq!(near.to([4.0, 5.0, 1.3]), None);
        assert_eq!(near.to([29.0, 29.0, 0.0]), None);
        // One that slants through many cells is in the ones it passes.
        let slope = Near::new(
            0.5,
            [[[0.0, 0.0, 0.0], [20.0, 0.0, 20.0], [0.0, 20.0, 0.0]]],
        );
        assert!(slope.to([5.0, 2.0, 5.1]).unwrap() < 0.1);
        assert_eq!(slope.to([5.0, 2.0, 7.0]), None);
    }

    #[test]
    fn places_cover_a_face_evenly() {
        let small = places([[0.0; 3], [0.5, 0.0, 0.0], [0.0, 0.5, 0.0]]);
        assert_eq!(small.len(), 1);
        let wide = places([[0.0; 3], [3.0, 0.0, 0.0], [0.0, 2.0, 0.0]]);
        assert_eq!(wide.len(), 16);
        let middle: f32 = wide.iter().map(|p| p[0]).sum::<f32>() / 16.0;
        assert!((middle - 1.0).abs() < 1e-4);
        assert!(wide.iter().all(|p| p[0] / 3.0 + p[1] / 2.0 < 1.0));
    }
}
