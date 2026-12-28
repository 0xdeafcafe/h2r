//! The level's depth, drawn on the CPU at a small size, for Studio's marks
//! over the game's picture (docs/apps/studio/game-view.md, "Studio's marks
//! over the picture"): no depth crosses from the game, so Studio
//! rasterises the level's own triangles from the camera the game drew the
//! picture from, and a mark the level stands in front of is left out, as
//! the Draft's depth test leaves it out on the GPU.
//!
//! The buffer holds the nearest view depth per cell. It is made
//! again only when the camera, the picture's size or the level changes
//! (`PictureMarks::refresh`), in the same memory: rasterising allocates
//! nothing per triangle, and nothing at all unless the buffer grows. A point is behind the level when its depth
//! is past the farthest of the 3 by 3 cells round it by more than a small
//! margin, so a mark standing on a floor or against a wall stays.

use scenario_edit::geometry::{Camera, Mat4, Tri, Vec3, transform};

/// Cells across the buffer; the height follows the picture's aspect.
pub const WIDTH: usize = 320;
/// Nearer than this (clip w, world units) the level is cut.
const NEAR: f32 = 0.05;
/// How far past the level's surface a point still counts as in front:
/// a part of its depth, and a fixed reach in world units.
const SLACK: f32 = 0.02;
const REACH: f32 = 0.35;

/// The level's nearest depth per cell, seen from one camera.
#[derive(Clone, Debug, Default)]
pub struct Depth {
    m: Mat4,
    size: [usize; 2],
    ortho: bool,
    /// Nearest view distance or orthographic depth per cell.
    w: Vec<f32>,
}

impl Depth {
    /// A new buffer [`Self::redraw`]n, for the tests.
    #[cfg(test)]
    pub fn draw(tris: &[Tri], camera: &Camera, aspect: f32) -> Depth {
        let mut depth = Depth::default();
        depth.redraw(tris, camera, aspect);
        depth
    }

    /// Rasterises `tris` seen from `camera` into a buffer of the picture's
    /// aspect (`aspect`, width over height), over what it held.
    pub fn redraw(&mut self, tris: &[Tri], camera: &Camera, aspect: f32) {
        let aspect = if aspect.is_finite() && aspect > 0.0 { aspect } else { 1.0 };
        let height = ((WIDTH as f32 / aspect).round() as usize).clamp(8, WIDTH * 4);
        let size = [WIDTH, height];
        let m = camera.view_proj(aspect);
        self.m = m;
        self.ortho = camera.ortho.is_some();
        self.size = size;
        self.w.clear();
        self.w.resize(WIDTH * height, f32::INFINITY);
        for t in tris {
            let clip = t.p.map(|p| transform(&m, [p[0], p[1], p[2], 1.0]));
            // Wholly outside one side of the frustum: nothing to draw.
            if clip.iter().all(|c| c[3] < NEAR)
                || clip.iter().all(|c| c[0] > c[3])
                || clip.iter().all(|c| c[0] < -c[3])
                || clip.iter().all(|c| c[1] > c[3])
                || clip.iter().all(|c| c[1] < -c[3])
            {
                continue;
            }
            for poly in clip_near(&clip) {
                self.fill(&poly);
            }
        }
    }

    /// The buffer's cell of a clip-space point, and its depth (clip w).
    fn cell(&self, c: [f32; 4]) -> Option<([f32; 2], f32)> {
        if c[3] < NEAR {
            return None;
        }
        let [w, h] = self.size.map(|n| n as f32);
        let depth = if self.ortho { c[2] / c[3] } else { c[3] };
        Some(([(c[0] / c[3] + 1.0) * 0.5 * w, (1.0 - c[1] / c[3]) * 0.5 * h], depth))
    }

