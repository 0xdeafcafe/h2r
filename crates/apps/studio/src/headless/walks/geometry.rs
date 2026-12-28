//! A wall of Coagulation, from the level picker to a second launch.
use anyhow::{Context, Result, anyhow, ensure};
use dear_imgui_rs::Key;
use geometry_edit::CollisionState;
use geometry_edit::mesh_edit::SelectMode;
use geometry_edit::mesh_edit::math::{add, centroid, length, sub};
use serde_json::json;

use super::{Button, Step, Walk, walk, world::point};
use crate::app::{App, Doc, bsp_build::{BuildOp, Way}, modeling::UNVERIFIED_REFUSAL, package_doc, world_tool::WorldTool};
use crate::app::bsp_edit::properties::{self, Palette};

mod disc;
mod inspect;
mod ops;
mod wall;
use wall::Wall;

const MAP: &str = "coagulation";
const PANE: &str = "##geometry-pane";
const WORLD: &str = "screen-world";
const STATUS: &str = "##status-row";
const SAVE: &str = "###geometry-save";
const DISTANCE: f32 = 0.35;

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn inspect_compares_the_shared_edge_clicked_in_the_picture() -> Result<()> {
    use geometry_edit::mesh_edit::{math::scale, seams::{self, Tolerances}};
    use studio_proto::method::{INSPECT_FACE, VIEW_CAMERA};

    walk("geometry-inspect-edge", |run| {
        let mut w = run.open()?;
        w.level(MAP);
        w.step("gold-edge", |w| {
            let level = w.app.level_soup(0, None).map_err(anyhow::Error::msg)?;
            let soup = level.soup();
            let (address, face, from, to, distance) = (0..level.source.triangles.len() as u32).find_map(|i| {
                let address = level.address_of(0, i)?;
                let face = seams::face(&soup, i);
                let [a, b, c] = face.positions;
                let width = length(sub(b, a)).max(length(sub(c, b))).max(length(sub(a, c)));
                if width < 0.5 || face.area < 0.16 * width * width || face.face_normal[2].abs() > 0.9 {
                    return None;
                }
                let shared = seams::neighbours(&soup, i, &Tolerances::default());
                let mut edges = shared.iter().filter(|edge| edge.triangle.is_some()).map(|edge| edge.edge as usize);
                Some((address, face, edges.next()?, edges.next()?, width * 1.8))
            }).context("no suitable Coagulation face with two neighbours")?;
            let reply = w.h.api.call(&mut w.app, INSPECT_FACE, json!({"address": address.rest(), "show": true, "edge": from}))
                .map_err(|why| anyhow!("{}", why.message))?;
            ensure!(reply["edge"] == from, "the initial edge did not take");
            let [x, y, z] = face.face_normal;
            w.h.api.call(&mut w.app, VIEW_CAMERA, json!({
                "target": centroid(&face.positions), "distance": distance,
                "yaw": y.atan2(x).to_degrees(), "pitch": z.asin().to_degrees()
            })).map_err(|why| anyhow!("{}", why.message))?;
            w.settled()?;
            let mid = scale(add(face.positions[to], face.positions[(to + 1) % 3]), 0.5);
            w.click(&point(w.project(mid)?))?;
            let inspect = &w.app.pairing.inspect;
            ensure!(inspect.edge == to, "the selected edge did not follow the click");
            ensure!(inspect.landed.as_ref() == Some(&address.address()) && inspect.asks.is_empty(), "the edge click picked another surface");
            let count = reply["findings"].as_array().context("missing face findings")?.len();
            let count = if count == 1 { "1 finding".into() } else { format!("{count} findings") };
            w.words(STATUS, &count);
            Ok(())
        });
        Ok(())
    })
}

fn geometry(w: &mut Walk<'_>) -> Result<()> {
    ensure!(w.app.session.is_open(), "no open level");
    // A stationary middle click opens the World menu and the next
    // click can just dismiss it. Take focus with the look button.
    w.input(Step::Click("win:screen-world".into(), crate::script::Button::Right))?;
    w.key(Key::Tab)?;
    w.until("whole BSP", |w| w.app.bsp.whole.is_some())?;
    ensure!(w.app.world_tool() == WorldTool::Geometry, "Tab did not take Geometry");
    w.settled()
}

