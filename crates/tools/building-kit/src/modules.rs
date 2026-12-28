//! Modules (docs/tools/building-kit/building-pieces.md, "Modules"): what a building
//! is made of. A module is one or more of the level's surfaces, the ones a
//! builder would call one thing: a stretch of wall with its trim and its
//! back, a doorway, a flight of stairs.
//!
//! Where a module met another, every edge between the two is one
//! [`Join`]: a wall's end is the whole section through it, not a line.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::cut::{Cut, Sets, Settings, Soup};
use crate::geom::{self, QUARTERS, Transform, Vec2, Vec3, add, cross, length, scale, sub};
use crate::group::{self, Away, Group, Grouping, Solid};
use crate::pieces::{self, Light, PieceFace, PieceId};
use crate::profile::{Door, Doorways};
use crate::role::Role;
use crate::structure::{Corner, Material, MaterialKind, Part, Structure};
use crate::style::Style;

/// A module's name, made as a [`PieceId`] is.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ModuleId(pub String);

impl fmt::Display for ModuleId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A surface in a module, or the part of it that is.
#[derive(Clone, Debug, PartialEq)]
pub struct Surface {
    /// `None` for a patch too small to be a piece.
    pub piece: Option<PieceId>,
    /// Into [`Module::faces`].
    pub faces: Range<usize>,
}

/// One edge of a face where the module stops.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Segment {
    /// With the face on the left, seen from the side it shows.
    pub ends: [Vec3; 2],
    pub uvs: [Vec2; 2],
    /// The face's normal.
    pub normal: Vec3,
    /// The normal of the face that met it in the level.
    pub met: Option<Vec3>,
    /// Into the module's materials.
    pub material: u16,
}

impl Segment {
    /// The way out of the face over the edge.
    pub fn facing(&self) -> Vec3 {
        geom::normalize(cross(sub(self.ends[1], self.ends[0]), self.normal))
    }
}

/// What a join met in the level.
#[derive(Clone, Debug, PartialEq)]
pub enum Across {
    /// A module, and where it stood in this one's space.
    Module { id: ModuleId, at: Transform },
    /// Rock and ground.
    Ground,
    /// Something left out: another builder's work, or a stray strip.
    LeftOut,
    /// Nothing.
    Open,
}

/// Every edge between a module and one other, in the module's space.
#[derive(Clone, Debug, PartialEq)]
pub struct Join {
    pub segments: Vec<Segment>,
    pub across: Across,
    pub length: f32,
    /// Of the length, how much runs level and how much climbs. No turn
    /// changes them.
    pub run: f32,
    pub rise: f32,
    /// The middle by length, and the two points farthest apart.
    pub middle: Vec3,
    pub far: [Vec3; 2],
}

impl Join {
    /// A join of these edges, measured.
    pub fn new(segments: Vec<Segment>, across: Across) -> Join {
        let (mut whole, mut run, mut rise, mut sum) = (0.0, 0.0, 0.0, [0.0; 3]);
        for s in &segments {
            let [a, b] = s.ends;
            let (d, l) = (sub(b, a), length(sub(b, a)));
            whole += l;
            run += (d[0] * d[0] + d[1] * d[1]).sqrt();
            rise += d[2].abs();
            sum = add(sum, scale(add(a, b), 0.5 * l));
        }
        let middle = scale(sum, 1.0 / whole.max(1e-6));
        let farthest = |from: Vec3| {
            segments.iter().flat_map(|s| s.ends).fold(from, |best, p| {
                if length(sub(p, from)) > length(sub(best, from)) + 1e-4 {
                    p
                } else {
                    best
                }
            })
        };
        let one = farthest(middle);
        Join {
            across,
            length: whole,
            run,
            rise,
            middle,
            far: [one, farthest(one)],
            segments,
        }
    }
}

