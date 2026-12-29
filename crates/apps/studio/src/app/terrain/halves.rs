//! A mirror of the ground stands what is on the kept half on the other half
//! as well (docs/apps/studio/ground.md, "Mirror"). The things are the level's,
//! so that is a step of the level, beside the one in the ground's own file.
//! Undo here takes the two back together, and Redo does them both again.
//! Water, buildings and the block-out are documents of their own that the
//! desk does not have, so it asks ([`Ask`]) and `super::along` sees to them.

use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(feature = "native")]
use blockout_build::Document;
use ground_edit::{Op, Symmetry};
use scenario_edit::{CARRIED, HalfCopy, Halved};

use super::sheet::Sheet;
use crate::app::step_order::next_on;
use crate::viewport::desk::DeskMut;

/// What of the level goes along with a mirror when it is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Along {
    /// What is red's on the one half is blue's on the other.
    pub swap: bool,
    pub volumes: bool,
    pub squads: bool,
}

impl Along {
    pub(super) fn of(half: &HalfCopy) -> Self {
        Along { swap: half.swap_teams, volumes: half.volumes, squads: half.squads }
    }
}

/// The steps other documents made with a mirror, by their numbers.
#[derive(Clone, Debug, Default)]
pub(super) struct Others {
    pub waters: Option<u64>,
    pub sheets: Option<u64>,
    pub structures: Option<u64>,
    /// The block-out has no numbers: it is taken back while it is as this
    /// left it.
    #[cfg(feature = "native")]
    pub brushes: Option<Box<Document>>,
}

impl Others {
    pub fn any(&self) -> bool {
        #[cfg(feature = "native")]
        if self.brushes.is_some() {
            return true;
        }
        self.waters.is_some() || self.sheets.is_some() || self.structures.is_some()
    }
}

/// What the desk asks for of the documents it does not have.
#[derive(Clone, Debug)]
pub(super) enum Ask {
    /// What goes with the mirror of this number, while that is there.
    Do(u64),
    /// These steps back.
    Back(Others),
}

/// What one mirror stood on the other half.
#[derive(Clone, Debug)]
pub(super) struct Copied {
    pub half: HalfCopy,
    /// The number of the level's step, or one of its own.
    pub step: u64,
    /// The level has the step: something of its own went along.
    pub placed: bool,
    /// The two halves of the ground were the same already, so there is no
    /// step of the ground to go with it.
    pub alone: bool,
    pub done: Halved,
    pub others: Others,
    /// Whether to say what went along: not when it is only done again.
    pub says: bool,
    /// The counter's value when it was last undone.
    undone_at: u64,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Copies {
    done: Vec<Copied>,
    pub undone: Vec<Copied>,
    /// What went with the mirror whose handle is held, till it is let go.
    pub held: Option<Copied>,
    /// The oldest first.
    asks: std::collections::VecDeque<Ask>,
}

impl Copies {
    pub fn next_ask(&mut self) -> Option<Ask> {
        self.asks.pop_front()
    }

    pub fn of(&self, step: u64) -> Option<&Copied> {
        self.done.iter().rev().find(|c| c.step == step)
    }

    /// `copied` was taken back, and Redo has it.
    pub fn undid(&mut self, copied: Copied, clock: &AtomicU64) {
        self.undone.push(Copied { undone_at: clock.load(Ordering::Relaxed), ..copied });
    }

    /// Whether the level's step `step` is a mirror's, which Undo (`undo`), or
    /// Redo, takes with the ground.
    pub fn has(&self, step: u64, undo: bool) -> bool {
        (if undo { &self.done } else { &self.undone }).iter().any(|c| c.step == step)
    }

    /// Those of no step of the ground that Undo, or Redo, takes, the next one
    /// first. One that was undone before the step `made` is gone.
    pub fn alone(&self, undo: bool, made: u64) -> impl Iterator<Item = &Copied> {
        let of = if undo { &self.done } else { &self.undone };
        of.iter().rev().filter(move |c| c.alone && (undo || c.undone_at >= made))
    }

    /// `others` went with the mirror `step`. One that is of nothing at all is
    /// no step to undo.
    pub fn went(&mut self, step: u64, others: Others) {
        if let Some(c) = self.done.iter_mut().rev().find(|c| c.step == step) {
            c.others = others;
        }
        self.done.retain(|c| c.step != step || c.placed || !c.alone || c.others.any());
    }