fn face_mode(w: &mut Walk<'_>, keyboard: bool) -> Result<()> {
    if keyboard {
        w.key(Key::Key3)?;
    } else {
        w.click("tools-world>###geometry-pick-2")?;
    }
    let mode = w.app.whole_status().context("no open geometry")?.mode;
    ensure!(
        mode == Some(SelectMode::Face) && !w.app.bsp.build.piece,
        "Face did not take: mode={mode:?}, piece={}, status={:?}",
        w.app.bsp.build.piece, w.app.status()
    );
    Ok(())
}

fn bar_tool(w: &mut Walk<'_>, id: &str) -> Result<()> {
    let toolbar = format!("tools-world>{id}");
    if w.h.scene.find(&toolbar).is_ok() {
        return w.click(&toolbar);
    }
    w.click("tools-world>##world-more")?;
    w.click(id)
}

fn controls(w: &mut Walk<'_>) -> Result<()> {
    for name in ["Points", "Edges", "Faces", "Pieces"] {
        w.words("tools-world", name);
    }
    let tools = ["box", "lasso", "brush", "move", "turn", "size", "soft", "reach", "falloff"]
        .map(|id| format!("##geometry-{id}"));
    let hidden: Vec<_> = tools.into_iter().chain(BuildOp::ALL.map(|op| format!("###{}", op.id())))
        .filter(|id| w.h.scene.find(&format!("tools-world>{id}")).is_err()).collect();
    if !hidden.is_empty() {
        w.click("tools-world>##world-more")?;
        for id in hidden {
            w.check(w.h.scene.find(&id).is_ok(), format!("{id} missing from bar and overflow"));
        }
        w.click("win:tools-world@1,1")?;
    }
    w.words(WORLD, "Closed   Collision in step");
    // The short-lived 'opened' message takes precedence over tool hints.
    w.until("tool hint", |w| !matches!(w.app.status_bar(), Some(editor_core::Status::Info(_))))?;
    w.words(STATUS, "Click the level, or drag a box");
    Ok(())
}

fn in_step(app: &App, wall: Wall) -> Result<()> {
    let g = &app.modeling.session;
    let state = g.collision_state(wall.room);
    ensure!(
        g.keeps_collision(wall.room.tag)
            && matches!(state, CollisionState::InStep { added, removed } if added > 0 && removed > 0),
        "collision did not replace the old surface: {state:?}"
    );
    Ok(())
}

fn material(app: &App, wall: Wall) -> Result<u16> {
    let whole = app.bsp.whole.as_ref().context("no BSP")?;
    let shader = |slot| whole.materials.iter().find(|m| m.index == slot).and_then(|m| m.shader);
    let mut used: Vec<_> = app.whole_material_faces().into_iter().collect();
    used.sort_by_key(|&(index, n)| (std::cmp::Reverse(n), index));
    used.into_iter()
        .take(4)
        .map(|(index, _)| index)
        .find(|&slot| whole.materials.iter().any(|m| m.index == slot && !m.water && m.shader.is_some() && m.shader != shader(wall.old)))
        .context("no card with a different shader")
}

fn paint(w: &mut Walk<'_>, wall: Wall, slot: u16) -> Result<()> {
    let card = format!("###geometry-material-{slot}");
    w.reveal(PANE, &card)?;
    w.click(&card)?;
    w.settled()?;
    ensure!(w.app.whole_selected_material() == Some(slot), "card did not change selection to {slot}");
    wall.surface(&w.app, DISTANCE, slot)?;
    in_step(&w.app, wall)
}

