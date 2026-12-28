//! Every way Ground shapes the land, from its own pane: each tool on a hill,
//! new country, weather and the water level. Each is one step of Undo.

use super::*;
use ground_edit::Style;

/// The far side of the hill from the eye, and what lies left and right of it.
const BEHIND: [f32; 2] = [10., 2.];
const LEFT: [f32; 2] = [1., 12.];
const RIGHT: [f32; 2] = [1., -12.];

/// Takes a tool of the pane, from its tiles or from the menu beside its name.
fn shape(w: &mut Walk<'_>, tool: ShapeTool) -> Result<()> {
    if w.app.terrain.tool != tool {
        let tile = format!("###{}", tool.id());
        if w.h.scene.find(&format!("{GROUND}>{tile}")).is_ok() {
            action(w, GROUND, &tile)?;
        } else {
            action(w, GROUND, "##ground-more")?;
            w.click(&format!("###menu-{}", tool.id()))?;
        }
    }
    ensure!(w.app.terrain.tool == tool, "the pane did not take {}", tool.name());
    Ok(())
}

fn height(app: &App, xy: [f32; 2]) -> Result<f32> {
    Ok(on(app, xy)?[2])
}

/// The heights a stroke round the hill may change, and one it never does.
fn heights(app: &App) -> Result<Vec<f32>> {
    (-10..=10).map(|n| height(app, [n as f32, BRUSH[1]])).collect()
}

fn water(app: &App) -> Option<f32> {
    app.terrain.sheet()?.ground().water()
}

fn look(app: &App) -> String {
    app.level_water().map_or_else(|| water_edit::Level::default().look, |water| water.level.look.clone())
}

fn finished(w: &mut Walk<'_>) -> Result<()> {
    w.until_for(Duration::from_secs(120), "the ground to finish", |w| !w.app.terrain.busy())
}

