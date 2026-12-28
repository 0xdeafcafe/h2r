use std::collections::HashMap;

use crate::Face;

type Point = [f64; 3];

const MAX_FACES: usize = 32_768;
const MAX_POLYGON_POINTS: usize = 128;
const MAX_WORK: usize = 24_000_000;
const MAX_SPLIT_POINTS: usize = 524_288;
const MAX_MATERIAL_BYTES: usize = 8 * 1024 * 1024;

pub(crate) fn subtract(base: &[Face], cutter: &[Face]) -> Result<Vec<Face>, String> {
    if base.is_empty() || cutter.is_empty() {
        return Err("Both the cut base and cutter must have faces".into());
    }
    if base.len().saturating_add(cutter.len()) > MAX_FACES {
        return Err(too_complex());
    }

    let (base_bounds, cutter_bounds) = (bounds(base)?, bounds(cutter)?);
    let mut budget = Budget {
        // Input planes and output vertices both have f32 precision.
        epsilon: [base_bounds, cutter_bounds]
            .into_iter()
            .flatten()
            .flatten()
            .map(f64::abs)
            .fold(0.0, f64::max)
            * f64::from(f32::EPSILON)
            * 2.0,
        work: MAX_WORK,
        split_points: MAX_SPLIT_POINTS,
    };
    if (0..3).any(|axis| {
        base_bounds[0][axis] >= cutter_bounds[1][axis]
            || cutter_bounds[0][axis] >= base_bounds[1][axis]
    }) {
        check_material_bytes(base.iter().map(|face| face.material.as_str()))?;
        return Ok(base.to_vec());
    }

    let mut base_tree = Bsp::new(base, &mut budget)?;
    let mut cutter_tree = Bsp::new(cutter, &mut budget)?;

    // Clip the inverted base against the cutter. Then clip the cutter against
    // the inverted base in both orientations to discard coincident walls.
    let mut shell =
        cutter_tree.clip(base_tree.take_polygons().map(Polygon::flipped), &mut budget)?;
    base_tree.flip();
    let cutter_shell = base_tree.clip(cutter_tree.take_polygons(), &mut budget)?;
    let walls = base_tree.clip(cutter_shell.into_iter().map(Polygon::flipped), &mut budget)?;
    if shell.len() + walls.len() > MAX_FACES {
        return Err(too_complex());
    }
    shell.iter_mut().for_each(Polygon::flip);
    shell.extend(walls);
    if shell.is_empty() {
        return Err("The cutter removes the entire base".into());
    }

    triangulate(shell, &mut budget)
}

fn bounds(faces: &[Face]) -> Result<[Point; 2], String> {
    let mut low = [f64::INFINITY; 3];
    let mut high = [f64::NEG_INFINITY; 3];
    for point in faces.iter().flat_map(|face| face.points) {
        for (axis, coordinate) in point.map(f64::from).into_iter().enumerate() {
            if !coordinate.is_finite() {
                return Err("Cut geometry has a non-finite coordinate".into());
            }
            low[axis] = low[axis].min(coordinate);
            high[axis] = high[axis].max(coordinate);
        }
    }
    if (0..3).any(|axis| low[axis] == high[axis]) {
        return Err("Both the cut base and cutter must enclose a volume".into());
    }
    Ok([low, high])
}

fn too_complex() -> String {
    "The cut exceeds the geometry complexity limit".into()
}

struct Budget {
    epsilon: f64,
    work: usize,
    split_points: usize,
}

impl Budget {
    fn spend(&mut self, work: usize) -> Result<(), String> {
        self.work = self.work.checked_sub(work).ok_or_else(too_complex)?;
        Ok(())
    }

