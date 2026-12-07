//! Lines and per-vertex translucent surfaces shared by the marker drawers.
use std::f32::consts::TAU;

use crate::area::{Area, Shape};
use crate::form::RIM;
use crate::look::{self, WALL_HIGH, WALL_LOW};
use crate::mesh::{Line, Mesh, Tri, Vec3};
use crate::{FILL_ALPHA, LINE_ALPHA};

/// The plane a flat shape lies in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plane {
    /// x and y: on the floor.
    Floor,
    /// x and z: seen from the marker's side.
    Side,
    /// y and z: seen from the marker's front.
    Front,
}

impl Plane {
    /// The point of the plane's `(u, v)` through `centre`.
    pub fn point(self, centre: Vec3, u: f32, v: f32) -> Vec3 {
        let [x, y, z] = centre;
        match self {
            Plane::Floor => [x + u, y + v, z],
            Plane::Side => [x + u, y, z + v],
            Plane::Front => [x, y + u, z + v],
        }
    }
}

fn line_colour(c: [f32; 3]) -> [f32; 4] {
    [c[0], c[1], c[2], LINE_ALPHA]
}

fn fill_colour(c: [f32; 3]) -> [f32; 4] {
    [c[0], c[1], c[2], FILL_ALPHA]
}

/// `n` points round a circle of `radius`, counter-clockwise from +x.
pub fn circle(radius: f32, n: usize) -> Vec<[f32; 2]> {
    (0..n)
        .map(|i| {
            let (s, c) = (TAU * i as f32 / n as f32).sin_cos();
            [radius * c, radius * s]
        })
        .collect()
}

/// One line.
pub fn line(mesh: &mut Mesh, a: Vec3, b: Vec3, colour: [f32; 3]) {
    mesh.lines.push(Line {
        a,
        b,
        colour: line_colour(colour),
    });
}

/// The lines joining `points` in order, back to the first when `closed`:
/// one line a point when closed, one fewer when open.
pub fn path(mesh: &mut Mesh, points: &[Vec3], closed: bool, colour: [f32; 3]) {
    for pair in points.windows(2) {
        line(mesh, pair[0], pair[1], colour);
    }
    if closed && points.len() > 2 {
        line(mesh, points[points.len() - 1], points[0], colour);
    }
}

/// The faces of the flat polygon `points`, as a fan from its first
/// point: two fewer triangles than points.
pub fn fan(mesh: &mut Mesh, points: &[Vec3], colour: [f32; 3]) {
    for i in 1..points.len().saturating_sub(1) {
        mesh.tris.push(Tri::flat(
            [points[0], points[i], points[i + 1]],
            fill_colour(colour),
        ));
    }
}

/// A ring of `n` lines in `plane`.
pub fn ring(mesh: &mut Mesh, centre: Vec3, radius: f32, n: usize, plane: Plane, colour: [f32; 3]) {
    let points: Vec<Vec3> = circle(radius, n)
        .into_iter()
        .map(|[u, v]| plane.point(centre, u, v))
        .collect();
    path(mesh, &points, true, colour);
}

/// A filled disc on the floor: `n` triangles round its centre.
pub fn disc(mesh: &mut Mesh, centre: Vec3, radius: f32, n: usize, colour: [f32; 3]) {
    disc_in(mesh, centre, radius, n, Plane::Floor, colour);
}

/// A filled disc in `plane`: `n` triangles round its centre.
pub fn disc_in(
    mesh: &mut Mesh,
    centre: Vec3,
    radius: f32,
    n: usize,
    plane: Plane,
    colour: [f32; 3],
) {
    let rim = circle(radius, n);
    for i in 0..n {
        let (a, b) = (rim[i], rim[(i + 1) % n]);
        mesh.tris.push(Tri::flat(
            [
                centre,
                plane.point(centre, a[0], a[1]),
                plane.point(centre, b[0], b[1]),
            ],
            fill_colour(colour),
        ));
    }
}

/// The ground rim. The outside holds its colour while the band fades towards its open centre.
pub fn rim(mesh: &mut Mesh, radius: f32, segments: usize, rgb: [f32; 3]) {
    let outer = circle(radius, segments);
    let inner = shrunk(&outer, look::RIM_INNER_FRACTION);
    ribbon(
        mesh,
        &level(&outer, crate::LIFT),
        &level(&inner, crate::LIFT),
        rgb,
        look::RIM_EDGE_ALPHA,
        look::RIM_INNER_ALPHA,
    );
}

