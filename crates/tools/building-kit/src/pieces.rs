//! Pieces (docs/tools/building-kit/building-pieces.md, "Pieces"): fragments of a
//! level in a space of their own, with a role and measured open edges.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::cut::{Cut, Joined, Settings, Soup, Tees, Tri, cut};
use crate::geom::{self, EMPTY, QUARTERS, Transform, Vec3, length, unturn};
use crate::group::Grouping;
use crate::modules::{self, Kind, Module, ModuleId, Turn};
use crate::profile::{self, Beyond, Doorways, Half, OpenEdge, Run};
use crate::role::{Measure, Role, is_rubble};
use crate::structure::{Corner, Face, Material, MaterialKind, Part, Structure};
use crate::style::Style;
use crate::{Error, Result};

/// A piece's name: its level and a hash of its corners as the disc has
/// them. Reading the same level again gives the same names, whatever else
/// changed in the level or the order its faces came in.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PieceId(pub String);

impl fmt::Display for PieceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A triangle of a piece, counter-clockwise from the side it shows.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PieceFace {
    pub corners: [Corner; 3],
    /// Into [`Piece::materials`].
    pub material: u16,
    /// The structure's face it is.
    pub source: u32,
}

/// The light a piece gives off.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Light {
    None,
    /// A lamp.
    Fixture,
    /// A glowing strip. A building shows it unlit.
    Strip,
    /// More than a trim glows: a panel, or a lamp that is all there is.
    /// Only a module is one, and nothing is built with it.
    Panel,
}

/// Part of a level, ready to stand somewhere else.
///
/// Its space: +z up, the origin under the middle of its bounds at their
/// lowest point, and the walls that make up most of it square to the axes.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub id: PieceId,
    pub level: String,
    pub bsp: u32,
    pub part: Part,
    pub role: Role,
    pub faces: Vec<PieceFace>,
    /// The one with the most area first.
    pub materials: Vec<Material>,
    pub bounds: [Vec3; 2],
    pub area: f32,
    pub edges: Vec<OpenEdge>,
    pub light: Light,
    /// Whether it may be mirrored: not with writing or symbols on it.
    pub mirrors: bool,
    /// Whether it may be turned from how it stood in the level.
    pub turns: bool,
    /// Where it stood in the level.
    pub placed: Transform,
}

impl Piece {
    /// Width, depth and height.
    pub fn size(&self) -> Vec3 {
        geom::extent(&self.bounds)
    }
}

/// What was read and is not a piece, in faces unless it says otherwise.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Skipped {
    /// Glass, water and sky.
    pub clear: usize,
    /// Plants, cracks and `invalid`.
    pub dressing: usize,
    /// Faces with no area.
    pub flat: usize,
    /// Patches too small to use with no neighbour to join, in patches.
    pub loose: usize,
    /// Terrain, and rock that meets no stonework, in patches.
    pub ground: usize,
    /// Pieces of another builder's materials, in pieces.
    pub other_style: usize,
}

/// The pieces of one style.
#[derive(Clone, Debug)]
pub struct Library {
    pub style: Style,
    /// By level, structure and first face.
    pub pieces: Vec<Piece>,
    pub skipped: Skipped,
    pub joined: Joined,
    pub tees: Tees,
    /// The levels' materials with the area of each, the largest first.
    pub materials: Vec<(Material, f32)>,
    /// What a building is made of, by level, structure and first face. Its
    /// parts are pieces.
    pub modules: Vec<Module>,
    pub grouping: Grouping,
    /// Modules that are the same but for where they stand, by
    /// [`Module::kind`].
    pub kinds: Vec<Kind>,
    /// The angles the levels put modules at to each other.
    pub turns: Vec<Turn>,
    by_id: BTreeMap<PieceId, usize>,
    module_by_id: BTreeMap<ModuleId, usize>,
}