    fn split(&mut self, allocated_points: usize) -> Result<(), String> {
        self.split_points = self
            .split_points
            .checked_sub(allocated_points)
            .ok_or_else(too_complex)?;
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct Plane {
    origin: Point,
    normal: Point,
}

impl Plane {
    fn split<'a>(self, polygon: Polygon<'a>, budget: &mut Budget) -> Result<Split<'a>, String> {
        let count = polygon.points.len();
        budget.spend(count)?;
        let epsilon = budget.epsilon;
        let distance = |point| {
            let signed = dot(self.normal, difference(point, self.origin));
            if signed.abs() <= epsilon { 0.0 } else { signed }
        };
        let (mut front, mut back) = (false, false);
        for &point in &polygon.points {
            let signed = distance(point);
            front |= signed > 0.0;
            back |= signed < 0.0;
        }
        match (front, back) {
            (false, false) if dot(self.normal, polygon.plane.normal) >= 0.0 => {
                return Ok(Split::CoplanarFront(polygon));
            }
            (false, false) => return Ok(Split::CoplanarBack(polygon)),
            (true, false) => return Ok(Split::Front(polygon)),
            (false, true) => return Ok(Split::Back(polygon)),
            (true, true) => {}
        }

        // A convex polygon crosses the splitter at most twice. Reserve enough
        // space for both crossings and charge both allocations before splitting.
        budget.spend(count + 1)?;
        budget.split(2 * (count + 2))?;
        let mut front = Vec::with_capacity(count + 2);
        let mut back = Vec::with_capacity(count + 2);
        let mut start = distance(polygon.points[0]);
        for (&point, &next) in polygon
            .points
            .iter()
            .zip(polygon.points.iter().cycle().skip(1))
        {
            let end = distance(next);
            if start >= 0.0 {
                front.push(point);
            }
            if start <= 0.0 {
                back.push(point);
            }
            if (start > 0.0 && end < 0.0) || (start < 0.0 && end > 0.0) {
                let t = start / (start - end);
                let crossing =
                    std::array::from_fn(|axis| point[axis] + t * (next[axis] - point[axis]));
                front.push(crossing);
                back.push(crossing);
            }
            start = end;
        }
        if front.len().max(back.len()) > MAX_POLYGON_POINTS {
            return Err(too_complex());
        }
        Ok(Split::Both(
            Polygon {
                points: front,
                ..polygon
            },
            Polygon {
                points: back,
                ..polygon
            },
        ))
    }
}

struct Polygon<'a> {
    points: Vec<Point>,
    plane: Plane,
    material: &'a str,
}

impl<'a> Polygon<'a> {
    fn from_face(face: &'a Face) -> Result<Self, String> {
        let points = face.points.map(|point| point.map(f64::from));
        let normal = triangle_normal(points);
        let length = dot(normal, normal).sqrt();
        if length == 0.0 {
            return Err("Cut geometry has a degenerate triangle".into());
        }
        Ok(Polygon {
            points: points.into(),
            plane: Plane {
                origin: points[0],
                normal: normal.map(|coordinate| coordinate / length),
            },
            material: &face.material,
        })
    }

    fn flip(&mut self) {
        self.points.reverse();
        self.plane.normal = self.plane.normal.map(|coordinate| -coordinate);
    }

    fn flipped(mut self) -> Self {
        self.flip();
        self
    }
}

