//! A library in numbers (docs/apps/studio/building-tool.md, "The disc
//! report"): what a person needs to judge whether a level was cut into
//! useful pieces, and whether [`fits`] finds what the level had.

use std::collections::BTreeMap;
use std::fmt;

use serde::Serialize;

use crate::cut::{Joined, Tees};
use crate::fit::{Ask, LIMITS, Target, fit, fits};
use crate::geom::{Transform, Vec3, length};
use crate::pieces::{Library, Light, Piece, Skipped};
use crate::role::Role;
use crate::structure::MaterialKind;

/// The pieces of one role. Sizes are width, depth and height, ordered by
/// their diagonal.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RoleRow {
    pub role: Role,
    pub count: usize,
    pub smallest: Vec3,
    pub middle: Vec3,
    pub largest: Vec3,
    /// Half of the role's area is in pieces of this size or larger. Small
    /// when large surfaces were cut to bits.
    pub half_area: Vec3,
}

/// The open edges by what stood across them.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Edges {
    /// A piece of the library.
    pub known: usize,
    /// Terrain, or a piece that was left out.
    pub left_out: usize,
    /// Nothing.
    pub open: usize,
    /// Those of the three that go round a doorway.
    pub doors: usize,
}

/// Where [`fits`] puts the level's own neighbour, over the edges tried.
/// Every edge asked is in exactly one of the counts ([`Tries::counted`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Tries {
    pub asked: usize,
    pub first: usize,
    /// Second to fifth.
    pub top_five: usize,
    /// Sixth or worse.
    pub later: usize,
    /// It fits, and not where it stood: by another of its edges, say, when
    /// the one it stood by is too long.
    pub elsewhere: usize,
    /// It does not fit, by [`Refusal::key`](crate::Refusal::key).
    pub refused: BTreeMap<String, usize>,
}

/// A material whose name does not settle whether it is stone or rock.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Guess {
    pub name: String,
    /// What it was taken for.
    pub kind: MaterialKind,
    pub area: f32,
}

/// One style's library in numbers.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Report {
    pub style: String,
    pub levels: Vec<String>,
    pub pieces: usize,
    /// Pieces with a glowing strip, which no building uses.
    pub strips: usize,
    /// Every role that has a piece.
    pub roles: Vec<RoleRow>,
    pub joined: Joined,
    pub skipped: Skipped,
    pub edges: Edges,
    pub tries: Tries,
    pub tees: Tees,
    /// The most area first.
    pub guessed: Vec<Guess>,
}

/// An open edge: the piece's place in the library, and the edge's in it.
pub type Pick = (usize, usize);

impl Report {
    /// `tries` is what [`try_edges`] gave for the edges the caller had time
    /// for.
    pub fn new(library: &Library, tries: Tries) -> Report {
        let strips = library.pieces.iter().filter(|p| p.light == Light::Strip);
        let guessed = library.materials.iter().filter(|(m, _)| m.guessed);
        Report {
            style: library.style.name.clone(),
            levels: library.style.levels.clone(),
            pieces: library.pieces.len(),
            strips: strips.count(),
            roles: Role::ALL.iter().filter_map(|&r| row(library, r)).collect(),
            joined: library.joined,
            skipped: library.skipped,
            edges: edges(library),
            tries,
            tees: library.tees,
            guessed: guessed
                .map(|(m, area)| Guess {
                    name: m.name.clone(),
                    kind: m.kind,
                    area: *area,
                })
                .collect(),
        }
    }
}

impl Tries {
    /// The counts together, which is what was asked.
    pub fn counted(&self) -> usize {
        let refused: usize = self.refused.values().sum();
        self.first + self.top_five + self.later + self.elsewhere + refused
    }

    /// Adds what another part of the edges gave.
    pub fn add(&mut self, other: &Tries) {
        self.asked += other.asked;
        self.first += other.first;
        self.top_five += other.top_five;
        self.later += other.later;
        self.elsewhere += other.elsewhere;
        for (why, n) in &other.refused {
            *self.refused.entry(why.clone()).or_insert(0) += n;
        }
    }
}

/// The pieces of `role`, the smallest first.
fn by_size(library: &Library, role: Role) -> Vec<usize> {
    let mut out: Vec<usize> = (0..library.pieces.len())
        .filter(|&i| library.pieces[i].role == role)
        .collect();
    let size = |i: usize| length(library.pieces[i].size());
    out.sort_by(|&a, &b| {
        size(a)
            .total_cmp(&size(b))
            .then_with(|| library.pieces[a].id.cmp(&library.pieces[b].id))
    });
    out
}

