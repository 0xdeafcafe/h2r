//! A library in numbers (docs/tools/building-kit/building-pieces.md, "The disc
//! report"): what a person needs to judge whether a level was put together
//! into useful modules, and whether [`fits`] finds what the level had.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::Serialize;

use crate::cut::{Joined, Tees};
use crate::fit::{Ask, LIMITS, Target, fit, fits, is_tried};
use crate::geom::{Transform, Vec3, length};
use crate::group::{Grouping, Solid};
use crate::modules::{Across, Turn};
use crate::pieces::{Library, Light, Skipped};
use crate::role::Role;
use crate::structure::MaterialKind;

/// The modules of one role. Sizes are width, depth and height, ordered by
/// their diagonal.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RoleRow {
    pub role: Role,
    pub count: usize,
    /// How many have a front and a back, or are closed.
    pub solid: usize,
    pub smallest: Vec3,
    pub middle: Vec3,
    pub largest: Vec3,
    /// Half of the role's area is in modules of this size or larger.
    pub half_area: Vec3,
}

/// The modules by whether they have a body, and why not.
#[derive(Copy, Clone, Debug, PartialEq, Serialize)]
pub struct SolidRow {
    pub solid: Solid,
    pub modules: usize,
    /// Of all modules' area, from 0 to 1.
    pub area: f32,
}

/// The same module more than once.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Repeats {
    /// How many different modules there are.
    pub kinds: usize,
    /// Of those, how many the levels have more than once...
    pub repeated: usize,
    /// ...and how many modules those are.
    pub modules: usize,
    /// The most repeated.
    pub most: Vec<Repeat>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Repeat {
    pub role: Role,
    pub size: Vec3,
    pub times: usize,
    /// One of them.
    pub module: String,
}

/// The joins by what stood across them.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Sides {
    /// A module.
    pub known: usize,
    pub ground: usize,
    /// Something left out.
    pub left_out: usize,
    /// Nothing.
    pub open: usize,
}

/// Where [`fits`] puts the level's own neighbour, over the joins tried.
/// Every join asked is in exactly one of the counts ([`Tries::counted`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Tries {
    pub asked: usize,
    pub first: usize,
    /// Second to fifth, the same module elsewhere in the level not counted
    /// twice.
    pub top_five: usize,
    /// Sixth or worse.
    pub later: usize,
    /// It fits, and not where it stood: by another of its joins, say, when
    /// the one it stood by is too long.
    pub elsewhere: usize,
    /// It does not fit, by [`Refusal::key`](crate::Refusal::key).
    pub refused: BTreeMap<String, usize>,
    /// How many of the joins something else fits too, and how many
    /// different modules do in all.
    pub with_choice: usize,
    pub choices: usize,
}

/// A material whose name does not settle what it is.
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
    /// The surfaces the levels were cut into first.
    pub surfaces: usize,
    pub modules: usize,
    /// Modules with a glowing strip, which a building shows unlit.
    pub unlit: usize,
    /// Modules no building uses: more of them glows than a trim.
    pub glows: usize,
    /// Every role that has a module.
    pub roles: Vec<RoleRow>,
    pub solids: Vec<SolidRow>,
    pub repeats: Repeats,
    pub grouping: Grouping,
    pub sides: Sides,
    pub turns: Vec<Turn>,
    pub tries: Tries,
    pub joined: Joined,
    pub skipped: Skipped,
    pub tees: Tees,
    /// The most area first.
    pub guessed: Vec<Guess>,
}

/// A join: the module's place in the library, and the join's in it.
pub type Pick = (usize, usize);

/// How many of the most repeated modules are listed.
const MOST: usize = 12;