enum Split<'a> {
    CoplanarFront(Polygon<'a>),
    CoplanarBack(Polygon<'a>),
    Front(Polygon<'a>),
    Back(Polygon<'a>),
    Both(Polygon<'a>, Polygon<'a>),
}

#[derive(Default)]
struct Branches {
    front: Option<usize>,
    back: Option<usize>,
}

struct Node<'a> {
    plane: Plane,
    coplanar: Vec<Polygon<'a>>,
    branches: Branches,
}

struct Bsp<'a> {
    nodes: Vec<Node<'a>>,
}

impl<'a> Bsp<'a> {
    fn new(faces: &'a [Face], budget: &mut Budget) -> Result<Self, String> {
        let polygons = faces
            .iter()
            .map(Polygon::from_face)
            .collect::<Result<Vec<_>, _>>()?;
        let mut nodes: Vec<Node<'a>> = Vec::new();
        // Keep both construction and clipping on explicit stacks. Convex solids
        // can produce a tree one splitter deep per distinct surface plane.
        let mut pending = vec![(polygons, None::<(usize, bool)>)];
        while let Some((polygons, parent)) = pending.pop() {
            let index = nodes.len();
            if index == MAX_FACES {
                return Err(too_complex());
            }
            let mut polygons = polygons.into_iter();
            let splitter = polygons.next().expect("BSP branches hold polygons");
            let plane = splitter.plane;
            let mut coplanar = vec![splitter];
            let (mut front, mut back) = (Vec::new(), Vec::new());
            for polygon in polygons {
                match plane.split(polygon, budget)? {
                    Split::CoplanarFront(polygon) | Split::CoplanarBack(polygon) => {
                        coplanar.push(polygon)
                    }
                    Split::Front(polygon) => front.push(polygon),
                    Split::Back(polygon) => back.push(polygon),
                    Split::Both(a, b) => {
                        front.push(a);
                        back.push(b);
                    }
                }
            }
            nodes.push(Node {
                plane,
                coplanar,
                branches: Branches::default(),
            });
            match parent {
                Some((parent, true)) => nodes[parent].branches.front = Some(index),
                Some((parent, false)) => nodes[parent].branches.back = Some(index),
                None => {}
            }
            if !front.is_empty() {
                pending.push((front, Some((index, true))));
            }
            if !back.is_empty() {
                pending.push((back, Some((index, false))));
            }
        }
        Ok(Self { nodes })
    }

    fn take_polygons(&mut self) -> impl Iterator<Item = Polygon<'a>> + '_ {
        self.nodes
            .iter_mut()
            .flat_map(|node| node.coplanar.drain(..))
    }

    fn flip(&mut self) {
        for node in &mut self.nodes {
            node.plane.normal = node.plane.normal.map(|coordinate| -coordinate);
            std::mem::swap(&mut node.branches.front, &mut node.branches.back);
        }
    }

    fn clip(
        &self,
        polygons: impl Iterator<Item = Polygon<'a>>,
        budget: &mut Budget,
    ) -> Result<Vec<Polygon<'a>>, String> {
        let mut pending = Vec::new();
        let mut kept = Vec::new();
        for polygon in polygons {
            pending.push((0, polygon));
            while let Some((index, polygon)) = pending.pop() {
                let node = &self.nodes[index];
                let (front, back) = match node.plane.split(polygon, budget)? {
                    Split::Front(polygon) | Split::CoplanarFront(polygon) => (Some(polygon), None),
                    Split::Back(polygon) | Split::CoplanarBack(polygon) => (None, Some(polygon)),
                    Split::Both(front, back) => (Some(front), Some(back)),
                };
                if let Some(front) = front {
                    if let Some(index) = node.branches.front {
                        pending.push((index, front));
                    } else {
                        if kept.len() == MAX_FACES {
                            return Err(too_complex());
                        }
                        kept.push(front);
                    }
                }
                if let (Some(index), Some(back)) = (node.branches.back, back) {
                    pending.push((index, back));
                }
            }
        }
        Ok(kept)
    }
}

