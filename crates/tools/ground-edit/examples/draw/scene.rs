//! A ground in the sun, drawn a ray a pixel: its own shadows, its water, and
//! a few boxes to judge its size by.

use std::f64::consts::PI;
use std::ops::{Add, Mul, Sub};

use forge_shapes::noise::fbm;
use ground_edit::Ground;

/// A place, a direction or a colour in light.
#[derive(Clone, Copy, Debug, Default)]
pub struct V(pub [f64; 3]);

impl Add for V {
    type Output = V;
    fn add(self, b: V) -> V {
        V([0, 1, 2].map(|a| self.0[a] + b.0[a]))
    }
}

impl Sub for V {
    type Output = V;
    fn sub(self, b: V) -> V {
        V([0, 1, 2].map(|a| self.0[a] - b.0[a]))
    }
}

impl Mul<f64> for V {
    type Output = V;
    fn mul(self, k: f64) -> V {
        V(self.0.map(|v| v * k))
    }
}

impl V {
    fn dot(self, b: V) -> f64 {
        (0..3).map(|a| self.0[a] * b.0[a]).sum()
    }

    fn cross(self, b: V) -> V {
        let ([ax, ay, az], [bx, by, bz]) = (self.0, b.0);
        V([ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx])
    }

    fn unit(self) -> V {
        self * (1.0 / self.dot(self).sqrt())
    }

    fn mix(self, b: V, t: f64) -> V {
        self * (1.0 - t) + b * t
    }

    /// This colour, seen through that one.
    fn through(self, b: V) -> V {
        V([0, 1, 2].map(|a| self.0[a] * b.0[a]))
    }

    fn up(self) -> f64 {
        self.0[2]
    }
}

