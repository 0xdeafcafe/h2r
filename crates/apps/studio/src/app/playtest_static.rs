//! Playtest's static checks (docs/apps/studio/playtest.md, "Static checks"):
//! what can be said of a map's layout with no match, on every edit.
//!
//! [`check`] is pure. It takes a [`Layout`] (the starting locations,
//! netgame items and netgame flags with their teams, the bots' nav mesh,
//! the level collision's triangles and the start gate's census) and gives
//! a [`Report`]:
//!
//! - **off the mesh**: a starting location, item or flag that stands on
//!   no polygon of the bots' mesh ([`locate`]);
//! - **unreachable**: a starting location the mesh's links do not lead
//!   from another starting location to, per team and across;
//! - **islands**: polygons no starting location reaches, grouped by the
//!   links between them;
//! - **one way**: a link out of the reached mesh into polygons with no
//!   way back (a drop off a ledge into a pit), one per trap;
//! - **in sight**: two starting locations of opposing teams with a clear
//!   line between their eyes through the level collision;
//! - **readiness**, per built-in game type ([`::rules::builtin::ALL`]):
//!   what the start gate's check (`rules::labels::check`) finds missing in
//!   the census, enough starting locations on the mesh, and for Capture
//!   the Flag and Assault the flags and team starts a match needs
//!   ([`objectives`]).
//!
//! [`App::playtest_static`] builds the layout from the open map's
//! scenario as edited (saved or not), its collision and the bots' mesh
//! (`app::bot_nav`), and runs the check. [`Readiness`] runs it again
//! after each edit for the World's Playtest pane, which shows each problem's
//! and need's plain words ([`Problem::plain`], [`Need`]) and puts right
//! a need with its [`Fix`] (docs/apps/studio/playtest.md, "Level
//! readiness").

use std::collections::BTreeMap;
use std::sync::OnceLock;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use ::rules::ir::Ir;
use ::rules::labels::{self, Census, Class};
use forge_doc::{CensusOf, FlagRow, MapRows};
use scenario_edit::geometry::{Ray, Vec3, add, cross, dot, scale, sub};
use scenario_edit::nav_view::{BotLinkKind, BotNav, BotPoly, SpotState};
use scenario_edit::{BlockKind, Session, Value};

use super::App;
use super::bot_nav::BotNavState;

/// How far over a polygon's floor (world units) a placement may stand and
/// still be on it: a starting location's marker floats over the floor.
pub const STAND_ABOVE: f32 = 1.0;
/// How far under the floor it may be (a marker sunk into it), as the
/// bots' own `NavMesh::locate` allows.
pub const STAND_BELOW: f32 = 0.1;
/// How far beside a polygon's outline (world units, along the floor) a
/// placement may stand and still be on it: the bots' mesh stops short of
/// walls, and retail starts hug them.
pub const STAND_BESIDE: f32 = 1.0;
/// The eye's height over a starting location, for sight lines.
pub const EYE: f32 = 0.6;
/// Starting locations farther apart than this (world units) are not
/// reported in sight of each other.
pub const SIGHT_RANGE: f32 = 40.0;
/// The least area (square world units) of an island that is reported:
/// smaller slivers are the mesh builder's, not the map's.
pub const MIN_ISLAND_AREA: f32 = 1.0;
/// The least starting locations on the mesh any game type needs.
pub const MIN_STARTS: usize = 2;
/// The teams a census is checked for, and a team game type needs.
pub const TEAMS: [u8; 2] = [0, 1];

/// Capture the Flag's and Assault's retail engine indices.
const CTF: u8 = 1;
const ASSAULT: u8 = 9;

/// One placement a check reads: its index in its block, where it is and
/// its team (a designator, 0 to 7; neutral and none are `None`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub index: usize,
    pub at: Vec3,
    pub team: Option<u8>,
}

/// What the checks read of a map.
#[derive(Clone, Debug)]
pub struct Layout<'a> {
    /// Starting locations.
    pub starts: Vec<Placed>,
    /// Netgame items (`netgame_equipment`).
    pub items: Vec<Placed>,
    /// Netgame flags: objectives, teleporters and the rest.
    pub flags: Vec<Placed>,
    /// The bots' nav mesh, or why there is none.
    pub mesh: Result<&'a BotNav, String>,
    /// Triangles that block a sight line: the level collision.
    pub blockers: Vec<[Vec3; 3]>,
    /// The start gate's census of the map.
    pub census: Census,
}

/// What a problem is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    /// No bots' mesh to check against.
    NoMesh,
    /// A placement on no polygon of the mesh.
    OffMesh,
    /// A starting location that cannot reach another.
    Unreachable,
    /// Polygons no starting location reaches.
    Island,
    /// A link into polygons with no way back.
    OneWay,
    /// Two opposing starting locations in sight of each other.
    InSight,
}

impl Kind {
    pub const ALL: [Self; 6] = [
        Self::NoMesh,
        Self::OffMesh,
        Self::Unreachable,
        Self::Island,
        Self::OneWay,
        Self::InSight,
    ];

    /// The name the agent API uses.
    pub const fn name(self) -> &'static str {
        match self {
            Self::NoMesh => "no_mesh",
            Self::OffMesh => "off_mesh",
            Self::Unreachable => "unreachable",
            Self::Island => "island",
            Self::OneWay => "one_way",
            Self::InSight => "in_sight",
        }
    }
}

/// What a problem points at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// A placement (`nav.go {block, index}`).
    Placement(BlockKind, usize),
    /// A polygon of the bots' mesh (`nav.pick {kind: "poly", index}`).
    Poly(usize),
}

impl Kind {
    /// The Playtest panel's heading for a group of this kind, in plain
    /// words (docs/apps/studio/playtest.md, "Level readiness").
    pub const fn heading(self) -> &'static str {
        match self {
            Self::NoMesh => "Bots can't read the floor",
            Self::OffMesh => "Off the walkable floor",
            Self::Unreachable => "Spawns that can't walk to the others",
            Self::Island => "Places no one can reach",
            Self::OneWay => "Drops with no way back",
            Self::InSight => "Spawns in sight of an enemy spawn",
        }
    }
}

/// One problem and its text.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub kind: Kind,
    /// The agent API's text (`playtest.static`), with indices and places.
    pub text: String,
    pub target: Option<Target>,
    /// Where it is in the level: the placement, or the middle of the
    /// polygon. The panel flies the camera here and the viewport marks it.
    pub at: Option<Vec3>,
    /// The panel's line for it, in plain words.
    pub plain: String,
}

impl Problem {
    /// A way down that nothing leads back up from.
    pub fn is_drop(&self) -> bool {
        self.kind == Kind::OneWay && self.text.starts_with("a drop")
    }
}

/// What a game type's card offers to put right a need: one click adds
/// the missing placement near the team's spawns, selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fix {
    /// A netgame flag of this type, for this team (`None`: no team).
    AddFlag { flag_type: u16, team: Option<u8> },
    /// A starting location for this team (`None`: no team).
    AddStart { team: Option<u8> },
}

impl Fix {
    /// The button's label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::AddFlag { .. } => "Add one",
            Self::AddStart { .. } => "Add a spawn",
        }
    }
}

/// One thing a game type lacks, in plain words.
#[derive(Clone, Debug, PartialEq)]
pub struct Need {
    pub text: String,
    /// The technical text behind it (the start gate's, the script's
    /// error), for a tooltip.
    pub detail: Option<String>,
    /// A match would not start, or could not be won: the card reads
    /// Can't run. Otherwise it reads Needs work.
    pub blocks: bool,
    pub fix: Option<Fix>,
}

/// A game type's card: Ready, Needs work or Can't run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Ready,
    NeedsWork,
    CantRun,
}

impl Verdict {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Ready => "Ready",
            Self::NeedsWork => "Needs work",
            Self::CantRun => "Can't run",
        }
    }
}

