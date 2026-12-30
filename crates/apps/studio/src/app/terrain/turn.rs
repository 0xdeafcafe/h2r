//! The ground's turn in the level's Undo while Ground or Paint is in hand
//! (docs/apps/studio/studio-flow.md, "Unsaved edits at every exit"): its steps
//! and the level's go in the order they were made (`app::map_undo`). What
//! stood on the ground goes up and down with it, which is a step of the
//! level's own. That one is no turn of its own: it goes back with the step of
//! the ground it belongs to, and comes again with it.

use super::TerrainTool;
use super::halves::Copied;
use crate::app::App;
use crate::app::shell::Page;
use crate::viewport::desk::DeskMut;
use ground_edit::Edit;

/// A step of the level that stood things on the ground as a step of the
/// ground left it.
#[derive(Clone, Copy, Debug)]
struct Carry {
    /// The number of the level's step.
    step: u64,
    /// The place of the ground's step in its file, from 1. One laid in its
    /// place has the same.
    at: usize,
    /// It was made as that step was undone, for the one made with it could
    /// not be taken back.
    back: bool,
}

/// Those of the level that is open.
#[derive(Clone, Debug, Default)]
pub(super) struct Carries(Vec<Carry>);

impl Carries {
    fn of(&self, step: u64) -> Option<&Carry> {
        self.0.iter().find(|c| c.step == step)
    }

    fn is(&self, step: Option<u64>, at: usize, back: bool) -> bool {
        step.and_then(|step| self.of(step)).is_some_and(|c| (c.at, c.back) == (at, back))
    }

    /// Another step was laid on the ground, and what was undone of it is gone:
    /// so is what went with that. `there` says which of the level's steps are
    /// not undone.
    fn laid(&mut self, there: impl Fn(u64) -> bool) {
        self.0.retain(|c| there(c.step));
        // What put things right after a step that is gone goes with no other.
        self.0.iter_mut().filter(|c| c.back).for_each(|c| c.at = usize::MAX);
    }
}

impl TerrainTool {
    /// Whether step `step` of the level goes back (`undo`), or comes again,
    /// with a step of the ground.
    fn takes_along(&self, step: u64, undo: bool) -> bool {
        if self.copies.has(step, undo) {
            return true;
        }
        let Some(carry) = self.carries.of(step) else { return false };
        let laid = self.sheet.as_ref().map_or(0, |s| s.recipe().steps.len()) >= carry.at;
        if undo { laid != carry.back } else { carry.back || !laid }
    }
}

impl DeskMut<'_> {
    /// The level's step since `before` belongs to the ground's step at `at`.
    fn terrain_note(&mut self, before: Option<u64>, at: usize, back: bool) {
        if let Some(step) = self.session.step_serial().filter(|step| Some(*step) != before) {
            self.terrain.carries.0.push(Carry { step, at, back });
        }
    }

    /// The ground has a new step, or with none (`kept`) is as it was before
    /// one that Redo has: `stand` stands things on it.
    pub(super) fn terrain_laid(&mut self, kept: bool, stand: impl FnOnce(&mut Self)) {
        if kept {
            let there: Vec<u64> = self.session.steps(true, 0).map(|(step, _)| step).collect();
            self.terrain.carries.laid(|step| there.contains(&step));
        }
        let before = self.session.step_serial();
        stand(self);
        let at = self.terrain_steps() + usize::from(!kept);
        self.terrain_note(before, at, !kept);
    }

    /// A step of the ground was undone (`undo`) or done again, and `back`
    /// takes that back. What the level did with it goes the same way. Where
    /// something newer lies over that, things are stood on the ground anew.
    pub(super) fn terrain_stepped(&mut self, back: &Edit, undo: bool) {
        let at = self.terrain_steps() + usize::from(undo);
        let mut went = false;
        while self.terrain.carries.is(self.session.step_serial(), at, !undo) && self.session.undo() {
            went = true;
        }
        if !went {
            while self.terrain.carries.is(self.session.redo_serial(), at, undo) && self.session.redo() {
                went = true;
            }
        }
        if went {
            return;
        }
        let before = self.session.step_serial();
        self.terrain_moved(back, true);
        self.terrain_note(before, at, undo);
    }
}

