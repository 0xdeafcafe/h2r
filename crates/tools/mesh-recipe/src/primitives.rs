//! Closed primitive surfaces in world coordinates, with outward CCW triangles.

use std::collections::HashSet;
use std::f64::consts::TAU;

use mesh_edit::math;

use crate::Kind;

const MAX_TRIANGLES: usize = 8_000;
type Point = [f64; 3];
type Flat = [f64; 2];
type Face = [Point; 3];

pub(crate) fn make(kind: &Kind) -> Result<Vec<[[f32; 3]; 3]>, String> {
    let faces = match kind {
        Kind::Box { size, bevel } | Kind::Plate { size, bevel } => cuboid(*size, *bevel),
        Kind::Loft { sections } => loft(sections),
        Kind::Extrude { outline, height } => extrude(outline, *height),
        Kind::Revolve { profile, segments } => revolve(profile, *segments),
        Kind::Tube {
            path,
            radius,
            segments,
        } => tube(path, *radius, *segments),
    }?;
    let rounded = faces
        .into_iter()
        .map(round_face)
        .collect::<Result<Vec<_>, _>>()?;
    let sweep = match kind {
        Kind::Loft { .. } => Some("Loft"),
        Kind::Tube { .. } => Some("Tube"),
        _ => None,
    };
    if let Some(label) = sweep {
        let world_faces: Vec<_> = rounded.iter().map(|face| face.map(widen)).collect();
        check_sweep(&world_faces, label)?;
    }
    Ok(rounded)
}

fn round_face(face: Face) -> Result<[[f32; 3]; 3], String> {
    let rounded = face.map(|point| point.map(|x| x as f32));
    let [a, b, c] = rounded;
    let normal = math::normalize(math::cross(math::sub(b, a), math::sub(c, a)));
    if rounded.iter().flatten().any(|x| !x.is_finite())
        || normal.iter().any(|x| !x.is_finite())
        || dot(face_normal(face), widen(normal)) <= 0.0
    {
        return Err("Primitive makes a degenerate triangle in world coordinates".into());
    }
    Ok(rounded)
}

fn budget(triangles: Option<usize>) -> Result<usize, String> {
    triangles
        .filter(|&count| count <= MAX_TRIANGLES)
        .ok_or_else(|| format!("Primitive exceeds {MAX_TRIANGLES} triangles"))
}

fn ring_budget(rings: usize, points: usize) -> Result<usize, String> {
    // Two triangles per side quad and n - 2 for each cap.
    budget(
        rings
            .checked_mul(points)
            .and_then(|n| n.checked_mul(2))
            .and_then(|n| n.checked_sub(4)),
    )
}

fn cuboid(size: [f32; 3], bevel: f32) -> Result<Vec<Face>, String> {
    if size.iter().any(|x| !x.is_finite() || *x <= 0.0) {
        return Err(
            "Box or plate has zero size or an invalid side. Give three positive lengths".into(),
        );
    }
    let half = widen(size).map(|x| x * 0.5);
    let bevel = f64::from(bevel);
    if !bevel.is_finite() || bevel < 0.0 || half.iter().any(|&h| bevel >= h) {
        return Err("Bevel must be non-negative and smaller than each half-size".into());
    }
    let corner = |sign: Point, outer_axis| {
        std::array::from_fn(|axis| {
            let inset = if axis == outer_axis { 0.0 } else { bevel };
            sign[axis] * (half[axis] - inset)
        })
    };
    let mut faces = Vec::with_capacity(if bevel == 0.0 { 12 } else { 44 });
    let mut outward = |triangle: Face| {
        let [a, b, c] = triangle;
        if dot(face_normal(triangle), a) > 0.0 {
            faces.push([a, b, c]);
        } else {
            faces.push([a, c, b]);
        }
    };
    let mut quad = |[a, b, c, d]: [Point; 4]| {
        outward([a, b, c]);
        outward([a, c, d]);
    };
    for axis in 0..3 {
        let u = (axis + 1) % 3;
        let v = (axis + 2) % 3;
        for side in [-1.0, 1.0] {
            quad(
                [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]].map(|[s, t]| {
                    let mut sign = [side; 3];
                    sign[u] = s;
                    sign[v] = t;
                    corner(sign, axis)
                }),
            );
        }
        if bevel > 0.0 {
            for s in [-1.0, 1.0] {
                for t in [-1.0, 1.0] {
                    let mut lo = [-1.0; 3];
                    lo[u] = s;
                    lo[v] = t;
                    let mut hi = lo;
                    hi[axis] = 1.0;
                    quad([corner(lo, u), corner(hi, u), corner(hi, v), corner(lo, v)]);
                }
            }
        }
    }
    if bevel > 0.0 {
        for x in [-1.0, 1.0] {
            for y in [-1.0, 1.0] {
                for z in [-1.0, 1.0] {
                    outward([0, 1, 2].map(|axis| corner([x, y, z], axis)));
                }
            }
        }
    }
    Ok(faces)
}