    /// Fills one triangle already in front of the near plane.
    fn fill(&mut self, clip: &[[f32; 4]; 3]) {
        let [Some((a, wa)), Some((b, wb)), Some((c, wc))] = clip.map(|c| self.cell(c)) else { return };
        let area = edge(a, b, c);
        if area.abs() < 1e-6 {
            return;
        }
        let (w, h) = (self.size[0] as f32, self.size[1] as f32);
        let x0 = a[0].min(b[0]).min(c[0]).floor().max(0.0) as usize;
        let x1 = a[0].max(b[0]).max(c[0]).ceil().min(w) as usize;
        let y0 = a[1].min(b[1]).min(c[1]).floor().max(0.0) as usize;
        let y1 = a[1].max(b[1]).max(c[1]).ceil().min(h) as usize;
        // Orthographic depth and perspective 1/w are linear on screen.
        let [ia, ib, ic] = if self.ortho { [wa, wb, wc] } else { [wa.recip(), wb.recip(), wc.recip()] };
        for y in y0..y1 {
            for x in x0..x1 {
                let p = [x as f32 + 0.5, y as f32 + 0.5];
                let (l0, l1, l2) = (edge(b, c, p) / area, edge(c, a, p) / area, edge(a, b, p) / area);
                if l0 < 0.0 || l1 < 0.0 || l2 < 0.0 {
                    continue;
                }
                let depth = l0 * ia + l1 * ib + l2 * ic;
                if !self.ortho && depth <= 0.0 {
                    continue;
                }
                let at = y * self.size[0] + x;
                let d = if self.ortho { depth } else { depth.recip() };
                if d < self.w[at] {
                    self.w[at] = d;
                }
            }
        }
    }

    /// Whether the world point `p` is in front of the level (or off the
    /// buffer, or behind the eye: those are the caller's to cut).
    pub fn visible(&self, p: Vec3) -> bool {
        self.visible_clip(transform(&self.m, [p[0], p[1], p[2], 1.0]))
    }

    /// [`Self::visible`] of a point already in this camera's clip space.
    pub fn visible_clip(&self, c: [f32; 4]) -> bool {
        if self.w.is_empty() {
            return true;
        }
        let Some((at, d)) = self.cell(c) else { return true };
        let (x, y) = (at[0].floor() as isize, at[1].floor() as isize);
        let mut far: Option<f32> = None;
        for dy in -1..=1 {
            for dx in -1..=1 {
                let (cx, cy) = (x + dx, y + dy);
                if cx < 0 || cy < 0 || cx >= self.size[0] as isize || cy >= self.size[1] as isize {
                    continue;
                }
                let w = self.w[cy as usize * self.size[0] + cx as usize];
                far = Some(far.map_or(w, |f| f.max(w)));
            }
        }
        far.is_none_or(|f| {
            if self.ortho { d <= f + 0.00005 } else { d <= f * (1.0 + SLACK) + REACH }
        })
    }

    /// The buffer's size in cells, for the tests.
    #[cfg(test)]
    pub fn size(&self) -> [usize; 2] {
        self.size
    }
}

fn edge(a: [f32; 2], b: [f32; 2], p: [f32; 2]) -> f32 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}

