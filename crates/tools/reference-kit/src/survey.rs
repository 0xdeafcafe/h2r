//! Each material's surface area (docs/apps/studio/visual-bible.md,
//! `geometry.survey`): the palette share of a level that does not depend on
//! a camera. The caller hands in triangles named by their shader; this sums
//! their areas.

use std::collections::BTreeMap;

use serde::Serialize;

pub type Vec3 = [f32; 3];

/// An axis-aligned box, world units.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Aabb {
    pub fn contains(&self, p: [f64; 3]) -> bool {
        (0..3).all(|i| f64::from(self.min[i]) <= p[i] && p[i] <= f64::from(self.max[i]))
    }

    fn grow(b: &mut Option<Aabb>, p: Vec3) {
        match b {
            None => *b = Some(Aabb { min: p, max: p }),
            Some(b) => {
                for i in 0..3 {
                    b.min[i] = b.min[i].min(p[i]);
                    b.max[i] = b.max[i].max(p[i]);
                }
            }
        }
    }
}

/// One material's area.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MaterialArea {
    pub shader: String,
    /// Square world units.
    pub area: f64,
    /// 0 to 1 of the surveyed area.
    pub share: f64,
    pub triangles: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Survey {
    /// The bounds of the triangles counted; `None` when none were.
    pub bounds: Option<Aabb>,
    /// Square world units, every material.
    pub area: f64,
    /// Largest first; ties by shader name.
    pub materials: Vec<MaterialArea>,
    /// More materials than `limit` were found; the shares of those listed
    /// are still of the whole area.
    pub truncated: bool,
}

/// The area of one triangle, square world units.
pub fn area(t: &[Vec3; 3]) -> f64 {
    let p = t.map(|v| v.map(f64::from));
    let a = [p[1][0] - p[0][0], p[1][1] - p[0][1], p[1][2] - p[0][2]];
    let b = [p[2][0] - p[0][0], p[2][1] - p[0][1], p[2][2] - p[0][2]];
    let c = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    0.5 * (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt()
}

/// Sums `tris` by shader. With `within`, a triangle counts when its
/// centroid lies in the box. At most `limit` materials are listed.
pub fn survey<'a>(tris: impl IntoIterator<Item = (&'a str, [Vec3; 3])>, within: Option<Aabb>, limit: usize) -> Survey {
    let mut by: BTreeMap<&str, (f64, u64)> = BTreeMap::new();
    let mut bounds = None;
    for (shader, t) in tris {
        if let Some(b) = within {
            let c = [0, 1, 2].map(|i| (f64::from(t[0][i]) + f64::from(t[1][i]) + f64::from(t[2][i])) / 3.0);
            if !b.contains(c) {
                continue;
            }
        }
        let a = area(&t);
        if a <= 0.0 {
            continue;
        }
        let e = by.entry(shader).or_default();
        e.0 += a;
        e.1 += 1;
        for v in t {
            Aabb::grow(&mut bounds, v);
        }
    }
    let total: f64 = by.values().map(|e| e.0).sum();
    let mut materials: Vec<MaterialArea> = by
        .into_iter()
        .map(|(shader, (area, triangles))| MaterialArea {
            shader: shader.to_owned(),
            area,
            share: if total > 0.0 { area / total } else { 0.0 },
            triangles,
        })
        .collect();
    materials.sort_by(|a, b| b.area.total_cmp(&a.area).then_with(|| a.shader.cmp(&b.shader)));
    let truncated = materials.len() > limit;
    materials.truncate(limit);
    Survey { bounds, area: total, materials, truncated }
}