fn extrude(outline: &[[f32; 2]], height: f32) -> Result<Vec<Face>, String> {
    if outline.len() < 3 || !height.is_finite() || height <= 0.0 {
        return Err("Extrude needs at least three outline points and a positive height".into());
    }
    let mut faces = Vec::with_capacity(ring_budget(2, outline.len())?);
    let flat: Vec<_> = outline.iter().map(|p| p.map(f64::from)).collect();
    check_polygon(&flat, "Extrude outline")?;
    let cap = triangulate(&flat, "Extrude outline")?;
    let bottom: Vec<_> = flat.iter().map(|&[x, y]| [x, y, 0.0]).collect();
    let top: Vec<_> = flat
        .iter()
        .map(|&[x, y]| [x, y, f64::from(height)])
        .collect();
    join_rings(&mut faces, &bottom, &top);
    add_cap(&mut faces, &bottom, &cap, true);
    add_cap(&mut faces, &top, &cap, false);
    Ok(faces)
}

fn loft(sections: &[Vec<[f32; 3]>]) -> Result<Vec<Face>, String> {
    let Some(first) = sections.first() else {
        return Err("Loft needs at least two sections".into());
    };
    if sections.len() < 2 || first.len() < 3 {
        return Err("Loft needs at least two sections of three or more points".into());
    }
    let count = ring_budget(sections.len(), first.len())?;
    if sections.iter().any(|ring| ring.len() != first.len()) {
        return Err("Loft sections must have the same number of points".into());
    }
    let rings: Vec<Vec<Point>> = sections
        .iter()
        .map(|ring| ring.iter().copied().map(widen).collect())
        .collect();
    let mut caps = Vec::new();
    let mut previous: Option<(Point, Point)> = None;
    for (index, ring) in rings.iter().enumerate() {
        let label = format!("Loft section {}", index + 1);
        let origin = ring[0];
        let centred: Vec<_> = ring.iter().map(|&p| sub(p, origin)).collect();
        let normal = centred
            .windows(2)
            .fold([0.0; 3], |n, edge| add(n, cross(edge[0], edge[1])));
        let Some(normal) = unit(normal) else {
            return Err(format!("{label} must have a finite, non-zero area"));
        };
        let span = centred.iter().copied().map(length).fold(0.0, f64::max);
        if centred.iter().any(|&p| dot(normal, p).abs() > span * 1e-6) {
            return Err(format!("{label} must be planar"));
        }
        let axes = projection(normal);
        let flat: Vec<_> = centred.iter().map(|&p| flatten(p, axes)).collect();
        check_polygon(&flat, &label)?;
        if index == 0 || index + 1 == rings.len() {
            caps.push(triangulate(&flat, &label)?);
        }
        let centre = add(
            origin,
            scale(
                centred.iter().copied().fold([0.0; 3], add),
                1.0 / ring.len() as f64,
            ),
        );
        if let Some((prior_centre, prior_normal)) = previous {
            let step = sub(centre, prior_centre);
            if dot(prior_normal, step) <= 0.0 || dot(normal, step) <= 0.0 {
                return Err(format!(
                    "Loft sections {} and {} point inside out. Wind each ring along the loft",
                    index,
                    index + 1,
                ));
            }
        }
        previous = Some((centre, normal));
    }
    capped_sweep(&rings, &caps[0], &caps[1], count, "Loft")
}

