//! Hits on a model that is only a picture: what each brings, by the game's
//! own arithmetic (docs/apps/studio/model-tab.md, "Hitting it";
//! `sim_objects::damage::section`).
//!
//! The blows are kept rather than their result, and played again on the
//! damage as it is ([`Hurt::replay`]), so a step dragged to another place
//! shows at once on a part that is already hurt.

use std::collections::BTreeMap;

use super::plan::{Plan, State, Step};

/// The least span between two steps the game divides by.
const SPAN: f32 = 1e-4;

/// How many steps a section can have: the game keeps a bit for each in a
/// word.
pub const MOST: usize = 16;

/// Something done to the model in the picture.
#[derive(Clone, Debug, PartialEq)]
pub enum Blow {
    /// Damage on a section, or on nothing in particular.
    Hit { section: Option<usize>, damage: f32 },
    /// A part as new again.
    Mend { part: String },
    /// All of it worn down until this much is left, 0 to 1.
    Left(f32),
}

/// Something a blow brought.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Came {
    pub section: usize,
    pub step: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Wear {
    /// A bit for each step that has come, or can't any more.
    taken: u32,
    /// How far to the next step, 0 to 255.
    level: u8,
    /// What its hits took off the whole.
    gave: f32,
}

/// How hurt the model is.
#[derive(Clone, Debug, PartialEq)]
pub struct Hurt {
    /// What is left of the whole, 1 to 0.
    pub whole: f32,
    pub dead: bool,
    pub destroyed: bool,
    sections: Vec<Wear>,
    states: BTreeMap<String, State>,
    /// The points whose things came off, by the section and the step that
    /// knocked them off.
    off: BTreeMap<(usize, usize), String>,
    /// What the last blow brought, in order.
    pub came: Vec<Came>,
    seed: u32,
}

impl Hurt {
    fn new(plan: &Plan) -> Self {
        Self {
            whole: 1.0,
            dead: false,
            destroyed: false,
            sections: vec![Wear::default(); plan.sections.len()],
            states: BTreeMap::new(),
            off: BTreeMap::new(),
            came: Vec::new(),
            seed: 0x004e_7408,
        }
    }

    /// The model after `blows`.
    pub fn replay(plan: &Plan, blows: &[Blow]) -> Self {
        let mut out = Self::new(plan);
        for blow in blows {
            out.came.clear();
            match blow {
                Blow::Hit { section, damage } => out.hit(plan, *section, *damage),
                Blow::Mend { part } => out.mend(plan, part),
                Blow::Left(left) => out.wear_to(plan, *left),
            }
        }
        out
    }

    /// How hurt `part` is.
    pub fn state(&self, part: &str) -> State {
        self.states.get(part).copied().unwrap_or_default()
    }

    /// Whether what is fitted to the point `marker` has come off.
    pub fn broken_off(&self, marker: &str) -> bool {
        self.off.values().any(|m| m == marker)
    }

    /// Nothing shows and nothing is gone.
    pub fn is_new(&self) -> bool {
        self.whole >= 1.0
            && self.states.is_empty()
            && self.sections.iter().all(|s| s.taken == 0 && s.level == 0)
    }

    /// What is left of a section, 1 to 0.
    pub fn left(&self, plan: &Plan, section: usize) -> f32 {
        if Some(section) == plan.whole {
            return self.whole;
        }
        let (Some(wear), Some(s)) = (self.sections.get(section), plan.sections.get(section)) else {
            return 1.0;
        };
        let (top, next) = span(&s.steps, wear.taken);
        (top - (top - next) * f32::from(wear.level) / 255.0).clamp(0.0, 1.0)
    }

    /// One draw of the game's stream, 0 to 1.
    fn draw(&mut self) -> f32 {
        self.seed = self
            .seed
            .wrapping_mul(0x0019_660d)
            .wrapping_add(0x3c6e_f35f);
        (self.seed >> 16) as f32 / 65536.0
    }

    fn hit(&mut self, plan: &Plan, section: Option<usize>, damage: f32) {
        if plan.health <= 0.0 || damage <= 0.0 {
            return;
        }
        let at = section
            .or(plan.elsewhere)
            .and_then(|i| plan.sections.get(i));
        if let Some(s) = at.filter(|s| s.share > 0.0) {
            self.step(plan, s.index, damage / (plan.health * s.share));
        }
        // A section that keeps its damage to itself leaves the whole as it was.
        if at.is_none_or(|s| !s.has("absorbs_body_damage")) {
            let took = (damage / plan.health).min(self.whole);
            self.whole -= took;
            if let Some(wear) = at.and_then(|s| self.sections.get_mut(s.index)) {
                wear.gave += took;
            }
            if self.whole <= 0.0 && !plan.flags.iter().any(|f| f == "cannot_die_from_damage") {
                self.die(plan);
            }
        }
    }

    /// `amount` of a section goes toward its next step. What is over is
    /// lost, as in the game: one hit brings one step, and any others at the
    /// same place.
    fn step(&mut self, plan: &Plan, section: usize, amount: f32) {
        let steps = &plan.sections[section].steps;
        let done = (0..steps.len()).all(|k| self.taken(section, k));
        let (top, next) = span(steps, self.sections[section].taken);
        let wear = &mut self.sections[section];
        let level = f32::from(wear.level) + amount / (top - next).max(SPAN) * 255.0;
        wear.level = level.clamp(0.0, 255.0) as u8;
        // With nothing more to come it stays used up.
        if wear.level == 255 && !done {
            wear.level = 0;
            self.take_next(plan, section, amount);
        }
    }

