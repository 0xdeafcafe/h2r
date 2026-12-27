//! What is painted on a real weapon's pictures, on the weapon as the game's
//! renderer draws it (docs/apps/studio/level-lights.md, "What is painted on
//! them").

use anyhow::{Result, anyhow};
use map::TagId;

use super::tagdata_1::{disc_map, find_tag};
use crate::app::model_view::{Orbit, Posed, camera_for};
use crate::app::object_picture::Still;
use crate::app::textures::BitmapAction;
use crate::app::{Action, App};
use bitmap_edit::LayerId;

const SIZE: [u32; 2] = [480, 360];

fn still(app: &mut App, posed: &Posed, seconds: f64) -> Result<Still> {
    let camera = camera_for(posed, &Orbit::default(), SIZE);
    let still = app.posed_still(posed, camera, SIZE, false, seconds).map_err(|e| anyhow!(e))?;
    anyhow::ensure!(!still.left_out.iter().any(|w| w.contains("painted")), "{:?}", still.left_out);
    Ok(still)
}

/// How many pixels of the two are not the same.
fn apart(a: &Still, b: &Still) -> usize {
    a.rgba.chunks_exact(4).zip(b.rgba.chunks_exact(4)).filter(|(a, b)| a != b).count()
}

/// Turns image `image` of `tag` upside down.
fn turn(app: &mut App, tag: TagId, image: usize) -> Result<()> {
    app.dispatch(Action::Bitmap(BitmapAction::Select { tag, image }));
    let open = app.textures.open.get_mut(&tag).ok_or_else(|| anyhow!("it did not open"))?;
    let layer = LayerId::new(image as u32, 0, 0);
    let was = open.bitmap.layer(layer).ok_or_else(|| anyhow!("it has no pixels"))?.canvas.to_rgba();
    let turned: Vec<u8> = was.rchunks_exact(4).flatten().copied().collect();
    open.bitmap.repaint(layer, &turned)?;
    Ok(())
}

/// Every picture that lies on the hammer shows on it as soon as it is
/// painted, the glow at the moments it is bright too, and goes when it is
/// undone, without the hammer being read again.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn the_hammer_wears_what_is_painted_before_it_is_saved() -> Result<()> {
    let iso = super::cine_shots::disc().ok_or_else(|| anyhow!("missing disc/halo2.iso or H2_DISC"))?;
    let (_temp, mut app) = disc_map(&iso, "08b_deltacontrol");
    let tag = find_tag(&app, *b"weap", "gravity_hammer").ok_or_else(|| anyhow!("the level has no hammer"))?;
    let posed = app.model_view_pose(tag).map_err(|e| anyhow!(e))?;
    let made = app.model_materials(&posed.piece);
    let first = still(&mut app, &posed, 0.0)?;
    let swing = first.swing.ok_or_else(|| anyhow!("the hammer's glow does not move"))?;
    let times = [0.0, swing / 4.0, swing / 2.0];
    let before = times.iter().map(|at| still(&mut app, &posed, *at)).collect::<Result<Vec<_>>>()?;
    assert!(apart(&before[0], &before[2]) > 0, "the glow swings");

    let mut seen = std::collections::HashSet::new();
    let sheets = made.iter().flat_map(|m| &m.sheets).filter(|s| seen.insert((s.bitmap, s.image)));
    let mut shown = Vec::new();
    for sheet in sheets {
        turn(&mut app, sheet.bitmap, sheet.image)?;
        let painted = times.iter().map(|at| still(&mut app, &posed, *at)).collect::<Result<Vec<_>>>()?;
        let most = before.iter().zip(&painted).map(|(a, b)| apart(a, b)).max().unwrap_or(0);
        eprintln!("{}: {most} pixels of the picture are not as they were", sheet.name);
        shown.push((sheet.name.clone(), most));
        let open = app.textures.open.get_mut(&sheet.bitmap).ok_or_else(|| anyhow!("it closed"))?;
        open.bitmap.undo();
        for (at, was) in times.iter().zip(&before) {
            assert_eq!(apart(was, &still(&mut app, &posed, *at)?), 0, "{} comes back", sheet.name);
        }
    }
    for of in ["Base map", "Self-illumination map", "Bump map"] {
        let most = shown.iter().find(|(name, _)| name == of).map(|(_, most)| *most);
        assert!(most.is_none_or(|most| most > 100), "{of} does not show: {shown:?}");
    }
    assert!(shown.iter().filter(|(_, most)| *most > 100).count() >= 2, "{shown:?}");
    Ok(())
}