fn revolve(profile: &[[f32; 2]], segments: usize) -> Result<Vec<Face>, String> {
    if profile.len() < 2 || segments < 3 {
        return Err("Revolve needs at least two profile points and three segments".into());
    }
    let start_pole = profile[0][0] == 0.0;
    let end_pole = profile[profile.len() - 1][0] == 0.0;
    let poles = usize::from(start_pole) + usize::from(end_pole);
    // Each positive-radius ring introduces two triangles per segment across
    // the surface and caps. Each endpoint pole removes both of those.
    let count = budget(
        (profile.len() - poles)
            .checked_mul(segments)
            .and_then(|n| n.checked_mul(2)),
    )?;
    if count == 0 {
        return Err("Revolve needs a positive radius somewhere on the profile".into());
    }
    let mut section: Vec<Flat> = profile.iter().map(|p| p.map(f64::from)).collect();
    for (i, &[radius, z]) in section.iter().enumerate() {
        if !radius.is_finite()
            || !z.is_finite()
            || radius < 0.0
            || (radius == 0.0 && i > 0 && i + 1 < profile.len())
        {
            return Err("Revolve radii must be positive, with zero allowed at the ends".into());
        }
    }
    // Close the radial section along the axis. This checks cap crossings,
    // profile crossings and winding, including profiles with overhangs.
    if !end_pole {
        section.push([0.0, section[section.len() - 1][1]]);
    }
    if !start_pole {
        section.push([0.0, section[0][1]]);
    }
    check_polygon(&section, "Revolve profile")?;

    let circle = circle(segments);
    let ring = |[radius, z]: [f32; 2]| -> Vec<Point> {
        let r = f64::from(radius);
        let z = f64::from(z);
        circle
            .iter()
            .map(|&[x, y]| {
                if r == 0.0 {
                    [0.0, 0.0, z]
                } else {
                    [r * x, r * y, z]
                }
            })
            .collect()
    };
    let mut faces = Vec::with_capacity(count);
    let mut a = ring(profile[0]);
    if !start_pole {
        let centre = [0.0, 0.0, a[0][2]];
        for i in 0..segments {
            faces.push([centre, a[(i + 1) % segments], a[i]]);
        }
    }
    for (i, &point) in profile[1..].iter().enumerate() {
        let b = ring(point);
        for j in 0..segments {
            let next = (j + 1) % segments;
            if profile[i][0] > 0.0 {
                faces.push([a[j], a[next], b[next]]);
            }
            if point[0] > 0.0 {
                faces.push([a[j], b[next], b[j]]);
            }
        }
        a = b;
    }
    if !end_pole {
        let centre = [0.0, 0.0, a[0][2]];
        for i in 0..segments {
            faces.push([centre, a[i], a[(i + 1) % segments]]);
        }
    }
    Ok(faces)
}