/// One edit of the ground with its picture, then Undo, Redo and Undo again:
/// it is one step, and the next starts from the same ground.
fn one_step(w: &mut Walk<'_>, name: &str, edit: impl FnOnce(&mut Walk<'_>) -> Result<()>) -> Result<()> {
    let before = recipe(&w.app)?;
    w.step(name, |w| {
        edit(w)?;
        clear_pointer(w)
    });
    let after = recipe(&w.app)?;
    w.step(&format!("{name}-undo"), |w| {
        ensure!(after != before, "{name} left the ground as it was");
        w.shortcut(Key::Z, false)?;
        ensure!(recipe(&w.app)? == before, "{name} was not one Undo step");
        w.shortcut(Key::Z, true)?;
        ensure!(recipe(&w.app)? == after, "Redo did not bring {name} back");
        w.shortcut(Key::Z, false)?;
        ensure!(recipe(&w.app)? == before, "{name} did not go again");
        clear_pointer(w)
    });
    Ok(())
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn shape_the_ground_with_every_tool() -> Result<()> {
    walk("landscape-shape", |run| {
        let mut w = run.open()?;
        new_ground(&mut w);
        w.step("hill", |w| {
            ground_view(w, WorldTool::Ground)?;
            let flat = height(&w.app, BRUSH)?;
            shape(w, ShapeTool::Raise)?;
            drag(w, BRUSH, DRAG)?;
            ensure!(height(&w.app, BRUSH)? > flat + 1., "Raise made no hill to work on");
            clear_pointer(w)
        });
        let (flat, top) = (height(&w.app, FAR)?, height(&w.app, BRUSH)?);

        one_step(&mut w, "dig", |w| {
            shape(w, ShapeTool::Dig)?;
            drag(w, BRUSH, DRAG)?;
            ensure!(height(&w.app, BRUSH)? < top - 0.5, "Dig did not take the hill down");
            Ok(())
        })?;
        one_step(&mut w, "smooth", |w| {
            shape(w, ShapeTool::Smooth)?;
            let before = heights(&w.app)?;
            drag(w, BRUSH, DRAG)?;
            ensure!(heights(&w.app)? != before, "Smooth changed no height");
            ensure!(height(&w.app, FAR)? == flat, "Smooth changed the distant ground");
            Ok(())
        })?;
        one_step(&mut w, "flatten-to-a-height", |w| {
            shape(w, ShapeTool::Flatten)?;
            action(w, GROUND, "###ground-level")?;
            let to = flat + 1.;
            type_number(w, GROUND, "##ground-level", &format!("{to:.1}"))?;
            ensure!(w.app.terrain.ways.level.is_some_and(|z| (z - to).abs() < 0.06), "To did not take {to:.1}");
            drag(w, BRUSH, DRAG)?;
            let now = height(&w.app, BRUSH)?;
            ensure!((now - to).abs() < (top - to).abs(), "Flatten went from {top} to {now}, away from {to}");
            Ok(())
        })?;
        one_step(&mut w, "ramp", |w| {
            shape(w, ShapeTool::Ramp)?;
            drag(w, [-10., 2.], BRUSH)?;
            let half = height(&w.app, [-4.5, 2.])?;
            ensure!(half > flat + 0.5 && half < top, "the ramp is {half} high halfway from {flat} to {top}");
            Ok(())
        })?;
        one_step(&mut w, "roughen", |w| {
            shape(w, ShapeTool::Roughen)?;
            let before = heights(&w.app)?;
            drag(w, BRUSH, DRAG)?;
            ensure!(heights(&w.app)? != before, "Roughen left the ground even");
            Ok(())
        })?;
        one_step(&mut w, "cut-out", |w| {
            shape(w, ShapeTool::CutOut)?;
            type_number(w, GROUND, "##ground-depth", "4")?;
            drag(w, BRUSH, DRAG)?;
            ensure!(height(&w.app, BRUSH)? < top - 3., "Cut out dug no trench");
            ensure!(height(&w.app, FAR)? == flat, "Cut out changed the distant ground");
            Ok(())
        })?;
        one_step(&mut w, "cliff", |w| {
            shape(w, ShapeTool::Cliff)?;
            drag(w, [-6., -10.], [10., -10.])?;
            // Drawn away from the eye, its left is towards the hill.
            let (left, right) = (height(&w.app, [2., -7.])?, height(&w.app, [2., -13.])?);
            ensure!(left > flat + 2., "the ground left of the line is {left} high");
            ensure!((right - flat).abs() < 0.1, "the ground right of the line moved to {right}");
            Ok(())
        })?;
        one_step(&mut w, "cave", |w| {
            shape(w, ShapeTool::Cave)?;
            drag(w, [-8., 2.], BEHIND)?;
            ensure!(w.app.terrain.caves().len() == 1, "the drag dug {} caves", w.app.terrain.caves().len());
            Ok(())
        })?;
        one_step(&mut w, "hole", |w| {
            shape(w, ShapeTool::Hole)?;
            dab(w, RIGHT, false)?;
            let open = w.app.terrain.sheet().is_some_and(|s| s.ground().at_place(RIGHT).is_none());
            ensure!(open, "Hole left the ground closed");
            Ok(())
        })?;
        one_step(&mut w, "pull-up", |w| {
            shape(w, ShapeTool::PullUp)?;
            drag(w, BRUSH, BEHIND)?;
            ensure!(height(&w.app, BRUSH)? > top + 0.5, "Pull up did not lift the ground");
            ensure!(height(&w.app, FAR)? == flat, "Pull up lifted the distant ground");
            Ok(())
        })?;
        one_step(&mut w, "slice-in-half", |w| {
            shape(w, ShapeTool::Slice)?;
            type_number(w, GROUND, "##ground-shift", "3")?;
            // Its left is the side of the eye.
            drag(w, [6., -10.], [6., 10.])?;
            let (moved, stays) = (height(&w.app, LEFT)?, height(&w.app, [14., 2.])?);
            ensure!((moved - flat - 3.).abs() < 0.1, "the left of the cut is {moved} high, not {}", flat + 3.);
            ensure!((stays - flat).abs() < 0.1, "the right of the cut moved to {stays}");
            Ok(())
        })?;
        one_step(&mut w, "copy-the-hill", |w| {
            shape(w, ShapeTool::Copy)?;
            let before = recipe(&w.app)?;
            dab(w, BRUSH, false)?;
            ensure!(w.app.terrain.source.is_some() && recipe(&w.app)? == before, "the first press did not only pick the ground");
            drag(w, [2., -13.], RIGHT)?;
            let copy = height(&w.app, RIGHT)?;
            ensure!(copy > flat + 1., "the copy is {copy} high, the hill {top}");
            ensure!(height(&w.app, BRUSH)? == top, "Copy changed the hill it came from");
            Ok(())
        })?;
        one_step(&mut w, "mirror", |w| {
            shape(w, ShapeTool::Mirror)?;
            drag(w, [9., -10.], [9., 10.])?;
            // The hill at 1 lands as far past the line at 9.
            let copy = height(&w.app, [17., BRUSH[1]])?;
            ensure!((copy - top).abs() < 0.3, "the mirrored hill is {copy} high, the hill {top}");
            Ok(())
        })?;
        one_step(&mut w, "new-land-and-another-one", |w| {
            shape(w, ShapeTool::Land)?;
            dab(w, RIGHT, false)?;
            finished(w)?;
            let first = recipe(&w.app)?;
            aim_ground(w, RIGHT)?;
            w.key(Key::Period)?;
            finished(w)?;
            ensure!(recipe(&w.app)? != first, "the full stop made no other land");
            Ok(())
        })?;
        w.step("lock-keeps-the-ground", |w| {
            let before = recipe(&w.app)?;
            shape(w, ShapeTool::Lock)?;
            drag(w, BRUSH, DRAG)?;
            let locked = recipe(&w.app)?;
            ensure!(locked != before, "Lock kept no step");
            shape(w, ShapeTool::Raise)?;
            drag(w, BRUSH, DRAG)?;
            ensure!(height(&w.app, BRUSH)? == top, "Raise moved ground that is locked");
            while recipe(&w.app)? != before {
                let was = recipe(&w.app)?;
                w.shortcut(Key::Z, false)?;
                ensure!(recipe(&w.app)? != was, "Undo stopped before the lock went");
            }
            clear_pointer(w)
        });
        one_step(&mut w, "mirror-as-I-go", |w| {
            shape(w, ShapeTool::Raise)?;
            action(w, GROUND, "###ground-mirror-as-i-go")?;
            let across = {
                let ground = w.app.terrain.sheet().context("no ground sheet")?.ground();
                let west = ground.at()[0] as f32 * ground_edit::sheet::SIZE as f32;
                [2. * west + ground.size()[0] - LEFT[0], LEFT[1]]
            };
            let before = height(&w.app, across)?;
            drag(w, LEFT, [LEFT[0], LEFT[1] - 1.])?;
            let both = [height(&w.app, LEFT)? - flat, height(&w.app, across)? - before];
            ensure!(both.iter().all(|by| *by > 0.5), "the two sides rose by {both:?}");
            action(w, GROUND, "###ground-mirror-as-i-go")
        })?;
        one_step(&mut w, "raise-stops-at-a-height", |w| {
            shape(w, ShapeTool::Raise)?;
            action(w, GROUND, "###ground-stop")?;
            let stop = flat + 1.;
            type_number(w, GROUND, "##ground-stop", &format!("{stop:.1}"))?;
            drag(w, LEFT, [LEFT[0], LEFT[1] - 1.])?;
            let now = height(&w.app, LEFT)?;
            ensure!(now > flat + 0.5 && now < stop + 0.06, "Raise went to {now} with Stop at {stop:.1}");
            Ok(())
        })?;
        let hill = recipe(&w.app)?;

        w.step("new-mountains", |w| {
            action(w, GROUND, "###ground-style")?;
            w.click("###menu-ground-style-4")?;
            type_number(w, GROUND, "##ground-seed", "7")?;
            action(w, GROUND, "###ground-rise")?;
            type_number(w, GROUND, "##ground-rise", "20")?;
            let ways = w.app.terrain.ways;
            ensure!((ways.style, ways.seed, ways.rise) == (Style::SnowRidges, 7, Some(20.)), "the pane took {ways:?}");
            action(w, GROUND, "###ground-new")?;
            finished(w)?;
            let ground = w.app.terrain.sheet().context("no ground sheet")?.ground();
            let ([c, r], all) = (ground.size().map(|s| (s * 2.) as usize), |c, r| ground.z(c, r));
            let every = (0..=r).step_by(8).flat_map(|r| (0..=c).step_by(8).map(move |c| [c, r]));
            let (low, high) = every.fold((f32::MAX, f32::MIN), |(low, high), [c, r]| (low.min(all(c, r)), high.max(all(c, r))));
            ensure!(high - low > 8., "the mountains rise {} units", high - low);
            clear_pointer(w)
        });
        let mountains = recipe(&w.app)?;
        terrain_history(&mut w, &hill, &mountains);
        one_step(&mut w, "wear-it-down", |w| {
            type_number(w, GROUND, "##ground-rain", "0.4")?;
            type_number(w, GROUND, "##ground-settle", "0.55")?;
            action(w, GROUND, "###ground-wear")?;
            finished(w)
        })?;
        w.step("water-level", |w| {
            action(w, GROUND, "###ground-water")?;
            ensure!(water(&w.app).is_some(), "No water did not start a level");
            let to = flat + 4.;
            type_number(w, GROUND, "##ground-water", &format!("{to:.1}"))?;
            ensure!(water(&w.app).is_some_and(|z| (z - to).abs() < 0.06), "Fills below is {:?}, not {to:.1}", water(&w.app));
            clear_pointer(w)
        });
        let filled = recipe(&w.app)?;
        w.step("water-look", |w| {
            let before = look(&w.app);
            action(w, GROUND, "###ground-water-look")?;
            w.click("###menu-ground-water-look-1")?;
            let after = look(&w.app);
            ensure!(after != before, "Look left the water {before}");
            w.shortcut(Key::Z, false)?;
            ensure!(look(&w.app) == before && recipe(&w.app)? == filled, "the look was not one Undo step");
            w.shortcut(Key::Z, true)?;
            ensure!(look(&w.app) == after, "Redo did not bring the look back");
            clear_pointer(w)
        });
        let picked = look(&w.app);
        w.step("checks", |w| {
            w.until("the ground to be checked", |w| w.app.terrain.tally().roam.is_some())?;
            let roam = w.app.terrain.tally().roam.context("nothing was checked")?;
            ensure!(roam.starts > 0, "the starter's player starts were not read");
            clear_pointer(w)
        });
        w.step("save", save_level);
        drop(w);

        let mut w = run.open()?;
        reopen_ground(&mut w);
        w.step("shape-reopened", |w| {
            ensure!(recipe(&w.app)? == filled, "the saved ground did not reopen");
            ensure!(look(&w.app) == picked, "the water reopened as {}, not {picked}", look(&w.app));
            ground_view(w, WorldTool::Ground)
        });
        Ok(())
    })
}
