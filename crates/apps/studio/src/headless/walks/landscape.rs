//! Landscape edits through the controls of a disc-backed Ground starter.

use std::{fs, path::Path, time::Duration};

use anyhow::{Context, Result, ensure};
use dear_imgui_rs::{Key, MouseButton};
use serde_json::json;

use super::{Button, OPEN, Step, Walk, gameplay::tag_view, picture::Rect, walk, world::point};
use crate::app::{App, pools::Way, terrain::ShapeTool, world_tool::WorldTool};

mod building;
mod lights;
mod rooms;
mod rows;
mod shape;
mod weather;

const MAP: &str = "walkyard";
const GROUND: &str = "##ground-pane";
const PAINT: &str = "##paint-pane";
const WATER: &str = "##water-pane";
const SKY: &str = "##sky-pane";
const FOG: &str = "##fog-pane";
const LIGHT: &str = "##light-pane";

const EYE: [f32; 3] = [-19., -3., 19.];
const AT: [f32; 3] = [0., 0., 0.];
const BRUSH: [f32; 2] = [1., 2.];
const DRAG: [f32; 2] = [1., -2.];
const FAR: [f32; 2] = [18., 18.];

fn action(w: &mut Walk<'_>, pane: &str, id: &str) -> Result<()> {
    w.reveal(pane, id)?;
    w.click(&format!("{pane}>{id}"))
}

/// Types `words` in the number `id` of a pane.
fn type_number(w: &mut Walk<'_>, pane: &str, id: &str, words: &str) -> Result<()> {
    action(w, pane, &format!("{id}-press"))?;
    w.input(Step::Type(words.into()))?;
    w.key(Key::Enter)?;
    w.input(Step::Wait(3))
}

fn take(w: &mut Walk<'_>, tool: WorldTool) -> Result<()> {
    let target = format!("strip-world>##{}", tool.id());
    if w.app.world_tool() != tool {
        w.click(&target)?;
    }
    ensure!(w.app.world_tool() == tool, "{target} did not take {tool:?}");
    Ok(())
}

fn ground_ready(w: &mut Walk<'_>) -> Result<()> {
    w.until("ground recipe and level", |w| {
        w.app.new_map_error().is_some()
            || (w.app.loading().is_none()
                && w.app.opened_package() == Some(MAP)
                && w.app.terrain.sheet().is_some()
                && !w.app.terrain.busy())
    })?;
    ensure!(w.app.new_map_error().is_none(), "{:?}", w.app.new_map_error());
    w.settled()
}

fn new_ground(w: &mut Walk<'_>) {
    w.step("new-ground-level", |w| {
        w.click("##studio-bar>##bar-new")?;
        w.click("##new-map-name")?;
        w.shortcut(Key::A, false)?;
        w.input(Step::Type(MAP.into()))?;
        w.click("###new-map-build")?;
        w.until_for(Duration::from_secs(120), "starter map build", |w| {
            w.app.new_map_error().is_some() || w.app.new_map_written().is_some()
        })?;
        ensure!(w.app.new_map_error().is_none(), "{:?}", w.app.new_map_error());
        let written = w.app.new_map_written().context("starter did not report a written map")?;
        ensure!(written.name == MAP, "starter wrote {:?}, expected {MAP}", written.name);
        ground_ready(w)
    });
}

fn reopen_ground(w: &mut Walk<'_>) {
    w.step("reopen-level-package", |w| {
        w.click(OPEN)?;
        w.click("###open-kinds-2")?;
        w.click("##here-search")?;
        w.input(Step::Type(MAP.into()))?;
        w.click(&format!("###here-package-{MAP}"))?;
        w.click("###open-selection-ok")?;
        ground_ready(w)
    });
}

fn sources(app: &App) -> std::path::PathBuf {
    content::store::maps_dir(&app.data_root()).join(MAP).join("sources").join(MAP)
}

fn recipe(app: &App) -> Result<String> {
    app.terrain.sheet().context("no ground sheet")?.recipe().text().map_err(anyhow::Error::msg)
}

fn on(app: &App, xy: [f32; 2]) -> Result<[f32; 3]> {
    app.terrain.on_ground(xy).with_context(|| format!("no ground at {xy:?}"))
}

fn clear_pointer(w: &mut Walk<'_>) -> Result<()> {
    w.input(Step::Move("2,2".into()))?;
    w.until("environment picture", |w| !w.app.pairing.environment.own.drawing())?;
    w.settled()
}

fn ground_view(w: &mut Walk<'_>, tool: WorldTool) -> Result<()> {
    take(w, tool)?;
    w.settled()?;
    w.look(EYE, AT)?;
    clear_pointer(w)
}

/// Point to the actual ground position, then give World keyboard focus.
fn aim_ground(w: &mut Walk<'_>, xy: [f32; 2]) -> Result<()> {
    let at = point(w.project(on(&w.app, xy)?)?);
    // A stationary middle click opens the World menu and takes Return.
    w.input(Step::Click(at, Button::Right))
}

fn drag(w: &mut Walk<'_>, from: [f32; 2], to: [f32; 2]) -> Result<()> {
    let from = point(w.project(on(&w.app, from)?)?);
    let to = point(w.project(on(&w.app, to)?)?);
    w.input(Step::Move(from))?;
    let gesture = w.input(Step::Down).and_then(|_| w.input(Step::Move(to)));
    let release = w.input(Step::Up);
    gesture.and(release)
}

fn dab(w: &mut Walk<'_>, xy: [f32; 2], key: bool) -> Result<()> {
    if key {
        aim_ground(w, xy)?;
        w.key(Key::Enter)
    } else {
        w.click(&point(w.project(on(&w.app, xy)?)?))
    }
}

fn raise_arrow(w: &mut Walk<'_>, name: &str) -> Result<()> {
    let block = format!("{}{name}", crate::ui::kit::overlay::BLOCK);
    let [l, t, r, b] = w.h.overlay.iter().find(|mark| mark.text == block)
        .with_context(|| format!("{name} arrow is not drawn"))?.rect;
    let [x, y] = [(l + r) * 0.5, (t + b) * 0.5];
    // Take the shaft below the tip and drag it towards the top.
    w.input(Step::Move(point([x, y + 22.])))?;
    let moved = w.input(Step::Down).and_then(|_| w.input(Step::Move(point([x, y - 10.]))));
    let release = w.input(Step::Up);
    moved.and(release)
}

/// A rectangle around a local change, calculated in the settled camera.
fn patch(w: &Walk<'_>, xy: [f32; 2], half: f32, top: f32) -> Result<Rect> {
    let [l, t, r, b] = w.view()?;
    let z = on(&w.app, xy)?[2];
    let [mut x0, mut y0, mut x1, mut y1] = [r, b, l, t];
    for x in [xy[0] - half, xy[0] + half] {
        for y in [xy[1] - half, xy[1] + half] {
            for z in [z - top, z + top] {
                let lens = w.h.studio.viewport.drawn_by.context("no drawn camera")?;
                let [u, v] = lens.project([x, y, z], (r - l) / (b - t)).context("patch behind camera")?;
                let [sx, sy] = [l + u * (r - l), t + v * (b - t)];
                (x0, y0, x1, y1) = (x0.min(sx), y0.min(sy), x1.max(sx), y1.max(sy));
            }
        }
    }
    Ok([x0, y0, x1, y1])
}

fn terrain_history(w: &mut Walk<'_>, before: &str, after: &str) {
    for (name, redo, expected) in [("undo", false, before), ("redo", true, after)] {
        w.step(name, |w| {
            w.shortcut(Key::Z, redo)?;
            ensure!(recipe(&w.app)? == expected, "{name} did not restore the expected ground recipe");
            clear_pointer(w)
        });
    }
}

fn save_level(w: &mut Walk<'_>) -> Result<()> {
    if w.app.session.is_dirty() {
        w.click("##menu-row>###menus-head-0")?;
        w.click("###menu-save")?;
        w.until("saved level", |w| !w.app.saves.busy())?;
        ensure!(!w.app.session.is_dirty(), "{:?}", w.app.status());
    }
    Ok(())
}

fn build_ground(w: &mut Walk<'_>) -> Result<()> {
    save_level(w)?;
    take(w, WorldTool::Ground)?;
    if w.h.scene.find(&format!("{GROUND}>###ground-build")).is_err() {
        action(w, GROUND, "###ground-built")?;
    }
    action(w, GROUND, "###ground-build")?;
    w.until("ground in the built map", |w| {
        w.app.new_map_error().is_some() || (w.app.new_map_running().is_none() && w.app.terrain.as_built())
    })?;
    ground_ready(w)
}

