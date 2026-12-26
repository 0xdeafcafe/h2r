//! What the maker goes by when it lays a module: which way it looks, how
//! wide and high it is, what of a sheet it closes, how it climbs
//! (docs/apps/studio/building-tool.md, "Filling").

use std::collections::BTreeMap;

use crate::cells::Cells;
use crate::geom::{QUARTERS, Transform, Vec2, Vec3, add, cross, dot, length, scale, sub};
use crate::modules::{Across, Join, Module};
use crate::need::{Need, Stood};
use crate::pieces::{Library, Light};
use crate::role::Role;

/// Two depths this near are one plane.
const PLANE: f32 = 0.05;
/// A side with this much of the other's area may be the front as well.
const FACED: f32 = 0.5;

/// A module looked at from one of its sides, as a wall.
#[derive(Clone, Debug)]
pub(crate) struct Form {
    /// Into [`Library::modules`].
    pub module: usize,
    /// The way this side looks, in the module's space: one of its axes.
    pub looks: Vec2,
    /// The least and most of it to its right, seen from behind.
    pub reach: [f32; 2],
    pub height: f32,
    /// Where the plane most of this side lies in is, along `looks`, and
    /// where its rearmost point is.
    pub front: f32,
    pub rear: f32,
    /// How much of its width times its height it closes, from 0 to 1.
    pub fill: f32,
    /// Whether the other side is as much of a wall.
    pub both: bool,
}

/// A module as a stretch of floor or ceiling.
#[derive(Clone, Debug)]
pub(crate) struct Flat {
    pub module: usize,
    /// Its bounds from above.
    pub low: Vec2,
    pub high: Vec2,
    /// The height most of it lies at.
    pub level: f32,
    pub fill: f32,
}

/// A module as a way up.
#[derive(Clone, Debug)]
pub(crate) struct Flight {
    pub module: usize,
    /// The way it climbs, one of the module's axes.
    pub toward: Vec2,
    /// The middle of its foot, and how far away its head is.
    pub foot: Vec2,
    pub run: f32,
    pub rise: f32,
}

/// Everything a library has to build with, one of each kind: the one that
/// met the most modules, since those joins say what goes beside it.
pub(crate) struct Forms {
    /// Walls, and whatever else is upright.
    pub walls: Vec<Form>,
    pub doors: Vec<Form>,
    pub floors: Vec<Flat>,
    pub ceilings: Vec<Flat>,
    pub flights: Vec<Flight>,
    /// What stands in for each kind that may be a wall or a doorway.
    pub upright: Vec<usize>,
    /// By module: the share of its area that is mossy or dirty, and that is
    /// in broken pieces.
    pub worn: Vec<f32>,
    pub broken: Vec<f32>,
}

const WORN: &[&str] = &[
    "moss",
    "dirt",
    "worn",
    "grime",
    "weather",
    "overgrown",
    "old_",
];

/// The way to the right along a wall that looks `looks`, seen from behind
/// it: the way a room's outline runs past it.
pub(crate) fn right([x, y]: Vec2) -> Vec2 {
    [y, -x]
}

pub(crate) fn dot2(a: Vec2, b: Vec2) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

/// Its triangles, counter-clockwise from the side each shows.
pub(crate) fn faces(m: &Module, at: &Transform) -> Vec<Stood> {
    m.faces
        .iter()
        .map(|f| {
            let [a, b, c] = f.corners.map(|c| at.point(c.position));
            if at.mirror { [a, c, b] } else { [a, b, c] }
        })
        .collect()
}

/// A triangle's area and the way it looks.
fn shows(f: &Stood) -> (f32, Vec3) {
    let n = cross(sub(f[1], f[0]), sub(f[2], f[0]));
    let twice = length(n).max(1e-9);
    (0.5 * twice, scale(n, 1.0 / twice))
}

fn middle(f: &Stood) -> Vec3 {
    scale(add(f[0], add(f[1], f[2])), 1.0 / 3.0)
}

/// Where most area lies, of depths with an area each.
fn plane(depths: &[(f32, f32)]) -> f32 {
    let mut bins: BTreeMap<i32, [f32; 2]> = BTreeMap::new();
    for &(at, area) in depths {
        let bin = bins.entry((at / PLANE).round() as i32).or_default();
        bin[0] += area;
        bin[1] += area * at;
    }
    bins.into_values()
        .reduce(|a, b| if b[0] > a[0] { b } else { a })
        .map_or(0.0, |[area, sum]| sum / area)
}

fn span(points: impl Iterator<Item = f32>) -> [f32; 2] {
    points.fold([f32::INFINITY, f32::NEG_INFINITY], |[a, b], x| {
        [a.min(x), b.max(x)]
    })
}

