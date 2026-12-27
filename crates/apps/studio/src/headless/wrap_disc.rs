//! What is said of how a real weapon's pictures lie on it
//! (`model.wrap.read`), by its counts.

use std::collections::BTreeSet;
use std::sync::Arc;

use anyhow::{Result, anyhow};
use geometry_edit::mesh_edit::Mesh;
use geometry_edit::{Target as MeshTarget, TargetKind};
use serde_json::{Value, json};

use super::tagdata_1::{disc_map, find_tag};
use crate::app::modeling::ModelAction;
use crate::app::model_view::bench::Bench;
use crate::app::model_view::laid::{Laid, Made};
use crate::app::model_view::wrap_edit::WrapOp;
use crate::app::model_view::wrap_paint::Paint;
use crate::app::{Action, App, ToolKind};

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn what_is_wrong_with_the_hammers_wrap_is_found() -> Result<()> {
    let iso = super::cine_shots::disc().ok_or_else(|| anyhow!("missing disc/halo2.iso or H2_DISC"))?;
    let (_temp, mut app) = disc_map(&iso, "08b_deltacontrol");
    let tag = find_tag(&app, *b"weap", "gravity_hammer").ok_or_else(|| anyhow!("the level has no hammer"))?;
    let all = crate::api::Api::new().call(&mut app, "model.wrap.read", json!({ "tag": tag.0 })).map_err(|e| anyhow!("{e}"))?;
    let lies = &all["lies"];
    eprintln!("the hammer's wrap: {lies}");
    assert_eq!((&lies["faces"], &lies["size"]), (&json!(1169), &json!([256, 256])));
    let check = &lies["check"];
    let worn = crate::api::Api::new().call(&mut app, "model.wrap.read", json!({ "tag": tag.0, "worn": true })).map_err(|e| anyhow!("{e}"))?;
    eprintln!("the hammer's pictures are also worn by: {}", worn["worn"]);
    let count = |of: &str| check[of].as_array().map(Vec::len);
    assert_eq!((count("far"), count("nowhere"), count("over")), (Some(163), Some(13), Some(4)), "{check}");
    // They are alike, and each is as far over: one shape, four times.
    for piece in check["over"].as_array().into_iter().flatten() {
        let dots = piece["pixels"].as_f64().unwrap_or(0.0);
        assert!((dots - 1.5).abs() < 0.1, "{dots}");
        assert_eq!(piece["faces"].as_array().map(Vec::len), Some(30), "{piece}");
    }
    assert_eq!(check["around"], Value::Array(Vec::new()), "nothing goes round");
    assert_eq!(lies["pieces"], json!(21));
    assert!(check["places"].as_u64().is_some_and(|n| n < 21), "{check}");
    Ok(())
}

type Meshes = Vec<(MeshTarget, Arc<Mesh>)>;

/// The meshes of the parts of `tag`'s model that are drawn from near, and
/// those that are from further away, as they are.
fn copies(app: &mut App, tag: map::TagId) -> Result<(Meshes, Meshes), String> {
    let near = app.wrap_meshes(tag)?;
    let ours = |s: usize| near.iter().any(|(t, _)| t.index as usize == s);
    let mode = near[0].0.tag;
    let sections: BTreeSet<usize> = app.model_copies(mode)?.into_iter().filter(|c| c.sections.first().is_some_and(|s| ours(*s))).flat_map(|c| c.sections).filter(|s| !ours(*s)).collect();
    let targets: Vec<MeshTarget> = sections.into_iter().map(|s| MeshTarget::new(TargetKind::ModeSection, mode, s as u32)).collect();
    if let Some(why) = app.open_meshes(&targets)?.into_iter().next() {
        return Err(why);
    }
    let far = targets.into_iter().filter_map(|t| Some((t, app.modeling.session.mesh(t)?.clone()))).collect();
    Ok((near, far))
}

/// What each face of the material shows at its middle, on each of the
/// material's pictures of colours that lies once.
fn shown(app: &mut App, meshes: &Meshes, of: &Made) -> Result<Vec<[u8; 3]>, String> {
    let once = of.sheets.iter().filter(|s| s.name != "Bump map" && s.tile.unwrap_or_default().times == [1.0; 2]);
    let pictures: Vec<_> = once.map(|s| app.worn_picture(s.bitmap, s.image)).collect::<Result<_, _>>()?;
    let mut out = Vec::new();
    for (_, mesh) in meshes {
        for f in mesh.face_ids().filter(|f| mesh.face_material(*f) == of.material) {
            let uv: Vec<[f32; 2]> = mesh.face_corners(f).iter().map(|c| c.uv).collect();
            let mid = [0, 1].map(|i| uv.iter().map(|p| p[i]).sum::<f32>() / uv.len() as f32);
            for p in &pictures {
                let [x, y] = [(0, p.width), (1, p.height)].map(|(i, long)| ((mid[i].rem_euclid(1.0) * long as f32) as u32).min(long - 1));
                let at = (y * p.width + x) as usize * 4;
                out.push([p.rgba[at], p.rgba[at + 1], p.rgba[at + 2]]);
            }
        }
    }
    Ok(out)
}

