//! The Model tab's CPU pictures (docs/apps/studio/model-tab.md, "Drawing"):
//! Shaded and Wireframe from the posed model's skinned vertices, and the
//! bone and marker overlays `anim.sample` draws into its PNG. The window
//! uploads the same pictures; only Textured needs the GPU.

use scenario_edit::geometry::{self, Camera};
use scenario_edit::native_view::preview::{Matrix, Piece};

use super::{Posed, project};

/// The shaded surface's grey before the light (sRGB 0..1).
const SURFACE: [f32; 3] = [0.78, 0.77, 0.74];
/// The wire's colour.
pub const WIRE: [u8; 4] = [200, 200, 200, 255];
/// Bones and joints: the design standards' light colour.
pub const BONE: [u8; 4] = [240, 228, 66, 255];
/// Markers: the collision family's colour, distinct from the bones.
pub const MARKER: [u8; 4] = [204, 121, 167, 255];

/// An RGBA picture with a depth per pixel.
pub struct Canvas {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    depth: Vec<f32>,
    /// The columns triangles are drawn in: from the first up to the second.
    across: [u32; 2],
}

impl Canvas {
    /// A picture of `size` filled with `background` (sRGB 0..1).
    pub fn new(size: [u32; 2], background: [f64; 3]) -> Self {
        let (w, h) = (size[0].max(1), size[1].max(1));
        let px = background.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
        let rgba = (0..w * h).flat_map(|_| [px[0], px[1], px[2], 255]).collect();
        Self::over([w, h], rgba)
    }

    /// Drawing over a picture already made (the GPU's textured one).
    pub fn over(size: [u32; 2], rgba: Vec<u8>) -> Self {
        let n = (size[0] * size[1]) as usize;
        Self {
            width: size[0],
            height: size[1],
            rgba,
            depth: vec![f32::INFINITY; n],
            across: [0, size[0]],
        }
    }

    /// The drawn surface and lines, with the original clear pixels masked.
    pub(crate) fn cutout(&self, background: [f64; 3]) -> Vec<u8> {
        let clear = background.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
        let mut pixels = self.rgba.clone();
        for (pixel, depth) in pixels.chunks_exact_mut(4).zip(&self.depth) {
            if !depth.is_finite() && pixel[..3] == clear {
                pixel[3] = 0;
            }
        }
        pixels
    }

    /// Triangles go in the columns `from` up to `to` alone, from here on.
    pub fn only(&mut self, from: u32, to: u32) {
        self.across = [from, to.min(self.width)];
    }

