//! Plain pictures of geometry, drawn without a graphics card: for a sheet
//! `h2` writes and for a card in Studio.
use crate::geom::{Vec3, add, cross, dot, normalize, scale, sub};

/// Samples a pixel, each way.
pub const FINE: usize = 2;
/// Nothing nearer than this is drawn in a view from where someone stands.
const NEAREST: f32 = 0.05;
/// No bound to what is drawn.
pub const ANYWHERE: [Vec3; 2] = [[f32::NEG_INFINITY; 3], [f32::INFINITY; 3]];

pub type Rgb = [u8; 3];

/// Where a picture is taken from: far off along `eye`, with no
/// perspective, or where someone stands.
#[derive(Copy, Clone)]
pub struct View {
    eye: Vec3,
    right: Vec3,
    up: Vec3,
    /// The middle of the picture, or where someone stands.
    centre: Vec3,
    /// Samples a unit; for someone standing, at one unit off.
    zoom: f32,
    /// Samples across and down.
    size: [usize; 2],
    standing: bool,
}

impl View {
    /// All of `bounds`, seen from `eye`, in a picture of `size` pixels.
    pub fn new(eye: Vec3, bounds: [Vec3; 2], size: [usize; 2]) -> View {
        let size = size.map(|side| side * FINE);
        let eye = normalize(eye);
        let right = normalize(cross([0.0, 0.0, 1.0], eye));
        let up = cross(eye, right);
        let half = scale(sub(bounds[1], bounds[0]), 0.5);
        let reach = |way: Vec3| (0..3).map(|k| (half[k] * way[k]).abs()).sum::<f32>();
        let fits = |side: usize, reach: f32| 0.46 * side as f32 / reach.max(0.05);
        View {
            eye,
            right,
            up,
            centre: add(bounds[0], half),
            zoom: fits(size[0], reach(right)).min(fits(size[1], reach(up))),
            size,
            standing: false,
        }
    }

    /// All of `bounds` as someone sees it who stands off along `eye`, their
    /// eyes at `height`.
    pub fn standing(eye: Vec3, height: f32, bounds: [Vec3; 2], size: [usize; 2]) -> View {
        let size = size.map(|side| side * FINE);
        let way = normalize([eye[0], eye[1], 0.0]);
        let half = scale(sub(bounds[1], bounds[0]), 0.5);
        let centre = add(bounds[0], half);
        // As wide a view as a game has.
        let zoom = 0.8 * size[0] as f32;
        let mut far = (half[0] * way[0]).abs() + (half[1] * way[1]).abs() + 0.5;
        loop {
            let from = [centre[0] + far * way[0], centre[1] + far * way[1], height];
            let eye = normalize(sub(from, centre));
            let right = normalize(cross([0.0, 0.0, 1.0], eye));
            let view = View {
                eye,
                right,
                up: cross(eye, right),
                centre: from,
                zoom,
                size,
                standing: true,
            };
            let fits = (0..8).all(|i| {
                let corner: Vec3 = std::array::from_fn(|k| bounds[i >> k & 1][k]);
                let p = view.seen(corner);
                view.before(corner)
                    && (0..2).all(|k| {
                        let side = size[k] as f32;
                        (p[k] - 0.5 * side).abs() < 0.47 * side
                    })
            });
            if fits || far > 1e5 {
                return view;
            }
            far *= 1.04;
        }
    }

    /// Whether a point is in front of whoever looks.
    fn before(&self, p: Vec3) -> bool {
        !self.standing || dot(sub(self.centre, p), self.eye) >= NEAREST
    }

    /// The part of a triangle in front of whoever looks, as triangles.
    fn in_front(&self, p: [Vec3; 3]) -> Vec<[Vec3; 3]> {
        if p.iter().all(|p| self.before(*p)) {
            return vec![p];
        }
        let mut left: Vec<Vec3> = Vec::with_capacity(4);
        for i in 0..3 {
            let (a, b) = (p[i], p[(i + 1) % 3]);
            let [da, db] = [a, b].map(|p| dot(sub(self.centre, p), self.eye) - NEAREST);
            if da >= 0.0 {
                left.push(a);
            }
            if da * db < 0.0 {
                left.push(add(a, scale(sub(b, a), da / (da - db))));
            }
        }
        (2..left.len())
            .map(|i| [left[0], left[i - 1], left[i]])
            .collect()
    }

