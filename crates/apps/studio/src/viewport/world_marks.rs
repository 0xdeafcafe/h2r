//! The overlays' marks in world space, for the game to draw
//! (docs/apps/studio/game-view.md, "The overlays' marks are the game's").
//!
//! Every overlay over the game's picture that stands at a place in the level
//! (the Live layer's crosses and cameras, the cinematic cameras, decals,
//! readiness findings, Bot spots, encounters, the Firefight and Siege tools,
//! the place tools, the block-out's wire, the area outlines and edit mode's
//! mesh) has a world form: lines, triangles and glyphs in world units, with
//! no camera in them. [`Marks`] collects them in the placements' vertex
//! format; [`collect`] gathers every overlay's marks, and the panel merges
//! them into the placements' entry (`viewport::placed::merge`).
//! The entry is sent again only when the packed marks differ, never for a
//! camera move.
//!
//! What stays Studio's, over the picture: captions and chips (text), the
//! pointer-driven handles and their hit areas, and shapes that are only
//! screen-space (a block-out sketch's picture, the bars over a player).

use agent_proto::editor::PlacementGeometry;
use scenario_edit::gameplay_view::{Batches, Wire};
use scenario_edit::geometry::{self, Vec3};
use scenario_edit::marker_view::Vertex;

use super::desk::Desk;
use super::mirror::Scene;
use super::nav;
#[cfg(feature = "native")]
use crate::app::physics_lab::PhysicsLab;
use super::placed;

/// The width of a cross, a frustum, a link or a wire, in pixels at 1080p; the
/// game scales it to the display and draws it anti-aliased.
pub(crate) const MARK_WIDTH: f32 = 2.0;
/// The width of the selected one.
pub(crate) const SELECTED_WIDTH: f32 = 3.0;

/// The physics inspector's recorded path, and its shown sample.
const TRAIL: [f32; 4] = [0.35, 0.85, 1.0, 0.9];
const TRAIL_PICKED: [f32; 4] = [1.0, 0.8, 0.25, 1.0];
/// The shown sample's diamond, in world units.
const TRAIL_RADIUS: f32 = 0.12;

/// How many segments a ring is cut into.
const RING_SEGMENTS: usize = 24;

/// The twelve edges of a box given by its eight corners (bit 0 is x, bit 1
/// y, bit 2 z).
pub(super) const BOX_EDGES: [(usize, usize); 12] =
    [(0, 1), (1, 3), (3, 2), (2, 0), (4, 5), (5, 7), (7, 6), (6, 4), (0, 4), (1, 5), (2, 6), (3, 7)];

/// The same octahedron for the viewport and its selection silhouette.
pub(super) fn dot_triangles(center: Vec3, radius: f32) -> impl Iterator<Item = [Vec3; 3]> {
    (0..8).map(move |corner| std::array::from_fn(|axis| {
        let mut p = center;
        p[axis] += if corner & (1 << (2 - axis)) == 0 { -radius } else { radius };
        p
    }))
}

/// Marks in world space, in the gameplay view's three classes: translucent
/// fills, wires and glyphs.
#[derive(Clone, Debug, Default)]
pub(crate) struct Marks {
    batches: Batches,
}

impl Marks {
    /// Whether nothing is marked.
    pub(crate) fn is_empty(&self) -> bool {
        self.batches.fills.is_empty() && self.batches.wires.is_empty() && self.batches.glyphs.is_empty()
    }

    /// The marks as the wire geometry, wires grouped by look.
    pub(crate) fn geometry(&self) -> PlacementGeometry {
        placed::pack(&self.batches)
    }

    /// Vertex batches for rendering in Studio's own picture.
    pub(super) fn batches(&self) -> &Batches {
        &self.batches
    }

    /// The fills of another mark layer, in the same world coordinates.
    pub(super) fn add_fills(&mut self, other: &Self) {
        self.batches.fills.extend_from_slice(&other.batches.fills);
    }

    /// A line of `width` pixels (at 1080p) and straight-alpha `color`.
    pub(crate) fn line(&mut self, a: Vec3, b: Vec3, color: [f32; 4], width: f32) {
        if a.iter().chain(&b).all(|n| n.is_finite()) {
            self.batches.wires.push(Wire::new(a, b, [color[0], color[1], color[2]], color[3], width));
        }
    }

    /// The segments through `points`, closed back to the first when `closed`.
    pub(crate) fn polyline(&mut self, points: &[Vec3], closed: bool, color: [f32; 4], width: f32) {
        for pair in points.windows(2) {
            self.line(pair[0], pair[1], color, width);
        }
        if let (true, Some(first), Some(last)) = (closed && points.len() > 2, points.first(), points.last()) {
            self.line(*last, *first, color, width);
        }
    }