fn tube(path: &[[f32; 3]], radius: f32, segments: usize) -> Result<Vec<Face>, String> {
    if path.len() < 2 || segments < 3 || !radius.is_finite() || radius <= 0.0 {
        return Err("Tube needs two path points, three segments, and a positive radius".into());
    }
    let count = ring_budget(path.len(), segments)?;
    let path: Vec<_> = path.iter().copied().map(widen).collect();
    let directions = path
        .windows(2)
        .map(|pair| unit(sub(pair[1], pair[0])).ok_or("Tube path has a zero or non-finite step"))
        .collect::<Result<Vec<_>, _>>()?;
    let mut previous = directions[0];
    let axes = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let initial_axis = axes
        .into_iter()
        .min_by(|&a, &b| dot(a, previous).abs().total_cmp(&dot(b, previous).abs()))
        .unwrap();
    let mut u = unit(cross(initial_axis, previous)).unwrap();
    let circle = circle(segments);
    let mut rings = Vec::with_capacity(path.len());
    for (i, &centre) in path.iter().enumerate() {
        let tangent = if i == 0 {
            directions[0]
        } else if i == directions.len() {
            directions[i - 1]
        } else {
            unit(add(directions[i - 1], directions[i]))
                .ok_or("Tube path doubles back at a point")?
        };
        // Transport the last radial direction by the shortest rotation
        // between the two tangents. The ring normal bisects turns.
        let divisor = 1.0 + dot(previous, tangent);
        if divisor <= 1e-12 {
            return Err("Tube path turns back too sharply".into());
        }
        u = unit(sub(
            u,
            scale(add(previous, tangent), dot(u, tangent) / divisor),
        ))
        .ok_or("Tube path cannot form a ring at a turn")?;
        let v = cross(tangent, u);
        rings.push(
            circle
                .iter()
                .map(|&[x, y]| {
                    add(
                        centre,
                        scale(add(scale(u, x), scale(v, y)), f64::from(radius)),
                    )
                })
                .collect(),
        );
        previous = tangent;
    }
    let cap: Vec<_> = (1..segments - 1).map(|i| [0, i, i + 1]).collect();
    capped_sweep(&rings, &cap, &cap, count, "Tube")
}

fn capped_sweep(
    rings: &[Vec<Point>],
    start: &[[usize; 3]],
    end: &[[usize; 3]],
    count: usize,
    label: &str,
) -> Result<Vec<Face>, String> {
    // Unique ring vertices prevent unintended joins between sections.
    let mut vertices = HashSet::new();
    for p in rings.iter().flatten() {
        let rounded = p.map(|x| x as f32);
        let key = rounded.map(|x| if x == 0.0 { 0 } else { x.to_bits() });
        if rounded.iter().any(|x| !x.is_finite()) || !vertices.insert(key) {
            return Err(format!(
                "{label} has coincident or non-finite ring vertices"
            ));
        }
    }

    let mut faces = Vec::with_capacity(count);
    for pair in rings.windows(2) {
        join_rings(&mut faces, &pair[0], &pair[1]);
    }
    add_cap(&mut faces, &rings[0], start, true);
    add_cap(&mut faces, &rings[rings.len() - 1], end, false);
    Ok(faces)
}

fn circle(segments: usize) -> Vec<Flat> {
    (0..segments)
        .map(|i| {
            let (sin, cos) = (TAU * i as f64 / segments as f64).sin_cos();
            [cos, sin]
        })
        .collect()
}

fn join_rings(faces: &mut Vec<Face>, a: &[Point], b: &[Point]) {
    for i in 0..a.len() {
        let next = (i + 1) % a.len();
        faces.push([a[i], a[next], b[next]]);
        faces.push([a[i], b[next], b[i]]);
    }
}

fn add_cap(faces: &mut Vec<Face>, ring: &[Point], cap: &[[usize; 3]], reverse: bool) {
    for &[a, b, c] in cap {
        faces.push(if reverse {
            [ring[a], ring[c], ring[b]]
        } else {
            [ring[a], ring[b], ring[c]]
        });
    }
}

fn check_polygon(points: &[Flat], label: &str) -> Result<(), String> {
    let n = points.len();
    if n < 3 || points.iter().flatten().any(|x| !x.is_finite()) {
        return Err(format!("{label} needs at least three finite points"));
    }
    for i in 0..n {
        let a = points[(i + n - 1) % n];
        let b = points[i];
        let c = points[(i + 1) % n];
        if b == c || (turn(a, b, c) == 0.0 && !between(a, c, b)) {
            return Err(format!("{label} has a repeated point or doubles back"));
        }
        for j in i + 2..n {
            if i == 0 && j == n - 1 {
                continue;
            }
            if segments_meet([b, c], [points[j], points[(j + 1) % n]]) {
                return Err(format!("{label} intersects itself"));
            }
        }
    }
    let area: f64 = points.windows(2).map(|p| turn(points[0], p[0], p[1])).sum();
    if area <= 0.0 {
        return Err(format!(
            "{label} is inside out or has zero size. Use an anticlockwise outline"
        ));
    }
    Ok(())
}

