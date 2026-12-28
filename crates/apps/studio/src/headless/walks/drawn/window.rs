//! shell.png, shell-keys.png and panes-home.png: the window's own parts. The
//! letters Option shows, narrow tabs and their pin, a pane's edge, pin and
//! menu, and the command pane before a word is typed.
use anyhow::{Context as _, ensure};
use dear_imgui_rs::Key;

use super::{Step, Walk, walk, workspace};
use crate::app::commands::catalogue;
use crate::app::frame::Drawer;
use crate::app::shell::{LinkPage, Page};

fn rect(w: &Walk<'_>, target: &str) -> anyhow::Result<[f32; 4]> {
    Ok(w.h.scene.find(target)?.0)
}

fn tall(w: &Walk<'_>, target: &str) -> anyhow::Result<f32> {
    rect(w, target).map(|[_, top, _, bottom]| bottom - top)
}

/// Take hold of `target` and let it go `by` points down.
fn drag(w: &mut Walk<'_>, target: &str, by: f32) -> anyhow::Result<()> {
    let [l, t, r, b] = rect(w, target)?;
    let (x, y) = (((l + r) / 2.).round(), ((t + b) / 2.).round());
    for step in [Step::Move(format!("{x},{y}")), Step::Down, Step::Move(format!("{x},{}", y + by)), Step::Up, Step::Wait(5)] {
        w.input(step)?;
    }
    Ok(())
}

/// While Option is held alone the keys stand on what they work, and a
/// letter with it opens its menu.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn option_shows_the_letters() -> anyhow::Result<()> {
    walk("drawn-option-letters", |run| {
        let mut w = run.open()?;
        w.step("open-a-level", |w| {
            workspace::open_level(w, false)?;
            workspace::focus_page(w)
        });
        // Held to the end of the step, so its picture has the letters.
        w.step("option-held", |w| {
            w.h.hold(Key::ModAlt, true);
            w.input(Step::Wait(40))?;
            ensure!(!crate::ui::kit::keys::drawn().is_empty(), "no key is shown");
            Ok(())
        });
        w.step("option-let-go", |w| {
            w.h.hold(Key::ModAlt, false);
            w.input(Step::Wait(5))?;
            ensure!(crate::ui::kit::keys::drawn().is_empty(), "the keys stayed");
            Ok(())
        });
        w.step("option-and-f-opens-file", |w| {
            w.h.hold(Key::ModAlt, true);
            let sent = w.key(Key::F);
            w.h.hold(Key::ModAlt, false);
            sent?;
            w.input(Step::Wait(3))?;
            w.h.scene.find("###menu-save").context("File did not open").map(drop)
        });
        w.step("escape-closes-it", |w| w.key(Key::Escape));
        Ok(())
    })
}

/// The whole of a narrow tab's name goes to the tab. Only the pin pins.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn a_narrow_tab_is_pressed_by_its_name() -> anyhow::Result<()> {
    const FONTS: &str = "##document-tabs>###page-fonts";
    const GAMES: &str = "##document-tabs>###page-games";
    walk("drawn-narrow-tabs", |run| {
        let mut w = run.open()?;
        w.step("two-short-names", |w| {
            for page in ["fonts", "games"] {
                w.app.open_page(page).map_err(anyhow::Error::msg)?;
                w.input(Step::Wait(3))?;
            }
            workspace::page(w, LinkPage::Games)
        });
        w.step("each-end-of-the-name", |w| {
            let loose = w.app.frame.loose_page;
            for end in [0.1, 0.5, 0.9] {
                for (tab, link) in [(FONTS, LinkPage::Fonts), (GAMES, LinkPage::Games)] {
                    // Under the pointer the cross is up, and what is left of it is the name.
                    w.input(Step::Hover(tab.into()))?;
                    w.input(Step::Wait(3))?;
                    let [l, t, r, b] = rect(w, tab)?;
                    w.click(&format!("{},{}", (l + (r - l) * end).round(), ((t + b) / 2.).round()))?;
                    w.input(Step::Wait(3))?;
                    workspace::page(w, link).with_context(|| format!("{end} along {tab}"))?;
                    ensure!(w.app.frame.loose_page == loose, "a press on the name of {tab} moved its pin");
                }
            }
            Ok(())
        });
        w.step("the-pin-lets-go", |w| {
            w.click("##document-tabs>##page-games-Unpin")?;
            w.input(Step::Wait(3))?;
            ensure!(w.app.frame.loose_page == Some(Page::Link(LinkPage::Games)), "it is still pinned");
            Ok(())
        });
        w.step("the-pin-keeps", |w| {
            w.click("##document-tabs>##page-games-Pin")?;
            w.input(Step::Wait(3))?;
            ensure!(w.app.frame.loose_page.is_none(), "it is not pinned");
            workspace::page(w, LinkPage::Games)
        });
        Ok(())
    })
}