    /// Samples across and down, and how near.
    pub fn seen(&self, p: Vec3) -> Vec3 {
        let p = sub(p, self.centre);
        let middle = self.size.map(|side| 0.5 * side as f32);
        if self.standing {
            // One over how far off runs evenly over the picture.
            let near = -1.0 / dot(p, self.eye);
            return [
                middle[0] + self.zoom * near * dot(p, self.right),
                middle[1] - self.zoom * near * dot(p, self.up),
                near,
            ];
        }
        [
            middle[0] + self.zoom * dot(p, self.right),
            middle[1] - self.zoom * dot(p, self.up),
            dot(p, self.eye),
        ]
    }
}

/// How a face is drawn.
pub struct Paint {
    pub colour: Rgb,
    /// From behind; `None` leaves it out.
    pub back: Option<Rgb>,
    /// Lines a unit apart, to judge size by.
    pub lines: bool,
    /// Nothing outside is drawn.
    pub within: [Vec3; 2],
}

/// One picture, in samples.
pub struct Pane {
    size: [usize; 2],
    pixels: Vec<Rgb>,
    near: Vec<f32>,
}

impl Pane {
    /// Its pixels across and down.
    pub fn size(&self) -> [usize; 2] {
        self.size.map(|side| side / FINE)
    }

    /// A pixel: the average of its samples.
    pub fn pixel(&self, x: usize, y: usize) -> Rgb {
        let mut sum = [0usize; 3];
        for s in 0..FINE * FINE {
            let (fx, fy) = (FINE * x + s % FINE, FINE * y + s / FINE);
            let p = self.pixels[fy * self.size[0] + fx];
            for k in 0..3 {
                sum[k] += usize::from(p[k]);
            }
        }
        sum.map(|s| (s / (FINE * FINE)) as u8)
    }

    /// All of it, the top row first, red, green, blue and 255.
    pub fn rgba(&self) -> Vec<u8> {
        let [width, height] = self.size();
        let mut out = Vec::with_capacity(4 * width * height);
        for y in 0..height {
            for x in 0..width {
                let [r, g, b] = self.pixel(x, y);
                out.extend([r, g, b, 255]);
            }
        }
        out
    }

    /// An empty picture of `size` pixels.
    pub fn new(size: [usize; 2], paper: Rgb) -> Pane {
        let size = size.map(|side| side * FINE);
        Pane {
            size,
            pixels: vec![paper; size[0] * size[1]],
            near: vec![f32::NEG_INFINITY; size[0] * size[1]],
        }
    }

    /// Draws a triangle, counter-clockwise from the side it shows.
    pub fn face(&mut self, view: &View, p: [Vec3; 3], paint: &Paint) {
        let normal = normalize(cross(sub(p[1], p[0]), sub(p[2], p[0])));
        let to_eye = if view.standing {
            dot(normal, sub(view.centre, p[0]))
        } else {
            dot(normal, view.eye)
        };
        let Some(colour) = (if to_eye > 0.0 {
            Some(paint.colour)
        } else {
            paint.back
        }) else {
            return;
        };
        let sun = normalize(add(view.eye, [0.3, -0.2, 0.7]));
        let shade = 0.45 + 0.55 * dot(normal, sun).abs();
        for p in view.in_front(p) {
            self.triangle(view, p, normal, (colour, shade), paint);
        }
    }