/// What a read counts beside the pieces.
#[derive(Default)]
struct Tally {
    skipped: Skipped,
    joined: Joined,
    tees: Tees,
    grouping: Grouping,
    /// By name.
    areas: BTreeMap<String, (Material, f32)>,
}

impl Library {
    /// The pieces of `structures`, all of them of the style's levels.
    pub fn read(style: &Style, structures: &[Structure], settings: &Settings) -> Result<Library> {
        Library::read_with(style, structures, settings, true)
    }

    /// The same pieces for closing edges with ([`crate::edge`]): what a whole
    /// building is put together from, [`Library::modules`] with its kinds and
    /// turns, is left empty.
    pub fn read_pieces(
        style: &Style,
        structures: &[Structure],
        settings: &Settings,
    ) -> Result<Library> {
        Library::read_with(style, structures, settings, false)
    }

    /// The style's library from what was kept of each of its levels
    /// ([`crate::keep`]), as [`Library::read`] gives it but for the pieces
    /// the modules were put together from, which are left empty.
    pub fn of_modules(style: &Style, levels: Vec<crate::Kept>) -> Library {
        let mut modules = Vec::new();
        let mut areas: BTreeMap<String, (Material, f32)> = BTreeMap::new();
        for level in levels {
            modules.extend(level.modules);
            for (material, area, _) in level.materials {
                let had = areas.entry(material.name.clone());
                had.or_insert((material, 0.0)).1 += area;
            }
        }
        let mut materials: Vec<(Material, f32)> = areas.into_values().collect();
        materials.sort_by(|a, b| b.1.total_cmp(&a.1));
        let kinds = modules::kinds(&mut modules);
        let by_id = modules.iter().enumerate();
        Library {
            style: style.clone(),
            pieces: Vec::new(),
            skipped: Skipped::default(),
            joined: Joined::default(),
            tees: Tees::default(),
            materials,
            turns: modules::turns(&modules),
            module_by_id: by_id.map(|(i, m)| (m.id.clone(), i)).collect(),
            modules,
            grouping: Grouping::default(),
            kinds,
            by_id: BTreeMap::new(),
        }
    }

    fn read_with(
        style: &Style,
        structures: &[Structure],
        settings: &Settings,
        with_modules: bool,
    ) -> Result<Library> {
        let (mut pieces, mut modules) = (Vec::new(), Vec::new());
        let mut tally = Tally::default();
        for structure in structures {
            if !style.has_level(&structure.level) {
                return Err(Error::OtherLevel {
                    level: structure.level.clone(),
                    style: style.name.to_string(),
                });
            }
            let count = structure.materials.len();
            if let Some((face, f)) = structure
                .faces
                .iter()
                .enumerate()
                .find(|(_, f)| usize::from(f.material) >= count)
            {
                return Err(Error::Material {
                    level: structure.level.clone(),
                    face,
                    material: f.material,
                    count,
                });
            }
            let (found, whole) = read(structure, style, settings, with_modules, &mut tally);
            modules.extend(whole);
            for piece in found {
                if style.has_material(&piece.materials[0].name) {
                    pieces.push(piece);
                } else {
                    tally.skipped.other_style += 1;
                }
            }
        }
        // Two objects in one place give one name twice: the later ones are
        // numbered.
        let mut by_id = BTreeMap::new();
        for (i, piece) in pieces.iter_mut().enumerate() {
            let (name, mut n) = (piece.id.0.clone(), 1);
            while by_id.contains_key(&piece.id) {
                n += 1;
                piece.id = PieceId(format!("{name}-{n}"));
            }
            by_id.insert(piece.id.clone(), i);
        }
        let mut materials: Vec<(Material, f32)> = tally.areas.into_values().collect();
        materials.sort_by(|a, b| b.1.total_cmp(&a.1));
        let kinds = modules::kinds(&mut modules);
        Ok(Library {
            style: style.clone(),
            pieces,
            skipped: tally.skipped,
            joined: tally.joined,
            tees: tally.tees,
            materials,
            turns: modules::turns(&modules),
            module_by_id: modules
                .iter()
                .enumerate()
                .map(|(i, m)| (m.id.clone(), i))
                .collect(),
            modules,
            grouping: tally.grouping,
            kinds,
            by_id,
        })
    }

