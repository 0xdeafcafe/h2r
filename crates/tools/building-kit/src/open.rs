//! What is still open in a building as it stands, and what would close it
//! (docs/apps/studio/building-tool.md, "Open edges"). A person picks a gap
//! and is shown the pieces for it, best first.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::cells::Cells;
use crate::check::needs_left;
use crate::crowd::{meet, walls_of};
use crate::fit::{Ask, Grade, Refusal, Target, fits};
use crate::form::{Forms, xy};
use crate::geom::{QUARTERS, Transform, Vec2, Vec3, length, sub};
use crate::make::{
    FULL, Gap, PROUD, SEAM, SMALLEST, SPARE, Stand, around, drawn, gaps_of, still_open,
};
use crate::modules::ModuleId;
use crate::need::{Need, What};
use crate::pieces::Library;
use crate::plan::{Placed, Plan};
use crate::role::Role;
use crate::{Error, Result};

/// The most joins of standing pieces that are looked for a neighbour of,
/// those that run along the gap the longest.
const JOINS: usize = 6;
/// How far from the gap's edge a join still borders it.
const BESIDE: f32 = 0.3;
/// The least of a gap a piece must close, and the most of a piece, by what
/// it closes, that may lie over what stands.
const LEAST: f32 = 0.1;
const OVER: f32 = 0.5;
/// Running into what stands out of another wall.
const CROWDED: f32 = 1.0;
/// The most pieces given.
const MOST: usize = 48;

/// A piece that closes a gap, or part of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub module: ModuleId,
    pub at: Transform,
    /// How it lies to what stands beside it. One that joins nothing there
    /// needs trim.
    pub grade: Grade,
    /// How much of the gap it closes, from 0 to 1.
    pub closes: f32,
    /// It runs into what stands out of another wall.
    pub crowds: bool,
    /// Lower is better.
    pub score: f32,
}

/// What there is for a gap.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choices {
    /// One of each kind, the best first.
    pub ranked: Vec<Choice>,
    /// The piece that came nearest of those that do not join what stands
    /// there, and why it does not.
    pub nearest: Option<(ModuleId, Refusal)>,
}

/// A building's faces and pieces, as the window counts them.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Counts {
    pub pieces: usize,
    pub faces: usize,
}

/// How many pieces of its style stand in a plan, and their triangles.
pub fn counts(plan: &Plan, library: &Library) -> Counts {
    let known = plan.pieces.iter().filter_map(|p| library.module(&p.module));
    known.fold(Counts::default(), |c, m| Counts {
        pieces: c.pieces + 1,
        faces: c.faces + m.faces.len(),
    })
}

/// The places nothing closes, as the plan's pieces stand now.
pub fn gaps(plan: &Plan, library: &Library) -> Result<Vec<Gap>> {
    let (needs, stands) = needs_left(plan, library)?;
    if needs
        .iter()
        .all(|n| still_open(n, &stands).count() < SMALLEST)
    {
        return Ok(Vec::new());
    }
    Ok(gaps_of(library, &Forms::new(library), &needs, &stands))
}

/// The pieces that close `gap`, one of those [`gaps`] gives.
pub fn choices(plan: &Plan, library: &Library, gap: &Gap, ask: &Ask) -> Result<Choices> {
    let (needs, stands) = needs_left(plan, library)?;
    let Some(n) = needs.iter().position(|n| n.name == gap.closes) else {
        let says = format!("Nothing of this building is called {}.", gap.closes);
        return Err(Error::Plan(says));
    };
    let Some(place) = Place::of(library, &needs, n, &stands, gap) else {
        return Err(Error::Plan(format!("{} has no gap there.", gap.closes)));
    };
    let mut out = Choices::default();
    let mut best: BTreeMap<usize, Choice> = BTreeMap::new();
    let mut offer = |index: usize, at: Transform, grade: Grade| {
        if let Some(choice) = place.weigh(index, at, grade) {
            let kind = library.modules[index].kind;
            if best.get(&kind).is_none_or(|b| choice.score < b.score) {
                best.insert(kind, choice);
            }
        }
    };
    for target in place.joins() {
        let found = fits(&target, library, ask);
        for f in &found.ranked {
            if let Some(index) = library.modules.iter().position(|m| m.id == f.module) {
                offer(index, f.at, f.grade);
            }
        }
        if let Some((id, why)) = found.nearest
            && out.nearest.as_ref().is_none_or(|(_, had)| why.beats(had))
        {
            out.nearest = Some((id, why));
        }
    }
    for (index, at) in place.beside(ask) {
        offer(index, at, Grade::NeedsTrim);
    }
    out.ranked = best.into_values().collect();
    out.ranked.sort_by(|a, b| {
        a.score
            .total_cmp(&b.score)
            .then_with(|| a.module.cmp(&b.module))
    });
    out.ranked.truncate(MOST);
    Ok(out)
}