/// A strip between two corresponding, closed contours.
pub(crate) fn ribbon(
    mesh: &mut Mesh,
    from: &[Vec3],
    to: &[Vec3],
    [r, g, b]: [f32; 3],
    start: f32,
    end: f32,
) {
    let (lo, hi) = ([r, g, b, start], [r, g, b, end]);
    for i in 0..from.len() {
        let j = (i + 1) % from.len();
        mesh.tris.push(Tri {
            points: [from[i], from[j], to[j]],
            colours: [lo, lo, hi],
        });
        mesh.tris.push(Tri {
            points: [from[i], to[j], to[i]],
            colours: [lo, hi, hi],
        });
    }
}

/// Square grid at a horizontal slice of a zone. Even–odd crossings clip each line against
/// the actual outline, including gaps between the arms of a concave hill.
pub fn ground_grid(mesh: &mut Mesh, outline: &[[f32; 2]], z: f32, [r, g, b]: [f32; 3]) {
    let Some(&first) = outline.first() else {
        return;
    };
    let mut min = first;
    let mut max = first;
    for p in outline {
        for axis in 0..2 {
            min[axis] = min[axis].min(p[axis]);
            max[axis] = max[axis].max(p[axis]);
        }
    }
    let span = [max[0] - min[0], max[1] - min[1]];
    let step = look::grid_step(span[0].max(span[1]));
    if !step.is_finite() || step <= 0.0 {
        return;
    }
    let mut hits = Vec::with_capacity(outline.len());
    for axis in 0..2 {
        let along = 1 - axis;
        let centre = min[axis] + span[axis] * 0.5;
        let count = (span[axis] * 0.5 / step).ceil() as i32;
        for i in -count..=count {
            let cut = centre + i as f32 * step;
            if cut <= min[axis] || cut >= max[axis] {
                continue;
            }
            hits.clear();
            for (&a, &b) in outline.iter().zip(outline.iter().cycle().skip(1)) {
                // Half-open intervals count a vertex once when the line crosses it.
                if (a[axis] > cut) != (b[axis] > cut) {
                    let t = (cut - a[axis]) / (b[axis] - a[axis]);
                    hits.push(a[along] + t * (b[along] - a[along]));
                }
            }
            hits.sort_by(f32::total_cmp);
            let point = |v| if axis == 0 { [cut, v, z] } else { [v, cut, z] };
            for ends in hits.chunks_exact(2) {
                if ends[0] < ends[1] {
                    mesh.lines.push(Line {
                        a: point(ends[0]),
                        b: point(ends[1]),
                        colour: [r, g, b, look::GRID_ALPHA],
                    });
                }
            }
        }
    }
}

/// Paired chevrons on the floor point in the marker's local +x.
pub fn facing(mesh: &mut Mesh, from: f32, to: f32, rgb: [f32; 3]) {
    let length = to - from;
    let depth = length * look::CHEVRON_DEPTH;
    let width = length * look::CHEVRON_HALF_WIDTH;
    for tip in [from + depth, to] {
        let shoulder = tip - depth;
        path(
            mesh,
            &[
                [shoulder, -width, crate::LIFT],
                [tip, 0.0, crate::LIFT],
                [shoulder, width, crate::LIFT],
            ],
            false,
            rgb,
        );
    }
}

/// Counter-clockwise corners of a box footprint, in its own axes.
pub fn rectangle([x, y]: [f32; 2]) -> [[f32; 2]; 4] {
    [[-x, -y], [x, -y], [x, y], [-x, y]]
}

/// One closed wire outline at height `z`.
pub fn ground_outline(mesh: &mut Mesh, outline: &[[f32; 2]], z: f32, colour: [f32; 3]) {
    path(mesh, &level(outline, z), true, colour);
}

/// The points of `outline` at the height `z`.
pub fn level(outline: &[[f32; 2]], z: f32) -> Vec<Vec3> {
    outline.iter().map(|p| [p[0], p[1], z]).collect()
}

