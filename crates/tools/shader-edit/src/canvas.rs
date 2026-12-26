//! Where nodes and wires lie, for whoever draws them: a node's size and
//! its ends, a wire's curve and how near a point is to it, and a layout.
//! Everything is in the canvas's own units, which are pixels at full size.

use serde::Serialize;

/// How wide a node is.
pub const WIDTH: f32 = 148.0;
/// How high its title is.
pub const TITLE: f32 = 24.0;
/// How high each row under it is: an input on the left, an output on the
/// right.
pub const ROW: f32 = 20.0;
/// How high a node's picture is, under its title and over its rows.
pub const PICTURE: f32 = 64.0;
/// What is over the picture, and under it.
pub const PICTURE_EDGE: f32 = 4.0;
/// What is under the last row.
const FOOT: f32 = 6.0;
/// The room a layout leaves between columns, and between nodes in one.
const GAP: [f32; 2] = [60.0, 28.0];

/// A box, by its top left corner.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Rect {
    pub at: [f32; 2],
    pub size: [f32; 2],
}

impl Rect {
    /// The box between two corners, whichever way they were dragged.
    pub fn between(a: [f32; 2], b: [f32; 2]) -> Self {
        let at = [a[0].min(b[0]), a[1].min(b[1])];
        Self {
            at,
            size: [a[0].max(b[0]) - at[0], a[1].max(b[1]) - at[1]],
        }
    }

    fn end(&self) -> [f32; 2] {
        [self.at[0] + self.size[0], self.at[1] + self.size[1]]
    }

    pub fn holds(&self, p: [f32; 2]) -> bool {
        let end = self.end();
        (0..2).all(|i| self.at[i] <= p[i] && p[i] <= end[i])
    }

    /// Whether the two share any room.
    pub fn meets(&self, other: &Self) -> bool {
        let (a, b) = (self.end(), other.end());
        (0..2).all(|i| self.at[i] <= b[i] && other.at[i] <= a[i])
    }

    /// The middle of its right side, where a wire leaves.
    pub fn right(&self) -> [f32; 2] {
        [self.end()[0], self.at[1] + self.size[1] / 2.0]
    }

    /// The middle of its left side, where a wire arrives.
    pub fn left(&self) -> [f32; 2] {
        [self.at[0], self.at[1] + self.size[1] / 2.0]
    }
}

/// How far down a node its rows start: under its title, and under its
/// picture if it has one.
pub fn rows(picture: bool) -> f32 {
    TITLE
        + if picture {
            PICTURE + 2.0 * PICTURE_EDGE
        } else {
            0.0
        }
}

/// The box of a node with this many rows.
pub fn node(at: [f32; 2], count: usize, picture: bool) -> Rect {
    Rect {
        at,
        size: [WIDTH, rows(picture) + ROW * count.max(1) as f32 + FOOT],
    }
}

/// Where the wire of row `row` arrives.
pub fn input(at: [f32; 2], row: usize, picture: bool) -> [f32; 2] {
    [at[0], at[1] + rows(picture) + ROW * (row as f32 + 0.5)]
}

/// Where the wire of row `row` leaves.
pub fn output(at: [f32; 2], row: usize, picture: bool) -> [f32; 2] {
    [at[0] + WIDTH, input(at, row, picture)[1]]
}

/// A wire as a cubic curve: its two ends and the handles between them.
pub fn wire(from: [f32; 2], to: [f32; 2]) -> [[f32; 2]; 4] {
    let reach = ((to[0] - from[0]).abs() / 2.0).clamp(24.0, 160.0);
    [from, [from[0] + reach, from[1]], [to[0] - reach, to[1]], to]
}

