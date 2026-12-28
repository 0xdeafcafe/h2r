use anyhow::{Result, ensure};
use dear_imgui_rs::Key;
use serde_json::json;

use super::{Walk, local_row, string_error};
use crate::{sandbox_library, ui::sandbox::mixer};

const LEVEL: &str = "lockout";
const NAME: &str = "Walk mix";
const HALO: &str = "###mix-row-hud-halo1";
const HALO_3: &str = "###mix-row-hud-halo3";

fn open(w: &mut Walk<'_>) -> Result<()> {
    w.click("###bar-setup")?;
    w.click("###menu-bar-loadout")?;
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
    ensure!(
        mix.hud == hud,
        "The HUD source was {}, expected {hud} ({id})",
        mix.hud
    );
    Ok(())
}

#[test]
#[ignore = "needs the Halo 2 disc and level-view"]
fn sandbox_hud_axis() -> Result<()> {
    super::super::walk("sandbox-hud-axis", |run| {
        let mut w = run.open()?;
        w.level(LEVEL);
        w.step("open-mixer", |w| {
            open(w)?;
            source(w, "native")?;
            w.gameplay_park()
        });
        let before = w.last.clone();
        w.step("mouse", |w| {
            w.click(HALO)?;
            source(w, "halo1")?;
            w.gameplay_park()
        });
        w.step("picture", |w| {
            let (field, edit) = local_row(w.gameplay_rect(HALO)?);
            w.compare(&before, field, edit, true)
        });
        w.step("keyboard", |w| {
            // A clicked source takes keyboard focus. Move through the
            // remaining source cells to Halo 3 and activate it with Return.
            w.input(super::Step::Key(Key::Tab, 2))?;
            w.key(Key::Enter)?;
            source(w, "halo3")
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
        drop(w);

        let mut w = run.open()?;
        w.level(LEVEL);
        w.step("reopen", |w| {
            open(w)?;
            w.click(&format!("###mix-saved-{NAME}"))?;
            ensure!(mixer::id(&w.app) == edited, "Saved mix did not reopen");
            w.gameplay_rect(HALO_3)?;
            Ok(())
        });
        w.step("game", |w| w.gameplay_package("Sandbox mixer", "sandbox-mixes.json",
            &format!("Play Lockout with {NAME} ({edited}). Inspect the Halo 3 HUD and verify that the weapons and game rules are the level's own."),
            json!([["packages.list", {}], ["render.capture", {}], ["rules.state", {}]])));
        Ok(())
    })
}
