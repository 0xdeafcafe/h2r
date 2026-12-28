//! What goes along with a mirror of the ground beside the level's own things
//! (docs/apps/studio/ground.md, "Mirror"): the level's water, the structures
//! and buildings that stand in it, and its block-out. Each is a document with
//! undo steps of its own that the desk does not have, so `super::halves` asks
//! and [`App::terrain_along`] does it, a frame later at the most.
//!
//! The steps go together with the ground's in the map's Undo
//! ([`crate::app::together`]). Undo with Ground in hand asks for them back by
//! their numbers. One something was done after stays, and is said.

#[cfg(feature = "native")]
mod brushes;
mod waters;

use ground_edit::cave::partner;
use scenario_edit::halves::HalfPlane;
use scenario_edit::{Across, Halved};

use super::halves::{Ask, Others};
use crate::app::App;
use crate::app::together::Group;

/// The ground across the line is not another height for less than this: its
/// points are not where the first half's are.
const LEVEL: f32 = 0.1;

/// How many of a kind stand on the other half, in place of how many.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Count {
    pub copied: usize,
    pub taken: usize,
}

impl std::ops::AddAssign for Count {
    fn add_assign(&mut self, by: Count) {
        self.copied += by.copied;
        self.taken += by.taken;
    }
}

impl Count {
    fn words(self, [one, more]: [&str; 2]) -> Option<String> {
        if self == Count::default() {
            return None;
        }
        Some(format!("{} {} in place of {}", self.copied, if self.copied == 1 { one } else { more }, self.taken))
    }
}

/// What went along with a mirror beside the level's own things.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Went {
    pub waters: Count,
    pub buildings: Count,
    pub brushes: Count,
    /// What stays on its own half alone, and why.
    pub stays: Vec<String>,
}

/// `v` without what adding and turning left in its last digits.
fn fine(v: f32) -> f32 {
    (v * 1000.0).round() / 1000.0 + 0.0
}

/// How much higher the ground is where `at` is on the other half.
fn lift(across: &Across<'_>, at: [f32; 2]) -> f32 {
    let by = across.over([at[0], at[1], 0.0])[2];
    if by.abs() < LEVEL { 0.0 } else { by }
}

/// Where `at` is on the other half.
fn over(across: &Across<'_>, at: [f32; 2]) -> [f32; 2] {
    across.plane.partner(at).map(fine)
}

/// Degrees round, on the other half: from 0 up to 360.
pub(in crate::app) fn turned(across: &Across<'_>, degrees: f32) -> f32 {
    // Adding nothing turns -0 to 0.
    fine(across.plane.yaw(degrees.to_radians()).to_degrees()).rem_euclid(360.0) + 0.0
}

/// `at` on the other half, on the ground there.
#[cfg(feature = "native")]
pub(in crate::app) fn stood(across: &Across<'_>, at: [f32; 3]) -> [f32; 3] {
    let [x, y] = over(across, [at[0], at[1]]);
    [x, y, fine(at[2] + lift(across, [at[0], at[1]]))]
}

/// The name of the copy of `id`, of `most` letters at the most, and another
/// when that is `taken`.
fn free_id(id: &str, most: usize, taken: impl Fn(&str) -> bool) -> String {
    let first = partner(id);
    if first.len() <= most && !taken(&first) {
        return first;
    }
    let stem: String = id.chars().take(most - 5).collect();
    (2..10_000).map(|n| format!("{stem}-{n}")).find(|id| !taken(id)).unwrap_or(first)
}

