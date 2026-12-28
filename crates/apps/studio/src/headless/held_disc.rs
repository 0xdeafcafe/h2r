//! How much of the disc's geometry a saved patch gives, by the kind of edit
//! (`geometry_edit::held`), as it is first written and with short copies: the
//! figures are kept with the patch's size and how long it took
//! (`headless::note`), and the mark follows them.

use std::time::Instant;

use anyhow::{Result, anyhow, bail};
use geometry_edit::held::Held;
use geometry_edit::mesh_edit::{Brush, FaceId, Mesh, MeshOp, SelectHow, SelectMode, Stroke};
use geometry_edit::{Target, TargetInfo, TargetKind};
use map::FourCC;

use super::note;
use super::tagdata_1::{disc_map, find_tag};
use crate::app::bsp_edit::geometry_map;
use crate::app::{Action, App};

fn level() -> Result<(crate::app::shell_tests::Temp, App)> {
    let iso = super::cine_shots::disc().ok_or_else(|| anyhow!("missing disc/halo2.iso or H2_DISC"))?;
    let (temp, mut app) = disc_map(&iso, "08b_deltacontrol");
    app.dispatch(Action::SetAllowUnverifiedGeometry(true));
    Ok((temp, app))
}

/// What the patch of the edits holds once it is finished, as `what`.
fn figures(app: &App, what: &str) -> Result<Held> {
    let why = |e: String| anyhow!("{what}: {e}");
    let source = app.session.source().cloned().ok_or_else(|| anyhow!("no level is open"))?;
    let changes = app.geometry_writes();
    if let Some(e) = &changes.refusal {
        bail!("{what}: {e}");
    }
    let base = source.read_base()?;
    let edited = geometry_map(&source, &changes).map_err(why)?;
    let started = Instant::now();
    let patch = content::patch::diff(&base, &edited, what).bytes;
    let (size, wrote) = (patch.len(), started.elapsed());
    let started = Instant::now();
    let held = app.held_of_the_disc(&source, &base, &edited, &patch).map_err(why)?;
    note(&format!("{what}: a patch of {size} bytes, written in {wrote:?}; {held}; read in {:?}", started.elapsed()));

    // As a save finishes it: read, written with the copies, read again.
    let started = Instant::now();
    let (short, left) = app.copied_short(&source, &base, &edited, patch).map_err(why)?;
    let took = started.elapsed();
    note(&format!(
        "{what}, with short copies: a patch of {} bytes, {took:?} more; {left}; {} of the disc's rows were found byte for byte, {} still are",
        short.len(),
        held.known.len(),
        left.known.len()
    ));
    // The map it makes is the edited one, by the reader every device has.
    let made = scenario_edit::save::carry::lay_patch(base.clone(), content_hash::Sha256::of(&base), &short)?;
    assert!(made == edited, "{what}: the patch with short copies makes another map");
    assert!(left.bytes() <= held.bytes(), "{what}: {left}, and {held} before");
    if held.is_the_discs() {
        assert!(left.known.is_empty(), "{what}: {} rows the disc has are still given", left.known.len());
    }
    Ok(left)
}

/// Saves the edits: whether the patch has the mark.
fn marked(app: &mut App) -> Result<bool> {
    let saved = app.save_mesh_edits(None).map_err(|e| anyhow!("{e}"))?;
    let patch = std::fs::read(app.data_root().join("packages").join(&saved.package).join(&saved.patch))?;
    Ok(content::disc_mark::holds(&patch))
}

/// The level's own targets of `kind`, the ones with most corners first.
fn targets(app: &mut App, kind: TargetKind) -> Result<Vec<TargetInfo>> {
    let mut all = app.modeling_targets(None).map_err(|e| anyhow!(e))?;
    all.retain(|t| t.target.kind == kind);
    all.sort_by_key(|t| std::cmp::Reverse(t.vertices));
    Ok(all)
}

fn open(app: &mut App, t: Target) -> Result<Mesh> {
    app.sync_modeling();
    if let Some(why) = app.open_meshes(&[t]).map_err(|e| anyhow!(e))?.into_iter().next() {
        bail!("{}: {why}", t.id());
    }
    let mesh = app.modeling.session.mesh(t).ok_or_else(|| anyhow!("{} does not open", t.id()))?;
    Ok(Mesh::clone(mesh))
}

/// Moves by `by`.
fn moved(by: [f32; 3]) -> MeshOp {
    let [x, y, z] = by;
    MeshOp::Transform { matrix: [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, y], [0.0, 0.0, 1.0, z]], pivot: None }
}

