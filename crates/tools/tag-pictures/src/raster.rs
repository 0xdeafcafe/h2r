//! Triangles, lines and dots on a picture in memory, nearer ones in front.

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
    pub fn cutout(&self, background: [f64; 3]) -> Vec<u8> {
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
    pub fn triangle_preview(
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

    /// What is drawn lets `1 - opacity` of what [`Self::cutout`] is put over
    /// show through it.
    pub fn fade(&mut self, opacity: f32) {
        let alpha = (opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
        for (pixel, depth) in self.rgba.chunks_exact_mut(4).zip(&self.depth) {
            if depth.is_finite() {
                pixel[3] = alpha;
            }
        }
    }

    /// Reveal the background through the nearest drawn face at each pixel.
    pub fn reveal_background(&mut self, background: &[u8], opacity: f32) {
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
        let clear = background.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
        self.rgba.as_chunks::<4>().0.iter().filter(|p| (0..3).any(|k| p[k].abs_diff(clear[k]) > 2)).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn what_is_faded_lets_the_ground_show_and_nothing_else_does() {
        let mut c = Canvas::new([8, 8], [0.0; 3]);
        c.triangle([[0.0, 0.0, 1.0], [8.0, 0.0, 1.0], [0.0, 8.0, 1.0]], [200, 0, 0]);
        c.fade(0.5);
        let over = c.cutout([0.0; 3]);
        assert_eq!(&over[..4], &[200, 0, 0, 128]);
        assert_eq!(over[(8 * 8 - 1) * 4 + 3], 0, "beside it");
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