/// The way through a doorway.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Passage {
    /// The middle of the sill, in the module's space.
    pub sill: Vec3,
    /// The way through, level and one long, either way; zero for a hatch.
    pub through: Vec3,
    pub size: Door,
}

/// What a building is made of. Its space is as a [`Piece`](crate::Piece)'s:
/// +z up, the origin under the middle of its bounds, its front square to an
/// axis.
#[derive(Clone, Debug, PartialEq)]
pub struct Module {
    pub id: ModuleId,
    pub level: String,
    pub bsp: u32,
    pub role: Role,
    pub solid: Solid,
    /// The surfaces it is made of, in the order of `faces`.
    pub surfaces: Vec<Surface>,
    pub faces: Vec<PieceFace>,
    /// The one with the most area first.
    pub materials: Vec<Material>,
    pub bounds: [Vec3; 2],
    pub area: f32,
    pub joins: Vec<Join>,
    /// The way through, for a doorway.
    pub door: Option<Passage>,
    pub light: Light,
    /// Faces of glowing strips, by their place in `faces`, with the material
    /// they are built in: the unlit one they touch most.
    pub unlit: BTreeMap<u32, u16>,
    /// Whether it may be mirrored: not with writing or symbols on it.
    pub mirrors: bool,
    /// Where it stood in the level.
    pub placed: Transform,
    /// How often the level has it: once, but for an object placed again.
    pub times: usize,
    /// Which of [`Library::kinds`](crate::Library::kinds) it is.
    pub kind: usize,
}

impl Module {
    /// Width, depth and height.
    pub fn size(&self) -> Vec3 {
        geom::extent(&self.bounds)
    }

    /// What a face is built in: its own material, or for a glowing strip
    /// the unlit one beside it, unless a person turned the strips on.
    pub fn material(&self, face: usize, lit: bool) -> &Material {
        let own = self.faces[face].material;
        let unlit = self.unlit.get(&(face as u32)).filter(|_| !lit);
        &self.materials[usize::from(*unlit.unwrap_or(&own))]
    }
}

/// Modules with the same shape and materials, turned or mirrored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kind {
    /// The first of them in the library.
    pub first: usize,
    pub modules: usize,
    /// How often the levels have it, objects placed again included.
    pub times: usize,
}

/// An angle between two neighbours, less than a quarter turn, and how many
/// joins have it.
#[derive(Copy, Clone, Debug, PartialEq, Serialize)]
pub struct Turn {
    /// `[cos, sin]`.
    pub turn: [f32; 2],
    pub joins: usize,
}

/// Fewer joins than this do not make an angle one of the style's, and no
/// more angles than the second are tried.
const HABIT: usize = 3;
const MOST_TURNS: usize = 12;
/// Shorter joins are not measured.
const MIN_JOIN: f32 = 0.3;

/// Whether two turns are the same but for quarter turns, to a quarter of a
/// degree.
pub(crate) fn same_angle(a: [f32; 2], b: [f32; 2]) -> bool {
    let turned = QUARTERS.map(|[c, s]| [c * a[0] - s * a[1], s * a[0] + c * a[1]]);
    turned.iter().any(|t| t[0] * b[0] + t[1] * b[1] > 0.999_99)
}

/// The angles neighbours stand at, square first, then the most used.
pub(crate) fn turns(modules: &[Module]) -> Vec<Turn> {
    let mut all = vec![Turn {
        turn: [1.0, 0.0],
        joins: 0,
    }];
    let mut count = |d: [f32; 2]| {
        let turn = pieces::first_quarter(d);
        match all.iter_mut().find(|t| same_angle(t.turn, turn)) {
            Some(t) => t.joins += 1,
            None => all.push(Turn { turn, joins: 1 }),
        }
    };
    for m in modules {
        for j in &m.joins {
            let Across::Module { id, at } = &j.across else {
                continue;
            };
            // Each pair once, and seen from both sides.
            if m.id < *id {
                let [c, s] = at.turn;
                count([c, s]);
                if !same_angle([c, s], [c, -s]) {
                    count([c, -s]);
                }
            }
        }
    }
    let mut out = vec![all[0]];
    let mut rest: Vec<Turn> = all[1..]
        .iter()
        .copied()
        .filter(|t| t.joins >= HABIT)
        .collect();
    rest.sort_by(|a, b| b.joins.cmp(&a.joins).then(a.turn[0].total_cmp(&b.turn[0])));
    out.extend(rest.into_iter().take(MOST_TURNS - 1));
    out
}