    fn taken(&self, section: usize, step: usize) -> bool {
        self.sections[section].taken & bit(step) != 0
    }

    /// The next step of a section and those at its place: each comes, or is
    /// passed over for good.
    fn take_next(&mut self, plan: &Plan, section: usize, amount: f32) {
        let mut first = None;
        for (k, t) in plan.sections[section].steps.iter().enumerate() {
            if self.taken(section, k) {
                continue;
            }
            if *first.get_or_insert(t.left) != t.left {
                return;
            }
            let worse = t.part.as_deref().is_none_or(|p| self.state(p) < t.state);
            let asked = (amount > t.needs) != t.has("fires_under_threshold");
            let skipped = t.skip != 0.0 && t.skip > self.draw();
            if worse && asked && !skipped && !t.has("only_on_special_death") {
                self.take(plan, t);
            } else {
                self.sections[section].taken |= bit(k);
            }
        }
    }

    fn take(&mut self, plan: &Plan, t: &Step) {
        self.sections[t.section].taken |= bit(t.index);
        self.came.push(Came {
            section: t.section,
            step: t.index,
        });
        if let Some(marker) = &t.breaks_off {
            self.off.insert((t.section, t.index), marker.clone());
        }
        if let Some(part) = &t.part {
            let now = self.states.entry(part.clone()).or_default();
            *now = (*now).max(t.state);
        }
        if t.has("kills_object") {
            self.die(plan);
        }
        if t.has("destroys_object") && !self.destroyed {
            self.destroyed = true;
            self.last_steps(plan, "takes_full_damage_when_object_destroyed");
        }
    }

    fn die(&mut self, plan: &Plan) {
        if self.dead {
            return;
        }
        self.dead = true;
        self.whole = 0.0;
        self.last_steps(plan, "takes_full_damage_when_object_dies");
    }

    /// The sections with `flag` use up what they have: every step they have
    /// at nothing left comes.
    fn last_steps(&mut self, plan: &Plan, flag: &str) {
        for s in plan.sections.iter().filter(|s| s.has(flag)) {
            for (k, t) in s.steps.iter().enumerate() {
                if self.taken(s.index, k) || t.left != 0.0 {
                    continue;
                }
                let skipped = t.skip != 0.0 && t.skip > self.draw();
                let asked = if t.has("fires_under_threshold") {
                    t.needs >= 1.0
                } else {
                    t.needs <= 1.0
                };
                if !skipped && asked && !t.has("only_on_special_death") {
                    self.take(plan, t);
                }
            }
            self.sections[s.index].level = 255;
        }
    }

    fn mend(&mut self, plan: &Plan, part: &str) {
        self.states.remove(part);
        for s in &plan.sections {
            let own = plan.part(part).and_then(|p| p.section) == Some(s.index);
            if own {
                self.off.retain(|(section, _), _| *section != s.index);
                let gave = std::mem::take(&mut self.sections[s.index]).gave;
                self.whole = (self.whole + gave).min(1.0);
            } else {
                // The steps other sections had for it can come again.
                for (k, _) in s
                    .steps
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| t.part.as_deref() == Some(part))
                {
                    self.sections[s.index].taken &= !bit(k);
                    self.off.remove(&(s.index, k));
                }
            }
        }
        if self.whole > 0.0 {
            (self.dead, self.destroyed) = (false, false);
        }
    }

    /// Everything as new, then worn evenly until `left` remains.
    fn wear_to(&mut self, plan: &Plan, left: f32) {
        let left = left.clamp(0.0, 1.0);
        let seed = self.seed;
        *self = Self::new(plan);
        self.seed = seed;
        self.whole = left;
        for s in plan
            .sections
            .iter()
            .filter(|s| s.share > 0.0 && Some(s.index) != plan.whole)
        {
            while let Some(k) = (0..s.steps.len().min(MOST)).find(|&k| !self.taken(s.index, k)) {
                if s.steps[k].left < left || left >= 1.0 {
                    break;
                }
                self.take_next(plan, s.index, 1.0 - left);
            }
            let (top, next) = span(&s.steps, self.sections[s.index].taken);
            let gone = (top - left) / (top - next).max(SPAN) * 255.0;
            self.sections[s.index].level = gone.clamp(0.0, 255.0) as u8;
        }
        if left <= 0.0 {
            self.die(plan);
        }
    }
}

fn bit(step: usize) -> u32 {
    1u32.checked_shl(step as u32).unwrap_or(0)
}

/// Where a section was at its last step and where its next one is.
fn span(steps: &[Step], taken: u32) -> (f32, f32) {
    let mut top = 1.0;
    for (k, t) in steps.iter().enumerate() {
        if taken & bit(k) == 0 {
            return (top, t.left);
        }
        top = t.left;
    }
    (top, 0.0)
}

#[cfg(test)]
#[path = "hit_tests.rs"]
mod tests;
