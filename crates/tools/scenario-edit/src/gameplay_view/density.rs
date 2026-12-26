//! Camera-dependent annotation geometry and hit targets. Screen coordinates
//! (including cell sizes and label extents) are render-target pixels.
use super::*;
use crate::geometry::{Camera, Mat4, dot, transform};
use crate::marker_view::game_markers::{Kind, digits};

const NEAR: f32 = 24.0;
const FAR: f32 = 48.0;
const CELL: f32 = 40.0;
const DOT_RADIUS: f32 = 1.5;
const HIT_RADIUS: f32 = 4.0;
const NUMBER_HEIGHT: f32 = 8.0;
const NUMBER_X: f32 = 4.0;
/// An area as in the game keeps its look at any distance while its radius
/// covers the second of these pixel counts, and is a dot under the first.
const CARRY: [f32; 2] = [4.0, 8.0];

/// One counted dot. Its hit rectangle includes both the dot and the digits.
#[derive(Clone, Debug)]
pub struct Cluster {
    pub count: usize,
    pub bounds: Bounds,
    pub center: [f32; 2],
    first: Target,
    number_width: f32,
}

impl Cluster {
    pub fn hit(&self, [x, y]: [f32; 2]) -> bool {
        (-HIT_RADIUS..=NUMBER_X + self.number_width + 1.0).contains(&(x - self.center[0]))
            && (y - self.center[1]).abs() <= NUMBER_HEIGHT * 0.5 + 1.0
    }
}

#[derive(Clone, Copy, Debug)]
struct Dot {
    target: Target,
    at: Vec3,
    pixel: [f32; 2],
    distance: f32,
    color: [f32; 3],
}

/// One evaluation for drawing, captions and pointer hits.
#[derive(Clone, Debug, Default)]
pub struct Projected {
    pub batches: Batches,
    /// Clusters are in stable row order for resolving overlapping hits.
    pub clusters: Vec<Cluster>,
    /// Visible logical annotations, before clustering, in near/middle/far order.
    pub counts: [usize; 3],
    /// What the next [`Projected::repack`] draws filtered in or active.
    /// The caller keeps it current; a repack only reads it.
    pub marks: Marks,
    /// How the next [`Projected::repack`] draws the areas. The caller keeps
    /// it current, as it does the marks.
    pub dress: AreaDress,
    glyphs: BTreeMap<Target, f32>,
    dots: Vec<Dot>,
    hovered: Vec<Target>,
    clustered: BTreeSet<Target>,
}

impl Projected {
    /// Near-only captions and details fade out between 18 and 24 units.
    pub fn near_alpha(&self, target: Target) -> f32 {
        self.glyphs.get(&target).copied().unwrap_or(0.0)
    }

    /// Whether this row (including any corner of a grouped hill) has a
    /// projected world-space glyph for ray picking.
    pub fn glyph_visible(&self, target: Target) -> bool {
        self.glyphs.contains_key(&target)
    }

    pub fn hovered(&self, target: Target) -> bool {
        self.hovered.contains(&target)
    }

    pub fn contains_cluster_member(&self, target: Target) -> bool {
        self.clustered.contains(&target)
    }

    /// The closest dot to the pointer, then the nearest object, then row
    /// order. Keep the hit at a focused dot while its near detail is showing.
    pub fn dot_at(&self, pixel: [f32; 2]) -> Option<Target> {
        self.dots
            .iter()
            .filter_map(|d| {
                let dx = d.pixel[0] - pixel[0];
                let dy = d.pixel[1] - pixel[1];
                let delta = dx * dx + dy * dy;
                (delta <= HIT_RADIUS * HIT_RADIUS).then_some((delta, d))
            })
            .min_by(|(da, a), (db, b)| {
                da.total_cmp(db)
                    .then(a.distance.total_cmp(&b.distance))
                    .then(a.target.cmp(&b.target))
            })
            .map(|(_, d)| d.target)
    }
}

/// A shared camera transform and the world-space axes of a pixel billboard.
struct View {
    matrix: Mat4,
    eye: Vec3,
    size: [f32; 2],
    basis: [Vec3; 3],
    ortho_units: Option<f32>,
    perspective_units: f32,
    cluster: bool,
}

