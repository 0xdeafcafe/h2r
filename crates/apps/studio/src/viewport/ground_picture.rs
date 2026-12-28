//! The height sheet as the page draws it (docs/apps/studio-web/viewport-desk.md,
//! "The picture"): each block as triangles in the colours of what it is
//! painted with. The page is not sent the materials' textures.

use ground_edit::materials::source;
use ground_edit::{Ground, Kind, Patch};
use ground_edit::sheet::{CELLS, SAMPLES, SIZE, Z_UNITS};
use scenario_edit::render::Vertex;

/// The most blocks drawn cell by cell. A larger sheet is drawn at every
/// second sample, for the page's memory.
pub(super) const FINE: usize = 16;

/// Where the caves' rock is kept among the blocks: no lattice cell.
pub(super) const ROCK: [i32; 2] = [i32::MAX; 2];

/// The rock of the caves, and the ground between their mouths and the blocks.
pub(super) fn rock(ground: &Ground) -> Vec<Vertex> {
    let materials = &ground.paint().materials;
    let shade = |n: usize| materials.get(n).map_or([0.5; 3], |m| colour(&m.name));
    let corner = |position: [f32; 3], normal: [f32; 3], color: [f32; 3]| Vertex { position, normal, color, alpha: 1.0, center: position };
    let own = shade(ground.rock());
    let mut out: Vec<Vertex> = Vec::new();
    for dug in ground.caves() {
        out.extend(dug.lining.faces.iter().flatten().map(|(p, n, _)| corner(*p, *n, own)));
    }
    // One that cannot be drawn is a gap in the picture, not in the ground.
    for strip in ground.strips().unwrap_or_default().iter().filter(|s| ground_edit::cave::is_mouth(&s.id)) {
        for i in strip.triangles.iter().flatten().map(|i| usize::from(*i)) {
            let p = strip.positions[i];
            let lies = ground.material_at([p[0], p[1]]).unwrap_or(0);
            out.push(corner(p, strip.normals[i], shade(lies)));
        }
    }
    out
}

/// The middle colour of the material `name`; grey for one that is not known.
pub(super) fn colour(name: &str) -> [f32; 3] {
    match source(name).map(|s| s.kind) {
        Some(Kind::Grass) => [0.27, 0.36, 0.16],
        Some(Kind::Dirt) => [0.42, 0.32, 0.21],
        Some(Kind::Sand) => [0.70, 0.60, 0.42],
        Some(Kind::Snow) => [0.86, 0.89, 0.93],
        Some(Kind::Rock) => [0.44, 0.42, 0.39],
        Some(Kind::ForerunnerFloor) => [0.40, 0.45, 0.49],
        Some(Kind::ForerunnerWall) => [0.31, 0.35, 0.40],
        None => [0.5, 0.5, 0.5],
    }
}

/// `patch` as triangles, a square to every `step` cells. A square with a
/// hole in it is left out.
pub(super) fn vertices(patch: &Patch, step: usize) -> Vec<Vertex> {
    let materials: Vec<[f32; 3]> = patch.materials.iter().map(|name| colour(name)).collect();
    let cell = SIZE as f32 / CELLS as f32;
    let from = patch.at.map(|a| a as f32 * SIZE as f32);
    let height = |c: usize, r: usize| patch.z0() + f32::from(patch.heights[r * SAMPLES + c]) / Z_UNITS as f32;
    let row = CELLS / step + 1;
    let mut points = Vec::with_capacity(row * row);
    for r in (0..=CELLS).step_by(step) {
        for c in (0..=CELLS).step_by(step) {
            let (left, right) = (c.saturating_sub(step), (c + step).min(CELLS));
            let (below, above) = (r.saturating_sub(step), (r + step).min(CELLS));
            let along = (height(right, r) - height(left, r)) / ((right - left) as f32 * cell);
            let across = (height(c, above) - height(c, below)) / ((above - below) as f32 * cell);
            let long = (along * along + across * across + 1.0).sqrt();
            let position = [from[0] + c as f32 * cell, from[1] + r as f32 * cell, height(c, r)];
            points.push(Vertex {
                position,
                normal: [-along / long, -across / long, 1.0 / long],
                color: mixed(patch, &materials, c, r),
                alpha: 1.0,
                center: position,
            });
        }
    }
    let bare = |c: usize, r: usize| (r..r + step).any(|r| (c..c + step).any(|c| patch.holes[r] >> c & 1 == 1));
    let mut out = Vec::with_capacity((row - 1) * (row - 1) * 6);
    for r in 0..row - 1 {
        for c in 0..row - 1 {
            if bare(c * step, r * step) {
                continue;
            }
            let at = r * row + c;
            out.extend([at, at + 1, at + row + 1, at, at + row + 1, at + row].map(|n| points[n]));
        }
    }
    out
}

/// The colour at corner `(c, r)`: that of the cells that meet there.
fn mixed(patch: &Patch, materials: &[[f32; 3]], c: usize, r: usize) -> [f32; 3] {
    let mut out = [0.0; 3];
    let mut all = 0.0;
    for r in r.saturating_sub(1)..=r.min(CELLS - 1) {
        for c in c.saturating_sub(1)..=c.min(CELLS - 1) {
            let shares = &patch.weights[(r * CELLS + c) * 4..][..4];
            for (share, material) in shares.iter().zip(materials) {
                let share = f32::from(*share);
                all += share;
                for (to, from) in out.iter_mut().zip(material) {
                    *to += from * share;
                }
            }
        }
    }
    out.map(|v| v / f32::max(all, 1.0))
}