    /// A ring of `radius` world units lying flat about `center`.
    pub(crate) fn ring(&mut self, center: Vec3, radius: f32, color: [f32; 4], width: f32) {
        let at = |k: usize| {
            let t = std::f32::consts::TAU * (k % RING_SEGMENTS) as f32 / RING_SEGMENTS as f32;
            [center[0] + radius * t.cos(), center[1] + radius * t.sin(), center[2]]
        };
        for k in 0..RING_SEGMENTS {
            self.line(at(k), at(k + 1), color, width);
        }
    }

    /// The twelve edges of a box given by its eight corners.
    pub(crate) fn wire_box(&mut self, corners: [Vec3; 8], color: [f32; 4], width: f32) {
        for (a, b) in BOX_EDGES {
            self.line(corners[a], corners[b], color, width);
        }
    }

    /// The edges of the box from `lo` to `hi`.
    pub(crate) fn aabb(&mut self, lo: Vec3, hi: Vec3, color: [f32; 4], width: f32) {
        let corners = std::array::from_fn(|i| {
            [
                if i & 1 == 0 { lo[0] } else { hi[0] },
                if i & 2 == 0 { lo[1] } else { hi[1] },
                if i & 4 == 0 { lo[2] } else { hi[2] },
            ]
        });
        self.wire_box(corners, color, width);
    }

    /// A translucent triangle, keeping its size with distance.
    pub(crate) fn tri(&mut self, a: Vec3, b: Vec3, c: Vec3, color: [f32; 4]) {
        if a.iter().chain(&b).chain(&c).any(|n| !n.is_finite()) {
            return;
        }
        let normal = geometry::normalize(geometry::cross(geometry::sub(b, a), geometry::sub(c, a)));
        for p in [a, b, c] {
            self.batches.fills.push(vertex(p, p, normal, color));
        }
    }

    /// A dot: an octahedron of `radius` world units, a glyph that grows
    /// with distance to keep its size on screen
    /// ([`geometry::glyph_scale`]).
    pub(crate) fn dot(&mut self, center: Vec3, radius: f32, color: [f32; 4]) {
        if center.iter().any(|n| !n.is_finite()) || !radius.is_finite() {
            return;
        }
        for points in dot_triangles(center, radius) {
            let normal = geometry::normalize(geometry::sub(
                geometry::scale(geometry::add(geometry::add(points[0], points[1]), points[2]), 1.0 / 3.0),
                center,
            ));
            self.batches.glyphs.extend(points.map(|p| vertex(p, center, normal, color)));
        }
    }

    /// The edges of an octahedron of `radius` world units about `center`: a
    /// diamond.
    pub(crate) fn diamond(&mut self, center: Vec3, radius: f32, color: [f32; 4], width: f32) {
        let tip = |axis: usize, sign: f32| {
            let mut p = center;
            p[axis] += sign * radius;
            p
        };
        for (a, b) in [(0, 1), (1, 2), (2, 0)] {
            for (sa, sb) in [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)] {
                self.line(tip(a, sa), tip(b, sb), color, width);
            }
        }
    }

    /// A cross of three axis lines `radius` world units out of `center`.
    pub(crate) fn cross(&mut self, center: Vec3, radius: f32, color: [f32; 4], width: f32) {
        for axis in 0..3 {
            let mut extent = [0.0; 3];
            extent[axis] = radius;
            self.line(geometry::sub(center, extent), geometry::add(center, extent), color, width);
        }
    }

    /// A pyramid of an apex and four far corners (as `mirror::frustum`
    /// gives): its eight edges, and a faint fill over the far face.
    pub(crate) fn pyramid(&mut self, pyramid: [Vec3; 5], color: [f32; 4], width: f32) {
        let [apex, a, b, c, d] = pyramid;
        for corner in [a, b, c, d] {
            self.line(apex, corner, color, width);
        }
        for (p, q) in [(a, b), (b, c), (c, d), (d, a)] {
            self.line(p, q, color, width);
        }
        let faint = [color[0], color[1], color[2], color[3] * 0.18];
        self.tri(a, b, c, faint);
        self.tri(a, c, d, faint);
    }

    /// A camera at `position` facing `orientation` (yaw, pitch, roll): a
    /// frustum `depth` world units long at the cinematic's 16:9 and 60
    /// degrees, with a small tick over its top edge so a roll reads.
    pub(crate) fn camera(&mut self, position: Vec3, orientation: Vec3, depth: f32, color: [f32; 4], width: f32) {
        let [forward, left, up] = geometry::rotation(orientation);
        let half_h = depth * (CAMERA_FOV * 0.5).tan();
        let half_w = half_h * CAMERA_ASPECT;
        let far = geometry::add(position, geometry::scale(forward, depth));
        let corner = |l: f32, u: f32| {
            geometry::add(far, geometry::add(geometry::scale(left, l * half_w), geometry::scale(up, u * half_h)))
        };
        // Top left, top right, bottom right, bottom left.
        self.pyramid([position, corner(1.0, 1.0), corner(-1.0, 1.0), corner(-1.0, -1.0), corner(1.0, -1.0)], color, width);
        let top = geometry::add(far, geometry::scale(up, half_h));
        let tick = geometry::add(top, geometry::scale(up, half_h * 0.35));
        self.line(top, tick, color, width);
    }
}

