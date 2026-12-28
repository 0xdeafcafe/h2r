//! The rows of the Water pane and of a paint layer's limits: each one typed or
//! picked, taken back and brought again, and all of them kept by a save.

use super::*;

fn waters(app: &App) -> Result<water_edit::Waters> {
    app.level_water().cloned().context("no water document")
}

/// Undo to `was`, then Redo to what `read` gives.
fn there_and_back<T: PartialEq>(w: &mut Walk<'_>, name: &str, was: &T, read: impl Fn(&App) -> Result<T>) -> Result<()> {
    let now = read(&w.app)?;
    ensure!(now != *was, "{name} changed nothing");
    w.shortcut(Key::Z, false)?;
    ensure!(read(&w.app)? == *was, "{name} was not one Undo step");
    w.shortcut(Key::Z, true)?;
    ensure!(read(&w.app)? == now, "Redo did not bring {name} back");
    Ok(())
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn change_every_row_of_the_water() -> Result<()> {
    walk("landscape-water-rows", |run| {
        let mut w = run.open()?;
        new_ground(&mut w);
        w.step("draw-sheet", |w| {
            ground_view(w, WorldTool::Water)?;
            w.click("tools-world>##water-sheet")?;
            drag(w, BRUSH, [-3., -3.])?;
            pool(&w.app)?;
            clear_pointer(w)
        });
        // Clear to, Waves, Foam at edges and Shine are the look's; Flows and
        // Towards, on the Shape tab, and Fog, under it, are the sheet's own.
        for (tab, id, words) in [
            (0, "water-clear", "3.5"),
            (0, "water-waves", "0.45"),
            (0, "water-foam", "0.35"),
            (0, "water-shine", "0.55"),
            (1, "water-flow", "1.5"),
            (1, "water-towards", "90"),
            (2, "water-fog", "7.5"),
        ] {
            w.step(id, |w| {
                action(w, WATER, &format!("###water-tab-{tab}"))?;
                let was = waters(&w.app)?;
                type_number(w, WATER, &format!("##{id}"), words)?;
                there_and_back(w, id, &was, waters)?;
                clear_pointer(w)
            });
        }
        w.step("values", |w| {
            let water = waters(&w.app)?;
            let body = pool(&w.app)?;
            let look = water.looks.iter().find(|look| look.name == body.look).context("the sheet's look is not the level's own")?;
            let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
            ensure!(near(look.clarity, 3.5) && near(look.waves.height, 0.45), "clear to {}, waves {}", look.clarity, look.waves.height);
            ensure!(near(look.foam.amount, 0.35) && near(look.shine, 0.55), "foam {}, shine {}", look.foam.amount, look.shine);
            ensure!(near(body.flow[0], 0.) && near(body.flow[1], 1.5), "it flows {:?}", body.flow);
            ensure!(near(body.under.fog, 7.5), "fog {}", body.under.fog);
            Ok(())
        });
        w.step("drown", |w| {
            let was = waters(&w.app)?;
            let to = usize::from(!pool(&w.app)?.under.drown);
            action(w, WATER, "###water-drown")?;
            w.click(&format!("###menu-water-drown-{to}"))?;
            w.input(Step::Wait(3))?;
            ensure!(pool(&w.app)?.under.drown == (to == 1), "Swim or drown stayed as it was");
            there_and_back(w, "Swim or drown", &was, waters)
        });
        w.step("save", |w| {
            save_level(w)?;
            let (at, want) = (sources(&w.app).join("water.json"), waters(&w.app)?);
            w.until("water document on disk", |_| {
                fs::read(&at).ok().and_then(|b| serde_json::from_slice::<water_edit::Waters>(&b).ok()).as_ref() == Some(&want)
            })
        });
        let saved = waters(&w.app)?;
        drop(w);

        let mut w = run.open()?;
        reopen_ground(&mut w);
        w.step("rows-reopened", |w| {
            ground_view(w, WorldTool::Water)?;
            ensure!(waters(&w.app)? == saved, "the water did not reopen as saved");
            Ok(())
        });
        Ok(())
    })
}

/// Types `words` in limit `id` of the layer. One that is not set says Any,
/// and a press on it gives it a number to type over.
fn limit(w: &mut Walk<'_>, id: &str, words: &str) -> Result<()> {
    if w.h.scene.find(&format!("{PAINT}>##{id}-press")).is_err() {
        action(w, PAINT, &format!("###{id}"))?;
        w.input(Step::Wait(3))?;
    }
    type_number(w, PAINT, &format!("##{id}"), words)
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn limit_where_a_layer_lies() -> Result<()> {
    walk("landscape-paint-limits", |run| {
        let mut w = run.open()?;
        new_ground(&mut w);
        w.step("pick-layer", |w| {
            ground_view(w, WorldTool::Paint)?;
            action(w, PAINT, "###paint-layer-1")?;
            ensure!(w.app.terrain.layer == 1, "wrong layer selected");
            Ok(())
        });
        for (id, words) in [
            ("paint-slope-0", "5"),
            ("paint-slope-1", "30"),
            ("paint-height-0", "-2"),
            ("paint-height-1", "6"),
            ("paint-height-edge", "1.5"),
            ("paint-ragged", "45"),
        ] {
            w.step(id, |w| {
                limit(w, id, words)?;
                let typed = recipe(&w.app)?;
                w.shortcut(Key::Z, false)?;
                ensure!(recipe(&w.app)? != typed, "Undo did not take back {id}");
                w.shortcut(Key::Z, true)?;
                ensure!(recipe(&w.app)? == typed, "Redo did not bring {id} back");
                clear_pointer(w)
            });
        }
        let limited = recipe(&w.app)?;
        w.step("save-and-build", build_ground);
        drop(w);

        let mut w = run.open()?;
        reopen_ground(&mut w);
        w.step("limits-reopened", |w| {
            ground_view(w, WorldTool::Paint)?;
            ensure!(recipe(&w.app)? == limited, "the layer's limits did not reopen as saved");
            Ok(())
        });
        Ok(())
    })
}
