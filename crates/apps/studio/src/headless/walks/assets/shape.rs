//! A part of the grenade is shaped by hand: what is picked, the handles,
//! each operation's key and the copies for further away. Each edit is taken
//! back by one Undo.
use std::sync::Arc;

use geometry_edit::Target;
use geometry_edit::mesh_edit::{Mesh, SelectMode, math};
use scenario_edit::geometry::Camera;

use super::*;
use crate::app::model_view::stage_camera;
use crate::ui::kit::tokens::size;

const PICTURE: &str = "###model-picture";
/// How far out a handle is taken, in points: short of its tip.
const REACH: f32 = 60.0;

type Counts = (usize, usize, usize);

fn target(w: &Walk<'_>) -> Result<Target> {
    w.app.modeling.session.active.context("no part is in hand")
}

fn mesh(w: &Walk<'_>) -> Result<Arc<Mesh>> {
    w.app.modeling.session.mesh(target(w)?).cloned().context("the part has no mesh")
}

fn picked(w: &Walk<'_>) -> Result<(SelectMode, usize)> {
    let mesh = mesh(w)?;
    let sel = mesh.selection();
    let n = match sel.mode() {
        SelectMode::Vert => sel.verts().count(),
        SelectMode::Edge => sel.edges().count(),
        SelectMode::Face => sel.faces().count(),
    };
    Ok((sel.mode(), n))
}

/// Where every corner is, to a hundredth of a millimetre.
fn corners(w: &Walk<'_>) -> Result<Vec<[i64; 3]>> {
    let mesh = mesh(w)?;
    let mut all: Vec<_> = mesh.vert_ids().map(|v| mesh.position(v).map(|n| (f64::from(n) * 100_000.0).round() as i64)).collect();
    all.sort_unstable();
    Ok(all)
}

/// The picture's camera, and where the picture is.
fn seen(w: &mut Walk<'_>, id: TagId) -> Result<(Camera, Rect)> {
    let field = rect(w, PICTURE)?;
    let room = [field[2] - field[0], field[3] - field[1]];
    let posed = w.app.inline(|app| app.model_view_pose(id)).map_err(anyhow::Error::msg)?;
    let bottom = size::ROW * 1.5 / room[1].max(1.0);
    let (camera, _) = stage_camera(&posed, &w.app.model_view.state.orbit, *b"mode", room.map(|n| n.round() as u32), bottom);
    Ok((camera, field))
}

fn on_screen(camera: &Camera, [l, t, r, b]: Rect, p: math::Vec3) -> Result<[f32; 2]> {
    let [u, v] = camera.project(p, (r - l) / (b - t)).context("a point behind the camera")?;
    Ok([l + u * (r - l), t + v * (b - t)])
}

/// The middle of the largest face that is seen whole from here.
fn a_face(w: &mut Walk<'_>, id: TagId) -> Result<[f32; 2]> {
    let (camera, field) = seen(w, id)?;
    let mesh = mesh(w)?;
    let eye = camera.eye();
    let wide = |f| math::length(math::newell(&mesh.face_positions(f)));
    let best = mesh
        .face_ids()
        .filter(|&f| {
            let at = mesh.face_center(f);
            mesh.raycast(eye, math::normalize(math::sub(at, eye))).is_some_and(|(_, hit)| hit == f)
        })
        .max_by(|&a, &b| wide(a).total_cmp(&wide(b)))
        .context("no face is seen")?;
    on_screen(&camera, field, mesh.face_center(best))
}

fn with_shift(w: &mut Walk<'_>, key: Key) -> Result<()> {
    w.h.hold(Key::ModShift, true);
    let sent = w.key(key);
    w.h.hold(Key::ModShift, false);
    sent?;
    w.input(Step::Wait(3))
}

/// Picks one face, with the pointer left on it.
fn pick_face(w: &mut Walk<'_>, id: TagId) -> Result<()> {
    let at = a_face(w, id)?;
    w.input(Step::Move(point(at)))?;
    w.key(Key::Q)?;
    with_shift(w, Key::Key3)?;
    w.click(&point(at))?;
    w.input(Step::Wait(3))?;
    let now = picked(w)?;
    ensure!(now == (SelectMode::Face, 1), "the click picked {now:?}");
    Ok(())
}