/// The hammer's pieces are packed with their paint: its faces show what they
/// did, from near and from further away, its shape and its pictures can be
/// saved, and one Undo has all of it back. Its shape is in a file every level
/// shares, so the level gets a copy of its own.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn the_hammer_looks_as_it_did_once_its_pieces_are_packed() -> Result<()> {
    let iso = super::cine_shots::disc().ok_or_else(|| anyhow!("missing disc/halo2.iso or H2_DISC"))?;
    let (_temp, mut app) = disc_map(&iso, "08b_deltacontrol");
    let tag = find_tag(&app, *b"weap", "gravity_hammer").ok_or_else(|| anyhow!("the level has no hammer"))?;
    let why = |e: String| anyhow!(e);
    let piece = app.model_view_pose(tag).map_err(why)?.piece;
    let made = app.model_materials(&piece);
    let of = made.iter().find(|m| !m.sheets.is_empty()).ok_or_else(|| anyhow!("no material has a picture"))?;
    let size = app.worn_picture(of.sheets[0].bitmap, of.sheets[0].image).map_err(why)?;
    let laid = Laid::new(&piece, of.material, of.sheets[0].tile.unwrap_or_default(), [size.width, size.height]);

    let (near, plain) = copies(&mut app, tag).map_err(why)?;
    let before = [shown(&mut app, &near, of).map_err(why)?, shown(&mut app, &plain, of).map_err(why)?];
    let done = app.wrap_edit(tag, &laid, &[], WrapOp::Pack, Paint::default()).map_err(why)?;
    let (near, plain) = copies(&mut app, tag).map_err(why)?;
    let after = [shown(&mut app, &near, of).map_err(why)?, shown(&mut app, &plain, of).map_err(why)?];
    let other = |a: &[u8; 3], b: &[u8; 3]| a.iter().zip(b).any(|(a, b)| a.abs_diff(*b) > 40);
    let off = [0, 1].map(|n| before[n].iter().zip(&after[n]).filter(|(a, b)| other(a, b)).count());
    let all = [0, 1].map(|n| before[n].len());
    eprintln!("the hammer, packed: {} of {} middles show another colour, and {} of {} on its {} plainer copies; said {:?}", off[0], all[0], off[1], all[1], plain.len(), done.said);
    assert_eq!(all, [0, 1].map(|n| after[n].len()));
    assert!(off[0] * 10 < all[0], "{off:?} of {all:?}");
    assert!(all[1] > 0, "it has plainer copies");
    // A plainer face goes over the edges of the pieces it stands for.
    assert!(off[1] * 5 < all[1], "{off:?} of {all:?}");
    let changes = app.bitmap_changes();
    assert_eq!(changes.refusal, None);
    assert!(!changes.raw_patches.is_empty() || !changes.raw_appends.is_empty(), "its pictures were painted");
    let shape = app.geometry_writes();
    assert_eq!(shape.refusal, None);
    assert!(!shape.raw_appends.is_empty(), "the level has a shape of its own");
    assert!(shape.raw_patches.iter().all(|p| p.block.file == map::ResourceFile::Local), "the shared file is not written");
    // The game's own shape is in the package then, so it goes nowhere.
    app.dispatch(Action::SetAllowUnverifiedGeometry(true));
    let saved = app.save_mesh_edits(None).map_err(|e| anyhow!("{e}"))?;
    let patch = std::fs::read(app.data_root().join("packages").join(&saved.package).join(&saved.patch))?;
    assert!(content::disc_mark::holds(&patch), "the package says it is built from the disc");
    assert!(app.open_map_stays(content::disc_mark::Way::Export).is_some());

    app.dispatch(Action::Model(ModelAction::Undo));
    let (near, plain) = copies(&mut app, tag).map_err(why)?;
    assert_eq!([shown(&mut app, &near, of).map_err(why)?, shown(&mut app, &plain, of).map_err(why)?], before);
    assert!(!app.textures.is_edited());
    Ok(())
}