/// The sides a module may be a wall from, the one with the most area
/// first; of a doorway, only those the way through goes through.
fn sides(index: usize, m: &Module) -> Vec<Form> {
    let faces = faces(m, &Transform::default());
    let height = m.size()[2];
    let mut found: Vec<(f32, Form)> = Vec::new();
    let leads = |q: &Vec2| m.door.is_none_or(|d| dot2(xy(d.through), *q).abs() > 0.9);
    for looks in QUARTERS.into_iter().filter(leads) {
        let way = right(looks);
        let front: Vec<&Stood> = faces
            .iter()
            .filter(|f| dot2(xy(shows(f).1), looks) > 0.7)
            .collect();
        let area: f32 = front.iter().map(|f| shows(f).0).sum();
        if area < 0.5 {
            continue;
        }
        let depths: Vec<(f32, f32)> = front
            .iter()
            .map(|f| (dot2(xy(middle(f)), looks), shows(f).0))
            .collect();
        let corners = || faces.iter().flatten();
        let reach = span(corners().map(|p| dot2(xy(*p), way)));
        let size = [reach[1] - reach[0], height];
        let mut cells = Cells::new(size);
        for f in &front {
            cells.draw(f.map(|p| [dot2(xy(p), way) - reach[0], p[2]]));
        }
        let whole = (cells.size[0] * cells.size[1]).max(1);
        found.push((
            area,
            Form {
                module: index,
                looks,
                reach,
                height,
                front: plane(&depths),
                rear: span(corners().map(|p| dot2(xy(*p), looks)))[0],
                fill: cells.count() as f32 / whole as f32,
                both: false,
            },
        ));
    }
    let most = found.iter().map(|f| f.0).fold(0.0, f32::max);
    found.retain(|f| f.0 >= FACED * most);
    let backed = |looks: Vec2| found.iter().any(|(_, f)| dot2(f.looks, looks) < -0.5);
    let both: Vec<bool> = found.iter().map(|(_, f)| backed(f.looks)).collect();
    for ((_, form), both) in found.iter_mut().zip(both) {
        form.both = both;
    }
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    found.into_iter().map(|f| f.1).collect()
}

pub(crate) fn xy(p: Vec3) -> Vec2 {
    [p[0], p[1]]
}

/// A module as floor (`up` is 1) or ceiling (-1), when enough of it is.
fn flat(index: usize, m: &Module, up: f32) -> Option<Flat> {
    let faces = faces(m, &Transform::default());
    let level: Vec<&Stood> = faces.iter().filter(|f| up * shows(f).1[2] > 0.9).collect();
    let area: f32 = level.iter().map(|f| shows(f).0).sum();
    if area < 0.5 || area < 0.2 * m.area {
        return None;
    }
    let depths: Vec<(f32, f32)> = level.iter().map(|f| (middle(f)[2], shows(f).0)).collect();
    let (low, high) = (xy(m.bounds[0]), xy(m.bounds[1]));
    let mut cells = Cells::new([high[0] - low[0], high[1] - low[1]]);
    for f in &level {
        cells.draw(f.map(|p| [p[0] - low[0], p[1] - low[1]]));
    }
    let whole = (cells.size[0] * cells.size[1]).max(1);
    Some(Flat {
        module: index,
        low,
        high,
        level: plane(&depths),
        fill: cells.count() as f32 / whole as f32,
    })
}

/// What a foot may stand on.
pub(crate) fn treads(faces: &[Stood]) -> impl Iterator<Item = &Stood> {
    faces.iter().filter(|f| shows(f).1[2] > 0.5)
}

/// A module as a flight, when its treads rise one way.
pub(crate) fn flight(index: usize, m: &Module) -> Option<Flight> {
    let faces = faces(m, &Transform::default());
    let treads: Vec<&Stood> = treads(&faces).collect();
    let area: f32 = treads.iter().map(|f| shows(f).0).sum();
    if area < 0.5 {
        return None;
    }
    let mean = treads.iter().fold([0.0; 3], |sum, f| {
        add(sum, scale(middle(f), shows(f).0 / area))
    });
    // Which way height goes with place.
    let climbs = treads.iter().fold([0.0; 2], |sum, f| {
        let (d, a) = (sub(middle(f), mean), shows(f).0);
        [sum[0] + a * d[0] * d[2], sum[1] + a * d[1] * d[2]]
    });
    let whole = dot2(climbs, climbs).sqrt();
    let toward = QUARTERS
        .into_iter()
        .find(|q| whole > 1e-3 && dot2(*q, climbs) > 0.95 * whole)?;
    let corners = || treads.iter().flat_map(|f| f.iter());
    let [from, to] = span(corners().map(|p| dot2(xy(*p), toward)));
    let side = right(toward);
    let [near, far] = span(corners().map(|p| dot2(xy(*p), side)));
    let across = 0.5 * (near + far);
    Some(Flight {
        module: index,
        toward,
        foot: [0, 1].map(|k| toward[k] * from + side[k] * across),
        run: to - from,
        rise: span(corners().map(|p| p[2]))[1],
    })
}