/// A foot pane slid out over a level: its edge drags, its pin docks it at
/// that height, and its menu fills the window with it and puts it away.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn a_foot_pane_is_dragged_pinned_and_put_away() -> anyhow::Result<()> {
    const OUTPUT: &str = "win:###pane-window-jobs";
    walk("drawn-foot-edge", |run| {
        let mut w = run.open()?;
        w.step("open-a-level", |w| workspace::open_level(w, false));
        w.step("drag-its-edge", |w| {
            w.click("##edge-row>###edge-jobs")?;
            w.input(Step::Wait(5))?;
            let was = tall(w, OUTPUT)?;
            drag(w, "##drawer-grip-jobs", -90.)?;
            let now = tall(w, OUTPUT).context("the drag put the pane away")?;
            ensure!((now - was - 90.).abs() < 3., "{was} tall, then {now}");
            Ok(())
        });
        w.step("pin-it", |w| {
            let was = tall(w, OUTPUT)?;
            w.click("##jobs-Pin")?;
            w.input(Step::Wait(5))?;
            ensure!(w.app.frame.drawer == Some(Drawer::Jobs), "it is not docked");
            ensure!((tall(w, OUTPUT)? - was).abs() < 3., "the pin changed its height");
            drag(w, "win:###splitter-foot", 40.)?;
            ensure!((tall(w, OUTPUT)? - was + 40.).abs() < 3., "the docked edge did not follow");
            Ok(())
        });
        w.step("its-menu", |w| {
            w.click("##jobs-Pane menu")?;
            w.input(Step::Wait(3))?;
            w.h.scene.find("###menu-pane-resize")?;
            w.h.scene.find("###menu-dock-right").map(drop)
        });
        w.step("fill-the-window", |w| {
            let was = tall(w, OUTPUT)?;
            w.click("###menu-pane-fill")?;
            w.input(Step::Wait(5))?;
            ensure!(tall(w, OUTPUT)? > was + 100., "it did not fill the window");
            Ok(())
        });
        w.step("back-and-put-away", |w| {
            w.click("##jobs-Pane menu")?;
            w.click("###menu-pane-fill")?;
            w.input(Step::Wait(5))?;
            w.click("##jobs-Pane menu")?;
            w.click("###menu-pane-hide")?;
            w.input(Step::Wait(5))?;
            ensure!(w.app.frame.drawer.is_none(), "it is still docked");
            w.h.scene.find("##edge-row>###edge-jobs").map(drop)
        });
        Ok(())
    })
}

/// panes-home.png: Chat at the foot brings the assistant to the right, and
/// its own menu docks it at the left, where it comes back to. Nothing is
/// asked of it.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn the_assistant_comes_to_its_own_place() -> anyhow::Result<()> {
    const PANE: &str = "win:-assistant";
    walk("drawn-assistant-place", |run| {
        let mut w = run.open()?;
        w.step("open-a-level", |w| workspace::open_level(w, false));
        w.step("chat-is-at-the-right", |w| {
            w.click("##edge-row>###edge-chat")?;
            w.input(Step::Wait(5))?;
            let [l, t, _, b] = rect(w, PANE)?;
            ensure!(l > super::super::SIZE[0] / 2., "it opened {l} from the left");
            ensure!(b - t > super::super::SIZE[1] / 2., "it is {} tall", b - t);
            Ok(())
        });
        w.step("its-menu", |w| {
            w.click("##assistant-Pane menu")?;
            w.input(Step::Wait(3))?;
            w.h.scene.find("###menu-dock-left").map(drop)
        });
        w.step("docked-at-the-left", |w| {
            w.click("###menu-dock-left")?;
            w.input(Step::Wait(5))?;
            let [l, ..] = rect(w, PANE)?;
            ensure!(l < super::super::SIZE[0] / 2., "it is {l} from the left");
            Ok(())
        });
        Ok(())
    })
}

/// The command pane with no words has what the page in front wants, and what
/// was used last above it.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn the_command_pane_starts_with_what_is_wanted() -> anyhow::Result<()> {
    const LIST: &str = "###palette";
    let first = |words: &str| crate::probe::says(LIST, words);
    walk("drawn-command-empty", |run| {
        let mut w = run.open()?;
        w.step("on-home", |w| {
            workspace::page(w, LinkPage::Home)?;
            w.shortcut(Key::K, false)?;
            let open = catalogue::get("maps").label.trim_end_matches('.');
            w.until("Open a level", |_| first(open))
        });
        w.step("run-one", |w| {
            workspace::text(w, ">Keyboard shortcuts")?;
            w.key(Key::Enter)?;
            w.until("the pane to close", |w| !w.app.dialog_open("command-bar"))
        });
        w.step("what-was-used-is-kept", |w| {
            w.shortcut(Key::K, false)?;
            w.until("what was used", |_| first(catalogue::get("cheat-sheet").label))
        });
        w.step("on-a-level", |w| {
            w.key(Key::Escape)?;
            workspace::open_level(w, false)?;
            w.shortcut(Key::K, false)?;
            w.until("Play", |_| first(catalogue::get("play").label))
        });
        w.step("close-it", |w| w.key(Key::Escape));
        Ok(())
    })
}
