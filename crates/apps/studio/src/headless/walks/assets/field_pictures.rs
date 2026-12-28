//! A number opens as a picture under its row, a drag in it writes the field
//! as one step of undo, and it closes again.
use super::*;

const PICTURE: &str = "field-picture";

fn button(w: &Walk<'_>, path: &str) -> Result<String> {
    let [_, top, _, bottom] = rect(w, &format!("###{path}-name"))?;
    let item = w.h.scene.items.iter().find(|item| {
        let y = center(item.rect)[1];
        item.label.contains(PICTURE) && item.window.contains("##tag-form") && y >= top && y <= bottom
    });
    item.map(|item| point(center(item.rect))).with_context(|| format!("{path} has no picture"))
}

/// Opens the picture of `path` and drags its handle `id` by `by` points.
fn pull(w: &mut Walk<'_>, id: TagId, path: &str, handle: &str, by: [f32; 2]) -> Result<()> {
    inspect(w, path)?;
    let press = button(w, path)?;
    w.click(&press)?;
    w.input(Step::Wait(3))?;
    ensure!(w.app.tag_views.live.picture.as_deref() == Some(path), "{path} did not open as a picture");
    let was = input_bytes(w, id, path)?;
    let [x, y] = center(rect(w, handle)?);
    drag(w, [x, y], [x + by[0], y + by[1]])?;
    let now = input_bytes(w, id, path)?;
    ensure!(now != was, "the drag left {path} as it was");
    w.shortcut(Key::Z, false)?;
    ensure!(input_bytes(w, id, path)? == was, "{path} was not one step of undo");
    w.shortcut(Key::Z, true)?;
    ensure!(input_bytes(w, id, path)? == now, "Redo did not bring {path} back");
    Ok(())
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn numbers_open_as_pictures() -> Result<()> {
    walk("assets-field-pictures", |run| {
        let mut w = open_level(run)?;
        let mut id = TagId::NULL;
        w.step("open-form", |w| {
            id = tag(w, *b"weap", SNIPER)?;
            form(w)
        });
        w.step("cone", |w| pull(w, id, "autoaim_angle", "##cone", [0.0, -20.0]));
        w.step("radius", |w| pull(w, id, "bounding_radius", "##radius", [20.0, 0.0]));
        w.step("position", |w| {
            pull(w, id, "bounding_offset", "##point", [16.0, -10.0])?;
            // The weapon itself is drawn under it, once it is read.
            w.input(Step::Sleep(1500))
        });
        w.step("close", |w| {
            let press = button(w, "bounding_offset")?;
            w.click(&press)?;
            w.input(Step::Wait(3))?;
            ensure!(w.app.tag_views.live.picture.is_none(), "the picture stayed open");
            Ok(())
        });
        Ok(())
    })
}