impl App {
    /// Whether the ground's steps are in the map's timeline: Ground, Paint or
    /// the Water tool is in hand over the World.
    pub(in crate::app) fn ground_in_turn(&self) -> bool {
        self.water_in_turn() || (self.terrain.takes_undo() && self.front_page() == Page::World)
    }

    /// Whether step `step` of the level is no turn of its own for Undo
    /// (`undo`), or Redo: it goes with a step of the ground.
    pub(in crate::app) fn goes_with_ground(&self, step: u64, undo: bool) -> bool {
        // One that only put things right after an Undo is never done again
        // alone, whatever is in hand.
        let righted = || !undo && self.terrain.carries.of(step).is_some_and(|c| c.back);
        (self.ground_in_turn() && self.terrain.takes_along(step, undo)) || righted()
    }

    /// The steps of the ground the map's Undo (`undo`), or Redo, takes, each
    /// with its number, the next one first. `made` is the number of the
    /// timeline's newest. A mirror of ground that was the same on both halves
    /// already is one, though only the level has a step for it.
    pub(in crate::app) fn ground_turns(&self, undo: bool, made: u64) -> Vec<(u64, &str)> {
        let Some(sheet) = self.terrain.sheet().filter(|_| self.ground_in_turn()) else { return Vec::new() };
        // The level's own Undo may have taken it back, with another tool.
        let there = |c: &&Copied| !c.placed || c.others.any() || self.session.steps(true, 0).any(|(step, _)| step == c.step);
        let alone = self.terrain.copies.alone(undo, made).filter(|c| !undo || there(c));
        let mut steps: Vec<(u64, &str)> = sheet.in_turn(undo, made).chain(alone.map(|c| (c.step, "Mirror"))).collect();
        steps.sort_by(|a, b| if undo { b.0.cmp(&a.0) } else { a.0.cmp(&b.0) });
        steps
    }
}

#[cfg(test)]
mod tests {
    use scenario_edit::{BlockKind, Command, Value, fixture};

    use super::super::halves::tests::{hill, near, on_ground, weapons, yard};
    use super::super::sheet::{Recipe, Step};
    use super::super::{Holding, Stroke};
    use super::*;
    use crate::app::Action;
    use crate::app::interact::asset_tag;
    use crate::app::level_file::tests::Temp as Level;
    use crate::app::shell_tests::Temp;
    use crate::viewport::scatter::Point;
    use ground_edit::{Brush, Op};

    /// Where [`on_ground`] stands the second weapon, and where the hills are.
    const AT: [f32; 2] = [10.0, 5.0];

    fn hills(app: &App) -> usize {
        app.terrain.sheet().unwrap().recipe().steps.len()
    }

    fn on(app: &App, z: f32) -> bool {
        near(weapons(app)[1], [AT[0], AT[1], z])
    }

    fn move_first(app: &mut App, x: f32) {
        let at = Value::Vec3([x, -20.0, 0.05]);
        app.session.apply(Command::set(BlockKind::Weapons, 0, "position", at)).unwrap();
    }

    /// Lays three plants of the invented level's one set.
    fn plant(app: &mut App) {
        app.sync_tags();
        let id = asset_tag(&app.tags, r"DECR:objects\test\kit").unwrap().id;
        let item = app.brush_item(id).unwrap();
        let points = [0.0, 1.0, 2.0].map(|x| Point { at: [x, 0.0, 0.0], ypr: [1.0, 0.0, 0.0], scale: 1.0, normal: [0.0, 0.0, 1.0] });
        app.brush_commit(&[item], &points, &[0; 3]).unwrap();
    }