fn material_row(w: &mut Walk<'_>, wall: Wall, slot: u16) -> Result<()> {
    let materials = &w.app.bsp.whole.as_ref().context("no BSP")?.materials;
    let shader = materials.iter().find(|m| m.index == slot).and_then(|m| m.shader).context("no shader")?;
    let old_name = materials.iter().find(|m| m.index == wall.old).context("no original material")?.name.clone();
    let front = w.app.visible_doc();
    w.reveal(PANE, "##geometry-material-open")?;
    w.click("##geometry-material-open")?;
    ensure!(w.app.tabs().iter().any(|t| t.doc == Doc::Tag(shader)), "Open did not open the material tag");
    ensure!(w.app.visible_doc() == front, "Open covered the World");

    w.click("##geometry-material-clear")?;
    ensure!(w.app.whole_selected_material() == Some(u16::MAX), "Clear left a material on the face");
    w.shortcut(Key::Z, false)?;
    ensure!(w.app.whole_selected_material() == Some(slot), "one Undo did not restore the material");

    w.click("##geometry-material-pick")?;
    w.input(Step::Type(old_name))?;
    w.key(Key::Enter)?;
    ensure!(w.app.whole_selected_material() == Some(wall.old), "Browse did not set the material");
    w.shortcut(Key::Z, false)?;
    ensure!(w.app.whole_selected_material() == Some(slot), "one Undo did not restore the paint");
    wall.surface(&w.app, DISTANCE, slot)
}

fn round_edge(w: &mut Walk<'_>, wall: Wall, slot: u16) -> Result<()> {
    let eye = wall.eye(-1.);
    w.look(eye, wall.centre)?;
    w.key(Key::Key2)?;
    // Aim a point inside the cap, close enough to pick its edge.
    let mut at = w.project(wall.cap_edge(DISTANCE))?;
    let centre = w.project(wall.cap(DISTANCE))?;
    for i in 0..2 {
        at[i] += (centre[i] - at[i]) * 0.02;
    }
    w.click(&point(at))?;
    let counts_at = |app: &App| app.modeling.session.mesh(wall.room).map(|m| m.counts()).context("no wall mesh");
    let before = w.app.modeling.session.mesh(wall.room).context("no wall mesh")?;
    ensure!(before.selection().edges().count() == 1, "click did not pick one edge");
    let counts = before.counts();
    w.key(Key::K)?;
    ensure!(w.app.desk().whole_trying().is_some_and(|t| t.op == BuildOp::Cut), "K did not start Cut");
    w.key(Key::Escape)?;
    ensure!(counts_at(&w.app)? == counts, "Escape did not put Cut back");
    w.key(Key::B)?;
    ensure!(w.app.desk().whole_trying().is_some_and(|t| t.op == BuildOp::Bevel && t.error.is_none()),
        "B did not round the edge: {:?}", w.app.desk().whole_trying().map(|t| &t.error));
    w.key(Key::Enter)?;
    ensure!(w.app.desk().whole_trying().is_none() && counts_at(&w.app)?.2 == counts.2 + 1,
        "keeping Round did not add its face");
    w.shortcut(Key::Z, false)?;
    ensure!(counts_at(&w.app)? == counts, "one Undo did not take Round back");
    face_mode(w, true)?;
    w.click(&point(w.project(wall.cap(DISTANCE))?))?;
    wall.surface(&w.app, DISTANCE, slot)
}

fn palette_choice(w: &mut Walk<'_>, id: &str, opener: &str, from: impl Fn(&App) -> Option<Palette>) -> Result<()> {
    let palette = from(&w.app).context("no property in the level data")?;
    let Some((n, next)) = palette.entries.iter().enumerate().find(|(_, e)| {
        e.index != palette.current && palette.entries.iter().filter(|other| other.name == e.name).count() == 1
    }) else {
        return Ok(());
    };
    let next_index = next.index;
    w.reveal(PANE, opener)?;
    w.click(opener)?;
    if palette.entries.len() > 12 {
        w.input(Step::Type(next.name.clone()))?;
    }
    w.click(&format!("###menu-{id}-{n}"))?;
    let current = |w: &Walk<'_>| from(&w.app).map(|p| p.current);
    ensure!(current(w) == Some(next_index), "{id} did not write the chosen index");
    w.shortcut(Key::Z, false)?;
    ensure!(current(w) == Some(palette.current), "{id} did not undo in one step");
    w.shortcut(Key::Z, true)?;
    ensure!(current(w) == Some(next_index), "{id} did not redo in one step");
    w.shortcut(Key::Z, false)?;
    Ok(())
}