/// Whether a game type can be played on the map, and what it lacks.
#[derive(Clone, Debug, PartialEq)]
pub struct Ready {
    pub game_type: &'static str,
    /// The retail engine index its script rides.
    pub engine: u8,
    pub ok: bool,
    /// What it lacks, as the agent API words it.
    pub missing: Vec<String>,
    /// The same, in plain words with a fix where one click can add it.
    pub needs: Vec<Need>,
}

impl Ready {
    /// The card's verdict: Can't run when a need blocks a match, Needs
    /// work when any need is left, else Ready.
    pub fn verdict(&self) -> Verdict {
        if self.needs.iter().any(|n| n.blocks) {
            Verdict::CantRun
        } else if self.needs.is_empty() {
            Verdict::Ready
        } else {
            Verdict::NeedsWork
        }
    }
}

/// The checks' result.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub problems: Vec<Problem>,
    /// What the mesh shows that a retail map has by design, never a
    /// problem: islands outside the map (`BotPoly::out_of_map`), islands in
    /// it no start walks to (a ledge reached by a jump or a grenade) with no
    /// flag on them, one-way links (drops, jumps), off-floor items and flags, starts the others cannot walk to but that link to one, and opposing starts in sight. Islands are at least
    /// [`MIN_ISLAND_AREA`] square units. The viewport draws them as dim dots.
    pub info: Vec<Problem>,
    pub ready: Vec<Ready>,
    /// Superbounce's card: the spots known and proven. It is no game type
    /// of the built-in list, so it is not in [`Report::ready`] or the
    /// summary; `None` with no bots' mesh.
    pub superbounce: Option<Superbounce>,
}

/// Superbounce's readiness on the map: what the bots' spot files say
/// (docs/apps/studio/playtest.md, "Level readiness").
#[derive(Clone, Debug, PartialEq)]
pub struct Superbounce {
    /// Every spot the scan or the files know.
    pub known: usize,
    /// The spots a verified run or a hand measurement proved.
    pub proven: usize,
    /// The card: Needs work with no spot known, or none proven.
    pub ready: Ready,
}

impl Superbounce {
    /// The card name.
    pub const NAME: &'static str = "Superbounce";

    /// The line under the card's name.
    pub fn note(&self) -> String {
        format!("{} spots known, {} proven", self.known, self.proven)
    }

    /// The readiness over `nav`'s spots.
    pub fn of(nav: &BotNav) -> Self {
        let known = nav.spots.len();
        let proven = nav.spot_count(SpotState::Proven);
        let mut needs = Vec::new();
        let mut missing = Vec::new();
        let mut need = |text: &str, detail: &str| {
            missing.push(text.to_owned());
            needs.push(Need {
                text: text.into(),
                detail: Some(detail.into()),
                blocks: false,
                fix: None,
            });
        };
        if known == 0 {
            need(
                "No superbounce spot is known on this map",
                "The scan found none and no spots file lists any",
            );
        } else if proven == 0 {
            need(
                "No spot is proven yet",
                "Run the verifier (superbounce.verify) so a run of the game proves a spot",
            );
        }
        Self {
            known,
            proven,
            ready: Ready {
                game_type: Self::NAME,
                engine: 0,
                ok: needs.is_empty(),
                missing,
                needs,
            },
        }
    }
}

impl Report {
    /// No problem was found.
    pub fn ok(&self) -> bool {
        self.problems.is_empty()
    }

    /// The readiness of the game type named `name`.
    pub fn ready_for(&self, name: &str) -> Option<&Ready> {
        self.ready.iter().find(|r| r.game_type == name)
    }

    /// The info findings of one kind.
    pub fn info_of(&self, kind: Kind) -> impl Iterator<Item = &Problem> {
        self.info.iter().filter(move |p| p.kind == kind)
    }

    /// The problems of one kind.
    pub fn of(&self, kind: Kind) -> impl Iterator<Item = &Problem> {
        self.problems.iter().filter(move |p| p.kind == kind)
    }
}

/// Every check over `layout`.
pub fn check(layout: &Layout) -> Report {
    let mut problems = Vec::new();
    let mut info = Vec::new();
    let on_mesh = match layout.mesh {
        Err(ref why) => {
            problems.push(Problem {
                kind: Kind::NoMesh,
                text: format!("no bots' mesh to check against: {why}"),
                target: None,
                at: None,
                plain: format!("The bots' walkable floor didn't load: {why}"),
            });
            None
        }
        Ok(nav) if nav.polys.is_empty() => {
            problems.push(Problem {
                kind: Kind::NoMesh,
                text: "the bots' mesh has no polygons: the level has no floor it accepts".into(),
                target: None,
                at: None,
                plain: "The level has no floor the bots can walk on".into(),
            });
            None
        }
        Ok(nav) => Some(mesh_checks(layout, nav, &mut problems, &mut info)),
    };
    sight(layout, &mut info);
    let ready = readiness(layout, on_mesh);
    let superbounce = match layout.mesh {
        Ok(nav) if on_mesh.is_some() => Some(Superbounce::of(nav)),
        _ => None,
    };
    Report { problems, info, ready, superbounce }
}

// ---- the mesh ----

/// The polygon `p` stands on: over its outline, from [`STAND_BELOW`]
/// under its plane to [`STAND_ABOVE`] over it; the nearest such floor.
pub fn locate(nav: &BotNav, p: Vec3) -> Option<usize> {
    let over = nav
        .polys
        .iter()
        .enumerate()
        .filter_map(|(i, poly)| {
            let h = height(poly, p)?;
            (-STAND_BELOW..=STAND_ABOVE)
                .contains(&h)
                .then_some((h.abs(), i))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, i)| i);
    over.or_else(|| beside(nav, p))
}

/// The polygon nearest `p` along the floor, within [`STAND_BESIDE`] of its
/// outline and at a standing height over its plane.
fn beside(nav: &BotNav, p: Vec3) -> Option<usize> {
    nav.polys
        .iter()
        .enumerate()
        .filter_map(|(i, poly)| {
            let first = *poly.verts.first()?;
            let h = dot(poly.normal, sub(p, first));
            if !(-STAND_BELOW..=STAND_ABOVE).contains(&h) {
                return None;
            }
            let d = edge_distance(&poly.verts, p);
            (d <= STAND_BESIDE).then_some((d, i))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, i)| i)
}

