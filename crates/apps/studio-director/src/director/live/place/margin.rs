//! The yard's margins: low rises and cover clusters on the open turf
//! beside the graded route, never on it. Articles forerunner-terrain
//! ("rolling and open ... hills are smooth with bold rock outcrops",
//! "low and clumped ... no lawn-like uniformity") and valley-landmarks;
//! no approved reference card covers terrain dressing. The route, its
//! stops and every structure keep a wide berth, so the walk, drive and
//! sight checks see the same graded ground; `with_ground` drops the
//! margins (and says so in `checks.margin`) if they still fail one.
use super::kit::landscape::fragment;
use super::{Layout, MAX_INDEX};
use crate::director::site::{Hull, Instance};
use crate::director::templates;
use crate::director::terrain::{Ground, Patch, Z_UNITS};
use forge_shapes::noise::Stream;

/// Clear distance from any route line or stop to a rise's centre: a
/// swell reaches at most 8.4, so the ground within six units of the
/// route keeps its grade.
const ROUTE: f32 = 15.;
/// Clear distance from any structure's footprint to a rise's centre.
const HULL: f32 = 7.;
/// Spacing between rises, so they never line up as a row.
const SPACING: f32 = 17.;
/// Rises per leg; with three stones each, one batch.
const RISES: usize = 5;

fn ease(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn to_line(p: [f32; 2], line: &[[f32; 3]]) -> f32 {
    if let [only] = line {
        return (p[0] - only[0]).hypot(p[1] - only[1]);
    }
    line.windows(2)
        .map(|s| {
            let ([ax, ay, _], [bx, by, _]) = (s[0], s[1]);
            let (dx, dy) = (bx - ax, by - ay);
            let t = (((p[0] - ax) * dx + (p[1] - ay) * dy) / (dx * dx + dy * dy).max(f32::EPSILON)).clamp(0., 1.);
            (p[0] - ax - t * dx).hypot(p[1] - ay - t * dy)
        })
        .fold(f32::INFINITY, f32::min)
}

fn footprint(h: &Hull) -> [f32; 4] {
    h.faces.iter().flat_map(|f| &f.ring).fold(
        [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY],
        |[x0, y0, x1, y1], p| [x0.min(p[0]), y0.min(p[1]), x1.max(p[0]), y1.max(p[1])],
    )
}

fn cell(patches: &[Patch], x: f32, y: f32) -> Option<(&Patch, usize, usize)> {
    let (u, v) = ((2. * x).round() as i32, (2. * y).round() as i32);
    let at = [u.div_euclid(64), v.div_euclid(64)];
    let patch = patches.iter().find(|p| p.at == at)?;
    Some((patch, u.rem_euclid(64) as usize, v.rem_euclid(64) as usize))
}

// Open turf: mostly grass, gently sloped, above the tide.
fn open(patches: &[Patch], [x, y]: [f32; 2]) -> bool {
    let Some((_, _, _)) = cell(patches, x, y) else {
        return false;
    };
    let mut z = Vec::new();
    for dy in -3..=3 {
        for dx in -3..=3 {
            let (px, py) = (x + dx as f32, y + dy as f32);
            let Some((patch, c, r)) = cell(patches, px, py) else {
                return false;
            };
            let k = (r.min(63) * 64 + c.min(63)) * 4;
            if patch.weights[k] < 190 {
                return false;
            }
            z.push(patch.z(c, r));
        }
    }
    let (lo, hi) = z.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), &v| (a.min(v), b.max(v)));
    lo > 1. && hi - lo < 0.9
}

/// What the margins keep clear of: the route's lines and its stops.
pub(super) struct Keep<'a> {
    pub lines: Vec<&'a [[f32; 3]]>,
    pub stops: Vec<[f32; 3]>,
}

