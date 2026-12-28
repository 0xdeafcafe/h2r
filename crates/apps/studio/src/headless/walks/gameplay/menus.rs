use anyhow::{Context, Result, ensure};
use dear_imgui_rs::Key;
use serde_json::json;

use super::Walk;
use crate::app::menus::View;
use crate::app::ui_flow::{Graph, To};

const MAIN: &str = "game:6";
const PORT: &str = "row.2";
const RETAIL: &str = "game:30";
const VIDEO: &str = "video";

fn edge(graph: &Graph) -> Result<(usize, &str)> {
    let source = graph.at(MAIN).context("Main menu missing from Flow")?;
    let (n, link) = graph
        .buttons(source)
        .find(|(_, link)| link.port() == PORT)
        .context("Main menu row 2 is missing")?;
    let To::Screen(to) = &link.to else {
        anyhow::bail!("Main menu row 2 has no destination")
    };
    Ok((n, &graph.screens[*to].id))
}

fn flow(w: &mut Walk<'_>) -> Result<()> {
    w.gameplay_command("Menus and HUD")?;
    if w.app.menus_view() != View::Flow {
        w.click("##menus-view-0")?;
    }
    ensure!(
        w.app.menus_view() == View::Flow,
        "Menus did not open on Flow"
    );
    w.click("##menu-flow-find")?;
    w.gameplay_text("Main menu")?;
    w.key(Key::Enter)?;
    let (n, _) = edge(&w.app.ui_flow())?;
    w.click(&format!("###flow-goes-{n}"))?;
    w.reveal("##menu-flow-side", "###flow-send-side")?;
    w.gameplay_park()
}

fn destination(w: &mut Walk<'_>, to: &str) -> Result<()> {
    let graph = w.app.ui_flow();
    let (_, got) = edge(&graph)?;
    ensure!(got == to, "Menu row went to {got}, expected {to}");
    Ok(())
}

#[test]
#[ignore = "needs the Halo 2 disc and a graphics adapter"]
fn main_menu_route() -> Result<()> {
    super::super::walk("main-menu-route", |run| {
        let mut w = run.open()?;
        w.step("flow", |w| {
            flow(w)?;
            destination(w, RETAIL)
        });
        let original = w.last.clone();
        w.step("send-by-mouse", |w| {
            w.click("###flow-send-side")?;
            w.click("##menu-flow-to")?;
            w.gameplay_text("Video")?;
            w.click("###menu-menu-flow-to-video")?;
            destination(w, VIDEO)?;
            w.gameplay_park()
        });
        w.step("picture", |w| {
            let [l, t, value, b] = w.gameplay_rect("###flow-to-name")?;
            let pane =
                w.h.scene
                    .windows
                    .iter()
                    .find(|win| win.name.contains("##menu-flow-side"))
                    .context("No Flow properties pane")?;
            let r = pane.inner[2] - 4.0;
            w.compare(&original, [l, t, r, b], [value, t, r, b], true)
        });
        w.step("undo", |w| {
            w.shortcut(Key::Z, false)?;
            destination(w, RETAIL)
        });
        w.step("send-by-keyboard", |w| {
            w.click("###flow-send-side")?;
            w.click("##menu-flow-to")?;
            w.gameplay_text("Video")?;
            w.key(Key::Enter)?;
            destination(w, VIDEO)
        });
        w.step("undo-redo-save", |w| {
            w.shortcut(Key::Z, false)?;
            destination(w, RETAIL)?;
            w.shortcut(Key::Z, true)?;
            destination(w, VIDEO)?;
            w.shortcut(Key::S, false)
        });
        drop(w);

        let mut w = run.open()?;
        w.step("reopen", |w| {
            flow(w)?;
            destination(w, VIDEO)
        });
        w.step("game", |w| w.gameplay_package("Menus", "links.yaml",
            "At the main menu, activate the original row 2. It opens Video. The other main menu rows keep their destinations.",
            json!([["packages.list", {}], ["game.menu", {}], ["render.capture", {}]])));
        Ok(())
    })
}