    pub fn get(&self, id: &PieceId) -> Option<&Piece> {
        self.by_id.get(id).map(|&i| &self.pieces[i])
    }

    pub fn module(&self, id: &ModuleId) -> Option<&Module> {
        self.module_by_id.get(id).map(|&i| &self.modules[i])
    }

    /// How many pieces each role has, every role listed.
    pub fn counts(&self) -> BTreeMap<Role, usize> {
        let mut out: BTreeMap<Role, usize> = Role::ALL.iter().map(|&r| (r, 0)).collect();
        for p in &self.pieces {
            *out.entry(p.role).or_insert(0) += 1;
        }
        out
    }
}

fn read(
    structure: &Structure,
    style: &Style,
    s: &Settings,
    with_modules: bool,
    tally: &mut Tally,
) -> (Vec<Piece>, Vec<Module>) {
    let soup = Soup::new(structure, &mut tally.skipped);
    let cut = cut(&soup, s);
    tally.joined.steps += cut.joined.steps;
    tally.joined.niches += cut.joined.niches;
    tally.joined.small += cut.joined.small;
    tally.tees.single += cut.tees.single;
    tally.tees.edges += cut.tees.edges;
    tally.tees.length += cut.tees.length;
    tally.tees.cuts += cut.tees.cuts;
    tally.tees.cut_length += cut.tees.cut_length;
    for t in &soup.tris {
        let material = &structure.materials[usize::from(t.material)];
        match tally.areas.get_mut(&material.name) {
            Some(had) => had.1 += t.area,
            None => {
                let new = (material.clone(), t.area);
                tally.areas.insert(material.name.clone(), new);
            }
        }
    }
    let skipped = &mut tally.skipped;
    let doorways = Doorways::new(&structure.openings, s);
    let mut members: Vec<Vec<u32>> = vec![Vec::new(); cut.count];
    for (t, &o) in cut.owner.iter().enumerate() {
        members[o as usize].push(t as u32);
    }
    let ids: Vec<Option<PieceId>> = members
        .iter()
        .enumerate()
        .map(|(o, m)| {
            usable(&soup, &cut, o as u32, m, s, skipped)
                .then(|| PieceId(name(structure, &soup, m, "")))
        })
        .collect();
    let mut out: Vec<Piece> = Vec::new();
    for (o, m) in members.iter().enumerate() {
        if let Some(id) = &ids[o] {
            let runs = profile::runs(&soup, &cut.owner, o as u32, m, &doorways, s);
            out.push(piece(structure, &soup, &cut, m, id.clone(), &runs, &ids));
        }
    }
    let stood: BTreeMap<PieceId, Transform> =
        out.iter().map(|p| (p.id.clone(), p.placed)).collect();
    for p in &mut out {
        for b in p.edges.iter_mut().filter_map(|e| e.beyond.as_mut()) {
            b.at = b
                .piece
                .as_ref()
                .and_then(|id| stood.get(id))
                .map(|at| p.placed.seen(at));
        }
    }
    if !with_modules {
        return (out, Vec::new());
    }
    let (modules, grouping) = modules::read(structure, style, &soup, &cut, &ids, &doorways, s);
    tally.grouping.add(&grouping);
    (out, modules)
}