/// A gap in the building it is in.
struct Place<'a> {
    library: &'a Library,
    needs: &'a [Need],
    n: usize,
    stands: &'a [Stand],
    /// The gap's cells, and those something closes already.
    hole: Cells,
    closed: Cells,
    low: Vec2,
    high: Vec2,
}

impl<'a> Place<'a> {
    fn of(
        library: &'a Library,
        needs: &'a [Need],
        n: usize,
        stands: &'a [Stand],
        gap: &Gap,
    ) -> Option<Place<'a>> {
        let need = &needs[n];
        let at = need.place(gap.at);
        let far = |part: &Vec<[usize; 2]>| {
            let [low, high] = need.units(&around(part));
            length([
                0.5 * (low[0] + high[0]) - at[0],
                0.5 * (low[1] + high[1]) - at[1],
                0.0,
            ])
        };
        let part = still_open(need, stands)
            .parts()
            .into_iter()
            .filter(|part| part.len() >= SMALLEST)
            .min_by(|a, b| far(a).total_cmp(&far(b)))?;
        let mut hole = need.sheet();
        for &[i, j] in &part {
            hole.set(i, j, true);
        }
        let [low, high] = need.units(&around(&part));
        Some(Place {
            library,
            needs,
            n,
            stands,
            hole,
            closed: drawn(need, stands),
            low,
            high,
        })
    }

    fn need(&self) -> &Need {
        &self.needs[self.n]
    }

    /// The joins of standing pieces that run along the gap, the longest
    /// first.
    fn joins(&self) -> Vec<Target> {
        let need = self.need();
        let along = |p: Vec3| {
            let [u, v, out] = need.place(p);
            let near = |x: f32, k: usize| x > self.low[k] - BESIDE && x < self.high[k] + BESIDE;
            near(u, 0) && near(v, 1) && out.abs() < 2.0
        };
        let mut found: Vec<(f32, usize, usize)> = Vec::new();
        for (s, stand) in self.stands.iter().enumerate() {
            let at = &stand.placed.at;
            let module = &self.library.modules[stand.module];
            for (j, join) in module.joins.iter().enumerate() {
                let runs: f32 = join
                    .segments
                    .iter()
                    .map(|s| s.ends.map(|p| at.point(p)))
                    .filter(|ends| ends.iter().all(|&p| along(p)))
                    .map(|[a, b]| length(sub(b, a)))
                    .sum();
                if runs > BESIDE {
                    found.push((runs, s, j));
                }
            }
        }
        found.sort_by(|a, b| b.0.total_cmp(&a.0).then((a.1, a.2).cmp(&(b.1, b.2))));
        found
            .into_iter()
            .take(JOINS)
            .filter_map(|(_, s, j)| {
                let stand = &self.stands[s];
                Target::of(&self.library.modules[stand.module], j, &stand.placed.at)
            })
            .collect()
    }

    /// Pieces that only stand in the gap, joining nothing: each at either
    /// end of it and in its middle.
    fn beside(&self, ask: &Ask) -> Vec<(usize, Transform)> {
        let need = self.need();
        let forms = Forms::new(self.library);
        let asked = |module: usize| {
            let role = self.library.modules[module].role;
            ask.roles.is_empty() || ask.roles.contains(&role)
        };
        let size = [0, 1].map(|k| self.high[k] - self.low[k]);
        let starts = |wide: f32| {
            let end = self.high[0] - wide;
            [self.low[0], 0.5 * (self.low[0] + end), end]
        };
        let mut out = Vec::new();
        if need.what == What::Wall {
            let tallest = need.size[1] + need.over;
            for form in forms.walls.iter().chain(&forms.doors) {
                let (wide, m) = (form.width(), &self.library.modules[form.module]);
                let fits = wide <= size[0] + 2.0 * SPARE || m.role == Role::Buttress;
                if !asked(form.module) || !fits || form.fill < FULL {
                    continue;
                }
                let base = if self.low[1] + form.height > tallest {
                    0.0
                } else {
                    self.low[1]
                };
                // A pier stands in front of what is open.
                let off = if m.role == Role::Buttress {
                    (form.front - form.rear).clamp(0.0, PROUD)
                } else {
                    0.0
                };
                for start in starts(wide) {
                    for mirror in [false, true] {
                        if (!mirror || m.mirrors) && base + form.height <= tallest {
                            out.push((form.module, form.lay(need, mirror, start, base, off)));
                        }
                    }
                }
            }
            return out;
        }
        let flats = if need.what == What::Floor {
            &forms.floors
        } else {
            &forms.ceilings
        };
        for flat in flats.iter().filter(|f| asked(f.module)) {
            for turn in QUARTERS {
                let mut at = Transform {
                    mirror: false,
                    turn,
                    offset: [0.0; 3],
                };
                let ends = [flat.low, flat.high].map(|p| xy(at.vector([p[0], p[1], 0.0])));
                let least: Vec2 = std::array::from_fn(|k| ends[0][k].min(ends[1][k]));
                let to = need.point([self.low[0], self.low[1], 0.0]);
                at.offset = [
                    to[0] - least[0],
                    to[1] - least[1],
                    need.origin[2] - flat.level,
                ];
                out.push((flat.module, at));
            }
        }
        out
    }

    /// A piece held against the gap; nothing when it closes too little of
    /// it, covers what must stay open or lies over what stands.
    fn weigh(&self, module: usize, at: Transform, grade: Grade) -> Option<Choice> {
        let need = self.need();
        let m = &self.library.modules[module];
        let placed = Placed {
            module: m.id.clone(),
            at,
            closes: need.name.clone(),
            locked: false,
            lit: false,
        };
        let mut stand = Stand::new(self.library, module, placed);
        let mut on = need.sheet();
        need.draw(&stand.faces, &mut on);
        let (gain, twice) = (on.common(&self.hole), on.common(&self.closed));
        let closes = gain as f32 / self.hole.count().max(1) as f32;
        let over = twice as f32 / gain.max(1) as f32;
        let shut = on.common(&need.keep) > 0 || self.is_in_way(&on);
        if closes < LEAST || over > OVER || shut {
            return None;
        }
        stand.on = walls_of(self.needs, &stand);
        let crowds = self
            .stands
            .iter()
            .any(|s| meet(self.needs, &stand, s).is_some());
        let seam = match grade {
            Grade::Exact => SEAM[0],
            Grade::Close => SEAM[1],
            Grade::NeedsTrim => SEAM[2],
        };
        let score = (1.0 - closes) + over + seam + if crowds { CROWDED } else { 0.0 };
        Some(Choice {
            module: m.id.clone(),
            at,
            grade,
            closes,
            crowds,
            score,
        })
    }

    /// Whether some cells stand in a doorway.
    fn is_in_way(&self, on: &Cells) -> bool {
        self.need().ways.iter().any(|[low, high]| {
            let mut way = self.need().sheet();
            way.set_where(true, |p| {
                (0..2).all(|k| p[k] > low[k] + 0.06 && p[k] < high[k] - 0.06)
            });
            way.common(on) > 0
        })
    }
}

#[cfg(test)]
#[path = "open_tests.rs"]
mod tests;