/// Undo, Redo and Undo: the edit is one step, and the part is as it was.
fn history(w: &mut Walk<'_>, name: &str, before: &[[i64; 3]], was: Counts) -> Result<()> {
    let (after, now) = (corners(w)?, mesh(w)?.counts());
    ensure!((after.as_slice(), now) != (before, was), "{name} left the part as it was");
    w.shortcut(Key::Z, false)?;
    ensure!(corners(w)? == before && mesh(w)?.counts() == was, "{name} was not one Undo step");
    w.shortcut(Key::Z, true)?;
    ensure!(corners(w)? == after && mesh(w)?.counts() == now, "Redo did not bring {name} back");
    w.shortcut(Key::Z, false)?;
    ensure!(corners(w)? == before && mesh(w)?.counts() == was, "{name} did not go again");
    Ok(())
}

/// One edit of one face, done and taken back.
fn edit(w: &mut Walk<'_>, id: TagId, name: &str, act: impl FnOnce(&mut Walk<'_>, Counts) -> Result<()>) {
    w.step(name, |w| {
        pick_face(w, id)?;
        let (before, was) = (corners(w)?, mesh(w)?.counts());
        act(w, was)?;
        history(w, name, &before, was)
    });
}

/// A key whose number follows the pointer: moved right, then kept.
fn followed(w: &mut Walk<'_>, id: TagId, key: Key) -> Result<()> {
    let [x, y] = a_face(w, id)?;
    w.key(key)?;
    w.input(Step::Wait(8))?;
    w.input(Step::Move(point([x + 30.0, y])))?;
    w.key(Key::Enter)?;
    w.input(Step::Wait(3))
}

/// Takes the arm that shows longest and drags it `by` points outwards.
fn pull_arm(w: &mut Walk<'_>, id: TagId, by: f32) -> Result<()> {
    let (camera, field) = seen(w, id)?;
    let mesh = mesh(w)?;
    let face = mesh.selection().faces().next().context("no face is picked")?;
    let at = mesh.face_center(face);
    let [f, ..] = camera.basis();
    let depth = math::dot(math::sub(at, camera.eye()), f);
    let long = 2.0 * depth * (camera.fov_y * 0.5).tan() / (field[3] - field[1]);
    let from = on_screen(&camera, field, at)?;
    let ways: Vec<[f32; 2]> = (0..3)
        .map(|k| {
            let mut end = at;
            end[k] += long * REACH;
            let end = on_screen(&camera, field, end)?;
            Ok([end[0] - from[0], end[1] - from[1]])
        })
        .collect::<Result<_>>()?;
    let [dx, dy] = ways.into_iter().max_by(|a, b| a[0].hypot(a[1]).total_cmp(&b[0].hypot(b[1]))).context("no arm")?;
    let more = 1.0 + by / dx.hypot(dy).max(1.0);
    drag(w, [from[0] + dx, from[1] + dy], [from[0] + dx * more, from[1] + dy * more])?;
    w.input(Step::Wait(3))
}

fn picking(w: &mut Walk<'_>, id: TagId) {
    w.step("pick-a-face", |w| {
        let [l, t, ..] = rect(w, PICTURE)?;
        w.input(Step::Move(point([l + 20.0, t + 60.0])))?;
        w.input(Step::Wait(3))
    });
    let clean = w.last.clone();
    w.step("the-pick-is-outlined", |w| {
        pick_face(w, id)?;
        w.words("##status-row", "1 of");
        Ok(())
    });
    w.step("the-outline-shows", |w| stage_change(w, &clean, PICTURE));
    w.step("pick-points-and-edges", |w| {
        let at = a_face(w, id)?;
        for (key, mode) in [(Key::Key1, SelectMode::Vert), (Key::Key2, SelectMode::Edge)] {
            with_shift(w, key)?;
            w.click(&point(at))?;
            w.input(Step::Wait(3))?;
            let now = picked(w)?;
            ensure!(now == (mode, 1), "the click picked {now:?}, not one of {mode:?}");
        }
        Ok(())
    });
    w.step("pick-in-a-box", |w| {
        with_shift(w, Key::Key3)?;
        let [l, t, r, b] = rect(w, PICTURE)?;
        drag(w, [l + 60.0, t + 60.0], [r - 60.0, b - 60.0])?;
        w.input(Step::Wait(3))?;
        let all = mesh(w)?.counts().2;
        let (_, n) = picked(w)?;
        ensure!(n > 1 && n <= all, "the box picked {n} of {all} faces");
        Ok(())
    });
}