/// A material nobody else has is given its own of a picture others wear: it
/// looks as it did, nobody else wears it, it can be saved, and one Undo has
/// all of it back.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn a_material_gets_a_picture_of_its_own() -> Result<()> {
    let iso = super::cine_shots::disc().ok_or_else(|| anyhow!("missing disc/halo2.iso or H2_DISC"))?;
    let (_temp, mut app) = disc_map(&iso, "08b_deltacontrol");
    let why = |e: String| anyhow!(e);
    let graph = app.worn_graph().map_err(why)?;
    let mut found = None;
    for (mode, _) in &graph.modes {
        let Ok(posed) = app.model_view_pose(*mode) else { continue };
        let made = app.model_materials(&posed.piece);
        let fits = |m: &&Made| app.own_pictures_off(&graph, *mode, m).is_none() && app.also_worn(&graph, *mode, m).many().is_some();
        if let Some(m) = made.iter().find(fits) {
            found = Some((*mode, m.clone()));
            break;
        }
    }
    let (mode, made) = found.ok_or_else(|| anyhow!("every picture is on one model alone"))?;
    let now = |app: &mut App| -> Result<Made> {
        let piece = app.model_view_pose(mode).map_err(why)?.piece;
        app.model_materials(&piece).into_iter().find(|m| m.material == made.material).ok_or_else(|| anyhow!("the material is gone"))
    };
    let pictures = |app: &App, of: &Made| of.sheets.iter().map(|s| app.worn_picture(s.bitmap, s.image).map(|p| p.rgba)).collect::<Result<Vec<_>, _>>();

    let many = app.own_pictures(&graph, mode, &made).map_err(why)?;
    let own = now(&mut app)?;
    let moved = made.sheets.iter().zip(&own.sheets).filter(|(a, b)| a.bitmap == b.bitmap && a.image != b.image).count();
    eprintln!("a picture of its own: {many} of the {} of {}", made.sheets.len(), made.shader);
    assert!(many > 0 && moved >= many, "{:?}", own.sheets);
    assert!(app.also_worn(&graph, mode, &own).many().is_none());
    assert_eq!(pictures(&app, &own).map_err(why)?, pictures(&app, &made).map_err(why)?);
    // The model is drawn from the level with them in it.
    let (mut map, mut files) = app.painted_shown_map().map_err(why)?.open().map_err(why)?;
    for s in &own.sheets {
        crate::app::flat_picture::bitmap_picture(&mut map, &mut files, s.bitmap, s.image).map_err(why)?;
    }
    let changes = app.bitmap_changes();
    assert_eq!(changes.refusal, None);
    assert!(!changes.moved.is_empty(), "its bitmaps are written whole");

    app.dispatch(Action::UndoIn(ToolKind::Tags));
    assert_eq!(now(&mut app)?.sheets, made.sheets);
    assert!(!app.textures.is_edited());
    Ok(())
}

/// The launcher in the player's hands is packed with its paint, and the one
/// everybody else sees shows another picture there until it is matched. One
/// Undo has it as it was.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn the_held_launcher_is_matched_with_the_one_in_the_hands() -> Result<()> {
    let iso = super::cine_shots::disc().ok_or_else(|| anyhow!("missing disc/halo2.iso or H2_DISC"))?;
    let (_temp, mut app) = disc_map(&iso, "ascension");
    let tag = find_tag(&app, *b"weap", "rocket_launcher").ok_or_else(|| anyhow!("the level has no launcher"))?;
    let why = |e: String| anyhow!(e);
    let show = |app: &mut App, hands: bool| {
        let state = app.model_view.state_for(tag);
        state.set_bench(Bench::Wrap);
        state.show_hands(hands);
    };
    let first = |app: &mut App| -> Result<(Made, Laid)> {
        let piece = app.model_view_pose(tag).map_err(why)?.piece;
        let made = app.model_materials(&piece).into_iter().find(|m| !m.sheets.is_empty()).ok_or_else(|| anyhow!("no material has a picture"))?;
        let size = app.worn_picture(made.sheets[0].bitmap, made.sheets[0].image).map_err(why)?;
        let laid = Laid::new(&piece, made.material, made.sheets[0].tile.unwrap_or_default(), [size.width, size.height]);
        Ok((made, laid))
    };
    show(&mut app, false);
    let (held, lies) = first(&mut app)?;
    let (near, _) = copies(&mut app, tag).map_err(why)?;
    let before = shown(&mut app, &near, &held).map_err(why)?;

    show(&mut app, true);
    let (hands, laid) = first(&mut app)?;
    let two = {
        let target = app.model_setup(tag).map_err(why)?.target;
        app.wrap_two(&target).ok_or_else(|| anyhow!("the launcher has one model"))?
    };
    assert!(two.hands && two.same, "both wear one picture");
    app.wrap_edit(tag, &laid, &[], WrapOp::Pack, Paint::default()).map_err(why)?;
    let off = |app: &mut App| -> Result<usize> {
        let (near, _) = copies(app, tag).map_err(why)?;
        let now = shown(app, &near, &held).map_err(why)?;
        assert_eq!(now.len(), before.len());
        Ok(before.iter().zip(&now).filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 40)).count())
    };
    show(&mut app, false);
    let unmatched = off(&mut app)?;
    show(&mut app, true);
    let said = app.wrap_match(tag).map_err(why)?;
    show(&mut app, false);
    let matched = off(&mut app)?;
    eprintln!("the launcher: {} faces in the hands, {} held, both of {}; packed in the hands, {unmatched} of {} held middles show another colour, and {matched} once matched; said {said:?}", laid.faces(), lies.faces(), hands.shader, before.len());
    assert!(matched < unmatched, "{matched} of {unmatched}");
    app.dispatch(Action::Model(ModelAction::Undo));
    assert_eq!(off(&mut app)?, unmatched, "the match alone is taken back");
    Ok(())
}
