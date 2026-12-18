//! Rubble paint round the foot of every rock hull. A convex rock meeting
//! clean turf on a hard line reads as set down, not grown from the
//! ground. Studio briefs bfe84520e83a / 6bdfd9ea182e, valley-landmarks:
//! scree gathers at the base of every outcrop. Shift the turf's share of
//! each cell within a ragged ring round the hull's foot to the ground-rock
//! layer. Paving, cliff and sand keep their weights.
use crate::director::live::place::check::footing::rock;
use crate::director::site::{Hull, Instance};
use crate::director::terrain::Patch;
use forge_shapes::noise::value;

const CELLS: usize = 64;

/// The ring's reach beyond the foot: a base plus a share of the hull's
/// height, so a tall rib sheds a wider apron than a boulder.
fn reach(height: f32) -> f32 {
    (0.9 + 0.12 * height).min(3.2)
}

pub(in crate::director::live::place) fn paint(patches: &mut [Patch], instances: &[Instance]) {
    for hull in instances.iter().flat_map(|i| &i.hulls).filter(|h| rock(h)) {
        let ([x0, y0, z0], [x1, y1, z1]) = bounds(hull);
        let width = reach(z1 - z0);
        for patch in patches.iter_mut() {
            let (px, py) = ((patch.at[0] * 32) as f32, (patch.at[1] * 32) as f32);
            if x1 + width < px || x0 - width > px + 32. || y1 + width < py || y0 - width > py + 32. {
                continue;
            }
            let cols = span(x0 - width - px, x1 + width - px);
            let rows = span(y0 - width - py, y1 + width - py);
            for r in rows {
                for c in cols.clone() {
                    let (x, y) = (px + 0.5 * c as f32 + 0.25, py + 0.5 * r as f32 + 0.25);
                    // The ground under the cell's centre, from its corners.
                    let z = 0.25 * (patch.z(c, r) + patch.z(c + 1, r) + patch.z(c, r + 1) + patch.z(c + 1, r + 1));
                    let out = -depth(hull, [x, y, z + 0.15]);
                    if out <= 0. {
                        continue;
                    }
                    let ragged = 0.7 + 0.45 * value(5113, [x / 1.7, y / 1.7, 0.]);
                    let share = 1. - out / (width * ragged);
                    if share <= 0. {
                        continue;
                    }
                    let k = (r * CELLS + c) * 4;
                    let [grass, stone] = [patch.weights[k], patch.weights[k + 1]];
                    let moved = (f32::from(grass) * share.min(1.) * 0.85).round() as u8;
                    patch.weights[k] = grass - moved;
                    patch.weights[k + 1] = stone + moved;
                }
            }
        }
    }
}

fn span(lo: f32, hi: f32) -> std::ops::Range<usize> {
    let lo = (lo * 2.).floor().max(0.) as usize;
    let hi = ((hi * 2.).ceil().max(0.) as usize).min(CELLS);
    lo.min(hi)..hi
}

fn bounds(h: &Hull) -> ([f32; 3], [f32; 3]) {
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for p in h.faces.iter().flat_map(|f| &f.ring) {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    (lo, hi)
}

// Positive inside: the least distance to a face plane.
fn depth(h: &Hull, [x, y, z]: [f32; 3]) -> f32 {
    h.planes.iter().map(|&[a, b, c, d]| d - (a * x + b * y + c * z)).fold(f32::INFINITY, f32::min)
}

/// The ground at (x, y) on the published patches, as the checks read it.
pub(in crate::director::live::place) fn z_at(patches: &[Patch], x: f32, y: f32) -> Option<f32> {
    let (i, j) = ((x / 32.).floor() as i32, (y / 32.).floor() as i32);
    let patch = [[i, j], [i - 1, j], [i, j - 1], [i - 1, j - 1]]
        .into_iter()
        .find_map(|at| patches.iter().find(|p| p.at == at))?;
    let u = (x - (patch.at[0] * 32) as f32) * 2.;
    let v = (y - (patch.at[1] * 32) as f32) * 2.;
    if !(0.0..=64.).contains(&u) || !(0.0..=64.).contains(&v) {
        return None;
    }
    let (a, b) = ((u as usize).min(63), (v as usize).min(63));
    let row = |r| patch.z(a, r) + (patch.z(a + 1, r) - patch.z(a, r)) * (u - a as f32);
    Some(row(b) + (row(b + 1) - row(b)) * (v - b as f32))
}
