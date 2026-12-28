//! The structures and buildings of one half of a level on the other
//! (docs/apps/studio/ground.md, "Mirror"). Half a turn stands any of them. A
//! mirror only stands one that is the same on both sides, which is then that
//! structure turned: no build cuts a structure's mirror image.

use std::collections::BTreeSet;

use scenario_edit::Across;
use scenario_edit::halves::Side;

use super::*;
use crate::app::terrain::{Count, Went, stood, turned};

/// How far a corner may be from another's place across the middle.
const NEAR: f32 = 0.1;

/// Its outline from above.
fn footprint(b: &Bounds, stand: &Stand) -> [[f32; 2]; 4] {
    let corners = [[b.min[0], b.min[1]], [b.max[0], b.min[1]], [b.max[0], b.max[1]], [b.min[0], b.max[1]]];
    corners.map(|p| turned_by(p, stand))
}

fn turned_by([x, y]: [f32; 2], stand: &Stand) -> [f32; 2] {
    let (s, c) = stand.turn.to_radians().sin_cos();
    [stand.at[0] + x * c - y * s, stand.at[1] + x * s + y * c]
}

/// The axis across which `shape` is the same on both sides, and where its
/// middle is on that.
fn same_across(shape: &Shape) -> Option<(usize, f32)> {
    let cell = |p: Vec3| p.map(|v| (v / NEAR).floor() as i32);
    let mut at: BTreeMap<[i32; 3], Vec<Vec3>> = BTreeMap::new();
    let mut seen = BTreeSet::new();
    for p in shape.faces.iter().flatten().filter(|p| seen.insert(p.map(f32::to_bits))) {
        at.entry(cell(*p)).or_default().push(*p);
    }
    let there = |p: Vec3| {
        let c = cell(p);
        let near = |q: &Vec3| (0..3).all(|k| (p[k] - q[k]).abs() <= NEAR);
        (0..27).any(|n| at.get(&[c[0] + n % 3 - 1, c[1] + n / 3 % 3 - 1, c[2] + n / 9 - 1]).is_some_and(|all| all.iter().any(near)))
    };
    [1, 0].into_iter().find_map(|axis| {
        let middle = (shape.bounds.min[axis] + shape.bounds.max[axis]) / 2.0;
        let across = |mut p: Vec3| {
            p[axis] = 2.0 * middle - p[axis];
            p
        };
        (!at.is_empty() && at.values().flatten().all(|p| there(across(*p)))).then_some((axis, middle))
    })
}

/// Where a structure of this `shape` that stands so is on the other half;
/// `None` for one that would have to be its own mirror image.
fn across_line(shape: &Shape, stand: &Stand, across: &Across<'_>) -> Option<Stand> {
    let there = stood(across, stand.at);
    let turn = turned(across, stand.turn);
    if across.plane.turned() {
        return Some(Stand { at: there, turn });
    }
    let (axis, middle) = same_across(shape)?;
    let turn = if axis == 1 { turn } else { whole_turn(turn + 180.0) };
    let mut off = [0.0; 2];
    off[axis] = -2.0 * middle;
    let [x, y] = turned_by(off, &Stand { at: there, turn }).map(|v| (v * FINE).round() / FINE + 0.0);
    Some(Stand { at: [x, y, there[2]], turn })
}

/// What a mirror does to what stands in a level.
#[derive(Debug, Default)]
struct Moves {
    gone: Vec<u32>,
    /// Which one stands again, and where.
    add: Vec<(u32, Stand)>,
    /// Those of the kept half.
    copied: usize,
    /// Those of the other.
    taken: usize,
    stays: Vec<String>,
}

