//! A mirror of the ground stands what is on the kept half on the other half
//! as well (docs/apps/studio/ground.md, "Mirror"). The things are the level's,
//! so that is a step of the level, beside the one in the ground's own file.
//! Undo here takes the two back together, and Redo does them both again.

use ground_edit::{Op, Symmetry};
use scenario_edit::{CARRIED, HalfCopy, Halved};

use super::sheet::Sheet;
use crate::viewport::desk::DeskMut;

/// What one mirror stood on the other half.
#[derive(Clone, Copy, Debug)]
pub(super) struct Copied {
    pub half: HalfCopy,
    /// The number of the level's step.
    step: u64,
    /// The two halves of the ground were the same already, so there is no
    /// step of the ground to go with it.
    alone: bool,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Copies {
    done: Vec<Copied>,
    pub undone: Vec<Copied>,
    /// What went with the mirror whose handle is held, till it is let go.
    pub held: Option<Copied>,
}

impl Copies {
    /// Whether Undo, or Redo, has things to take back or stand again that no
    /// step of the ground goes with.
    pub fn has_alone(&self, undo: bool) -> bool {
        (if undo { &self.done } else { &self.undone }).last().is_some_and(|c| c.alone)
    }
}

/// The halves the mirror among `ops` makes.
fn half_of(ops: &[Op], swap_teams: bool) -> Option<HalfCopy> {
    ops.iter().rev().find_map(|op| match op {
        Op::Mirror(m) => Some(HalfCopy { line: m.line, turned: m.symmetry == Symmetry::HalfTurn, swap_teams }),
        _ => None,
    })
}

fn same(a: &HalfCopy, b: &HalfCopy) -> bool {
    a.line == b.line && a.turned == b.turned
}

/// The halves the last step makes, when it is a mirror.
pub(super) fn last_half(sheet: &Sheet) -> Option<HalfCopy> {
    half_of(&sheet.recipe().steps.last()?.ops, false)
}

/// What to say of `done`.
pub(super) fn words(done: &Halved) -> Option<String> {
    if *done == Halved::default() {
        return None;
    }
    let mut out = format!("{} things stand on the other half too, in place of {}", done.copied, done.taken);
    if done.left_out > 0 {
        out += &format!("; {} hill markers are left out, for the game counts 8 hills", done.left_out);
    }
    Some(out)
}

impl DeskMut<'_> {
    /// Does `ops` as one step and stands what is on the kept half of their
    /// mirror on the other half as well.
    pub(crate) fn terrain_do_halves(&mut self, name: &str, ops: Vec<Op>, swap_teams: bool) -> Result<Halved, String> {
        let half = half_of(&ops, swap_teams).ok_or("only a mirror takes things along")?;
        let steps = self.terrain_steps();
        self.terrain_do(name, ops)?;
        let alone = self.terrain_steps() == steps;
        self.terrain_copy(half, alone)
    }

    pub(super) fn terrain_steps(&self) -> usize {
        self.terrain.sheet.as_ref().map_or(0, |s| s.recipe().steps.len())
    }

    /// The same for a mirror that was just drawn.
    pub(super) fn terrain_copy_drawn(&mut self, ops: &[Op], swap_teams: bool, alone: bool) {
        let Some(half) = half_of(ops, swap_teams) else { return };
        match self.terrain_copy(half, alone) {
            Ok(done) => {
                if let Some(words) = words(&done) {
                    self.info(words);
                }
            }
            Err(why) => self.error(why),
        }
    }

