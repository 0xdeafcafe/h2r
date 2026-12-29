//! Whether a person can walk from one edge to the other.
//!
//! The connection is looked at from above as a grid. A cell has a place to
//! stand on every top that is not too steep and has room over it for a
//! player's height, a player's radius all round. A person goes from a place
//! to the next when it is no higher than a step.

use std::collections::{BTreeMap, VecDeque};

use mesh_edit::math::Vec3;

use crate::answer::{What, called};
use crate::build::{Meets, Piece};
use crate::frame::Frame;
use crate::solid::over;

/// A side of a cell: finer where there is less to look at.
const CELL: [f32; 2] = [0.1, 0.2];
/// About how many cells are looked at.
const CELLS: f32 = 40_000.0;

/// How large a player is.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Player {
    pub radius: f32,
    pub height: f32,
    /// The highest step walked up without a jump.
    pub step: f32,
    /// The cosine of the steepest floor walked on.
    pub steepest: f32,
}

impl Player {
    /// The multiplayer player: `height_standing` 0.7, radius 0.2 and 45
    /// degrees. The step is a guess: nobody has measured it.
    pub const USUAL: Player = Player { radius: 0.2, height: 0.7, step: 0.2, steepest: std::f32::consts::FRAC_1_SQRT_2 };
}

/// What of one piece is over a cell.
struct Span {
    low: f32,
    high: f32,
    /// Its top can be walked on.
    is_floor: bool,
    shape: usize,
    what: What,
}

struct Grid {
    from: [f32; 2],
    cell: f32,
    size: [usize; 2],
    spans: Vec<Vec<Span>>,
}

impl Grid {
    fn new(pieces: &[Piece], player: &Player) -> Grid {
        let floors = || pieces.iter().filter(|p| p.what.is_floor()).flat_map(|p| p.solid.corners());
        let least = |k: usize| floors().map(|p| p[k]).fold(f32::MAX, f32::min);
        let most = |k: usize| floors().map(|p| p[k]).fold(f32::MIN, f32::max);
        let from = [least(0), least(1)];
        let wide = [most(0) - from[0], most(1) - from[1]];
        let cell = (wide[0] * wide[1] / CELLS).sqrt().clamp(CELL[0], CELL[1]);
        let size = wide.map(|w| ((w / cell).ceil() as usize).max(1));
        let mut grid = Grid { from, cell, size, spans: Vec::new() };
        grid.spans.resize_with(size[0] * size[1], Vec::new);
        for piece in pieces {
            let planes = piece.solid.planes();
            let edge = |k: usize| {
                let all = piece.solid.corners().map(|p| p[k]);
                let (low, high) = all.fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(v), h.max(v)));
                let at = |v: f32| ((v - from[k]) / cell).floor().max(0.0) as usize;
                at(low)..(at(high) + 1).min(size[k])
            };
            for i in edge(0) {
                for j in edge(1) {
                    let [x, y] = grid.middle(i, j);
                    let Some(([low, high], top)) = over(&planes, x, y) else { continue };
                    let is_floor = top[2] >= player.steepest;
                    let span = Span { low, high, is_floor, shape: piece.shape, what: piece.what };
                    grid.spans[i * size[1] + j].push(span);
                }
            }
        }
        grid
    }

    fn middle(&self, i: usize, j: usize) -> [f32; 2] {
        [self.from[0] + (i as f32 + 0.5) * self.cell, self.from[1] + (j as f32 + 0.5) * self.cell]
    }

    fn at(&self, i: usize, j: usize) -> &[Span] {
        &self.spans[i * self.size[1] + j]
    }

    /// The cell `by` from another, if there is one.
    fn beside(&self, [i, j]: [usize; 2], by: [i32; 2]) -> Option<[usize; 2]> {
        let to = [i.checked_add_signed(by[0] as isize)?, j.checked_add_signed(by[1] as isize)?];
        (to[0] < self.size[0] && to[1] < self.size[1]).then_some(to)
    }

    /// What a player that stands at `z` in a cell would be in.
    fn blocks(&self, cell: [usize; 2], z: f32, player: &Player) -> Option<(usize, What)> {
        // A cell's middle is up to half a cell off: a gap as wide as a
        // player is wide enough.
        let round = (player.radius - 0.5 * self.cell).max(0.0);
        let far = (round / self.cell).floor() as i32;
        for a in -far..=far {
            for b in -far..=far {
                let away = (a as f32).hypot(b as f32) * self.cell;
                if away > round {
                    continue;
                }
                let Some([i, j]) = self.beside(cell, [a, b]) else { continue };
                // A floor that climbs is higher beside a player's feet.
                let feet = z + player.step + away;
                let is_in = |s: &&Span| s.low < z + player.height && s.high > feet;
                if let Some(s) = self.at(i, j).iter().find(is_in) {
                    return Some((s.shape, s.what));
                }
            }
        }
        None
    }
}

/// A side's name for a person, and what is left at its edge.
pub(crate) struct Side<'a> {
    pub name: &'a str,
    pub meets: Meets,
}

