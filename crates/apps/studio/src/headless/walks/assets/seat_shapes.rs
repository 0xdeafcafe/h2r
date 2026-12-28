//! The Preview's Shape view over the Warthog's driver seat
//! (docs/apps/studio/field-shapes.md): a ball dragged, put back and undone,
//! and a picture of each shape.
use anyhow::{Context, Result, anyhow, ensure};
use dear_imgui_rs::Key;
use field_shapes::Grip;
use map::TagId;

use super::{WARTHOG, form, inspect, tag};
use super::super::{Step, Walk, walk, world::point};
use crate::app::{tag_api, tag_structure};

const YAW: &str = "seats[0].yaw";
const HIGH: &str = "##tag-shape-high";
/// Shape, by the number the strip has for a vehicle.
const SHAPE: &str = "###tag-preview-tab-5";

fn value(w: &Walk<'_>, id: TagId, path: &str) -> Result<serde_json::Value> {
    let doc = w.app.shown_tags();
    let (at, _, field) = tag_api::resolve(doc, id, path).map_err(anyhow::Error::msg)?;
    Ok(tag_api::value(doc, id, at, &field))
}

fn driver(w: &mut Walk<'_>) -> Result<TagId> {
    let id = tag(w, *b"vehi", WARTHOG)?;
    form(w)?;
    inspect(w, "seats")?;
    let seats = tag_structure::list(&w.app.tags, id, "seats").map_err(anyhow::Error::msg)?;
    let list = format!("###list-{:x}-{:x}", id.0, seats.pair);
    if !w.app.tag_fields.form.is_open(id, "seats") {
        w.click(&list)?;
    }
    let row = format!("{list}-0");
    w.reveal("##tag-form", &row)?;
    w.click(&row)?;
    ensure!(w.app.tag_fields.form.element(id, "seats") == 0, "the driver was not selected");
    Ok(id)
}

/// Takes the ball `name` and moves it by `by`, and leaves the button down.
fn pull(w: &mut Walk<'_>, name: &str, by: [f32; 2]) -> Result<()> {
    let ([a, b, c, d], _) = w.h.scene.find(name).map_err(|e| anyhow!("{name}: {e}"))?;
    let at = [(a + c) * 0.5, (b + d) * 0.5];
    w.input(Step::Move(point(at)))?;
    w.input(Step::Down)?;
    for share in [0.5, 1.0] {
        w.input(Step::Move(point([at[0] + by[0] * share, at[1] + by[1] * share])))?;
    }
    w.input(Step::Wait(3))
}

/// Gives a field the number the drawing has, as `tag.steer.set` does.
fn give(w: &mut Walk<'_>, id: TagId, path: &str, grip: Grip, degrees: f32) -> Result<()> {
    let drawn = w.app.steer_field(id, path).map_err(anyhow::Error::msg)?;
    w.app.steer_shape_set(&drawn, grip, degrees.to_radians()).map_err(anyhow::Error::msg)?;
    Ok(())
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn a_seats_numbers_are_dragged_over_the_model() -> Result<()> {
    walk("assets-seat-shapes", |run| {
        let mut w = run.open_with_world(false)?;
        w.level("coagulation");
        let mut id = TagId::NULL;
        w.step("driver-seat", |w| {
            id = driver(w)?;
            if w.h.scene.find(SHAPE).is_err() {
                w.click("##tag-preview-tab")?;
            }
            w.click(SHAPE)?;
            inspect(w, YAW)?;
            w.until("the balls of the fan", |w| w.h.scene.find(HIGH).is_ok())
        });
        w.step("drag", |w| {
            let was = value(w, id, YAW)?;
            let steps = w.app.shown_tags().undo_len();
            pull(w, HIGH, [70.0, 30.0])?;
            let held = value(w, id, YAW)?;
            w.input(Step::Up)?;
            ensure!(held != was, "the drag changed nothing: {was}");
            ensure!(value(w, id, YAW)? == held, "letting go changed it");
            ensure!(w.app.shown_tags().undo_len() == steps + 1, "the drag is not one step to undo");
            w.shortcut(Key::Z, false)?;
            ensure!(value(w, id, YAW)? == was, "Undo did not put it back");
            Ok(())
        });
        w.step("escape", |w| {
            let was = value(w, id, YAW)?;
            let steps = w.app.shown_tags().undo_len();
            pull(w, HIGH, [70.0, 30.0])?;
            ensure!(value(w, id, YAW)? != was, "the drag changed nothing");
            w.key(Key::Escape)?;
            w.input(Step::Up)?;
            ensure!(value(w, id, YAW)? == was, "Escape did not put it back");
            ensure!(w.app.shown_tags().undo_len() == steps, "Escape left a step to undo");
            Ok(())
        });
        // The numbers the drawings have. The disc's driver has no limits.
        w.step("yaw", |w| {
            give(w, id, YAW, Grip::Hi, 120.0)?;
            give(w, id, YAW, Grip::Lo, -120.0)?;
            inspect(w, YAW)
        });
        w.step("pitch", |w| {
            give(w, id, "seats[0].pitch_range", Grip::Hi, 60.0)?;
            give(w, id, "seats[0].pitch_range", Grip::Lo, -20.0)?;
            inspect(w, "seats[0].pitch_range")
        });
        for (name, path, ball) in [
            ("entry", "seats[0].entry_radius", "##tag-shape-radius"),
            ("offset", "bounding_offset", "##tag-shape-x"),
            ("bound", "bounding_radius", "##tag-shape-radius"),
        ] {
            w.step(name, |w| {
                inspect(w, path)?;
                w.until(name, |w| w.h.scene.find(ball).is_ok()).with_context(|| path.to_owned())
            });
        }
        Ok(())
    })
}