fn room_properties(w: &mut Walk<'_>, wall: Wall) -> Result<()> {
    let ambience = |app: &App| properties::ambience(&app.tags, wall.room.tag, wall.room.index);
    if let Some(palette) = ambience(&w.app).filter(|p| !p.entries.is_empty() || p.current != -1) {
        if palette.current != -1 {
            if let Some(tag) = palette.entries.iter().find(|e| e.index == palette.current).and_then(|e| e.tag) {
                w.reveal(PANE, "##geometry-ambience-open")?;
                w.click("##geometry-ambience-open")?;
                ensure!(w.app.tabs().iter().any(|t| t.doc == Doc::Tag(tag)), "Open did not open the ambience tag");
            }
            w.reveal(PANE, "##geometry-ambience-clear")?;
            w.click("##geometry-ambience-clear")?;
            ensure!(ambience(&w.app).is_some_and(|p| p.current == -1), "Clear did not take away the ambience");
            palette_choice(w, "geometry-ambience", "##geometry-ambience-pick", ambience)?;
            w.shortcut(Key::Z, false)?;
            ensure!(ambience(&w.app).is_some_and(|p| p.current == palette.current), "ambience did not undo");
        } else {
            palette_choice(w, "geometry-ambience", "##geometry-ambience-pick", ambience)?;
        }
    }
    let sound = |app: &App| {
        let slot = app.modeling.session.selected_collision_material(wall.room.tag)?;
        properties::sounds_like(&app.tags, wall.room.tag, slot)
    };
    if sound(&w.app).is_some() {
        palette_choice(w, "geometry-sounds-like", "###geometry-sounds-like", sound)?;
    }
    Ok(())
}

fn place_from_cut(w: &mut Walk<'_>, wall: Wall) -> Result<()> {
    w.look(wall.eye(-1.), wall.centre)?;
    w.key(Key::Key4)?;
    ensure!(w.app.bsp.build.piece, "4 did not take Pieces");
    w.click(&point(w.project(wall.cap(DISTANCE))?))?;
    let mesh = w.app.modeling.session.mesh(wall.room).context("no wall mesh")?;
    ensure!(mesh.selection().faces().count() > 1, "Pieces did not take the cap and sides");
    bar_tool(w, "###geometry-piece-own")?;
    let session = &w.app.modeling.session;
    ensure!(session.snipped().len() == 1 && session.placed_pieces() == 1,
        "Make a placed piece did not cut one definition: {:?}", w.app.unseen_error());
    ensure!(w.app.surgery.last(session).is_some_and(|c| c.opening), "the cut has no old opening");
    wall.surface(&w.app, 0., wall.old)
}

fn cut_number(w: &mut Walk<'_>, id: &str, words: &str) -> Result<()> {
    w.reveal(PANE, id)?;
    w.click(id)?;
    w.input(Step::Type(words.into()))?;
    w.key(Key::Enter)
}