/// What stays the same however a module is turned or mirrored.
struct Figure {
    area: f32,
    high: f32,
    /// Its share of area that looks up, less what looks down, and how high
    /// its corners are on average: a floor is no ceiling.
    up: f32,
    middle: f32,
    /// How far its corners are from its middle, on average, and squared.
    far: f32,
    far2: f32,
}

impl Figure {
    fn new(m: &Module) -> Figure {
        let corners = || m.faces.iter().flat_map(|f| f.corners).map(|c| c.position);
        let count = (3 * m.faces.len()) as f32;
        let middle = scale(corners().fold([0.0; 3], add), 1.0 / count);
        let far = |p: Vec3| length(sub(p, middle));
        let up = |f: &PieceFace| {
            let [a, b, c] = f.corners.map(|c| c.position);
            0.5 * cross(sub(b, a), sub(c, a))[2]
        };
        Figure {
            area: m.area,
            high: m.size()[2],
            up: m.faces.iter().map(up).sum::<f32>() / m.area.max(1e-6),
            middle: middle[2],
            far: corners().map(far).sum::<f32>() / count,
            far2: corners().map(|p| far(p) * far(p)).sum::<f32>() / count,
        }
    }

    fn is_like(&self, o: &Figure) -> bool {
        let near = |a: f32, b: f32| (a - b).abs() <= 0.02 + 0.005 * a.abs();
        near(self.area, o.area)
            && near(self.high, o.high)
            && near(self.up, o.up)
            && near(self.middle, o.middle)
            && near(self.far, o.far)
            && near(self.far2, o.far2)
    }
}

/// Sorts modules into kinds and tells each its own.
pub(crate) fn kinds(modules: &mut [Module]) -> Vec<Kind> {
    let mut out: Vec<Kind> = Vec::new();
    let mut known: BTreeMap<(usize, Vec<String>), Vec<(Figure, usize)>> = BTreeMap::new();
    for (i, m) in modules.iter_mut().enumerate() {
        let mut materials: Vec<String> = m.materials.iter().map(|m| m.name.clone()).collect();
        materials.sort();
        let figure = Figure::new(m);
        let near = known.entry((m.faces.len(), materials)).or_default();
        m.kind = match near.iter().find(|(f, _)| f.is_like(&figure)) {
            Some(&(_, kind)) => kind,
            None => {
                near.push((figure, out.len()));
                out.push(Kind {
                    first: i,
                    modules: 0,
                    times: 0,
                });
                out.len() - 1
            }
        };
        out[m.kind].modules += 1;
        out[m.kind].times += m.times;
    }
    out
}

/// What each join is with, before the modules have names.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum With {
    Module(u32),
    Ground,
    LeftOut,
    Open,
}