/// Whether a fragment is worth keeping; counts why when it is not.
fn usable(
    soup: &Soup,
    cut: &Cut,
    me: u32,
    members: &[u32],
    s: &Settings,
    skipped: &mut Skipped,
) -> bool {
    let tris = || members.iter().map(move |&t| &soup.tris[t as usize]);
    let area: f32 = tris().map(|t| t.area).sum();
    let bounds = bounds(soup, members, QUARTERS[0]);
    let long = length(geom::extent(&bounds));
    if area < s.min_area || long < s.min_span {
        skipped.loose += 1;
        return false;
    }
    let natural: f32 = tris()
        .filter(|t| t.kind == MaterialKind::Natural)
        .map(|t| t.area)
        .sum();
    if natural > 0.5 * area {
        let meets_stone = tris().flat_map(|t| t.edges).any(|e| {
            soup.on(e)
                .iter()
                .any(|&o| cut.owner[o as usize] != me && soup.tris[o as usize].kind.is_made())
        });
        if !meets_stone || long > s.max_ground {
            skipped.ground += 1;
            return false;
        }
    }
    true
}

/// FNV-1a, 64 bits.
fn fnv(bytes: impl IntoIterator<Item = u8>) -> u64 {
    bytes.into_iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// A name for faces: the level, what kind of thing they make, and a sum of
/// hashes, so no order matters.
pub(crate) fn name(structure: &Structure, soup: &Soup, members: &[u32], kind: &str) -> String {
    let sum = members.iter().fold(0u64, |sum, &t| {
        let face = &structure.faces[soup.tris[t as usize].source as usize];
        let corners = face.corners.iter().fold(0u64, |sum, c| {
            sum.wrapping_add(fnv(c
                .position
                .iter()
                .flat_map(|x| x.to_bits().to_le_bytes())))
        });
        sum.wrapping_add(fnv(corners.to_le_bytes()))
    });
    let hash = fnv(structure
        .bsp
        .to_le_bytes()
        .into_iter()
        .chain(sum.to_le_bytes()));
    format!("{}.{kind}{hash:016x}", structure.level)
}

/// The bounds of `members` with the level turned back by `turn`.
pub(crate) fn bounds(soup: &Soup, members: &[u32], turn: [f32; 2]) -> [Vec3; 2] {
    let mut out = EMPTY;
    for v in members.iter().flat_map(|&t| soup.tris[t as usize].v) {
        geom::grow(&mut out, unturn(turn, soup.positions[v as usize]));
    }
    out
}

/// A level direction turned by quarters to have x above zero and y not
/// below it.
pub(crate) fn first_quarter(d: [f32; 2]) -> [f32; 2] {
    let mut d = d;
    for _ in 0..3 {
        if d[0] > 0.0 && d[1] >= 0.0 {
            break;
        }
        d = [-d[1], d[0]];
    }
    d
}

/// The turn that squares a piece to the axes: the direction most of its
/// upright faces look, or most of its rim runs when it has none.
fn squared(soup: &Soup, members: &[u32], runs: &[Run]) -> [f32; 2] {
    let level = |v: Vec3, weight: f32| {
        let l = (v[0] * v[0] + v[1] * v[1]).sqrt();
        (l > 0.5).then(|| (first_quarter([v[0] / l, v[1] / l]), weight * l))
    };
    let faces = || members.iter().map(move |&t| &soup.tris[t as usize]);
    let mut looks: Vec<([f32; 2], f32)> = faces().filter_map(|t| level(t.normal, t.area)).collect();
    let area: f32 = faces().map(|t| t.area).sum();
    if looks.iter().map(|l| l.1).sum::<f32>() < 0.1 * area {
        let halves = runs.iter().flat_map(|r| &r.halves);
        looks = halves
            .filter_map(|h| level(geom::normalize(geom::sub(h.ends[1], h.ends[0])), h.length))
            .collect();
    }
    looks.sort_by(|a, b| b.1.total_cmp(&a.1));
    // Each look goes with the first group within 5 degrees of it, a
    // quarter turn either way being the same.
    let mut groups: Vec<([f32; 2], [f32; 2], f32)> = Vec::new();
    for (d, weight) in looks {
        let turned = QUARTERS.map(|[c, s]| [c * d[0] - s * d[1], s * d[0] + c * d[1]]);
        let found = groups.iter().enumerate().find_map(|(i, g)| {
            turned
                .iter()
                .find(|t| g.0[0] * t[0] + g.0[1] * t[1] > 0.996)
                .map(|t| (i, *t))
        });
        match found {
            Some((i, t)) => {
                let g = &mut groups[i];
                g.1 = [g.1[0] + t[0] * weight, g.1[1] + t[1] * weight];
                g.2 += weight;
            }
            None if groups.len() < 64 => groups.push((d, [d[0] * weight, d[1] * weight], weight)),
            None => {}
        }
    }
    let Some((_, sum, _)) = groups
        .into_iter()
        .reduce(|a, b| if b.2 > a.2 { b } else { a })
    else {
        return QUARTERS[0];
    };
    let l = (sum[0] * sum[0] + sum[1] * sum[1]).sqrt();
    let [x, y] = first_quarter([sum[0] / l, sum[1] / l]);
    // A hair off the axes is the file's rounding.
    if y < 1e-3 {
        QUARTERS[0]
    } else if x < 1e-3 {
        QUARTERS[1]
    } else {
        [x, y]
    }
}

fn piece(
    structure: &Structure,
    soup: &Soup,
    cut: &Cut,
    members: &[u32],
    id: PieceId,
    runs: &[Run],
    ids: &[Option<PieceId>],
) -> Piece {
    let tris = || {
        members
            .iter()
            .map(move |&t| (t as usize, &soup.tris[t as usize]))
    };
    let turn = squared(soup, members, runs);
    let turned = bounds(soup, members, turn);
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
    let to_piece = |p: Vec3| geom::sub(unturn(turn, p), base);

    let mut areas: BTreeMap<u16, f32> = BTreeMap::new();
    for (_, t) in tris() {
        *areas.entry(t.material).or_insert(0.0) += t.area;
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

    let faces = tris()
        .map(|(_, t)| {
            let from: &Face = &structure.faces[t.source as usize];
            let corners = t.order.map(|k| {
                let c = from.corners[k];
                Corner {
                    position: to_piece(c.position),
                    normal: unturn(turn, c.normal),
                    uv: c.uv,
                }
            });
            PieceFace {
                corners,
                material: slot[&t.material],
                source: t.source,
            }
        })
        .collect();

    let edges: Vec<OpenEdge> = runs
        .iter()
        .map(|r| open_edge(structure, soup, cut, r, &to_piece, turn, &slot, ids))
        .collect();

    let area: f32 = tris().map(|(_, t)| t.area).sum();
    let share = |is: &dyn Fn(usize, Vec3, MaterialKind) -> bool| {
        tris()
            .filter(|(i, t)| is(*i, t.normal, t.kind))
            .map(|(_, t)| t.area)
            .sum::<f32>()
            / area
    };
    let side = share(&|_, n, _| n[2].abs() <= 0.5);
    let sides = QUARTERS
        .iter()
        .filter(|q| {
            let looks = |n: Vec3| {
                let n = unturn(turn, n);
                n[2].abs() <= 0.5
                    && n[0] * q[0] + n[1] * q[1] > 0.7 * (n[0] * n[0] + n[1] * n[1]).sqrt()
            };
            share(&|_, n, _| looks(n)) >= 0.1 * side.max(1e-6)
        })
        .count();
    let measured: f32 = edges.iter().map(|e| e.length).sum();
    let zigzag: f32 = edges
        .iter()
        .filter(|e| e.zigzags() >= 3)
        .map(|e| e.length)
        .sum();
    let measure = Measure {
        size: geom::extent(&turned),
        up: share(&|_, n, _| n[2] > 0.5),
        down: share(&|_, n, _| n[2] < -0.5),
        side,
        slope: share(&|_, n, _| (0.7..=0.966).contains(&n[2])),
        natural: share(&|_, _, k| k == MaterialKind::Natural),
        steps: share(&|i, _, _| cut.step[i]),
        sides,
        door: edges.iter().any(|e| e.door.is_some()),
        broken: if measured > 0.0 {
            zigzag / measured
        } else {
            0.0
        },
        rubble: is_rubble(&materials[0].name),
    };
    let light = if tris().any(|(i, _)| cut.strip[i]) {
        Light::Strip
    } else if tris().any(|(_, t)| t.kind == MaterialKind::Light) {
        Light::Fixture
    } else {
        Light::None
    };
    Piece {
        id,
        level: structure.level.clone(),
        bsp: structure.bsp,
        part: soup.tris[members[0] as usize].part,
        role: measure.role(),
        faces,
        mirrors: !materials.iter().any(|m| is_written(&m.name)),
        turns: true,
        materials,
        bounds: [geom::sub(turned[0], base), geom::sub(turned[1], base)],
        area,
        edges,
        light,
        placed,
    }
}

/// A material whose picture reads the wrong way round in a mirror.
pub(crate) fn is_written(material: &str) -> bool {
    let name = material.to_ascii_lowercase();
    [
        "glyph", "symbol", "sign", "text", "letter", "number", "logo", "holo",
    ]
    .iter()
    .any(|w| name.contains(w))
}

fn open_edge(
    structure: &Structure,
    soup: &Soup,
    cut: &Cut,
    run: &Run,
    to_piece: &dyn Fn(Vec3) -> Vec3,
    turn: [f32; 2],
    slot: &BTreeMap<u16, u16>,
    ids: &[Option<PieceId>],
) -> OpenEdge {
    let halves = &run.halves;
    let mut points: Vec<Vec3> = halves.iter().map(|h| to_piece(h.ends[0])).collect();
    points.extend(halves.last().map(|h| to_piece(h.ends[1])));
    let (low, high) = points
        .iter()
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(l, h), p| {
            (l.min(p[2]), h.max(p[2]))
        });
    let material = most(halves.iter().map(|h| (h.material, h.length))).unwrap_or(0);
    // What stood across most of it.
    let across = |h: &Half| h.beyond.map(|t| cut.owner[t as usize]);
    let beyond = most(halves.iter().filter_map(|h| Some((across(h)?, h.length)))).map(|o| {
        let there: Vec<(&Tri, &Half)> = halves
            .iter()
            .filter(|h| across(h) == Some(o))
            .filter_map(|h| Some((&soup.tris[h.beyond? as usize], h)))
            .collect();
        let m = most(there.iter().map(|(t, h)| (t.material, h.length))).unwrap_or(0);
        // It runs along the edge the other way.
        let out = |t: &Tri, h: &Half| {
            geom::normalize(geom::cross(geom::sub(h.ends[0], h.ends[1]), t.normal))
        };
        Beyond {
            piece: ids[o as usize].clone(),
            at: None,
            material: structure.materials[usize::from(m)].name.clone(),
            facing: unturn(
                turn,
                profile::mean(there.iter().map(|(t, h)| (out(t, h), h.length))),
            ),
            normal: unturn(
                turn,
                profile::mean(there.iter().map(|(t, h)| (t.normal, h.length))),
            ),
        }
    });
    OpenEdge {
        points,
        uvs: halves.iter().map(|h| h.uv).collect(),
        length: halves.iter().map(|h| h.length).sum(),
        height: high - low,
        facing: unturn(
            turn,
            profile::mean(halves.iter().map(|h| (h.facing, h.length))),
        ),
        normal: unturn(
            turn,
            profile::mean(halves.iter().map(|h| (h.normal, h.length))),
        ),
        material: slot[&material],
        door: run.door,
        beyond,
    }
}

/// The key with the most weight, the lowest of equals.
fn most<K: Ord + Copy>(each: impl Iterator<Item = (K, f32)>) -> Option<K> {
    let mut sums: BTreeMap<K, f32> = BTreeMap::new();
    for (k, w) in each {
        *sums.entry(k).or_insert(0.0) += w;
    }
    sums.into_iter()
        .reduce(|a, b| if b.1 > a.1 { b } else { a })
        .map(|(k, _)| k)
}

#[cfg(test)]
#[path = "pieces_tests.rs"]
mod tests;
