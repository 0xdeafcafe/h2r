//! A sky drawn on the CPU as the game draws one: what the screen, the tiles
//! of the Library and a caller with no window all show.
//!
//! The pieces go over each other in their order, with no depth, each seen
//! from either side. Colours are the game's bytes, 0 to 1, and are mixed as
//! they are.

use crate::Picture;
use crate::scene::{Paint, Scene};
use crate::shape::{Point, Shape, cross, dot, long};

/// Nothing nearer than this is drawn: a sky goes round the eye, and some of
/// it is behind it.
const NEAR: f32 = 0.5;

/// Where a sky is looked at from, z up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub eye: [f32; 3],
    /// Degrees from +x towards +y, as every way of a sky is.
    pub azimuth: f32,
    /// Degrees over the horizon.
    pub up: f32,
    /// Degrees from the left of the picture to its right.
    pub across: f32,
}

/// Which ways a camera's picture goes.
#[derive(Clone, Copy, Debug)]
struct Frame {
    eye: [f32; 3],
    ahead: [f32; 3],
    right: [f32; 3],
    above: [f32; 3],
    /// Pixels a unit off the middle at one unit away.
    scale: f32,
    middle: [f32; 2],
}

impl Camera {
    fn frame(&self, [width, height]: [usize; 2]) -> Frame {
        let ahead = sky_edit::way(self.azimuth, self.up);
        let (s, c) = self.azimuth.to_radians().sin_cos();
        let right = [s, -c, 0.0];
        let half = (self.across.clamp(1.0, 170.0) / 2.0).to_radians().tan();
        Frame {
            eye: self.eye,
            ahead,
            right,
            above: cross(right, ahead),
            scale: width as f32 / 2.0 / half,
            middle: [width as f32 / 2.0, height as f32 / 2.0],
        }
    }

    /// The way of a place in a picture of `size`, in pixels from its top left.
    pub fn way(&self, at: [f32; 2], size: [usize; 2]) -> [f32; 3] {
        self.frame(size).way(at)
    }

    /// Where in a picture of `size` a point is, and how far ahead; nothing
    /// for one behind.
    pub fn place(&self, point: [f32; 3], size: [usize; 2]) -> Option<([f32; 2], f32)> {
        let f = self.frame(size);
        let [x, y, far] = f.seen(point);
        (far > NEAR).then(|| (f.on([x, y, far]), far))
    }

    /// From the level's own eye with all of `shape` in view.
    pub fn on(shape: &Shape, [width, height]: [usize; 2]) -> Camera {
        let middle = shape.middle();
        let away = long(middle);
        let round =
            shape.points.iter().map(|p| long(std::array::from_fn(|i| p.at[i] - middle[i]))).fold(1e-3, f32::max);
        let narrow = (height as f32 / width.max(1) as f32).min(1.0);
        if away < round * 1.2 {
            // It goes round the eye: from outside, and a little over it.
            let away = round * 2.2 / narrow;
            let (azimuth, up) = (180.0f32, -20.0f32);
            let ahead = sky_edit::way(azimuth, up);
            return Camera { eye: std::array::from_fn(|i| middle[i] - ahead[i] * away), azimuth, up, across: 60.0 };
        }
        let [x, y, z] = middle;
        let across = 2.0 * ((round / away).asin().tan() / narrow).atan().to_degrees();
        Camera {
            eye: [0.0; 3],
            azimuth: y.atan2(x).to_degrees(),
            up: z.atan2(x.hypot(y)).to_degrees(),
            across: (across * 1.08).clamp(1.0, 160.0),
        }
    }
}

impl Frame {
    fn way(&self, [x, y]: [f32; 2]) -> [f32; 3] {
        let (a, b) = ((x - self.middle[0]) / self.scale, (self.middle[1] - y) / self.scale);
        let way: [f32; 3] = std::array::from_fn(|i| self.ahead[i] + self.right[i] * a + self.above[i] * b);
        let l = long(way);
        way.map(|v| v / l)
    }

    /// A point as so far right, above and ahead of the eye.
    fn seen(&self, p: [f32; 3]) -> [f32; 3] {
        let p = std::array::from_fn(|i| p[i] - self.eye[i]);
        [dot(p, self.right), dot(p, self.above), dot(p, self.ahead)]
    }