fn row(library: &Library, role: Role) -> Option<RoleRow> {
    let sorted = by_size(library, role);
    let size = |i: usize| library.pieces[i].size();
    let (&smallest, &largest) = (sorted.first()?, sorted.last()?);
    let area: f32 = sorted.iter().map(|&i| library.pieces[i].area).sum();
    let (mut had, mut half) = (0.0, smallest);
    for &i in sorted.iter().rev() {
        had += library.pieces[i].area;
        if had >= 0.5 * area {
            half = i;
            break;
        }
    }
    Some(RoleRow {
        role,
        count: sorted.len(),
        smallest: size(smallest),
        middle: size(sorted[sorted.len() / 2]),
        largest: size(largest),
        half_area: size(half),
    })
}

/// Whether the piece across an edge is one of the library's.
fn is_known(library: &Library, piece: &Piece, edge: usize) -> bool {
    let beyond = piece.edges[edge].beyond.as_ref();
    beyond.is_some_and(|b| {
        b.at.is_some() && b.piece.as_ref().is_some_and(|id| library.get(id).is_some())
    })
}

fn edges(library: &Library) -> Edges {
    let mut out = Edges::default();
    for p in &library.pieces {
        for (i, e) in p.edges.iter().enumerate() {
            out.doors += usize::from(e.door.is_some());
            if e.beyond.is_none() {
                out.open += 1;
            } else if is_known(library, p, i) {
                out.known += 1;
            } else {
                out.left_out += 1;
            }
        }
    }
    out
}

/// At most `most` of `n` places, evenly spread.
fn spread(n: usize, most: usize) -> impl Iterator<Item = usize> {
    let count = n.min(most);
    (0..count).map(move |i| (2 * i + 1) * n / (2 * count))
}

/// At most `most` of the edges with a known neighbour, evenly spread over
/// the library.
pub fn picks(library: &Library, most: usize) -> Vec<Pick> {
    let known: Vec<Pick> = library
        .pieces
        .iter()
        .enumerate()
        .flat_map(|(i, p)| (0..p.edges.len()).map(move |e| (i, e)))
        .filter(|&(i, e)| is_known(library, &library.pieces[i], e))
        .collect();
    spread(known.len(), most).map(|i| known[i]).collect()
}

/// Asks [`fits`] to close each edge and looks for the level's own neighbour
/// in the answer.
pub fn try_edges(library: &Library, picks: &[Pick]) -> Tries {
    let mut out = Tries::default();
    for &(piece, edge) in picks {
        let piece = &library.pieces[piece];
        // In the piece's own space, so a turn is a turn from this piece.
        let Some(target) = Target::of(piece, edge, &Transform::default()) else {
            continue;
        };
        let had = target.had.as_ref().and_then(|h| h.piece.clone());
        let Some((id, stood)) = had else { continue };
        let Some(neighbour) = library.get(&id) else {
            continue;
        };
        out.asked += 1;
        // The two were each squared to the axes on their own.
        let odd = stood.turn[0].abs().max(stood.turn[1].abs()) < 0.999;
        let refused = if odd {
            Some("stood at an odd angle")
        } else {
            fit(&target, neighbour, &library.style, &Ask::default())
                .err()
                .map(|why| why.key())
        };
        if let Some(why) = refused {
            *out.refused.entry(why.to_string()).or_insert(0) += 1;
            continue;
        }
        let ranked = fits(&target, library, &Ask::default()).ranked;
        let far = LIMITS[LIMITS.len() - 1].worst;
        let place = ranked
            .iter()
            .position(|f| f.piece == id && f.at.is_near(&stood, far));
        match place {
            Some(0) => out.first += 1,
            Some(1..=4) => out.top_five += 1,
            Some(_) => out.later += 1,
            None => out.elsewhere += 1,
        }
    }
    assert_eq!(
        out.counted(),
        out.asked,
        "an edge was counted twice or not at all"
    );
    out
}

/// How many of 40 pictures each role gets: the most to the ones a bad cut
/// shows in.
const SHOWN: [(Role, usize); 10] = [
    (Role::Wall, 10),
    (Role::Doorway, 5),
    (Role::Floor, 5),
    (Role::Stairs, 4),
    (Role::Buttress, 4),
    (Role::Roof, 3),
    (Role::Bridge, 2),
    (Role::Broken, 3),
    (Role::Trim, 2),
    (Role::GroundJoin, 2),
];