fn linked_copy(w: &mut Walk<'_>) -> Result<()> {
    let (at, middle, mesh) = {
        let piece = w.app.modeling.session.snipped().first().context("no piece to copy")?;
        let points: Vec<_> = piece.mesh.vert_ids().map(|v| piece.mesh.position(v)).collect();
        (piece.placements[0], centroid(&points), piece.mesh.clone())
    };
    ensure!(length(middle) > 0.02, "the foot and middle must differ to test the pivot");
    w.reveal(PANE, "###geometry-pivot")?;
    w.click("###geometry-pivot")?;
    w.click("###menu-geometry-pivot-1")?;
    ensure!(w.app.surgery.pivot == crate::app::bsp_surgery::CutPivot::Piece, "Pivot did not take the middle");
    cut_number(w, "##geometry-piece-by-0", "0.75")?;
    cut_number(w, "##geometry-piece-turn", "90")?;
    ensure!(w.app.surgery.translate == [0.75, 0., 0.] && w.app.surgery.rotate == 90., "the move fields did not take their numbers");
    w.reveal(PANE, "###geometry-piece-copy")?;
    w.click("###geometry-piece-copy")?;
    let session = &w.app.modeling.session;
    let piece = session.snipped().first().context("the definition went away")?;
    ensure!(session.snipped().len() == 1 && piece.placements.len() == 2 && std::sync::Arc::ptr_eq(&mesh, &piece.mesh),
        "Copy did not share the original definition: {:?}", w.app.unseen_error());
    let copy = piece.placements[1];
    ensure!(length(sub(copy.apply(middle), add(at.apply(middle), [0.75, 0., 0.]))) < 0.001,
        "the linked copy turned about the wrong pivot");
    w.reveal(PANE, "###geometry-shared")?;
    w.click("###geometry-shared")?;
    ensure!(w.app.surgery.instance == Some((0, 0)), "Shared copies did not pick the original");
    w.click("###geometry-shared")?;
    ensure!(w.app.surgery.instance == Some((0, 1)), "Shared copies did not pick the copy");

    let cut = w.app.surgery.last(&w.app.modeling.session).context("no cut marks")?;
    let [a, b] = [w.project(cut.origin)?, w.project(copy.position)?];
    let offset = cut.offset(copy.position);
    let chip = w.h.overlay.iter().find(|line| line.text == offset).context("no cut offset callout")?;
    let [l, t, r, btm] = chip.rect;
    ensure!(((l + r - a[0] - b[0]) * 0.5).abs() < 2. && ((t + btm - a[1] - b[1]) * 0.5).abs() < 2.,
        "the offset callout is not halfway along its connector");
    Ok(())
}

fn undo_cut(w: &mut Walk<'_>, wall: Wall) -> Result<()> {
    w.shortcut(Key::Z, false)?;
    ensure!(w.app.modeling.session.placed_pieces() == 1, "one Undo did not take out the linked copy");
    ensure!(w.app.surgery.last(&w.app.modeling.session).is_some_and(|c| c.placed == Some((0, 0))),
        "Undo did not restore the original cut marks");
    w.shortcut(Key::Z, false)?;
    ensure!(w.app.modeling.session.placed_pieces() == 0, "one Undo did not take back the cut");
    wall.surface(&w.app, DISTANCE, wall.old)?;
    w.look(wall.eye(-1.), wall.centre)?;
    face_mode(w, true)?;
    w.click(&point(w.project(wall.cap(DISTANCE))?))
}

fn pull_arrows(w: &mut Walk<'_>, wall: Wall) -> Result<()> {
    let eye = wall.eye(-1.);
    w.look([eye[0] + 0.41, eye[1] - 0.57, eye[2] + 0.66], wall.centre)?;
    w.key(Key::E)?;
    // At zero, changing the direction cannot change the selected wall.
    w.key(Key::Key0)?;
    let centre = w.app.desk().whole_trying().context("E did not start Pull")?.about.0;
    for (axis, way) in [Way::X, Way::Y, Way::Up].into_iter().enumerate() {
        let [l, t, r, b] = w.view()?;
        let size = [r - l, b - t];
        let camera = w.h.studio.viewport.drawn_by.context("no camera")?;
        let arrows = crate::viewport::pull_arrows(centre, &camera, size).context("no Pull arrows")?;
        let [u, v] = arrows.ends[axis].context("missing arrow")?;
        w.click(&point([l + u * size[0], t + v * size[1]]))?;
        ensure!(w.app.desk().whole_trying().is_some(), "arrow click ended Pull");
        ensure!(w.app.bsp.build.way == way && w.app.bsp.build.pull == 0., "arrow did not set {way:?}");
    }
    w.key(Key::Z)?;
    ensure!(w.app.bsp.build.way == Way::Out, "Z did not let go of its axis");
    w.key(Key::Escape)?;
    ensure!(w.app.desk().whole_trying().is_none(), "Escape left the Pull running");
    wall.surface(&w.app, 0., wall.old)?;
    w.look(eye, wall.centre)
}