/// What to say of a mirror that took all this along.
fn words(done: &Halved, went: &Went) -> Option<String> {
    let too = [
        Count { copied: done.copied, taken: done.taken }.words(["thing", "things"]),
        went.waters.words(["piece of water", "pieces of water"]),
        went.buildings.words(["building", "buildings"]),
        went.brushes.words(["brush of the block-out", "brushes of the block-out"]),
    ];
    let too: Vec<String> = too.into_iter().flatten().collect();
    let mut out = Vec::new();
    if !too.is_empty() {
        out.push(format!("on the other half there are {}", too.join(", ")));
    }
    if done.left_out > 0 {
        out.push(format!("{} hill markers are left out, for the game counts 8 hills", done.left_out));
    }
    if done.flocks_out > 0 {
        out.push(format!("{} flocks are left out, for the game runs no more of them in one place", done.flocks_out));
    }
    if done.kept > 0 {
        out.push(format!("{} volumes and squads stay on the other half, for the map's scripts may name them", done.kept));
    }
    out.extend(went.stays.iter().cloned());
    (!out.is_empty()).then(|| out.join("; "))
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Does what the mirrors asked for since. The caller of one that was just
    /// made has what went along.
    pub(crate) fn terrain_along(&mut self) -> Went {
        #[cfg(feature = "native")]
        self.terrain_see_brought();
        let mut went = Went::default();
        while !self.terrain.busy() {
            match self.terrain.copies.next_ask() {
                Some(Ask::Do(step)) => self.along_do(step, &mut went),
                Some(Ask::Back(others)) => self.along_back(&others),
                None => break,
            }
        }
        went
    }

    /// Notes where the things of the standing structures are, for the next
    /// mirror to leave them to those.
    #[cfg(feature = "native")]
    fn terrain_see_brought(&mut self) {
        if !self.structures_brought().eq(self.terrain.brought.iter().copied()) {
            self.terrain.brought = self.structures_brought().collect();
        }
    }

    fn along_do(&mut self, step: u64, all: &mut Went) {
        // One that was taken back meanwhile takes nothing along.
        let Some(copied) = self.terrain.copies.of(step).cloned() else { return };
        let Some(sheet) = self.terrain.sheet() else { return };
        let Ok(plane) = HalfPlane::new(copied.half.line, copied.half.turned) else { return };
        let of_ground = sheet.in_turn(true, 0).next().map(|(n, _)| n).filter(|_| !copied.alone);
        let first = of_ground.unwrap_or(step);
        let ground = sheet.ground().clone();
        let height = |at: [f32; 2]| ground.at_place(at).map(|p| p.z);
        let across = Across { plane, ground: &height };

        let mut went = Went::default();
        let mut others = Others { waters: self.waters_over(&across, first, &mut went), ..Others::default() };
        others.sheets = self.sheets_over(&across, first, &mut went);
        #[cfg(feature = "native")]
        {
            others.structures = self.structures_over(&across, first, &mut went);
            others.brushes = self.brushes_over(&across, &mut went);
        }

        // With what the ground carried along before the level's own step.
        let after = of_ground.unwrap_or(step - 1);
        let placed: Vec<u64> = self.session.steps(true, 0).map(|(n, _)| n).take_while(|n| *n > after).filter(|n| *n <= step).collect();
        let mut steps: Vec<u64> = [of_ground, others.waters, others.sheets].into_iter().flatten().chain(placed).collect();
        #[cfg(feature = "native")]
        steps.extend(others.structures);
        if steps.len() > 1 {
            steps.sort_unstable();
            self.together.keep(Group { steps, label: "Mirror".into() });
        }
        self.terrain.copies.went(step, others);
        if copied.says
            && let Some(words) = words(&copied.done, &went)
        {
            self.info(words);
        }
        all.waters += went.waters;
        all.buildings += went.buildings;
        all.brushes += went.brushes;
        all.stays.append(&mut went.stays);
    }

    /// The number of the step a document has made: `now`, when it is not what
    /// it was `before`. When nothing changed for that the map's Redo did it
    /// again already, it is the step that goes with `first`.
    pub(in crate::app) fn along_step(&self, before: Option<u64>, now: Option<u64>, first: u64) -> Option<u64> {
        now.filter(|n| Some(*n) != before || self.together.join(*n, first))
    }

    /// Takes the steps `others` back where they are the last of their
    /// document. One that is not there was taken back already.
    fn along_back(&mut self, others: &Others) {
        let mut stays: Vec<&str> = Vec::new();
        #[cfg(feature = "native")]
        {
            if let Some(after) = &others.brushes
                && self.terrain_see_plates().is_ok()
                && self.blockout.doc() == Some(&**after)
                && let Err(why) = self.blockout.step(&self.tool_store(), true)
            {
                self.error(why);
            }
            if let Some(n) = others.structures {
                match last(self.structures_steps(true).map(|(n, _)| n), n) {
                    Some(true) => {
                        self.structures_step(true);
                    }
                    Some(false) => stays.push("the buildings"),
                    None => {}
                }
            }
        }
        if let Some(n) = others.sheets {
            match last(self.water.in_turn(true, 0).map(|(n, _)| n), n) {
                Some(true) => {
                    self.desk_mut().water_undo_redo(true);
                }
                Some(false) => stays.push("the rectangles of water"),
                None => {}
            }
        }
        if let Some(n) = others.waters {
            match last(self.environment_list(true, 0).map(|(n, _)| n), n) {
                Some(true) => {
                    self.environment_undo_redo(true);
                }
                Some(false) => stays.push("the water"),
                None => {}
            }
        }
        if !stays.is_empty() {
            self.info(format!("{} changed since, so what the mirror did there stays: Undo in its own tool takes it back", stays.join(" and ")));
        }
    }
}

/// Whether step `n` is the next of `steps` to undo; `None` when it is none of
/// them.
fn last(mut steps: impl Iterator<Item = u64>, n: u64) -> Option<bool> {
    steps.position(|step| step == n).map(|at| at == 0)
}

#[cfg(test)]
mod tests;
