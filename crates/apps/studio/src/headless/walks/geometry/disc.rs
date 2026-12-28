//! The tools that change what is there, on the triangles of a level from the
//! disc: each has to change the shape, go with one Undo and come back with
//! one Redo. What they made is then saved and looked for again.
use anyhow::{Context, Result, anyhow, ensure};
use dear_imgui_rs::Key;
use geometry_edit::Target;
use geometry_edit::mesh_edit::math::{add, dot, length, newell, scale, sub};
use geometry_edit::mesh_edit::seal::{Seal, seal};
use geometry_edit::mesh_edit::{EdgeId, FaceId, Mesh, MeshOp, SelectHow, SelectMode};
use scenario_edit::geometry::Ray;
use serde_json::json;
use studio_proto::method::{BSP_WHOLE_SELECT, BSP_WHOLE_SHAPE};

use super::super::{Walk, walk};
use super::ops::{kept, number};
use super::wall::Wall;
use super::{App, BuildOp, MAP, PANE, bar_tool, face_mode, geometry, material, save};

type Vec3 = [f32; 3];

/// Both sides of one wall, in one area.
#[derive(Clone, Copy)]
struct Through {
    room: Target,
    front: FaceId,
    back: FaceId,
    at: Vec3,
    way: Vec3,
    thick: f32,
}

/// What a tool may change: each corner's place, to a tenth of a millimetre,
/// each face's material, and how many edges are open.
#[derive(Clone, Debug, PartialEq)]
struct Shape {
    corners: Vec<[i64; 3]>,
    materials: Vec<u16>,
    open: usize,
}

impl Shape {
    fn of(app: &App) -> Self {
        let mut s = Self { corners: Vec::new(), materials: Vec::new(), open: 0 };
        for (_, m) in app.desk().whole_meshes() {
            s.corners.extend(m.vert_ids().map(|v| m.position(v).map(|n| (f64::from(n) * 10_000.).round() as i64)));
            s.materials.extend(m.face_ids().map(|f| m.face_material(f)));
            s.open += m.edge_ids().filter(|&e| m.edge_face_count(e) == 1).count();
        }
        s.corners.sort_unstable();
        s.materials.sort_unstable();
        s
    }
}

fn sealed(app: &App) -> Seal {
    let meshes = app.desk().whole_meshes();
    seal(&meshes.iter().map(|(_, m)| &**m).collect::<Vec<_>>())
}

/// `p` is on the line between two corners.
fn lies_on(p: Vec3, [a, b]: [Vec3; 2]) -> bool {
    length(sub(p, a)) + length(sub(b, p)) - length(sub(b, a)) < 1e-3
}

fn mesh(app: &App, room: Target) -> Result<&Mesh> {
    app.modeling.session.mesh(room).map(|m| &**m).context("the area is not open")
}

fn call(w: &mut Walk<'_>, method: &'static str, params: serde_json::Value) -> Result<()> {
    w.h.api.call(&mut w.app, method, params).map(|_| ()).map_err(|why| anyhow!("{method}: {}", why.message))
}

/// Picks `ids` of one area alone, as a click on each would.
fn pick(w: &mut Walk<'_>, room: Target, mode: SelectMode, ids: Vec<u32>) -> Result<()> {
    call(w, BSP_WHOLE_SELECT, json!({"none": true}))?;
    match mode {
        SelectMode::Edge => w.key(Key::Key2)?,
        _ => face_mode(w, true)?,
    }
    let ops = vec![MeshOp::Mode { mode }, MeshOp::Select { ids, how: SelectHow::Set }];
    w.app.modeling.session.apply_many(&[(room, ops)], None).map_err(|e| anyhow!("{e}"))?;
    w.settled()
}

/// `act` changes the level in one step, which goes with Undo and comes back.
/// The level is left as the tool made it.
fn changes(w: &mut Walk<'_>, name: &str, act: impl FnOnce(&mut Walk<'_>) -> Result<()>) -> Result<()> {
    let before = Shape::of(&w.app);
    act(w)?;
    w.settled()?;
    let after = Shape::of(&w.app);
    ensure!(after != before, "{name} left the level as it was: {:?}", w.app.unseen_error());
    w.shortcut(Key::Z, false)?;
    ensure!(Shape::of(&w.app) == before, "{name} was not one Undo step");
    w.shortcut(Key::Z, true)?;
    ensure!(Shape::of(&w.app) == after, "Redo did not bring {name} back");
    w.settled()
}

/// One that is done with no numbers to set.
fn at_once(w: &mut Walk<'_>, op: BuildOp) -> Result<()> {
    let was = Shape::of(&w.app);
    bar_tool(w, &format!("###{}", op.id()))?;
    if Shape::of(&w.app) == was {
        w.reveal(PANE, "###geometry-do")?;
        w.click("###geometry-do")?;
    }
    Ok(())
}