impl View {
    fn new(camera: &Camera, size: [u32; 2]) -> Self {
        let size = size.map(|v| v as f32);
        let basis = camera.basis();
        Self {
            matrix: camera.view_proj(size[0] / size[1]),
            eye: camera.eye(),
            size,
            basis,
            ortho_units: camera.ortho.map(|o| o.span / size[0]),
            perspective_units: 2.0 * (camera.fov_y * 0.5).tan() / size[1],
            cluster: !(basis[0][2] < -0.999 && camera.ortho.is_some_and(|o| o.span < 60.0)),
        }
    }

    fn pixel(&self, at: Vec3) -> Option<[f32; 2]> {
        let [x, y, z, w] = transform(&self.matrix, [at[0], at[1], at[2], 1.0]);
        (w > 0.0 && z >= 0.0 && z <= w && x.abs() <= w && y.abs() <= w).then(|| {
            [
                (x / w + 1.0) * 0.5 * self.size[0],
                (1.0 - y / w) * 0.5 * self.size[1],
            ]
        })
    }

    /// Test the positive corner against each clip plane. An outline crossing
    /// a side of the picture stays visible even when its centre is offscreen.
    fn intersects(&self, b: &Bounds) -> bool {
        let m = &self.matrix;
        [
            (0, 1.0),
            (0, -1.0),
            (1, 1.0),
            (1, -1.0),
            (2, 1.0),
            (2, -1.0),
        ]
        .iter()
        .all(|&(axis, sign)| {
            let plane = |k: usize| {
                let w = if axis == 2 && sign > 0.0 {
                    0.0
                } else {
                    m[k][3]
                };
                w + m[k][axis] * sign
            };
            let mut max = plane(3);
            for k in 0..3 {
                let d = plane(k);
                max += d * if d >= 0.0 { b.max[k] } else { b.min[k] };
            }
            max >= 0.0
        })
    }

    /// How far a circle of `radius` at `distance` from the eye carries as a
    /// shape rather than a dot ([`CARRY`]), 0 to 1.
    fn carries(&self, radius: f32, distance: f32) -> f32 {
        let units = self.ortho_units.unwrap_or(distance * self.perspective_units);
        if units <= 0.0 {
            return 1.0;
        }
        ((radius / units - CARRY[0]) / (CARRY[1] - CARRY[0])).clamp(0.0, 1.0)
    }

    fn billboard(&self, at: Vec3) -> impl Fn(f32, f32) -> Vec3 {
        let [f, right, up] = self.basis;
        let units = self
            .ortho_units
            .unwrap_or_else(|| dot(sub(at, self.eye), f) * self.perspective_units);
        let right = scale(right, units);
        let up = scale(up, units);
        move |x, y| add(at, add(scale(right, x), scale(up, y)))
    }

    fn draw_dot(&self, out: &mut Batches, d: &Dot, alpha: f32, count: usize) {
        let point = self.billboard(d.at);
        let r = DOT_RADIUS;
        let vertices = [point(-r, 0.0), point(0.0, -r), point(r, 0.0), point(0.0, r)];
        for i in [0, 1, 2, 0, 2, 3] {
            let position = vertices[i];
            out.glyphs.push(Vertex {
                position,
                normal: scale(self.basis[0], -1.0),
                color: d.color,
                alpha,
                center: position,
            });
        }
        if count > 1 {
            for [a, b] in digits::number(
                count as u32,
                [NUMBER_X, -NUMBER_HEIGHT * 0.5],
                NUMBER_HEIGHT,
            ) {
                out.wires.push(Wire::new(
                    point(a[0], a[1]),
                    point(b[0], b[1]),
                    d.color,
                    1.0,
                    1.0,
                ));
            }
        }
    }
}

impl Annotation {
    fn targets(&self) -> impl Iterator<Item = Target> + '_ {
        std::iter::once(self.target).chain(
            self.members
                .iter()
                .map(|&(b, i)| Target::Placement(b, i))
                .filter(|&t| t != self.target),
        )
    }

    /// World point shared by projected dots, their hits and captions.
    pub fn anchor(&self) -> Vec3 {
        match &self.shape {
            Shape::Marker { placed, .. } => placed.place.at,
            Shape::Bounds { marker, local } => crate::scene::model_to_world(marker, local.center()),
            Shape::Fallback { marker, .. } => marker.position,
        }
    }

    /// Where its caption sits: a volume's at the top centre of its zone,
    /// anything else's at its [`Annotation::anchor`].
    pub fn label_anchor(&self) -> Vec3 {
        match &self.shape {
            Shape::Marker { placed, .. } => placed.zone_top().unwrap_or(placed.place.at),
            _ => self.anchor(),
        }
    }

    fn kind(&self) -> &'static str {
        match &self.shape {
            Shape::Marker { placed, .. } => match &placed.marker.kind {
                Kind::Spawn(use_) => use_.name(),
                other => other.name(),
            },
            Shape::Bounds { marker, .. } | Shape::Fallback { marker, .. } => marker.block.name(),
        }
    }

    fn distance(&self, eye: Vec3, anchor: Vec3) -> f32 {
        // A camera at the edge of a large area (or inside it) sees its outline.
        let nearest = match &self.shape {
            Shape::Marker { placed, .. }
                if self.volume.is_some() || placed.marker.kind.area().is_some() =>
            {
                std::array::from_fn(|i| eye[i].clamp(self.bounds.min[i], self.bounds.max[i]))
            }
            _ => anchor,
        };
        let delta = sub(nearest, eye);
        dot(delta, delta).sqrt()
    }
}

