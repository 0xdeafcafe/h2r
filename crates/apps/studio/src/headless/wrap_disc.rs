//! What is said of how a real weapon's pictures lie on it
//! (`model.wrap.read`), by its counts.

use std::collections::BTreeSet;
use std::sync::Arc;

use anyhow::{Result, anyhow};
use geometry_edit::mesh_edit::Mesh;
use geometry_edit::{Target as MeshTarget, TargetKind};
use serde_json::{Value, json};

use super::note;
use super::tagdata_1::{disc_map, find_tag};
use crate::app::modeling::ModelAction;
use crate::app::model_view::bench::Bench;
use crate::app::model_view::laid::{Laid, Made, others};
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
    note(&format!("the hammer's wrap: {lies}"));
    assert_eq!((&lies["faces"], &lies["size"]), (&json!(1169), &json!([256, 256])));
    let check = &lies["check"];
    let worn = crate::api::Api::new().call(&mut app, "model.wrap.read", json!({ "tag": tag.0, "worn": true })).map_err(|e| anyhow!("{e}"))?;
    note(&format!("the hammer's pictures are also worn by: {}", worn["worn"]));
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

/// The first material `tag` shows that has a picture, and how that lies.
fn first(app: &mut App, tag: map::TagId) -> Result<(Made, Laid), String> {
    let piece = app.model_view_pose(tag)?.piece;
    let all = app.model_materials(&piece);
    let made = all.iter().find(|m| !m.sheets.is_empty()).ok_or("no material has a picture")?.clone();
    let size = app.worn_picture(made.sheets[0].bitmap, made.sheets[0].image)?;
    let laid = Laid::new(&piece, made.material, made.sheets[0].tile.unwrap_or_default(), [size.width, size.height]);
    let there = others(&piece, &all, made.material);
    Ok((made, laid.with_others(there)))
}

/// How many of `now` are another colour than they were `before`.
fn other(before: &[[u8; 3]], now: &[[u8; 3]]) -> usize {
    assert_eq!(before.len(), now.len());
    before.iter().zip(now).filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 40)).count()
}

/// The hammer's pieces are packed with their paint: its faces show what they
/// did, its shape and its pictures can be saved, and one Undo has all of it
/// back. Its shape is in a file every level shares, so the level gets a copy
/// of its own.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn the_hammer_looks_as_it_did_once_its_pieces_are_packed() -> Result<()> {
    let iso = super::cine_shots::disc().ok_or_else(|| anyhow!("missing disc/halo2.iso or H2_DISC"))?;
    let (_temp, mut app) = disc_map(&iso, "08b_deltacontrol");
    let tag = find_tag(&app, *b"weap", "gravity_hammer").ok_or_else(|| anyhow!("the level has no hammer"))?;
    let why = |e: String| anyhow!(e);
    let (of, laid) = first(&mut app, tag).map_err(why)?;
    let (near, plain) = copies(&mut app, tag).map_err(why)?;
    assert!(plain.is_empty(), "it is one mesh from near and from far");
    let before = shown(&mut app, &near, &of).map_err(why)?;
    // They take more than the picture has, with nothing else on it too.
    let fits = app.pack_widths(tag, &laid).map_err(why)?;
    note(&format!("the hammer, to be packed: {fits:?}"));
    assert!(fits.shrinks() && fits.own.is_none(), "{fits:?}");
    assert!(app.wrap_edit(tag, &laid, &[], WrapOp::Pack, Paint::default()).is_err(), "smaller only when asked");
    assert!(!app.textures.is_edited() && shown(&mut app, &near, &of).map_err(why)? == before, "nothing is changed then");
    let done = app.wrap_edit(tag, &laid, &[], WrapOp::PackSmall, Paint::default()).map_err(why)?;
    let (near, _) = copies(&mut app, tag).map_err(why)?;
    let off = other(&before, &shown(&mut app, &near, &of).map_err(why)?);
    note(&format!("the hammer, packed: {off} of {} middles show another colour; said {:?}", before.len(), done.said));
    assert!(off * 10 < before.len(), "{off} of {}", before.len());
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
    let (near, _) = copies(&mut app, tag).map_err(why)?;
    assert!(shown(&mut app, &near, &of).map_err(why)? == before, "one Undo has it as it was");
    assert!(!app.textures.is_edited());
    Ok(())
}

/// The launcher everybody else sees has a plainer mesh for further away,
/// which goes along when the near one is packed. Its grip shares a picture
/// with its body and its tubes, so the pieces are laid round those.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn the_launchers_plainer_copy_goes_along_when_it_is_packed() -> Result<()> {
    let iso = super::cine_shots::disc().ok_or_else(|| anyhow!("missing disc/halo2.iso or H2_DISC"))?;
    let (_temp, mut app) = disc_map(&iso, "ascension");
    let tag = find_tag(&app, *b"weap", "rocket_launcher").ok_or_else(|| anyhow!("the level has no launcher"))?;
    let why = |e: String| anyhow!(e);
    let state = app.model_view.state_for(tag);
    state.set_bench(Bench::Wrap);
    state.show_hands(false);
    let (of, laid) = first(&mut app, tag).map_err(why)?;
    let shows = |app: &mut App| -> Result<[Vec<[u8; 3]>; 2]> {
        let (near, plain) = copies(app, tag).map_err(why)?;
        Ok([shown(app, &near, &of).map_err(why)?, shown(app, &plain, &of).map_err(why)?])
    };
    let before = shows(&mut app)?;
    let done = app.wrap_edit(tag, &laid, &[], WrapOp::PackSmall, Paint::default()).map_err(why)?;
    let after = shows(&mut app)?;
    let (off, all) = ([0, 1].map(|n| other(&before[n], &after[n])), [0, 1].map(|n| before[n].len()));
    note(&format!("the held launcher, packed: {off:?} of {all:?} middles show another colour from near and from further away; said {:?}", done.said));
    assert!(!laid.others().is_empty() && all[1] > 0, "{all:?}");
    // They are smaller, and a plainer face goes over the edges of the pieces
    // it stands for.
    assert!((0..2).all(|n| off[n] * 4 < all[n]), "{off:?} of {all:?}");
    app.dispatch(Action::Model(ModelAction::Undo));
    assert!(shows(&mut app)? == before, "one Undo has it as it was");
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
        let fits = |m: &&Made| app.also_worn(&graph, *mode, m).many().is_some() && app.own_pictures_off(&graph, *mode, None, m).is_none();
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

    let many = app.own_pictures(&graph, mode, None, &made).map_err(why)?;
    let own = now(&mut app)?;
    let moved = made.sheets.iter().zip(&own.sheets).filter(|(a, b)| a.bitmap == b.bitmap && a.image != b.image).count();
    note(&format!("a picture of its own: {many} of the {} of {}", made.sheets.len(), made.shader));
    assert!(many > 0 && moved >= many, "{:?}", own.sheets);
    assert!(app.also_worn(&graph, mode, &own).many().is_none());
    assert!(app.own_pictures_off(&graph, mode, None, &own).is_some(), "it has its own already");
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