/// The distance from `p` to a ring's outline, along the floor (x and y).
fn edge_distance(ring: &[Vec3], p: Vec3) -> f32 {
    let mut best = f32::INFINITY;
    for (i, a) in ring.iter().enumerate() {
        let b = ring[(i + 1) % ring.len()];
        let (ex, ey) = (b[0] - a[0], b[1] - a[1]);
        let len2 = ex * ex + ey * ey;
        let t = if len2 > 1e-12 {
            (((p[0] - a[0]) * ex + (p[1] - a[1]) * ey) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (dx, dy) = (p[0] - (a[0] + t * ex), p[1] - (a[1] + t * ey));
        best = best.min((dx * dx + dy * dy).sqrt());
    }
    best
}

/// How far `p` is over `poly`'s plane, when it is over the outline.
fn height(poly: &BotPoly, p: Vec3) -> Option<f32> {
    let first = *poly.verts.first()?;
    poly.distance(p)?;
    Some(dot(poly.normal, sub(p, first)))
}

fn area(poly: &BotPoly) -> f32 {
    poly.triangles()
        .iter()
        .map(|t| {
            let c = cross(sub(t[1], t[0]), sub(t[2], t[0]));
            0.5 * dot(c, c).sqrt()
        })
        .sum()
}

/// The mesh's links as adjacency lists: out along each link, and both
/// ways (for grouping islands).
struct Graph {
    out: Vec<Vec<usize>>,
    both: Vec<Vec<usize>>,
}

impl Graph {
    fn new(nav: &BotNav) -> Self {
        let n = nav.polys.len();
        let mut out = vec![Vec::new(); n];
        let mut both = vec![Vec::new(); n];
        for l in nav.links.iter().filter(|l| l.from < n && l.to < n) {
            out[l.from].push(l.to);
            both[l.from].push(l.to);
            both[l.to].push(l.from);
        }
        Self { out, both }
    }

    /// Every polygon reached from `from` along the links.
    fn reach(&self, from: usize) -> Vec<bool> {
        let mut seen = vec![false; self.out.len()];
        seen[from] = true;
        let mut stack = vec![from];
        while let Some(v) = stack.pop() {
            for &w in &self.out[v] {
                if !seen[w] {
                    seen[w] = true;
                    stack.push(w);
                }
            }
        }
        seen
    }

    /// Each polygon's weakly connected component: the links taken either
    /// way.
    fn weak(&self) -> Vec<usize> {
        let n = self.both.len();
        let mut comp = vec![usize::MAX; n];
        let mut next = 0;
        for s in 0..n {
            if comp[s] != usize::MAX {
                continue;
            }
            comp[s] = next;
            let mut stack = vec![s];
            while let Some(v) = stack.pop() {
                for &w in &self.both[v] {
                    if comp[w] == usize::MAX {
                        comp[w] = next;
                        stack.push(w);
                    }
                }
            }
            next += 1;
        }
        comp
    }

    /// Each polygon's strongly connected component (Kosaraju, without
    /// recursion: a retail mesh has thousands of polygons).
    fn components(&self) -> Vec<usize> {
        let n = self.out.len();
        let mut seen = vec![false; n];
        let mut order = Vec::with_capacity(n);
        for s in 0..n {
            if seen[s] {
                continue;
            }
            seen[s] = true;
            let mut stack = vec![(s, 0usize)];
            while let Some(top) = stack.last_mut() {
                let v = top.0;
                if let Some(&w) = self.out[v].get(top.1) {
                    top.1 += 1;
                    if !seen[w] {
                        seen[w] = true;
                        stack.push((w, 0));
                    }
                } else {
                    order.push(v);
                    stack.pop();
                }
            }
        }
        let mut back = vec![Vec::new(); n];
        for (v, outs) in self.out.iter().enumerate() {
            for &w in outs {
                back[w].push(v);
            }
        }
        let mut comp = vec![usize::MAX; n];
        let mut next = 0;
        for &s in order.iter().rev() {
            if comp[s] != usize::MAX {
                continue;
            }
            comp[s] = next;
            let mut stack = vec![s];
            while let Some(v) = stack.pop() {
                for &w in &back[v] {
                    if comp[w] == usize::MAX {
                        comp[w] = next;
                        stack.push(w);
                    }
                }
            }
            next += 1;
        }
        comp
    }
}

/// "starting location 3" or "starting locations 3, 5".
fn starts_named(indices: &[usize]) -> String {
    let list: Vec<String> = indices.iter().map(usize::to_string).collect();
    match list.len() {
        1 => format!("starting location {}", list[0]),
        _ => format!("starting locations {}", list.join(", ")),
    }
}

fn point(p: Vec3) -> String {
    format!("({:.2}, {:.2}, {:.2})", p[0], p[1], p[2])
}

/// The middle of a polygon's outline.
fn centre(poly: &BotPoly) -> Option<Vec3> {
    let n = poly.verts.len();
    if n == 0 {
        return None;
    }
    let sum = poly
        .verts
        .iter()
        .fold([0.0f32; 3], |a, v| [a[0] + v[0], a[1] + v[1], a[2] + v[2]]);
    Some(scale(sum, 1.0 / n as f32))
}

/// A placement block's plain name.
fn plain_block(block: BlockKind) -> &'static str {
    match block {
        BlockKind::StartingLocations => "spawn",
        BlockKind::NetgameEquipment => "weapon or item",
        BlockKind::NetgameFlags => "game marker",
        _ => "placement",
    }
}

/// The checks that need the mesh. Returns how many starting locations
/// stand on it.
fn mesh_checks(
    layout: &Layout,
    nav: &BotNav,
    out: &mut Vec<Problem>,
    info: &mut Vec<Problem>,
) -> usize {
    let mut starts = Vec::new();
    for (what, block, list) in [
        (
            "starting location",
            BlockKind::StartingLocations,
            &layout.starts,
        ),
        ("netgame item", BlockKind::NetgameEquipment, &layout.items),
        ("netgame flag", BlockKind::NetgameFlags, &layout.flags),
    ] {
        for p in list {
            match locate(nav, p.at) {
                Some(poly) if block == BlockKind::StartingLocations => starts.push((p.index, poly)),
                Some(_) => {}
                None => (if block == BlockKind::StartingLocations { &mut *out } else { &mut *info }).push(Problem {
                    kind: Kind::OffMesh,
                    text: format!(
                        "{what} {} at {} stands on no polygon of the bots' mesh",
                        p.index,
                        point(p.at)
                    ),
                    target: Some(Target::Placement(block, p.index)),
                    at: Some(p.at),
                    plain: format!("A {} not on the walkable floor", plain_block(block)),
                }),
            }
        }
    }
    if starts.is_empty() {
        return 0;
    }
    let graph = Graph::new(nav);
    let reach: Vec<Vec<bool>> = starts.iter().map(|&(_, poly)| graph.reach(poly)).collect();
    let weak = graph.weak();
    for (i, &(a, a_poly)) in starts.iter().enumerate() {
        let missed: Vec<usize> = starts
            .iter()
            .filter(|&&(b, poly)| b != a && !reach[i][poly])
            .map(|&(b, _)| b)
            .collect();
        if !missed.is_empty() {
            // A retail map has starts the others cannot walk to (a ledge, a
            // pit, a room a drop leads out of); only a start with no link
            // to any other start, either way, is a problem.
            let cut_off = !starts
                .iter()
                .any(|&(b, poly)| b != a && weak[poly] == weak[a_poly]);
            (if cut_off { &mut *out } else { &mut *info }).push(Problem {
                kind: Kind::Unreachable,
                text: format!(
                    "starting location {a} cannot reach {} along the bots' mesh",
                    starts_named(&missed)
                ),
                target: Some(Target::Placement(BlockKind::StartingLocations, a)),
                at: layout.starts.iter().find(|s| s.index == a).map(|s| s.at),
                plain: format!(
                    "A spawn that can't walk to {} other spawn{}",
                    missed.len(),
                    if missed.len() == 1 { "" } else { "s" }
                ),
            });
        }
    }
    let reached: Vec<bool> = (0..nav.polys.len())
        .map(|p| reach.iter().any(|r| r[p]))
        .collect();
    let flagged: Vec<usize> = layout
        .flags
        .iter()
        .filter_map(|f| locate(nav, f.at))
        .collect();
    islands(nav, &graph, &reached, &flagged, out, info);
    one_way(nav, &graph, &reached, info);
    starts.len()
}

/// The polygons no starting location reaches, grouped by the links
/// between them either way; one problem per group of at least
/// [`MIN_ISLAND_AREA`].
fn islands(
    nav: &BotNav,
    graph: &Graph,
    reached: &[bool],
    flagged: &[usize],
    out: &mut Vec<Problem>,
    info: &mut Vec<Problem>,
) {
    let mut grouped = reached.to_vec();
    for s in 0..nav.polys.len() {
        if grouped[s] {
            continue;
        }
        grouped[s] = true;
        let mut members = vec![s];
        let mut stack = vec![s];
        while let Some(v) = stack.pop() {
            for &w in &graph.both[v] {
                if !grouped[w] {
                    grouped[w] = true;
                    members.push(w);
                    stack.push(w);
                }
            }
        }
        let size: f32 = members.iter().map(|&p| area(&nav.polys[p])).sum();
        if size < MIN_ISLAND_AREA {
            continue;
        }
        let first = *members.iter().min().unwrap_or(&s);
        let n = members.len();
        let out_of_map = members.iter().all(|&p| nav.polys[p].out_of_map);
        let objective = members.iter().any(|m| flagged.contains(m));
        let list = if objective && !out_of_map { &mut *out } else { &mut *info };
        list.push(Problem {
            kind: Kind::Island,
            text: format!(
                "{n} polygon{} of the bots' mesh ({size:.1} square units{}) that no starting location reaches",
                if n == 1 { "" } else { "s" },
                if out_of_map { ", out of the map" } else { "" },
            ),
            target: Some(Target::Poly(first)),
            at: centre(&nav.polys[first]),
            plain: format!(
                "{size:.0} square units of floor{}",
                if out_of_map { ", outside the map" } else { "" }
            ),
        });
    }
}

/// Links from the reached mesh into polygons that cannot lead back to
/// where the link left: one problem per trap (the strongly connected
/// component the link lands in).
fn one_way(nav: &BotNav, graph: &Graph, reached: &[bool], out: &mut Vec<Problem>) {
    let comp = graph.components();
    let mut traps = BTreeMap::new();
    for l in &nav.links {
        if l.from >= comp.len() || l.to >= comp.len() || !reached[l.from] {
            continue;
        }
        if comp[l.from] != comp[l.to] {
            traps.entry(comp[l.to]).or_insert(l);
        }
    }
    let mut found: Vec<_> = traps.into_values().collect();
    found.sort_by_key(|l| (l.to, l.from));
    for l in found {
        let how = match l.kind {
            BotLinkKind::Drop => "a drop",
            BotLinkKind::Walk => "a walk",
            k => k.name(),
        };
        out.push(Problem {
            kind: Kind::OneWay,
            text: format!(
                "{how} link from polygon {} into polygon {} has no way back",
                l.from, l.to
            ),
            target: Some(Target::Poly(l.to)),
            at: nav.polys.get(l.to).and_then(centre),
            plain: match l.kind {
                BotLinkKind::Drop => "A drop the bots can't climb back from".into(),
                _ => format!("A one-way {how} the bots can't come back along"),
            },
        });
    }
}

// ---- sight ----

/// Whether starting locations of these teams are on opposing sides: both
/// have a team and the teams differ. A neutral start (or none) is no side,
/// so a map whose starts are all neutral (Midship's) has none opposed.
fn opposed(a: Option<u8>, b: Option<u8>) -> bool {
    matches!((a, b), (Some(x), Some(y)) if x != y)
}

/// Whether nothing of `blockers` lies on the segment `a`-`b`.
pub fn clear(blockers: &[[Vec3; 3]], a: Vec3, b: Vec3) -> bool {
    let d = sub(b, a);
    let len = dot(d, d).sqrt();
    if len < 1e-4 {
        return true;
    }
    let ray = Ray {
        origin: a,
        dir: scale(d, 1.0 / len),
    };
    !blockers
        .iter()
        .any(|t| ray.triangle(t).is_some_and(|at| at < len))
}

fn sight(layout: &Layout, out: &mut Vec<Problem>) {
    // Retail maps put opposing starts in sight of each other (Headlong's
    // 1768 pairs), so these are info.
    let eye = |p: Vec3| [p[0], p[1], p[2] + EYE];
    for (i, a) in layout.starts.iter().enumerate() {
        for b in &layout.starts[i + 1..] {
            if !opposed(a.team, b.team) {
                continue;
            }
            let (ea, eb) = (eye(a.at), eye(b.at));
            let d = sub(eb, ea);
            let len = dot(d, d).sqrt();
            if len > SIGHT_RANGE || !clear(&layout.blockers, ea, eb) {
                continue;
            }
            out.push(Problem {
                kind: Kind::InSight,
                text: format!(
                    "starting locations {} and {} of opposing sides see each other, {len:.1} units apart",
                    a.index, b.index
                ),
                target: Some(Target::Placement(BlockKind::StartingLocations, a.index)),
                at: Some(a.at),
                plain: format!("A spawn that sees an enemy spawn {len:.0} units away"),
            });
        }
    }
}

// ---- game types ----

/// A built-in game type and its compiled script.
struct GameType {
    name: &'static str,
    engine: u8,
    ir: Result<Ir, String>,
}

/// The built-in game types, compiled once.
fn game_types() -> &'static [GameType] {
    static TYPES: OnceLock<Vec<GameType>> = OnceLock::new();
    TYPES.get_or_init(|| {
        ::rules::builtin::ALL
            .iter()
            .map(|b| GameType {
                name: b.name,
                engine: b.engine,
                ir: ::rules::compile(b.source).map_err(|e| e.to_string()),
            })
            .collect()
    })
}