impl Report {
    /// `tries` is what [`try_joins`] gave for the joins the caller had time
    /// for.
    pub fn new(library: &Library, tries: Tries) -> Report {
        let modules = &library.modules;
        let guessed = library.materials.iter().filter(|(m, _)| m.guessed);
        Report {
            style: library.style.name.clone(),
            levels: library.style.levels.clone(),
            surfaces: library.pieces.len(),
            modules: modules.len(),
            unlit: modules.iter().filter(|m| m.light == Light::Strip).count(),
            glows: modules.iter().filter(|m| m.light == Light::Panel).count(),
            roles: Role::ALL.iter().filter_map(|&r| row(library, r)).collect(),
            solids: solids(library),
            repeats: repeats(library),
            grouping: library.grouping,
            sides: sides(library),
            turns: library.turns.clone(),
            tries,
            joined: library.joined,
            skipped: library.skipped,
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

    /// Adds what another part of the joins gave.
    pub fn add(&mut self, other: &Tries) {
        self.asked += other.asked;
        self.first += other.first;
        self.top_five += other.top_five;
        self.later += other.later;
        self.elsewhere += other.elsewhere;
        self.with_choice += other.with_choice;
        self.choices += other.choices;
        for (why, n) in &other.refused {
            *self.refused.entry(why.clone()).or_insert(0) += n;
        }
    }
}

/// The modules of `role`, the smallest first.
fn by_size(library: &Library, role: Role) -> Vec<usize> {
    let modules = &library.modules;
    let mut out: Vec<usize> = (0..modules.len())
        .filter(|&i| modules[i].role == role)
        .collect();
    let size = |i: usize| length(modules[i].size());
    out.sort_by(|&a, &b| {
        size(a)
            .total_cmp(&size(b))
            .then_with(|| modules[a].id.cmp(&modules[b].id))
    });
    out
}

fn row(library: &Library, role: Role) -> Option<RoleRow> {
    let modules = &library.modules;
    let sorted = by_size(library, role);
    let size = |i: usize| modules[i].size();
    let (&smallest, &largest) = (sorted.first()?, sorted.last()?);
    let area: f32 = sorted.iter().map(|&i| modules[i].area).sum();
    let (mut had, mut half) = (0.0, smallest);
    for &i in sorted.iter().rev() {
        had += modules[i].area;
        if had >= 0.5 * area {
            half = i;
            break;
        }
    }
    Some(RoleRow {
        role,
        count: sorted.len(),
        solid: sorted
            .iter()
            .filter(|&&i| modules[i].solid.has_body())
            .count(),
        smallest: size(smallest),
        middle: size(sorted[sorted.len() / 2]),
        largest: size(largest),
        half_area: size(half),
    })
}

fn solids(library: &Library) -> Vec<SolidRow> {
    let whole: f32 = library.modules.iter().map(|m| m.area).sum();
    let row = |solid: Solid| {
        let of = || library.modules.iter().filter(move |m| m.solid == solid);
        SolidRow {
            solid,
            modules: of().count(),
            area: of().map(|m| m.area).sum::<f32>() / whole.max(1e-6),
        }
    };
    Solid::ALL.map(row).to_vec()
}

/// The kinds the levels have more than once, the most repeated first and
/// then the largest.
fn repeated(library: &Library) -> Vec<usize> {
    let mut out: Vec<usize> = (0..library.kinds.len())
        .filter(|&k| library.kinds[k].times >= 2)
        .collect();
    let area = |k: usize| library.modules[library.kinds[k].first].area;
    out.sort_by(|&a, &b| {
        library.kinds[b]
            .times
            .cmp(&library.kinds[a].times)
            .then(area(b).total_cmp(&area(a)))
            .then(a.cmp(&b))
    });
    out
}

fn repeats(library: &Library) -> Repeats {
    let kinds = repeated(library);
    let most = kinds.iter().take(MOST).map(|&k| {
        let kind = &library.kinds[k];
        let module = &library.modules[kind.first];
        Repeat {
            role: module.role,
            size: module.size(),
            times: kind.times,
            module: module.id.to_string(),
        }
    });
    Repeats {
        kinds: library.kinds.len(),
        repeated: kinds.len(),
        modules: kinds.iter().map(|&k| library.kinds[k].modules).sum(),
        most: most.collect(),
    }
}

fn sides(library: &Library) -> Sides {
    let mut out = Sides::default();
    for join in library.modules.iter().flat_map(|m| &m.joins) {
        match join.across {
            Across::Module { .. } => out.known += 1,
            Across::Ground => out.ground += 1,
            Across::LeftOut => out.left_out += 1,
            Across::Open => out.open += 1,
        }
    }
    out
}

/// At most `most` of `n` places, evenly spread.
fn spread(n: usize, most: usize) -> impl Iterator<Item = usize> {
    let count = n.min(most);
    (0..count).map(move |i| (2 * i + 1) * n / (2 * count))
}

/// At most `most` of the joins with a module across, evenly spread over the
/// library.
pub fn picks(library: &Library, most: usize) -> Vec<Pick> {
    let mut known: Vec<Pick> = Vec::new();
    for (i, m) in library.modules.iter().enumerate() {
        for (k, join) in m.joins.iter().enumerate() {
            if matches!(join.across, Across::Module { .. }) {
                known.push((i, k));
            }
        }
    }
    spread(known.len(), most).map(|i| known[i]).collect()
}

/// Asks [`fits`] to close each join and looks for the level's own neighbour
/// in the answer.
pub fn try_joins(library: &Library, picks: &[Pick]) -> Tries {
    let mut out = Tries::default();
    for &(module, join) in picks {
        let module = &library.modules[module];
        // In the module's own space, so a turn is a turn from this one.
        let Some(target) = Target::of(module, join, &Transform::default()) else {
            continue;
        };
        let Some((id, stood)) = target.had.clone() else {
            continue;
        };
        let Some(neighbour) = library.module(&id) else {
            continue;
        };
        out.asked += 1;
        let ask = Ask::default();
        let found = fits(&target, library, &ask);
        let choices: BTreeSet<usize> = found
            .choices(library)
            .into_iter()
            .filter_map(|f| library.module(&f.module))
            .map(|m| m.kind)
            .filter(|&k| k != neighbour.kind)
            .collect();
        out.with_choice += usize::from(!choices.is_empty());
        out.choices += choices.len();

        let refused = if is_tried(&library.turns, stood.turn) {
            fit(&target, neighbour, &library.style, &library.turns, &ask)
                .err()
                .map(|why| why.key())
        } else {
            Some("at an angle used once or twice")
        };
        if let Some(why) = refused {
            *out.refused.entry(why.to_string()).or_insert(0) += 1;
            continue;
        }
        let far = LIMITS[LIMITS.len() - 1].worst;
        let place = found
            .ranked
            .iter()
            .position(|f| f.module == id && f.at.is_near(&stood, far));
        let Some(place) = place else {
            out.elsewhere += 1;
            continue;
        };
        let ahead: BTreeSet<usize> = found.ranked[..place]
            .iter()
            .filter_map(|f| library.module(&f.module))
            .map(|m| m.kind)
            .filter(|&k| k != neighbour.kind)
            .collect();
        match ahead.len() {
            0 => out.first += 1,
            1..=4 => out.top_five += 1,
            _ => out.later += 1,
        }
    }
    assert_eq!(
        out.counted(),
        out.asked,
        "a join was counted twice or not at all"
    );
    out
}

/// How many of 24 pictures each role gets.
const SHOWN: [(Role, usize); 8] = [
    (Role::Wall, 7),
    (Role::Doorway, 4),
    (Role::Floor, 3),
    (Role::Stairs, 3),
    (Role::Buttress, 3),
    (Role::Roof, 2),
    (Role::Bridge, 1),
    (Role::Lamp, 1),
];

/// About `count` modules to look at, no two the same kind, by role and the
/// smallest first, taken evenly from the sizes of each role. A role with
/// too few leaves its places to the others.
pub fn typical(library: &Library, count: usize) -> Vec<usize> {
    let mut seen: BTreeSet<usize> = BTreeSet::new();
    let roles = SHOWN.map(|(role, _)| {
        let mut all = by_size(library, role);
        all.retain(|&i| seen.insert(library.modules[i].kind));
        all
    });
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

/// One of each of the `count` most repeated modules.
pub fn most_repeated(library: &Library, count: usize) -> Vec<usize> {
    repeated(library)
        .into_iter()
        .take(count)
        .map(|k| library.kinds[k].first)
        .collect()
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
            "{} ({}): {} modules made of {} surfaces",
            self.style,
            self.levels.join(", "),
            self.modules,
            self.surfaces
        )?;
        writeln!(f, "  unlit strip     {}", self.unlit)?;
        writeln!(f, "  refused, glows  {}", self.glows)?;
        writeln!(f, "\nModules, sizes in units (width x depth x height)")?;
        writeln!(
            f,
            "  {:<10}{:>6}{:>7}  {:<20}{:<20}{:<20}half the area in modules from",
            "role", "count", "solid", "smallest", "middle", "largest"
        )?;
        for r in &self.roles {
            writeln!(
                f,
                "  {:<10}{:>6}{:>7}  {:<20}{:<20}{:<20}{}",
                r.role.name(),
                r.count,
                r.solid,
                size(r.smallest),
                size(r.middle),
                size(r.largest),
                size(r.half_area)
            )?;
        }

        writeln!(f, "\nWhether they have a body")?;
        for s in &self.solids {
            writeln!(
                f,
                "  {:<40}{:<14}{:.0}% of the area",
                s.solid.name(),
                share(s.modules, self.modules),
                100.0 * s.area
            )?;
        }

        let r = &self.repeats;
        writeln!(
            f,
            "\nRepeats: {} different modules, {} of them more than once ({} modules)",
            r.kinds, r.repeated, r.modules
        )?;
        for m in &r.most {
            writeln!(
                f,
                "  {:>4} times  {:<10}{:<20}{}",
                m.times,
                m.role.name(),
                size(m.size),
                m.module
            )?;
        }

        let g = &self.grouping;
        writeln!(f, "\nPut together")?;
        writeln!(f, "  fronts to backs, floors to undersides  {}", g.backs)?;
        writeln!(f, "  piers and blocks kept whole            {}", g.piers)?;
        writeln!(
            f,
            "  walls cut beside a doorway             {}",
            g.door_cuts
        )?;
        writeln!(f, "  walls cut where a bay repeats          {}", g.bay_cuts)?;
        writeln!(f, "  strips joined to what they touch       {}", g.strips)?;
        writeln!(f, "  strips with nothing to join, left out  {}", g.lone)?;

        let e = &self.sides;
        let all = e.known + e.ground + e.left_out + e.open;
        writeln!(f, "\nJoins: {all}")?;
        writeln!(f, "  another module       {}", share(e.known, all))?;
        writeln!(f, "  rock and ground      {}", share(e.ground, all))?;
        writeln!(f, "  something left out   {}", share(e.left_out, all))?;
        writeln!(f, "  nothing              {}", share(e.open, all))?;
        writeln!(f, "Angles between neighbours, past quarter turns")?;
        for t in &self.turns {
            let degrees = t.turn[1].atan2(t.turn[0]).to_degrees();
            writeln!(f, "  {degrees:>5.1} degrees        {} joins", t.joins)?;
        }

        let t = &self.tries;
        let refused: usize = t.refused.values().sum();
        writeln!(f, "\nThe level's own neighbour, {} joins tried", t.asked)?;
        writeln!(f, "  first                {}", share(t.first, t.asked))?;
        writeln!(f, "  second to fifth      {}", share(t.top_five, t.asked))?;
        writeln!(f, "  sixth or worse       {}", share(t.later, t.asked))?;
        writeln!(f, "  fits elsewhere only  {}", share(t.elsewhere, t.asked))?;
        writeln!(f, "  refused              {}", share(refused, t.asked))?;
        let mut why: Vec<(&String, &usize)> = t.refused.iter().collect();
        why.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        for (why, n) in why {
            writeln!(f, "    {why:<32}{n}")?;
        }
        writeln!(
            f,
            "  something else fits  {}, {:.1} different modules on average",
            share(t.with_choice, t.asked),
            t.choices as f32 / t.with_choice.max(1) as f32
        )?;

        let (j, s) = (&self.joined, &self.skipped);
        writeln!(f, "\nSurfaces: patches joined back")?;
        writeln!(f, "  steps to flights     {}", j.steps)?;
        writeln!(f, "  niches to walls      {}", j.niches)?;
        writeln!(f, "  too small            {}", j.small)?;
        writeln!(f, "Left out")?;
        writeln!(f, "  loose small patches  {}", s.loose)?;
        writeln!(f, "  terrain patches      {}", s.ground)?;
        writeln!(f, "  other style          {}", s.other_style)?;
        writeln!(f, "  clear faces          {}", s.clear)?;
        writeln!(f, "  plants and cracks    {}", s.dressing)?;
        writeln!(f, "  flat faces           {}", s.flat)?;

        let t = &self.tees;
        writeln!(
            f,
            "\nT-junctions: {} pairs among {} edges with one face, {:.0} units long",
            t.edges, t.single, t.length
        )?;
        writeln!(
            f,
            "  {} pairs of patches cut apart by one alone, {:.0} units long",
            t.cuts, t.cut_length
        )?;
        let guesses = self.guessed.len();
        writeln!(
            f,
            "\nStone, metal or rock was a guess for {guesses} materials"
        )?;
        for g in &self.guessed {
            let kind = match g.kind {
                MaterialKind::Natural => "rock",
                MaterialKind::Metal => "metal",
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