    /// It is done in the next frame, which then has to come.
    fn ask(&mut self, ask: Ask) {
        self.asks.push_back(ask);
        crate::perf::keep_drawing("ground mirrored");
    }

    fn back(&mut self, copied: &Copied) {
        if copied.others.any() {
            self.ask(Ask::Back(copied.others.clone()));
        }
    }

    /// Whether Undo, or Redo, has things to take back or stand again that no
    /// step of the ground goes with.
    pub fn has_alone(&self, undo: bool) -> bool {
        (if undo { &self.done } else { &self.undone }).last().is_some_and(|c| c.alone)
    }
}

/// The halves the mirror among `ops` makes.
fn half_of(ops: &[Op], along: Along) -> Option<HalfCopy> {
    let Along { swap: swap_teams, volumes, squads } = along;
    ops.iter().rev().find_map(|op| match op {
        Op::Mirror(m) => Some(HalfCopy { line: m.line, turned: m.symmetry == Symmetry::HalfTurn, swap_teams, volumes, squads }),
        _ => None,
    })
}

fn same(a: &HalfCopy, b: &HalfCopy) -> bool {
    a.line == b.line && a.turned == b.turned
}

/// The halves the last step makes, when it is a mirror.
pub(super) fn last_half(sheet: &Sheet) -> Option<HalfCopy> {
    half_of(&sheet.recipe().steps.last()?.ops, Along { swap: false, volumes: false, squads: false })
}

impl DeskMut<'_> {
    /// Does `ops` as one step and stands what is on the kept half of their
    /// mirror on the other half as well.
    pub(crate) fn terrain_do_halves(&mut self, name: &str, ops: Vec<Op>, along: Along) -> Result<Halved, String> {
        let half = half_of(&ops, along).ok_or("only a mirror takes things along")?;
        let steps = self.terrain_steps();
        self.terrain_do(name, ops)?;
        let alone = self.terrain_steps() == steps;
        self.terrain_copy(half, alone, true)
    }

    pub(super) fn terrain_steps(&self) -> usize {
        self.terrain.sheet.as_ref().map_or(0, |s| s.recipe().steps.len())
    }

    /// The same for a mirror that was just drawn.
    pub(super) fn terrain_copy_drawn(&mut self, ops: &[Op], along: Along, alone: bool) {
        let Some(half) = half_of(ops, along) else { return };
        if let Err(why) = self.terrain_copy(half, alone, true) {
            self.error(why);
        }
    }

    fn terrain_copy(&mut self, half: HalfCopy, alone: bool, says: bool) -> Result<Halved, String> {
        let Some(sheet) = self.terrain.sheet.as_ref().filter(|_| self.session.scenario().is_some()) else { return Ok(Halved::default()) };
        let was = self.session.step_serial();
        let ground = |at: [f32; 2]| sheet.ground().at_place(at).map(|p| p.z);
        let done = self.session.copy_half(&half, &self.terrain.brought, &ground);
        let done = done.map_err(|e| format!("what stands on the two halves stays as it was: {e}"))?;
        let placed = self.session.step_serial().filter(|n| Some(*n) != was);
        let step = placed.unwrap_or_else(|| next_on(&self.session.step_clock()));
        let copies = &mut self.terrain.copies;
        copies.done.push(Copied { half, step, placed: placed.is_some(), alone, done, others: Others::default(), says, undone_at: 0 });
        copies.ask(Ask::Do(step));
        Ok(done)
    }

    /// Takes back what went with the mirror `half`. None when nothing did, or
    /// when the level was changed since and it stays.
    pub(super) fn terrain_uncopy(&mut self, half: Option<HalfCopy>) -> Option<Copied> {
        let half = half?;
        self.terrain.copies.done.last().filter(|c| !c.alone && same(&c.half, &half))?;
        self.terrain_uncopy_last()
    }

    fn terrain_uncopy_last(&mut self) -> Option<Copied> {
        let copied = self.terrain.copies.done.pop()?;
        if !copied.placed {
            self.terrain.copies.back(&copied);
            return Some(copied);
        }
        // What went up and down with the ground since went back with it.
        let since: Vec<(u64, bool)> =
            self.session.steps(true, 0).take_while(|(n, _)| *n >= copied.step).map(|(n, name)| (n, name == CARRIED)).collect();
        if since.last().is_none_or(|(n, _)| *n != copied.step) {
            // The level's own Undo took it back already.
            self.terrain.copies.back(&copied);
            return Some(copied);
        }
        if since.iter().any(|(n, carried)| !carried && *n != copied.step) {
            self.info("the level was changed since, so what the mirror stood on the other half stays: Undo with Select in hand takes it back");
            return None;
        }
        for _ in &since {
            self.session.undo();
        }
        self.terrain.copies.back(&copied);
        Some(copied)
    }