/// The modules of one structure.
pub(crate) fn read(
    structure: &Structure,
    style: &Style,
    soup: &Soup,
    cut: &Cut,
    ids: &[Option<PieceId>],
    doorways: &Doorways,
    s: &Settings,
) -> (Vec<Module>, Grouping) {
    let ours = |name: &str| style.has_material(name);
    let found = group::group(structure, soup, cut, doorways, &ours, s);

    let mut out: Vec<Module> = Vec::new();
    let mut with: Vec<Vec<With>> = Vec::new();
    let mut names: BTreeSet<ModuleId> = BTreeSet::new();
    for g in &found.groups {
        // Two objects in one place give one name twice: the later ones are
        // numbered.
        let (mut module, sides) = module(structure, soup, cut, ids, g, &found.owner, s);
        let (name, mut n) = (module.id.0.clone(), 1);
        while !names.insert(module.id.clone()) {
            n += 1;
            module.id = ModuleId(format!("{name}-{n}"));
        }
        if g.door {
            module.door = passage(soup, doorways, g, &module.placed);
        }
        out.push(module);
        with.push(sides);
    }
    let stood: Vec<(ModuleId, Transform)> = out.iter().map(|m| (m.id.clone(), m.placed)).collect();
    for (m, with) in out.iter_mut().zip(&with) {
        for (join, with) in m.joins.iter_mut().zip(with) {
            join.across = match *with {
                With::Module(o) => {
                    let (id, placed) = &stood[o as usize];
                    Across::Module {
                        id: id.clone(),
                        at: m.placed.seen(placed),
                    }
                }
                With::Ground => Across::Ground,
                With::LeftOut => Across::LeftOut,
                With::Open => Across::Open,
            };
        }
    }
    (out, found.tally)
}

fn module(
    structure: &Structure,
    soup: &Soup,
    cut: &Cut,
    ids: &[Option<PieceId>],
    g: &Group,
    owner: &[Result<u32, Away>],
    s: &Settings,
) -> (Module, Vec<With>) {
    let way = group::heading(soup, &g.tris, g.looks);
    let turn = pieces::first_quarter([way[0], way[1]]);
    let turned = pieces::bounds(soup, &g.tris, turn);
    let base = [
        0.5 * (turned[0][0] + turned[1][0]),
        0.5 * (turned[0][1] + turned[1][1]),
        turned[0][2],
    ];
    let mut placed = Transform {
        mirror: false,
        turn,
        offset: [0.0; 3],
    };
    placed.offset = placed.vector(base);
    let inside = |p: Vec3| sub(geom::unturn(turn, p), base);

    let mut areas: BTreeMap<u16, f32> = BTreeMap::new();
    for &t in &g.tris {
        let tri = &soup.tris[t as usize];
        *areas.entry(tri.material).or_insert(0.0) += tri.area;
    }
    let mut used: Vec<(u16, f32)> = areas.into_iter().collect();
    used.sort_by(|a, b| b.1.total_cmp(&a.1));
    let slot: BTreeMap<u16, u16> = used
        .iter()
        .enumerate()
        .map(|(i, u)| (u.0, i as u16))
        .collect();
    let materials: Vec<Material> = used
        .iter()
        .map(|u| structure.materials[usize::from(u.0)].clone())
        .collect();

    // A surface's faces together.
    let mut order = g.tris.clone();
    order.sort_by_key(|&t| (cut.owner[t as usize], t));
    let mut surfaces: Vec<Surface> = Vec::new();
    let mut from = 0;
    for run in order.chunk_by(|&a, &b| cut.owner[a as usize] == cut.owner[b as usize]) {
        surfaces.push(Surface {
            piece: ids[cut.owner[run[0] as usize] as usize].clone(),
            faces: from..from + run.len(),
        });
        from += run.len();
    }
    let faces = order
        .iter()
        .map(|&t| {
            let tri = &soup.tris[t as usize];
            let source = &structure.faces[tri.source as usize];
            PieceFace {
                corners: tri.order.map(|k| {
                    let c = source.corners[k];
                    Corner {
                        position: inside(c.position),
                        normal: geom::unturn(turn, c.normal),
                        uv: c.uv,
                    }
                }),
                material: slot[&tri.material],
                source: tri.source,
            }
        })
        .collect();

    let role = role(soup, cut, g, owner, geom::extent(&turned), s);
    let (light, dark) = lights(soup, cut, &order, &slot, role);
    let shown = |t: u32| {
        *dark
            .get(&t)
            .unwrap_or(&slot[&soup.tris[t as usize].material])
    };
    let (joins, with) = joins(soup, g, owner, &inside, turn, &shown);
    let unlit = (0u32..)
        .zip(&order)
        .filter_map(|(i, t)| dark.get(t).map(|&m| (i, m)))
        .collect();
    let part = soup.tris[g.tris[0] as usize].part;
    let times = match part {
        Part::Object(o) => structure.times.get(&o).map_or(1, |&n| n as usize),
        Part::Room(_) => 1,
    };
    let module = Module {
        id: ModuleId(pieces::name(structure, soup, &g.tris, "m")),
        level: structure.level.clone(),
        bsp: structure.bsp,
        role,
        solid: g.solid,
        surfaces,
        faces,
        mirrors: !materials.iter().any(|m| pieces::is_written(&m.name)),
        materials,
        bounds: [sub(turned[0], base), sub(turned[1], base)],
        area: used.iter().map(|u| u.1).sum(),
        joins,
        door: None,
        light,
        unlit,
        placed,
        times,
        kind: 0,
    };
    (module, with)
}