fn handles(w: &mut Walk<'_>, id: TagId) {
    for (name, tool) in [("move-by-an-arm", "###shape-move"), ("size-by-an-arm", "###shape-size")] {
        edit(w, id, name, |w, was| {
            w.click(tool)?;
            pull_arm(w, id, 40.0)?;
            ensure!(mesh(w)?.counts() == was, "{name} changed how many faces there are");
            Ok(())
        });
    }
    for (name, key, words) in [("move-by-key", Key::G, "0.05"), ("turn-by-key", Key::R, "30"), ("size-by-key", Key::S, "2")] {
        edit(w, id, name, |w, was| {
            w.key(key)?;
            w.key(Key::Z)?;
            w.input(Step::Type(words.to_owned()))?;
            w.key(Key::Enter)?;
            w.input(Step::Wait(3))?;
            ensure!(mesh(w)?.counts() == was, "{name} changed how many faces there are");
            Ok(())
        });
    }
}

fn operations(w: &mut Walk<'_>, id: TagId) {
    for (name, key) in [("pull-out", Key::E), ("inset", Key::I)] {
        edit(w, id, name, |w, was| {
            followed(w, id, key)?;
            ensure!(mesh(w)?.counts().2 > was.2, "{name} added no face");
            Ok(())
        });
    }
    edit(w, id, "slice", |w, was| {
        w.key(Key::K)?;
        w.input(Step::Wait(3))?;
        ensure!(mesh(w)?.counts().2 > was.2, "Slice cut no face in two");
        Ok(())
    });
    edit(w, id, "mirror", |w, was| {
        with_shift(w, Key::M)?;
        ensure!(mesh(w)?.counts().2 >= was.2, "Mirror lost a face");
        Ok(())
    });
    edit(w, id, "copy-half", |w, _| with_shift(w, Key::K));
    edit(w, id, "delete", |w, was| {
        w.key(Key::X)?;
        w.input(Step::Wait(3))?;
        ensure!(mesh(w)?.counts().2 + 1 == was.2, "Delete did not take the one face away");
        Ok(())
    });
    edit(w, id, "bevel", |w, was| {
        let at = a_face(w, id)?;
        with_shift(w, Key::Key2)?;
        w.click(&point(at))?;
        w.click("###shape-bevel")?;
        w.input(Step::Wait(3))?;
        ensure!(mesh(w)?.counts().2 > was.2, "Bevel added no face along the edge");
        Ok(())
    });
    w.step("cut-says-why-not", |w| {
        // The grenade is all triangles, which a cut cannot go round.
        pick_face(w, id)?;
        let at = a_face(w, id)?;
        with_shift(w, Key::Key2)?;
        w.click(&point(at))?;
        let was = mesh(w)?.counts();
        w.input(Step::Hover("###shape-cut".to_owned()))?;
        w.words("", "four sides");
        w.click("###shape-cut")?;
        ensure!(mesh(w)?.counts() == was, "a refused cut changed the part");
        Ok(())
    });
}

fn copies(w: &mut Walk<'_>) {
    w.step("make-the-plainer-copies", |w| {
        let near = target(w)?;
        let faces = mesh(w)?.counts().2;
        w.reveal("pane-model-properties", "###shape-lods")?;
        w.click("###shape-lods")?;
        w.click("###shape-make-lower")?;
        w.input(Step::Wait(3))?;
        w.key(Key::Escape)?;
        w.click("###shape-seen")?;
        w.click("###shape-seen-1")?;
        w.until("the copy for further away", |w| {
            target(w).is_ok_and(|t| t != near) && mesh(w).is_ok()
        })?;
        let less = mesh(w)?.counts().2;
        ensure!(less < faces, "the copy for further away has {less} faces and the near one {faces}");
        Ok(())
    });
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn a_part_is_shaped_by_hand() -> Result<()> {
    walk("assets-model-shape", |run| {
        let mut w = open_level(run)?;
        let mut id = TagId::NULL;
        w.step("open-shape", |w| {
            id = tag(w, *b"mode", GRENADE)?;
            allow_growth(w)?;
            w.click("tools-model>###model-bench-1")?;
            w.until("the part in hand", |w| mesh(w).is_ok())
        });
        picking(&mut w, id);
        handles(&mut w, id);
        operations(&mut w, id);
        copies(&mut w);
        Ok(())
    })
}