fn triangulate(points: &[Flat], label: &str) -> Result<Vec<[usize; 3]>, String> {
    let origin = points[0];
    let span = points
        .iter()
        .map(|&[x, y]| (x - origin[0]).abs().max((y - origin[1]).abs()))
        .fold(0.0, f64::max);
    let flat: Vec<_> = points
        .iter()
        .map(|&[x, y]| {
            [
                ((x - origin[0]) / span) as f32,
                ((y - origin[1]) / span) as f32,
                0.0,
            ]
        })
        .collect();
    let cap = mesh_edit::triangulate(&flat);
    // The general mesh editor can fall back to a fan. Verify each triangle
    // remains inside the simple polygon's oriented triangulation.
    if cap.len() != points.len() - 2
        || cap
            .iter()
            .any(|&[a, b, c]| turn(points[a], points[b], points[c]) <= 0.0)
    {
        return Err(format!(
            "{label} cannot be triangulated without a degenerate or reversed face"
        ));
    }
    Ok(cap)
}

fn check_sweep(faces: &[Face], label: &str) -> Result<(), String> {
    let origin = faces[0][0];
    let volume: f64 = faces
        .iter()
        .map(|&face| dot(sub(face[0], origin), face_normal(face)))
        .sum();
    if volume <= 0.0 {
        return Err(format!("{label} has no positive enclosed volume"));
    }

    let mut surfaces: Vec<_> = faces.iter().copied().map(Surface::new).collect();
    let bounds = |axis| {
        let lo = surfaces
            .iter()
            .map(|s| s.min[axis])
            .fold(f64::INFINITY, f64::min);
        let hi = surfaces
            .iter()
            .map(|s| s.max[axis])
            .fold(f64::NEG_INFINITY, f64::max);
        hi - lo
    };
    let axis = (0..3)
        .max_by(|&a, &b| bounds(a).total_cmp(&bounds(b)))
        .unwrap();
    surfaces.sort_unstable_by(|a, b| a.min[axis].total_cmp(&b.min[axis]));
    for (i, a) in surfaces.iter().enumerate() {
        for b in &surfaces[i + 1..] {
            if b.min[axis] > a.max[axis] {
                break;
            }
            if (0..3).all(|axis| a.min[axis] <= b.max[axis] && b.min[axis] <= a.max[axis])
                && (a.intersects_edges(b) || b.intersects_edges(a))
            {
                return Err(format!("{label} surface intersects itself"));
            }
        }
    }
    Ok(())
}

struct Surface {
    points: Face,
    normal: Point,
    axes: [usize; 2],
    flat: [Flat; 3],
    min: Point,
    max: Point,
}

impl Surface {
    fn new(points: Face) -> Self {
        let [a, b, c] = points;
        let normal = face_normal(points);
        let axes = projection(normal);
        Self {
            points,
            normal: unit(normal).unwrap(),
            axes,
            flat: points.map(|p| flatten(p, axes)),
            min: std::array::from_fn(|i| a[i].min(b[i]).min(c[i])),
            max: std::array::from_fn(|i| a[i].max(b[i]).max(c[i])),
        }
    }

    fn plane_distance(&self, point: Point) -> f64 {
        let offset = sub(point, self.points[0]);
        let distance = dot(self.normal, offset);
        if distance.abs() <= 1e-12 * length(offset) {
            0.0
        } else {
            distance
        }
    }

    fn contains_flat(&self, p: Flat) -> bool {
        (0..3).all(|i| {
            let a = self.flat[i];
            let b = self.flat[(i + 1) % 3];
            let epsilon =
                1e-12 * (b[0] - a[0]).hypot(b[1] - a[1]) * (p[0] - a[0]).hypot(p[1] - a[1]);
            turn(a, b, p) >= -epsilon
        })
    }

