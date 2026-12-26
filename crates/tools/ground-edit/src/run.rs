//! Erosion and new ground a step at a time.
//!
//! The window asks for a step a frame or so, and shows each. It may stop
//! after any of them: what is there then is one edit, and [`Run::op`] is the
//! op that gives the same ground in one go.

use crate::edit::{Change, Edit};
use crate::erode::{Erode, Weather};
use crate::field::{Field, smooth};
use crate::op::Op;
use crate::regenerate::{RISES, Regenerate};
use crate::sheet::{Draft, Ground};
use crate::{Result, bad};

/// An op being done step by step.
#[derive(Clone, Debug)]
pub struct Run {
    op: Op,
    field: Field,
    weather: Weather,
    /// New ground's heights before and after, a pair for each moving sample.
    rises: Vec<[f64; 2]>,
    /// The water level the first step sets.
    sea: Option<i32>,
    done: u32,
    total: u32,
    edit: Edit,
}

impl Run {
    /// Begins an [`Op::Erode`] or [`Op::Regenerate`]; no other op has steps.
    /// Nothing has changed yet.
    pub fn new(ground: &Ground, op: &Op) -> Result<Run> {
        match op {
            Op::Erode(e) => Run::erode(ground, e),
            Op::Regenerate(r) => Run::regenerate(ground, r),
            _ => Err(bad("steps", "this is done in one go")),
        }
    }

    fn erode(ground: &Ground, e: &Erode) -> Result<Run> {
        let weather = e.check()?;
        let field = Field::new(ground, &e.area, f64::from(e.soft))?;
        let (op, edit) = (Op::Erode(e.clone()), Edit::default());
        Ok(Run { op, field, weather, rises: Vec::new(), sea: None, done: 0, total: e.time, edit })
    }

    fn regenerate(ground: &Ground, r: &Regenerate) -> Result<Run> {
        let steps = r.steps();
        let total = r.stop.unwrap_or(steps);
        if !(1..=steps).contains(&total) {
            return Err(bad("new ground", format!("it cannot stop after {total} steps; it takes {steps}")));
        }
        let plan = r.plan(ground)?;
        let rises = plan.start.into_iter().zip(plan.target).map(|(a, b)| [a, b]).collect();
        let (op, edit) = (Op::Regenerate(r.clone()), Edit::default());
        Ok(Run { op, field: plan.field, weather: plan.weather, rises, sea: plan.sea, done: 0, total, edit })
    }

    /// Steps done, and how many there are.
    pub fn progress(&self) -> (u32, u32) {
        (self.done, self.total)
    }

    /// Does the next step; `None` when all are done. Refused when a block
    /// would be too tall for the game, or when something else has changed the
    /// ground: it stays as the last step left it, and there are no more.
    pub fn step(&mut self, ground: &mut Ground) -> Result<Option<Change>> {
        if self.done == self.total {
            return Ok(None);
        }
        self.advance(self.done);
        let done = self.draft(ground).and_then(|draft| ground.commit(draft));
        match done {
            Ok(change) => {
                self.field.taken();
                self.edit = self.edit.then(&change.edit);
                self.done += 1;
                Ok(Some(change))
            }
            Err(e) => {
                self.total = self.done;
                Err(e)
            }
        }
    }

    /// What has been done so far, as an op; `None` before the first step.
    pub fn op(&self) -> Option<Op> {
        let mut op = self.op.clone();
        match &mut op {
            Op::Erode(e) => e.time = self.done,
            Op::Regenerate(r) => r.stop = (self.done < r.steps()).then_some(self.done),
            _ => return None,
        }
        (self.done > 0).then_some(op)
    }

    /// Stops here. All of it is one edit, for [`crate::History`].
    pub fn finish(self) -> Edit {
        self.edit
    }

    /// Gives it up and puts the ground back.
    pub fn cancel(self, ground: &mut Ground) -> Result<Change> {
        ground.replay(&self.edit.inverse())
    }

    /// Every step at once, for a ground this was begun on.
    pub(crate) fn whole(mut self, ground: &Ground) -> Result<Draft> {
        let mut visited = 0;
        for step in self.done..self.total {
            self.advance(step);
            visited += self.field.moving.len();
        }
        self.draft(ground).map(|d| Draft { visited, ..d })
    }

    fn draft(&self, ground: &Ground) -> Result<Draft> {
        let draft = self.field.draft(ground)?;
        Ok(Draft { water: self.sea.filter(|_| self.done == 0).map(Some), ..draft })
    }

    fn advance(&mut self, step: u32) {
        if self.rises.is_empty() {
            self.weather.step(&mut self.field, step);
        } else if step < RISES {
            let part = smooth(f64::from(step + 1) / f64::from(RISES));
            for (k, [from, to]) in self.rises.iter().enumerate() {
                let i = self.field.moving[k] as usize;
                let height = from + (to - from) * part * self.field.gives[i];
                self.field.put(i, height);
            }
        } else {
            self.weather.step(&mut self.field, step - RISES);
        }
    }
}