/// The points of `outline` scaled by `scale` round the origin.
pub fn shrunk(outline: &[[f32; 2]], scale: f32) -> Vec<[f32; 2]> {
    outline
        .iter()
        .map(|p| [p[0] * scale, p[1] * scale])
        .collect()
}

/// How often a wall stands a post on the outline of `area`: every
/// [`look::ROUND_POST_STEP`]th point of a circle, every point (a corner)
/// of anything else.
pub fn post_step(area: &Area) -> usize {
    match area.shape {
        Shape::Radius(_) => look::ROUND_POST_STEP,
        _ => 1,
    }
}

/// The boundary of `area` (docs/formats/game-markers/gametype-marker-forms.md,
/// "Boundaries"), the same in the edit and the play form: [`wall_of`]
/// its outline from its lowest to its highest.
pub fn wall(mesh: &mut Mesh, area: &Area, colour: [f32; 3]) {
    if let Shape::Sphere(radius) = area.shape {
        sphere_wall(mesh, &area.outline(), radius, colour);
        return;
    }
    wall_of(
        mesh,
        &area.outline(),
        -area.below,
        area.above,
        post_step(area),
        colour,
    );
}

/// Full edit boundary around a capture or plant plate. Its play rim already draws the
/// interval from the floor to the rim top on a prism's sides.
pub fn plate_boundary(mesh: &mut Mesh, area: &Area, colour: [f32; 3]) {
    let outline = area.outline();
    if let Shape::Sphere(radius) = area.shape {
        sphere_wall(mesh, &outline, radius, colour);
    } else {
        prism_wall(
            mesh,
            &outline,
            [-area.below, area.above],
            post_step(area),
            colour,
            Some([crate::LIFT, crate::LIFT + RIM]),
        );
    }
}

/// Latitude bands fade towards both poles. Their shared equator marks the true radius.
pub fn sphere_wall(mesh: &mut Mesh, equator: &[[f32; 2]], radius: f32, [r, g, b]: [f32; 3]) {
    let middle = level(equator, 0.0);
    path(mesh, &middle, true, [r, g, b]);
    for sign in [-1.0, 1.0] {
        let mut previous = middle.clone();
        let mut alpha = WALL_LOW;
        for latitude in [22.5_f32, 45.0, 67.5] {
            let (sine, cosine) = latitude.to_radians().sin_cos();
            let ring = level(&shrunk(equator, cosine), sign * sine * radius);
            let next = WALL_LOW + sine * (WALL_HIGH - WALL_LOW);
            ribbon(mesh, &previous, &ring, [r, g, b], alpha, next);
            previous = ring;
            alpha = next;
        }
        let pole = [0.0, 0.0, sign * radius];
        for (i, &p) in previous.iter().enumerate() {
            mesh.tris.push(Tri {
                points: [p, previous[(i + 1) % previous.len()], pole],
                colours: [[r, g, b, alpha], [r, g, b, alpha], [r, g, b, WALL_HIGH]],
            });
        }
    }
}

/// A wall over the floor outline `outline` between `low` and `high`:
///
/// - the outline at `low` at full alpha, the edge on the floor: k lines;
/// - the outline at `high` at a third of it: k lines;
/// - a post from `low` to `high` at every `step`th point: k / `step`
///   lines, rounded up;
/// - the translucent wall, two triangles an edge, each corner's alpha
///   [`WALL_LOW`] at `low` and [`WALL_HIGH`] at `high`, so the alpha
///   falls evenly up the wall: 2k triangles.
///
/// It has no floor and no lid.
pub fn wall_of(
    mesh: &mut Mesh,
    outline: &[[f32; 2]],
    low: f32,
    high: f32,
    step: usize,
    colour: [f32; 3],
) {
    prism_wall(mesh, outline, [low, high], step, colour, None);
}