/// About `count` pieces to look at, by role and the smallest first, taken
/// evenly from the sizes of each role. A role with too few leaves its
/// places to the others.
pub fn typical(library: &Library, count: usize) -> Vec<usize> {
    let roles = SHOWN.map(|(role, _)| by_size(library, role));
    let whole: usize = SHOWN.iter().map(|s| s.1).sum();
    let mut take: [usize; SHOWN.len()] =
        std::array::from_fn(|i| (SHOWN[i].1 * count).div_ceil(whole).min(roles[i].len()));
    let all: usize = roles.iter().map(Vec::len).sum();
    let taken: usize = take.iter().sum();
    let mut left = count.min(all).saturating_sub(taken);
    while left > 0 {
        for (n, role) in take.iter_mut().zip(&roles) {
            if left > 0 && *n < role.len() {
                *n += 1;
                left -= 1;
            }
        }
    }
    let mut out = Vec::new();
    for (role, n) in roles.iter().zip(take) {
        out.extend(spread(role.len(), n).map(|i| role[i]));
    }
    out
}

fn size(s: Vec3) -> String {
    format!("{:.1} x {:.1} x {:.1}", s[0], s[1], s[2])
}

fn share(part: usize, whole: usize) -> String {
    let percent = 100.0 * part as f32 / whole.max(1) as f32;
    format!("{part} ({percent:.0}%)")
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "{} ({}): {} pieces, {} with a glowing strip",
            self.style,
            self.levels.join(", "),
            self.pieces,
            self.strips
        )?;
        writeln!(f, "\nPieces, sizes in units (width x depth x height)")?;
        writeln!(
            f,
            "  {:<12}{:>6}  {:<20}{:<20}{:<20}half the area in pieces from",
            "role", "count", "smallest", "middle", "largest"
        )?;
        for r in &self.roles {
            writeln!(
                f,
                "  {:<12}{:>6}  {:<20}{:<20}{:<20}{}",
                r.role.name(),
                r.count,
                size(r.smallest),
                size(r.middle),
                size(r.largest),
                size(r.half_area)
            )?;
        }
        let (j, s) = (&self.joined, &self.skipped);
        writeln!(f, "\nPatches joined back")?;
        writeln!(f, "  steps to flights     {}", j.steps)?;
        writeln!(f, "  niches to walls      {}", j.niches)?;
        writeln!(f, "  too small            {}", j.small)?;
        writeln!(f, "Left out")?;
        writeln!(f, "  loose small patches  {}", s.loose)?;
        writeln!(f, "  terrain patches      {}", s.ground)?;
        writeln!(f, "  other style, pieces  {}", s.other_style)?;
        writeln!(f, "  clear faces          {}", s.clear)?;
        writeln!(f, "  flat faces           {}", s.flat)?;

        let e = &self.edges;
        let all = e.known + e.left_out + e.open;
        writeln!(f, "\nOpen edges: {all}, {} round a doorway", e.doors)?;
        writeln!(f, "  a known neighbour    {}", share(e.known, all))?;
        writeln!(f, "  one left out         {}", share(e.left_out, all))?;
        writeln!(f, "  nothing across       {}", share(e.open, all))?;

        let t = &self.tries;
        let refused: usize = t.refused.values().sum();
        writeln!(f, "\nThe level's own neighbour, {} edges tried", t.asked)?;
        writeln!(f, "  first                {}", share(t.first, t.asked))?;
        writeln!(f, "  second to fifth      {}", share(t.top_five, t.asked))?;
        writeln!(f, "  sixth or worse       {}", share(t.later, t.asked))?;
        writeln!(f, "  fits elsewhere only  {}", share(t.elsewhere, t.asked))?;
        writeln!(f, "  refused              {}", share(refused, t.asked))?;
        let mut why: Vec<(&String, &usize)> = t.refused.iter().collect();
        why.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        for (why, n) in why {
            writeln!(f, "    {why:<23}{n}")?;
        }

        let t = &self.tees;
        writeln!(
            f,
            "\nT-junctions: {} pairs of edges, {:.0} units long",
            t.edges, t.length
        )?;
        writeln!(
            f,
            "  {} pairs of patches cut apart by one alone, {:.0} units long",
            t.cuts, t.cut_length
        )?;
        let guesses = self.guessed.len();
        writeln!(f, "\nStone or rock was a guess for {guesses} materials")?;
        for g in &self.guessed {
            let kind = match g.kind {
                MaterialKind::Natural => "rock",
                _ => "stone",
            };
            writeln!(f, "  {kind:<6}{:>8.0} sq  {}", g.area, g.name)?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "report_tests.rs"]
mod tests;