/// What a match of the game type on `engine` needs past the start gate:
/// Capture the Flag a flag spawn per team; Assault a bomb spawn per team
/// (or a neutral one) and a plate per team. The game gives no team its
/// own starting locations (its spawn chooser reads no team, and every
/// retail map's start on team 0 or none), so there is no per-team spawn
/// need. The scripts declare
/// these labels with no least count, since one script serves both games,
/// so the gate's check passes a map without them.
pub fn objectives(engine: u8, layout: &Layout) -> Vec<String> {
    objective_needs(engine, layout)
        .into_iter()
        .map(|(text, _)| text)
        .collect()
}

/// [`objectives`] with each one's plain [`Need`]: each blocks, since a
/// match without it cannot be won.
fn objective_needs(engine: u8, layout: &Layout) -> Vec<(String, Need)> {
    let has = |label: &str, team: Option<u8>| {
        layout.census.labels.get(label).is_some_and(|members| {
            members
                .iter()
                .any(|m| matches!(m.class, Class::Flag | Class::Volume) && m.team == team)
        })
    };
    let need = |text: String, fix: Fix| Need {
        text,
        detail: None,
        blocks: true,
        fix: Some(fix),
    };
    let mut out = Vec::new();
    match engine {
        CTF => {
            for t in TEAMS {
                if !has("ctf_flag_spawn", Some(t)) {
                    out.push((
                        format!("a ctf_flag_spawn flag for team {t}"),
                        need(
                            format!("No flag for the {} team", team_name(t)),
                            Fix::AddFlag { flag_type: 0, team: Some(t) },
                        ),
                    ));
                }
            }
        }
        ASSAULT => {
            for t in TEAMS {
                if !has("assault_bomb_spawn", Some(t)) && !has("assault_bomb_spawn", None) {
                    out.push((
                        format!("an assault_bomb_spawn flag for team {t} (or a neutral one)"),
                        need(
                            format!("No bomb for the {} team", team_name(t)),
                            Fix::AddFlag { flag_type: 2, team: Some(t) },
                        ),
                    ));
                }
                if !has("assault_bomb_return", Some(t)) {
                    out.push((
                        format!("an assault_bomb_return flag for team {t}"),
                        need(
                            format!("No bomb plate for the {} team", team_name(t)),
                            Fix::AddFlag { flag_type: 3, team: Some(t) },
                        ),
                    ));
                }
            }
        }
        _ => return out,
    }
    out
}

/// A team's name, as the game shows it.
pub const fn team_name(team: u8) -> &'static str {
    match team {
        0 => "Red",
        1 => "Blue",
        2 => "Yellow",
        3 => "Green",
        4 => "Purple",
        5 => "Orange",
        6 => "Brown",
        7 => "Pink",
        _ => "neutral",
    }
}

/// A script label's plain name, and the netgame flag type that carries
/// it on any map (`forge_doc::builtin_label`), when one does.
fn label_name(text: &str) -> (String, Option<u16>) {
    let known = match text {
        "ctf_flag_spawn" => Some(("flag", 0)),
        "ctf_flag_return" => Some(("flag return", 1)),
        "assault_bomb_spawn" => Some(("bomb", 2)),
        "assault_bomb_return" => Some(("bomb plate", 3)),
        "oddball_spawn" => Some(("ball", 4)),
        "teleporter_sender" => Some(("teleporter entrance", 7)),
        "teleporter_receiver" => Some(("teleporter exit", 8)),
        "territory" => Some(("territory", 10)),
        "hill_corner" => Some(("hill", 11)),
        _ => None,
    };
    match known {
        Some((name, flag_type)) => (name.to_owned(), Some(flag_type)),
        None => (text.replace('_', " "), None),
    }
}