    fn blend(&mut self, x: i32, y: i32, c: [u8; 4]) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let at = (y as usize * self.width as usize + x as usize) * 4;
        let a = f32::from(c[3]) / 255.0;
        for k in 0..3 {
            let under = f32::from(self.rgba[at + k]);
            self.rgba[at + k] = (under + (f32::from(c[k]) - under) * a).round() as u8;
        }
        self.rgba[at + 3] = 255;
    }

    /// A filled triangle: corners in pixels with their depth, nearer wins.
    pub fn triangle(&mut self, p: [[f32; 3]; 3], c: [u8; 3]) {
        self.triangle_with(p, |_| c);
    }

    /// A filled triangle whose colour `shade` gives per pixel from the
    /// corners' weights there, perspective-correct (each corner's depth is
    /// its distance along the view): a textured face reads its UVs from
    /// them. Corners in pixels with their depth, nearer wins.
    pub fn triangle_with(&mut self, p: [[f32; 3]; 3], mut shade: impl FnMut([f32; 3]) -> [u8; 3]) {
        self.triangle_cut(p, |weights| Some(shade(weights)));
    }

    /// [`Self::triangle_with`] with holes: where `shade` gives nothing, what
    /// is behind the triangle still shows.
    pub fn triangle_cut(&mut self, p: [[f32; 3]; 3], mut shade: impl FnMut([f32; 3]) -> Option<[u8; 3]>) {
        self.triangle_sampled(p, true, None, |weights| shade(weights));
    }

    /// Shade a face in the chosen projection. When asked for, the visible
    /// triangle edges stand out one pixel inside each face.
    pub(crate) fn triangle_preview(
        &mut self,
        p: [[f32; 3]; 3],
        perspective: bool,
        outline: Option<[u8; 4]>,
        mut shade: impl FnMut([f32; 3]) -> [u8; 3],
    ) {
        self.triangle_sampled(p, perspective, outline, |weights| Some(shade(weights)));
    }

    fn triangle_sampled(&mut self, p: [[f32; 3]; 3], perspective: bool, outline: Option<[u8; 4]>, mut shade: impl FnMut([f32; 3]) -> Option<[u8; 3]>) {
        let edge = |a: [f32; 3], b: [f32; 3], x: f32, y: f32| (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0]);
        let area = edge(p[0], p[1], p[2][0], p[2][1]);
        if area.abs() < 1e-6 || !area.is_finite() {
            return;
        }
        let lo = |k: usize| p.iter().map(|q| q[k]).fold(f32::INFINITY, f32::min).floor().max(0.0) as i32;
        let hi = |k: usize, max: u32| p.iter().map(|q| q[k]).fold(f32::NEG_INFINITY, f32::max).ceil().min(max as f32 - 1.0) as i32;
        let (x0, x1, y0, y1) = (lo(0).max(self.across[0] as i32), hi(0, self.across[1]), lo(1), hi(1, self.height));
        // 1 / depth per corner, for the perspective-correct weights; a
        // corner at or behind the eye keeps the screen's weights.
        let inv = p.map(|q| if q[2] > 1e-6 { 1.0 / q[2] } else { 0.0 });
        let perspective = perspective && inv.iter().all(|i| *i > 0.0 && i.is_finite());
        let outline = outline.map(|ink| {
            let altitude: [f32; 3] = std::array::from_fn(|i| {
                let (a, b) = (p[(i + 1) % 3], p[(i + 2) % 3]);
                area.abs() / (a[0] - b[0]).hypot(a[1] - b[1])
            });
            (ink, altitude)
        });
        for y in y0..=y1 {
            for x in x0..=x1 {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let w0 = edge(p[1], p[2], fx, fy) / area;
                let w1 = edge(p[2], p[0], fx, fy) / area;
                let w2 = 1.0 - w0 - w1;
                if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                    continue;
                }
                let z = w0 * p[0][2] + w1 * p[1][2] + w2 * p[2][2];
                let at = y as usize * self.width as usize + x as usize;
                if z >= self.depth[at] {
                    continue;
                }
                let weights = if perspective {
                    let q = [w0 * inv[0], w1 * inv[1], w2 * inv[2]];
                    let sum = q[0] + q[1] + q[2];
                    q.map(|v| v / sum)
                } else {
                    [w0, w1, w2]
                };
                let Some(mut c) = shade(weights) else { continue };
                if let Some((ink, altitude)) = outline
                    && (w0 * altitude[0]).min(w1 * altitude[1]).min(w2 * altitude[2]) < 1.0
                {
                    let a = f32::from(ink[3]) / 255.0;
                    c = std::array::from_fn(|i| (f32::from(c[i]) * (1.0 - a) + f32::from(ink[i]) * a).round() as u8);
                }
                self.depth[at] = z;
                self.blend(x, y, [c[0], c[1], c[2], 255]);
            }
        }
    }

    /// Reveal the background through the nearest drawn face at each pixel.
    pub(crate) fn reveal_background(&mut self, background: &[u8], opacity: f32) {
        for (face, under) in self.rgba.iter_mut().zip(background) {
            *face = (f32::from(*face) * opacity + f32::from(*under) * (1.0 - opacity)).round() as u8;
        }
    }

    /// A one-pixel line between two points in pixels, over everything.
    pub fn line(&mut self, a: [f32; 2], b: [f32; 2], c: [u8; 4]) {
        let steps = (b[0] - a[0]).abs().max((b[1] - a[1]).abs()).ceil().clamp(1.0, 8192.0) as i32;
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let x = a[0] + (b[0] - a[0]) * t;
            let y = a[1] + (b[1] - a[1]) * t;
            self.blend(x.floor() as i32, y.floor() as i32, c);
        }
    }

    /// A filled disc of radius `r` pixels, over everything.
    pub fn dot(&mut self, at: [f32; 2], r: f32, c: [u8; 4]) {
        let r2 = r * r;
        let reach = r.ceil() as i32;
        for dy in -reach..=reach {
            for dx in -reach..=reach {
                if (dx * dx + dy * dy) as f32 <= r2 {
                    self.blend(at[0].floor() as i32 + dx, at[1].floor() as i32 + dy, c);
                }
            }
        }
    }

    /// How many pixels differ from `background`: what the model covers.
    pub fn covered(&self, background: [f64; 3]) -> usize {
        scenario_edit::native_view::preview::covered(&self.rgba, background)
    }
}

