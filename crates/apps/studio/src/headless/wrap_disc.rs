//! What is said of how a real weapon's pictures lie on it
//! (`model.wrap.read`), by its counts.

use anyhow::{Result, anyhow};
use serde_json::{Value, json};

use super::tagdata_1::{disc_map, find_tag};
use crate::app::modeling::ModelAction;
use crate::app::model_view::laid::{Laid, Made};
use crate::app::model_view::wrap_edit::WrapOp;
use crate::app::model_view::wrap_paint::Paint;
use crate::app::{Action, App};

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
    let count = |of: &str| check[of].as_array().map(Vec::len);
    assert_eq!((count("far"), count("nowhere"), count("over")), (Some(163), Some(13), Some(1)), "{check}");
    let dots = check["over"][0]["pixels"].as_f64().unwrap_or(0.0);
    assert!((dots - 1.5).abs() < 0.1, "{dots}");
    assert_eq!(check["around"], Value::Array(Vec::new()), "nothing goes round");
    assert_eq!(lies["pieces"], json!(21));
    assert!(check["places"].as_u64().is_some_and(|n| n < 21), "{check}");
    Ok(())
}

/// What each face of the material shows at its middle, on each of the
/// material's pictures of colours that lies once.
fn shown(app: &mut App, tag: map::TagId, of: &Made) -> Result<Vec<[u8; 3]>, String> {
    let once = of.sheets.iter().filter(|s| s.name != "Bump map" && s.tile.unwrap_or_default().times == [1.0; 2]);
    let pictures: Vec<_> = once.map(|s| app.worn_picture(s.bitmap, s.image)).collect::<Result<_, _>>()?;
    let mut out = Vec::new();
    for (_, mesh) in app.wrap_meshes(tag)? {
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
/// did, its pictures can be saved, and one Undo has all of it back.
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

    let before = shown(&mut app, tag, of).map_err(why)?;
    let done = app.wrap_edit(tag, &laid, &[], WrapOp::Pack, Paint::default()).map_err(why)?;
    let after = shown(&mut app, tag, of).map_err(why)?;
    assert_eq!(before.len(), after.len());
    let far = |a: &[u8; 3], b: &[u8; 3]| a.iter().zip(b).any(|(a, b)| a.abs_diff(*b) > 40);
    let off = before.iter().zip(&after).filter(|(a, b)| far(a, b)).count();
    eprintln!("the hammer, packed: {off} of {} middles show another colour; said {:?}", before.len(), done.said);
    assert!(off * 10 < before.len(), "{off} of {}", before.len());
    let changes = app.bitmap_changes();
    assert_eq!(changes.refusal, None);
    assert!(!changes.raw_patches.is_empty() || !changes.raw_appends.is_empty(), "its pictures were painted");

    app.dispatch(Action::Model(ModelAction::Undo));
    assert_eq!(shown(&mut app, tag, of).map_err(why)?, before);
    assert!(!app.textures.is_edited());
    Ok(())
}