/// The start gate's problem `p` with `ir`'s map, in plain words. Every
/// one blocks: the gate does not start the match.
fn gate_need(ir: &Ir, p: &labels::Problem) -> Need {
    use labels::ProblemKind as P;
    let def = |label: u16| ir.labels.get(usize::from(label));
    let named = |label: u16| def(label).map(|d| label_name(&d.text));
    let add = |flag_type: Option<u16>, team: Option<u8>| {
        flag_type.map(|flag_type| Fix::AddFlag { flag_type, team })
    };
    let (text, fix) = match p.kind {
        P::Missing { label } => match named(label) {
            Some((name, ty)) => (format!("No {name} on the map yet"), add(ty, None)),
            None => (p.text.clone(), None),
        },
        P::Count { label, found } => match (named(label), def(label)) {
            (Some((name, ty)), Some(d)) if found < usize::from(d.min) => (
                format!("Needs {} {name} markers, has {found}", d.min),
                add(ty, None),
            ),
            (Some((name, _)), _) => (format!("Too many {name} markers ({found})"), None),
            _ => (p.text.clone(), None),
        },
        P::Team { label, team } => match named(label) {
            Some((name, ty)) => (
                format!("No {name} for the {} team", team_name(team)),
                add(ty, Some(team)),
            ),
            None => (p.text.clone(), None),
        },
        P::MissingNumber { label, number } => match named(label) {
            Some((name, _)) => (format!("No {name} numbered {number}"), None),
            None => (p.text.clone(), None),
        },
        _ => (p.text.clone(), None),
    };
    Need {
        text,
        detail: Some(p.text.clone()),
        blocks: true,
        fix,
    }
}

/// Each built-in game type's readiness. `on_mesh` is how many starting
/// locations stand on the bots' mesh, `None` with no mesh.
fn readiness(layout: &Layout, on_mesh: Option<usize>) -> Vec<Ready> {
    game_types()
        .iter()
        .map(|g| {
            let mut missing = Vec::new();
            let mut needs = Vec::new();
            match &g.ir {
                Err(e) => {
                    missing.push(format!("its script does not compile: {e}"));
                    needs.push(Need {
                        text: "Its game script has an error".into(),
                        detail: Some(e.clone()),
                        blocks: true,
                        fix: None,
                    });
                }
                Ok(ir) => {
                    for p in labels::check(ir, &layout.census, &TEAMS) {
                        needs.push(gate_need(ir, &p));
                        missing.push(p.text);
                    }
                }
            }
            match on_mesh {
                None => {
                    missing.push("the bots' mesh".into());
                    needs.push(Need {
                        text: "Bots can't play it: no walkable floor".into(),
                        detail: None,
                        blocks: false,
                        fix: None,
                    });
                }
                Some(n) if n < MIN_STARTS => {
                    missing.push(format!(
                        "{MIN_STARTS} starting locations on the bots' mesh (it has {n})"
                    ));
                    needs.push(Need {
                        text: format!(
                            "{n} of the {MIN_STARTS} spawns it needs stand on the walkable floor"
                        ),
                        detail: None,
                        blocks: false,
                        fix: (layout.starts.len() < MIN_STARTS)
                            .then_some(Fix::AddStart { team: None }),
                    });
                }
                Some(_) => {}
            }
            for (text, need) in objective_needs(g.engine, layout) {
                missing.push(text);
                needs.push(need);
            }
            Ready {
                game_type: g.name,
                engine: g.engine,
                ok: missing.is_empty(),
                missing,
                needs,
            }
        })
        .collect()
}

// ---- the open map ----