fn triangulate(polygons: Vec<Polygon<'_>>, budget: &mut Budget) -> Result<Vec<Face>, String> {
    let mut points = Vec::new();
    let mut cells: HashMap<[i64; 3], Vec<usize>> = HashMap::new();
    let weld_distance = 2.0 * budget.epsilon;
    let mut rings = Vec::with_capacity(polygons.len());
    for polygon in polygons {
        let mut ring = Vec::with_capacity(polygon.points.len());
        for point in polygon.points {
            // Weld in the same precision used by Face so a shared vertex is
            // represented by exactly the same coordinates on both sides.
            let rounded = point.map(|coordinate| f64::from(coordinate as f32));
            let cell = rounded.map(|coordinate| (coordinate / weld_distance).floor() as i64);
            let mut nearest = None;
            let mut best = weld_distance * weld_distance;
            for x in -1..=1 {
                for y in -1..=1 {
                    for z in -1..=1 {
                        if let Some(ids) = cells.get(&[cell[0] + x, cell[1] + y, cell[2] + z]) {
                            for &id in ids {
                                let delta = difference(rounded, points[id]);
                                let distance = dot(delta, delta);
                                if distance <= best {
                                    best = distance;
                                    nearest = Some(id);
                                }
                            }
                        }
                    }
                }
            }
            let id = match nearest {
                Some(id) => id,
                None => {
                    let id = points.len();
                    if id == MAX_FACES {
                        return Err(too_complex());
                    }
                    points.push(rounded);
                    cells.entry(cell).or_default().push(id);
                    id
                }
            };
            if ring.last() != Some(&id) {
                ring.push(id);
            }
        }
        if ring.first() == ring.last() {
            ring.pop();
        }
        if ring.len() >= 3 {
            rings.push((ring, polygon.plane.normal, polygon.material));
        }
    }

    // Sort once for edge queries. Each edge only examines vertices within its
    // projection on its longest axis, including points introduced by other faces.
    let sorted: [Vec<usize>; 3] = std::array::from_fn(|axis| {
        let mut ids: Vec<_> = (0..points.len()).collect();
        ids.sort_unstable_by(|&a, &b| points[a][axis].total_cmp(&points[b][axis]));
        ids
    });
    let mut triangles = Vec::new();
    let mut boundary = Vec::new();
    let mut along_edge = Vec::new();
    for (ring, normal, material) in rings {
        boundary.clear();
        for (&from, &to) in ring.iter().zip(ring.iter().cycle().skip(1)) {
            boundary.push(from);
            along_edge.clear();
            // Always project from the same endpoint, regardless of winding.
            let (start, end) = if from < to { (from, to) } else { (to, from) };
            let delta = difference(points[end], points[start]);
            let length_squared = dot(delta, delta);
            let axis = (0..3)
                .max_by(|&a, &b| delta[a].abs().total_cmp(&delta[b].abs()))
                .expect("points have three axes");
            let low = points[start][axis].min(points[end][axis]) - weld_distance;
            let high = points[start][axis].max(points[end][axis]) + weld_distance;
            let ids = &sorted[axis];
            let first = ids.partition_point(|&id| points[id][axis] < low);
            let last = ids.partition_point(|&id| points[id][axis] <= high);
            budget.spend(last - first)?;
            for &id in &ids[first..last] {
                if id == start || id == end {
                    continue;
                }
                let offset = difference(points[id], points[start]);
                let t = dot(offset, delta) / length_squared;
                if t > 0.0 && t < 1.0 {
                    let rejection = std::array::from_fn(|axis| offset[axis] - t * delta[axis]);
                    if dot(rejection, rejection) <= weld_distance * weld_distance {
                        along_edge.push((t, id));
                    }
                }
            }
            along_edge.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            if from > to {
                along_edge.reverse();
            }
            if boundary.len() + along_edge.len() > MAX_FACES {
                return Err(too_complex());
            }
            boundary.extend(along_edge.iter().map(|&(_, id)| id));
        }

        let anchor = boundary[0];
        let area = |indices: [usize; 3], points: &[Point]| {
            dot(triangle_normal(indices.map(|id| points[id])), normal)
        };
        let fan = boundary[1..]
            .windows(2)
            .map(|pair| [anchor, pair[0], pair[1]]);
        if fan.clone().all(|face| {
            let [a, b, c] = face.map(|id| points[id]);
            let edge_length = [difference(a, b), difference(b, c), difference(c, a)]
                .into_iter()
                .map(|edge| dot(edge, edge))
                .fold(0.0, f64::max)
                .sqrt();
            let min_area = if boundary.len() == 3 {
                0.0
            } else {
                budget.epsilon * edge_length
            };
            area(face, &points) > min_area
        }) {
            if triangles.len() + boundary.len() - 2 > MAX_FACES {
                return Err(too_complex());
            }
            triangles.extend(fan.map(|face| (face, material)));
        } else {
            // An interior fan retains every split boundary segment, even when
            // several consecutive boundary vertices are collinear.
            if triangles.len() + boundary.len() > MAX_FACES {
                return Err(too_complex());
            }
            let centre = points.len();
            points.push(std::array::from_fn(|axis| {
                let sum: f64 = boundary.iter().map(|&id| points[id][axis]).sum();
                f64::from((sum / boundary.len() as f64) as f32)
            }));
            for (&from, &to) in boundary.iter().zip(boundary.iter().cycle().skip(1)) {
                let face = [centre, from, to];
                if area(face, &points) <= 0.0 {
                    return Err("The cut creates a collapsed surface".into());
                }
                triangles.push((face, material));
            }
        }
    }
    if triangles.is_empty() {
        return Err("The cutter leaves no usable surface".into());
    }
    check_shell(&triangles, points.len())?;
    check_material_bytes(triangles.iter().map(|(_, material)| *material))?;
    Ok(triangles
        .into_iter()
        .map(|(indices, material)| Face {
            points: indices.map(|id| points[id].map(|coordinate| coordinate as f32)),
            material: material.into(),
        })
        .collect())
}