    fn plants(app: &App) -> usize {
        app.session.plants().map_or(0, |p| p.count())
    }

    #[test]
    fn plants_laid_and_taken_off_after_a_hill_go_back_before_it() {
        let t = Level::with("turn-plants", &fixture::fixture_with_spare(*b"DECR"));
        let mut app = on_ground(t.open());
        hill(&mut app, AT);
        plant(&mut app);
        let gone = app.session.take_plants(|_, _| true).unwrap();
        assert_eq!((gone, plants(&app), hills(&app)), (3, 0, 1));

        app.terrain.holding = Holding::Coat;
        assert_eq!(app.edit_menu_text(true), "Undo Take off 3 plants");
        let names = app.edit_steps(true, 9);
        assert_eq!((names[0].as_str(), names[2].as_str()), ("Take off 3 plants", "Raise"), "{names:?}");
        app.dispatch(Action::Undo);
        assert_eq!((plants(&app), hills(&app)), (3, 1), "the plants are back, and the hill stays");
        app.dispatch(Action::Undo);
        assert_eq!((plants(&app), hills(&app)), (0, 1));
        assert_eq!(app.edit_menu_text(true), "Undo Raise");
        app.dispatch(Action::Undo);
        assert!(hills(&app) == 0 && on(&app, 0.05), "{:?}", weapons(&app));

        assert_eq!(app.edit_menu_text(false), "Redo Raise");
        app.dispatch(Action::Redo);
        assert!((plants(&app), hills(&app)) == (0, 1) && on(&app, 3.05), "{:?}", weapons(&app));
        app.dispatch(Action::Redo);
        assert_eq!((plants(&app), hills(&app)), (3, 1));
        assert_eq!(app.edit_menu_text(false), "Redo Take off 3 plants");
        app.dispatch(Action::Redo);
        assert_eq!((plants(&app), hills(&app), app.can_redo()), (0, 1, false));
    }

    #[test]
    fn a_hill_raised_after_plants_goes_back_before_them() {
        let t = Level::with("turn-hill", &fixture::fixture_with_spare(*b"DECR"));
        let mut app = on_ground(t.open());
        plant(&mut app);
        hill(&mut app, AT);
        app.dispatch(Action::Undo);
        assert!((plants(&app), hills(&app)) == (3, 0) && on(&app, 0.05), "{:?}", weapons(&app));
        app.dispatch(Action::Undo);
        assert_eq!((plants(&app), hills(&app)), (0, 0));
        assert_eq!(app.edit_steps(false, 9)[1], "Raise");
        for want in [(3, 0), (3, 1)] {
            app.dispatch(Action::Redo);
            assert_eq!((plants(&app), hills(&app)), want);
        }
        assert!(on(&app, 3.05) && !app.can_redo(), "{:?}", weapons(&app));
    }

    #[test]
    fn what_a_hill_carried_is_no_step_of_its_own() {
        let t = Temp::new("turn-carried");
        let mut app = yard(&t);
        hill(&mut app, AT);
        move_first(&mut app, -20.0);
        hill(&mut app, AT);
        assert!(on(&app, 6.05), "{:?}", weapons(&app));
        let names = app.edit_steps(true, 9);
        assert!(names.iter().all(|name| !name.contains("tand on the ground")), "{names:?}");
        // Each step takes the weapon with it, and what was moved between the
        // hills goes between them.
        let was = weapons(&app)[0];
        for (hills_left, z, moved) in [(1, 3.05, true), (1, 3.05, false), (0, 0.05, false)] {
            app.dispatch(Action::Undo);
            assert!(hills(&app) == hills_left && on(&app, z), "{hills_left}: {:?}", weapons(&app));
            assert_eq!(weapons(&app)[0] == was, moved);
        }
        for (hills_there, z, moved) in [(1, 3.05, false), (1, 3.05, true), (2, 6.05, true)] {
            app.dispatch(Action::Redo);
            assert!(hills(&app) == hills_there && on(&app, z), "{hills_there}: {:?}", weapons(&app));
            assert_eq!(weapons(&app)[0] == was, moved);
        }
        assert!(!app.can_redo());
    }