/// A wire that goes through `bends` on its way: a curve for each piece,
/// each leaving as the one before arrives.
pub fn path(from: [f32; 2], bends: &[[f32; 2]], to: [f32; 2]) -> Vec<[[f32; 2]; 4]> {
    if bends.is_empty() {
        return vec![wire(from, to)];
    }
    let stops: Vec<[f32; 2]> = std::iter::once(from)
        .chain(bends.iter().copied())
        .chain(std::iter::once(to))
        .collect();
    let last = stops.len() - 1;
    // A third of the way it is going at each stop: level at both ends.
    let going = |i: usize, piece: f32| -> [f32; 2] {
        if i == 0 || i == last {
            return [piece / 3.0, 0.0];
        }
        let (a, b) = (stops[i - 1], stops[i + 1]);
        let (across, down) = (b[0] - a[0], b[1] - a[1]);
        let long = across.hypot(down).max(1.0);
        [across / long * piece / 3.0, down / long * piece / 3.0]
    };
    stops
        .windows(2)
        .enumerate()
        .map(|(i, s)| {
            let piece = (s[1][0] - s[0][0]).hypot(s[1][1] - s[0][1]);
            let (out, into) = (going(i, piece), going(i + 1, piece));
            [
                s[0],
                [s[0][0] + out[0], s[0][1] + out[1]],
                [s[1][0] - into[0], s[1][1] - into[1]],
                s[1],
            ]
        })
        .collect()
}

/// How far `p` is from a wire, near enough to tell which one is under a
/// pointer.
pub fn distance(wire: &[[f32; 2]; 4], p: [f32; 2]) -> f32 {
    const PIECES: usize = 32;
    let at = |i: usize| -> [f32; 2] {
        let t = i as f32 / PIECES as f32;
        let u = 1.0 - t;
        let by = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
        std::array::from_fn(|k| (0..4).map(|j| by[j] * wire[j][k]).sum())
    };
    (0..PIECES)
        .map(|i| from_piece(at(i), at(i + 1), p))
        .fold(f32::INFINITY, f32::min)
}

fn from_piece(a: [f32; 2], b: [f32; 2], p: [f32; 2]) -> f32 {
    let (along, to) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
    let len = along[0] * along[0] + along[1] * along[1];
    let t = if len > 0.0 {
        ((to[0] * along[0] + to[1] * along[1]) / len).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (to[0] - t * along[0]).hypot(to[1] - t * along[1])
}

/// Places for nodes of these sizes, with each wire `(from, to)` going
/// right: the ends in the last column at 0 across, and every other node a
/// column left of the nearest thing it feeds. A node with no wires stands
/// in a column of its own, left of the rest.
pub fn columns(sizes: &[[f32; 2]], wires: &[(usize, usize)]) -> Vec<[f32; 2]> {
    let mut rank = vec![0; sizes.len()];
    // A graph has no loops, and one that had would stop here all the same.
    for _ in 0..sizes.len() {
        let mut moved = false;
        for &(from, to) in wires {
            if rank[from] <= rank[to] && from != to {
                rank[from] = rank[to] + 1;
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
    let wired = |i: usize| wires.iter().any(|w| w.0 == i || w.1 == i);
    if !wires.is_empty() {
        let last = rank.iter().copied().max().unwrap_or(0) + 1;
        for (i, r) in rank.iter_mut().enumerate() {
            if !wired(i) {
                *r = last;
            }
        }
    }

    let mut out = vec![[0.0; 2]; sizes.len()];
    for column in 0..=rank.iter().copied().max().unwrap_or(0) {
        // Each node wants to be level with what it feeds.
        let wants = |i: usize, out: &[[f32; 2]]| {
            let fed: Vec<f32> = wires
                .iter()
                .filter(|w| w.0 == i && rank[w.1] < column)
                .map(|w| out[w.1][1] + sizes[w.1][1] / 2.0)
                .collect();
            (!fed.is_empty()).then(|| fed.iter().sum::<f32>() / fed.len() as f32)
        };
        let mut nodes: Vec<(f32, usize)> = (0..sizes.len())
            .filter(|i| rank[*i] == column)
            .map(|i| (wants(i, &out).unwrap_or(0.0), i))
            .collect();
        nodes.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let high: f32 = nodes.iter().map(|n| sizes[n.1][1] + GAP[1]).sum::<f32>() - GAP[1];
        let middle = nodes.iter().map(|n| n.0).sum::<f32>() / nodes.len().max(1) as f32;
        let mut y = middle - high / 2.0;
        for (_, i) in nodes {
            out[i] = [-(column as f32) * (WIDTH + GAP[0]), y];
            y += sizes[i][1] + GAP[1];
        }
    }
    out
}