    /// The mirror `half` was done again: what went with it does as well.
    pub(super) fn terrain_recopy(&mut self, half: Option<HalfCopy>) {
        let Some(half) = half else { return };
        if !self.terrain.copies.undone.last().is_some_and(|c| !c.alone && same(&c.half, &half)) {
            return;
        }
        let again = self.terrain.copies.undone.pop();
        self.terrain_copy_again(again);
    }

    pub(super) fn terrain_copy_again(&mut self, copied: Option<Copied>) {
        let Some(copied) = copied else { return };
        // While nothing was done since, it is the step it was, with its
        // number: what comes after it in Redo is good still.
        let again = if copied.placed {
            self.session.redo_serial() == Some(copied.step) && self.session.redo()
        } else {
            self.session.step_serial().is_none_or(|step| step < copied.step)
        };
        if again {
            let copies = &mut self.terrain.copies;
            copies.ask(Ask::Do(copied.step));
            copies.done.push(Copied { others: Others::default(), says: false, ..copied });
            return;
        }
        if let Err(why) = self.terrain_copy(copied.half, copied.alone, false) {
            self.error(why);
        }
    }

    /// Undo or Redo where the next step is one of the level's alone: a mirror
    /// of ground that was the same on both halves already.
    pub(super) fn terrain_step_alone(&mut self, undo: bool) -> bool {
        let next = self.terrain.sheet.as_ref().and_then(|s| s.in_turn(undo, 0).next()).map(|(n, _)| n);
        let copies = &self.terrain.copies;
        let last = (if undo { &copies.done } else { &copies.undone }).last().filter(|c| c.alone);
        let Some((step, placed)) = last.map(|c| (c.step, c.placed)) else { return false };
        if undo {
            if next.is_some_and(|n| n > step) {
                return false;
            }
            if placed && !self.session.steps(true, 0).any(|(n, _)| n == step) {
                // The level's own Undo took it back already.
                let copied = self.terrain.copies.done.pop().filter(|c| c.others.any());
                let Some(copied) = copied else { return false };
                self.terrain.copies.back(&copied);
                self.terrain.copies.undid(copied, &self.session.step_clock());
                return true;
            }
            if let Some(copied) = self.terrain_uncopy_last() {
                self.terrain.copies.undid(copied, &self.session.step_clock());
                self.info("undid Mirror of what stands on the ground");
            }
        } else {
            if next.is_some_and(|n| n < step) {
                return false;
            }
            let again = self.terrain.copies.undone.pop();
            self.terrain_copy_again(again);
            self.info("redid Mirror of what stands on the ground");
        }
        true
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::app::App;
    use crate::app::shell_tests::{Temp, level_app};
    use crate::app::terrain::sheet::Recipe;
    use crate::app::terrain::{Held, Holding, ShapeTool, Stroke};
    use ground_edit::Brush;
    use scenario_edit::{BlockKind, Value};

    /// The invented map on level ground: weapons at x 0 and 10.
    pub fn yard(t: &Temp) -> App {
        on_ground(level_app(&t.0))
    }

    pub fn on_ground(mut app: App) -> App {
        // The mirror also copies the flag and scenery, growing their full blocks.
        app.dispatch(crate::app::Action::SetAllowGrowth(true));
        app.desk_mut().terrain_lay(Recipe { at: [-1, -1], blocks: [2, 2], z: 0.0, steps: Vec::new(), pools: Vec::new() }).unwrap();
        for _ in 0..200 {
            app.desk_mut().terrain_tick();
        }
        app.terrain.holding = Holding::Shape;
        app.terrain.tool = ShapeTool::Mirror;
        let at = Value::Vec3([10.0, 5.0, 0.05]);
        app.session.apply(scenario_edit::Command::set(BlockKind::Weapons, 1, "position", at)).unwrap();
        app
    }

    pub fn weapons(app: &App) -> Vec<[f32; 3]> {
        let s = app.session.scenario().unwrap();
        (0..s.block(BlockKind::Weapons).len()).map(|i| s.get(BlockKind::Weapons, i, "position").unwrap().as_vec3().unwrap()).collect()
    }

    pub fn near(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.03)
    }