/// The vertical field of view a camera's frustum is drawn with.
const CAMERA_FOV: f32 = std::f32::consts::FRAC_PI_3;
/// The width over the height of a camera's frustum.
const CAMERA_ASPECT: f32 = 16.0 / 9.0;

fn vertex(position: Vec3, center: Vec3, normal: Vec3, color: [f32; 4]) -> Vertex {
    Vertex { position, normal, color: [color[0], color[1], color[2]], alpha: color[3], center }
}

/// The marks the panel keeps between frames: the live scene's and the
/// Navigation layers', each made again only when it changed.
#[derive(Default)]
pub(crate) struct State {
    live: Option<PlacementGeometry>,
    /// The Navigation layers' ground, and what it was made of.
    nav: Option<(nav::Shown, Marks, PlacementGeometry)>,
}

impl State {
    /// The marks of the overlays that draw none themselves, for Studio's own
    /// picture while no game draws them: what `tools` adds, and the ground
    /// of the Navigation layers as [`collect`] last made it.
    pub(crate) fn unshown(&self, tools: impl FnOnce(&mut Marks)) -> Vec<Marks> {
        let mut own = Marks::default();
        tools(&mut own);
        let ground = self.nav.as_ref().map(|(_, ground, _)| ground.clone());
        ground.into_iter().chain([own]).filter(|m| !m.is_empty()).collect()
    }
}

/// The physics inspector's trail (docs/apps/studio/physics-lab.md, "Trail"):
/// straight lines between recorded samples that follow one another, and a
/// diamond on the shown one. Only while the panel draws (`frame` or the one
/// before) with the game's level open; nothing past the samples.
#[cfg(feature = "native")]
pub(super) fn physics_trail(lab: &PhysicsLab, open: Option<&str>, frame: usize, marks: &mut Marks) {
    if !lab.drawn_frame.is_some_and(|f| frame.saturating_sub(f) <= 1) || lab.map() != open {
        return;
    }
    let point = |p: [f64; 3]| p.map(|n| n as f32);
    let mut last = None;
    for s in lab.samples() {
        let at = point(s.pos);
        if let Some(from) = last.filter(|from| s.joined && *from != at) {
            marks.line(from, at, TRAIL, MARK_WIDTH);
        }
        last = Some(at);
    }
    if let Some((_, s)) = lab.cursor() {
        marks.diamond(point(s.pos), TRAIL_RADIUS, TRAIL_PICKED, SELECTED_WIDTH);
    }
}

