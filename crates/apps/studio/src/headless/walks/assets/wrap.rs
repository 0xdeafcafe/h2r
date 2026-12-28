//! How a picture lies on a model: another worn instead, and how sharp a
//! piece is made.
use super::*;
use crate::app::model_view::{camera_for, laid::Skinned};
use crate::probe;
use scenario_edit::native_view::preview::Piece;

const FIELDS: &str = "pane-model-properties";

/// Each material the model shows, with its pictures by what they are for.
type Worn = Vec<(String, Vec<(String, TagId)>)>;

fn worn(w: &Walk<'_>, piece: &Piece) -> Worn {
    let made = w.app.model_materials(piece);
    made.into_iter().map(|m| (m.shader, m.sheets.into_iter().map(|s| (s.name, s.bitmap)).collect())).collect()
}

/// The pictures that differ between the two.
fn changed(before: &Worn, after: &Worn) -> Vec<TagId> {
    let all = |of: &Worn| of.iter().flat_map(|(_, sheets)| sheets.clone()).collect::<Vec<_>>();
    all(before).into_iter().zip(all(after)).filter(|(a, b)| a != b).map(|(_, b)| b.1).collect()
}

fn warthog_wrap(w: &mut Walk<'_>) -> Result<TagId> {
    let id = tag(w, *b"hlmt", WARTHOG)?;
    w.click("tools-model>###model-bench-3")?;
    w.until("the wrap", |w| w.h.scene.find("###model-lay-easel").is_ok() && w.h.scene.find("###lay-picture-colour").is_ok())?;
    Ok(id)
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn a_picture_dropped_on_a_model_is_worn_instead() -> Result<()> {
    walk("assets-wrap-wear", |run| {
        let mut w = open_level(run)?;
        let mut id = TagId::NULL;
        w.step("open", |w| {
            id = warthog_wrap(w)?;
            w.words("", "wear this picture");
            ensure!(w.h.scene.find("###model-lit-from-bar").is_ok(), "what it is lit by is not on the bar");
            Ok(())
        });
        let piece = w.app.inline(|app| app.model_view_pose(id)).map_err(anyhow::Error::msg)?.piece;
        let before = worn(&w, &piece);
        w.step("drop", |w| {
            w.reveal(FIELDS, "###lay-picture-bumps")?;
            let from = part(rect(w, "###lay-picture-bumps")?, 0.4, 0.5);
            let to = center(rect(w, "###model-picture")?);
            drag(w, from, to)?;
            w.until("the bumps worn as the picture", |w| worn(w, &piece) != before)?;
            ensure!(!changed(&before, &worn(w, &piece)).is_empty(), "nothing else is worn");
            w.shortcut(Key::Z, false)?;
            ensure!(worn(w, &piece) == before, "one Undo did not bring the picture back");
            w.shortcut(Key::Z, true)?;
            ensure!(worn(w, &piece) != before, "Redo did not wear it again");
            w.shortcut(Key::Z, false)
        });
        w.step("pick", |w| {
            let bumps = before.iter().flat_map(|(_, s)| s).find(|(name, _)| name.starts_with("Bump")).context("no bumps on the Warthog")?.1;
            w.reveal(FIELDS, "###lay-picture-colour")?;
            w.click("###lay-picture-colour")?;
            let name = w.app.shown_tags().tag(bumps).context("no such picture")?.name.clone();
            w.input(Step::Type(name))?;
            let row = format!("###menu-pick-{:x}", bumps.0);
            w.until("the pictures", |w| w.h.scene.find(&row).is_ok())?;
            w.click(&row)?;
            w.until("the one that was picked", |w| changed(&before, &worn(w, &piece)).contains(&bumps))?;
            w.shortcut(Key::Z, false)?;
            ensure!(worn(w, &piece) == before, "one Undo did not bring the picture back");
            Ok(())
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn a_piece_is_made_as_sharp_as_it_is_asked_to_be() -> Result<()> {
    walk("assets-wrap-sharpness", |run| {
        let mut w = open_level(run)?;
        let mut id = TagId::NULL;
        w.step("stretch", |w| {
            id = tag(w, *b"mode", GRENADE)?;
            wrap(w, id)?;
            w.click("tools-model>###model-lay-wearing-bar-2")?;
            w.until("the colours", |_| probe::says("", "Coarse"))
        });
        w.step("say-a-face", |w| {
            let [x, y, right, bottom] = rect(w, "###model-picture")?;
            let size = [right - x, bottom - y];
            let posed = w.app.inline(|app| app.model_view_pose(id)).map_err(anyhow::Error::msg)?;
            let camera = camera_for(&posed, &w.app.model_view.state.orbit, size.map(|n| n.round() as u32));
            let model = Skinned::new(&posed.piece, &posed.nodes);
            let on: Vec<[f32; 2]> = (1..10).flat_map(|u| (1..10).map(move |v| [u as f32 / 10.0, v as f32 / 10.0]))
                .filter(|&at| model.at(&camera, size[0] / size[1], at).is_some()).collect();
            for at in on {
                w.input(Step::Move(point([x + at[0] * size[0], y + at[1] * size[1]])))?;
                if probe::says("", "dots to a unit") {
                    return Ok(());
                }
            }
            Err(anyhow!("no face says how sharp it is"))
        });
        w.step("say-a-shade", |w| {
            let [x, _, _, bottom] = rect(w, "###model-picture")?;
            w.input(Step::Move(point([x + 110.0, bottom - 19.0])))?;
            w.words("", "This shade is");
            Ok(())
        });
        let before = model_uv(&mut w, id)?;
        w.step("make-it", |w| {
            pick_wrap_piece(w)?;
            w.reveal(FIELDS, "##lay-make")?;
            number_type(w, "##lay-make", "0.5")?;
            w.reveal(FIELDS, "###lay-even")?;
            w.click("###lay-even")?;
            ensure!(model_uv(w, id)? == before, "it moved before the outlines were kept");
            w.reveal(FIELDS, "###lay-even")?;
            w.click("###lay-even")?;
            let after = model_uv(w, id)?;
            ensure!(after != before, "the piece is as sharp as it was");
            w.shortcut(Key::Z, false)?;
            ensure!(model_uv(w, id)? == before, "one Undo did not put the pieces back");
            w.shortcut(Key::Z, true)?;
            ensure!(model_uv(w, id)? == after, "Redo did not even it out again");
            Ok(())
        });
        Ok(())
    })
}
