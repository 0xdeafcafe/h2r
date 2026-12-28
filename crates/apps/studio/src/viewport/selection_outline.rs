//! Shared 3D selection ink. Rasterize the union of the picked triangles,
//! then trace its boundary, including the boundaries around holes. Depth
//! changes the ink on that boundary without introducing a line through
//! the silhouette where something passes in front.

use dear_imgui_rs::Ui;

type Point = [i32; 2];
type Span = [i32; 2];

const EDGE: [f32; 4] = [85.0 / 255.0, 170.0 / 255.0, 1.0, 1.0];
const WASH: [f32; 4] = [0.2, 0.6, 1.0, 0.10];
const HIDDEN_ALPHA: f32 = 0.35;
const DEPTH_STEP: i32 = 4;
const SIMPLIFY: f32 = 0.75;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Style {
    Selected,
    Hovered,
}

impl Style {
    fn width(self) -> f32 {
        match self {
            Self::Selected => 2.0,
            Self::Hovered => 1.0,
        }
    }

    fn wash(self) -> bool {
        self == Self::Selected
    }
}

fn edge_colour(hidden: bool) -> [f32; 4] {
    [
        EDGE[0],
        EDGE[1],
        EDGE[2],
        if hidden { HIDDEN_ALPHA } else { EDGE[3] },
    ]
}

/// A sorted union of half-open spans covering pixel centres on one row.
#[derive(Debug, Default, PartialEq)]
struct Row(Vec<Span>);

impl Row {
    fn cover(&mut self, [mut l, mut r]: Span) {
        let start = self.0.partition_point(|s| s[1] < l);
        let mut end = start;
        while end < self.0.len() && self.0[end][0] <= r {
            l = l.min(self.0[end][0]);
            r = r.max(self.0[end][1]);
            end += 1;
        }
        if start == end {
            self.0.insert(start, [l, r]);
        } else {
            self.0[start] = [l, r];
            self.0.drain(start + 1..end);
        }
    }