struct Bin<'a> {
    seed: &'a Annotation,
    representative: Dot,
    count: usize,
    bounds: Bounds,
    first: Target,
}

impl Bin<'_> {
    fn include(&mut self, d: Dot, annotation: &Annotation, clustered: &mut BTreeSet<Target>) {
        if self.count == 1 {
            clustered.extend(self.seed.targets());
        }
        clustered.extend(annotation.targets());
        let bounds = annotation.bounds;
        self.count += 1;
        self.bounds.add(bounds.min);
        self.bounds.add(bounds.max);
        self.first = self.first.min(d.target);
        if d.distance
            .total_cmp(&self.representative.distance)
            .then(d.target.cmp(&self.representative.target))
            .is_lt()
        {
            self.representative = d;
        }
    }
}

/// Pack only visible rows. Both resting near tiers retain Sapien's compact
/// mesh. Their difference is the near-only caption/Function eligibility.
/// Hover and selection expand to the full edit mesh at any visible distance.
pub fn pack_projected(
    annotations: &[Annotation],
    palette: &Palette,
    camera: &Camera,
    size: [u32; 2],
    selected: &[(BlockKind, usize)],
    selected_volume: Option<usize>,
    hover: Option<Target>,
) -> Projected {
    let mut frame = Projected::default();
    frame.repack(
        annotations,
        palette,
        camera,
        size,
        selected,
        selected_volume,
        hover,
    );
    frame
}

impl Projected {
    /// Evaluate into the same CPU buffers used by the last upload. A hidden
    /// layer, an empty viewport or a smaller visible set clears stale hits.
    pub fn repack(
        &mut self,
        annotations: &[Annotation],
        palette: &Palette,
        camera: &Camera,
        size: [u32; 2],
        selected: &[(BlockKind, usize)],
        selected_volume: Option<usize>,
        hover: Option<Target>,
    ) {
        self.project::<true>(annotations, palette, camera, size, selected, selected_volume, hover);
    }

    /// Keep the same caption visibility, clusters and pointer targets when
    /// the game already draws the geometry. Clear any old draw batches.
    pub fn repack_targets(
        &mut self,
        annotations: &[Annotation],
        palette: &Palette,
        camera: &Camera,
        size: [u32; 2],
        selected: &[(BlockKind, usize)],
        selected_volume: Option<usize>,
        hover: Option<Target>,
    ) {
        self.project::<false>(annotations, palette, camera, size, selected, selected_volume, hover);
    }

    /// Keep `annotations` under the pointer without drawing them: each one
    /// near enough to carry its glyph has it for ray picking, faded out, and
    /// takes no dot, count or cluster. Call it after a repack, which clears
    /// them; one the repack drew is left as it is.
    pub fn keep_targets(&mut self, annotations: &[Annotation], camera: &Camera, size: [u32; 2]) {
        if size.contains(&0) {
            return;
        }
        let view = View::new(camera, size);
        for a in annotations {
            let at = a.anchor();
            if a.distance(view.eye, at) >= FAR || (view.pixel(at).is_none() && !view.intersects(&a.bounds)) {
                continue;
            }
            for t in a.targets() {
                self.glyphs.entry(t).or_insert(0.0);
            }
        }
    }

