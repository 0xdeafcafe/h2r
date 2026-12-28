//! Pictures, textures and upscale: every drawn control.
//! Real clicks on real assets, checked against what the editor holds.
use super::*;
use crate::{app::Action, ui::kit::colour::many};
use bitmap_edit::Recolour;

const LEVEL_PANE: &str = "pane-world-level";
const CHANGES: &str = "pane-world-colours-change";
const SHEET: &str = "###picture-sheet";

/// The level's Textures sheet, from its row in the Level pane, once its
/// pictures are read.
fn open_textures(w: &mut Walk<'_>) -> Result<()> {
    w.until("the Textures row", |w| w.h.scene.find("###level-textures").is_ok())?;
    w.reveal(LEVEL_PANE, "###level-textures")?;
    w.click("###level-textures")?;
    w.until("the level's pictures", |w| many::textures_open() && many::count()[1] > 0)
}

/// Types `words` in the row of numbers `id` of the changes beside the sheet.
fn typed(w: &mut Walk<'_>, id: &str, words: &str) -> Result<()> {
    let id = format!("##{id}");
    w.reveal(CHANGES, &id)?;
    number_type(w, &id, words)
}

fn kept(w: &Walk<'_>) -> Vec<(TagId, Recolour)> {
    w.app.recolours_kept()
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn the_levels_textures_are_moved_together_and_kept() -> Result<()> {
    walk("assets-textures", |run| {
        let mut w = open_level(run)?;
        w.step("open", |w| {
            open_textures(w)?;
            ensure!(kept(w).is_empty(), "the level starts with recipes of its own");
            Ok(())
        });
        w.step("hue-and-put-back", |w| {
            typed(w, "colour-many-hue", "30")?;
            ensure!(many::count()[0] > 0, "Hue changes no picture");
            ensure!(kept(w).is_empty(), "a draft was kept before Keep");
            w.click("###colour-many-back")?;
            w.input(Step::Wait(3))?;
            ensure!(many::count()[0] == 0 && kept(w).is_empty(), "Put back left a change");
            Ok(())
        });
        w.step("contrast-and-keep", |w| {
            if !many::textures_open() {
                open_textures(w)?;
            }
            typed(w, "colour-many-contrast", "40")?;
            let changed = many::count()[0];
            ensure!(changed > 0, "Contrast changes no picture");
            w.click("###colour-many-keep")?;
            w.until("the recipes", |w| !kept(w).is_empty())?;
            let all = kept(w);
            ensure!(all.len() == changed, "{changed} were changed and {} are kept", all.len());
            ensure!(all.iter().all(|(_, r)| (r.contrast - 0.4).abs() < 0.001 && r.hue == 0.0), "Keep wrote more than Contrast");
            Ok(())
        });
        let all = kept(&w);
        w.step("undo", |w| {
            w.shortcut(Key::Z, false)?;
            ensure!(kept(w).is_empty(), "Undo did not take back Keep in one step");
            Ok(())
        });
        w.step("redo", |w| {
            w.shortcut(Key::Z, true)?;
            ensure!(kept(w) == all, "Redo did not bring the same recipes back");
            Ok(())
        });
        w.step("save", |w| w.shortcut(Key::S, false));
        drop(w);

        let mut w = open_level(run)?;
        w.step("reopen", |w| {
            w.until("the kept recipes", |w| !kept(w).is_empty())?;
            ensure!(kept(w) == all, "the level opened with other recipes");
            Ok(())
        });
        w.step("ready-made", |w| {
            open_textures(w)?;
            w.reveal(CHANGES, "##colour-many-ready-0")?;
            w.click("##colour-many-ready-0")?;
            w.click("###colour-many-keep")?;
            w.until("a gradient", |w| kept(w).iter().any(|(_, r)| r.gradient.is_some()))
        });
        w.step("ready-made-undo", |w| {
            w.shortcut(Key::Z, false)?;
            ensure!(kept(w) == all, "Undo of the ready-made lost what was kept before it");
            Ok(())
        });
        Ok(())
    })
}

/// Each layer's own eye, the lowest first.
fn eyes(w: &Walk<'_>) -> Result<Vec<bool>> {
    Ok(w.app.pixels.doc.as_ref().context("no picture")?.layers().iter().map(|n| n.visible).collect())
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn a_pictures_layers_are_added_hidden_and_taken_out() -> Result<()> {
    walk("assets-picture-layers", |run| {
        let mut w = open_level(run)?;
        let mut first = Vec::new();
        w.step("open-picture", |w| {
            tag(w, *b"bitm", BITMAP)?;
            w.until("paintable picture", |w| w.app.pixels.doc.is_some() && w.h.scene.find(SHEET).is_ok())?;
            first = eyes(w)?;
            Ok(())
        });
        // The tool, what it leaves, and that Undo and Redo are one step each.
        let mut press = |name: &str, tool: &str, is: &dyn Fn(&[bool], &[bool]) -> bool| {
            w.step(name, |w| {
                // Undo and Redo leave the pick where it was: the top layer is
                // the one each tool is for.
                let doc = w.app.pixels.doc.as_ref().context("no picture")?;
                let top = doc.layers().last().context("no layer")?.id;
                w.click(&format!("###layer-{}", top.0))?;
                let was = eyes(w)?;
                w.click(tool)?;
                let now = eyes(w)?;
                ensure!(is(&was, &now), "{tool} made {now:?} of {was:?}");
                w.shortcut(Key::Z, false)?;
                ensure!(eyes(w)? == was, "{tool} is not one step of Undo");
                w.shortcut(Key::Z, true)?;
                ensure!(eyes(w)? == now, "{tool} did not come back with Redo");
                Ok(())
            });
        };
        let hidden = |all: &[bool]| all.iter().filter(|on| !**on).count();
        press("add", "##layers-add", &|was, now| now.len() == was.len() + 1);
        press("hide", "##layers-eye", &|was, now| now.len() == was.len() && hidden(now) == hidden(was) + 1);
        press("show", "##layers-eye", &|was, now| now.len() == was.len() && hidden(now) + 1 == hidden(was));
        press("duplicate", "##layers-double", &|was, now| now.len() == was.len() + 1);
        press("delete", "##layers-remove", &|was, now| now.len() + 1 == was.len());
        w.step("back-to-the-start", |w| {
            for _ in 0..5 {
                w.shortcut(Key::Z, false)?;
            }
            ensure!(eyes(w)? == first, "five steps back are not where it began");
            Ok(())
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn a_new_picture_is_kept_as_it_was_asked() -> Result<()> {
    walk("assets-new-picture", |run| {
        let mut w = open_level(run)?;
        w.step("open-the-page", |w| {
            w.app.dispatch(Action::Go(crate::app::shell::Dest::Key("tool:new-asset".into())));
            w.until("New picture", |w| w.h.scene.find("###new-picture-way-0").is_ok())?;
            w.click("##new-picture-name")?;
            w.shortcut(Key::A, false)?;
            w.input(Step::Type("walked".into()))
        });
        w.step("kept-as", |w| {
            w.click("###picture-format")?;
            w.click("###menu-kept-Argb8888")?;
            w.input(Step::Wait(3))
        });
        w.step("smaller-copies", |w| w.click("###picture-copies-on"));
        w.step("paint-it", |w| {
            w.click("###new-picture-way-0")?;
            w.until("the new picture", |w| w.app.own_stored().is_ok() && w.app.pixels.doc.is_some())?;
            let (stored, said) = w.app.own_stored().map_err(anyhow::Error::msg)?;
            ensure!(said, "the new picture is kept the usual way");
            ensure!(stored.format == Some(tags::PixelFormat::Argb8888), "it is kept as {:?}", stored.format);
            ensure!(!stored.copies, "it has smaller copies after they were turned off");
            Ok(())
        });
        Ok(())
    })
}