    fn intersects_edges(&self, other: &Self) -> bool {
        let distance = other.points.map(|p| self.plane_distance(p));
        for i in 0..3 {
            let j = (i + 1) % 3;
            let a = other.points[i];
            let b = other.points[j];
            let da = distance[i];
            let db = distance[j];
            let a_shared = self.points.contains(&a);
            let b_shared = self.points.contains(&b);
            if a_shared && b_shared {
                continue;
            }
            let pa = flatten(a, self.axes);
            let pb = flatten(b, self.axes);
            if (da == 0.0 && !a_shared && self.contains_flat(pa))
                || (db == 0.0 && !b_shared && self.contains_flat(pb))
            {
                return true;
            }
            if da == 0.0 && db == 0.0 {
                for k in 0..3 {
                    let c = self.flat[k];
                    let d = self.flat[(k + 1) % 3];
                    if pa == c || pa == d || pb == c || pb == d {
                        // Only the shared endpoint is allowed to touch.
                        if (c != pa && c != pb && turn(pa, pb, c) == 0.0 && between(pa, pb, c))
                            || (d != pa && d != pb && turn(pa, pb, d) == 0.0 && between(pa, pb, d))
                        {
                            return true;
                        }
                    } else if segments_meet([pa, pb], [c, d]) {
                        return true;
                    }
                }
            } else if da * db < 0.0 {
                let crossing = add(a, scale(sub(b, a), da / (da - db)));
                if self.contains_flat(flatten(crossing, self.axes)) {
                    return true;
                }
            }
        }
        false
    }
}

fn segments_meet([a, b]: [Flat; 2], [c, d]: [Flat; 2]) -> bool {
    let ac = turn(a, b, c);
    let ad = turn(a, b, d);
    let ca = turn(c, d, a);
    let cb = turn(c, d, b);
    (ac * ad < 0.0 && ca * cb < 0.0)
        || (ac == 0.0 && between(a, b, c))
        || (ad == 0.0 && between(a, b, d))
        || (ca == 0.0 && between(c, d, a))
        || (cb == 0.0 && between(c, d, b))
}

fn between(a: Flat, b: Flat, p: Flat) -> bool {
    (0..2).all(|i| a[i].min(b[i]) <= p[i] && p[i] <= a[i].max(b[i]))
}

fn turn(a: Flat, b: Flat, c: Flat) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn projection(normal: Point) -> [usize; 2] {
    let axis = (0..3)
        .max_by(|&a, &b| normal[a].abs().total_cmp(&normal[b].abs()))
        .unwrap();
    let mut axes = [(axis + 1) % 3, (axis + 2) % 3];
    if normal[axis] < 0.0 {
        axes.swap(0, 1);
    }
    axes
}

fn flatten(point: Point, [u, v]: [usize; 2]) -> Flat {
    [point[u], point[v]]
}

fn widen(p: [f32; 3]) -> Point {
    p.map(f64::from)
}

fn add(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] + b[i])
}

fn sub(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}

fn scale(a: Point, s: f64) -> Point {
    a.map(|x| x * s)
}

fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn face_normal([a, b, c]: Face) -> Point {
    cross(sub(b, a), sub(c, a))
}

fn length(a: Point) -> f64 {
    dot(a, a).sqrt()
}