fn check_shell(triangles: &[([usize; 3], &str)], point_count: usize) -> Result<(), String> {
    let mut directed = HashMap::new();
    let mut remaining = vec![0; point_count];
    let bad_shell = || "The cut does not leave a watertight surface".to_owned();
    for (i, (face, _)) in triangles.iter().enumerate() {
        for j in 0..3 {
            let from = face[j];
            let to = face[(j + 1) % 3];
            if from == to || directed.insert((from, to), i * 3 + j).is_some() {
                return Err(bad_shell());
            }
            remaining[from] += 1;
        }
    }
    // Walk the incident triangles around each vertex. Every edge must have a
    // reverse, and all triangles at a vertex must belong to a single fan.
    for (i, (face, _)) in triangles.iter().enumerate() {
        for (j, &vertex) in face.iter().enumerate() {
            let count = &mut remaining[vertex];
            if *count == 0 {
                continue;
            }
            let first = i * 3 + j;
            let mut corner = first;
            loop {
                let next = triangles[corner / 3].0[(corner % 3 + 1) % 3];
                let reverse = *directed.get(&(next, vertex)).ok_or_else(bad_shell)?;
                *count -= 1;
                corner = reverse / 3 * 3 + (reverse % 3 + 1) % 3;
                if corner == first {
                    break;
                }
                if *count == 0 {
                    return Err(bad_shell());
                }
            }
            if *count != 0 {
                return Err(bad_shell());
            }
        }
    }
    Ok(())
}

fn check_material_bytes<'a>(materials: impl Iterator<Item = &'a str>) -> Result<(), String> {
    let mut bytes = MAX_MATERIAL_BYTES;
    for material in materials {
        bytes = bytes.checked_sub(material.len()).ok_or_else(too_complex)?;
    }
    Ok(())
}