fn refuse(w: &mut Walk<'_>) -> Result<()> {
    let rev = w.app.modeling.session.rev();
    bar_tool(w, "###bridge")?;
    w.words(STATUS, "pick the edges of two openings");
    ensure!(
        w.app.unseen_error().is_some_and(|s| s.contains("two openings, both in one area")),
        "no reason for refusing Bridge: {:?}",
        w.app.status()
    );
    ensure!(w.app.modeling.session.rev() == rev, "Bridge changed the mesh");
    Ok(())
}

fn save(w: &mut Walk<'_>) {
    w.step("write-blocked", |w| {
        w.reveal(PANE, SAVE)?;
        w.words(PANE, "Allow unverified geometry writes");
        w.words(PANE, "Save the geometry");
        w.check(
            w.app.bsp_save_refusal().as_deref() == Some(UNVERIFIED_REFUSAL),
            format!("save gate: {:?}", w.app.bsp_save_refusal()),
        );
        w.click(SAVE)?;
        ensure!(saved(&w.app)?.is_none(), "wrote a patch while the gate was closed");
        Ok(())
    });
    w.step("allow-writes", |w| {
        super::workspace::command(w, ">Allow unverified geometry writes")?;
        ensure!(
            w.app.modeling.allow_unverified && w.app.bsp_save_refusal().is_none(),
            "still gated: {:?}",
            w.app.bsp_save_refusal()
        );
        w.reveal(PANE, SAVE)?;
        ensure!(!crate::probe::says(PANE, "It cannot be saved"), "the pane still refuses the write");
        Ok(())
    });
    w.step("save", |w| {
        w.reveal(PANE, SAVE)?;
        w.click(SAVE)?;
        ensure!(saved(&w.app)?.is_some(), "no saved map patch: {:?}", w.app.status());
        Ok(())
    });
}

fn saved(app: &App) -> Result<Option<(content_hash::Sha256, Vec<u8>)>> {
    package_doc::kept_map_patch(&app.data_root(), "scratch", MAP).map_err(|e| anyhow!("{e}"))
}