pub fn smooth(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Values at points one apart, read between them.
struct Grid {
    size: [usize; 2],
    at: Vec<f64>,
}

impl Grid {
    /// How far along two neighbours `x` and `y` are, and where.
    fn cell(&self, x: f64, y: f64) -> (usize, f64, f64) {
        let x = x.clamp(0.0, self.size[0] as f64 - 1.000_1);
        let y = y.clamp(0.0, self.size[1] as f64 - 1.000_1);
        (y as usize * self.size[0] + x as usize, x.fract(), y.fract())
    }

    fn get(&self, x: f64, y: f64) -> f64 {
        let (i, u, v) = self.cell(x, y);
        let row = |i: usize| self.at[i] * (1.0 - u) + self.at[i + 1] * u;
        row(i) * (1.0 - v) + row(i + self.size[0]) * v
    }

    /// Each value the average of those up to `reach` away, along then up.
    fn blurred(&self, reach: usize) -> Grid {
        let [w, h] = self.size;
        let mean = |from: &[f64], i: usize, at: usize, len: usize, step: usize| {
            let (lo, hi) = (at.saturating_sub(reach), (at + reach).min(len - 1));
            (lo..=hi).map(|k| from[i + k * step - at * step]).sum::<f64>() / (hi - lo + 1) as f64
        };
        let along: Vec<f64> = (0..w * h).map(|i| mean(&self.at, i, i % w, w, 1)).collect();
        let at = (0..w * h).map(|i| mean(&along, i, i / w, h, w)).collect();
        Grid { size: self.size, at }
    }
}

/// A box stood on the ground.
struct Block {
    at: V,
    turn: (f64, f64),
    lo: V,
    hi: V,
    colour: V,
}

impl Block {
    /// How far along a ray it is, and the way its face looks.
    fn hit(&self, o: V, d: V) -> Option<(f64, V)> {
        let (c, s) = self.turn;
        let turned = |V([x, y, z]): V| [x * c + y * s, y * c - x * s, z];
        let (o, d) = (turned(o - self.at), turned(d));
        let (mut near, mut far, mut axis) = (0.0f64, f64::INFINITY, 0);
        for a in 0..3 {
            let d = if d[a].abs() < 1e-12 { 1e-12 } else { d[a] };
            let (p, q) = ((self.lo.0[a] - o[a]) / d, (self.hi.0[a] - o[a]) / d);
            if p.min(q) > near {
                (near, axis) = (p.min(q), a);
            }
            far = far.min(p.max(q));
        }
        if near >= far || near == 0.0 {
            return None;
        }
        let mut n = [0.0; 3];
        n[axis] = -d[axis].signum();
        Some((near, V([n[0] * c - n[1] * s, n[1] * c + n[0] * s, n[2]])))
    }
}

pub struct Camera {
    at: V,
    ahead: V,
    right: V,
    up: V,
    wide: f64,
}

impl Camera {
    /// `degrees` is how much it sees from side to side.
    pub fn new(at: V, to: V, degrees: f64) -> Camera {
        let ahead = (to - at).unit();
        let right = ahead.cross(V([0.0, 0.0, 1.0])).unit();
        Camera { at, ahead, right, up: right.cross(ahead), wide: (degrees * PI / 360.0).tan() }
    }

    /// The way it looks at `x` and `y` of a picture, each in halves of its
    /// width from the middle.
    fn ray(&self, x: f64, y: f64) -> V {
        (self.ahead + self.right * (x * self.wide) + self.up * (y * self.wide)).unit()
    }
}

/// Rise over run a step along a ray allows for. A wall one cell wide can be
/// steeper; a ray then steps a little into it, and backs out.
const STEEP: f64 = 3.4;
const SKY: [V; 2] = [V([0.80, 0.86, 0.90]), V([0.36, 0.55, 0.80])];
const SUN: V = V([1.05, 0.97, 0.84]);
const SHADE: V = V([0.40, 0.47, 0.58]);
const BOUNCED: V = V([0.10, 0.085, 0.06]);
/// The cut side of the map.
const SIDE: V = V([0.30, 0.25, 0.21]);
const WATER: V = V([0.05, 0.19, 0.24]);

pub struct Scene {
    z: Grid,
    /// The heights, averaged over 2 and over 7 world units each way: a place
    /// below them is in a hollow, and sees less sky.
    round: [Grid; 2],
    /// Red, green and blue of each cell.
    colour: [Grid; 3],
    pub size: [f64; 2],
    low: f64,
    top: f64,
    sea: f64,
    sun: V,
    blocks: Vec<Block>,
}

impl Scene {
    /// `ground` in its paint, each material in its place of `colours`.
    pub fn new(ground: &Ground, colours: &[V]) -> Scene {
        let (w, h) = (ground.columns(), ground.rows());
        let at: Vec<f64> = (0..w * h).map(|i| f64::from(ground.z(i % w, i / w))).collect();
        let (low, top) = at.iter().fold((f64::MAX, f64::MIN), |(lo, hi), &z| (lo.min(z), hi.max(z)));
        let z = Grid { size: [w, h], at };
        let cells = [w - 1, h - 1];
        let colour = [0, 1, 2].map(|a| {
            let of = |i: usize| {
                let weights = ground.weights(i % cells[0], i / cells[0]);
                colours.iter().zip(weights).map(|(c, by)| c.0[a] * f64::from(by) / 255.0).sum::<f64>()
            };
            Grid { size: cells, at: (0..cells[0] * cells[1]).map(of).collect() }
        });
        Scene {
            round: [z.blurred(4), z.blurred(14)],
            z,
            colour,
            size: ground.size().map(f64::from),
            low: low - 3.0,
            top,
            sea: ground.water().map_or(f64::MIN, f64::from),
            sun: V([-0.74, -0.30, 0.50]).unit(),
            blocks: Vec::new(),
        }
    }

    pub fn height(&self, x: f64, y: f64) -> f64 {
        self.z.get(x * 2.0, y * 2.0)
    }

    /// Stands a person 0.7 world units tall there, in red.
    pub fn person(&mut self, x: f64, y: f64) {
        let red = V([0.9, 0.06, 0.08]);
        self.stand([x, y], 0.0, [-0.09, -0.13, 0.0], [0.09, 0.13, 0.55], red);
        self.stand([x, y], 0.0, [-0.07, -0.07, 0.55], [0.07, 0.07, 0.7], red);
    }

    /// Stands boxes as long as a Warthog, 2 world units, there, in orange.
    pub fn warthog(&mut self, x: f64, y: f64, turn: f64) {
        let (orange, black) = (V([0.95, 0.42, 0.05]), V([0.05, 0.05, 0.05]));
        self.stand([x, y], turn, [-1.0, -0.45, 0.2], [1.0, 0.45, 0.5], orange);
        self.stand([x, y], turn, [-0.6, -0.4, 0.5], [0.2, 0.4, 0.85], orange);
        for [a, b] in [[-0.7, -0.45], [-0.7, 0.45], [0.7, -0.45], [0.7, 0.45]] {
            self.stand([x, y], turn, [a - 0.2, b - 0.1, 0.0], [a + 0.2, b + 0.1, 0.4], black);
        }
    }

    fn stand(&mut self, [x, y]: [f64; 2], turn: f64, lo: [f64; 3], hi: [f64; 3], colour: V) {
        let at = V([x, y, self.height(x, y).max(self.sea)]);
        self.blocks.push(Block { at, turn: (turn.cos(), turn.sin()), lo: V(lo), hi: V(hi), colour });
    }

    /// Where a ray comes into the map's box, and where it leaves.
    fn enter(&self, o: V, d: V) -> Option<(f64, f64)> {
        let (lo, hi) = ([0.0, 0.0, self.low], [self.size[0], self.size[1], self.top + 0.01]);
        let (mut near, mut far) = (0.0f64, f64::INFINITY);
        for a in 0..3 {
            let d = if d.0[a].abs() < 1e-12 { 1e-12 } else { d.0[a] };
            let (p, q) = ((lo[a] - o.0[a]) / d, (hi[a] - o.0[a]) / d);
            near = near.max(p.min(q));
            far = far.min(p.max(q));
        }
        (near <= far).then_some((near, far))
    }

    /// How far along a ray the map is, and whether that is its cut side.
    fn hit(&self, o: V, d: V) -> Option<(f64, bool)> {
        let over = |t: f64| {
            let p = o + d * t;
            p.up() - self.height(p.0[0], p.0[1])
        };
        let (near, far) = self.enter(o, d)?;
        if over(near + 1e-6) < 0.0 {
            return Some((near, near > 0.0));
        }
        let run = d.0[0].hypot(d.0[1]);
        let (mut last, mut t) = (near, near);
        while t < far {
            let gap = over(t);
            if gap <= 0.0 {
                for _ in 0..10 {
                    let middle = (last + t) / 2.0;
                    if over(middle) > 0.0 {
                        last = middle;
                    } else {
                        t = middle;
                    }
                }
                return Some((t, false));
            }
            last = t;
            t += (gap / (STEEP * run + d.up().abs())).max(0.04 + t * 0.000_4);
        }
        (d.up() < 0.0 && (o + d * far).up() <= self.low + 0.001).then_some((far, true))
    }

    /// How much of the sun a place sees, 0 to 1.
    fn sunlit(&self, p: V) -> f64 {
        let from = p + self.sun * 0.02;
        if self.blocks.iter().any(|b| b.hit(from, self.sun).is_some()) {
            return 0.0;
        }
        let mut seen = 1.0f64;
        let mut t = 0.15;
        while t < 200.0 {
            let q = p + self.sun * t;
            let [x, y, z] = q.0;
            if z > self.top || x < 0.0 || y < 0.0 || x > self.size[0] || y > self.size[1] {
                break;
            }
            let over = z - self.height(x, y);
            // The sun is not a point, so a far edge casts a soft shadow.
            seen = seen.min(0.5 + over * 28.0 / t);
            if seen <= 0.0 {
                return 0.0;
            }
            t += (over * 0.3).max(0.12);
        }
        smooth(seen)
    }

    /// A colour that faces `n`, with `sun` of the sun on it and `open` of the
    /// sky over it.
    fn lit(colour: V, n: V, sun: f64, open: f64) -> V {
        let sky = SHADE * (open * (0.36 + 0.3 * n.up())) + BOUNCED * (open * (1.0 - n.up()));
        colour.through(SUN * (sun * 1.9) + sky)
    }

    fn ground(&self, p: V) -> V {
        let [px, py, pz] = p.0;
        let (x, y) = (px * 2.0, py * 2.0);
        let across = self.z.get(x - 0.6, y) - self.z.get(x + 0.6, y);
        let up = self.z.get(x, y - 0.6) - self.z.get(x, y + 0.6);
        let n = V([across, up, 0.6]).unit();
        let colour = V([0, 1, 2].map(|a| self.colour[a].get(x - 0.5, y - 0.5)));
        // A little uneven, or a flat colour hides how far away it is.
        let mottle = |seed: u32, size: f64, octaves: u32| {
            f64::from(fbm(seed, [(px / size) as f32, (py / size) as f32, 0.0], octaves))
        };
        let grit = 1.0 + 0.07 * mottle(5, 0.7, 3) + 0.06 * mottle(6, 7.0, 2);
        let [near, far] = [0, 1].map(|k| self.round[k].get(x, y) - pz);
        let open = 1.0 - (0.16 * near + 0.05 * far).clamp(0.0, 0.55);
        let faces = n.dot(self.sun);
        let sun = if faces > 0.0 { faces * self.sunlit(p + n * 0.05) } else { 0.0 };
        Scene::lit(colour * grit, n, sun, open)
    }

    fn side(&self, p: V) -> V {
        let mut n = V([0.0, 0.0, 1.0]);
        for a in 0..2 {
            let out = if p.0[a] < 0.01 {
                -1.0
            } else if p.0[a] > self.size[a] - 0.01 {
                1.0
            } else {
                continue;
            };
            n = V::default();
            n.0[a] = out;
        }
        Scene::lit(SIDE, n, n.dot(self.sun).max(0.0), 1.0)
    }

    fn sky(d: V) -> V {
        SKY[0].mix(SKY[1], smooth(d.up() * 2.2 + 0.1))
    }

    /// What there is to see that way.
    fn look(&self, o: V, d: V) -> V {
        let hit = self.hit(o, d);
        let block = self.blocks.iter().filter_map(|b| b.hit(o, d).map(|(t, n)| (t, n, b.colour)));
        if let Some((t, n, colour)) = block.min_by(|a, b| a.0.total_cmp(&b.0))
            && hit.is_none_or(|(ground, _)| t < ground)
        {
            let faces = n.dot(self.sun).max(0.0);
            return Scene::lit(colour, n, faces * self.sunlit(o + d * t + n * 0.03), 1.0);
        }
        let Some((t, side)) = hit else { return Scene::sky(d) };
        let p = o + d * t;
        let mut colour = if side { self.side(p) } else { self.ground(p) };
        let top = (self.sea - o.up()) / d.up();
        if d.up() < 0.0 && o.up() > self.sea && top < t {
            let q = o + d * top;
            if (0..2).all(|a| q.0[a] >= 0.0 && q.0[a] <= self.size[a]) {
                let deep = 1.0 - (-(t - top) * 0.42).exp();
                let water = WATER * (0.55 + 0.75 * self.sunlit(q + V([0.0, 0.0, 0.03])));
                let shows = 0.03 + 0.75 * (1.0 + d.up()).powi(5);
                colour = colour.through(V([0.75, 0.93, 1.0])).mix(water, 0.12 + 0.88 * deep);
                colour = colour.mix(Scene::sky(V([d.0[0], d.0[1], -d.up()])), shows);
            }
        }
        let inside = t - self.enter(o, d).map_or(0.0, |(near, _)| near);
        colour.mix(SKY[0], 1.0 - (-(inside - 30.0).max(0.0) / 1_100.0).exp())
    }

    /// The whole map from the south, high up.
    pub fn above(&self) -> Camera {
        let [w, h] = self.size;
        let far = w.max(h);
        Camera::new(V([w / 2.0, h / 2.0 - far, far * 1.28]), V([w / 2.0, h * 0.4625, 0.0]), 44.0)
    }

    /// A little over the ground at the map's edge, looking across the middle,
    /// from where the most steep ground is in view and none is in the way.
    pub fn low(&self) -> Camera {
        let [w, h] = self.size;
        let mut best = (f64::MIN, self.above());
        // From the edge, and from two rings nearer the middle.
        for k in 0..96 {
            let (s, c) = (f64::from(k % 32) / 16.0 * PI).sin_cos();
            let out = (1.0 - 0.2 * f64::from(k / 32)) / c.abs().max(s.abs());
            let (x, y) = (w / 2.0 + c * out * (w / 2.0 - 4.0), h / 2.0 + s * out * (h / 2.0 - 4.0));
            let round = (0..81).map(|i| self.height(x + f64::from(i % 9 - 4), y + f64::from(i / 9 - 4)));
            let z = round.fold(self.sea, f64::max) + 3.5;
            let to = V([w / 2.0, h / 2.0, (z - 2.0).min(self.top)]);
            let camera = Camera::new(V([x, y, z]), to, 62.0);
            let mut score = 0.0;
            for i in 0..64 * 40 {
                let d = camera.ray((f64::from(i % 64) - 31.5) / 32.0, (19.5 - f64::from(i / 64)) / 32.0);
                match self.hit(camera.at, d) {
                    Some((t, false)) if t >= 14.0 => {
                        let [x, y, _] = (camera.at + d * t).0;
                        let along = self.height(x + 0.5, y) - self.height(x - 0.5, y);
                        let up = self.height(x, y + 0.5) - self.height(x, y - 0.5);
                        // What fills the view close by hides the rest.
                        score += (0.15 + along.hypot(up).min(1.2)) * t.min(55.0) / 55.0;
                    }
                    Some(_) => score -= 1.5,
                    None => {}
                }
            }
            if score > best.0 {
                best = (score, camera);
            }
        }
        best.1
    }

    /// Draws it, four rays a pixel: rows of three bytes from the top.
    pub fn draw(&self, camera: &Camera, [w, h]: [usize; 2]) -> Vec<u8> {
        let pixel = |x: usize, y: usize| -> [u8; 3] {
            let rays = [[0.25, 0.25], [0.75, 0.25], [0.25, 0.75], [0.75, 0.75]].map(|[u, v]| {
                let (x, y) = (x as f64 + u, y as f64 + v);
                self.look(camera.at, camera.ray(2.0 * x / w as f64 - 1.0, (h as f64 - 2.0 * y) / w as f64))
            });
            rays.into_iter().fold(V::default(), |sum, c| sum + c * 0.25).0.map(shade)
        };
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
        let mut out = vec![0; w * h * 3];
        std::thread::scope(|scope| {
            let parts: Vec<_> = (0..threads)
                .map(|k| {
                    let rows = move || (k..h).step_by(threads);
                    let pixel = &pixel;
                    let draw = move || -> Vec<u8> {
                        rows().flat_map(|y| (0..w).flat_map(move |x| pixel(x, y))).collect()
                    };
                    let part = scope.spawn(draw);
                    (rows, part)
                })
                .collect();
            for (rows, part) in parts {
                let part = part.join().expect("a thread drew its rows");
                for (y, row) in rows().zip(part.chunks(w * 3)) {
                    out[y * w * 3..][..w * 3].copy_from_slice(row);
                }
            }
        });
        out
    }
}

/// Light to a screen's byte: bright parts are held back, not cut off.
fn shade(v: f64) -> u8 {
    let v = v.max(0.0) * 0.5;
    let v = v * (2.51 * v + 0.03) / (v * (2.43 * v + 0.59) + 0.14) * 1.04;
    (255.0 * v.min(1.0).powf(1.0 / 2.2) + 0.5).min(255.0) as u8
}