    /// Draws a triangle in front of whoever looks, in a colour and how
    /// much light is on it.
    fn triangle(
        &mut self,
        view: &View,
        p: [Vec3; 3],
        normal: Vec3,
        (colour, shade): (Rgb, f32),
        paint: &Paint,
    ) {
        let s = p.map(|p| view.seen(p));
        let turn = |a: Vec3, b: Vec3, x: f32, y: f32| {
            (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0])
        };
        let whole = turn(s[0], s[1], s[2][0], s[2][1]);
        if !(whole.abs() > 1e-6) {
            return;
        }
        let span = |k: usize| {
            let low = s.iter().map(|p| p[k]).fold(f32::INFINITY, f32::min);
            let high = s.iter().map(|p| p[k]).fold(f32::NEG_INFINITY, f32::max);
            low.max(0.0) as usize..(high.max(0.0) as usize + 1).min(self.size[k])
        };
        // The lines show on the two ways a face runs.
        let runs = normal.map(|n| n.abs() < 0.7);
        let thin = 0.75 / view.zoom;
        for y in span(1) {
            for x in span(0) {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let a = turn(s[1], s[2], fx, fy) / whole;
                let b = turn(s[2], s[0], fx, fy) / whole;
                let c = 1.0 - a - b;
                if a < 0.0 || b < 0.0 || c < 0.0 {
                    continue;
                }
                let near = a * s[0][2] + b * s[1][2] + c * s[2][2];
                let i = y * self.size[0] + x;
                if near <= self.near[i] {
                    continue;
                }
                // What is further off takes less of a standing view.
                let ([a, b, c], thin) = if view.standing {
                    let of = [a * s[0][2], b * s[1][2], c * s[2][2]];
                    (of.map(|x| x / near), thin / near)
                } else {
                    ([a, b, c], thin)
                };
                let at: Vec3 = std::array::from_fn(|k| a * p[0][k] + b * p[1][k] + c * p[2][k]);
                let [low, high] = paint.within;
                if (0..3).any(|k| at[k] < low[k] || at[k] > high[k]) {
                    continue;
                }
                let line =
                    paint.lines && (0..3).any(|k| runs[k] && (at[k] - at[k].round()).abs() < thin);
                let light = if line { 0.72 * shade } else { shade };
                self.near[i] = near;
                self.pixels[i] = colour.map(|c| (f32::from(c) * light) as u8);
            }
        }
    }

    /// Draws a thick line over what is no more than a little nearer.
    pub fn line(&mut self, view: &View, from: Vec3, to: Vec3, colour: Rgb) {
        if !view.before(from) || !view.before(to) {
            return;
        }
        let (a, b) = (view.seen(from), view.seen(to));
        let long = (b[0] - a[0]).abs().max((b[1] - a[1]).abs());
        let steps = (long.min(4.0 * self.size[0].max(self.size[1]) as f32) as usize).max(1);
        let slack = 8.0 / view.zoom;
        for k in 0..=steps {
            let p = add(a, scale(sub(b, a), k as f32 / steps as f32));
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let (x, y) = (p[0] as i32 + dx, p[1] as i32 + dy);
                    let [wide, high] = self.size.map(|side| side as i32);
                    if !(0..wide).contains(&x) || !(0..high).contains(&y) {
                        continue;
                    }
                    let i = y as usize * self.size[0] + x as usize;
                    let nearer = if view.standing {
                        p[2] * (1.0 + slack)
                    } else {
                        p[2] + slack
                    };
                    if nearer >= self.near[i] {
                        self.pixels[i] = colour;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Vec2;

    const SQUARE: [usize; 2] = [320; 2];
    const PAPER: Rgb = [30, 32, 36];
    const STONE: Rgb = [206, 202, 192];

    fn paint(colour: Rgb) -> Paint {
        Paint {
            colour,
            back: None,
            lines: false,
            within: ANYWHERE,
        }
    }

    /// Two units square, facing up at `z`.
    fn square(z: f32) -> [[Vec3; 3]; 2] {
        let [a, b, c, d] = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]];
        [[a, b, c], [a, c, d]].map(|t: [Vec2; 3]| t.map(|p| [p[0], p[1], z]))
    }

    fn middle(pane: &Pane) -> Rgb {
        let [width, height] = pane.size;
        pane.pixels[height / 2 * width + width / 2]
    }

    #[test]
    fn the_nearer_face_hides_the_other_whichever_comes_first() {
        let view = View::new([0.1, 0.1, 1.0], [[-1.0; 3], [1.0; 3]], SQUARE);
        let (red, green) = ([200, 0, 0], [0, 200, 0]);
        for order in [[(0.0, green), (0.5, red)], [(0.5, red), (0.0, green)]] {
            let mut pane = Pane::new(SQUARE, PAPER);
            for (z, colour) in order {
                for t in square(z) {
                    pane.face(&view, t, &paint(colour));
                }
            }
            let [r, g, _] = middle(&pane);
            assert!(r > 100 && g == 0);
        }
    }

    #[test]
    fn a_back_and_what_is_outside_are_not_drawn() {
        let mut pane = Pane::new(SQUARE, PAPER);
        let below = View::new([0.1, 0.1, -1.0], [[-1.0; 3], [1.0; 3]], SQUARE);
        let above = View::new([0.1, 0.1, 1.0], [[-1.0; 3], [1.0; 3]], SQUARE);
        let small = Paint {
            within: [[-1.0, -1.0, 0.5], [1.0; 3]],
            ..paint(STONE)
        };
        for t in square(0.0) {
            pane.face(&below, t, &paint(STONE));
            pane.face(&above, t, &small);
        }
        assert_eq!(middle(&pane), PAPER);
    }

    #[test]
    fn a_picture_need_not_be_square() {
        let size = [90, 30];
        let mut pane = Pane::new(size, PAPER);
        let view = View::new([0.1, 0.1, 1.0], [[-1.0; 3], [1.0; 3]], size);
        for t in square(0.0) {
            pane.face(&view, t, &paint(STONE));
        }
        assert_ne!(middle(&pane), PAPER);
        // It fits the short side, so the long one has room to spare.
        assert_eq!(pane.pixels[size[1] * pane.size[0]], PAPER);
        assert_eq!((pane.size(), pane.rgba().len()), (size, 4 * 90 * 30));
        assert_eq!(pane.pixel(0, 15), PAPER);
    }

    /// Upright, two units square, facing +x at `x`.
    fn upright(x: f32) -> [[Vec3; 3]; 2] {
        let [a, b, c, d] = [[-1.0, 0.0], [1.0, 0.0], [1.0, 2.0], [-1.0, 2.0]];
        [[a, b, c], [a, c, d]].map(|t: [Vec2; 3]| t.map(|p| [x, p[0], p[1]]))
    }

    #[test]
    fn someone_standing_sees_what_is_further_off_smaller() {
        let bounds = [[-8.0, -1.0, 0.0], [0.0, 1.0, 2.0]];
        let view = View::standing([1.0, 0.0, 0.0], 0.6, bounds, SQUARE);
        let wide = |x: f32| {
            let [a, b] = [[x, -1.0, 0.0], [x, 1.0, 0.0]].map(|p| view.seen(p));
            (a[0] - b[0]).abs()
        };
        assert!(wide(0.0) > 1.5 * wide(-8.0));
        // All of it is in the picture.
        for y in [-1.0, 1.0] {
            for z in [0.0, 2.0] {
                let p = view.seen([0.0, y, z]);
                assert!((0..2).all(|k| p[k] > 0.0 && p[k] < view.size[k] as f32));
            }
        }
        let (red, green) = ([200, 0, 0], [0, 200, 0]);
        for order in [[(-8.0, green), (0.0, red)], [(0.0, red), (-8.0, green)]] {
            let mut pane = Pane::new(SQUARE, PAPER);
            for (x, colour) in order {
                for t in upright(x) {
                    pane.face(&view, t, &paint(colour));
                }
            }
            let [r, g, _] = middle(&pane);
            assert!(r > 80 && g == 0, "the near one hides the far one");
        }
    }

    #[test]
    fn what_is_behind_someone_is_not_drawn() {
        let bounds = [[0.0, -1.0, 0.0], [1.0, 1.0, 2.0]];
        let view = View::standing([1.0, 0.0, 0.0], 0.6, bounds, SQUARE);
        // Ground that runs on far past them.
        let t = [[-9.0, -90.0, 0.0], [900.0, 0.0, 0.0], [-9.0, 90.0, 0.0]];
        let left = view.in_front(t);
        assert_eq!(left.len(), 2);
        for p in left.as_flattened() {
            assert!(p[0] < view.centre[0], "{p:?}");
        }
    }
}
