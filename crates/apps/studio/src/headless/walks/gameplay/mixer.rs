use anyhow::{Context, Result, ensure};
use dear_imgui_rs::Key;
use serde_json::json;

use super::{Walk, hud::tag_view, string_error};
use crate::{sandbox_library, ui::sandbox::mixer};

const LEVEL: &str = "lockout";
const NAME: &str = "Walk mix";
const HALO: &str = "###mix-row-hud-halo1";
const HALO_3: &str = "###mix-row-hud-halo3";

fn open(w: &mut Walk<'_>) -> Result<()> {
    w.click("##bar-play-more")?;
    w.click("###menu-play-setup")?;
    w.click("###sandbox-mix")?;
    ensure!(
        w.h.scene.find("win:screen-sandbox").is_ok(),
        "Sandbox mixer did not open"
    );
    Ok(())
}

fn source(w: &Walk<'_>, hud: &str) -> Result<()> {
    let id = mixer::id(&w.app);
    let mix = vfs::level_map::Mix::parse(&id).map_err(|why| anyhow::anyhow!("{why}"))?;
    let mut expected = vfs::level_map::Mix::uniform("native");
    expected.hud = hud.into();
    ensure!(
        mix == expected,
        "The HUD source was {}, expected {hud} ({id})",
        mix.hud
    );
    Ok(())
}

fn picture(w: &mut Walk<'_>) -> Result<()> {
    w.gameplay_park()?;
    w.until("sandbox picture", |w| mixer::preview_result(&w.app).is_some())?;
    mixer::preview_result(&w.app)
        .context("The chosen mix's preview did not settle")?
        .map_err(string_error)
        .context("The chosen mix has no HUD picture")?;
    ensure!(
        !crate::ui::kit::overlay::overlay_texts()
            .iter()
            .any(|text| text.text == "Open a level with this HUD installed"),
        "The chosen mix has no HUD picture"
    );
    Ok(())
}

#[test]
#[ignore = "needs the Halo 2 disc, level-view and extracted sandboxes in H2_TAGS"]
fn sandbox_hud_axis() -> Result<()> {
    super::super::walk("sandbox-hud-axis", |run| {
        let mut w = run.open()?;
        tag_view(&w.app.tags_root())?;
        w.level(LEVEL);
        w.step("open-mixer", |w| {
            open(w)?;
            source(w, "native")?;
            w.words("screen-sandbox", "No squads");
            picture(w)
        });
        let before = w.last.clone();
        w.step("mouse", |w| {
            w.click(HALO)?;
            source(w, "halo1")?;
            picture(w)
        });
        w.step("picture", |w| {
            let screen =
                w.h.scene
                    .windows
                    .iter()
                    .find(|win| win.name.ends_with("screen-sandbox"))
                    .context("No mixer document")?;
            let [l, t, r, _] = screen.inner;
            let [_, first_row, _, _] = w.gameplay_rect("###mix-row-gameplay-native")?;
            let [_, _, _, bottom] = w.gameplay_rect("###mix-row-weapons-native")?;
            w.compare(&before, [l, t, r, bottom], [l, t, r, first_row], true)
        });
        w.step("keyboard", |w| {
            // The first Tab enters keyboard navigation at the clicked cell.
            // The next two reach Halo 3 without applying the Halo 2 choice.
            w.input(super::Step::Key(Key::Tab, 3))?;
            w.key(Key::Enter)?;
            source(w, "halo3")?;
            picture(w)
        });
        let edited = mixer::id(&w.app);
        w.step("undo-redo", |w| {
            w.shortcut(Key::Z, false)?;
            source(w, "halo1")?;
            w.shortcut(Key::Z, true)?;
            source(w, "halo3")
        });
        w.step("save", |w| {
            w.click("##mix-name")?;
            w.gameplay_text(NAME)?;
            w.key(Key::Enter)?;
            ensure!(
                sandbox_library::list(&w.app)
                    .map_err(string_error)?
                    .iter()
                    .any(|(name, id)| name == NAME && id == &edited),
                "The saved mix was not in the package"
            );
            Ok(())
        });
        w.step("copy, delete and undo", |w| {
            let saved = |w: &Walk| sandbox_library::list(&w.app).map_err(string_error).map(|mixes| mixes.len());
            let before = saved(w)?;
            w.click("##mix-duplicate")?;
            ensure!(saved(w)? == before + 1, "Duplicate did not save a copy");
            w.click("##mix-delete")?;
            ensure!(saved(w)? == before, "Delete left the copy");
            w.shortcut(Key::Z, false)?;
            w.shortcut(Key::Z, false)?;
            ensure!(saved(w)? == before && mixer::id(&w.app) == edited, "Undo did not go back to the saved mix");
            Ok(())
        });
        drop(w);

        let mut w = run.open()?;
        w.level(LEVEL);
        w.step("reopen", |w| {
            open(w)?;
            w.click(&format!("###mix-saved-{NAME}"))?;
            ensure!(mixer::id(&w.app) == edited, "Saved mix did not reopen");
            w.gameplay_rect(HALO_3)?;
            picture(w)
        });
        w.step("game", |w| w.gameplay_package("Sandbox mixer", "sandbox-mixes.json",
            &format!("Play Lockout with {NAME} ({edited}). Inspect the Halo 3 HUD and verify that the weapons and game rules are the level's own."),
            json!([["packages.list", {}], ["render.capture", {}], ["rules.state", {}]])));
        Ok(())
    })
}