/// The face the wall shows where the eye looks at it.
fn front(app: &App, wall: Wall) -> Result<(Target, FaceId, u16)> {
    let ray = Ray { origin: wall.cap(0.5), dir: scale(wall.normal, -1.) };
    let hit = app.desk().whole_hit(&ray).context("a hole at the wall")?;
    ensure!(length(sub(hit.point, wall.centre)) < 0.01, "the wall is not where it was: {hit:?}");
    Ok((hit.target, hit.face, hit.material))
}

fn longest(m: &Mesh, face: FaceId) -> Result<(EdgeId, [Vec3; 2])> {
    let ends = |e| m.edge_verts(e).map(|v| m.position(v));
    let long = |e| {
        let [a, b] = ends(e);
        length(sub(b, a))
    };
    let edge = m.face_edges(face).into_iter().max_by(|&a, &b| long(a).total_cmp(&long(b))).context("a face with no edge")?;
    Ok((edge, ends(edge)))
}

fn has_corner(m: &Mesh, at: Vec3) -> bool {
    m.vert_ids().any(|v| length(sub(m.position(v), at)) < 0.005)
}

/// A thin wall whose two sides are faces of one area.
fn through(app: &App, not_near: Vec3) -> Option<Through> {
    let wide = |m: &Mesh, f: FaceId| {
        let p = m.face_positions(f);
        let around: f32 = (0..p.len()).map(|i| length(sub(p[(i + 1) % p.len()], p[i]))).sum();
        // The circle that fits in a triangle: twice its area by its sides.
        length(newell(&p)) / around > 0.12
    };
    app.desk().whole_meshes().iter().find_map(|(room, m)| {
        let upright: Vec<_> = m.face_ids()
            .filter(|&f| m.face_normal(f)[2].abs() < 0.1 && wide(m, f))
            .map(|f| (f, m.face_center(f), m.face_normal(f)))
            .collect();
        upright.iter().find_map(|&(front, at, way)| {
            if length(sub(at, not_near)) < 6. {
                return None;
            }
            upright.iter().find_map(|&(back, c, n)| {
                let to = sub(c, at);
                let thick = -dot(to, way);
                let aside = length(add(to, scale(way, thick)));
                (dot(n, way) < -0.99 && (0.05..1.5).contains(&thick) && aside < 0.4)
                    .then_some(Through { room: *room, front, back, at, way, thick })
            })
        })
    })
}