/// Every overlay's marks in world space, packed: what `tools` adds,
/// `live`, the Live layer's scene, and the ground `desk`'s Navigation layers
/// show. `live_changed` says the scene is a new one.
pub(crate) fn collect(state: &mut State, desk: &Desk<'_>, live: &Scene, live_changed: bool, tools: impl FnOnce(&mut Marks)) -> PlacementGeometry {
    if live_changed || state.live.is_none() {
        let mut marks = Marks::default();
        live.world(&mut marks);
        state.live = Some(marks.geometry());
    }
    let mut marks = Marks::default();
    tools(&mut marks);
    let own = marks.geometry();
    let own = match state.live.as_ref() {
        Some(live) if !live.is_empty() => placed::merge(live, &own),
        _ => own,
    };
    let Some(shown) = nav::Shown::of(desk) else {
        state.nav = None;
        return own;
    };
    if state.nav.as_ref().is_none_or(|(of, ..)| *of != shown) {
        let ground = nav::world(desk.session, &shown);
        let packed = ground.geometry();
        state.nav = Some((shown, ground, packed));
    }
    match &state.nav {
        Some((_, _, ground)) => placed::merge(&own, ground),
        None => own,
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;

    const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];

    #[test]
    fn a_dot_is_eight_glyph_triangles_about_its_centre() {
        let mut marks = Marks::default();
        marks.dot([1.0, 2.0, 3.0], 0.5, RED);
        let g = marks.geometry();
        assert_eq!(g.glyphs.len(), 24);
        assert!(g.glyphs.iter().all(|v| v[3..6] == [1.0, 2.0, 3.0]), "every vertex keeps its centre");
        assert!(g.fills.is_empty() && g.wires.is_empty());
        assert!(g.check().is_ok());
    }

    #[test]
    fn a_camera_is_a_frustum_ahead_of_it_with_the_same_look() {
        let mut marks = Marks::default();
        marks.camera([0.0; 3], [0.0; 3], 1.0, RED, 1.0);
        let g = marks.geometry();
        // Eight pyramid edges and the roll tick, in one look.
        assert_eq!(g.wires.len(), 1);
        assert_eq!(g.wires[0].segments.len(), 9);
        // Yaw 0 faces +x: every far point is a unit ahead, the apex is not.
        let ahead = g.wires[0].segments.iter().flatten().filter(|p| (p[0] - 1.0).abs() < 1e-4).count();
        assert!(ahead >= 8, "{ahead}");
        assert_eq!(g.fills.len(), 6, "a faint far face of two triangles");
        assert!(g.check().is_ok());
    }

    #[test]
    fn a_ring_closes_and_a_polyline_closes_only_when_asked() {
        let mut marks = Marks::default();
        marks.ring([0.0; 3], 1.0, RED, 2.0);
        assert_eq!(marks.geometry().wires[0].segments.len(), RING_SEGMENTS);
        let square = [[0.0; 3], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0]];
        let mut open = Marks::default();
        open.polyline(&square, false, RED, 1.0);
        let mut closed = Marks::default();
        closed.polyline(&square, true, RED, 1.0);
        assert_eq!(open.geometry().wires[0].segments.len(), 2);
        assert_eq!(closed.geometry().wires[0].segments.len(), 3);
    }

    #[test]
    fn a_mark_with_a_number_that_is_not_finite_is_left_out() {
        let mut marks = Marks::default();
        marks.line([f32::NAN, 0.0, 0.0], [1.0; 3], RED, 1.0);
        marks.dot([f32::INFINITY, 0.0, 0.0], 1.0, RED);
        marks.tri([f32::NAN; 3], [0.0; 3], [1.0; 3], RED);
        assert!(marks.is_empty());
    }

    #[test]
    fn a_marks_width_reaches_the_wire_format_and_looks_group_by_it() {
        let mut marks = Marks::default();
        marks.cross([0.0; 3], 1.0, RED, MARK_WIDTH);
        marks.cross([5.0, 0.0, 0.0], 1.0, RED, SELECTED_WIDTH);
        marks.pyramid([[0.0; 3]; 5], RED, MARK_WIDTH);
        let g = marks.geometry();
        let mut widths: Vec<f32> = g.wires.iter().map(|w| w.width).collect();
        widths.sort_by(f32::total_cmp);
        assert_eq!(widths, [MARK_WIDTH, SELECTED_WIDTH], "one group a width");
        assert_eq!((MARK_WIDTH, SELECTED_WIDTH), (2.0, 3.0));
        assert!(g.check().is_ok());
        let json = serde_json::to_value(&g).unwrap();
        assert_eq!(json["wires"][0]["width"], 2.0);
    }

    #[test]
    fn the_physics_trail_joins_recorded_samples_only_while_the_panel_shows() {
        use crate::app::physics_lab::Key;
        let mut lab = PhysicsLab::default();
        lab.follow(Some(Key { pairing: 1, map: "example".into(), activation: 1 }));
        for t in 0..3 {
            lab.record(t, [t as f64, 0.0, 0.0]);
        }
        let segments = |lab: &PhysicsLab, open: &str, frame: usize| {
            let mut marks = Marks::default();
            physics_trail(lab, Some(open), frame, &mut marks);
            marks.geometry().wires.iter().map(|w| w.segments.len()).sum::<usize>()
        };
        assert_eq!(segments(&lab, "example", 5), 0, "never drawn");
        lab.drawn_frame = Some(5);
        // Two joins and the diamond's twelve edges.
        assert_eq!(segments(&lab, "example", 6), 14);
        assert_eq!(segments(&lab, "example", 7), 0, "hidden");
        assert_eq!(segments(&lab, "other", 5), 0, "another level is open");
        lab.pick(0);
        let mut marks = Marks::default();
        physics_trail(&lab, Some("example"), 5, &mut marks);
        let picked = marks.geometry().wires.into_iter().find(|w| w.width == SELECTED_WIDTH).unwrap();
        assert!(picked.segments.iter().flatten().all(|p| p[0].abs() <= TRAIL_RADIUS), "on the pinned sample");
    }

    #[test]
    fn a_box_has_twelve_edges() {
        let mut marks = Marks::default();
        marks.aabb([0.0; 3], [1.0; 3], RED, 1.0);
        assert_eq!(marks.geometry().wires[0].segments.len(), 12);
    }
}