/// The layout of the scenario `session` has open, as edited, with
/// `mesh`; an error with no map open.
pub fn layout_of<'a>(
    session: &Session,
    mesh: Result<&'a BotNav, String>,
) -> Result<Layout<'a>, String> {
    let scn = session.scenario().ok_or("no scenario is open")?;
    let int = |kind: BlockKind, i: usize, field: &str| {
        scn.get(kind, i, field).ok().and_then(|v| v.as_int())
    };
    let placed = |kind: BlockKind, team: bool| -> Vec<Placed> {
        (0..scn.block(kind).len())
            .filter_map(|i| {
                let at = scn.get(kind, i, "position").ok()?.as_vec3()?;
                let team = if team {
                    int(kind, i, "team").and_then(forge_doc::designator)
                } else {
                    None
                };
                Some(Placed { index: i, at, team })
            })
            .collect()
    };
    let flags = BlockKind::NetgameFlags;
    let starts = BlockKind::StartingLocations;
    // A flag no setting of its game type uses is not there for a match
    // (`app::flag_rules` lists it in Problems). It keeps its place in the
    // rows, with no type, so the flags after it keep their index.
    let left_out = scn.left_out_flags();
    let kind = |i: usize| {
        let ty = int(flags, i, "type").filter(|_| !left_out.contains(&i));
        ty.unwrap_or(-1) as u16
    };
    let rows = MapRows {
        flags: (0..scn.block(flags).len())
            .map(|i| FlagRow {
                kind: kind(i),
                team: int(flags, i, "team").unwrap_or(-1) as u16,
                identifier: int(flags, i, "identifier").unwrap_or(0) as i16,
            })
            .collect(),
        starts: (0..scn.block(starts).len())
            .map(|i| int(starts, i, "team").unwrap_or(-1) as i16)
            .collect(),
        ..MapRows::default()
    };
    let census = Census::of_game(&rows, None).map_err(|e| e.to_string())?;
    let blockers: Vec<[Vec3; 3]> = session
        .collision()
        .map(|c| c.surfaces.iter().flat_map(|s| s.triangles()).collect())
        .unwrap_or_default();
    Ok(Layout {
        starts: placed(starts, true),
        items: placed(BlockKind::NetgameEquipment, false),
        flags: placed(flags, true),
        mesh,
        blockers,
        census,
    })
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The static checks of the open map as edited, starting the bots'
    /// mesh load if nothing has (`wait` blocks until it is done). `None`
    /// with no map open.
    pub fn playtest_static(&mut self, wait: bool) -> Option<Result<Report, String>> {
        if !self.session.is_open() {
            return None;
        }
        self.want_bot_nav();
        if wait {
            self.wait_bot_nav();
        } else {
            self.poll_bot_nav();
        }
        let state = self.bot_nav_state();
        let mesh = match (state, self.session.bot_nav()) {
            (BotNavState::Ready, Some(nav)) => Ok(&**nav),
            (BotNavState::Loading, _) => Err("it is loading (pass wait to wait for it)".to_owned()),
            (BotNavState::Failed, _) => {
                Err(self.bot_nav_error().unwrap_or("its load failed").to_owned())
            }
            _ => Err("it is not loaded".to_owned()),
        };
        Some(layout_of(&self.session, mesh).map(|l| check(&l)))
    }

    /// The static checks on a thread of their own, with the bots' mesh as
    /// it is: each pair of opposing starts is held against every triangle
    /// of the level, which takes seconds on a large one.
    pub fn check_apart(&self) -> Result<Receiver<Report>, String> {
        let nav = self.session.bot_nav().cloned();
        let why = self.bot_nav_error().unwrap_or("it is not loaded").to_owned();
        let layout = layout_of(&self.session, Err(why))?;
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut layout: Layout<'_> = layout;
            if let Some(nav) = nav.as_deref() {
                layout.mesh = Ok(nav);
            }
            // Nobody listens once the run it is for was stopped.
            let _ = tx.send(check(&layout));
        });
        Ok(rx)
    }

    /// Each frame the Playtest panel shows the level check: run it again
    /// once the map has settled for [`SETTLE`] after an edit, waiting for
    /// the bots' mesh while it loads. A selection alone does not count as
    /// an edit.
    pub fn poll_readiness(&mut self) {
        let Some(map) = self.session.map_name().map(str::to_owned) else {
            self.readiness = Readiness::default();
            return;
        };
        let key = (map, self.session.world_rev(), self.session.placement_rev());
        if self.readiness.key.as_ref() != Some(&key) {
            if self.readiness.key.as_ref().is_none_or(|k| k.0 != key.0) {
                self.readiness = Readiness::default();
            }
            self.readiness.key = Some(key);
            self.readiness.changed = Some(Instant::now());
        }
        let Some(changed) = self.readiness.changed else {
            return;
        };
        if !self.readiness.now && changed.elapsed() < SETTLE {
            return;
        }
        self.want_bot_nav();
        self.poll_bot_nav();
        if self.bot_nav_state() == BotNavState::Loading {
            return;
        }
        let report = self.playtest_static(false);
        let found = match &report {
            Some(Ok(r)) => r.problems.len(),
            _ => 0,
        };
        if self.readiness.focus.is_some_and(|i| i >= found) {
            self.readiness.focus = None;
        }
        self.readiness.report = report;
        self.readiness.checked = Some(Instant::now());
        self.readiness.changed = None;
        self.readiness.now = false;
    }

    /// Run the level check again at the next poll (**Check again**).
    pub fn recheck_readiness(&mut self) {
        self.readiness.changed = Some(Instant::now());
        self.readiness.now = true;
    }

    /// Fly the camera to finding `index` of the shown check and mark it:
    /// a placement is selected and framed, a place on the floor framed.
    pub fn readiness_go(&mut self, index: usize) {
        let Some(Ok(report)) = &self.readiness.report else {
            return;
        };
        let Some(p) = report.problems.get(index) else {
            return;
        };
        let (target, at) = (p.target, p.at);
        self.readiness.focus = Some(index);
        if let Some(Target::Placement(kind, i)) = target {
            self.run(super::Action::Select(Some((kind, i))));
            self.frame_selection();
        } else if let Some(at) = at {
            let to = crate::camera::frame_sphere(self.session.camera(), at, FOCUS_RADIUS);
            *self.session.camera_mut() = to;
        }
    }

    /// Put `fix` into the map as one undo step: the flag or starting
    /// location, on the ground near the middle of the team's spawns (all
    /// spawns with no team, the camera's target with none), selected and
    /// framed so it can be moved where it belongs. When the map has that
    /// flag and the game leaves it out, it is put in play instead, with
    /// every other one left out (`app::flag_rules`).
    pub fn readiness_fix(&mut self, fix: Fix) {
        if let Fix::AddFlag { flag_type, team } = fix
            && let Some(index) = self.left_out_flag(flag_type, team)
        {
            self.fix_left_out_flags();
            self.run(super::Action::Select(Some((BlockKind::NetgameFlags, index))));
            self.frame_selection();
            self.recheck_readiness();
            return;
        }
        let (block, team) = match fix {
            Fix::AddFlag { team, .. } => (BlockKind::NetgameFlags, team),
            Fix::AddStart { team } => (BlockKind::StartingLocations, team),
        };
        let mut fields: Vec<(&'static str, Value)> = Vec::new();
        if let Fix::AddFlag { flag_type, .. } = fix {
            fields.push(("type", Value::Int(i64::from(flag_type))));
        }
        if let Some(t) = team {
            fields.push(("team", Value::Int(i64::from(t))));
        }
        let at = self.fix_spot(team);
        let r = self.session.add_entry_with(block, at, &fields);
        if let Some(index) = self.ok_or_log(r) {
            self.info(format!(
                "placed {} {index} for the level check at {:.2}, {:.2}, {:.2}",
                block.noun(), at[0], at[1], at[2]
            ));
            self.frame_selection();
            self.recheck_readiness();
        }
    }

    /// The first flag of `flag_type` for `team` that the game leaves out.
    fn left_out_flag(&self, flag_type: u16, team: Option<u8>) -> Option<usize> {
        let s = self.session.scenario()?;
        let int = |i: usize, field: &str| {
            s.get(BlockKind::NetgameFlags, i, field).ok().and_then(Value::as_int)
        };
        s.left_out_flags().into_iter().find(|&i| {
            int(i, "type") == Some(flag_type.into())
                && int(i, "team").and_then(forge_doc::designator) == team
        })
    }

    /// Where [`Self::readiness_fix`] puts a new placement for `team`.
    fn fix_spot(&self, team: Option<u8>) -> Vec3 {
        let fallback = self.session.camera().target;
        let Some(s) = self.session.scenario() else {
            return fallback;
        };
        let starts = BlockKind::StartingLocations;
        let mut sum = [0.0f32; 3];
        let mut n = 0usize;
        for i in 0..s.block(starts).len() {
            let Some(at) = s.get(starts, i, "position").ok().and_then(Value::as_vec3) else {
                continue;
            };
            let of = s
                .get(starts, i, "team")
                .ok()
                .and_then(Value::as_int)
                .and_then(forge_doc::designator);
            if team.is_none() || of == team {
                sum = add(sum, at);
                n += 1;
            }
        }
        let spot = if n == 0 { fallback } else { scale(sum, 1.0 / n as f32) };
        self.session.ground_below(spot).unwrap_or(spot)
    }
}

/// How long the map must sit unedited before the level check runs again.
pub const SETTLE: Duration = Duration::from_millis(400);
/// The size the camera frames a finding on the floor at, world units.
pub const FOCUS_RADIUS: f32 = 3.0;

/// The Playtest panel's level check (docs/apps/studio/playtest.md, "Level
/// readiness"): run on its own after each edit, kept with when it ran,
/// and drawn in the panel and over the viewport.
#[derive(Debug, Default)]
pub struct Readiness {
    /// The map, world and placement revisions the check is for.
    key: Option<(String, u64, u64)>,
    /// When the map last changed with no check since.
    changed: Option<Instant>,
    /// Run at the next poll, not after the settle.
    now: bool,
    pub report: Option<Result<Report, String>>,
    /// When the shown report was made.
    pub checked: Option<Instant>,
    /// The finding picked last in the panel: its marker draws large.
    pub focus: Option<usize>,
}

impl Readiness {
    /// A check is due or waiting for the bots' mesh.
    pub fn pending(&self) -> bool {
        self.changed.is_some()
    }
}

#[cfg(test)]
#[path = "playtest_retail_tests.rs"]
mod retail_tests;

#[cfg(test)]
mod tests {
    //! The checks on invented layouts. The stage's layout (`content-kit` (its `stage` module),
    //! docs/apps/studio/content-stage.md) joins these as
    //! `the_stage_is_ready_for_slayer` once that crate is on master: its
    //! starting locations, items and flags as [`Placed`], its mesh through
    //! `bot_nav::add_mesh`, and [`check`] asserted ready for Slayer with no
    //! off-mesh, unreachable or island problem.
    use super::*;
    use scenario_edit::nav_view::BotLink;

    /// A flat square polygon, `size` on a side, its low corner at `at`.
    fn square(at: Vec3, size: f32) -> BotPoly {
        let [x, y, z] = at;
        BotPoly {
            bsp: 0,
            poly: 0,
            verts: vec![
                [x, y, z],
                [x + size, y, z],
                [x + size, y + size, z],
                [x, y + size, z],
            ],
            normal: [0.0, 0.0, 1.0],
            out_of_map: false,
        }
    }

    fn link(from: usize, to: usize, kind: BotLinkKind) -> BotLink {
        BotLink {
            bsp: 0,
            link: 0,
            from,
            to,
            a: [0.0; 3],
            b: [0.0; 3],
            kind,
            one_way: false,
        }
    }

    fn walk(a: usize, b: usize) -> [BotLink; 2] {
        [link(a, b, BotLinkKind::Walk), link(b, a, BotLinkKind::Walk)]
    }

    /// Three 10-unit squares in a row at z 0, walked between both ways:
    /// polygons 0, 1 and 2, x from 0 to 30, y from 0 to 10.
    fn hall() -> BotNav {
        let mut nav = BotNav {
            polys: (0..3)
                .map(|i| square([10.0 * i as f32, 0.0, 0.0], 10.0))
                .collect(),
            ..BotNav::default()
        };
        nav.links.extend(walk(0, 1));
        nav.links.extend(walk(1, 2));
        nav
    }

    fn start(index: usize, x: f32, y: f32, team: Option<u8>) -> Placed {
        Placed {
            index,
            at: [x, y, 0.0],
            team,
        }
    }

