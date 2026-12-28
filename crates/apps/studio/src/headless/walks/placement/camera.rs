//! A camera of Coagulation: looked through, moved, turned and framed for the
//! level's picture, and where it was put after a save.

use anyhow::{Context, Result, ensure};
use dear_imgui_rs::Key;
use hs::cinematic::level::CameraPoint;
use serde_json::json;

use super::{Floor, MP, Step, Walk, close, hand_level, park, save_level, walk};
use crate::app::{App, world_tool::WorldTool};

const PANE: &str = "##level-cameras";
const WORLD: &str = "screen-world";

fn act(w: &mut Walk<'_>, id: &str) -> Result<()> {
    w.reveal(PANE, id)?;
    w.click(&format!("{PANE}>{id}"))?;
    w.input(Step::Wait(3))
}

fn number(w: &mut Walk<'_>, id: &str, words: &str) -> Result<()> {
    act(w, &format!("##{id}-press"))?;
    w.input(Step::Type(words.into()))?;
    w.key(Key::Enter)?;
    w.input(Step::Wait(3))
}

fn points(app: &App) -> Result<Vec<CameraPoint>> {
    Ok(app.cinematics.level().context("no camera points")?.points.clone())
}

/// Every camera but `index` is as it was.
fn others_stay(app: &App, was: &[CameraPoint], index: usize) -> Result<()> {
    let now = points(app)?;
    ensure!(
        now.len() == was.len() && now.iter().zip(was).enumerate().all(|(i, (a, b))| i == index || a == b),
        "a camera that is not picked changed"
    );
    Ok(())
}

/// Undo to `was`, then Redo to what it is.
fn one_step(w: &mut Walk<'_>, was: &[CameraPoint]) -> Result<()> {
    let now = points(&w.app)?;
    ensure!(now != was, "the camera stayed as it was");
    w.shortcut(Key::Z, false)?;
    ensure!(points(&w.app)? == was, "the change was not one Undo step");
    w.shortcut(Key::Z, true)?;
    ensure!(points(&w.app)? == now, "Redo did not bring the change back");
    Ok(())
}

fn escape(w: &mut Walk<'_>) -> Result<()> {
    w.input(Step::Move(format!("win:{WORLD}")))?;
    w.key(Key::Escape)?;
    w.input(Step::Wait(3))
}

fn pick(w: &mut Walk<'_>) -> Result<usize> {
    w.click("strip-world>##camera")?;
    ensure!(w.app.world_tool() == WorldTool::Camera, "click did not take Camera");
    let own = w.app.level_cameras().own;
    let index = own.iter().find(|c| c.opens).or(own.first()).context("the level has no camera of its own")?.index;
    act(w, &format!("###camera-{index}"))?;
    ensure!(w.app.level_camera().map(|(i, _)| i) == Some(index), "the row did not pick its camera");
    Ok(index)
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn move_a_level_camera() -> Result<()> {
    walk("level-camera", |run| {
        let mut w = run.open()?;
        w.level(MP);
        let floor = Floor::find(&w.app, |_| true)?;
        let mut index = 0;
        w.step("pick", |w| {
            floor.look(w)?;
            index = pick(w)?;
            Ok(())
        });
        let was = points(&w.app)?;
        let name = was.get(index).context("no camera was picked")?.name.clone();
        w.step("look-through", |w| {
            act(w, "###camera-look")?;
            ensure!(w.app.world.through, "Look through it did not");
            ensure!(close(w.app.session.camera().eye(), was[index].position), "the view is not the camera's");
            w.words(WORLD, &format!("Looking through {name}"));
            number(w, "camera-lens", "70")?;
            ensure!(w.app.camera_fov() == 70., "the lens stayed at {}", w.app.camera_fov());
            ensure!(points(&w.app)? == was, "looking changed a camera");
            Ok(())
        });
        w.step("frame", |w| {
            act(w, "###camera-picture")?;
            ensure!(w.app.map_picture.framing(), "the level picture's frame did not come up");
            w.words(WORLD, "Level picture");
            w.words(WORLD, "Esc leaves the frame");
            Ok(())
        });
        w.step("leave", |w| {
            escape(w)?;
            ensure!(!w.app.map_picture.framing() && w.app.world.through, "Escape did not leave the frame alone");
            escape(w)?;
            ensure!(!w.app.world.through, "Escape did not leave the camera");
            ensure!(points(&w.app)? == was, "framing changed a camera");
            Ok(())
        });
        w.step("stands-at", |w| {
            let up = (was[index].position[2] + 1.).round();
            number(w, "camera-at-2", &format!("{up}"))?;
            let now = &points(&w.app)?[index];
            ensure!(now.position == [was[index].position[0], was[index].position[1], up], "it stands at {:?}", now.position);
            ensure!(now.orientation == was[index].orientation, "moving it turned it");
            others_stay(&w.app, &was, index)?;
            one_step(w, &was)
        });
        let moved = points(&w.app)?;
        w.step("turned", |w| {
            number(w, "camera-turn-0", "45")?;
            let now = &points(&w.app)?[index];
            ensure!((now.orientation[0].to_degrees() - 45.).abs() < 0.01, "it is turned {:?}", now.orientation);
            ensure!(now.position == moved[index].position, "turning it moved it");
            others_stay(&w.app, &moved, index)?;
            one_step(w, &moved)
        });
        let turned = points(&w.app)?;
        w.step("put-where-i-look", |w| {
            floor.look(w)?;
            act(w, "###camera-here")?;
            ensure!(close(points(&w.app)?[index].position, floor.eye), "it did not come to where the view is");
            others_stay(&w.app, &turned, index)?;
            one_step(w, &turned)
        });
        let kept = points(&w.app)?;
        w.step("save", |w| {
            park(w)?;
            save_level(w, MP)
        });
        drop(w);

        let mut w = run.open()?;
        w.level(MP);
        w.step("reopen", |w| {
            ensure!(pick(w)? == index, "another camera opens the level");
            let now = points(&w.app)?;
            ensure!(now.len() == kept.len(), "the level reopened with {} cameras of {}", now.len(), kept.len());
            let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3);
            ensure!(
                now.iter().zip(&kept).all(|(a, b)| near(a.position, b.position) && near(a.orientation, b.orientation)),
                "a camera did not reopen where it was saved"
            );
            Ok(())
        });
        w.step("game", |w| hand_level(w, MP, floor, json!({
            "camera": name, "position": kept[index].position, "orientation": kept[index].orientation,
        }), "The level's camera point of that name stands and looks as recorded."));
        Ok(())
    })
}