/// The doorway most of a module's faces go round.
fn passage(soup: &Soup, doorways: &Doorways, g: &Group, placed: &Transform) -> Option<Passage> {
    let mut found: BTreeMap<usize, f32> = BTreeMap::new();
    for e in g.tris.iter().flat_map(|&t| soup.tris[t as usize].edges) {
        let edge = &soup.edges[e as usize];
        if let Some(door) = doorways.of(edge.ends.map(|v| soup.positions[v as usize])) {
            *found.entry(door).or_insert(0.0) += edge.length;
        }
    }
    let (door, _) = found
        .into_iter()
        .reduce(|a, b| if b.1 > a.1 { b } else { a })?;
    let (sill, through, size) = doorways.measure(door);
    Some(Passage {
        sill: geom::unturn(placed.turn, sub(sill, placed.offset)),
        through: geom::unturn(placed.turn, through),
        size,
    })
}

/// What of a module glows, and per triangle of a strip the material to build
/// it in. A strip is trim: one wider than trim is a panel, and so is a lamp
/// too large to be a fitting or one that is the whole module.
fn lights(
    soup: &Soup,
    cut: &Cut,
    tris: &[u32],
    slot: &BTreeMap<u16, u16>,
    role: Role,
) -> (Light, BTreeMap<u32, u16>) {
    let glows = |t: u32| soup.tris[t as usize].kind == MaterialKind::Light;
    let at: BTreeMap<u32, u32> = tris.iter().copied().zip(0..).collect();
    let mut sets = Sets::new(tris.len());
    for (&t, &i) in at.iter().filter(|(t, _)| glows(**t)) {
        for &o in soup.tris[t as usize].edges.iter().flat_map(|&e| soup.on(e)) {
            if let Some(&j) = at.get(&o).filter(|_| glows(o)) {
                sets.join(i, j);
            }
        }
    }
    let mut patches: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for (&t, &i) in at.iter().filter(|(t, _)| glows(**t)) {
        patches.entry(sets.of(i)).or_default().push(t);
    }
    if patches.is_empty() {
        return (Light::None, BTreeMap::new());
    }
    let panel = (Light::Panel, BTreeMap::new());
    let area = |tris: &[u32]| {
        tris.iter()
            .map(|&t| soup.tris[t as usize].area)
            .sum::<f32>()
    };
    let lit: f32 = patches.values().map(|p| area(p)).sum();
    if role == Role::Lamp || lit >= 0.5 * area(tris) {
        return panel;
    }
    let most = |areas: BTreeMap<u16, f32>| {
        areas
            .into_iter()
            .reduce(|a, b| if b.1 > a.1 { b } else { a })
            .map(|(material, _)| material)
    };
    let mut areas: BTreeMap<u16, f32> = BTreeMap::new();
    for t in tris.iter().filter(|&&t| !glows(t)) {
        let tri = &soup.tris[*t as usize];
        *areas.entry(slot[&tri.material]).or_insert(0.0) += tri.area;
    }
    let widest = most(areas);
    let mut light = Light::Fixture;
    let mut dark = BTreeMap::new();
    for patch in patches.values() {
        let (mut rim, mut touches) = (0.0, BTreeMap::new());
        for &t in patch {
            for &e in &soup.tris[t as usize].edges {
                let (on, long) = (soup.on(e), soup.edges[e as usize].length);
                if on
                    .iter()
                    .any(|&o| o != t && glows(o) && at.contains_key(&o))
                {
                    continue;
                }
                rim += long;
                for o in on.iter().filter(|&&o| !glows(o) && at.contains_key(&o)) {
                    let material = slot[&soup.tris[*o as usize].material];
                    *touches.entry(material).or_insert(0.0) += long;
                }
            }
        }
        let area = area(patch);
        if !cut.strip[patch[0] as usize] {
            if area > group::TRIM_AREA {
                return panel;
            }
            continue;
        }
        let beside = most(touches).or(widest);
        let (true, Some(material)) = (2.0 * area <= group::TRIM_WIDTH * rim, beside) else {
            return panel;
        };
        light = Light::Strip;
        dark.extend(patch.iter().map(|&t| (t, material)));
    }
    (light, dark)
}