fn unit(a: Point) -> Option<Point> {
    let len = length(a);
    (len.is_finite() && len > 0.0).then(|| scale(a, len.recip()))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn closed_volume(faces: &[[[f32; 3]; 3]]) -> f64 {
        let key = |p: [f32; 3]| p.map(|x| if x == 0.0 { 0 } else { x.to_bits() });
        let mut edges = BTreeMap::new();
        let mut volume = 0.0;
        for &face in faces {
            let [a, b, c] = face.map(widen);
            assert!(length(face_normal([a, b, c])) > 0.0);
            volume += dot(a, cross(b, c)) / 6.0;
            let [a, b, c] = face.map(key);
            for (from, to) in [(a, b), (b, c), (c, a)] {
                assert_ne!(from, to);
                let (edge, direction) = if from < to {
                    ((from, to), 1)
                } else {
                    ((to, from), -1)
                };
                let (count, balance) = edges.entry(edge).or_insert((0, 0));
                *count += 1;
                *balance += direction;
            }
        }
        assert!(edges.values().all(|&value| value == (2, 0)), "{edges:?}");
        assert!(volume > 0.0);
        volume
    }

    fn assert_volume(faces: &[[[f32; 3]; 3]], expected: f64) {
        let volume = closed_volume(faces);
        assert!(
            (volume - expected).abs() < 1e-5,
            "volume {volume}, expected {expected}"
        );
    }

    fn square(x: f32) -> Vec<[f32; 3]> {
        // Winding normal points along -X.
        vec![
            [x, -1.0, -1.0],
            [x, -1.0, 1.0],
            [x, 1.0, 1.0],
            [x, 1.0, -1.0],
        ]
    }

    #[test]
    fn box_and_plate_are_centred_with_closed_chamfers() {
        for (size, plate) in [([2.0, 4.0, 6.0], false), ([4.0, 2.0, 0.5], true)] {
            let shape = |bevel| {
                if plate {
                    Kind::Plate { size, bevel }
                } else {
                    Kind::Box { size, bevel }
                }
            };
            let full = f64::from(size[0] * size[1] * size[2]);
            let plain = make(&shape(0.0)).unwrap();
            assert_eq!(plain.len(), 12);
            assert_volume(&plain, full);
            let bevelled = make(&shape(0.125)).unwrap();
            assert_eq!(bevelled.len(), 44);
            assert!(closed_volume(&bevelled) < full);
            for (axis, extent) in size.into_iter().enumerate() {
                let coordinates = || bevelled.iter().flatten().map(|p| p[axis]);
                assert_eq!(coordinates().fold(f32::INFINITY, f32::min), -extent * 0.5);
                assert_eq!(
                    coordinates().fold(f32::NEG_INFINITY, f32::max),
                    extent * 0.5
                );
            }
        }
    }

    #[test]
    fn extrude_caps_a_concave_outline() {
        let faces = make(&Kind::Extrude {
            outline: vec![
                [0.0, 0.0],
                [2.0, 0.0],
                [2.0, 1.0],
                [1.0, 1.0],
                [1.0, 2.0],
                [0.0, 2.0],
            ],
            height: 2.0,
        })
        .unwrap();
        assert_eq!(faces.len(), 20);
        assert_volume(&faces, 6.0);
        let caps: Vec<_> = faces
            .iter()
            .filter(|f| f[0][2] == f[1][2] && f[1][2] == f[2][2])
            .collect();
        assert_eq!(caps.len(), 8);
        for &&face in &caps {
            assert_eq!(
                face_normal(face.map(widen))[2].is_sign_positive(),
                face[0][2] > 0.0
            );
        }
    }

    #[test]
    fn loft_can_run_along_negative_x() {
        let faces = make(&Kind::Loft {
            sections: vec![square(1.0), square(-2.0)],
        })
        .unwrap();
        assert_eq!(faces.len(), 12);
        assert_volume(&faces, 12.0);
    }

    #[test]
    fn revolve_closes_rims_and_poles() {
        let area = 4.0 * (TAU / 8.0).sin();
        for (profile, count, expected) in [
            (vec![[1.0, 0.0], [1.0, 2.0]], 32, 2.0 * area),
            (vec![[1.0, 0.0], [0.0, 3.0]], 16, area),
            (vec![[0.0, -3.0], [1.0, 0.0], [0.0, 3.0]], 16, 2.0 * area),
            (
                vec![[1.0, 0.0], [2.0, 0.0], [2.0, 1.0], [1.0, 1.0]],
                64,
                4.0 * area,
            ),
        ] {
            let faces = make(&Kind::Revolve {
                profile,
                segments: 8,
            })
            .unwrap();
            assert_eq!(faces.len(), count);
            assert_volume(&faces, expected);
        }
    }

    #[test]
    fn tube_caps_straight_and_bent_paths() {
        let mut path = vec![[0.0, 0.0, 0.0], [2.0, 0.0, 0.0]];
        let faces = make(&Kind::Tube {
            path: path.clone(),
            radius: 1.0,
            segments: 8,
        })
        .unwrap();
        assert_eq!(faces.len(), 28);
        assert_volume(&faces, 8.0 * (TAU / 8.0).sin());
        path.push([2.0, 2.0, 0.0]);
        let faces = make(&Kind::Tube {
            path,
            radius: 0.25,
            segments: 8,
        })
        .unwrap();
        assert_eq!(faces.len(), 44);
        closed_volume(&faces);
    }

    #[test]
    fn rejects_degenerate_or_reversed_inputs() {
        let mut wrong = square(-2.0);
        wrong.reverse();
        let mut warped = square(-2.0);
        warped[2][0] -= 0.25;
        for kind in [
            Kind::Box {
                size: [1.0; 3],
                bevel: 0.5,
            },
            Kind::Plate {
                size: [1.0, 2.0, 0.0],
                bevel: 0.0,
            },
            Kind::Box {
                size: [1.0, f32::INFINITY, 2.0],
                bevel: 0.0,
            },
            Kind::Extrude {
                outline: vec![[0.0, 0.0], [0.0, 1.0], [1.0, 0.0]],
                height: 1.0,
            },
            Kind::Extrude {
                outline: vec![[0.0, 0.0], [2.0, 2.0], [0.0, 2.0], [2.0, 0.0]],
                height: 1.0,
            },
            Kind::Extrude {
                outline: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
                height: -1.0,
            },
            Kind::Loft {
                sections: vec![square(1.0), wrong],
            },
            Kind::Loft {
                sections: vec![square(1.0), warped],
            },
            Kind::Loft {
                sections: vec![square(1.0), square(-2.0)[..3].to_vec()],
            },
            Kind::Revolve {
                profile: vec![[1.0, 2.0], [1.0, 0.0]],
                segments: 8,
            },
            Kind::Revolve {
                profile: vec![[1.0, 0.0], [0.0, 1.0], [1.0, 2.0]],
                segments: 8,
            },
            Kind::Tube {
                path: vec![[0.0; 3], [0.0; 3]],
                radius: 1.0,
                segments: 8,
            },
            Kind::Tube {
                path: vec![[0.0; 3], [2.0, 0.0, 0.0], [0.0; 3]],
                radius: 1.0,
                segments: 8,
            },
        ] {
            assert!(make(&kind).is_err(), "{kind:?}");
        }
    }

    #[test]
    fn rejects_intersecting_sweeps() {
        let mut twisted = square(-2.0);
        twisted.rotate_left(2);
        let bow_tie = Kind::Loft {
            sections: vec![square(1.0), twisted],
        };
        assert!(make(&bow_tie).unwrap_err().contains("intersects itself"));
        let crossing = Kind::Tube {
            path: vec![
                [-2.0, 0.0, 0.0],
                [2.0, 0.0, 0.0],
                [2.0, 2.0, 0.0],
                [0.0, 2.0, 0.0],
                [0.0, -2.0, 0.0],
            ],
            radius: 0.25,
            segments: 8,
        };
        assert!(make(&crossing).unwrap_err().contains("intersects itself"));
    }

    #[test]
    fn rejects_triangle_counts_above_budget_before_generating() {
        assert_eq!(ring_budget(2, 2_001), Ok(MAX_TRIANGLES));
        for kind in [
            Kind::Extrude {
                outline: vec![[0.0; 2]; 2_002],
                height: 1.0,
            },
            Kind::Loft {
                sections: vec![vec![[0.0; 3]; 2_002]; 2],
            },
            Kind::Revolve {
                profile: vec![[1.0, 0.0], [1.0, 1.0]],
                segments: usize::MAX,
            },
            Kind::Tube {
                path: vec![[0.0; 3], [1.0; 3]],
                radius: 1.0,
                segments: 2_002,
            },
        ] {
            assert!(make(&kind).unwrap_err().contains("8000 triangles"));
        }
    }
}