impl Forms {
    pub fn new(library: &Library) -> Forms {
        let mut out = Forms {
            walls: Vec::new(),
            doors: Vec::new(),
            floors: Vec::new(),
            ceilings: Vec::new(),
            flights: Vec::new(),
            upright: Vec::new(),
            worn: Vec::new(),
            broken: Vec::new(),
        };
        for m in &library.modules {
            let whole = m.area.max(1e-6);
            let (mut worn, mut broken) = (0.0, 0.0);
            for s in &m.surfaces {
                let role = s.piece.as_ref().and_then(|id| library.get(id));
                let is_broken = role.is_some_and(|p| p.role == Role::Broken);
                for f in &m.faces[s.faces.clone()] {
                    let [a, b, c] = f.corners.map(|c| c.position);
                    let (area, _) = shows(&[a, b, c]);
                    let name = m.materials[usize::from(f.material)].name.to_lowercase();
                    if WORN.iter().any(|w| name.contains(w)) {
                        worn += area / whole;
                    }
                    if is_broken {
                        broken += area / whole;
                    }
                }
            }
            out.worn.push(worn);
            out.broken.push(broken);
        }
        let met = |m: &Module| {
            let known = |j: &&Join| matches!(j.across, Across::Module { .. });
            m.joins.iter().filter(known).count()
        };
        let mut best: Vec<usize> = library.kinds.iter().map(|k| k.first).collect();
        for (i, m) in library.modules.iter().enumerate() {
            if met(m) > met(&library.modules[best[m.kind]]) {
                best[m.kind] = i;
            }
        }
        for i in best {
            let m = &library.modules[i];
            if m.light == Light::Panel {
                continue;
            }
            if matches!(m.role, Role::Wall | Role::Buttress | Role::Doorway) {
                out.upright.push(i);
            }
            match m.role {
                Role::Wall | Role::Buttress => out.walls.extend(sides(i, m)),
                Role::Doorway if m.door.is_some() => out.doors.extend(sides(i, m)),
                Role::Stairs => out.flights.extend(flight(i, m)),
                Role::Floor | Role::Roof | Role::Bridge => {
                    out.floors.extend(flat(i, m, 1.0));
                    out.ceilings.extend(flat(i, m, -1.0));
                }
                _ => {}
            }
        }
        out
    }
}

/// The turn that takes `from` to `to`, both one long.
pub(crate) fn turned(from: Vec2, to: Vec2) -> Vec2 {
    [dot2(to, from), to[1] * from[0] - to[0] * from[1]]
}

impl Form {
    pub fn width(&self) -> f32 {
        self.reach[1] - self.reach[0]
    }

    /// Where it stands with its front in the plane `off` in front of
    /// `need`'s, from `start` along and `base` up.
    pub fn lay(&self, need: &Need, mirror: bool, start: f32, base: f32, off: f32) -> Transform {
        let looks = self.shown(mirror);
        let way = right(looks);
        let left = self.span(mirror)[0];
        let mut at = Transform {
            mirror,
            turn: turned(looks, xy(need.out)),
            offset: [0.0; 3],
        };
        // The point of the module, mirrored and not turned yet, that goes
        // where the stretch starts.
        let from = [0, 1].map(|k| way[k] * left + looks[k] * self.front);
        let turn = Transform {
            mirror: false,
            ..at
        };
        let to = need.point([start, base, off]);
        at.offset = sub(to, turn.vector([from[0], from[1], 0.0]));
        at
    }

    /// The way it looks when it may be mirrored.
    fn shown(&self, mirror: bool) -> Vec2 {
        let [x, y] = self.looks;
        [if mirror { -x } else { x }, y]
    }

    fn span(&self, mirror: bool) -> [f32; 2] {
        let [low, high] = self.reach;
        if mirror { [-high, -low] } else { [low, high] }
    }

    /// How far along from its start a point of the module is.
    pub fn along(&self, mirror: bool, p: Vec3) -> f32 {
        let place = dot2(xy(p), right(self.looks));
        let [low, _] = self.span(mirror);
        if mirror { -place - low } else { place - low }
    }

    /// Where it is on `need` when it stands `at`: from and to along, its
    /// base, and how far out its front is. `None` when it looks another
    /// way.
    pub fn on(&self, need: &Need, at: &Transform) -> Option<[f32; 4]> {
        let looks = at.vector([self.looks[0], self.looks[1], 0.0]);
        if dot(looks, need.out) < 0.999 {
            return None;
        }
        let way = right(self.shown(at.mirror));
        let look = self.shown(at.mirror);
        let left = self.span(at.mirror)[0];
        let from = [0, 1].map(|k| way[k] * left + look[k] * self.front);
        let turn = Transform {
            mirror: false,
            ..*at
        };
        let [start, base, off] = need.place(turn.point([from[0], from[1], 0.0]));
        Some([start, start + self.width(), base, off])
    }
}

#[cfg(test)]
#[path = "form_tests.rs"]
mod tests;