/// Where a module stops, by what is on the other side.
fn joins(
    soup: &Soup,
    g: &Group,
    owner: &[Result<u32, Away>],
    inside: &dyn Fn(Vec3) -> Vec3,
    turn: [f32; 2],
    shown: &dyn Fn(u32) -> u16,
) -> (Vec<Join>, Vec<With>) {
    let me = owner[g.tris[0] as usize];
    let mut sides: BTreeMap<With, Vec<([u32; 2], Segment)>> = BTreeMap::new();
    for &t in &g.tris {
        let tri = &soup.tris[t as usize];
        for k in 0..3 {
            let others = || {
                soup.on(tri.edges[k])
                    .iter()
                    .copied()
                    .filter(move |&o| o != t)
            };
            if others().any(|o| owner[o as usize] == me) {
                continue;
            }
            // The same room's face, when there is one.
            let met = others()
                .find(|&o| soup.tris[o as usize].part == tri.part)
                .or_else(|| others().next());
            let with = match met.map(|o| owner[o as usize]) {
                None => With::Open,
                Some(Ok(o)) => With::Module(o),
                Some(Err(Away::Ground)) => With::Ground,
                Some(Err(Away::LeftOut)) => With::LeftOut,
            };
            let ends = [tri.v[k], tri.v[(k + 1) % 3]];
            let segment = Segment {
                ends: ends.map(|v| inside(soup.positions[v as usize])),
                uvs: [tri.uv[k], tri.uv[(k + 1) % 3]],
                normal: geom::unturn(turn, tri.normal),
                met: met.map(|o| geom::unturn(turn, soup.tris[o as usize].normal)),
                material: shown(t),
            };
            sides.entry(with).or_default().push((ends, segment));
        }
    }
    let (mut out, mut with) = (Vec::new(), Vec::new());
    for (side, segments) in sides {
        // One module is met in one join; the rest is one for each run of
        // edges that hangs together.
        let runs = if matches!(side, With::Module(_)) {
            vec![segments.into_iter().map(|s| s.1).collect()]
        } else {
            connected(segments)
        };
        for run in runs {
            let join = Join::new(run, Across::Open);
            if join.length >= MIN_JOIN {
                out.push(join);
                with.push(side);
            }
        }
    }
    (out, with)
}

