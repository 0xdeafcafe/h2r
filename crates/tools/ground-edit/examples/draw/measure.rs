//! Whether a ground can be played on, in numbers.

use ground_edit::Ground;

/// Ground this steep or less counts as flat, in degrees.
const FLAT: f64 = 10.0;
/// What a car is taken to climb and how wide it is, in degrees and world
/// units. Both are assumed: what a Warthog climbs has not been measured.
const CLIMBS: f64 = 25.0;
const WIDTH: f64 = 2.0;

pub struct Measured {
    /// Shares of the ground, 0 to 1.
    pub flat: f64,
    pub drivable: f64,
    /// Of the flat ground, how much one car can get about on.
    pub reached: f64,
    /// Whether that takes in the middle of the map.
    pub middle: bool,
    pub steepest: f64,
    /// The widest car that gets from one side of the map to another, in world
    /// units, on ground no more than `under` above the lowest.
    pub way: f64,
}

/// Cells, by how far each is from one too steep.
struct Room {
    w: usize,
    h: usize,
    clear: Vec<f64>,
}

impl Room {
    fn new(w: usize, h: usize, steep: impl Fn(usize) -> bool) -> Room {
        let mut clear: Vec<f64> = (0..w * h).map(|i| if steep(i) { 0.0 } else { f64::MAX }).collect();
        let far = |x: i64, y: i64| if x == 0 || y == 0 { 0.5 } else { 0.5 * std::f64::consts::SQRT_2 };
        // Once down with those above and to the left, once back up.
        for (order, sign) in [((0..w * h).collect::<Vec<_>>(), -1), ((0..w * h).rev().collect(), 1)] {
            for i in order {
                for [x, y] in [[1i64, 0i64], [0, 1], [1, 1], [-1, 1]] {
                    let (c, r) = ((i % w) as i64 + x * sign, (i / w) as i64 + y * sign);
                    if c >= 0 && r >= 0 && c < w as i64 && r < h as i64 {
                        clear[i] = clear[i].min(clear[r as usize * w + c as usize] + far(x, y));
                    }
                }
            }
        }
        Room { w, h, clear }
    }

    /// The parts a car this wide can get about on, each a list of cells.
    fn parts(&self, width: f64) -> Vec<Vec<usize>> {
        let fits = |i: usize| self.clear[i] >= width / 2.0;
        let mut seen = vec![false; self.clear.len()];
        let mut out = Vec::new();
        for first in 0..seen.len() {
            if seen[first] || !fits(first) {
                continue;
            }
            seen[first] = true;
            let mut part = vec![first];
            let mut k = 0;
            while k < part.len() {
                let i = part[k];
                let (c, r) = (i % self.w, i / self.w);
                let next = [
                    (c > 0).then(|| i - 1),
                    (c + 1 < self.w).then(|| i + 1),
                    (r > 0).then(|| i - self.w),
                    (r + 1 < self.h).then(|| i + self.w),
                ];
                for j in next.into_iter().flatten() {
                    if !seen[j] && fits(j) {
                        seen[j] = true;
                        part.push(j);
                    }
                }
                k += 1;
            }
            out.push(part);
        }
        out
    }

    /// Whether a part meets two sides of the map.
    fn crosses(&self, part: &[usize]) -> bool {
        let on = |side: fn(usize, usize, &Room) -> bool| part.iter().any(|&i| side(i % self.w, i / self.w, self));
        let sides = [
            on(|c, _, _| c == 0),
            on(|c, _, m| c + 1 == m.w),
            on(|_, r, _| r == 0),
            on(|_, r, m| r + 1 == m.h),
        ];
        sides.into_iter().filter(|&s| s).count() >= 2
    }
}

pub fn measure(ground: &Ground, under: f64) -> Measured {
    let (w, h) = (ground.columns() - 1, ground.rows() - 1);
    let z = |c: usize, r: usize| f64::from(ground.z(c, r)) * 2.0;
    // Of a cell's two triangles, the steeper.
    let slopes: Vec<f64> = (0..w * h)
        .map(|i| {
            let (c, r) = (i % w, i / w);
            let (sw, se, nw, ne) = (z(c, r), z(c + 1, r), z(c, r + 1), z(c + 1, r + 1));
            (se - sw).hypot(ne - se).max((ne - nw).hypot(nw - sw)).atan().to_degrees()
        })
        .collect();
    let share = |limit: f64| slopes.iter().filter(|&&s| s <= limit).count() as f64 / slopes.len() as f64;
    let lowest = (0..w * h).map(|i| z(i % w, i / w) / 2.0).fold(f64::MAX, f64::min);
    let room = Room::new(w, h, |i| slopes[i] > CLIMBS);
    let main = room.parts(WIDTH).into_iter().max_by_key(Vec::len).unwrap_or_default();
    let flat = share(FLAT);
    let on_flat = main.iter().filter(|&&i| slopes[i] <= FLAT).count() as f64 / slopes.len() as f64;
    let low = Room::new(w, h, |i| slopes[i] > CLIMBS || z(i % w, i / w) / 2.0 > lowest + under);
    let way = (1..=40).map(f64::from).take_while(|&width| low.parts(width).iter().any(|p| low.crosses(p))).last();
    Measured {
        flat,
        drivable: share(CLIMBS),
        reached: if flat > 0.0 { on_flat / flat } else { 0.0 },
        middle: main.contains(&(h / 2 * w + w / 2)),
        steepest: slopes.iter().copied().fold(0.0, f64::max),
        way: way.unwrap_or(0.0),
    }
}
