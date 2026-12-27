//! A level's ground as the tools keep it: the heights and paint
//! (`ground_edit::Ground`), and the steps that made them, which are its file
//! ([`ground_edit::recipe`]).

use std::collections::VecDeque;

use ground_edit::sheet::BlockId;
use ground_edit::{Change, Edit, Ground, History, Op, Run};
pub use ground_edit::{Recipe, Step};

/// The ground of the open level, and its Undo.
#[derive(Clone, Debug)]
pub struct Sheet {
    ground: Ground,
    recipe: Recipe,
    undone: Vec<Step>,
    history: History,
    /// Goes up with every change to the ground: what is worked out from it
    /// and kept is made again when this moved.
    rev: u64,
}

impl Sheet {
    /// `recipe`'s level ground, without its steps.
    fn bare(mut recipe: Recipe) -> Result<Sheet, String> {
        recipe.steps.clear();
        let ground = recipe.bare().map_err(|e| e.to_string())?;
        Ok(Sheet { ground, recipe, undone: Vec::new(), history: History::default(), rev: 0 })
    }

    pub fn ground(&self) -> &Ground {
        &self.ground
    }

    /// The ground, for a stroke or a run that changes it step by step and
    /// ends in [`Self::keep`].
    pub fn ground_mut(&mut self) -> &mut Ground {
        self.rev += 1;
        &mut self.ground
    }

    pub fn recipe(&self) -> &Recipe {
        &self.recipe
    }

    pub fn rev(&self) -> u64 {
        self.rev
    }

    pub fn undo_name(&self) -> Option<&str> {
        self.history.undo_name()
    }

    pub fn redo_name(&self) -> Option<&str> {
        self.history.redo_name()
    }

    /// The name of each edit Undo (`undo`), or Redo, takes, the next one
    /// first.
    pub fn names(&self, undo: bool) -> impl Iterator<Item = &str> {
        self.history.names(undo)
    }

    /// Does `ops`, all or none, without a step for them.
    pub fn attempt(&mut self, ops: &[Op]) -> Result<(Edit, Vec<BlockId>), String> {
        self.rev += 1;
        let mut whole = Edit::default();
        let mut blocks = Vec::new();
        for op in ops {
            match self.ground.apply(op) {
                Ok(change) => {
                    whole = whole.then(&change.edit);
                    blocks.extend(change.blocks);
                }
                Err(why) => {
                    self.put_back(&whole)?;
                    return Err(why.to_string());
                }
            }
        }
        blocks.sort_unstable();
        blocks.dedup();
        Ok((whole, blocks))
    }

    /// Takes back an edit that has no step.
    pub fn put_back(&mut self, edit: &Edit) -> Result<Vec<BlockId>, String> {
        self.rev += 1;
        self.ground.replay(&edit.inverse()).map(|c| c.blocks).map_err(|e| e.to_string())
    }

    /// What is on the ground already as `edit` becomes a step. False when it
    /// changed nothing, which is no step.
    pub fn keep(&mut self, step: Step, edit: Edit) -> bool {
        if edit.is_empty() {
            return false;
        }
        self.history.push(step.name.clone(), edit);
        self.recipe.steps.push(step);
        self.undone.clear();
        true
    }

    pub fn undo(&mut self) -> Result<Option<Change>, String> {
        let done = self.history.undo(&mut self.ground).map_err(|e| e.to_string())?;
        if done.is_some() {
            self.rev += 1;
            self.undone.extend(self.recipe.steps.pop());
        }
        Ok(done)
    }

    pub fn redo(&mut self) -> Result<Option<Change>, String> {
        let done = self.history.redo(&mut self.ground).map_err(|e| e.to_string())?;
        if done.is_some() {
            self.rev += 1;
            self.recipe.steps.extend(self.undone.pop());
        }
        Ok(done)
    }
}

/// A recipe being done again, a piece at a time, so a long one does not hold
/// the window.
#[derive(Clone, Debug)]
pub struct Opening {
    sheet: Sheet,
    left: VecDeque<Step>,
    total: usize,
    /// Where it is in the first of `left`.
    op: usize,
    edit: Edit,
    run: Option<Run>,
}

impl Opening {
    pub fn new(mut recipe: Recipe) -> Result<Opening, String> {
        let left: VecDeque<Step> = std::mem::take(&mut recipe.steps).into();
        let total = left.len();
        Ok(Opening { sheet: Sheet::bare(recipe)?, left, total, op: 0, edit: Edit::default(), run: None })
    }

    /// Steps done, of how many.
    pub fn progress(&self) -> (usize, usize) {
        (self.total - self.left.len(), self.total)
    }

    /// Does the next piece. True when nothing is left.
    pub fn advance(&mut self) -> Result<bool, String> {
        let at = self.total - self.left.len() + 1;
        let Some(step) = self.left.front() else { return Ok(true) };
        let said = |name: &str, why: ground_edit::Error| format!("step {at} of the ground ({name}) cannot be done again: {why}");
        match step.ops.get(self.op) {
            Some(op @ (Op::Erode(_) | Op::Regenerate(_))) => {
                let mut run = match self.run.take() {
                    Some(run) => run,
                    None => Run::new(&self.sheet.ground, op).map_err(|e| said(&step.name, e))?,
                };
                if run.step(&mut self.sheet.ground).map_err(|e| said(&step.name, e))?.is_some() {
                    self.run = Some(run);
                } else {
                    self.edit = self.edit.then(&run.finish());
                    self.op += 1;
                }
            }
            Some(op) => {
                let change = self.sheet.ground.apply(op).map_err(|e| said(&step.name, e))?;
                self.edit = self.edit.then(&change.edit);
                self.op += 1;
            }
            None => {
                let edit = std::mem::take(&mut self.edit);
                self.op = 0;
                if let Some(step) = self.left.pop_front() {
                    self.sheet.keep(step, edit);
                }
            }
        }
        Ok(self.left.is_empty())
    }

    pub fn finish(self) -> Sheet {
        self.sheet
    }
}