/// The triangles of `piece`, posed as `nodes`, on `canvas` seen by
/// `camera`: grey faces lit from the eye, or with `wire` their edges alone.
pub fn surface(canvas: &mut Canvas, piece: &Piece, nodes: &[Matrix], camera: &Camera, wire: bool) {
    let model = &piece.model.model;
    let world: Vec<[f32; 3]> = model.vertices.iter().map(|v| model.skin(v, nodes)).collect();
    let triangles = model.indices.as_chunks::<3>().0.iter().map(|triangle| triangle.map(|index| index as usize));
    surface_vertices(canvas, &world, triangles, camera, wire);
}

/// The shaded and wireframe modes also draw authored vertices before the
/// source has a map tag and skeleton.
pub(crate) fn surface_vertices(
    canvas: &mut Canvas, world: &[[f32; 3]], triangles: impl Iterator<Item = [usize; 3]>,
    camera: &Camera, wire: bool,
) {
    let (w, h) = (canvas.width as f32, canvas.height as f32);
    let aspect = w / h;
    let screen: Vec<Option<[f32; 3]>> = world
        .iter()
        .map(|&p| project(camera, aspect, p).map(|(uv, d)| [uv[0] * w, uv[1] * h, d]))
        .collect();
    let forward = camera.forward();
    for [a, b, c] in triangles {
        let (Some(Some(pa)), Some(Some(pb)), Some(Some(pc))) = (screen.get(a), screen.get(b), screen.get(c)) else {
            continue;
        };
        if wire {
            canvas.line([pa[0], pa[1]], [pb[0], pb[1]], WIRE);
            canvas.line([pb[0], pb[1]], [pc[0], pc[1]], WIRE);
            canvas.line([pc[0], pc[1]], [pa[0], pa[1]], WIRE);
            continue;
        }
        let n = geometry::normalize(geometry::cross(
            geometry::sub(world[b], world[a]),
            geometry::sub(world[c], world[a]),
        ));
        // A headlight: faces toward the eye bright, edge-on ones dark.
        let light = 0.25 + 0.75 * geometry::dot(n, forward).abs().min(1.0);
        let light = if light.is_finite() { light } else { 0.25 };
        let grey = SURFACE.map(|s| (s * light * 255.0).round().clamp(0.0, 255.0) as u8);
        canvas.triangle([*pa, *pb, *pc], grey);
    }
}

/// The triangles of `piece` as [`surface`] draws them, each point in the
/// colour `colour` gives it from the triangle's number and how much of each
/// corner is there.
pub fn painted(canvas: &mut Canvas, piece: &Piece, nodes: &[Matrix], camera: &Camera, colour: impl Fn(u32, [f32; 3]) -> [u8; 3]) {
    let model = &piece.model.model;
    let (w, h) = (canvas.width as f32, canvas.height as f32);
    let world: Vec<[f32; 3]> = model.vertices.iter().map(|v| model.skin(v, nodes)).collect();
    let screen: Vec<Option<[f32; 3]>> = world.iter().map(|&p| project(camera, w / h, p).map(|(uv, d)| [uv[0] * w, uv[1] * h, d])).collect();
    let forward = camera.forward();
    for (n, tri) in model.indices.chunks_exact(3).enumerate() {
        let [a, b, c] = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
        let (Some(Some(pa)), Some(Some(pb)), Some(Some(pc))) = (screen.get(a), screen.get(b), screen.get(c)) else {
            continue;
        };
        let across = geometry::cross(geometry::sub(world[b], world[a]), geometry::sub(world[c], world[a]));
        let light = 0.35 + 0.65 * geometry::dot(geometry::normalize(across), forward).abs().min(1.0);
        let light = if light.is_finite() { light } else { 0.35 };
        canvas.triangle_with([*pa, *pb, *pc], |share| colour(n as u32, share).map(|v| (f32::from(v) * light).round().clamp(0.0, 255.0) as u8));
    }
}