fn game(w: &Walk<'_>, wall: Wall, slot: u16) -> Result<()> {
    let (sum, patch) = saved(&w.app)?.context("no saved geometry to hand over")?;
    // Same identity as workspace::maps::build_patch_item. The game assigns
    // this map an alias. Loading the retail name would bypass the patch.
    let mut map = content::Manifest::retail(MAP, sum);
    map.patches.push(content::manifest::Layer { file: "geometry.bps".into(), sha256: content_hash::Sha256::of(&patch) });
    let eye = wall.eye(1.);
    let at = wall.cap(DISTANCE);
    let [x, y, z] = sub(at, eye);
    let id = map.map_id().to_string();
    w.hand_over("scratch", json!({
        "level": MAP, "package": "packages/scratch", "map_id": id,
        "stand": eye, "look": at, "old_face": wall.centre,
        "cluster": wall.room.index, "material": slot, "pull": DISTANCE,
        "expect": format!("The flag base wall projects {DISTANCE} units. The centre pick hits room {} material {slot}. Collision hits the new cap near fraction 0.5, before the original wall.", wall.room.index),
        "launch": "Start h2 play with the same disc, --offline and --data pointing to this game folder. Start at the menu with an agent socket.",
        "verify": "Match map_id in maps.list. Check the map returned by session.wait against the basename from maps.load before inspecting the wall.",
        "calls": [
            ["packages.list", {}], ["maps.list", {}], ["maps.load", {"map_id": id}],
            ["session.wait", {"until":{"phase":"gameplay","map_ticks":30},"timeout_ms":120000}],
            ["render.view", {"eye":eye,"yaw":y.atan2(x),"pitch":z.atan2(x.hypot(y)),"fov":65}],
            ["render.capture", {}], ["render.pick", {"x":0.5,"y":0.5}],
            ["collision.trace", {"start":eye,"delta":[2.0 * x,2.0 * y,2.0 * z],"flags":1}],
            ["render.view", {"reset":true}]
        ]
    }))
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn coagulation_base_wall() -> Result<()> {
    walk("geometry", |run| {
        let mut w = run.open()?;
        w.level(MAP);
        w.step("geometry", geometry);
        w.step("controls", controls);
        let mut found = None;
        w.step("base", |w| {
            let wall = Wall::find(&w.app)?;
            found = Some(wall);
            face_mode(w, false)?;
            w.look(wall.eye(-1.), wall.centre)
        });
        let original = w.last.clone();
        let wall = || found.context("no base wall");
        w.step("face", |w| {
            let wall = wall()?;
            let at = w.project(wall.centre)?.map(f32::floor);
            let [l, t, r, b] = w.view()?;
            let lens = w.h.studio.viewport.drawn_by.context("no camera")?;
            let ray = lens.ray((at[0] - l) / (r - l), (at[1] - t) / (b - t), (r - l) / (b - t));
            let hit = w.app.desk().whole_hit(&ray);
            ensure!(
                hit.is_some_and(|h| (h.target, h.face) == (wall.room, wall.face)),
                "pixel {at:?} missed {:?} {:?}: {hit:?}", wall.room, wall.face
            );
            w.click(&point(at))?;
            w.words(WORLD, "1 face");
            let g = &w.app.modeling.session;
            ensure!(
                g.mesh(wall.room).is_some_and(|m| m.selection().faces().eq([wall.face]))
                    && w.app.desk().whole_rooms_selected() == [wall.room.index],
                "click at {at:?} hit {hit:?}, selected {:?}, rooms {:?}",
                g.mesh(wall.room).map(|m| m.selection()), w.app.desk().whole_rooms_selected()
            );
            // Compare with Keep under the same conditions, with the
            // pointer off the gizmo and the wall.
            w.h.aim("win:tools-world@1,1")?;
            w.input(Step::Wait(2))
        });
        let selected = w.last.clone();
        w.step("rail-pull", |w| {
            let wall = wall()?;
            bar_tool(w, "###pull")?;
            ensure!(w.app.desk().whole_trying().is_some_and(|t| t.op == BuildOp::Pull), "Pull did not start");
            wall.surface(&w.app, w.app.bsp.build.pull, wall.old)?;
            w.click("###geometry-put-back")?;
            ensure!(w.app.desk().whole_trying().is_none(), "Put it back left a preview");
            wall.surface(&w.app, 0., wall.old)?;
            let centre = point(w.project(wall.centre)?);
            w.input(Step::Click(centre, Button::Right))
        });
        w.step("pull-arrows", |w| pull_arrows(w, wall()?));
        w.step("pointer-pull", |w| {
            let wall = wall()?;
            w.key(Key::E)?;
            let start = w.app.bsp.build.pull;
            // E starts the modal drag. A button press here would keep it.
            w.input(Step::Move(point(w.project(wall.cap(0.15))?)))?;
            let pull = w.app.bsp.build.pull;
            ensure!(
                w.app.desk().whole_trying().is_some_and(|t| t.op == BuildOp::Pull) && pull > start,
                "E and pointer: {start} to {pull}"
            );
            wall.surface(&w.app, pull, wall.old)
        });
        w.step("typed-pull", |w| {
            for k in [Key::Key0, Key::Period, Key::Key3, Key::Key5] {
                w.key(k)?;
            }
            w.words(PANE, "Keep it");
            w.words(STATUS, "Return keeps it");
            w.words(WORLD, "Collision follows");
            w.check(w.h.overlay.iter().any(|o| o.text == "Pull out 0.35"), "missing Pull out 0.35 chip");
            let wall = wall()?;
            ensure!(w.app.modeling.session.collision_state(wall.room) == CollisionState::Pending, "no pending rebuild");
            wall.surface(&w.app, DISTANCE, wall.old)
        });
        w.step("keep", |w| {
            w.click("###geometry-keep-it")?;
            w.settled()?;
            w.words(WORLD, "Closed   Collision in step");
            let wall = wall()?;
            ensure!(w.app.desk().whole_trying().is_none(), "still a preview");
            wall.surface(&w.app, DISTANCE, wall.old).with_context(|| format!("Keep reported {:?}", w.app.unseen_error()))?;
            in_step(&w.app, wall)
        });
        w.step("pull-picture", |w| {
            let (field, edit) = wall()?.bounds(w)?;
            w.compare(&selected, field, edit, true)
        });
        w.step("other-side", |w| {
            let wall = wall()?;
            w.look(wall.eye(1.), wall.centre)?;
            w.project(wall.cap(DISTANCE))?;
            Ok(())
        });
        w.step("undo", |w| {
            w.check(w.app.can_undo() && !w.app.edit_steps(true, 1).is_empty(), "Geometry missing from Undo history");
            w.shortcut(Key::Z, false)?;
            w.settled()?;
            let wall = wall()?;
            ensure!(w.app.modeling.session.collision_state(wall.room) == CollisionState::File, "collision did not undo");
            wall.surface(&w.app, 0., wall.old)
        });
        w.step("redo", |w| {
            w.check(w.app.can_redo() && !w.app.edit_steps(false, 1).is_empty(), "Geometry missing from Redo history");
            w.shortcut(Key::Z, true)?;
            w.settled()?;
            let wall = wall()?;
            wall.surface(&w.app, DISTANCE, wall.old)?;
            in_step(&w.app, wall)
        });
        w.step("cut-place", |w| place_from_cut(w, wall()?));
        w.step("cut-shared-copy", linked_copy);
        w.step("cut-undo", |w| undo_cut(w, wall()?));
        w.step("collision", |w| {
            if w.h.scene.find(&format!("{PANE}>###geometry-collision")).is_err() {
                w.reveal(PANE, "###geometry-options")?;
                w.click("###geometry-options")?;
            }
            w.reveal(PANE, "###geometry-collision")?;
            w.words(PANE, "Keep it in step");
            w.reveal(PANE, SAVE)?;
            w.words(PANE, "Collision in step");
            in_step(&w.app, wall()?)
        });
        let slot = wall().and_then(|wall| material(&w.app, wall));
        let paint_slot = || slot.as_ref().copied().map_err(|e| anyhow!("{e}"));
        let unpainted = w.last.clone();
        w.step("material", |w| paint(w, wall()?, paint_slot()?));
        w.step("material-picture", |w| {
            let (field, edit) = wall()?.bounds(w)?;
            w.compare(&unpainted, field, edit, true)
        });
        w.step("material-row", |w| material_row(w, wall()?, paint_slot()?));
        w.step("round-edge", |w| round_edge(w, wall()?, paint_slot()?));
        if let (Ok(wall), Ok(slot)) = (wall(), paint_slot()) {
            ops::all(&mut w, wall, slot);
        }
        w.step("room-properties", |w| room_properties(w, wall()?));
        w.step("refused-bridge", refuse);
        w.step("finished-wall", |w| {
            if w.app.unseen_error().is_some() {
                w.click("###status-dismiss")?;
            }
            let [l, t, r, b] = w.view()?;
            w.input(Step::Move(point([(l + r) / 2., (t + b) / 2.])))?;
            w.h.hold(Key::ModAlt, true);
            let deselect = w.key(Key::A);
            w.h.hold(Key::ModAlt, false);
            deselect?;
            w.settled()?;
            ensure!(w.app.desk().whole_rooms_selected().is_empty(), "selection obscures the wall");
            wall()?.surface(&w.app, DISTANCE, paint_slot()?)
        });
        let finished = w.last.clone();
        save(&mut w);
        drop(w);

        let mut w = run.open()?;
        w.level(MAP);
        w.step("reopen", |w| {
            geometry(w)?;
            w.check(w.app.laid_geometry() == Some("scratch"), "the saved patch was not loaded");
            let wall = wall()?;
            face_mode(w, true)?;
            w.look(wall.eye(-1.), wall.centre)?;
            wall.surface(&w.app, DISTANCE, paint_slot()?)
        });
        w.step("changed", |w| {
            let (field, edit) = wall()?.bounds(w)?;
            w.compare(&original, field, edit, true)
        });
        w.step("reopened-side", |w| {
            let wall = wall()?;
            w.look(wall.eye(1.), wall.centre)
        });
        w.step("retained", |w| {
            let (field, edit) = wall()?.bounds(w)?;
            w.compare(&finished, field, edit, false)
        });
        w.step("game", |w| game(w, wall()?, paint_slot()?));
        Ok(())
    })
}