    fn project<const DRAW: bool>(
        &mut self,
        annotations: &[Annotation],
        palette: &Palette,
        camera: &Camera,
        size: [u32; 2],
        selected: &[(BlockKind, usize)],
        selected_volume: Option<usize>,
        hover: Option<Target>,
    ) {
        self.batches.fills.clear();
        self.batches.wires.clear();
        self.batches.glyphs.clear();
        self.batches.hill.clear();
        self.clusters.clear();
        self.counts = [0; 3];
        self.glyphs.clear();
        self.dots.clear();
        self.hovered.clear();
        self.clustered.clear();
        if size.contains(&0) {
            return;
        }
        let view = View::new(camera, size);
        let mut bins = BTreeMap::new();
        let mut expanded = Vec::new();
        for a in annotations {
            let at = a.anchor();
            let pixel = view.pixel(at);
            let distance = a.distance(view.eye, at);
            let s = self.marks.state(a, selection_state(a, selected, selected_volume, hover));
            // An area wide enough on screen is a shape at any distance.
            let carries = a.dressed(self.dress).map_or(0.0, |g| view.carries(g.boundary.radius(), distance));
            // Filtered-in and active annotations draw their whole look at any
            // distance, but keep the resting tiers for captions and culling.
            let focused = matches!(s, State::Hover | State::Selected);
            if pixel.is_none()
                && ((distance >= FAR && !focused && carries == 0.0) || !view.intersects(&a.bounds))
            {
                continue;
            }
            let tier = if focused || distance < NEAR {
                0
            } else if distance < FAR {
                1
            } else {
                2
            };
            self.counts[tier] += 1;
            let near = if focused {
                1.0
            } else {
                ((NEAR - distance) / (NEAR * 0.25)).clamp(0.0, 1.0)
            };
            if tier < 2 {
                self.glyphs.extend(a.targets().map(|t| (t, near)));
                if hover.is_some_and(|h| a.covers(h)) {
                    self.hovered.extend(a.targets());
                }
            }
            let dot_alpha = 1.0 - ((FAR - distance) / ((FAR - NEAR) * 0.25)).clamp(0.0, 1.0);
            let shape_alpha = (1.0 - dot_alpha).max(carries);
            if DRAW && s != State::Rest {
                expanded.push((s, distance, a));
            } else if DRAW && shape_alpha > 0.0 {
                let far = ((distance - NEAR) / (FAR - NEAR)).clamp(0.0, 1.0);
                a.push_rest(&mut self.batches, palette, self.dress, shape_alpha, far);
            }
            let Some(pixel) = pixel.filter(|_| dot_alpha > 0.0) else {
                continue;
            };
            let d = Dot {
                target: a.target,
                at,
                pixel,
                distance,
                color: a.rest_colour(palette),
            };
            if tier == 2 && view.cluster && s == State::Rest && carries == 0.0 {
                let cell = (
                    (pixel[0] / CELL) as u32,
                    (pixel[1] / CELL) as u32,
                    a.kind(),
                    a.team,
                );
                bins.entry(cell)
                    .and_modify(|bin: &mut Bin| bin.include(d, a, &mut self.clustered))
                    .or_insert(Bin {
                        seed: a,
                        representative: d,
                        count: 1,
                        bounds: a.bounds,
                        first: d.target,
                    });
            } else {
                // A carried area keeps the dot's hit target without the dot.
                if DRAW && s == State::Rest && carries < 1.0 {
                    view.draw_dot(&mut self.batches, &d, dot_alpha * (1.0 - carries), 1);
                }
                self.dots.push(d);
            }
        }
        for bin in bins.into_values() {
            let d = bin.representative;
            if DRAW {
                view.draw_dot(&mut self.batches, &d, 1.0, bin.count);
            }
            if bin.count > 1 {
                self.clusters.push(Cluster {
                    count: bin.count,
                    bounds: bin.bounds,
                    center: d.pixel,
                    first: bin.first,
                    number_width: digits::width(bin.count as u32) * NUMBER_HEIGHT,
                });
            } else {
                self.dots.push(d);
            }
        }
        self.clusters.sort_by_key(|c| c.first);
        // Expanded geometry is submitted last so coincident resting marks cannot
        // cover it. The selected, then hovered, nearer and lower row wins in
        // that order, over filtered-in and active ones.
        let rank = |s: &State| match s {
            State::Selected => 2,
            State::Hover => 1,
            _ => 0,
        };
        expanded.sort_by(|(sa, da, a), (sb, db, b)| {
            rank(sa)
                .cmp(&rank(sb))
                .then(db.total_cmp(da))
                .then(b.target.cmp(&a.target))
        });
        for (s, _, a) in expanded {
            push_annotation(&mut self.batches, a, palette, self.dress, Some(view.eye), s);
        }
    }
}