fn prism_wall(
    mesh: &mut Mesh,
    outline: &[[f32; 2]],
    [low, high]: [f32; 2],
    step: usize,
    colour: [f32; 3],
    play_rim: Option<[f32; 2]>,
) {
    let [r, g, b] = colour;
    for (z, alpha) in [(low, LINE_ALPHA), (high, LINE_ALPHA / 3.0)] {
        if play_rim.is_some_and(|rim| rim.contains(&z)) {
            continue;
        }
        let points = level(outline, z);
        for (&from, &to) in points.iter().zip(points.iter().cycle().skip(1)) {
            mesh.lines.push(Line {
                a: from,
                b: to,
                colour: [r, g, b, alpha],
            });
        }
    }
    // Split the surface and the vertical seams at the shared scoring rim. Preserve
    // the full wall's fade across the gap, including for zones lower than the rim.
    let [rim_low, rim_high] = play_rim.unwrap_or([high, high]);
    let alpha = |z: f32| {
        let t = (z - low) / (high - low);
        (1.0 - t) * WALL_LOW + t * WALL_HIGH
    };
    for [from, to] in [[low, high.min(rim_low)], [low.max(rim_high), high]] {
        if to <= from {
            continue;
        }
        let (bottom, top) = (level(outline, from), level(outline, to));
        for i in (0..outline.len()).step_by(step.max(1)) {
            mesh.lines.push(Line {
                a: bottom[i],
                b: top[i],
                colour: [r, g, b, look::WALL_POST_ALPHA],
            });
        }
        ribbon(mesh, &bottom, &top, colour, alpha(from), alpha(to));
    }
}

/// An arrow of three lines: the shaft from `from` to `to` and two wings
/// back from the tip, each a quarter of the shaft long, spread along
/// `side` (a unit vector across the shaft).
pub fn arrow(mesh: &mut Mesh, from: Vec3, to: Vec3, side: Vec3, colour: [f32; 3]) {
    line(mesh, from, to, colour);
    let wing: Vec3 = std::array::from_fn(|i| (to[i] - from[i]) * 0.25);
    let length = wing.iter().map(|c| c * c).sum::<f32>().sqrt();
    for sign in [1.0, -1.0] {
        let back: Vec3 = std::array::from_fn(|i| to[i] - wing[i] + sign * length * side[i]);
        line(mesh, to, back, colour);
    }
}

/// An octahedron of `radius` round `centre`: 12 lines and 8 triangles.
pub fn diamond(mesh: &mut Mesh, centre: Vec3, radius: f32, colour: [f32; 3]) {
    let [x, y, z] = centre;
    let (top, bottom) = ([x, y, z + radius], [x, y, z - radius]);
    let belt = [
        [x + radius, y, z],
        [x, y + radius, z],
        [x - radius, y, z],
        [x, y - radius, z],
    ];
    path(mesh, &belt, true, colour);
    for i in 0..4 {
        let (a, b) = (belt[i], belt[(i + 1) % 4]);
        line(mesh, a, top, colour);
        line(mesh, a, bottom, colour);
        for points in [[a, b, top], [b, a, bottom]] {
            mesh.tris.push(Tri::flat(points, fill_colour(colour)));
        }
    }
}

/// A ball as three rings of `n` lines, one in each plane: 3n lines.
pub fn ball(mesh: &mut Mesh, centre: Vec3, radius: f32, n: usize, colour: [f32; 3]) {
    for plane in [Plane::Floor, Plane::Side, Plane::Front] {
        ring(mesh, centre, radius, n, plane, colour);
    }
}

/// The faces of the flat polygon `points` as an opaque glyph
/// ([`look::GLYPH_ALPHA`]): a shape that carries its meaning without hue.
pub fn glyph(mesh: &mut Mesh, points: &[Vec3], [r, g, b]: [f32; 3]) {
    for i in 1..points.len().saturating_sub(1) {
        mesh.tris.push(Tri::flat(
            [points[0], points[i], points[i + 1]],
            [r, g, b, look::GLYPH_ALPHA],
        ));
    }
}