    /// Keeps what is east of x = 2.
    pub fn mirror(app: &mut App) {
        app.desk_mut().terrain_down([2.0, 20.0, 0.0], Held::default());
        app.desk_mut().terrain_drag([2.0, -20.0, 0.0]);
        app.desk_mut().terrain_up();
    }

    pub fn hill(app: &mut App, at: [f32; 2]) {
        let stroke = Stroke::new(Brush::Raise { by: 3.0 }, vec![at], 4.0);
        app.desk_mut().terrain_do("Raise", vec![Op::Stroke(stroke)]).unwrap();
    }

    #[test]
    fn a_mirror_takes_what_stands_there_along_and_one_undo_takes_both_back() {
        let t = Temp::new("terrain-halves");
        let mut app = yard(&t);
        let was = weapons(&app);
        hill(&mut app, [10.0, 5.0]);
        let up = weapons(&app);
        assert!(near(up[1], [10.0, 5.0, 3.05]), "{up:?}");
        mirror(&mut app);
        let both = weapons(&app);
        assert!(both.len() == 2 && near(both[0], up[1]) && near(both[1], [-6.0, 5.0, 3.05]), "{both:?}");

        // More of the ground after it, and all of it back again.
        hill(&mut app, [-6.0, 5.0]);
        assert!(weapons(&app)[1][2] > 5.9);
        for _ in 0..2 {
            app.desk_mut().terrain_undo_redo(true);
        }
        assert!(near(weapons(&app)[0], up[0]) && near(weapons(&app)[1], up[1]), "{:?}", weapons(&app));
        app.desk_mut().terrain_undo_redo(true);
        assert!(near(weapons(&app)[1], was[1]), "{:?}", weapons(&app));
        for _ in 0..2 {
            app.desk_mut().terrain_undo_redo(false);
        }
        assert!(near(weapons(&app)[1], both[1]), "{:?}", weapons(&app));
    }

    #[test]
    fn its_handles_take_the_things_to_the_new_line_and_escape_leaves_them() {
        let t = Temp::new("terrain-halves-grip");
        let mut app = yard(&t);
        hill(&mut app, [20.0, -20.0]);
        let before = weapons(&app);
        mirror(&mut app);
        assert!(near(weapons(&app)[1], [-6.0, 5.0, 0.05]), "{:?}", weapons(&app));
        for which in ["start", "end"] {
            let which = crate::app::terrain::Which::from_id(which).unwrap();
            let grip = app.terrain.grips().into_iter().find(|g| g.which == which).unwrap();
            app.desk_mut().terrain_adjust(which, [0.0, grip.at[1], grip.at[2]]).unwrap();
        }
        let adjusted = weapons(&app);
        assert_eq!(adjusted.len(), 3);
        // The first weapon now stands on the line and is kept once.
        assert_eq!(&adjusted[..2], before.as_slice());
        assert!(near(adjusted[2], [-10.0, 5.0, 0.05]), "{adjusted:?}");
        let grip = app.terrain.grips()[0];
        app.desk_mut().terrain_grip(grip.which, grip.at);
        app.desk_mut().terrain_drag([5.0, grip.at[1], grip.at[2]]);
        assert!(app.desk_mut().terrain_drop());
        assert_eq!(weapons(&app), adjusted);
        app.desk_mut().terrain_undo_redo(true);
        assert_eq!(weapons(&app), before);
    }

    #[test]
    fn ground_that_is_the_same_on_both_halves_still_takes_things_along_and_back() {
        let t = Temp::new("terrain-halves-level");
        let mut app = yard(&t);
        let was = weapons(&app);
        mirror(&mut app);
        assert_eq!(app.terrain.sheet().unwrap().recipe().steps.len(), 0);
        let both = weapons(&app);
        assert!(near(both[1], [-6.0, 5.0, 0.05]), "{both:?}");
        assert!(app.terrain.can_undo());
        app.desk_mut().terrain_undo_redo(true);
        assert_eq!(weapons(&app), was);
        assert!(app.terrain.can_redo());
        app.desk_mut().terrain_undo_redo(false);
        assert_eq!(weapons(&app), both);

        app.desk_mut().terrain_undo_redo(true);
        app.terrain.ways.things = false;
        mirror(&mut app);
        assert_eq!(weapons(&app), was, "they stay when they are not asked for");
    }
}