    /// The parts of this row missing from its neighbour.
    fn exposed(&self, next: &Self, mut emit: impl FnMut(Span)) {
        for &[mut l, r] in &self.0 {
            let from = next.0.partition_point(|s| s[1] <= l);
            for &[a, b] in &next.0[from..] {
                if a >= r || l >= r {
                    break;
                }
                if a > l {
                    emit([l, a]);
                }
                l = l.max(b);
            }
            if l < r {
                emit([l, r]);
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Edge {
    from: Point,
    to: Point,
}

impl Edge {
    fn dir(self) -> usize {
        match (self.to[0] - self.from[0], self.to[1] - self.from[1]) {
            (1.., _) => 0,
            (_, 1..) => 1,
            (..=-1, _) => 2,
            _ => 3,
        }
    }
}

#[derive(Debug)]
struct Stroke {
    points: Vec<[f32; 2]>,
    hidden: bool,
    closed: bool,
}

#[derive(Debug, Default)]
pub(crate) struct Outline {
    key: Option<(u64, [u32; 2])>,
    size: [u32; 2],
    rows: Vec<Row>,
    vertices: Vec<[f32; 4]>,
    edges: Vec<Edge>,
    strokes: Vec<Stroke>,
    wash: Vec<[i32; 4]>,
    depth: OutlineDepth,
    depth_on: bool,
    hidden: Vec<bool>,
    #[cfg(test)]
    triangles: usize,
    #[cfg(test)]
    scanlines: usize,
}

impl Outline {
    /// Build and trace once per geometry, camera and viewport revision. The
    /// caller's key includes the picked identities, transforms and occluders.
    pub(crate) fn update(&mut self, key: u64, size: [u32; 2], build: impl FnOnce(&mut Self)) {
        if self.key == Some((key, size)) {
            return;
        }
        self.size = size;
        self.rows.resize_with(size[1] as usize, Row::default);
        for row in &mut self.rows {
            row.0.clear();
        }
        self.depth_on = false;
        self.hidden.clear();
        #[cfg(test)]
        {
            self.triangles = 0;
            self.scanlines = 0;
        }
        build(self);
        self.trace();
        self.prepare_wash();
        self.key = Some((key, size));
    }

    /// Add indexed clip-space triangles. A shared vertex is projected by the
    /// caller once; reuse the scratch buffer across batches and frames.
    pub(crate) fn mesh(&mut self, vertices: impl IntoIterator<Item = [f32; 4]>, indices: &[u32]) {
        let mut clip = std::mem::take(&mut self.vertices);
        clip.clear();
        clip.extend(vertices);
        for &[a, b, c] in indices.as_chunks::<3>().0 {
            let (Some(a), Some(b), Some(c)) = (
                clip.get(a as usize),
                clip.get(b as usize),
                clip.get(c as usize),
            ) else {
                continue;
            };
            self.push_clip([*a, *b, *c]);
        }
        self.vertices = clip;
    }

    /// Add one triangle in the picture's homogeneous clip space.
    pub(crate) fn push_clip(&mut self, clip: [[f32; 4]; 3]) {
        #[cfg(test)]
        {
            self.triangles += 1;
        }
        if outside(&clip) {
            return;
        }
        for tri in clip_near(clip) {
            self.push_screen(tri.map(|p| screen(p, self.size)));
            if self.depth_on {
                self.depth.fill(tri);
            }
        }
    }

    /// Add a triangle for a screen-facing marker, in points from the
    /// viewport's upper-left corner.
    pub(crate) fn push_screen(&mut self, points: [[f32; 2]; 3]) {
        let width = self.size[0] as i32;
        scan(points, self.size[1] as i32, |y, left, right| {
            #[cfg(test)]
            {
                self.scanlines += 1;
            }
            let l = cell_edge(left).max(-1);
            let r = cell_edge(right).min(width + 1);
            if l < r {
                self.rows[y as usize].cover([l, r]);
            }
        });
    }

    /// Call before adding triangles if the picture supplies occluders.
    pub(crate) fn enable_depth(&mut self) {
        self.depth.reset(self.size);
        self.depth_on = true;
    }

    /// Supply the nearest unselected opaque geometry for this picture.
    pub(crate) fn apply_occlusion(&mut self, scene: &OutlineDepth) {
        if !self.depth_on || scene.size != self.depth.size {
            return;
        }
        self.hidden.clear();
        self.hidden.extend(
            self.depth
                .cells
                .iter()
                .zip(&scene.cells)
                .map(|(picked, scene)| picked.z > scene.z + 0.00005 && picked.inv_w > 0.0),
        );
        self.drop_clear_mask();
    }

    /// Test the sampled shape against a depth buffer owned by the view.
    pub(crate) fn apply_visibility(&mut self, mut visible: impl FnMut([f32; 4]) -> bool) {
        if !self.depth_on {
            return;
        }
        let [w, h] = self.depth.size;
        self.hidden.clear();
        self.hidden
            .extend(self.depth.cells.iter().enumerate().map(|(i, cell)| {
                if cell.inv_w <= 0.0 {
                    return false;
                }
                let d = cell.inv_w.recip();
                let x = (2.0 * (i % w) as f32 + 1.0) / w as f32 - 1.0;
                let y = 1.0 - (2.0 * (i / w) as f32 + 1.0) / h as f32;
                !visible([x * d, y * d, cell.z * d, d])
            }));
        self.drop_clear_mask();
    }

    fn drop_clear_mask(&mut self) {
        if !self.hidden.iter().any(|&hidden| hidden) {
            self.hidden.clear();
        }
    }

    /// The clip-space face of a screen-spaced pin, with its real depth.
    pub(crate) fn push_disc(&mut self, center: [f32; 4], radius: f32) {
        let [w, h] = self.size.map(|v| v.max(1) as f32);
        const SIDES: usize = 24;
        let edge = |i: usize| {
            let (s, c) = (i as f32 * std::f32::consts::TAU / SIDES as f32).sin_cos();
            [
                center[0] + c * 2.0 * radius * center[3] / w,
                center[1] + s * 2.0 * radius * center[3] / h,
                center[2],
                center[3],
            ]
        };
        let mut previous = edge(0);
        for i in 1..=SIDES {
            let next = edge(i);
            self.push_clip([center, previous, next]);
            previous = next;
        }
    }

    fn hidden_at(&self, p: Point) -> bool {
        let cell = self.depth.cell_at(p, self.size);
        cell.is_some_and(|i| self.hidden.get(i).copied().unwrap_or(false))
    }

    fn trace(&mut self) {
        self.edges.clear();
        self.strokes.clear();
        let empty = Row::default();
        for (y, row) in self.rows.iter().enumerate() {
            let top = y as i32;
            let bottom = top + 1;
            for &[l, r] in &row.0 {
                self.edges.push(Edge {
                    from: [l, bottom],
                    to: [l, top],
                });
                self.edges.push(Edge {
                    from: [r, top],
                    to: [r, bottom],
                });
            }
            row.exposed(
                self.rows.get(y.wrapping_sub(1)).unwrap_or(&empty),
                |[l, r]| {
                    self.edges.push(Edge {
                        from: [l, top],
                        to: [r, top],
                    });
                },
            );
            row.exposed(self.rows.get(y + 1).unwrap_or(&empty), |[l, r]| {
                self.edges.push(Edge {
                    from: [r, bottom],
                    to: [l, bottom],
                });
            });
        }
        self.edges.sort_unstable_by_key(|e| e.from);
        let mut walked = vec![false; self.edges.len()];
        let mut contour = Vec::new();
        for start in 0..self.edges.len() {
            if walked[start] {
                continue;
            }
            contour.clear();
            let mut index = start;
            while !walked[index] {
                let edge = self.edges[index];
                walked[index] = true;
                contour.push(edge);
                let first = self.edges.partition_point(|e| e.from < edge.to);
                // At a corner shared by two islands, turn towards the
                // occupied pixel to keep each island a separate contour.
                let Some(next) = (first..self.edges.len())
                    .take_while(|&i| self.edges[i].from == edge.to)
                    .filter(|&i| !walked[i] || i == start)
                    .min_by_key(|&i| (self.edges[i].dir() + 3 - edge.dir()) % 4)
                else {
                    break;
                };
                index = next;
            }
            self.stroke(&contour);
        }
    }

    fn stroke(&mut self, contour: &[Edge]) {
        let mut points = vec![contour[0].from];
        let mut hidden = None;
        for &edge in contour {
            if self.hidden.is_empty() {
                points.push(edge.to);
                continue;
            }
            // Test the pixel just inside the boundary. Horizontal stretches
            // can cross several depth cells even when the shape is straight.
            let delta = std::array::from_fn::<_, 2, _>(|i| edge.to[i] - edge.from[i]);
            let step = delta.map(i32::signum);
            let inward = [
                -i32::from(step[1] > 0 || step[0] < 0),
                -i32::from(step[0] < 0 || step[1] < 0),
            ];
            let count = delta[0].abs() + delta[1].abs();
            for i in 0..count {
                let from = std::array::from_fn(|j| edge.from[j] + step[j] * i);
                let dim = self.hidden_at(std::array::from_fn(|j| from[j] + inward[j]));
                if hidden.is_some_and(|was| was != dim) {
                    self.strokes
                        .push(make_stroke(&points, hidden == Some(true)));
                    points.clear();
                    points.push(from);
                }
                hidden = Some(dim);
                points.push(std::array::from_fn(|j| from[j] + step[j]));
            }
        }
        self.strokes
            .push(make_stroke(&points, hidden == Some(true)));
    }

    fn prepare_wash(&mut self) {
        self.wash.clear();
        for (y, row) in self.rows.iter().enumerate() {
            for &[l, r] in &row.0 {
                let y = y as i32;
                if self.hidden.is_empty() {
                    self.wash.push([l, y, r, y + 1]);
                    continue;
                }
                let w = self.size[0].max(1) as usize;
                let cells = self.depth.size[0].max(1);
                let mut start = l;
                let mut visible_from = None;
                while start < r {
                    let col = start.clamp(0, w as i32 - 1) as usize * cells / w;
                    let end = if col + 1 == cells {
                        r
                    } else {
                        (((col + 1) * w).div_ceil(cells) as i32).min(r)
                    };
                    if self.hidden_at([start, y]) {
                        if let Some(l) = visible_from.take() {
                            self.wash.push([l, y, start, y + 1]);
                        }
                    } else {
                        visible_from.get_or_insert(start);
                    }
                    start = end;
                }
                if let Some(l) = visible_from {
                    self.wash.push([l, y, r, y + 1]);
                }
            }
        }
    }

    pub(crate) fn draw(&self, _ui: &Ui, [x, y, w, h]: [f32; 4], style: Style) {
        if self.strokes.is_empty() {
            return;
        }
        let list = crate::theme::paint();
        let _clip = list.clip([x, y], [x + w, y + h]);
        if style.wash() {
            for &[l, t, r, b] in &self.wash {
                list.add_rect(
                    [x + l as f32, y + t as f32],
                    [x + r as f32, y + b as f32],
                    WASH,
                )
                .filled(true)
                .build();
            }
        }
        for stroke in &self.strokes {
            let points: Vec<_> = stroke.points.iter().map(|p| [x + p[0], y + p[1]]).collect();
            list.add_polyline(points, edge_colour(stroke.hidden))
                .closed(stroke.closed)
                .thickness(style.width())
                .build();
        }
    }
}

fn cell_edge(p: f32) -> i32 {
    (p - 0.5).ceil() as i32
}

fn screen([x, y, _, w]: [f32; 4], [width, height]: [u32; 2]) -> [f32; 2] {
    [
        (1.0 + x / w) * width as f32 * 0.5,
        (1.0 - y / w) * height as f32 * 0.5,
    ]
}

fn outside(clip: &[[f32; 4]; 3]) -> bool {
    !clip.iter().flatten().all(|v| v.is_finite())
        || clip.iter().all(|p| p[0] > p[3])
        || clip.iter().all(|p| p[0] < -p[3])
        || clip.iter().all(|p| p[1] > p[3])
        || clip.iter().all(|p| p[1] < -p[3])
        || clip.iter().all(|p| p[2] > p[3])
}

/// Clip to the actual near plane of the picture (WGPU's Z = 0).
fn clip_near(tri: [[f32; 4]; 3]) -> impl Iterator<Item = [[f32; 4]; 3]> {
    let mut polygon = [[0.0; 4]; 4];
    let mut count = 0;
    for i in 0..3 {
        let [a, b] = [tri[i], tri[(i + 1) % 3]];
        if a[2] >= 0.0 {
            polygon[count] = a;
            count += 1;
        }
        if (a[2] >= 0.0) != (b[2] >= 0.0) {
            let t = a[2] / (a[2] - b[2]);
            polygon[count] = std::array::from_fn(|j| a[j] + (b[j] - a[j]) * t);
            count += 1;
        }
    }
    [
        [polygon[0], polygon[1], polygon[2]],
        [polygon[0], polygon[2], polygon[3]],
    ]
    .into_iter()
    .take(count.saturating_sub(2))
    .filter(|t| t.iter().all(|p| p[3] > f32::EPSILON))
}

/// Intersect each scanline at its centre with the two edges crossing it.
fn scan(mut points: [[f32; 2]; 3], height: i32, mut row: impl FnMut(i32, f32, f32)) {
    if !points.iter().flatten().all(|x| x.is_finite()) {
        return;
    }
    points.sort_unstable_by(|a, b| a[1].total_cmp(&b[1]));
    let [top, mid, bottom] = points;
    let y0 = cell_edge(top[1]).max(0);
    let y1 = cell_edge(bottom[1]).min(height);
    for y in y0..y1 {
        let at = y as f32 + 0.5;
        let x = |a: [f32; 2], b: [f32; 2]| a[0] + (b[0] - a[0]) * ((at - a[1]) / (b[1] - a[1]));
        let a = x(top, bottom);
        let b = if at < mid[1] {
            x(top, mid)
        } else {
            x(mid, bottom)
        };
        row(y, a.min(b), a.max(b));
    }
}

fn make_stroke(points: &[Point], hidden: bool) -> Stroke {
    let closed = points.first() == points.last();
    let mut simple = vec![points[0]];
    simplify(points, &mut simple);
    if closed {
        simple.pop();
    }
    let mut rounded = Vec::new();
    for (i, &point) in simple.iter().enumerate() {
        let p = point.map(|v| v as f32);
        if !closed && (i == 0 || i + 1 == simple.len()) {
            rounded.push(p);
            continue;
        }
        let towards = |other: Point| {
            let d = std::array::from_fn::<_, 2, _>(|j| (other[j] - point[j]) as f32);
            let scale = 0.6 / d[0].hypot(d[1]).max(1.5);
            std::array::from_fn(|j| p[j] + d[j] * scale)
        };
        let a: [f32; 2] = towards(simple[(i + simple.len() - 1) % simple.len()]);
        let b: [f32; 2] = towards(simple[(i + 1) % simple.len()]);
        rounded.extend([
            a,
            std::array::from_fn(|j| (a[j] + 2.0 * p[j] + b[j]) * 0.25),
            b,
        ]);
    }
    Stroke {
        points: rounded,
        hidden,
        closed,
    }
}

/// Smooth the pixel staircase within three quarters of a point. Use a stack
/// rather than recursion so a long jagged contour cannot exhaust the stack.
fn simplify(points: &[Point], out: &mut Vec<Point>) {
    let mut pending = vec![points];
    while let Some(points) = pending.pop() {
        let a = points[0].map(|v| v as f32);
        let b = points[points.len() - 1].map(|v| v as f32);
        let d = [b[0] - a[0], b[1] - a[1]];
        let len_sq = d[0] * d[0] + d[1] * d[1];
        let mut farthest = (0, SIMPLIFY * SIMPLIFY);
        for (i, p) in points
            .iter()
            .enumerate()
            .skip(1)
            .take(points.len().saturating_sub(2))
        {
            let q = [p[0] as f32 - a[0], p[1] as f32 - a[1]];
            let t = if len_sq > 0.0 {
                ((q[0] * d[0] + q[1] * d[1]) / len_sq).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let distance = (q[0] - d[0] * t).powi(2) + (q[1] - d[1] * t).powi(2);
            if distance > farthest.1 {
                farthest = (i, distance);
            }
        }
        if farthest.0 == 0 {
            out.push(points[points.len() - 1]);
        } else {
            pending.push(&points[farthest.0..]);
            pending.push(&points[..=farthest.0]);
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct DepthCell {
    z: f32,
    inv_w: f32,
}

impl Default for DepthCell {
    fn default() -> Self {
        Self {
            z: f32::INFINITY,
            inv_w: 0.0,
        }
    }
}

/// A small depth raster for views whose rendered depth is not available.
/// The conservative subpixel margin in the silhouette itself is independent
/// of this raster. Quarter-resolution bounds the extra work on a large mesh.
#[derive(Debug, Default)]
pub(crate) struct OutlineDepth {
    size: [usize; 2],
    cells: Vec<DepthCell>,
}

impl OutlineDepth {
    /// Start an occluder pass with the shared level depth.
    pub(super) fn copy_from(&mut self, level: &Self) {
        self.size = level.size;
        self.cells.clone_from(&level.cells);
    }

    pub(crate) fn reset(&mut self, size: [u32; 2]) {
        self.size = size.map(|n| n.div_ceil(DEPTH_STEP as u32) as usize);
        self.cells.clear();
        self.cells
            .resize(self.size[0] * self.size[1], DepthCell::default());
    }

    pub(crate) fn push_clip(&mut self, clip: [[f32; 4]; 3]) {
        if !outside(&clip) {
            for tri in clip_near(clip) {
                self.fill(tri);
            }
        }
    }

    fn cell_at(&self, [x, y]: Point, [w, h]: [u32; 2]) -> Option<usize> {
        if w == 0 || h == 0 || self.cells.is_empty() {
            return None;
        }
        let x = x.clamp(0, w as i32 - 1) as usize * self.size[0] / w as usize;
        let y = y.clamp(0, h as i32 - 1) as usize * self.size[1] / h as usize;
        Some(y * self.size[0] + x)
    }

    fn fill(&mut self, tri: [[f32; 4]; 3]) {
        let [w, h] = self.size;
        let points = tri.map(|p| screen(p, [w as u32, h as u32]));
        let [a, b, c] = points;
        let dx = [b[0] - a[0], c[0] - a[0]];
        let dy = [b[1] - a[1], c[1] - a[1]];
        let det = dx[0] * dy[1] - dx[1] * dy[0];
        if det.abs() < 1e-6 {
            return;
        }
        let inv_w = tri.map(|p| p[3].recip());
        let z = std::array::from_fn::<_, 3, _>(|i| tri[i][2] * inv_w[i]);
        let plane = |v: [f32; 3]| {
            let [vb, vc] = [v[1] - v[0], v[2] - v[0]];
            [
                (vb * dy[1] - vc * dy[0]) / det,
                (vc * dx[0] - vb * dx[1]) / det,
            ]
        };
        let zs = plane(z);
        let ws = plane(inv_w);
        scan(points, h as i32, |y, left, right| {
            let l = cell_edge(left).max(0);
            let r = cell_edge(right).min(w as i32);
            let dy = y as f32 + 0.5 - a[1];
            let z_at_y = z[0] + dy * zs[1];
            let w_at_y = inv_w[0] + dy * ws[1];
            for x in l..r {
                let dx = x as f32 + 0.5 - a[0];
                let z = z_at_y + dx * zs[0];
                let cell = &mut self.cells[y as usize * w + x as usize];
                if z < cell.z {
                    *cell = DepthCell {
                        z,
                        inv_w: w_at_y + dx * ws[0],
                    };
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quad(outline: &mut Outline, l: f32, t: f32, r: f32, b: f32) {
        outline.push_screen([[l, t], [r, t], [r, b]]);
        outline.push_screen([[l, t], [r, b], [l, b]]);
    }

    #[test]
    fn the_boundary_is_the_silhouette_with_no_triangle_seam() {
        let mut outline = Outline::default();
        outline.update(1, [12, 12], |o| quad(o, 2., 3., 9., 7.));
        assert_eq!(outline.strokes.len(), 1);
        assert!(outline.strokes[0].closed);
        assert_eq!(outline.edges.len(), 10);
        let mut silhouette = outline
            .edges
            .iter()
            .map(|e| (e.from, e.to))
            .collect::<Vec<_>>();
        let mut expected = vec![([2, 3], [9, 3]), ([9, 7], [2, 7])];
        for y in 3..7 {
            expected.extend([([2, y + 1], [2, y]), ([9, y], [9, y + 1])]);
        }
        silhouette.sort_unstable();
        expected.sort_unstable();
        assert_eq!(silhouette, expected);
    }

    #[test]
    fn a_hole_has_an_edge_and_no_wash() {
        let mut outline = Outline::default();
        outline.update(1, [12, 12], |o| {
            quad(o, 1., 1., 11., 4.);
            quad(o, 1., 8., 11., 11.);
            quad(o, 1., 4., 4., 8.);
            quad(o, 8., 4., 11., 8.);
        });
        assert_eq!(outline.strokes.len(), 2);
        assert!(outline.strokes.iter().all(|s| s.closed));
        assert_eq!(outline.rows[5].0, [[1, 4], [8, 11]]);
        assert!(
            !outline
                .wash
                .iter()
                .any(|&[l, t, r, b]| l <= 6 && 6 < r && t <= 6 && 6 < b)
        );
    }

    #[test]
    fn overlapping_picks_share_one_outline_and_one_layer_of_wash() {
        let mut outline = Outline::default();
        outline.update(1, [16, 16], |o| {
            quad(o, 2., 2., 10., 9.);
            quad(o, 6., 6., 13., 13.);
        });
        assert_eq!(outline.strokes.len(), 1);
        assert!(outline.strokes[0].closed);
        assert_eq!(outline.rows[7].0, [[2, 13]]);
        assert_eq!(
            outline
                .wash
                .iter()
                .filter(|&&[l, t, r, b]| l <= 7 && 7 < r && t <= 7 && 7 < b)
                .count(),
            1
        );
    }

    fn clip_quad(l: f32, r: f32, z: f32) -> [[[f32; 4]; 3]; 2] {
        let [a, b, c, d] = [
            [l, 0.5, z, 1.],
            [r, 0.5, z, 1.],
            [r, -0.5, z, 1.],
            [l, -0.5, z, 1.],
        ];
        [[a, b, c], [a, c, d]]
    }

    #[test]
    fn hidden_parts_have_dim_ink_without_wash_or_an_internal_edge() {
        let mut outline = Outline::default();
        let size = [64, 64];
        let mut wall = OutlineDepth::default();
        wall.reset(size);
        for tri in clip_quad(-1., 0., 0.25) {
            wall.push_clip(tri);
        }
        outline.update(1, size, |o| {
            o.enable_depth();
            for tri in clip_quad(-0.5, 0.5, 0.75) {
                o.push_clip(tri);
            }
            o.apply_occlusion(&wall);
        });
        assert!(outline.strokes.iter().any(|s| s.hidden));
        assert!(outline.strokes.iter().any(|s| !s.hidden));
        assert_eq!(edge_colour(true)[3], 0.35);
        assert_eq!(edge_colour(false)[3], 1.0);
        assert!(outline.wash.iter().all(|r| r[0] >= 32));
        assert!(
            outline
                .edges
                .iter()
                .all(|e| e.from[0] != 32 || e.to[0] != 32)
        );
        assert!(!Style::Hovered.wash());
        assert!(Style::Hovered.width() < Style::Selected.width());
    }

    #[test]
    fn a_14k_triangle_grid_is_scanned_once_and_stationary_frames_reuse_it() {
        let mut outline = Outline::default();
        let size = [700, 500];
        // 70 x 100 quads, two triangles each. Each spans five rows.
        outline.update(1, size, |o| {
            for y in 0..100 {
                for x in 0..70 {
                    let p = |x: i32, y: i32| {
                        [2. * x as f32 / 70. - 1., 1. - 2. * y as f32 / 100., 0.5, 1.]
                    };
                    let [a, b, c, d] = [p(x, y), p(x + 1, y), p(x + 1, y + 1), p(x, y + 1)];
                    o.push_clip([a, b, c]);
                    o.push_clip([a, c, d]);
                }
            }
        });
        assert_eq!(outline.triangles, 14_000);
        assert_eq!(outline.scanlines, 70_000);
        let strokes = outline.strokes.as_ptr();
        outline.update(1, size, |_| {
            panic!("a cache hit must do zero triangle or scanline work")
        });
        assert_eq!(outline.strokes.as_ptr(), strokes);
        outline.update(2, size, |_| {});
        assert_eq!(outline.triangles, 0);
        assert!(outline.strokes.is_empty());
    }
}