/// Segments sorted into the runs that share corners.
fn connected(segments: Vec<([u32; 2], Segment)>) -> Vec<Vec<Segment>> {
    let mut sets = Sets::new(segments.len());
    let mut at: BTreeMap<u32, u32> = BTreeMap::new();
    for (i, (ends, _)) in segments.iter().enumerate() {
        for &v in ends {
            let first = *at.entry(v).or_insert(i as u32);
            sets.join(first, i as u32);
        }
    }
    let mut runs: BTreeMap<u32, Vec<Segment>> = BTreeMap::new();
    for (i, (_, segment)) in segments.into_iter().enumerate() {
        runs.entry(sets.of(i as u32)).or_default().push(segment);
    }
    runs.into_values().collect()
}

/// Whether its level faces lie at enough heights, each a step over the
/// last: a flight whose sides go down with its steps.
fn is_flight(soup: &Soup, tris: &[u32], s: &Settings) -> bool {
    let mut heights: Vec<f32> = tris
        .iter()
        .map(|&t| &soup.tris[t as usize])
        .filter(|t| t.normal[2] > 0.966)
        .map(|t| soup.positions[t.v[0] as usize][2])
        .collect();
    heights.sort_by(f32::total_cmp);
    heights.dedup_by(|b, a| *b - *a < s.step_rise[0]);
    heights.len() > s.steps && heights.windows(2).all(|w| w[1] - w[0] <= s.step_rise[1])
}

/// What a module is for.
fn role(
    soup: &Soup,
    cut: &Cut,
    g: &Group,
    owner: &[Result<u32, Away>],
    size: Vec3,
    s: &Settings,
) -> Role {
    let tris = || g.tris.iter().map(|&t| (t, &soup.tris[t as usize]));
    let area = |is: &dyn Fn(u32, Vec3) -> bool| {
        tris()
            .filter(|(t, tri)| is(*t, tri.normal))
            .map(|(_, tri)| tri.area)
            .sum::<f32>()
    };
    let whole = area(&|_, _| true);
    let glows = area(&|t, _| soup.tris[t as usize].kind == MaterialKind::Light);
    let steps = area(&|t, _| cut.step[t as usize]);
    let treads = is_flight(soup, &g.tris, s);
    let slope = area(&|_, n| (0.7..=0.966).contains(&n[2]));
    let sides = group::sides(soup, &g.tris, g.looks.unwrap_or([1.0, 0.0, 0.0]));
    let side: f32 = sides[..4].iter().sum();
    let (up, down) = (sides[4], sides[5]);
    let [w, d, h] = size;
    let (long, narrow) = (w.max(d), w.min(d));
    let slab = up >= 0.25 * whole && down >= 0.25 * whole;
    // Whether a wall stands on it.
    let carries = || {
        let me = owner[g.tris[0] as usize];
        tris()
            .filter(|(_, tri)| tri.normal[2] > 0.5)
            .any(|(t, tri)| {
                tri.edges.iter().any(|&e| {
                    soup.on(e).iter().any(|&o| {
                        owner[o as usize].is_ok()
                            && owner[o as usize] != me
                            && soup.tris[o as usize].normal[2].abs() <= 0.5
                            && soup.valley(t, o)
                    })
                })
            })
    };
    if glows >= 0.2 * whole && long.max(h) <= 3.0 {
        Role::Lamp
    } else if g.door {
        Role::Doorway
    } else if steps >= 0.2 * whole
        || (treads && up >= 0.2 * whole)
        || (h >= 0.5 && slope >= 0.5 * up && up >= 0.25 * whole)
    {
        Role::Stairs
    } else if slab && long >= 4.0 && long >= 3.0 * narrow {
        Role::Bridge
    } else if g.pier || (group::shown(&sides) >= 3 && h >= 2.0 && h >= 1.5 * long) {
        Role::Buttress
    } else if side >= up.max(down) {
        Role::Wall
    } else if up >= down && !(slab && !carries()) {
        Role::Floor
    } else {
        Role::Roof
    }
}

#[cfg(test)]
#[path = "modules_tests.rs"]
mod tests;
