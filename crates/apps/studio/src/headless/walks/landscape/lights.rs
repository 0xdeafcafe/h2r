//! A light put down with the Light tool, named, made brighter and wider, and
//! copied, on a level of its own.

use super::*;
use crate::app::lighting::Row;

const SPOT: [f32; 2] = [-3., -3.];

fn picked(app: &App) -> Result<&Row> {
    app.light_picked().context("no light is picked")
}

/// How many lights are placed in the level.
fn placed(app: &App) -> usize {
    app.lighting_tool.rows.iter().filter(|row| row.placement.is_some()).count()
}

/// The picked light's strength, reach and where it fades from.
fn numbers(app: &App) -> Result<[Option<f32>; 3]> {
    let row = picked(app)?;
    Ok([row.intensity, row.radius, row.falloff])
}

fn lay(w: &mut Walk<'_>, at: [f32; 2]) -> Result<()> {
    let had = placed(&w.app);
    w.click(&point(w.project(on(&w.app, at)?)?))?;
    w.until("the new light", |w| {
        w.app.lighting_tool.said.is_some() || (placed(&w.app) == had + 1 && w.app.light_picked().is_some())
    })?;
    ensure!(w.app.lighting_tool.said.is_none(), "{:?}", w.app.lighting_tool.said);
    Ok(())
}

/// Types `words` in number `id` of the pane: it is `value` in place `n`, the
/// other two stay, and it is one Undo step.
fn change(w: &mut Walk<'_>, n: usize, id: &str, words: &str, value: f32) {
    w.step(id.trim_start_matches('#'), |w| {
        let was = numbers(&w.app)?;
        type_number(w, LIGHT, id, words)?;
        let mut want = was;
        want[n] = Some(value);
        ensure!(numbers(&w.app)? == want, "{id} gave {:?}, expected {want:?}", numbers(&w.app)?);
        w.shortcut(Key::Z, false)?;
        ensure!(numbers(&w.app)? == was, "{id} was not one Undo step");
        w.shortcut(Key::Z, true)?;
        ensure!(numbers(&w.app)? == want, "Redo did not bring {id} back");
        clear_pointer(w)
    });
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn put_down_and_change_a_light() -> Result<()> {
    walk("landscape-light", |run| {
        let mut w = run.open()?;
        new_ground(&mut w);
        w.step("point", |w| {
            ground_view(w, WorldTool::Light)?;
            w.click("tools-world>###light-kind-0")?;
            lay(w, BRUSH)?;
            ensure!(picked(&w.app)?.aim.is_none(), "a point light is aimed");
            clear_pointer(w)
        });
        w.step("name", |w| {
            action(w, LIGHT, "##light-name")?;
            w.shortcut(Key::A, false)?;
            w.input(Step::Type("stair_lamp".into()))?;
            w.key(Key::Enter)?;
            w.input(Step::Wait(3))?;
            ensure!(picked(&w.app)?.name == "stair_lamp", "the light is called {:?}", picked(&w.app)?.name);
            w.words("screen-world", "stair_lamp");
            Ok(())
        });
        for (n, id, words, value) in [(0, "##light-strength", "2", 2.), (1, "##light-reach", "6", 6.)] {
            change(&mut w, n, id, words, value);
        }
        w.step("point-fades", |w| {
            w.reveal(LIGHT, "###light-fades-all")?;
            ensure!(w.h.scene.find(&format!("{LIGHT}>##light-fades-press")).is_err(), "a point light has a number the game does not read");
            w.words(LIGHT, "Its middle");
            Ok(())
        });
        let kept = numbers(&w.app)?;
        w.step("copy-and-remove", |w| {
            let had = placed(&w.app);
            w.click("tools-world>##light-copy")?;
            w.input(Step::Wait(3))?;
            ensure!(placed(&w.app) == had + 1, "Copy did not add one light");
            w.click("tools-world>##light-delete")?;
            w.input(Step::Wait(3))?;
            ensure!(placed(&w.app) == had, "Remove did not take the copy alone");
            Ok(())
        });
        w.step("spot", |w| {
            w.click("tools-world>###light-kind-1")?;
            lay(w, SPOT)?;
            ensure!(picked(&w.app)?.aim.is_some_and(|aim| aim[2] < -0.9), "the spot does not shine down");
            clear_pointer(w)
        });
        // Only a light with a cone has a distance it fades from.
        change(&mut w, 2, "##light-fades", "1.5", 1.5);
        let lights = placed(&w.app);
        w.step("save", save_level);
        drop(w);

        let mut w = run.open()?;
        reopen_ground(&mut w);
        w.step("lights-reopened", |w| {
            ground_view(w, WorldTool::Light)?;
            ensure!(placed(&w.app) == lights, "{} lights reopened of {lights}", placed(&w.app));
            let id = w.app.lighting_tool.rows.iter().find(|row| row.name == "stair_lamp").context("the named light is gone")?.id.clone();
            action(w, LIGHT, "###light-more")?;
            action(w, LIGHT, "###light-all")?;
            action(w, LIGHT, &format!("###lights-{id}"))?;
            ensure!(numbers(&w.app)? == kept, "the light reopened as {:?}, expected {kept:?}", numbers(&w.app)?);
            Ok(())
        });
        w.step("game", |w| hand_over(w, "A named point light and a spot shine on the ground where they were put."));
        Ok(())
    })
}