fn hand_over(w: &Walk<'_>, expect: &str) -> Result<()> {
    let data = w.app.data_root();
    let relative = Path::new("maps").join(MAP);
    let package = data.join(&relative);
    let manifest = fs::read_to_string(package.join(content::manifest::MANIFEST_FILE))?;
    let id = content::Manifest::from_toml(&manifest)?.map_id().to_string();
    let camera = w.app.session.camera();
    let eye = camera.eye();
    let [x, y, z] = w.app.sky_way_to_picked().unwrap_or_else(|| camera.forward());
    w.hand_over_from(&package, &relative, json!({
        "level": MAP,
        "package": relative,
        "map_id": id,
        "expect": expect,
        "launch": "Start h2 play with the same disc, --offline and --data pointing to this game folder. Start at the menu with an agent socket.",
        "verify": "Match the package in maps.list. Verify the gameplay basename against the result of maps.load.",
        "calls": [
            ["maps.list", {}], ["maps.load", {"map_id": id}],
            ["session.wait", {"until":{"phase":"gameplay","map_ticks":30},"timeout_ms":120000}],
            ["render.view", {"eye":eye,"yaw":y.atan2(x),"pitch":z.atan2(x.hypot(y)),"fov":65}],
            ["render.capture", {}], ["render.pick", {"x":0.5,"y":0.5}],
            ["collision.trace", {"start":[BRUSH[0], BRUSH[1], 12.], "delta":[0., 0., -24.], "flags":1}],
            ["render.view", {"reset":true}]
        ]
    }))
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn sculpt_a_hill() -> Result<()> {
    walk("landscape-sculpt", |run| {
        let mut w = run.open()?;
        new_ground(&mut w);
        w.step("raise-brush", |w| ground_view(w, WorldTool::Ground));
        let base = w.last.clone();
        let initial = on(&w.app, BRUSH)?[2];
        let outside = on(&w.app, FAR)?;
        w.step("drag-raise", |w| {
            drag(w, BRUSH, DRAG)?;
            ensure!(on(&w.app, BRUSH)?[2] > initial, "the mouse did not raise the hill");
            clear_pointer(w)
        });
        let mouse = recipe(&w.app)?;
        let raised = on(&w.app, BRUSH)?[2];
        w.step("return-raises", |w| {
            dab(w, BRUSH, true)?;
            ensure!(on(&w.app, BRUSH)?[2] > raised, "Return did not raise under the pointer");
            ensure!(on(&w.app, FAR)? == outside, "the brush changed the distant ground");
            clear_pointer(w)
        });
        let raised_twice = recipe(&w.app)?;
        w.step("hill-picture", |w| w.compare(&base, w.view()?, patch(w, BRUSH, 9., 3.)?, true));
        terrain_history(&mut w, &mouse, &raised_twice);
        w.step("save-and-build", build_ground);
        let saved = recipe(&w.app)?;
        drop(w);

        let mut w = run.open()?;
        reopen_ground(&mut w);
        w.step("hill-reopened", |w| {
            ensure!(recipe(&w.app)? == saved, "saved hill did not reopen");
            ground_view(w, WorldTool::Ground)
        });
        w.step("hill-retained", |w| w.compare(&base, w.view()?, patch(w, BRUSH, 9., 3.)?, true));
        w.step("game", |w| {
            hand_over(w, "The raised hill is drawn and solid around [1, 2]. The distant ground is unchanged.")
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn paint_a_ground_layer() -> Result<()> {
    walk("landscape-paint", |run| {
        let mut w = run.open()?;
        new_ground(&mut w);
        w.step("pick-material", |w| {
            ground_view(w, WorldTool::Paint)?;
            action(w, PAINT, "###paint-layer-1")?;
            ensure!(w.app.terrain.layer == 1, "wrong layer selected");
            clear_pointer(w)
        });
        let base = w.last.clone();
        let start = recipe(&w.app)?;
        w.step("drag-paint", |w| {
            drag(w, BRUSH, DRAG)?;
            ensure!(recipe(&w.app)? != start, "mouse stroke did not save paint");
            clear_pointer(w)
        });
        let mouse = recipe(&w.app)?;
        w.step("return-paints", |w| {
            dab(w, [-4., 4.], true)?;
            ensure!(recipe(&w.app)? != mouse, "Return did not save paint");
            clear_pointer(w)
        });
        let painted = recipe(&w.app)?;
        w.step("stamp-and-blend", |w| {
            w.click("tools-world>##stamp")?;
            dab(w, BRUSH, false)?;
            ensure!(w.app.terrain.stamp_from.is_some(), "the first click did not pick the place to copy");
            ensure!(recipe(&w.app)? == painted, "picking the place to copy changed the ground");
            dab(w, [6., 6.], false)?;
            let stamped = recipe(&w.app)?;
            ensure!(stamped.contains("copy_paint"), "Stamp did not lay the copied paint");
            aim_ground(w, [6., 6.])?;
            w.key(Key::Key4)?;
            ensure!(w.app.terrain.coat == crate::app::terrain::CoatTool::Blend, "4 did not take Blend");
            drag(w, [4., 6.], [4., 8.])?;
            ensure!(recipe(&w.app)?.contains("blend_paint"), "Blend did not save its stroke");
            w.shortcut(Key::Z, false)?;
            ensure!(recipe(&w.app)? == stamped, "Blend was not one Undo step");
            w.shortcut(Key::Z, false)?;
            ensure!(recipe(&w.app)? == painted, "Stamp was not one Undo step");
            clear_pointer(w)
        });
        w.step("layer-size-turn-and-sound", |w| {
            let layer = |w: &Walk<'_>| w.app.coat().map(|c| c.materials[1].clone()).context("no layers");
            type_number(w, PAINT, "##paint-repeat", "4")?;
            ensure!(layer(w)?.times == Some(4), "the texture size did not take");
            type_number(w, PAINT, "##paint-turn", "90")?;
            ensure!(layer(w)?.turns == 1, "the turn did not take");
            action(w, PAINT, "###paint-sound")?;
            w.click("###menu-paint-sound-3")?;
            ensure!(layer(w)?.sounds == Some(ground_edit::Kind::Snow), "Sounds like did not take");
            let name = layer(w)?.name;
            action(w, PAINT, "##paint-material-clear")?;
            ensure!(layer(w)?.name == "dev", "Clear left the material");
            for _ in 0..4 {
                w.shortcut(Key::Z, false)?;
            }
            ensure!(layer(w)?.name == name && recipe(&w.app)? == painted, "each change was not one Undo step");
            action(w, PAINT, "##paint-material-pick")?;
            w.input(Step::Type("snow".into()))?;
            w.key(Key::Enter)?;
            ensure!(layer(w)?.name != name, "Browse did not pick a material");
            w.shortcut(Key::Z, false)?;
            ensure!(recipe(&w.app)? == painted, "Browse was not one Undo step");
            clear_pointer(w)
        });
        w.step("grass-on-the-layer", |w| {
            let plants = |w: &Walk<'_>| w.app.session.plants().map_or(0, |p| p.count());
            let before = plants(w);
            action(w, PAINT, "##paint-grass-pick")?;
            w.until("disc palettes", |w| w.app.palettes.known().is_some())?;
            w.input(Step::Type("grass".into()))?;
            w.key(Key::Enter)?;
            type_number(w, PAINT, "##paint-grass-thick", "60")?;
            let grown = plants(w);
            ensure!(grown > before, "no plants grew on the layer");
            type_number(w, PAINT, "##paint-grass-thick", "30")?;
            ensure!(plants(w) < grown, "thinner grass has as many plants");
            w.shortcut(Key::Z, false)?;
            ensure!(plants(w) == grown, "thinning was not one Undo step");
            action(w, PAINT, "##paint-grass-clear")?;
            ensure!(plants(w) == before, "Clear left plants on the layer");
            w.shortcut(Key::Z, false)?;
            w.shortcut(Key::Z, false)?;
            ensure!(plants(w) == before && recipe(&w.app)? == painted, "growing was not one Undo step");
            clear_pointer(w)
        });
        w.step("paint-picture", |w| w.compare(&base, w.view()?, patch(w, BRUSH, 12., 1.)?, true));
        terrain_history(&mut w, &mouse, &painted);
        w.step("save-and-build", build_ground);
        let saved = recipe(&w.app)?;
        drop(w);

        let mut w = run.open()?;
        reopen_ground(&mut w);
        w.step("paint-reopened", |w| {
            ensure!(recipe(&w.app)? == saved, "the saved paint strokes did not reopen");
            ground_view(w, WorldTool::Paint)
        });
        w.step("paint-retained", |w| w.compare(&base, w.view()?, patch(w, BRUSH, 12., 1.)?, true));
        w.step("game", |w| {
            hand_over(
                w,
                "The painted material shows on the brush marks and supplies the expected footstep surface there.",
            )
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn erode_a_sculpted_slope() -> Result<()> {
    walk("landscape-erosion", |run| {
        let mut w = run.open()?;
        new_ground(&mut w);
        w.step("raise-slope", |w| {
            ground_view(w, WorldTool::Ground)?;
            // A steep cut guarantees material to settle even when little water reaches it.
            action(w, GROUND, "##ground-more")?;
            w.click("###menu-cut_out")?;
            ensure!(w.app.terrain.tool == ShapeTool::CutOut, "Cut out brush not selected");
            drag(w, BRUSH, DRAG)?;
            action(w, GROUND, "###erode")?;
            ensure!(w.app.terrain.tool == ShapeTool::Erode, "Erode brush not selected");
            clear_pointer(w)
        });
        let base = w.last.clone();
        let start = recipe(&w.app)?;
        let erode = |w: &mut Walk<'_>, xy, key| {
            dab(w, xy, key)?;
            w.until("erosion to finish", |w| w.app.terrain.running().is_none())?;
            clear_pointer(w)
        };
        w.step("click-erodes", |w| {
            erode(w, BRUSH, false)?;
            ensure!(recipe(&w.app)? != start, "mouse dab did not keep an erosion step");
            Ok(())
        });
        let mouse = recipe(&w.app)?;
        w.step("return-erodes", |w| {
            erode(w, DRAG, true)?;
            ensure!(recipe(&w.app)? != mouse, "Return did not keep an erosion step");
            Ok(())
        });
        let worn = recipe(&w.app)?;
        w.step("erosion-picture", |w| w.compare(&base, w.view()?, patch(w, BRUSH, 11., 4.)?, true));
        terrain_history(&mut w, &mouse, &worn);
        w.step("save-and-build", build_ground);
        let saved = recipe(&w.app)?;
        drop(w);

        let mut w = run.open()?;
        reopen_ground(&mut w);
        w.step("erosion-reopened", |w| {
            ensure!(recipe(&w.app)? == saved, "the saved erosion recipe did not reopen");
            ground_view(w, WorldTool::Ground)
        });
        w.step("erosion-retained", |w| w.compare(&base, w.view()?, patch(w, BRUSH, 11., 4.)?, true));
        w.step("game", |w| {
            hand_over(w, "The worn sides of the cut match the saved ground and collision follows the slopes.")
        });
        Ok(())
    })
}

fn pool(app: &App) -> Result<&water_edit::Body> {
    let water = app.level_water().context("no water document")?;
    ensure!(water.bodies.len() == 1, "expected one sheet, got {}", water.bodies.len());
    Ok(&water.bodies[0])
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn lay_and_raise_a_water_plane() -> Result<()> {
    walk("landscape-water", |run| {
        let mut w = run.open()?;
        new_ground(&mut w);
        w.step("raise-the-bed", |w| {
            ground_view(w, WorldTool::Ground)?;
            drag(w, BRUSH, DRAG)?;
            ground_view(w, WorldTool::Water)
        });
        let before = w.last.clone();
        let bed = on(&w.app, BRUSH)?[2];
        w.step("draw-sheet", |w| {
            w.click("tools-world>##water-sheet")?;
            drag(w, BRUSH, [-3., -3.])?;
            let height = pool(&w.app)?.shape.z().context("sheet has no height")?;
            ensure!(
                (height - bed - crate::app::pools::LIFT).abs() < 0.075,
                "sheet at {height} ignores raised ground at {bed}"
            );
            clear_pointer(w)
        });
        let laid = pool(&w.app)?.clone();
        w.step("raise-with-the-arrow", |w| {
            let before = pool(&w.app)?.shape.z().context("sheet has no height")?;
            raise_arrow(w, "water height")?;
            let after = pool(&w.app)?.shape.z().context("sheet has no height after dragging")?;
            ensure!(after > before + 0.05, "dragging the arrow did not raise water: {before} to {after}");
            clear_pointer(w)
        });
        let drawn = pool(&w.app)?.clone();
        w.step("raise-with-shift-wheel", |w| {
            aim_ground(w, BRUSH)?;
            let eye = w.app.session.camera().eye();
            w.h.hold(Key::ModShift, true);
            let raised = w.input(Step::Wheel(1.));
            w.h.hold(Key::ModShift, false);
            raised?;
            let a = drawn.shape.z().context("sheet has no height")?;
            let b = pool(&w.app)?.shape.z().context("sheet has no height")?;
            ensure!(b > a, "Shift and the wheel did not raise the sheet");
            clear_pointer(w)?;
            ensure!(w.app.session.camera().eye() == eye, "raising the sheet moved the camera");
            Ok(())
        });
        let raised = pool(&w.app)?.clone();
        w.step("sheet-picture", |w| w.compare(&before, w.view()?, patch(w, BRUSH, 8., 2.)?, true));
        w.step("undo-height", |w| {
            w.shortcut(Key::Z, false)?;
            ensure!(pool(&w.app)? == &drawn, "Undo did not take back the wheel adjustment");
            w.shortcut(Key::Z, false)?;
            ensure!(pool(&w.app)? == &laid, "Undo did not take back the arrow drag in one step");
            Ok(())
        });
        w.step("redo-height", |w| {
            w.shortcut(Key::Z, true)?;
            ensure!(pool(&w.app)? == &drawn, "Redo did not restore the arrow drag");
            w.shortcut(Key::Z, true)?;
            ensure!(pool(&w.app)? == &raised, "Redo did not raise the sheet again");
            Ok(())
        });
        w.step("mirror-and-take-a-look", |w| {
            let aim = |w: &mut Walk<'_>, xy: [f32; 2]| {
                let at = point(w.project(on(&w.app, xy)?)?);
                w.input(Step::Move(at))
            };
            let bodies = |app: &App| app.level_water().map_or_else(Vec::new, |water| water.bodies.clone());
            aim(w, BRUSH)?;
            w.key(Key::Key5)?;
            ensure!(w.app.water.pools.way == Way::Mirror, "5 did not take the mirror");
            drag(w, [2., -3.], [2., 3.])?;
            let copy = w.app.pool().cloned().context("the copy is not picked")?;
            ensure!(bodies(&w.app).len() == 2 && copy.id != raised.id, "the mirror made no copy");
            let (was, now) = (crate::app::pools::middle(&raised.shape), crate::app::pools::middle(&copy.shape));
            ensure!((was[0] + now[0] - 4.).abs() < 0.3, "the copy at {now:?} is not across the line from {was:?}");
            action(w, WATER, "###water-look-shallows")?;
            ensure!(w.app.pool().is_some_and(|b| b.look == "shallows"), "the Shallows picture did not give its look");
            w.click("tools-world>##water-eyedropper")?;
            ensure!(w.app.water.pools.way == Way::Look, "the eyedropper is not in hand");
            dab(w, [-1., -1.], false)?;
            ensure!(w.app.pool().is_some_and(|b| b.id == copy.id && b.look == raised.look), "the eyedropper did not take the first sheet's look");
            for _ in 0..3 {
                w.shortcut(Key::Z, false)?;
            }
            ensure!(bodies(&w.app) == [raised.clone()], "three Undos did not take back the look, the picture and the copy");
            aim(w, BRUSH)?;
            w.key(Key::Key1)?;
            ensure!(w.app.water.pools.way == Way::Sheet, "1 did not take Sheet");
            clear_pointer(w)
        });
        w.step("save-and-build", |w| {
            let at = sources(&w.app).join("water.json");
            w.until("water document on disk", |_| {
                fs::read(&at)
                    .ok()
                    .and_then(|b| serde_json::from_slice::<water_edit::Waters>(&b).ok())
                    .is_some_and(|doc| doc.bodies.len() == 1 && doc.bodies.first() == Some(&raised))
            })?;
            build_ground(w)
        });
        drop(w);

        let mut w = run.open()?;
        reopen_ground(&mut w);
        w.step("sheet-reopened", |w| {
            ensure!(pool(&w.app)? == &raised, "the sheet did not reopen as saved");
            ground_view(w, WorldTool::Water)
        });
        w.step("sheet-retained", |w| w.compare(&before, w.view()?, patch(w, BRUSH, 8., 2.)?, true));
        w.step("game", |w| hand_over(w, "The raised sheet is visible on the hill. Check where its shoreline meets the ground and where a player enters the water."));
        Ok(())
    })
}

fn sky(app: &App) -> Result<&sky_edit::Sky> {
    app.level_sky().context("no sky document")
}

fn skybox(w: &mut Walk<'_>) -> Result<()> {
    if w.h.scene.find("win:screen-skybox").is_err() {
        super::workspace::command(w, ">Skybox")?;
    }
    ensure!(w.h.scene.find("win:screen-skybox").is_ok(), "Skybox did not open");
    Ok(())
}

fn picture_window(w: &Walk<'_>) -> Result<Rect> {
    // Limit the comparison to the picture and leave room for its edge labels.
    let ([l, t, r, b], _) = w.h.scene.find("win:screen-skybox")?;
    Ok([l + 10., t + 30., r - 10., b - 12.])
}

fn sky_focus(w: &mut Walk<'_>) -> Result<()> {
    w.input(Step::Move("win:screen-skybox".into()))?;
    w.h.button(MouseButton::Middle, true);
    let focus = w.input(Step::Wait(1));
    w.h.button(MouseButton::Middle, false);
    focus?;
    w.input(Step::Wait(1))
}

fn wait_sky(w: &mut Walk<'_>, expected: &sky_edit::Sky) -> Result<()> {
    let at = sources(&w.app);
    w.until("saved sky document", |_| starter_map::sky::read(&at).ok().flatten().as_ref() == Some(expected))
}

fn build_sky(w: &mut Walk<'_>) -> Result<()> {
    use crate::app::environment::level_sky::Built;
    skybox(w)?;
    w.until("sky ready to build", |w| !matches!(w.app.level_sky_built(), Built::Drawing))?;
    let before = w.app.session.world_rev();
    w.click("###skybox-build")?;
    w.until("map built under this sky", |w| {
        w.app.new_map_error().is_some()
            || (w.app.new_map_running().is_none() && w.app.session.world_rev() != before && w.app.loading().is_none())
    })?;
    ensure!(w.app.new_map_error().is_none(), "{:?}", w.app.new_map_error());
    Ok(())
}

fn sky_history(w: &mut Walk<'_>, before: &sky_edit::Sky, after: &sky_edit::Sky) {
    for (name, redo, expected) in [("undo", false, before), ("redo", true, after)] {
        w.step(name, |w| {
            w.shortcut(Key::Z, redo)?;
            ensure!(sky(&w.app)? == expected, "{name} did not restore the expected sky document");
            Ok(())
        });
    }
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn set_sky_starting_hour() -> Result<()> {
    walk("landscape-sky", |run| {
        let mut w = run.open()?;
        new_ground(&mut w);
        w.step("view-the-sky", |w| {
            take(w, WorldTool::Sky)?;
            w.settled()?;
            w.look(EYE, [9., -3., 25.])?;
            clear_pointer(w)
        });
        let before = w.last.clone();
        let earlier = sky(&w.app)?.clone();
        w.step("run-and-stop-the-day", |w| {
            ensure!(!w.app.pairing.environment.playing(), "starter clock was already running");
            w.click("tools-world>##sky-run")?;
            ensure!(w.app.pairing.environment.playing(), "Run the day did not start the clock");
            let running = sky(&w.app)?.clone();
            let mut expected = earlier.clone();
            expected.day.clock = running.day.clock;
            ensure!(running == expected && running != earlier, "Run the day should change only the clock");
            action(w, SKY, "###sky-clock")?;
            w.click("###menu-sky-clock-0")?;
            ensure!(!w.app.pairing.environment.playing(), "Stands still did not stop the clock");
            w.shortcut(Key::Z, false)?;
            ensure!(sky(&w.app)? == &running, "stopping the clock joined the previous press");
            w.shortcut(Key::Z, false)?;
            ensure!(sky(&w.app)? == &earlier, "Undo lost the initial hour");
            Ok(())
        });
        w.step("click-the-clock", |w| {
            w.reveal(SKY, "##sky-day-line")?;
            let ([l, t, r, b], _) = w.h.scene.find("##sky-day-line")?;
            w.click(&point([l + 0.75 * (r - l), (t + b) * 0.5]))?;
            ensure!((sky(&w.app)?.day.hour(0.) - 18.).abs() < 0.2, "the day did not go to evening");
            Ok(())
        });
        let dusk = sky(&w.app)?.clone();
        w.step("step-the-hour", |w| {
            w.key(Key::RightArrow)?;
            ensure!(
                (sky(&w.app)?.day.hour(0.) - dusk.day.hour(0.) - 0.25).abs() < 0.01,
                "the day line did not advance"
            );
            clear_pointer(w)
        });
        let next = sky(&w.app)?.clone();
        ensure!(next != earlier, "the clock did not edit the sky");
        w.step("evening-picture", |w| w.compare_global(&before, w.view()?, true));
        sky_history(&mut w, &dusk, &next);
        w.step("save-and-build", |w| {
            wait_sky(w, &next)?;
            build_sky(w)
        });
        drop(w);

        let mut w = run.open()?;
        reopen_ground(&mut w);
        w.step("hour-reopened", |w| {
            ensure!(sky(&w.app)? == &next && w.app.level_sky_kept(), "the sky did not reopen at the saved hour");
            take(w, WorldTool::Sky)?;
            w.settled()?;
            w.look(EYE, [9., -3., 25.])?;
            clear_pointer(w)
        });
        w.step("evening-retained", |w| w.compare_global(&before, w.view()?, true));
        w.step("game", |w| {
            hand_over(w, "The level starts at the saved evening hour, with the sun and clouds at that hour.")
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn open_sky_pieces() -> Result<()> {
    walk("landscape-skybox-open", |run| {
        let mut w = run.open()?;
        new_ground(&mut w);
        w.step("open-and-cancel", |w| {
            skybox(w)?;
            let before = sky(&w.app)?.clone();
            w.click("##skybox-open")?;
            w.click("###skybox-open-cancel")?;
            ensure!(!w.app.sky_screen.window && sky(&w.app)? == &before, "Cancel changed the sky or left the window open");
            Ok(())
        });
        let before = sky(&w.app)?.clone();
        w.step("coagulation-pieces", |w| {
            w.click("##skybox-open")?;
            w.click("##skybox-open-find")?;
            w.input(Step::Type("coagulation".into()))?;
            w.until("Coagulation sky", |w| w.app.sky_looked("coagulation").is_some())?;
            w.input(Step::Wait(3))?;
            let looked = w.app.sky_looked("coagulation").context("no sky read")?.as_ref().map_err(|why| anyhow::anyhow!("{why}"))?.clone();
            let of = looked.opened.sky.layers.len();
            ensure!(of >= 2, "need two pieces to test leaving one out");
            action(w, "##skybox-open-side", &format!("###skybox-open-piece-{}", of - 1))?;
            action(w, "##skybox-open-side", "###skybox-open-light")?;
            ensure!(sky(&w.app)? == &before, "ticking a piece edited the level before Add");
            let bring = skybox::Bring { keep: Some((0..of - 1).collect()), light: false, fog: false };
            let (ops, _) = skybox::take::on_top(&looked.opened, &bring, &before)?;
            let mut expected = before.clone();
            for op in ops {
                expected.apply(&op)?;
            }
            w.click("###skybox-open-add")?;
            ensure!(sky(&w.app)? == &expected, "Add changed more than the ticked pieces");
            ensure!(expected.layers.len() == before.layers.len() + of - 1, "wrong piece count");
            ensure!(expected.layers.starts_with(&before.layers), "Add replaced a layer");
            ensure!(expected.day == before.day && expected.light == before.light && expected.fog == before.fog, "Add changed the day, light or fog");
            Ok(())
        });
        let together = sky(&w.app)?.clone();
        ensure!(together != before, "the pieces did not reach the sky");
        sky_history(&mut w, &before, &together);
        let piece = together.layers.iter().skip(before.layers.len()).rev()
            .find(|layer| matches!(layer.kind, sky_edit::Kind::Piece(_))).context("no imported mesh")?;
        let id = &piece.id;
        w.step("haze-an-imported-piece", |w| {
            action(w, "##skybox-left", &format!("###sky-layer-{id}"))?;
            ensure!(w.app.sky_picked().lead().and_then(|item| item.layer()) == Some(id.as_str()));
            let field = format!("sky-{id}-haze");
            type_number(w, "##skybox-picked", &format!("##{field}"), "0.35")?;
            let mut expected = together.clone();
            let value = sky_edit::Worth::Number { value: 0.35, range: [0., 1.], unit: "" };
            let op = expected.turn_dial(&format!("{id}.haze"), w.app.sky_hour(), value)?;
            expected.apply(&op)?;
            ensure!(sky(&w.app)? == &expected && expected != together, "haze changed another part or did not take");
            Ok(())
        });
        let hazed = sky(&w.app)?.clone();
        sky_history(&mut w, &together, &hazed);
        w.step("save-and-build", |w| {
            wait_sky(w, &hazed)?;
            build_sky(w)
        });
        drop(w);
        let mut w = run.open()?;
        reopen_ground(&mut w);
        w.step("pieces-reopened", |w| {
            ensure!(sky(&w.app)? == &hazed, "saved sky pieces did not reopen");
            skybox(w)?;
            w.until("pieces read back", |w| w.app.level_sky_reading().is_empty())
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn key_the_sun_in_skybox() -> Result<()> {
    walk("landscape-skybox-day", |run| {
        let mut w = run.open()?;
        new_ground(&mut w);
        w.step("sun-at-six", |w| {
            skybox(w)?;
            w.click("###sky-layer-clouds")?;
            action(w, "##skybox-left", "###skybox-pick-sun")?;
            ensure!(w.app.sky_sun_picked(), "Sun left Clouds picked");
            w.click("The day###skybox-foot-")?;
            w.click("pane-skybox-day>##ground-3")?;
            ensure!((w.app.sky_hour() - 18.).abs() < 0.01, "the last light sample did not set the hour");
            sky_focus(w)?;
            w.key(Key::F)?;
            let [_, up] = sky_edit::angles(sky(&w.app)?.day.sun(18.));
            ensure!((w.app.sky_screen.look[1] - up.clamp(-85., 85.)).abs() < 0.01, "F missed the sun");
            w.key(Key::Period)?;
            ensure!((w.app.sky_hour() - 18.25).abs() < 0.01, "the sky did not step a quarter hour");
            Ok(())
        });
        let before = sky(&w.app)?.clone();
        w.step("key-sun-only", |w| {
            w.key(Key::K)?;
            let after = sky(&w.app)?;
            let mut expected = before.clone();
            expected.sun = after.sun.clone();
            ensure!(after == &expected && after != &before, "K should key only the sun");
            ensure!(after.dials(18.25).iter().any(|d| d.name.starts_with("sun.") && d.keys.contains(&18.25)), "no sun key here");
            Ok(())
        });
        let keyed = sky(&w.app)?.clone();
        sky_history(&mut w, &before, &keyed);
        w.step("save-and-build", |w| {
            wait_sky(w, &keyed)?;
            build_sky(w)
        });
        drop(w);
        let mut w = run.open()?;
        reopen_ground(&mut w);
        w.step("sun-reopened", |w| {
            ensure!(sky(&w.app)? == &keyed, "the saved sun keys did not reopen");
            skybox(w)?;
            action(w, "##skybox-left", "###skybox-pick-sun")?;
            w.click("The day###skybox-foot-")
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn hide_a_moon_in_skybox() -> Result<()> {
    walk("landscape-skybox", |run| {
        let mut w = run.open()?;
        new_ground(&mut w);
        w.step("pick-the-moon", |w| {
            take(w, WorldTool::Sky)?;
            action(w, SKY, "###sky-tab-2")?;
            action(w, SKY, "###sky-start-night-under-the-ring")?;
            skybox(w)?;
            w.click("###sky-layer-moon")?;
            w.click("###skybox-face-moon")?;
            w.input(Step::Move("2,2".into()))
        });
        let shown = sky(&w.app)?.clone();
        let baseline = w.last.clone();
        w.step("hide-by-mouse", |w| {
            w.input(Step::Click("###skybox-face-moon".into(), Button::Right))?;
            w.click("##skybox-shown")?;
            if w.h.scene.find("##skybox-shown").is_ok() {
                w.key(Key::Escape)?;
            }
            ensure!(sky(&w.app)?.layer("moon").is_some_and(|m| m.hidden), "the mouse did not hide the moon");
            Ok(())
        });
        w.step("show-by-key", |w| {
            sky_focus(w)?;
            w.key(Key::H)?;
            ensure!(sky(&w.app)? == &shown, "H did not show the same moon");
            Ok(())
        });
        w.step("hide-by-key", |w| {
            w.key(Key::H)?;
            ensure!(sky(&w.app)?.layer("moon").is_some_and(|m| m.hidden), "H did not hide the moon");
            w.input(Step::Move("2,2".into()))
        });
        let hidden = sky(&w.app)?.clone();
        let hidden_picture = w.last.clone();
        w.step("moon-picture", |w| {
            let [l, t, r, b] = picture_window(w)?;
            let [x, y] = [(l + r) * 0.5, (t + b) * 0.5];
            w.compare(&baseline, [l, t, r, b], [x - 55., y - 55., x + 55., y + 55.], true)
        });
        sky_history(&mut w, &shown, &hidden);
        w.step("moon-history", |w| {
            w.click("History###skybox-right-")?;
            w.click("###skybox-history-Undo-0")?;
            ensure!(sky(&w.app)? == &shown, "History undid more than the visibility change");
            w.click("###skybox-history-Redo-0")?;
            ensure!(sky(&w.app)? == &hidden, "History did not restore the hidden moon");
            Ok(())
        });
        w.step("save-and-build", |w| {
            wait_sky(w, &hidden)?;
            build_sky(w)
        });
        drop(w);

        let mut w = run.open()?;
        reopen_ground(&mut w);
        w.step("hidden-moon-reopened", |w| {
            ensure!(sky(&w.app)? == &hidden, "the saved moon is visible again");
            skybox(w)?;
            w.click("###sky-layer-moon")?;
            w.click("###skybox-face-moon")?;
            w.input(Step::Move("2,2".into()))
        });
        w.step("hidden-moon-retained", |w| w.compare_global(&hidden_picture, picture_window(w)?, false));
        w.step("game", |w| hand_over(w, "The moon is absent while the stars, clouds and ring remain visible."));
        Ok(())
    })
}

fn cover(app: &App) -> Result<f32> {
    let sky_edit::Kind::Clouds(clouds) = &sky(app)?.layer("clouds").context("no Clouds layer")?.kind else {
        anyhow::bail!("the Clouds layer has another kind")
    };
    Ok(sky_edit::day::at(&clouds.cover, app.sky_hour()))
}

fn number(w: &mut Walk<'_>, pane: &str, id: &str, text: &str) -> Result<()> {
    action(w, pane, id)?;
    w.input(Step::Type(text.into()))?;
    w.key(Key::Enter)
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn change_the_cloud_cover() -> Result<()> {
    walk("landscape-clouds", |run| {
        let mut w = run.open()?;
        new_ground(&mut w);
        w.step("pick-sun", |w| {
            skybox(w)?;
            action(w, "##skybox-left", "###skybox-pick-sun")
        });
        let still = sky(&w.app)?.clone();
        w.step("cloud-speed", |w| {
            type_number(w, "##skybox-left", "##sky-clouds-drift", "6")?;
            let mut expected = still.clone();
            let layer = expected.layers.iter_mut().find(|l| l.id == "clouds").context("no clouds")?;
            let sky_edit::Kind::Clouds(clouds) = &mut layer.kind else { anyhow::bail!("wrong kind") };
            let speed = sky_edit::day::at(&clouds.drift, w.app.sky_hour());
            ensure!((speed * 3.048 - 6.).abs() > 0.01, "the starter already had this speed");
            let actual = sky(&w.app)?;
            let sky_edit::Kind::Clouds(changed) = &actual.layer("clouds").context("lost clouds")?.kind else { anyhow::bail!("lost sheet") };
            ensure!((sky_edit::day::at(&changed.drift, w.app.sky_hour()) * 3.048 - 6.).abs() < 0.01, "wrong speed in metres a second");
            clouds.drift = changed.drift.clone();
            ensure!(actual == &expected && w.app.sky_sun_picked(), "speed changed another field or lost the sun");
            Ok(())
        });
        let moving = sky(&w.app)?.clone();
        sky_history(&mut w, &still, &moving);
        w.step("pick-clouds", |w| {
            action(w, "##skybox-left", "###sky-cloud-edit")?;
            ensure!(w.app.sky_picked().lead().and_then(|item| item.layer()) == Some("clouds"), "Edit clouds missed the sheet");
            w.input(Step::Move("2,2".into()))
        });
        let baseline = w.last.clone();
        let start = cover(&w.app)?;
        w.step("scrub-cloud-cover", |w| {
            let target = "##sky-clouds-cover";
            w.reveal("##skybox-picked", target)?;
            let ([l, t, r, b], _) = w.h.scene.find(target)?;
            w.input(Step::Move(point([l + (r - l) * 0.25, (t + b) * 0.5])))?;
            w.input(Step::Down)?;
            let moved = w.input(Step::Move(point([r + 25., (t + b) * 0.5])));
            let released = w.input(Step::Up);
            moved.and(released)?;
            ensure!(cover(&w.app)? > start, "scrubbing did not increase cover");
            Ok(())
        });
        let mouse = sky(&w.app)?.clone();
        w.step("type-cloud-cover", |w| {
            number(w, "##skybox-picked", "##sky-clouds-cover", "0.9")?;
            ensure!((cover(&w.app)? - 0.9).abs() < 0.01, "typed cover did not apply");
            w.input(Step::Move("2,2".into()))
        });
        let cloudy = sky(&w.app)?.clone();
        w.step("cloud-picture", |w| w.compare_global(&baseline, picture_window(w)?, true));
        sky_history(&mut w, &mouse, &cloudy);
        w.step("save-and-build", |w| {
            wait_sky(w, &cloudy)?;
            build_sky(w)
        });
        drop(w);

        let mut w = run.open()?;
        reopen_ground(&mut w);
        w.step("clouds-reopened", |w| {
            ensure!(sky(&w.app)? == &cloudy, "saved cloud cover did not reopen");
            skybox(w)?;
            w.click("###sky-layer-clouds")?;
            w.input(Step::Move("2,2".into()))
        });
        w.step("clouds-retained", |w| w.compare_global(&baseline, picture_window(w)?, true));
        w.step("game", |w| {
            hand_over(w, "The built sky shows the thicker cloud cover while the day remains at the same hour.")
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn set_fog_and_low_mist() -> Result<()> {
    walk("landscape-fog", |run| {
        let mut w = run.open()?;
        new_ground(&mut w);
        w.step("view-the-valley", |w| {
            take(w, WorldTool::Fog)?;
            w.settled()?;
            w.look([-15., -8., 4.], [22., 4., 1.5])?;
            clear_pointer(w)
        });
        let baseline = w.last.clone();
        w.step("lay-marsh-mist", |w| {
            action(w, FOG, "###fog-start-marsh")?;
            ensure!(w.app.level_mist().is_some() && w.app.level_sight().is_some(), "marsh gave neither air nor mist");
            clear_pointer(w)
        });
        let marsh = sky(&w.app)?.clone();
        let mist = w.app.level_mist().context("no mist")?.clone();
        w.step("type-the-sight-distance", |w| {
            action(w, FOG, "##fog-air-options")?;
            w.click("##fog-sight")?;
            w.input(Step::Type("28".into()))?;
            w.key(Key::Enter)?;
            let far = w.app.level_sight().context("no sight distance")?.far;
            ensure!((far - 28.).abs() < 0.1, "sight distance stayed at {far}");
            ensure!(w.app.level_mist() == Some(&mist), "changing air replaced the mist document");
            if w.h.scene.find("##fog-sight").is_ok() {
                w.key(Key::Escape)?;
            }
            clear_pointer(w)
        });
        let fog = sky(&w.app)?.clone();
        w.step("mist-picture", |w| w.compare_global(&baseline, w.view()?, true));
        sky_history(&mut w, &marsh, &fog);
        w.step("raise-the-mist-by-its-arrow", |w| {
            let before = w.app.mist_now().context("no mist height")?.height;
            raise_arrow(w, "mist height")?;
            let after = w.app.mist_now().context("no mist after dragging")?.height;
            ensure!(after > before + 0.05, "dragging the arrow did not raise mist: {before} to {after}");
            ensure!(sky(&w.app)? == &fog, "moving the mist changed the air");
            clear_pointer(w)
        });
        let raised = w.app.level_mist().context("no mist after height edit")?.clone();
        w.step("undo-height", |w| {
            w.shortcut(Key::Z, false)?;
            ensure!(w.app.level_mist() == Some(&mist), "one Undo did not restore the old mist");
            Ok(())
        });
        w.step("redo-height", |w| {
            w.shortcut(Key::Z, true)?;
            ensure!(w.app.level_mist() == Some(&raised), "Redo did not restore the raised mist");
            Ok(())
        });
        w.step("the-air-takes-half-the-light", |w| {
            let id = fog.fog.first().context("no fog in the sky")?.id.clone();
            type_number(w, FOG, &format!("##sky-{id}-takes"), "0.5")?;
            let near = |app: &App| app.level_air().ramps.near.map(|r| r.colour).context("the air is clear");
            let lit = near(&w.app)?;
            ensure!(sky(&w.app)?.fog[0].takes == key_curves::Keyed::Fixed(0.5), "typing did not set how much light the air takes");
            w.reveal(FOG, "##fog-air-light-off")?;
            w.input(Step::Move(format!("{FOG}>##fog-air-light-off")))?;
            let held = w.input(Step::Down).and_then(|_| w.input(Step::Wait(2)));
            let dark = w.app.fog.dark_air;
            let release = w.input(Step::Up).and_then(|_| w.input(Step::Wait(2)));
            held.and(release)?;
            ensure!(dark && !w.app.fog.dark_air, "the light is off only while the lamp is held");
            w.shortcut(Key::Z, false)?;
            ensure!(sky(&w.app)? == &fog && near(&w.app)? != lit, "one Undo did not give the air its light again");
            clear_pointer(w)
        });
        w.step("key-what-changed", |w| {
            type_number(w, FOG, "##fog-in-sight", "9")?;
            aim_ground(w, BRUSH)?;
            w.key(Key::K)?;
            let mist = w.app.level_mist().context("no mist")?;
            ensure!(mist.sight.is_keyed(), "K put no key on how far one sees");
            ensure!(mist.height.is_keyed() == raised.height.is_keyed() && mist.colour == raised.colour, "K keyed what was not changed");
            w.shortcut(Key::Z, false)?;
            w.shortcut(Key::Z, false)?;
            ensure!(w.app.level_mist() == Some(&raised), "two Undos did not take back the key and the change");
            clear_pointer(w)
        });
        w.step("save-and-build", |w| {
            wait_sky(w, &fog)?;
            let at = sources(&w.app);
            w.until("saved mist", |_| starter_map::fog::read(&at).ok().flatten().and_then(|doc| doc.mist).as_ref() == Some(&raised))?;
            build_sky(w)
        });
        drop(w);

        let mut w = run.open()?;
        reopen_ground(&mut w);
        w.step("mist-reopened", |w| {
            ensure!(sky(&w.app)? == &fog && w.app.level_mist() == Some(&raised), "air and mist did not reopen as saved");
            take(w, WorldTool::Fog)?;
            w.settled()?;
            w.look([-15., -8., 4.], [22., 4., 1.5])?;
            clear_pointer(w)
        });
        w.step("mist-retained", |w| w.compare_global(&baseline, w.view()?, true));
        w.step("game", |w| hand_over(w, "The far bank fades into the air and low mist lies in the valley. Compare the close ground and distant bank from player height."));
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn shape_mist_in_one_place() -> Result<()> {
    let bar = |w: &mut Walk<'_>, id: &str| {
        if w.h.scene.find(&format!("tools-world>{id}")).is_err() {
            w.click("tools-world>##world-more")?;
            return w.click(id);
        }
        w.click(&format!("tools-world>{id}"))
    };
    let place = |app: &App| app.placed_mist().cloned().context("no mist is picked");
    walk("landscape-fog-area", |run| {
        let mut w = run.open()?;
        new_ground(&mut w);
        w.step("light-it-as-evolve", |w| {
            ground_view(w, WorldTool::Fog)?;
            bar(w, "###world-lighting")?;
            w.click("###menu-world-lighting-1")?;
            w.settled()?;
            ensure!(w.app.mist_off().is_none(), "mist in one place is off: {:?}", w.app.mist_off());
            Ok(())
        });
        w.step("drag-a-box", |w| {
            w.click("tools-world>##fog-box")?;
            drag(w, BRUSH, [-3., -3.])?;
            ensure!(w.app.placed_mists().len() == 1, "the drag laid no mist");
            place(&w.app).map(drop)
        });
        w.step("option-and-the-ceiling-is-the-floor", |w| {
            let hour = w.app.mist_hour();
            let laid = place(&w.app)?;
            w.h.hold(Key::ModAlt, true);
            let moved = lower_floor(w);
            w.h.hold(Key::ModAlt, false);
            moved?;
            let ([low, high], [was_low, was_high]) = (place(&w.app)?.heights(hour), laid.heights(hour));
            ensure!(low < was_low - 0.04, "Option and the ceiling's arrow left the floor at {low}");
            ensure!((high - was_high).abs() < 1e-3, "the ceiling went too, from {was_high} to {high}");
            w.shortcut(Key::Z, false)?;
            ensure!(place(&w.app)? == laid, "one Undo did not put the floor back");
            Ok(())
        });
        w.step("see-in-it-is-a-ring", |w| {
            let at = point(w.project(on(&w.app, BRUSH)?)?);
            w.input(Step::Move(at))?;
            w.reveal(FOG, "###fog-place-sight")?;
            w.input(Step::Move(format!("{FOG}>###fog-place-sight")))?;
            w.input(Step::Wait(3))?;
            let ring = w.h.overlay.iter().any(|mark| mark.text.starts_with("One sees"));
            ensure!(ring && w.app.fog.within.is_some(), "pointing at See in it drew no ring");
            let round = w.app.fog.placing.last.context("the pointer was not on the ground")?;
            ensure!((round[0] - BRUSH[0]).abs() < 0.3 && (round[1] - BRUSH[1]).abs() < 0.3, "the ring is round {round:?}");
            w.reveal(FOG, "###fog-game")?;
            w.input(Step::Move(format!("{FOG}>###fog-game")))?;
            w.input(Step::Wait(3))?;
            ensure!(w.app.fog.within.is_none(), "the ring stayed");
            clear_pointer(w)
        });
        w.step("drift-with-the-wind", |w| {
            let laid = place(&w.app)?;
            action(w, FOG, "###fog-drift-way")?;
            w.click("###menu-fog-drift-way-0")?;
            type_number(w, FOG, "##fog-drift-share", "0.5")?;
            let [towards, speed] = w.app.level_wind().context("the level has no wind")?;
            let drift = place(&w.app)?.body.drift;
            ensure!(drift.wind == Some(0.5), "it does not go with half the wind: {drift:?}");
            ensure!((drift.towards - towards).abs() < 0.01 && (drift.speed - speed * 0.5).abs() < 0.01, "it goes {drift:?} in a wind {towards}, {speed}");
            w.shortcut(Key::Z, false)?;
            w.shortcut(Key::Z, false)?;
            ensure!(place(&w.app)? == laid, "two Undos did not give it its own way again");
            clear_pointer(w)
        });
        let document = |app: &App| app.session.fog().cloned().context("missing level fog");
        let sky_before = sky(&w.app)?.clone();
        for (id, value) in [
            ("fog-soft", 0.85_f32), ("fog-edge", 0.75), ("fog-torn", 0.65),
            ("fog-takes-light", 1.65), ("fog-towards-light", 0.45), ("fog-glow", 0.25),
        ] {
            w.step(id, |w| {
                let before = document(&w.app)?;
                let mut expected = before.clone();
                let picked = expected.places.first_mut().context("the box is gone")?;
                let field = match id {
                    "fog-soft" => &mut picked.soft,
                    "fog-edge" => &mut picked.edge,
                    "fog-torn" => &mut picked.body.patches.torn,
                    "fog-takes-light" => &mut picked.body.takes,
                    "fog-towards-light" => &mut picked.body.towards,
                    "fog-glow" => &mut picked.body.glow,
                    _ => unreachable!(),
                };
                *field = if *field == value { value + 0.1 } else { value };
                let words = format!("{:.2}", *field);
                let expected = expected.rounded();
                type_number(w, FOG, &format!("##{id}"), &words)?;
                ensure!(document(&w.app)? == expected && expected != before, "{id} did not change just its own value");
                w.shortcut(Key::Z, false)?;
                ensure!(document(&w.app)? == before, "Undo lost the previous {id}");
                w.shortcut(Key::Z, true)?;
                ensure!(document(&w.app)? == expected && sky(&w.app)? == &sky_before, "Redo changed more than {id}");
                clear_pointer(w)
            });
        }
        w.step("paint-fill-clear", |w| {
            let before = document(&w.app)?;
            bar(w, "##fog-thicken")?;
            dab(w, [-1., -0.5], false)?;
            let painted = document(&w.app)?;
            let plan = place(&w.app)?.brushed.context("the stroke left no paint")?;
            let [low, high] = plan.ends();
            ensure!(high > low, "the stroke painted every point equally");
            let mut expected = before.clone();
            expected.places[0].brushed = Some(plan);
            ensure!(painted == expected, "the brush changed more than the paint");
            action(w, FOG, "###fog-fill-paint")?;
            let filled = document(&w.app)?;
            let [low, top] = place(&w.app)?.brushed.context("Fill removed the thicker paint")?.ends();
            ensure!(low == high && top == high, "Fill did not spread the thickest paint");
            action(w, FOG, "###fog-unpaint")?;
            ensure!(document(&w.app)? == before, "Clear did not restore the unpainted box");
            for expected in [&filled, &painted, &before] {
                w.shortcut(Key::Z, false)?;
                ensure!(document(&w.app)? == *expected, "Undo lost a paint step");
            }
            w.shortcut(Key::Z, true)?;
            ensure!(document(&w.app)? == painted, "Redo lost the stroke");
            clear_pointer(w)
        });
        let saved = document(&w.app)?;
        w.step("save-local-mist", |w| {
            let at = sources(&w.app);
            w.until("saved mist box", |_| starter_map::fog::read(&at).ok().flatten().as_ref() == Some(&saved))?;
            build_sky(w)
        });
        drop(w);
        let mut w = run.open()?;
        reopen_ground(&mut w);
        w.step("reopen-local-mist", |w| {
            ensure!(document(&w.app)? == saved, "the painted box did not reopen as saved");
            ensure!(sky(&w.app)? == &sky_before, "editing the box changed the sky");
            ground_view(w, WorldTool::Fog)
        });
        Ok(())
    })
}

/// Drags the ceiling's arrow of the picked mist down a little.
fn lower_floor(w: &mut Walk<'_>) -> Result<()> {
    let block = format!("{}mist ceiling", crate::ui::kit::overlay::BLOCK);
    let [l, t, r, b] = w.h.overlay.iter().find(|mark| mark.text == block).context("the ceiling's arrow is not drawn")?.rect;
    let [x, y] = [(l + r) * 0.5, (t + b) * 0.5];
    w.input(Step::Move(point([x, y])))?;
    let moved = w.input(Step::Down).and_then(|_| w.input(Step::Move(point([x, y + 24.]))));
    let release = w.input(Step::Up);
    moved.and(release)
}

fn palette(
    w: &mut Walk<'_>,
    palette: level_palettes::Palette,
    eligible: impl Fn(&level_palettes::Entry) -> bool,
) -> Result<String> {
    use level_palettes::{Filter, Palette, Within};
    w.until("disc palettes", |w| w.app.palettes.known().is_some())?;
    let n = 1 + Palette::ALL.iter().position(|p| *p == palette).context("unknown palette")?;
    action(w, PAINT, "###paint-palette")?;
    // The full palette list has a search.
    w.input(Step::Type(palette.title().into()))?;
    w.click(&format!("###menu-paint-palette-{n}"))?;
    let filter = Filter { within: Within::One(palette), ..Filter::default() };
    let catalogue = w.app.palettes.known().context("no disc catalogue")?;
    let id = catalogue
        .entries
        .iter()
        .filter(|entry| filter.takes(entry) && eligible(entry))
        .map(level_palettes::Entry::id)
        .find(|id| w.h.scene.find(&format!("###{}", id)).is_ok())
        .context("no visible placeable entry in the palette")?;
    action(w, PAINT, &format!("###{id}"))?;
    ensure!(w.app.terrain.picked.ids == [id.as_str()], "{id} did not reach the brush");
    Ok(id)
}

fn scenery(app: &App) -> usize {
    app.session.scenario().map_or(0, |s| s.block(scenario_edit::BlockKind::Scenery).len())
}

fn grass(app: &App) -> usize {
    app.session.plants().map_or(0, |plants| plants.count())
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC), level-view and extracted levels in H2_TAGS"]
fn paint_rocks_and_plants() -> Result<()> {
    use level_palettes::{Palette, Route};
    walk("landscape-things", |run| {
        let mut w = run.open()?;
        // A tree of another level is copied out of the levels' tags.
        tag_view(&w.app.tags_root())?;
        new_ground(&mut w);
        w.step("things-brush", |w| {
            ground_view(w, WorldTool::Paint)?;
            if !w.app.paints_things() {
                w.click("tools-world>##paint-other-brush")?;
            }
            ensure!(w.app.paints_things(), "Paint things did not take the brush");
            Ok(())
        });
        let baseline = w.last.clone();
        let (mut rock, mut tree) = (String::new(), String::new());
        w.step("rock-mouse", |w| {
            rock = palette(w, Palette::Rocks, |e| matches!(e.route(|_, _| false), Route::Structure(_)))?;
            drag(w, BRUSH, DRAG)?;
            ensure!(w.app.place_tools.rocks.waiting() > 0, "rock stroke laid nothing");
            Ok(())
        });
        let rocks = w.app.place_tools.rocks.waiting();
        w.step("rock-undo-redo", |w| {
            w.shortcut(Key::Z, false)?;
            ensure!(w.app.place_tools.rocks.waiting() == 0, "Undo did not take the rocks up");
            w.shortcut(Key::Z, true)?;
            ensure!(w.app.place_tools.rocks.waiting() == rocks, "Redo did not lay the same rocks");
            Ok(())
        });
        let plant_at = [-6., 6.];
        let planted_before = scenery(&w.app);
        w.step("plant-keyboard", |w| {
            action(w, PAINT, &format!("##on-{rock}-trail"))?;
            w.app.start_index();
            w.app.wait_index();
            ensure!(w.app.index_now().is_some(), "the other levels' tags were not read: {}", w.app.index_status());
            tree = palette(w, Palette::Plants, |e| matches!(e.route(|_, _| false), Route::Bring { group: "scen", .. }))?;
            dab(w, plant_at, true)?;
            ensure!(scenery(&w.app) > planted_before, "Return laid no scenery plants");
            clear_pointer(w)
        });
        let planted = scenery(&w.app);
        w.step("plant-undo-redo", |w| {
            w.shortcut(Key::Z, false)?;
            ensure!(scenery(&w.app) == planted_before, "Undo did not take the plants up");
            w.shortcut(Key::Z, true)?;
            ensure!(scenery(&w.app) == planted, "Redo did not place the same plants");
            Ok(())
        });
        w.step("grass-keyboard", |w| {
            action(w, PAINT, &format!("##on-{tree}-trail"))?;
            palette(w, Palette::Cover, |e| matches!(e.route(|_, _| false), Route::Bring { group: "DECR", .. }))?;
            dab(w, [6., 6.], true)?;
            ensure!(grass(&w.app) > 0, "Return laid no grass");
            clear_pointer(w)
        });
        let sown = grass(&w.app);
        let built = |app: &App| app.structures_placed(MAP).map(|p| p.placed.len());
        let before = built(&w.app)?;
        w.step("save-and-build-rocks", |w| {
            action(w, PAINT, "###paint-rocks-build")?;
            w.until("rocks built into level", |w| {
                w.app.new_map_error().is_some()
                    || (!w.app.place_tools.rocks.building() && w.app.place_tools.rocks.waiting() == 0)
            })?;
            ground_ready(w)?;
            ensure!(built(&w.app)? == before + rocks, "rock placements were lost in the build");
            ensure!(scenery(&w.app) == planted && grass(&w.app) == sown, "the build lost the saved plants");
            ground_view(w, WorldTool::Paint)
        });
        w.step("things-picture", |w| w.compare(&baseline, w.view()?, patch(w, BRUSH, 16., 5.)?, true));
        drop(w);

        let mut w = run.open()?;
        reopen_ground(&mut w);
        w.step("things-reopened", |w| {
            ensure!(built(&w.app)? == before + rocks && scenery(&w.app) == planted && grass(&w.app) == sown, "rocks or plants did not reopen");
            ground_view(w, WorldTool::Paint)
        });
        w.step("things-retained", |w| w.compare(&baseline, w.view()?, patch(w, BRUSH, 16., 5.)?, true));
        w.step("game", |w| hand_over(w, "The plants are visible and the rocks are solid beside the brush marks. Check that their feet meet the ground."));
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC), level-view and h2 for the offline bake"]
fn bake_one_area() -> Result<()> {
    walk("landscape-bake", |run| {
        let mut w = run.open()?;
        new_ground(&mut w);
        w.step("unbaked-level", |w| ground_view(w, WorldTool::Light));
        let baseline = w.last.clone();
        w.step("bake-fast", |w| {
            action(w, LIGHT, "###light-bake-settings")?;
            action(w, LIGHT, "###light-tier")?;
            w.click("###menu-light-tier-0")?;
            ensure!(w.app.light_bake.pick_tier == 0, "Fast bake was not selected");
            action(w, LIGHT, "###light-bake-area")?;
            w.until("offline light bake", |w| w.app.light_bake.last().is_some() && !w.app.light_bake.queue.active())?;
            let job = w.app.light_bake.last().context("no light bake ran")?.job;
            let status = w.app.light_bake_status(job).map_err(anyhow::Error::msg)?;
            ensure!(status.state == "success", "{status:?}");
            let bundles = w.app.lightmaps_on_disk(MAP);
            ensure!(bundles.len() == 1 && bundles[0].bsp == 0 && bundles[0].bytes > 0, "no baked bundle for Area 1");
            w.reveal(LIGHT, "###light-area-preview")?;
            clear_pointer(w)
        });
        w.step("baked-live-picture", |w| w.compare_global(&baseline, w.view()?, true));
        w.step("repeat-bake-with-return", |w| {
            let first = w.app.light_bake.last().context("no first bake")?.job;
            // From Bake settings, move back past Bake the level to Bake this area.
            action(w, LIGHT, "###light-bake-settings")?;
            w.h.hold(Key::ModShift, true);
            let focus = w.input(Step::Key(Key::Tab, 2));
            w.h.hold(Key::ModShift, false);
            focus?;
            w.key(Key::Enter)?;
            w.until("keyboard bake", |w| {
                w.app.light_bake.last().is_some_and(|job| job.job != first) && !w.app.light_bake.queue.active()
            })?;
            let run = w.app.light_bake.last().context("no keyboard bake")?;
            let status = w.app.light_bake_status(run.job).map_err(anyhow::Error::msg)?;
            ensure!(
                matches!(run.ask.bsps, crate::app::light_bake::Bsps::One(0)) && status.state == "success",
                "Return did not bake Area 1: {status:?}"
            );
            Ok(())
        });
        let bundles = w.app.lightmaps_on_disk(MAP);
        w.step("compare-lights-with-key", |w| {
            action(w, LIGHT, "###light-more")?;
            action(w, LIGHT, "###light-compare")?;
            let on = w.app.pairing.light_tools.on_b;
            w.key(Key::Backslash)?;
            ensure!(w.app.pairing.light_tools.on_b != on, "backslash did not switch looks");
            w.key(Key::Backslash)?;
            ensure!(w.app.pairing.light_tools.on_b == on, "backslash did not return to the first look");
            Ok(())
        });
        drop(w);

        let mut w = run.open()?;
        reopen_ground(&mut w);
        w.step("bake-reopened", |w| {
            ensure!(!bundles.is_empty() && w.app.lightmaps_on_disk(MAP) == bundles, "the saved bake did not reopen");
            ground_view(w, WorldTool::Light)?;
            action(w, LIGHT, "###light-bake-settings")?;
            w.reveal(LIGHT, "###light-area-preview")
        });
        w.step("baked-picture", |w| w.compare_global(&baseline, w.view()?, true));
        w.step("game", |w| {
            hand_over(w, "The game uses the saved Area 1 lightmap. Compare bounced light and shadows on the ground.")?;
            let data = w.app.data_root();
            let game = w.run.dir.join("game");
            for file in &bundles {
                let relative = file.bundle.strip_prefix(&data)?;
                let dest = game.join(relative);
                fs::create_dir_all(dest.parent().context("bundle path has no parent")?)?;
                fs::copy(&file.bundle, dest)?;
            }
            Ok(())
        });
        Ok(())
    })
}
