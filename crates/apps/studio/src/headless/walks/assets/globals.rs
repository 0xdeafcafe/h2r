//! The globals by what each value does, and what a level is over on the
//! original Xbox (docs/apps/studio/globals-editor.md).
use game_values::areas::{Home, RUN};
use game_values::difficulty;
use game_values::limits::{Near, What};
use scenario_edit::BlockKind;

use super::*;
use crate::app::Action;
use crate::app::level_values::Reach;

const RUN_FIELD: &str = "##globals-matg-player_information[0].run_forward-field";
const ENEMIES_HIT: &str = "enemy_damage";
const LEGENDARY: usize = 3;

/// The globals of the open level, on the page of `area`.
fn globals(w: &mut Walk<'_>, area: &str) -> Result<()> {
    tag(w, *b"matg", GLOBALS)?;
    w.click(&format!("###globals-area-{area}"))?;
    ensure!(w.app.globals_area().id == area, "pressing {area} left {} in front", w.app.globals_area().id);
    Ok(())
}

fn number(w: &Walk<'_>, path: &str) -> Result<f32> {
    w.app.globals_number(Home::Globals, path, None).with_context(|| format!("no {path}"))
}

fn is(w: &Walk<'_>, path: &str, want: f32) -> Result<()> {
    let now = number(w, path)?;
    ensure!((now - want).abs() < 1e-4, "{path} is {now}, not {want}");
    Ok(())
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn running_is_faster_on_one_level_and_stays_so() -> Result<()> {
    const FASTER: f32 = 3.5;
    walk("globals-running", |run| {
        let mut w = open_level(run)?;
        let mut before = 0.0;
        w.step("movement", |w| {
            globals(w, "movement")?;
            before = number(w, RUN)?;
            ensure!((before - FASTER).abs() > 0.1, "the disc runs at {before} already");
            Ok(())
        });
        w.step("run-faster", |w| {
            edit_box(w, RUN_FIELD, "3.5")?;
            is(w, RUN, FASTER)?;
            let was = w.app.globals_was(Home::Globals, RUN, None).context("the change is not marked")?;
            ensure!(was.level, "an edit of the globals is not for this level only");
            ensure!(was.value.as_f64().is_some_and(|v| (v as f32 - before).abs() < 1e-4), "it does not say what it was");
            Ok(())
        });
        w.step("undo", |w| {
            w.shortcut(Key::Z, false)?;
            is(w, RUN, before)
        });
        w.step("redo", |w| {
            w.shortcut(Key::Z, true)?;
            is(w, RUN, FASTER)
        });
        w.step("save", |w| w.shortcut(Key::S, false));
        drop(w);

        let mut w = open_level(run)?;
        w.step("reopen", |w| {
            globals(w, "movement")?;
            is(w, RUN, FASTER)?;
            let id = w.app.globals_tag().map_err(anyhow::Error::msg)?;
            let saved = w.app.field_values(id, RUN).map_err(anyhow::Error::msg)?;
            ensure!(saved.reach == Some(Reach::Level), "the saved speed is not this level's own");
            Ok(())
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn one_difficulty_changes_alone() -> Result<()> {
    walk("globals-difficulty", |run| {
        let mut w = open_level(run)?;
        let row = difficulty::rows().find(|r| r.field == ENEMIES_HIT).context("no row for enemies hit")?;
        let mut before = [0.0; 4];
        w.step("difficulty", |w| {
            globals(w, "difficulty")?;
            before = w.app.globals_four(row).context("no difficulties")?;
            Ok(())
        });
        w.step("legendary", |w| {
            let cell = format!("##globals-four-{ENEMIES_HIT}-{}", difficulty::FOUR[LEGENDARY].1);
            edit_box(w, &cell, "2.5")?;
            let mut want = before;
            want[LEGENDARY] = 2.5;
            let now = w.app.globals_four(row).context("no difficulties")?;
            ensure!(now == want, "the row is {now:?}, not {want:?}");
            Ok(())
        });
        w.step("undo", |w| {
            w.shortcut(Key::Z, false)?;
            let now = w.app.globals_four(row).context("no difficulties")?;
            ensure!(now == before, "Undo left {now:?}");
            Ok(())
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn what_is_over_the_original_is_picked() -> Result<()> {
    walk("limits-come-back", |run| {
        let mut w = open_level(run)?;
        let come_back = |w: &mut Walk<'_>| w.app.limit_count(What::ComeBack).context("nothing comes back on this level");
        w.step("limits", |w| {
            w.app.show_limits(None);
            w.input(Step::Wait(3))?;
            w.click("###limit-come-back")?;
            let now = come_back(w)?.now.context("not counted")? as usize;
            ensure!(now > 0 && w.app.session.selection().len() == now, "the row did not pick all {now}");
            Ok(())
        });
        // Setting up: copies of one, until there are three too many. The
        // count is what is on trial here, not Duplicate.
        w.step("three-too-many", |w| {
            allow_growth(w)?;
            let most = come_back(w)?.limit.xbox;
            while come_back(w)?.now.context("not counted")? < most + 3 {
                let had = come_back(w)?.now;
                w.app.dispatch(Action::DuplicateEntry(BlockKind::NetgameEquipment, 0));
                ensure!(come_back(w)?.now > had, "no more could be added: {had:?}");
            }
            w.input(Step::Wait(3))?;
            ensure!(come_back(w)?.near() == Near::Over, "it is not told as over");
            ensure!(w.app.limit_warning(None).is_some(), "the status bar says nothing");
            Ok(())
        });
        w.step("pick-the-last", |w| {
            w.click("###limit-come-back")?;
            w.click("##limit-last")?;
            let count = come_back(w)?;
            let now = count.now.context("not counted")? as usize;
            let mut picked: Vec<_> = w.app.session.selection().iter().map(|&(_, i)| i).collect();
            picked.sort_unstable();
            ensure!(picked == [now - 3, now - 2, now - 1], "picked {picked:?} of {now}");
            Ok(())
        });
        Ok(())
    })
}