/// The grip of the launcher in the player's hands has no room to be packed at
/// its size beside the body and the tubes. It gets a picture of its own, which
/// the held one shows too, and is packed there at its size with its paint. The
/// held one is matched with it then: both look as they did. One Undo has the
/// other lie as it was.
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
    show(&mut app, false);
    let (held, _) = first(&mut app, tag).map_err(why)?;
    let (was, _) = copies(&mut app, tag).map_err(why)?;
    let before = shown(&mut app, &was, &held).map_err(why)?;

    show(&mut app, true);
    let (hands, laid) = first(&mut app, tag).map_err(why)?;
    assert_eq!(held.shader, hands.shader);
    let (near, _) = copies(&mut app, tag).map_err(why)?;
    let ours = shown(&mut app, &near, &hands).map_err(why)?;
    let two = {
        let target = app.model_setup(tag).map_err(why)?.target;
        app.wrap_two(&target).ok_or_else(|| anyhow!("the launcher has one model"))?
    };
    assert!(two.hands && two.same == Ok(true), "both wear one picture");
    assert!(two.faces.map_err(why)? > 0, "the held model has faces");

    let fits = app.pack_widths(tag, &laid).map_err(why)?;
    note(&format!("the launcher's grip in the hands, to be packed: {fits:?}"));
    assert!(fits.now.is_some_and(|now| now < 0.9) && fits.own == Some(1.0), "{fits:?}");
    assert!(app.wrap_edit(tag, &laid, &[], WrapOp::Pack, Paint::default()).is_err(), "smaller only when asked");
    let (graph, mode) = (app.worn_graph().map_err(why)?, app.model_view_pose(tag).map_err(why)?.piece.mode);
    let everyones = app.other_model(tag);
    assert!(everyones.is_some() && app.own_pictures_off(&graph, mode, None, &hands).is_some(), "the held one has its material");
    let copied = app.own_pictures(&graph, mode, everyones, &hands).map_err(why)?;
    show(&mut app, false);
    let (held, lies) = first(&mut app, tag).map_err(why)?;
    assert!(shown(&mut app, &was, &held).map_err(why)? == before, "the held one looks the same with the copies");
    show(&mut app, true);
    let (hands, laid) = first(&mut app, tag).map_err(why)?;
    assert!(laid.others().is_empty(), "nothing else lies on its own");
    assert!(app.own_pictures_off(&graph, mode, everyones, &hands).is_some(), "it has its own already");
    let packed = app.wrap_edit(tag, &laid, &[], WrapOp::Pack, Paint::default()).map_err(why)?.said;
    let (near, _) = copies(&mut app, tag).map_err(why)?;
    let in_hands = other(&ours, &shown(&mut app, &near, &hands).map_err(why)?);
    let off = |app: &mut App| -> Result<usize> {
        let (near, _) = copies(app, tag).map_err(why)?;
        Ok(other(&before, &shown(app, &near, &held).map_err(why)?))
    };
    show(&mut app, false);
    let unmatched = off(&mut app)?;
    show(&mut app, true);
    let said = app.wrap_match(tag).map_err(why)?;
    show(&mut app, false);
    let matched = off(&mut app)?;
    note(&format!(
        "the launcher: {} faces in the hands, {} held, both of {}, with {copied} pictures of its own; packed in the hands, {in_hands} of {} middles there show another colour, {packed:?}; of the {} held ones {unmatched}, and {matched} once matched, {said:?}",
        laid.faces(),
        lies.faces(),
        hands.shader,
        ours.len(),
        before.len()
    ));
    assert!(in_hands * 10 < ours.len(), "{in_hands} of {} in the hands", ours.len());
    assert!(matched * 10 < before.len(), "{matched} of {} held", before.len());
    let uvs = |all: &Meshes| -> Vec<[f32; 2]> { all.iter().flat_map(|(_, m)| m.face_ids().flat_map(move |f| m.face_corners(f))).map(|c| c.uv).collect() };
    let lie = |app: &mut App| -> Result<Vec<[f32; 2]>> { Ok(uvs(&copies(app, tag).map_err(why)?.0)) };
    assert!(lie(&mut app)? != uvs(&was), "it lies elsewhere too");
    app.dispatch(Action::Model(ModelAction::Undo));
    assert!(lie(&mut app)? == uvs(&was), "the match alone is taken back");
    assert_eq!(off(&mut app)?, unmatched);
    Ok(())
}