fn plan(standing: &Standing, across: &Across<'_>) -> Moves {
    let mut out = Moves::default();
    let mut copies = Vec::new();
    for p in &standing.now.placed {
        let name = standing.name(p);
        let Some(shape) = standing.shape(&p.key) else {
            out.stays.push(format!("{name} stays alone: its shape is not read"));
            continue;
        };
        match across.covers(&footprint(&shape.bounds, &p.stand())) {
            Side::Stays => {}
            Side::Gone => out.gone.push(p.id),
            Side::Copied => match across_line(shape, &p.stand(), across) {
                Some(stand) => copies.push((p.id, &p.key, stand)),
                None => out.stays.push(format!("{name} is not the same on both sides, so a mirror leaves it out: Turned half round takes it along")),
            },
        }
    }
    (out.copied, out.taken) = (copies.len(), out.gone.len());
    for (id, key, stand) in copies {
        // One that stands there already is that.
        let same = |q: &Placed| {
            let round = (q.turn - stand.turn).rem_euclid(360.0);
            q.key == *key && (0..3).all(|k| (q.at[k] - stand.at[k]).abs() < 0.01) && round.min(360.0 - round) < 0.01
        };
        let there = out.gone.iter().position(|g| standing.now.get(*g).is_some_and(same));
        match there {
            Some(at) => {
                out.gone.swap_remove(at);
            }
            None => out.add.push((id, stand)),
        }
    }
    out
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Where the things are that the structures of the map brought into it.
    pub(in crate::app) fn structures_brought(&self) -> impl Iterator<Item = Vec3> {
        self.standing.built.placed.iter().flat_map(|p| p.things.iter().map(|t| t.at))
    }

    /// Stands what is on the kept half of a mirrored ground on the other. The
    /// number of its step.
    pub(in crate::app) fn structures_over(&mut self, across: &Across<'_>, first: u64, went: &mut Went) -> Option<u64> {
        self.follow_structures();
        if self.standing.package.is_none() || self.forge_mode_on() || self.standing.now.placed.is_empty() {
            return None;
        }
        let moves = plan(&self.standing, across);
        went.stays.extend(moves.stays);
        let before = self.structures_newest();
        if !moves.gone.is_empty() || !moves.add.is_empty() {
            let made = self.change_structures("mirror the buildings".into(), |all| {
                let of = all.clone();
                for (id, stand) in moves.add {
                    all.add_as(&of, id, stand)?;
                }
                for id in moves.gone {
                    all.remove(id).ok_or_else(|| gone(id))?;
                }
                Ok(())
            });
            if let Err(why) = made {
                went.stays.push(format!("the buildings stay as they were: {why}"));
                return None;
            }
        }
        went.buildings += Count { copied: moves.copied, taken: moves.taken };
        self.along_step(before, self.structures_newest(), first)
    }
}

#[cfg(test)]
mod tests {
    use scenario_edit::halves::HalfPlane;

    use super::*;

    fn level(_: [f32; 2]) -> Option<f32> {
        Some(0.0)
    }

    /// Keeps what is east of x = 0.
    fn east(turned: bool) -> Across<'static> {
        Across { plane: HalfPlane::new([[0.0, 20.0], [0.0, -20.0]], turned).unwrap(), ground: &level }
    }

    fn shape(corners: &[Vec3]) -> Shape {
        let mut bounds = Bounds::EMPTY;
        for p in corners {
            for k in 0..3 {
                bounds.min[k] = bounds.min[k].min(p[k]);
                bounds.max[k] = bounds.max[k].max(p[k]);
            }
        }
        let faces = corners.chunks(3).map(|c| [c[0], c[1], c[2]]).collect();
        Shape { bounds, faces: Arc::new(faces), large: Vec::new(), edges: Vec::new() }
    }

    /// Where the corners are of what stands so, in order.
    fn corners(shape: &Shape, stand: &Stand) -> Vec<[i32; 3]> {
        let whole = |v: f32| (v * 100.0).round() as i32;
        let mut all: Vec<[i32; 3]> = shape.faces.iter().flatten().map(|p| {
            let [x, y] = turned_by([p[0], p[1]], stand);
            [whole(x), whole(y), whole(p[2] + stand.at[2])]
        }).collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    fn mirrored(all: Vec<[i32; 3]>) -> Vec<[i32; 3]> {
        let mut all: Vec<[i32; 3]> = all.into_iter().map(|[x, y, z]| [-x, y, z]).collect();
        all.sort_unstable();
        all
    }

    #[test]
    fn what_is_the_same_on_both_sides_stands_as_the_mirror_shows_it() {
        // An arrow head, off the middle of its own space: the same across y,
        // and with its sides changed over the same across x.
        let along = [[1.0, 0.0, 0.0], [5.0, 2.0, 0.0], [1.0, 4.0, 3.0]];
        let up = along.map(|[x, y, z]| [y, x, z]);
        let tip = |k: usize| move |p: Vec3| { let mut p = p; p[k] = 2.0 * 2.0 - p[k]; p };
        for (corners_of, axis) in [(along, 1), (up, 0)] {
            let both: Vec<Vec3> = corners_of.into_iter().chain(corners_of.map(tip(axis))).collect();
            let shape = shape(&both);
            assert_eq!(same_across(&shape).map(|(a, _)| a), Some(axis));
            for turn in [0.0, 90.0, 37.0] {
                let stand = Stand { at: [12.0, 3.0, 0.5], turn };
                let there = across_line(&shape, &stand, &east(false)).unwrap();
                let (want, have) = (mirrored(corners(&shape, &stand)), corners(&shape, &there));
                assert_eq!(want.len(), have.len());
                assert!(want.iter().zip(&have).all(|(a, b)| (0..3).all(|k| (a[k] - b[k]).abs() <= 1)), "{turn}: {want:?} {have:?}");
            }
        }
    }

    #[test]
    fn a_one_sided_one_is_only_turned_half_round() {
        let shape = shape(&[[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [4.0, 1.0, 2.0]]);
        let stand = Stand { at: [12.0, 3.0, 0.5], turn: 30.0 };
        assert!(across_line(&shape, &stand, &east(false)).is_none());
        let there = across_line(&shape, &stand, &east(true)).unwrap();
        assert_eq!((there.at, there.turn), ([-12.0, -3.0, 0.5], 210.0));
    }
}