/// A triangle cut at the near plane: none, one or two triangles.
pub(super) fn clip_near(t: &[[f32; 4]; 3]) -> impl ExactSizeIterator<Item = [[f32; 4]; 3]> + use<> {
    let inside = t.map(|c| c[3] >= NEAR);
    let cut = |a: [f32; 4], b: [f32; 4]| {
        let s = (NEAR - a[3]) / (b[3] - a[3]);
        let mut point = std::array::from_fn::<f32, 4, _>(|i| a[i] + (b[i] - a[i]) * s);
        // The interpolated w can land a hair under the plane it was cut
        // at, and `Depth::cell` then drops the triangle.
        point[3] = NEAR;
        point
    };
    // One plane leaves at most four corners.
    let mut poly = [[0.0; 4]; 4];
    let mut n = 0;
    for i in 0..3 {
        let next = (i + 1) % 3;
        if inside[i] {
            poly[n] = t[i];
            n += 1;
        }
        if inside[i] != inside[next] {
            poly[n] = cut(t[i], t[next]);
            n += 1;
        }
    }
    let fan = [[poly[0], poly[1], poly[2]], [poly[0], poly[2], poly[3]]];
    fan.into_iter().take(n.saturating_sub(2))
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use scenario_edit::geometry::Camera;

    /// A camera at the origin's side looking along +x at `target`.
    fn camera() -> Camera {
        Camera { distance: 10.0, ..Camera::default() }
    }

    /// A wall square across the line of sight at `at` along the view, `half` wide.
    fn wall(cam: &Camera, along: f32, half: f32) -> Vec<Tri> {
        let eye = cam.eye();
        let [f, r, u] = cam.basis();
        let c: Vec3 = std::array::from_fn(|i| eye[i] + f[i] * along);
        let p = |x: f32, y: f32| -> Vec3 { std::array::from_fn(|i| c[i] + r[i] * x + u[i] * y) };
        let n = f.map(|v| -v);
        vec![
            Tri { p: [p(-half, -half), p(half, -half), p(half, half)], n },
            Tri { p: [p(-half, -half), p(half, half), p(-half, half)], n },
        ]
    }

    fn ahead(cam: &Camera, along: f32, side: f32) -> Vec3 {
        let eye = cam.eye();
        let [f, r, _] = cam.basis();
        std::array::from_fn(|i| eye[i] + f[i] * along + r[i] * side)
    }

    /// A point behind a wall is hidden; one in front of it, beside it or
    /// standing on it (within the reach) is shown; with no level nothing
    /// is hidden.
    #[test]
    fn a_point_behind_the_level_is_hidden_and_one_before_it_is_not() {
        let cam = camera();
        let depth = Depth::draw(&wall(&cam, 6.0, 1.0), &cam, 16.0 / 9.0);
        assert_eq!(depth.size(), [WIDTH, 180]);
        assert!(!depth.visible(ahead(&cam, 9.0, 0.0)), "behind the wall");
        assert!(depth.visible(ahead(&cam, 4.0, 0.0)), "before it");
        assert!(depth.visible(ahead(&cam, 6.1, 0.0)), "on its face");
        assert!(depth.visible(ahead(&cam, 9.0, 4.0)), "beside it");
        assert!(Depth::draw(&[], &cam, 2.0).visible(ahead(&cam, 9.0, 0.0)));
        assert!(Depth::default().visible(ahead(&cam, 9.0, 0.0)), "no buffer hides nothing");
    }

    /// A floor that runs under the eye (crossing the near plane) still
    /// hides what is under it: the triangle is cut, not dropped.
    #[test]
    fn a_triangle_through_the_lens_is_cut_not_dropped() {
        let cam = camera();
        // The wall's square, so big its near corners pass behind the eye.
        let [f, ..] = cam.basis();
        let mut tris = wall(&cam, 6.0, 40.0);
        for t in &mut tris {
            for p in &mut t.p {
                // Tilt: the left side comes 12 units nearer, past the eye.
                let side = p[0] - cam.eye()[0];
                let _ = side;
                *p = std::array::from_fn(|i| p[i] - f[i] * 0.0);
            }
        }
        let tilted: Vec<Tri> = tris
            .iter()
            .map(|t| {
                let [_, r, _] = cam.basis();
                let p = t.p.map(|p| {
                    let x: f32 = (0..3).map(|i| (p[i] - cam.eye()[i]) * r[i]).sum();
                    std::array::from_fn(|i| p[i] - f[i] * x * 0.4)
                });
                Tri { p, n: t.n }
            })
            .collect();
        assert!(tilted.iter().any(|t| t.p.iter().any(|p| {
            let c = transform(&cam.view_proj(1.0), [p[0], p[1], p[2], 1.0]);
            c[3] < NEAR
        })), "a corner is behind the eye");
        let depth = Depth::draw(&tilted, &cam, 1.0);
        assert!(!depth.visible(ahead(&cam, 30.0, 0.0)), "behind the cut wall");
    }

    /// A buffer drawn over holds what a new one would: nothing of the last
    /// camera, level or size is left, and it grows no memory it has.
    #[test]
    fn a_reused_buffer_matches_a_new_one() {
        let cam = camera();
        let mut depth = Depth::draw(&wall(&cam, 6.0, 40.0), &cam, 1.0);
        let memory = depth.w.as_ptr();
        let moved = Camera { distance: 14.0, ..cam };
        for (tris, camera, aspect) in [(wall(&cam, 8.0, 1.0), moved, 16.0 / 9.0), (Vec::new(), cam, 2.0)] {
            depth.redraw(&tris, &camera, aspect);
            let new = Depth::draw(&tris, &camera, aspect);
            assert_eq!((depth.size(), depth.m, &depth.w), (new.size(), new.m, &new.w));
            assert_eq!(depth.w.as_ptr(), memory, "a smaller picture keeps the memory");
        }
    }

    #[test]
    fn the_near_cut_keeps_what_is_in_front() {
        let a = [0.0, 0.0, 0.0, 1.0];
        let b = [1.0, 0.0, 0.0, 1.0];
        let behind = [0.0, 1.0, 0.0, -1.0];
        assert_eq!(clip_near(&[a, b, behind]).len(), 2);
        assert_eq!(clip_near(&[a, behind, behind]).len(), 1);
        assert_eq!(clip_near(&[behind; 3]).len(), 0);
        assert_eq!(clip_near(&[a, b, a]).collect::<Vec<_>>(), [[a, b, a]]);
        for t in clip_near(&[a, b, behind]) {
            assert!(t.iter().all(|c| c[3] >= NEAR - 1e-6));
        }
    }
}