/// `edit` on the first face of `t` where the collision still compiles.
fn on_a_face(app: &mut App, t: Target, edit: impl Fn([f32; 3]) -> MeshOp) -> Result<()> {
    let mesh = open(app, t)?;
    let mut why = "it has no face".to_owned();
    for f in mesh.face_ids().take(80) {
        let ops = [
            MeshOp::Mode { mode: SelectMode::Face },
            MeshOp::Select { ids: vec![f.0], how: SelectHow::Set },
            edit(mesh.face_normal(f).map(|c| c * 0.02)),
        ];
        let session = &mut app.modeling.session;
        match session.apply(t, &ops, None) {
            Ok(_) => match session.changes() {
                Ok(_) => return Ok(()),
                Err(e) => {
                    session.undo();
                    why = e.to_string();
                }
            },
            Err(e) => why = e.to_string(),
        }
    }
    bail!("no face of {} can be edited so: {why}", t.id())
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn an_edited_collision_models_patch_is_measured() -> Result<()> {
    let (_temp, mut app) = level()?;
    let all = targets(&mut app, TargetKind::Coll)?;
    let mut done = 0;
    // A large one, one in the middle and a small one.
    for size in [600, 150, 24] {
        let Some(t) = all.iter().find(|t| t.vertices <= size) else { continue };
        let (t, what) = (t.target, format!("{} of {} corners", t.tag_name, t.vertices));
        let edits: [(&str, fn([f32; 3]) -> MeshOp); 2] = [("a face moved", moved), ("a face drawn out", |offset| MeshOp::ExtrudeFaces { offset })];
        for (kind, edit) in edits {
            if let Err(e) = on_a_face(&mut app, t, edit) {
                note(&format!("{what}, {kind}: {e}"));
                continue;
            }
            figures(&app, &format!("{what}, {kind}"))?;
            assert!(app.modeling.session.compiles_collision());
            // Each save makes the patch once more, so one stands for all.
            assert!(done > 0 || marked(&mut app)?, "until it is measured, collision compiled again is the disc's");
            app.modeling.session.undo();
            done += 1;
        }
    }
    assert!(done > 0, "no collision model of the level took an edit");
    Ok(())
}

/// Strokes that raise the ground, up to `want` of them, on the largest areas
/// that take one: how many there are.
pub(super) fn sculpt(app: &mut App, radius: f32, height: f32, want: usize) -> Result<usize> {
    let (mut done, mut why) = (0, "no area has any ground".to_owned());
    for t in targets(app, TargetKind::Cluster)?.into_iter().take(24).map(|t| t.target) {
        let mesh = open(app, t)?;
        let ground: Vec<FaceId> = mesh.face_ids().filter(|f| mesh.face_normal(*f)[2] > 0.95).collect();
        for f in ground.iter().step_by(ground.len() / 8 + 1) {
            let stroke = MeshOp::Sculpt(Stroke::dab(Brush::Raise, mesh.face_center(*f), radius, height));
            let session = &mut app.modeling.session;
            match session.apply(t, &[stroke], None) {
                Ok(_) => match session.changes() {
                    Ok(_) => done += 1,
                    Err(e) => {
                        session.undo();
                        why = e.to_string();
                    }
                },
                Err(e) => why = e.to_string(),
            }
            if done == want {
                return Ok(done);
            }
        }
    }
    if done == 0 {
        bail!("no area takes a stroke: {why}");
    }
    Ok(done)
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn a_sculpted_levels_patch_is_measured_a_little_and_a_lot() -> Result<()> {
    for (what, radius, height, want) in [("a little", 0.5, 0.05, 1), ("a lot", 4.0, 0.6, 8)] {
        // Each on a level nothing was done to.
        let (_temp, mut app) = level()?;
        let strokes = sculpt(&mut app, radius, height, want)?;
        figures(&app, &format!("the level sculpted {what}, in {strokes} strokes of {radius}"))?;
        assert!(app.modeling.session.compiles_collision());
        assert!(marked(&mut app)?, "until it is measured, collision compiled again is the disc's");
    }
    Ok(())
}

/// One corner of `t` moved `part` of the way to the middle, away from it when
/// that is less than nothing.
fn corner(app: &mut App, t: Target, part: f32) -> Result<()> {
    let mesh = open(app, t)?;
    let all: Vec<_> = mesh.vert_ids().map(|v| mesh.position(v)).collect();
    let mid = [0, 1, 2].map(|k| all.iter().map(|p| p[k]).sum::<f32>() / all.len() as f32);
    let v = mesh.vert_ids().next().ok_or_else(|| anyhow!("{} has no corner", t.id()))?;
    let at = mesh.position(v);
    let ops = [
        MeshOp::Mode { mode: SelectMode::Vert },
        MeshOp::Select { ids: vec![v.0], how: SelectHow::Set },
        moved([0, 1, 2].map(|k| (mid[k] - at[k]) * part)),
    ];
    app.modeling.session.apply(t, &ops, None).map_err(|e| anyhow!("{e}"))?;
    Ok(())
}

/// A part in a file every level shares is written whole, and so is every part
/// of a model whose box grew. A corner moved in a part of the level's own is
/// the maker's alone.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn a_moved_corners_patch_has_the_mark_when_the_rest_of_the_model_is_in_it() -> Result<()> {
    let (_temp, mut app) = level()?;
    let tag = find_tag(&app, *b"weap", "gravity_hammer").ok_or_else(|| anyhow!("the level has no hammer"))?;
    let hammer = app.wrap_meshes(tag).map_err(|e| anyhow!(e))?[0].0;
    corner(&mut app, hammer, 0.05)?;
    let held = figures(&app, "the hammer in the shared file, a corner moved")?;
    assert!(held.is_the_discs() && marked(&mut app)?, "{held}");
    app.modeling.session.undo();

    let modes: Vec<_> = app.tags.tags().iter().filter(|t| t.group == FourCC(*b"mode")).map(|t| t.id).collect();
    let own = modes.into_iter().find_map(|m| {
        let sections = app.modeling_targets(Some(m)).ok()?;
        sections.into_iter().find(|t| t.local && (60..3000).contains(&t.vertices))
    });
    let own = own.ok_or_else(|| anyhow!("no model of the level's own has a part of that size"))?;
    let what = format!("{} of {} corners", own.tag_name, own.vertices);
    corner(&mut app, own.target, 0.05)?;
    let held = figures(&app, &format!("{what}, one moved"))?;
    assert!(!held.is_the_discs() && !marked(&mut app)?, "{held}");
    app.modeling.session.undo();
    corner(&mut app, own.target, -40.0)?;
    let held = figures(&app, &format!("{what}, one moved out of the model's box"))?;
    assert!(held.is_the_discs() && marked(&mut app)?, "{held}");
    Ok(())
}