    #[test]
    fn a_hill_undone_before_another_change_is_gone_from_redo() {
        let t = Temp::new("turn-gone");
        let mut app = yard(&t);
        hill(&mut app, AT);
        app.dispatch(Action::Undo);
        assert!(app.can_redo());
        move_first(&mut app, -20.0);
        assert!(!app.can_redo(), "{:?}", app.edit_steps(false, 9));
        app.dispatch(Action::Undo);
        hill(&mut app, AT);
        assert!(!app.can_redo(), "the ground was changed since");
    }

    /// `terrain.undo` takes the ground's own step, whatever was done since.
    #[test]
    fn a_hill_undone_out_of_its_turn_takes_the_weapon_down_and_up_again() {
        let t = Temp::new("turn-out");
        let mut app = yard(&t);
        hill(&mut app, AT);
        move_first(&mut app, -20.0);
        app.desk_mut().terrain_undo_redo(true);
        assert!(hills(&app) == 0 && on(&app, 0.05), "{:?}", weapons(&app));
        app.desk_mut().terrain_undo_redo(false);
        assert!(hills(&app) == 1 && on(&app, 3.05), "{:?}", weapons(&app));
        app.dispatch(Action::Undo);
        assert!(hills(&app) == 1 && on(&app, 3.05), "the weapon that was moved goes back first");
        app.dispatch(Action::Undo);
        assert!(hills(&app) == 0 && on(&app, 0.05), "{:?}", weapons(&app));
    }

    #[test]
    fn a_hill_the_file_had_goes_back_and_comes_again_with_what_stands_on_it() {
        let t = Temp::new("turn-file");
        let mut app = yard(&t);
        let stroke = Stroke::new(Brush::Raise { by: 3.0 }, vec![AT], 4.0);
        let steps = vec![Step::new("Raise", vec![Op::Stroke(stroke)])];
        app.desk_mut().terrain_lay(Recipe { at: [-1, -1], blocks: [2, 2], z: 0.0, steps, pools: Vec::new() }).unwrap();
        for _ in 0..200 {
            app.desk_mut().terrain_tick();
        }
        let high = weapons(&app)[1][2];
        assert!(high > 3.0, "{high}");
        // It was stood there as the ground was laid, a step of the level's.
        app.session.apply(Command::set(BlockKind::Weapons, 1, "position", Value::Vec3([AT[0], AT[1], high]))).unwrap();
        app.desk_mut().terrain_undo_redo(true);
        assert!(hills(&app) == 0 && on(&app, 0.05), "{:?}", weapons(&app));
        for _ in 0..2 {
            app.dispatch(Action::Redo);
            assert!(hills(&app) == 1 && on(&app, high), "{:?}", weapons(&app));
            app.desk_mut().terrain_undo_redo(true);
            assert!(hills(&app) == 0 && on(&app, 0.05), "{:?}", weapons(&app));
        }
    }

    #[test]
    fn a_mirror_goes_back_whole_with_the_ground_in_hand() {
        let t = Temp::new("turn-mirror");
        let mut app = yard(&t);
        let was = weapons(&app);
        hill(&mut app, AT);
        super::super::halves::tests::mirror(&mut app);
        app.terrain_along();
        let both = weapons(&app);
        hill(&mut app, [-6.0, 5.0]);
        for _ in 0..3 {
            app.dispatch(Action::Undo);
            app.terrain_along();
        }
        assert_eq!((hills(&app), weapons(&app)), (0, was));
        for _ in 0..2 {
            app.dispatch(Action::Redo);
            app.terrain_along();
        }
        assert_eq!((hills(&app), weapons(&app)), (2, both));
        assert_eq!(app.edit_steps(false, 9), ["Raise"], "the hill after it is still there to do again");
    }
}