    fn census(flags: &[(u16, u16)], starts: &[Placed]) -> Census {
        let rows = MapRows {
            flags: flags
                .iter()
                .map(|&(kind, team)| FlagRow { kind, team, identifier: 0 })
                .collect(),
            starts: starts.iter().map(|s| s.team.map_or(8, i16::from)).collect(),
            ..MapRows::default()
        };
        Census::of_game(&rows, None).unwrap()
    }

    /// A wall across the hall at x 15, 4 high: two triangles.
    fn wall() -> Vec<[Vec3; 3]> {
        let (a, b, c, d) = (
            [15.0, -1.0, 0.0],
            [15.0, 11.0, 0.0],
            [15.0, 11.0, 4.0],
            [15.0, -1.0, 4.0],
        );
        vec![[a, b, c], [a, c, d]]
    }

    fn layout<'a>(nav: &'a BotNav, starts: Vec<Placed>, flags: &'a [(u16, u16)]) -> Layout<'a> {
        Layout {
            census: census(flags, &starts),
            starts,
            items: Vec::new(),
            flags: Vec::new(),
            mesh: Ok(nav),
            blockers: wall(),
        }
    }

    fn kinds(r: &Report) -> Vec<Kind> {
        r.problems.iter().map(|p| p.kind).collect()
    }

    #[test]
    fn a_walled_hall_with_two_starts_is_ready_for_slayer() {
        let nav = hall();
        let l = layout(
            &nav,
            vec![start(0, 5.0, 5.0, None), start(1, 25.0, 5.0, None)],
            &[],
        );
        let r = check(&l);
        assert!(r.ok(), "{:?}", r.problems);
        let slayer = r.ready_for("Slayer").unwrap();
        assert!(slayer.ok, "{slayer:?}");
        assert_eq!(slayer.engine, 2);
        assert_eq!(r.ready.len(), ::rules::builtin::ALL.len());
    }

    /// The Playtest panel's Superbounce card reads the spots the bots
    /// know: none known and none proven each need work, and one proven
    /// spot is ready. The game types' list and summary stay as they were.
    #[test]
    fn superbounce_readiness_counts_the_spots_known_and_proven() {
        use scenario_edit::nav_view::BotSpot;
        let mut nav = hall();
        let starts = vec![start(0, 5.0, 5.0, None), start(1, 25.0, 5.0, None)];
        let r = check(&layout(&nav, starts.clone(), &[]));
        let none = r.superbounce.as_ref().expect("a card with a mesh");
        assert_eq!((none.known, none.proven), (0, 0));
        assert_eq!(none.ready.verdict(), Verdict::NeedsWork);
        assert!(none.ready.needs[0].text.contains("No superbounce spot"), "{:?}", none.ready.needs);
        assert!(r.ready_for(Superbounce::NAME).is_none(), "not a built-in game type");
        assert_eq!(r.ready.len(), ::rules::builtin::ALL.len());

        let spot = |state| BotSpot { state: Some(state), ..BotSpot::default() };
        nav.spots = vec![spot(SpotState::Likely), spot(SpotState::Learned)];
        let unproven = check(&layout(&nav, starts.clone(), &[])).superbounce.unwrap();
        assert_eq!((unproven.known, unproven.proven), (2, 0));
        assert_eq!(unproven.ready.verdict(), Verdict::NeedsWork);
        assert_eq!(unproven.note(), "2 spots known, 0 proven");

        nav.spots.push(spot(SpotState::Proven));
        let proven = check(&layout(&nav, starts, &[])).superbounce.unwrap();
        assert_eq!((proven.known, proven.proven), (3, 1));
        assert_eq!(proven.ready.verdict(), Verdict::Ready);
        assert!(proven.ready.ok);
    }

    #[test]
    fn an_off_mesh_start_item_and_flag_are_each_found() {
        let nav = hall();
        let mut l = layout(
            &nav,
            vec![start(0, 5.0, 5.0, None), start(1, 50.0, 5.0, None)],
            &[],
        );
        l.items.push(Placed {
            index: 0,
            at: [5.0, 5.0, 3.0],
            team: None,
        });
        l.flags.push(Placed {
            index: 2,
            at: [5.0, -4.0, 0.0],
            team: None,
        });
        // On the floor, just over it and just under it: on the mesh.
        l.items.push(Placed {
            index: 1,
            at: [12.0, 5.0, 0.5],
            team: None,
        });
        l.items.push(Placed {
            index: 2,
            at: [12.0, 5.0, -0.05],
            team: None,
        });
        let r = check(&l);
        // An off-floor start is a problem; an item or flag is info.
        let off: Vec<_> = r.of(Kind::OffMesh).map(|p| p.target).collect();
        assert_eq!(off, [Some(Target::Placement(BlockKind::StartingLocations, 1))]);
        let off: Vec<_> = r.info_of(Kind::OffMesh).map(|p| p.target).collect();
        assert_eq!(
            off,
            [
                Some(Target::Placement(BlockKind::NetgameEquipment, 0)),
                Some(Target::Placement(BlockKind::NetgameFlags, 2)),
            ]
        );
        // Beside the mesh, within `STAND_BESIDE` of its edge, is on it; a
        // start sunk or floating past the tolerances is not.
        assert!(locate(&nav, [-0.5, 5.0, 0.0]).is_some());
        assert!(locate(&nav, [-1.5, 5.0, 0.0]).is_none());
        assert!(locate(&nav, [-0.5, 5.0, 3.0]).is_none());
        // One start on the mesh is too few for any game type.
        let slayer = r.ready_for("Slayer").unwrap();
        assert!(!slayer.ok);
        assert!(slayer.missing[0].contains("it has 1"), "{slayer:?}");
    }

    #[test]
    fn an_island_is_info_until_a_flag_or_start_sits_on_it() {
        let mut nav = hall();
        // Polygon 3: a square off to the side, linked to nothing.
        nav.polys.push(square([0.0, 40.0, 0.0], 5.0));
        // Polygon 4: a sliver too small to report.
        nav.polys.push(square([0.0, 60.0, 0.0], 0.5));
        let l = layout(
            &nav,
            vec![start(0, 5.0, 5.0, Some(0)), start(1, 25.0, 5.0, Some(0))],
            &[],
        );
        // A ledge no start walks to is info, not a problem.
        let r = check(&l);
        assert!(r.ok(), "{:?}", r.problems);
        assert_eq!(r.info.len(), 1);
        assert_eq!(r.info[0].target, Some(Target::Poly(3)));
        assert!(r.info[0].text.contains("25.0 square units"), "{}", r.info[0].text);

        // A flag on it is a problem.
        let mut flagged = l.clone();
        flagged.flags = vec![start(0, 2.0, 42.0, None)];
        let r = check(&flagged);
        assert_eq!(kinds(&r), [Kind::Island]);
        assert_eq!(r.problems[0].target, Some(Target::Poly(3)));
        assert!(r.info.is_empty());

        // A third start on the island: it reaches no one, no one reaches
        // it, and the island is reached.
        let l = layout(
            &nav,
            vec![
                start(0, 5.0, 5.0, Some(0)),
                start(1, 25.0, 5.0, Some(0)),
                start(2, 2.0, 42.0, Some(0)),
            ],
            &[],
        );
        let r = check(&l);
        // Only the start cut off from every other is a problem; 0 and 1
        // link to each other, so their miss of start 2 is info.
        let unreachable: Vec<_> = r.of(Kind::Unreachable).map(|p| p.text.as_str()).collect();
        assert_eq!(unreachable.len(), 1, "{unreachable:?}");
        assert!(unreachable[0].contains("cannot reach starting locations 0, 1"));
        let seen: Vec<_> = r.info_of(Kind::Unreachable).map(|p| p.text.as_str()).collect();
        assert_eq!(seen.len(), 2, "{seen:?}");
        assert!(seen[0].contains("cannot reach starting location 2"));
        assert_eq!(r.of(Kind::Island).count(), 0);
    }