    fn on(&self, [x, y, far]: [f32; 3]) -> [f32; 2] {
        [self.middle[0] + x / far * self.scale, self.middle[1] - y / far * self.scale]
    }
}

/// A picture being drawn, rows from the top.
#[derive(Clone, Debug, PartialEq)]
pub struct Canvas {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<[f32; 3]>,
}

/// The colour a picture all round has one way from the eye.
pub fn towards(painted: &Picture, [x, y, z]: [f32; 3]) -> [f32; 3] {
    let round = 0.5 - y.atan2(x) / std::f32::consts::TAU;
    let c = painted.sample_clamped([round, 0.5 - z.clamp(-1.0, 1.0).asin() / std::f32::consts::PI]);
    [c[0], c[1], c[2]]
}

/// The pieces over `painted`, the whole sky as one picture: once round, and
/// from straight up at its top to straight down, as a panorama is laid.
pub fn all_round(scene: &Scene, paints: &[Paint], painted: &Picture) -> Picture {
    let mut out = painted.clone();
    if scene.pieces.is_empty() || out.width == 0 || out.height == 0 {
        return out;
    }
    // Six pictures, each a quarter of the way round and a pixel over.
    let side = (out.height as usize / 2).max(8);
    let size = [side, side];
    let ways = [(0.0, 0.0), (90.0, 0.0), (180.0, 0.0), (270.0, 0.0), (0.0, 90.0), (0.0, -90.0)];
    let across = 2.0 * (1.0 + 2.0 / side as f32).atan().to_degrees();
    let of = |way| towards(painted, way);
    let sides = ways.map(|(azimuth, up)| {
        let camera = Camera { eye: [0.0; 3], azimuth, up, across };
        let mut canvas = Canvas::new(side, side, [0.0; 3]);
        canvas.backdrop(&camera, of);
        let bare = canvas.pixels.clone();
        canvas.scene(&camera, scene, paints);
        (sky_edit::way(azimuth, up), camera.frame(size), canvas, bare)
    });
    let (w, h) = (out.width as usize, out.height as usize);
    for y in 0..h {
        let up = 90.0 - (y as f32 + 0.5) / h as f32 * 180.0;
        for x in 0..w {
            let way = sky_edit::way(180.0 - (x as f32 + 0.5) / w as f32 * 360.0, up);
            let nearest = sides.iter().max_by(|a, b| dot(a.0, way).total_cmp(&dot(b.0, way)));
            let Some((_, frame, canvas, bare)) = nearest else { continue };
            // Within 55 degrees of the nearest of the six.
            let [px, py] = frame.on(frame.seen(way));
            let at = (py as usize).min(side - 1) * side + (px as usize).min(side - 1);
            // Where no piece is, the paint is as it was.
            if canvas.pixels[at] == bare[at] {
                continue;
            }
            let to = (y * w + x) * 4;
            for (i, v) in canvas.pixels[at].into_iter().enumerate() {
                out.rgba[to + i] = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        }
    }
    out
}

/// A corner on the picture: where, one over how far, and the piece's
/// picture's place over how far.
#[derive(Clone, Copy)]
struct Corner {
    at: [f32; 2],
    near: f32,
    uv: [f32; 2],
}

impl Canvas {
    /// One colour all over.
    pub fn new(width: usize, height: usize, colour: [f32; 3]) -> Canvas {
        Canvas { width, height, pixels: vec![colour; width * height] }
    }

    /// What `behind` has each way: the sky's paint, or its one colour.
    pub fn backdrop(&mut self, camera: &Camera, behind: impl Fn([f32; 3]) -> [f32; 3]) {
        let frame = camera.frame([self.width, self.height]);
        for (i, pixel) in self.pixels.iter_mut().enumerate() {
            let at = [(i % self.width) as f32 + 0.5, (i / self.width) as f32 + 0.5];
            *pixel = behind(frame.way(at));
        }
    }

    /// The pieces over what is there. `paints` are theirs, in their order.
    pub fn scene(&mut self, camera: &Camera, scene: &Scene, paints: &[Paint]) {
        for (piece, paint) in scene.pieces.iter().zip(paints) {
            self.shape(camera, &piece.shape, paint);
        }
    }

    /// One shape over what is there.
    pub fn shape(&mut self, camera: &Camera, shape: &Shape, paint: &Paint) {
        self.each(camera, shape, |pixel, uv| *pixel = paint.over(uv, *pixel));
    }

    /// Lights up where a shape is, for one that is picked.
    pub fn mark(&mut self, camera: &Camera, shape: &Shape, colour: [f32; 3], much: f32) {
        // Once each, however many of its triangles are over each other.
        let mut mask = Canvas::new(self.width, self.height, [0.0; 3]);
        mask.each(camera, shape, |pixel, _| pixel[0] = 1.0);
        for (pixel, _) in self.pixels.iter_mut().zip(&mask.pixels).filter(|p| p.1[0] > 0.0) {
            *pixel = std::array::from_fn(|i| pixel[i] + (colour[i] - pixel[i]) * much);
        }
    }

    fn each(&mut self, camera: &Camera, shape: &Shape, mut to: impl FnMut(&mut [f32; 3], [f32; 2])) {
        let frame = camera.frame([self.width, self.height]);
        for &t in &shape.triangles {
            let corners = shape.corners(t).map(|p: &Point| (frame.seen(p.at), p.uv));
            let mut inside: Vec<([f32; 3], [f32; 2])> = Vec::with_capacity(4);
            for i in 0..3 {
                let (a, b) = (corners[i], corners[(i + 1) % 3]);
                if a.0[2] > NEAR {
                    inside.push(a);
                }
                if (a.0[2] > NEAR) != (b.0[2] > NEAR) {
                    let k = (NEAR - a.0[2]) / (b.0[2] - a.0[2]);
                    let mut at: [f32; 3] = std::array::from_fn(|n| a.0[n] + (b.0[n] - a.0[n]) * k);
                    at[2] = NEAR;
                    inside.push((at, std::array::from_fn(|n| a.1[n] + (b.1[n] - a.1[n]) * k)));
                }
            }
            let on = |&(at, uv): &([f32; 3], [f32; 2])| {
                let near = 1.0 / at[2];
                Corner { at: frame.on(at), near, uv: uv.map(|v| v * near) }
            };
            for i in 2..inside.len() {
                self.triangle([on(&inside[0]), on(&inside[i - 1]), on(&inside[i])], &mut to);
            }
        }
    }

    fn triangle(&mut self, [a, mut b, mut c]: [Corner; 3], to: &mut impl FnMut(&mut [f32; 3], [f32; 2])) {
        // In doubles: a corner may be very far off the picture.
        let edge = |p: [f64; 2], q: [f64; 2], x: f64, y: f64| (q[0] - p[0]) * (y - p[1]) - (q[1] - p[1]) * (x - p[0]);
        let wide = |c: &Corner| c.at.map(f64::from);
        let mut area = edge(wide(&a), wide(&b), wide(&c)[0], wide(&c)[1]);
        if area == 0.0 || !area.is_finite() {
            return;
        }
        if area < 0.0 {
            std::mem::swap(&mut b, &mut c);
            area = -area;
        }
        let ends = |i: usize, most: usize| {
            let all = [a.at[i], b.at[i], c.at[i]];
            let (lo, hi) = (all.iter().copied().fold(f32::MAX, f32::min), all.iter().copied().fold(f32::MIN, f32::max));
            // A float goes to the nearest there is when it is made a `usize`.
            ((lo - 0.5).ceil().max(0.0) as usize, ((hi - 0.5).floor() + 1.0).max(0.0).min(most as f32) as usize)
        };
        let ((x0, x1), (y0, y1)) = (ends(0, self.width), ends(1, self.height));
        let corners = [wide(&a), wide(&b), wide(&c)];
        // A pixel on an edge two triangles share belongs to one of them.
        let owns = |p: [f64; 2], q: [f64; 2]| q[1] < p[1] || (q[1] == p[1] && q[0] > p[0]);
        let sides = [(corners[1], corners[2]), (corners[2], corners[0]), (corners[0], corners[1])];
        let own = sides.map(|(p, q)| owns(p, q));
        for y in y0..y1 {
            for x in x0..x1 {
                let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
                let w = sides.map(|(p, q)| edge(p, q, px, py));
                if (0..3).any(|i| w[i] < 0.0 || (w[i] == 0.0 && !own[i])) {
                    continue;
                }
                let w = w.map(|w| (w / area) as f32);
                let near = a.near * w[0] + b.near * w[1] + c.near * w[2];
                let uv = std::array::from_fn(|i| (a.uv[i] * w[0] + b.uv[i] * w[1] + c.uv[i] * w[2]) / near);
                to(&mut self.pixels[y * self.width + x], uv);
            }
        }
    }

    /// It `by` times smaller a side, each pixel the mean of those it was, so
    /// that what is thinner than a pixel is faint and not in bits.
    pub fn shrunk(&self, by: usize) -> Canvas {
        let by = by.max(1);
        let (width, height) = (self.width / by, self.height / by);
        let mean = |x: usize, y: usize| {
            let all = (0..by * by).map(|k| self.pixels[(y * by + k / by) * self.width + x * by + k % by]);
            all.fold([0.0; 3], |sum: [f32; 3], p| std::array::from_fn(|i| sum[i] + p[i] / (by * by) as f32))
        };
        Canvas { width, height, pixels: (0..width * height).map(|k| mean(k % width, k / width)).collect() }
    }

    /// 4 bytes a pixel, rows from the top.
    pub fn rgba8(&self) -> Vec<u8> {
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        self.pixels.iter().flat_map(|p| [byte(p[0]), byte(p[1]), byte(p[2]), 255]).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: [usize; 2] = [64, 48];

    fn ahead(azimuth: f32, up: f32) -> Camera {
        Camera { eye: [0.0; 3], azimuth, up, across: 90.0 }
    }

    /// A square across the way north, `far` off, its middle at `at`.
    fn square(far: f32, half: f32, [y, z]: [f32; 2]) -> Shape {
        let corner = |a: f32, b: f32| Point {
            at: [far, y + a * half, z + b * half],
            normal: [-1.0, 0.0, 0.0],
            uv: [(1.0 - a) / 2.0, (1.0 - b) / 2.0],
        };
        Shape {
            points: vec![corner(1.0, 1.0), corner(-1.0, 1.0), corner(1.0, -1.0), corner(-1.0, -1.0)],
            triangles: vec![[0, 1, 2], [1, 3, 2]],
        }
    }

    #[test]
    fn a_place_on_the_picture_and_its_way_are_each_others() {
        for camera in [ahead(0.0, 0.0), ahead(130.0, 40.0), ahead(-75.0, -60.0)] {
            for at in [[32.0, 24.0], [3.0, 40.0], [60.0, 5.0]] {
                let way = camera.way(at, SIZE);
                let (back, _) = camera.place(way.map(|v| v * 100.0), SIZE).unwrap();
                assert!((back[0] - at[0]).abs() < 0.01 && (back[1] - at[1]).abs() < 0.01, "{back:?} and not {at:?}");
            }
        }
    }

    #[test]
    fn west_is_left_of_north_and_up_is_up() {
        let camera = ahead(0.0, 0.0);
        let on = |p| camera.place(p, SIZE).unwrap().0;
        let middle = on([100.0, 0.0, 0.0]);
        assert_eq!(middle, [32.0, 24.0]);
        assert!(on([100.0, 20.0, 0.0])[0] < middle[0]);
        assert!(on([100.0, 0.0, 20.0])[1] < middle[1]);
        assert!(camera.place([-100.0, 0.0, 0.0], SIZE).is_none());
    }

    #[test]
    fn each_pixel_of_a_square_is_drawn_once() {
        let mut canvas = Canvas::new(SIZE[0], SIZE[1], [0.0; 3]);
        canvas.each(&ahead(0.0, 0.0), &square(100.0, 50.0, [0.0, 0.0]), |pixel, _| pixel[0] += 1.0);
        let drawn = canvas.pixels.iter().filter(|p| p[0] > 0.0).count();
        assert!(canvas.pixels.iter().all(|p| p[0] <= 1.0), "no seam between its triangles");
        assert_eq!(drawn, 32 * 32);
    }

    #[test]
    fn a_picture_is_laid_with_the_distance_in_it() {
        // A floor that goes off to the north: half way up the picture of it is
        // much more than half way along.
        let floor = |x: f32, y: f32| Point { at: [x, y, -10.0], normal: [0.0, 0.0, 1.0], uv: [x / 1000.0, 0.0] };
        let shape = Shape {
            points: vec![floor(10.0, 500.0), floor(10.0, -500.0), floor(1000.0, 500.0), floor(1000.0, -500.0)],
            triangles: vec![[0, 1, 2], [1, 3, 2]],
        };
        let mut canvas = Canvas::new(SIZE[0], SIZE[1], [0.0; 3]);
        canvas.each(&ahead(0.0, 0.0), &shape, |pixel, uv| pixel[0] = uv[0]);
        for (x, y) in [(32, 30), (20, 40), (50, 47)] {
            let way = ahead(0.0, 0.0).way([x as f32 + 0.5, y as f32 + 0.5], SIZE);
            let along = way[0] * -10.0 / way[2] / 1000.0;
            let got = canvas.pixels[y * SIZE[0] + x][0];
            assert!((got - along).abs() < 1e-3, "{got} and not {along}");
        }
    }

    #[test]
    fn what_goes_round_the_eye_is_cut_where_it_passes_behind() {
        let mut canvas = Canvas::new(SIZE[0], SIZE[1], [0.0; 3]);
        let ball = crate::build::dome(1_000.0);
        canvas.each(&ahead(200.0, 35.0), &ball, |pixel, _| pixel[0] += 1.0);
        let bare = canvas.pixels.iter().filter(|p| p[0] == 0.0).count();
        assert_eq!(bare, 0, "it is all round");
    }

    #[test]
    fn a_piece_is_where_it_stands_in_the_picture_all_round() {
        let paint = Paint { pictures: Vec::new(), adds: false, times: [1.0, 0.0, 0.0], cover: 1.0, haze: None };
        let placed = |shape: Shape| crate::Placed {
            id: "a".into(),
            what: crate::scene::What::Own { mesh: std::sync::Arc::default() },
            stands: sky_edit::Stands { at: [0.0; 3], axes: sky_edit::piece::axes([0.0; 3]), times: [1.0; 3] },
            dye: crate::picture::Dye::NONE,
            art: None,
            haze: None,
            shape,
        };
        let blue = Picture { width: 128, height: 64, rgba: [0, 0, 255, 255].repeat(128 * 64) };
        // One to the north, one unit wide at one unit off: 90 degrees.
        let scene = Scene { pieces: vec![placed(square(100.0, 100.0, [0.0, 0.0]))], ..Scene::default() };
        let round = all_round(&scene, &[paint], &blue);
        let at = |x: usize, y: usize| &round.rgba[(y * 128 + x) * 4..][..3];
        assert_eq!(at(64, 32), [255, 0, 0], "north is in the middle");
        assert_eq!((at(50, 32), at(78, 32)), (&[255, 0, 0][..], &[255, 0, 0][..]));
        for (x, y) in [(44, 32), (84, 32), (0, 32), (64, 2), (64, 62)] {
            assert_eq!(at(x, y), [0, 0, 255], "{x} {y}");
        }
        assert_eq!(all_round(&Scene::default(), &[], &blue), blue);
    }

    #[test]
    fn a_band_thinner_than_a_pixel_has_no_gaps_once_it_is_shrunk() {
        // A ring far off: a band a quarter of a pixel high, a little aslant.
        let band = |a: f32, b: f32| Point { at: [100.0, a * 90.0, a * 9.0 + b * 0.4], ..Point::default() };
        let shape = Shape {
            points: vec![band(1.0, 1.0), band(-1.0, 1.0), band(1.0, -1.0), band(-1.0, -1.0)],
            triangles: vec![[0, 1, 2], [1, 3, 2]],
        };
        let empty = |fine: usize| {
            let mut canvas = Canvas::new(SIZE[0] * fine, SIZE[1] * fine, [0.0; 3]);
            canvas.each(&ahead(0.0, 0.0), &shape, |pixel, _| pixel[0] = 1.0);
            let small = canvas.shrunk(fine);
            assert_eq!([small.width, small.height], SIZE);
            (8..56).filter(|x| (0..SIZE[1]).all(|y| small.pixels[y * SIZE[0] + x][0] == 0.0)).count()
        };
        assert!(empty(1) > 20, "one place a pixel leaves most of it out: {}", empty(1));
        assert_eq!(empty(4), 0);
    }

    #[test]
    fn a_tile_has_all_of_its_shape_in_it() {
        for shape in [square(900.0, 120.0, [400.0, 300.0]), crate::build::dome(500.0)] {
            let camera = Camera::on(&shape, SIZE);
            for p in &shape.points {
                let ([x, y], _) = camera.place(p.at, SIZE).expect("ahead of the eye");
                assert!((0.0..=64.0).contains(&x) && (0.0..=48.0).contains(&y), "{x} {y}");
            }
        }
    }
}