fn difference(a: Point, b: Point) -> Point {
    std::array::from_fn(|axis| a[axis] - b[axis])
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

fn triangle_normal([a, b, c]: [Point; 3]) -> Point {
    cross(difference(b, a), difference(c, a))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cuboid(low: [f32; 3], high: [f32; 3], material: &str) -> Vec<Face> {
        let [x0, y0, z0] = low;
        let [x1, y1, z1] = high;
        let points = [
            [x0, y0, z0],
            [x1, y0, z0],
            [x1, y1, z0],
            [x0, y1, z0],
            [x0, y0, z1],
            [x1, y0, z1],
            [x1, y1, z1],
            [x0, y1, z1],
        ];
        [
            [0, 3, 2, 1],
            [4, 5, 6, 7],
            [0, 1, 5, 4],
            [3, 7, 6, 2],
            [0, 4, 7, 3],
            [1, 2, 6, 5],
        ]
        .into_iter()
        .flat_map(|[a, b, c, d]| [[a, b, c], [a, c, d]])
        .map(|indices| Face {
            points: indices.map(|i| points[i]),
            material: material.into(),
        })
        .collect()
    }

    fn assert_solid(faces: &[Face], expected_volume: f64) {
        let mut edges = HashMap::new();
        let mut volume = 0.0;
        for face in faces {
            let [a, b, c] = face.points.map(|point| point.map(f64::from));
            let normal = triangle_normal([a, b, c]);
            assert!(dot(normal, normal) > 0.0, "{face:?}");
            volume += dot(a, cross(b, c)) / 6.0;
            let ids = face.points.map(|point| point.map(f32::to_bits));
            for (from, to) in ids.into_iter().zip(ids.into_iter().cycle().skip(1)) {
                let (key, direction) = if from < to {
                    ((from, to), 0)
                } else {
                    ((to, from), 1)
                };
                edges.entry(key).or_insert([0, 0])[direction] += 1;
            }
        }
        assert!(!edges.is_empty());
        for (edge, count) in edges {
            assert_eq!(count, [1, 1], "unpaired edge {edge:?}");
        }
        assert!(
            (volume - expected_volume).abs() < 1e-4,
            "volume {volume}, expected {expected_volume}",
        );
    }

    fn material_area(faces: &[Face], material: &str) -> f64 {
        faces
            .iter()
            .filter(|face| face.material == material)
            .map(|face| {
                let normal = triangle_normal(face.points.map(|point| point.map(f64::from)));
                0.5 * dot(normal, normal).sqrt()
            })
            .sum()
    }

    #[test]
    fn through_box_has_four_cut_walls() {
        let base = cuboid([0.0; 3], [4.0; 3], "base");
        let cutter = cuboid([1.0, 1.0, -1.0], [3.0, 3.0, 5.0], "cut");
        let result = subtract(&base, &cutter).unwrap();

        assert_solid(&result, 48.0);
        assert!((material_area(&result, "cut") - 32.0).abs() < 1e-5);
        assert!((material_area(&result, "base") - 88.0).abs() < 1e-5);
    }

    #[test]
    fn shallow_groove_has_a_floor_and_two_sides() {
        let base = cuboid([0.0; 3], [4.0; 3], "base");
        let cutter = cuboid([-1.0, 1.0, 3.0], [5.0, 3.0, 5.0], "groove");
        let result = subtract(&base, &cutter).unwrap();

        assert_solid(&result, 56.0);
        assert!((material_area(&result, "groove") - 16.0).abs() < 1e-5);
    }

    #[test]
    fn tilted_and_rotated_cutter_preserves_volume() {
        let base = cuboid([0.0; 3], [4.0; 3], "base");
        let mut cutter = cuboid([-0.7, -0.55, -5.0], [0.7, 0.55, 5.0], "cut");
        let (pitch_sin, pitch_cos) = 0.21_f32.sin_cos();
        let (yaw_sin, yaw_cos) = 0.37_f32.sin_cos();
        for [x, y, z] in cutter.iter_mut().flat_map(|face| &mut face.points) {
            let swung_x = pitch_cos * *x + pitch_sin * *z;
            *z = 2.0 - pitch_sin * *x + pitch_cos * *z;
            *x = 2.0 + yaw_cos * swung_x - yaw_sin * *y;
            *y = 2.0 + yaw_sin * swung_x + yaw_cos * *y;
        }
        let result = subtract(&base, &cutter).unwrap();

        assert_solid(&result, 64.0 - 4.0 * 1.4 * 1.1 / f64::from(pitch_cos));
        assert!(material_area(&result, "cut") > 0.0);
    }

    #[test]
    fn cutter_flush_with_the_surface_opens_the_pocket() {
        let base = cuboid([0.0; 3], [4.0; 3], "base");
        let cutter = cuboid([1.0, 1.0, 3.0], [3.0, 3.0, 4.0], "pocket");
        let result = subtract(&base, &cutter).unwrap();

        assert_solid(&result, 60.0);
        assert!((material_area(&result, "pocket") - 12.0).abs() < 1e-5);
        assert!((material_area(&result, "base") - 92.0).abs() < 1e-5);
    }

    #[test]
    fn intersecting_cuts_keep_both_wall_materials() {
        let base = cuboid([0.0; 3], [4.0; 3], "base");
        let vertical = cuboid([1.0, 1.0, -1.0], [3.0, 3.0, 5.0], "vertical");
        let horizontal = cuboid([-1.0, 1.5, 1.5], [5.0, 2.5, 2.5], "horizontal");
        let first = subtract(&base, &vertical).unwrap();
        let second = subtract(&first, &horizontal).unwrap();

        assert_solid(&second, 46.0);
        assert!((material_area(&second, "vertical") - 30.0).abs() < 1e-5);
        assert!((material_area(&second, "horizontal") - 8.0).abs() < 1e-5);
    }

    #[test]
    fn enclosed_cutter_leaves_an_inward_facing_cavity() {
        let base = cuboid([0.0; 3], [4.0; 3], "base");
        let cutter = cuboid([1.0; 3], [3.0; 3], "cavity");
        let result = subtract(&base, &cutter).unwrap();

        assert_solid(&result, 56.0);
        assert!((material_area(&result, "cavity") - 24.0).abs() < 1e-5);
    }

    #[test]
    fn touching_cutter_preserves_the_base() {
        let base = cuboid([0.0; 3], [4.0; 3], "base");
        let cutter = cuboid([4.0, 1.0, 1.0], [5.0, 3.0, 3.0], "touching");
        let result = subtract(&base, &cutter).unwrap();

        assert_eq!(result.len(), base.len());
        assert_solid(&result, 64.0);
        assert!((material_area(&result, "base") - 96.0).abs() < 1e-5);
    }

    #[test]
    fn rejects_empty_inputs_and_complete_removal() {
        let base = cuboid([0.0; 3], [4.0; 3], "base");
        let enclosing = cuboid([-1.0; 3], [5.0; 3], "cut");

        assert!(subtract(&[], &enclosing).is_err());
        assert!(subtract(&base, &[]).is_err());
        assert!(subtract(&base, &enclosing).is_err());
        assert!(subtract(&base, &base).is_err());
    }
}