    #[test]
    fn a_drop_with_no_way_back_is_info_and_found_once() {
        let mut nav = hall();
        // A pit under polygon 2 that two drops lead into.
        nav.polys.push(square([20.0, 0.0, -3.0], 10.0));
        nav.links.push(link(2, 3, BotLinkKind::Drop));
        nav.links.push(link(1, 3, BotLinkKind::Drop));
        // A ledge dropped from and jumped back to is no trap.
        nav.polys.push(square([0.0, 10.0, 1.0], 10.0));
        nav.links.push(link(4, 0, BotLinkKind::Drop));
        nav.links.push(link(0, 4, BotLinkKind::Jump));
        let l = layout(
            &nav,
            vec![start(0, 5.0, 5.0, None), start(1, 25.0, 5.0, None)],
            &[],
        );
        let r = check(&l);
        assert!(r.ok(), "one-way links are info: {:?}", r.problems);
        let traps: Vec<_> = r.info.iter().filter(|p| p.kind == Kind::OneWay).collect();
        assert_eq!(traps.len(), 1, "{traps:?}");
        assert!(traps[0].is_drop());
        assert_eq!(traps[0].target, Some(Target::Poly(3)));
        assert!(
            traps[0].text.starts_with("a drop link"),
            "{}",
            traps[0].text
        );
    }

    #[test]
    fn opposing_starts_in_sight_are_info_and_a_wall_or_a_team_hides_them() {
        let nav = hall();
        // 0 and 1 are on one side of the wall at x 15, 2 on the other.
        let starts = vec![
            start(0, 5.0, 5.0, Some(0)),
            start(1, 12.0, 5.0, Some(1)),
            start(2, 25.0, 5.0, Some(1)),
        ];
        let r = check(&layout(&nav, starts.clone(), &[]));
        let seen: Vec<_> = r.info_of(Kind::InSight).map(|p| p.target).collect();
        assert_eq!(
            seen,
            [Some(Target::Placement(BlockKind::StartingLocations, 0))]
        );
        assert!(
            r.info[0].text.contains("0 and 1"),
            "{}",
            r.info[0].text
        );

        // The same team: no problem.
        let mut same = starts.clone();
        same[1].team = Some(0);
        assert_eq!(check(&layout(&nav, same, &[])).info_of(Kind::InSight).count(), 0);

        // With no wall, 0 sees 2 as well; 1 and 2 are one team.
        let mut l = layout(&nav, starts, &[]);
        l.blockers.clear();
        assert_eq!(check(&l).info_of(Kind::InSight).count(), 2);

        // Neutral starts are on no side: all in sight, none opposed.
        let neutral = vec![
            start(0, 5.0, 5.0, None),
            start(1, 12.0, 5.0, None),
            start(2, 25.0, 5.0, Some(0)),
        ];
        let mut l = layout(&nav, neutral, &[]);
        l.blockers.clear();
        assert_eq!(check(&l).info_of(Kind::InSight).count(), 0);
        assert!(clear(&[], [0.0; 3], [1.0, 0.0, 0.0]));
        assert!(!clear(&wall(), [5.0, 5.0, 1.0], [25.0, 5.0, 1.0]));
    }

    #[test]
    fn a_missing_flag_keeps_ctf_and_assault_from_ready() {
        let nav = hall();
        let starts = vec![start(0, 5.0, 5.0, Some(0)), start(1, 25.0, 5.0, Some(1))];
        // One flag: an Assault bomb spawn (type 2) of team 1.
        let r = check(&layout(&nav, starts.clone(), &[(2, 1)]));
        let ctf = r.ready_for("Capture the Flag").unwrap();
        assert!(!ctf.ok);
        assert_eq!(
            ctf.missing,
            [
                "a ctf_flag_spawn flag for team 0",
                "a ctf_flag_spawn flag for team 1"
            ]
        );
        let assault = r.ready_for("Assault").unwrap();
        assert!(!assault.ok);
        assert!(
            assault
                .missing
                .iter()
                .any(|m| m.contains("assault_bomb_spawn flag for team 0"))
        );
        assert!(
            !assault
                .missing
                .iter()
                .any(|m| m.contains("assault_bomb_spawn flag for team 1"))
        );
        assert!(r.ready_for("Slayer").unwrap().ok);

        // Each team's flag spawn (type 0): CTF is ready.
        let r = check(&layout(&nav, starts.clone(), &[(0, 0), (0, 1)]));
        assert!(r.ready_for("Capture the Flag").unwrap().ok, "{:?}", r.ready);

        // The game's spawn chooser reads no team: with every start on
        // team 1, team 0 spawns at them all the same (retail maps put
        // every start on team 0, or on none).
        let mut one_side = starts;
        one_side[0].team = Some(1);
        let r = check(&layout(&nav, one_side, &[(0, 0), (0, 1)]));
        assert!(r.ready_for("Capture the Flag").unwrap().ok, "{:?}", r.ready);
    }

    #[test]
    fn with_no_mesh_nothing_is_ready_and_it_says_why() {
        let nav = BotNav::default();
        let mut l = layout(&nav, vec![start(0, 5.0, 5.0, None)], &[]);
        assert_eq!(kinds(&check(&l)), [Kind::NoMesh]);
        l.mesh = Err("it is loading".into());
        let r = check(&l);
        assert!(r.problems[0].text.ends_with("it is loading"));
        assert!(
            r.ready
                .iter()
                .all(|g| !g.ok && g.missing.iter().any(|m| m == "the bots' mesh"))
        );
    }

    /// The cards' verdicts and plain needs: a missing flag is Can't run
    /// with a fix for that team's flag, a missing mesh only Needs work,
    /// and every need lines up with the API's `missing`.
    #[test]
    fn verdicts_and_plain_needs_follow_what_is_missing() {
        let nav = hall();
        let starts = vec![start(0, 5.0, 5.0, Some(0)), start(1, 25.0, 5.0, Some(1))];
        let r = check(&layout(&nav, starts.clone(), &[(0, 1)]));
        let slayer = r.ready_for("Slayer").unwrap();
        assert_eq!(slayer.verdict(), Verdict::Ready);
        let ctf = r.ready_for("Capture the Flag").unwrap();
        assert_eq!(ctf.verdict(), Verdict::CantRun);
        assert_eq!(ctf.needs.len(), ctf.missing.len());
        assert_eq!(ctf.needs[0].text, "No flag for the Red team");
        assert_eq!(
            ctf.needs[0].fix,
            Some(Fix::AddFlag { flag_type: 0, team: Some(0) })
        );
        for g in &r.ready {
            assert_eq!(g.needs.len(), g.missing.len(), "{g:?}");
        }

        let mut l = layout(&nav, starts, &[]);
        l.mesh = Err("it is loading".into());
        let r = check(&l);
        assert_eq!(r.ready_for("Slayer").unwrap().verdict(), Verdict::NeedsWork);
        assert!(r.problems[0].plain.contains("didn't load"));
    }

    /// Every finding with a place says where, for the camera and the
    /// viewport's marks, and has a plain line.
    #[test]
    fn findings_have_a_place_and_plain_words() {
        let nav = hall();
        let mut starts = vec![start(0, 5.0, 5.0, Some(0)), start(1, 25.0, 5.0, Some(1))];
        starts.push(start(2, 50.0, 50.0, None));
        let mut l = layout(&nav, starts, &[]);
        l.blockers.clear();
        let r = check(&l);
        assert!(!r.problems.is_empty());
        for p in &r.problems {
            assert!(p.at.is_some(), "{p:?}");
            assert!(!p.plain.is_empty() && !p.plain.contains('_'), "{p:?}");
        }
        let off = r.of(Kind::OffMesh).next().unwrap();
        assert_eq!(off.at, Some([50.0, 50.0, 0.0]));
    }

    #[test]
    fn kind_names_are_the_apis() {
        let names: Vec<_> = Kind::ALL.iter().map(|k| k.name()).collect();
        assert_eq!(
            names,
            [
                "no_mesh",
                "off_mesh",
                "unreachable",
                "island",
                "one_way",
                "in_sight"
            ]
        );
    }
}