/// The bones (each node to its parent, joints as dots) and the markers
/// (dots) over `canvas`.
pub fn overlays(canvas: &mut Canvas, posed: &Posed, camera: &Camera, bones: bool, markers: bool) {
    let (w, h) = (canvas.width as f32, canvas.height as f32);
    let aspect = w / h;
    let px = |uv: [f32; 2]| [uv[0] * w, uv[1] * h];
    if bones {
        for (a, b) in super::bones(posed, camera, aspect) {
            canvas.line(px(a), px(b), BONE);
        }
        for j in super::joints(posed, camera, aspect) {
            canvas.dot(px(j), 2.0, BONE);
        }
    }
    if markers {
        for (_, at) in super::marker_points(posed, camera, aspect) {
            canvas.dot(px(at), 3.0, MARKER);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authored_vertices_draw_as_surfaces_and_wires() {
        let vertices = [[0.0, -1.0, -1.0], [0.0, 1.0, -1.0], [0.0, 0.0, 1.0]];
        let size = [64, 64];
        let bounds = ([0.0, -1.0, -1.0], [0.0, 1.0, 1.0]);
        let camera = super::super::framing::fit(bounds, &vertices, [0.0, 0.0], size, 0.0);
        let mut shaded = Canvas::new(size, [0.0; 3]);
        let mut wire = Canvas::new(size, [0.0; 3]);
        surface_vertices(&mut shaded, &vertices, [[0, 1, 2]].into_iter(), &camera, false);
        surface_vertices(&mut wire, &vertices, [[0, 1, 2]].into_iter(), &camera, true);
        assert!(wire.covered([0.0; 3]) > 0);
        assert!(shaded.covered([0.0; 3]) > wire.covered([0.0; 3]));
    }

    #[test]
    fn the_nearer_triangle_wins_whatever_the_order() {
        let mut c = Canvas::new([8, 8], [0.0; 3]);
        let tri = |z: f32| [[0.0, 0.0, z], [8.0, 0.0, z], [0.0, 8.0, z]];
        c.triangle(tri(1.0), [200, 0, 0]);
        c.triangle(tri(2.0), [0, 200, 0]);
        assert_eq!(&c.rgba[..3], &[200, 0, 0]);
        let mut c = Canvas::new([8, 8], [0.0; 3]);
        c.triangle(tri(2.0), [0, 200, 0]);
        c.triangle(tri(1.0), [200, 0, 0]);
        assert_eq!(&c.rgba[..3], &[200, 0, 0]);
        // The far corner of the square is outside the triangle.
        let last = (8 * 8 - 1) * 4;
        assert_eq!(&c.rgba[last..last + 3], &[0, 0, 0]);
    }

    #[test]
    fn what_is_behind_a_hole_shows_through_it() {
        let mut c = Canvas::new([8, 8], [0.0; 3]);
        let tri = |z: f32| [[0.0, 0.0, z], [8.0, 0.0, z], [0.0, 8.0, z]];
        c.triangle_cut(tri(1.0), |w| (w[1] > 0.5).then_some([200, 0, 0]));
        c.triangle(tri(2.0), [0, 200, 0]);
        assert_eq!(&c.rgba[..3], &[0, 200, 0], "the hole");
        assert_eq!(&c.rgba[6 * 4..6 * 4 + 3], &[200, 0, 0], "beside it");
    }

    #[test]
    fn a_triangle_stays_in_the_columns_it_is_given() {
        let mut c = Canvas::new([8, 8], [0.0; 3]);
        let whole = [[0.0, 0.0, 1.0], [16.0, 0.0, 1.0], [0.0, 16.0, 1.0]];
        c.only(0, 3);
        c.triangle(whole, [200, 0, 0]);
        c.only(3, 8);
        c.triangle(whole, [0, 200, 0]);
        let at = |x: usize| [c.rgba[x * 4], c.rgba[x * 4 + 1]];
        assert_eq!([at(0), at(2), at(3), at(7)], [[200, 0], [200, 0], [0, 200], [0, 200]]);
        c.only(8, 8);
        c.triangle([[0.0, 0.0, 0.5], [16.0, 0.0, 0.5], [0.0, 16.0, 0.5]], [9, 9, 9]);
        assert!(!c.rgba.contains(&9), "no columns, nothing drawn");
    }

    #[test]
    fn a_line_and_a_dot_cover_what_they_should() {
        let mut c = Canvas::new([10, 10], [0.0; 3]);
        c.line([0.5, 5.5], [9.5, 5.5], [255, 255, 255, 255]);
        assert_eq!(c.covered([0.0; 3]), 10);
        c.dot([2.5, 2.5], 1.0, [255, 0, 0, 255]);
        assert!(c.covered([0.0; 3]) > 10);
    }
}