/// Diagonal hatching across the outline at height `z`, a danger's top:
/// lines along (1, 1) half a [`look::grid_step`] of the longer side apart,
/// clipped even-odd to the outline as [`ground_grid`] clips its lines.
/// A two-unit square takes 11 lines.
pub fn hatch(mesh: &mut Mesh, outline: &[[f32; 2]], z: f32, [r, g, b]: [f32; 3]) {
    let Some(&first) = outline.first() else {
        return;
    };
    let (mut min, mut max) = (first, first);
    for p in outline {
        for axis in 0..2 {
            min[axis] = min[axis].min(p[axis]);
            max[axis] = max[axis].max(p[axis]);
        }
    }
    let step = look::grid_step((max[0] - min[0]).max(max[1] - min[1])) * 0.5;
    if !step.is_finite() || step <= 0.0 {
        return;
    }
    // A point's distance across the hatching, along (1, -1) / sqrt 2, and
    // along it, along (1, 1) / sqrt 2.
    let s = std::f32::consts::FRAC_1_SQRT_2;
    let across = |p: [f32; 2]| (p[0] - p[1]) * s;
    let along = |p: [f32; 2]| (p[0] + p[1]) * s;
    let (low, high) = outline
        .iter()
        .map(|&p| across(p))
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(l, h), d| {
            (l.min(d), h.max(d))
        });
    let mut hits = Vec::with_capacity(outline.len());
    for i in (low / step).floor() as i32..=(high / step).ceil() as i32 {
        let cut = i as f32 * step;
        if cut <= low || cut >= high {
            continue;
        }
        hits.clear();
        for (&a, &b) in outline.iter().zip(outline.iter().cycle().skip(1)) {
            let (da, db) = (across(a), across(b));
            // Half-open intervals count a vertex once when the line crosses it.
            if (da > cut) != (db > cut) {
                let t = (cut - da) / (db - da);
                hits.push(along(a) + t * (along(b) - along(a)));
            }
        }
        hits.sort_by(f32::total_cmp);
        // The point `cut` across and `v` along.
        let point = |v: f32| [(v + cut) * s, (v - cut) * s, z];
        for ends in hits.chunks_exact(2) {
            if ends[0] < ends[1] {
                mesh.lines.push(Line {
                    a: point(ends[0]),
                    b: point(ends[1]),
                    colour: [r, g, b, look::HATCH_ALPHA],
                });
            }
        }
    }
}

/// The small stake a hill, territory or site stands at its centre (Halo 3
/// Forge's ground marker under its plasma boundary): a square pyramid of
/// [`look::STAKE`], 8 lines and 4 faces.
pub fn stake(mesh: &mut Mesh, colour: [f32; 3]) {
    let [half, height] = look::STAKE;
    let foot = level(
        &[[half, 0.0], [0.0, half], [-half, 0.0], [0.0, -half]],
        crate::LIFT,
    );
    let apex = [0.0, 0.0, height];
    path(mesh, &foot, true, colour);
    for i in 0..4 {
        line(mesh, foot[i], apex, colour);
        mesh.tris.push(Tri::flat(
            [foot[i], foot[(i + 1) % 4], apex],
            fill_colour(colour),
        ));
    }
}

/// The small start-location cone at an item spawner's home (Halo 3
/// Forge's "little blue cone", about a grenade): [`look::START_CONE`], a
/// ring of 8 lines, 4 slant lines and 8 opaque faces.
pub fn start_cone(mesh: &mut Mesh, colour: [f32; 3]) {
    let [radius, height] = look::START_CONE;
    let foot = level(&circle(radius, 8), crate::LIFT);
    let apex = [0.0, 0.0, crate::LIFT + height];
    path(mesh, &foot, true, colour);
    for p in foot.iter().step_by(2) {
        line(mesh, *p, apex, colour);
    }
    let [r, g, b] = colour;
    for i in 0..8 {
        mesh.tris.push(Tri::flat(
            [foot[i], foot[(i + 1) % 8], apex],
            [r, g, b, look::GLYPH_ALPHA],
        ));
    }
}

/// `count` pips in a row across y at `x`, on the floor: each an opaque
/// diamond of [`look::PIP`], two faces.
pub fn pips(mesh: &mut Mesh, x: f32, count: usize, colour: [f32; 3]) {
    let h = look::PIP;
    let span = count.saturating_sub(1) as f32 * look::PIP_STEP;
    for i in 0..count {
        let y = -span / 2.0 + i as f32 * look::PIP_STEP;
        let diamond = [
            [x + h, y, crate::LIFT],
            [x, y + h, crate::LIFT],
            [x - h, y, crate::LIFT],
            [x, y - h, crate::LIFT],
        ];
        glyph(mesh, &diamond, colour);
    }
}