/// Insets `face`, takes its middle away and gives the edges left open.
fn opened(w: &mut Walk<'_>, room: Target, face: FaceId) -> Result<Vec<EdgeId>> {
    pick(w, room, SelectMode::Face, vec![face.0])?;
    changes(w, "Inset", |w| kept(w, BuildOp::Inset, |w| number(w, "geometry-inset", "0.05")))?;
    let m = mesh(&w.app, room)?;
    let inner: Vec<_> = m.selection().faces().collect();
    let round: Vec<_> = inner.iter().flat_map(|&f| m.face_edges(f)).collect();
    changes(w, "Delete", |w| at_once(w, BuildOp::Delete))?;
    let m = mesh(&w.app, room)?;
    let open: Vec<_> = round.into_iter().filter(|&e| m.is_edge(e) && m.edge_face_count(e) == 1).collect();
    ensure!(open.len() >= 3, "the inset left {} open edges", open.len());
    Ok(open)
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn every_tool_changes_a_level_from_the_disc() -> Result<()> {
    walk("geometry-disc-tools", |run| {
        let mut w = run.open()?;
        w.level(MAP);
        w.step("geometry", geometry);
        let wall = Wall::find(&w.app)?;
        let slot = material(&w.app, wall)?;
        w.step("base", |w| w.look(wall.eye(-1.), wall.centre));

        let mut cut_at = None;
        w.step("cut-across-triangles", |w| {
            let (edge, [a, b]) = longest(mesh(&w.app, wall.room)?, wall.face)?;
            pick(w, wall.room, SelectMode::Edge, vec![edge.0])?;
            let faces = |app: &App| app.desk().whole_meshes().iter().map(|(_, m)| m.face_count()).sum::<usize>();
            let was = faces(&w.app);
            let before = sealed(&w.app);
            changes(w, "Cut", |w| kept(w, BuildOp::Cut, |w| number(w, "geometry-cut-at", "20")))?;
            ensure!(faces(&w.app) >= was + 4, "Cut went through {} faces, not on past the first", faces(&w.app) - was);
            let m = mesh(&w.app, wall.room)?;
            let along = |t: f32| add(a, scale(sub(b, a), t));
            let at = [0.2, 0.8].map(along).into_iter().find(|&p| has_corner(m, p)).context("no corner a fifth along the edge")?;
            // A piece of an edge that was open is open still. Nothing else is:
            // both copies of an edge on a seam are cut.
            let new = sealed(&w.app).added_since(&before, 0);
            let torn: Vec<_> = new.open.iter().filter(|e| !before.open.iter().any(|of| e.iter().all(|&p| lies_on(p, *of)))).collect();
            ensure!(torn.is_empty() && new.non_manifold.is_empty(), "Cut opened the level: {torn:?} {:?}", new.non_manifold);
            cut_at = Some(at);
            Ok(())
        });
        w.step("fill", |w| {
            let (room, face, _) = front(&w.app, wall)?;
            let round = mesh(&w.app, room)?.face_edges(face);
            pick(w, room, SelectMode::Face, vec![face.0])?;
            changes(w, "Delete", |w| at_once(w, BuildOp::Delete))?;
            ensure!(front(&w.app, wall).is_err(), "Delete left the wall closed");
            let m = mesh(&w.app, room)?;
            ensure!(round.iter().all(|&e| m.is_edge(e)), "the opening is on a corner of the area: its edges went with the face");
            pick(w, room, SelectMode::Edge, round.iter().map(|e| e.0).collect())?;
            changes(w, "Fill", |w| at_once(w, BuildOp::Fill))?;
            front(&w.app, wall).map(|_| ())
        });
        w.step("material", |w| {
            let (room, face, _) = front(&w.app, wall)?;
            pick(w, room, SelectMode::Face, vec![face.0])?;
            changes(w, "The material", |w| {
                let card = format!("###geometry-material-{slot}");
                w.reveal(PANE, &card)?;
                w.click(&card)
            })?;
            ensure!(front(&w.app, wall)?.2 == slot, "the wall did not take material {slot}");
            Ok(())
        });

        let mut door = None;
        w.step("doorway", |w| {
            let at = through(&w.app, wall.centre).context("no wall here has both its sides in one area")?;
            w.look(add(at.at, scale(at.way, 2.)), at.at)?;
            let open = Shape::of(&w.app).open;
            let mut edges = opened(w, at.room, at.front)?;
            edges.extend(opened(w, at.room, at.back)?);
            pick(w, at.room, SelectMode::Edge, edges.iter().map(|e| e.0).collect())?;
            changes(w, "Bridge", |w| at_once(w, BuildOp::Bridge))?;
            ensure!(Shape::of(&w.app).open == open, "the doorway has open edges");
            clear(&w.app, at)?;
            door = Some(at);
            Ok(())
        });

        let mut flat = None;
        w.step("smooth", |w| {
            flat = Some(Shape::of(&w.app));
            let (room, face, _) = front(&w.app, wall)?;
            // Pulled first: a flat wall has nothing to smooth.
            pick(w, room, SelectMode::Face, vec![face.0])?;
            changes(w, "Pull", |w| kept(w, BuildOp::Pull, |w| number(w, "geometry-distance", "0.3")))?;
            let smooth = json!({"kind": "smooth", "iterations": 3, "factor": 0.5, "radius": 0});
            changes(w, "Smooth", |w| call(w, BSP_WHOLE_SHAPE, smooth))
        });
        w.step("flatten", |w| {
            let axis = wall.normal;
            let flat = json!({"kind": "dab", "brush": "flatten", "centre": wall.centre, "axis": axis, "radius": 0.6, "strength": 1, "falloff": "constant"});
            changes(w, "Flatten", |w| call(w, BSP_WHOLE_SHAPE, flat))
        });
        w.step("take-back-smooth", |w| {
            // The wall is left flat for the save. What is picked is a step
            // of Undo too.
            let flat = flat.take().context("nothing was smoothed")?;
            for _ in 0..16 {
                if Shape::of(&w.app) == flat {
                    return Ok(());
                }
                w.shortcut(Key::Z, false)?;
            }
            Err(anyhow!("Undo did not come back to the flat wall"))
        });
        save(&mut w);
        drop(w);

        let mut w = run.open()?;
        w.level(MAP);
        w.step("reopen", |w| {
            geometry(w)?;
            w.check(w.app.laid_geometry() == Some("scratch"), "the saved patch was not loaded");
            w.look(wall.eye(-1.), wall.centre)?;
            ensure!(front(&w.app, wall)?.2 == slot, "the material was not saved");
            let at = cut_at.context("nothing was cut")?;
            ensure!(has_corner(mesh(&w.app, wall.room)?, at), "the cut was not saved");
            Ok(())
        });
        w.step("reopen-doorway", |w| {
            let at = door.context("no doorway was made")?;
            w.look(add(at.at, scale(at.way, 2.)), at.at)?;
            clear(&w.app, at)
        });
        Ok(())
    })
}

/// Nothing stands in the doorway.
fn clear(app: &App, door: Through) -> Result<()> {
    let ray = Ray { origin: add(door.at, scale(door.way, 0.02)), dir: scale(door.way, -1.) };
    let Some(hit) = app.desk().whole_hit(&ray) else { return Ok(()) };
    let far = length(sub(hit.point, ray.origin));
    ensure!(far > door.thick + 0.02, "the doorway is closed {far} units in");
    Ok(())
}