/// Raise up to `RISES` low rises on the open turf of the leg's mainland,
/// each with a cluster of two or three stones, and return their batch.
pub(super) fn dress(
    layout: &Layout,
    patches: &mut [Patch],
    instances: &[Instance],
    keep: &Keep,
) -> Result<Option<Instance>, String> {
    if layout.index == 0 || layout.index == MAX_INDEX && layout.design.environment.is_none() {
        return Ok(None);
    }
    let shape = layout.design.shape.unwrap_or([128; 8]);
    let mut rng = Stream::new(u32::from_le_bytes([shape[6], shape[7], shape[2], 0x3a]) ^ layout.index);
    let feet: Vec<[f32; 4]> = instances.iter().flat_map(|i| &i.hulls).map(footprint).collect();
    let clear = |p: [f32; 2]| {
        keep.lines.iter().all(|line| to_line(p, line) > ROUTE)
            && keep.stops.iter().all(|s| (p[0] - s[0]).hypot(p[1] - s[1]) > ROUTE + 2.)
            && feet.iter().all(|&[x0, y0, x1, y1]| {
                (x0 - p[0]).max(p[0] - x1).max(0.).hypot((y0 - p[1]).max(p[1] - y1).max(0.)) > HULL
            })
    };
    // A jittered grid over both banks, visited in a shuffled order so the
    // rises fall where the turf allows, not along a row.
    let mut spots = Vec::new();
    let mut u = 14.;
    while u < layout.len - 14. {
        let mut v = 16.;
        while v < 88. {
            for s in [-1., 1.] {
                let jitter = [5. * rng.signed(), 5. * rng.signed()];
                spots.push([layout.x + u + jitter[0], s * (v + jitter[1])]);
            }
            v += 12.;
        }
        u += 12.;
    }
    for i in (1..spots.len()).rev() {
        let j = (rng.unit() * (i + 1) as f32) as usize;
        spots.swap(i, j.min(i));
    }
    let mut rises: Vec<[f32; 2]> = Vec::new();
    for p in spots {
        if rises.len() == RISES {
            break;
        }
        if rises.iter().any(|r| (r[0] - p[0]).hypot(r[1] - p[1]) < SPACING) || !clear(p) || !open(patches, p) {
            continue;
        }
        rises.push(p);
    }
    if rises.is_empty() {
        return Ok(None);
    }

    // Raise each rise as a long, low swell: up to a unit high, four to
    // six across, turned at random. Every patch takes the same field,
    // so shared edge samples agree.
    let swells: Vec<_> = rises
        .iter()
        .map(|&[x, y]| {
            let turn = rng.range(0., std::f32::consts::PI);
            [x, y, rng.range(0.55, 1.05), rng.range(4., 6.), turn]
        })
        .collect();
    for patch in patches.iter_mut() {
        let (px, py) = ((patch.at[0] * 32) as f32, (patch.at[1] * 32) as f32);
        for r in 0..65 {
            for c in 0..65 {
                let (x, y) = (px + 0.5 * c as f32, py + 0.5 * r as f32);
                let lift: f32 = swells
                    .iter()
                    .map(|&[sx, sy, height, reach, turn]| {
                        let (sin, cos) = turn.sin_cos();
                        let (a, b) = ((x - sx) * cos + (y - sy) * sin, (y - sy) * cos - (x - sx) * sin);
                        height * (1. - ease((a / 1.4).hypot(b) / reach))
                    })
                    .sum();
                if lift > 0. {
                    let k = r * 65 + c;
                    let raised = i32::from(patch.heights[k]) + (lift * Z_UNITS).round() as i32;
                    patch.heights[k] = raised.clamp(0, i32::from(u16::MAX)) as u16;
                }
            }
        }
    }

    // Seat two or three stones of mixed size on each, off its crown.
    let mut ground = Ground { at: [layout.x, -96.], size: [(layout.len * 2.) as usize + 1, 385], step: 0.5, z: Vec::new() };
    ground.z = vec![None; ground.size[0] * ground.size[1]];
    for p in patches.iter().filter(|p| (-3..3).contains(&p.at[1])) {
        let x = p.at[0] * 64 - (2. * layout.x) as i32;
        let y = (p.at[1] * 32 + 96) * 2;
        for j in 0..=64 {
            for i in 0..=64 {
                let (gx, gy) = (x + i, y + j as i32);
                if gx >= 0 && (gx as usize) < ground.size[0] {
                    ground.z[gy as usize * ground.size[0] + gx as usize] = Some(p.z(i as usize, j));
                }
            }
        }
    }
    let roles = templates::roles_for("incursion");
    let warm = roles.resolve("role:cliff.rock")?;
    let earth = roles.resolve("role:ground.rock")?;
    let mut hulls = Vec::new();
    for [sx, sy, _, reach, turn] in swells {
        let count = if rng.unit() < 0.5 { 2 } else { 3 };
        for k in 0..count {
            let angle = turn + k as f32 * 2.2 + 0.5 * rng.signed();
            let r = reach * rng.range(0.2, 0.55);
            let (x, y) = (sx + r * angle.cos(), sy + r * angle.sin());
            let Some(z) = ground.sample(x, y) else { continue };
            let (span, rise) = if k == 0 { (rng.range(1.6, 2.5), rng.range(0.8, 1.3)) } else { (rng.range(0.7, 1.5), rng.range(0.35, 0.8)) };
            let mat = if k == 0 || rng.unit() < 0.6 { &warm } else { &earth };
            hulls.push(fragment(&mut rng, &ground, [x, y, z], span, rise, mat)?);
        }
    }
    Ok((!hulls.is_empty()).then(|| Instance { id: format!("live.{}.margin:0", layout.index), hulls }))
}