    fn terrain_copy(&mut self, half: HalfCopy, alone: bool) -> Result<Halved, String> {
        let Some(sheet) = self.terrain.sheet.as_ref().filter(|_| self.session.scenario().is_some()) else { return Ok(Halved::default()) };
        let was = self.session.step_serial();
        let ground = |at: [f32; 2]| sheet.ground().at_place(at).map(|p| p.z);
        let done = self.session.copy_half(&half, &ground).map_err(|e| format!("what stands on the two halves stays as it was: {e}"))?;
        if let Some(step) = self.session.step_serial().filter(|n| Some(*n) != was) {
            self.terrain.copies.done.push(Copied { half, step, alone });
        }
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
        // What went up and down with the ground since went back with it.
        let since: Vec<(u64, bool)> =
            self.session.steps(true, 0).take_while(|(n, _)| *n >= copied.step).map(|(n, name)| (n, name == CARRIED)).collect();
        if since.last().is_none_or(|(n, _)| *n != copied.step) {
            // The level's own Undo took it back already.
            return Some(copied);
        }
        if since.iter().any(|(n, carried)| !carried && *n != copied.step) {
            self.info("the level was changed since, so what the mirror stood on the other half stays: Undo with Select in hand takes it back");
            return None;
        }
        for _ in &since {
            self.session.undo();
        }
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
        if let Some(Copied { half, alone, .. }) = copied
            && let Err(why) = self.terrain_copy(half, alone)
        {
            self.error(why);
        }
    }

    /// Undo or Redo where the next step is one of the level's alone: a mirror
    /// of ground that was the same on both halves already.
    pub(super) fn terrain_step_alone(&mut self, undo: bool) -> bool {
        let next = self.terrain.sheet.as_ref().and_then(|s| s.in_turn(undo, 0).next()).map(|(n, _)| n);
        let copies = &self.terrain.copies;
        let Some(copied) = (if undo { &copies.done } else { &copies.undone }).last().copied().filter(|c| c.alone) else { return false };
        if undo {
            if next.is_some_and(|n| n > copied.step) {
                return false;
            }
            if !self.session.steps(true, 0).any(|(n, _)| n == copied.step) {
                // The level's own Undo took it back already.
                self.terrain.copies.done.pop();
                return false;
            }
            if let Some(copied) = self.terrain_uncopy_last() {
                self.terrain.copies.undone.push(copied);
                self.info("undid Mirror of what stands on the ground");
            }
        } else {
            if next.is_some_and(|n| n < copied.step) {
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
mod tests {
    use super::*;
    use crate::app::App;
    use crate::app::shell_tests::{Temp, level_app};
    use crate::app::terrain::sheet::Recipe;
    use crate::app::terrain::{Held, Holding, ShapeTool, Stroke};
    use ground_edit::Brush;
    use scenario_edit::{BlockKind, Value};

    /// The invented map on level ground: weapons at x 0 and 10.
    fn yard(t: &Temp) -> App {
        let mut app = level_app(&t.0);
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

    fn weapons(app: &App) -> Vec<[f32; 3]> {
        let s = app.session.scenario().unwrap();
        (0..s.block(BlockKind::Weapons).len()).map(|i| s.get(BlockKind::Weapons, i, "position").unwrap().as_vec3().unwrap()).collect()
    }

    fn near(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.03)
    }

    /// Keeps what is east of x = 0.
    fn mirror(app: &mut App) {
        app.desk_mut().terrain_down([2.0, 20.0, 0.0], Held::default());
        app.desk_mut().terrain_drag([2.0, -20.0, 0.0]);
        app.desk_mut().terrain_up();
    }

    fn hill(app: &mut App, at: [f32; 2]) {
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
        mirror(&mut app);
        assert!(near(weapons(&app)[1], [-6.0, 5.0, 0.05]), "{:?}", weapons(&app));
        for which in ["start", "end"] {
            let which = crate::app::terrain::Which::from_id(which).unwrap();
            let grip = app.terrain.grips().into_iter().find(|g| g.which == which).unwrap();
            app.desk_mut().terrain_adjust(which, [0.0, grip.at[1], grip.at[2]]).unwrap();
        }
        assert_eq!(weapons(&app).len(), 2);
        assert!(near(weapons(&app)[1], [-10.0, 5.0, 0.05]), "{:?}", weapons(&app));
        let grip = app.terrain.grips()[0];
        app.desk_mut().terrain_grip(grip.which, grip.at);
        app.desk_mut().terrain_drag([5.0, grip.at[1], grip.at[2]]);
        assert!(app.desk_mut().terrain_drop());
        assert!(near(weapons(&app)[1], [-10.0, 5.0, 0.05]), "{:?}", weapons(&app));
        app.desk_mut().terrain_undo_redo(true);
        assert!(near(weapons(&app)[1], [10.0, 5.0, 0.05]), "{:?}", weapons(&app));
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