/// Why a person cannot walk across `pieces`, if they cannot. A gap at an end
/// is not one: it is said beside the connection.
pub(crate) fn problem(pieces: &[Piece], frame: &Frame, sides: [Side<'_>; 2], player: &Player) -> Option<String> {
    let [from, to] = &sides;
    if !pieces.iter().any(|p| p.what.is_floor()) {
        return Some(format!("There is no floor to walk on from {} to {}", from.name, to.name));
    }
    for side in &sides {
        if side.meets.step.abs() > player.step + 0.05 {
            let way = if side.meets.step > 0.0 { "above" } else { "below" };
            return Some(format!("The floor is {:.1} {way} the edge of {}", side.meets.step.abs(), side.name));
        }
    }
    for p in pieces.iter().filter(|p| p.what.is_floor()) {
        let up = p.solid.planes().iter().map(|(n, _)| n[2]).fold(-1.0, f32::max);
        if up < player.steepest {
            let most = player.steepest.acos().to_degrees();
            return Some(format!(
                "{} climbs at {:.0} degrees, and {most:.0} is the most a person walks",
                called(p.shape, p.what), up.acos().to_degrees()
            ));
        }
    }
    let grid = Grid::new(pieces, player);
    let mut blocked: BTreeMap<[usize; 2], (usize, What)> = BTreeMap::new();
    let mut stands: Vec<Vec<f32>> = Vec::with_capacity(grid.spans.len());
    for i in 0..grid.size[0] {
        for j in 0..grid.size[1] {
            let tops = grid.at(i, j).iter().filter(|s| s.is_floor);
            let free = tops.filter_map(|s| match grid.blocks([i, j], s.high, player) {
                None => Some(s.high),
                // One floor over another that is not walked on itself.
                Some(by) => {
                    if s.what.is_floor() {
                        blocked.insert([i, j], by);
                    }
                    None
                }
            });
            stands.push(free.collect());
        }
    }
    let place = |i: usize, j: usize, z: f32| -> Vec3 {
        let [x, y] = grid.middle(i, j);
        [x, y, z]
    };
    let left = |side: usize, p: Vec3| {
        let (way, at) = frame.plane(side);
        p[0] * way[0] + p[1] * way[1] - at - sides[side].meets.short
    };
    let near = 2.0 * player.radius;
    let is_level = |side: usize, z: f32| {
        (z - frame.ends[side].z - sides[side].meets.step).abs() <= player.step + near
    };
    let index = |i: usize, j: usize| i * grid.size[1] + j;
    let mut seen: Vec<Vec<bool>> = stands.iter().map(|s| vec![false; s.len()]).collect();
    let mut next = VecDeque::new();
    for i in 0..grid.size[0] {
        for j in 0..grid.size[1] {
            for (n, z) in stands[index(i, j)].iter().enumerate() {
                if left(0, place(i, j, *z)) <= near && is_level(0, *z) {
                    seen[index(i, j)][n] = true;
                    next.push_back((i, j, n));
                }
            }
        }
    }
    // Two cells on is over a crack no wider than a cell.
    let ways = [[1, 0], [-1, 0], [0, 1], [0, -1], [2, 0], [-2, 0], [0, 2], [0, -2]];
    let mut farthest: Option<usize> = None;
    while let Some((i, j, n)) = next.pop_front() {
        let z = stands[index(i, j)][n];
        if left(1, place(i, j, z)) <= near && is_level(1, z) {
            return None;
        }
        farthest = Some(farthest.map_or(i, |f| f.max(i)));
        for by in ways {
            let Some([a, b]) = grid.beside([i, j], by) else { continue };
            let climbs = player.step + grid.cell * (by[0] + by[1]).abs() as f32;
            for (m, high) in stands[index(a, b)].iter().enumerate() {
                if !seen[index(a, b)][m] && (high - z).abs() <= climbs {
                    seen[index(a, b)][m] = true;
                    next.push_back((a, b, m));
                }
            }
        }
    }
    let Some(farthest) = farthest else {
        let there = (0..grid.size[0]).take_while(|i| *i as f32 * grid.cell <= 1.0);
        let what = there.flat_map(|i| (0..grid.size[1]).map(move |j| [i, j])).find_map(|at| blocked.get(&at));
        return Some(match what {
            Some((shape, what)) => format!("{} blocks the way in from {}", called(*shape, *what), from.name),
            None => format!("There is nowhere to stand at the edge of {}", from.name),
        });
    };
    let at = grid.middle(farthest, 0)[0].max(0.0);
    let reach = (0.5 / grid.cell).ceil() as usize;
    // What is right ahead of where a person got, not the walls beside.
    let mut most: BTreeMap<usize, (usize, What)> = BTreeMap::new();
    for j in (0..grid.size[1]).filter(|j| seen[index(farthest, *j)].contains(&true)) {
        let ahead = (farthest + 1..=farthest + reach).find_map(|i| blocked.get(&[i, j]));
        if let Some((shape, what)) = ahead {
            most.entry(*shape).or_insert((0, *what)).0 += 1;
        }
    }
    let why = match most.into_iter().max_by_key(|(_, (n, _))| *n) {
        Some((shape, (_, what))) => format!("{} is in the way", called(shape, what)),
        None => "the floor stops or steps too high there".to_owned(),
    };
    Some(format!("A person gets {at:.1} of the {:.1} across: {}", frame.length, why.replacen("Shape", "shape", 1)))
}
