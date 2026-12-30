//! Workspace proof walks. Each opens the retail catalogue in a fresh data root.
//! Only tools that need the loaded map open one. Nothing plays or sends.
use std::path::Path;

use anyhow::{Context, Result, anyhow, ensure};
use dear_imgui_rs::Key;
use serde_json::json;

use super::{Step, Walk, walk};
use crate::app::changes_view::View;
use crate::app::device_hub::stand_in;
use crate::app::frame::{Drawer, LibraryScope};
use crate::app::graph::Address;
use crate::app::notices::Kind;
use crate::app::shell::{Doc, LinkPage, Page, page::SHOT};
use crate::app::xbox::State;
use crate::script::Button;

pub(super) const LEVEL: &str = "lockout";
pub(super) const PACKAGE: &str = "workspace-walk";
pub(super) const NAME: &str = "Workspace Walk";

pub(super) fn menu(w: &mut Walk<'_>, head: usize, path: &[&str]) -> Result<()> {
    w.click(&format!("##menu-row>###menus-head-{head}"))?;
    for (i, item) in path.iter().enumerate() {
        let target = format!("###menu-{item}");
        if i + 1 == path.len() {
            w.click(&target)?;
        } else {
            w.input(Step::Hover(target))?;
        }
    }
    Ok(())
}

/// Type into the box that has the keyboard. A person sees the caret first:
/// none within half a second is a fault of the page, said as one.
pub(super) fn text(w: &mut Walk<'_>, words: &str) -> Result<()> {
    for _ in 0..30 {
        if w.h.ctx.io().want_text_input() {
            break;
        }
        w.input(Step::Wait(1))?;
    }
    ensure!(w.h.ctx.io().want_text_input(), "no box has the keyboard for {words:?}");
    w.input(Step::Type(words.to_owned()))?;
    w.input(Step::Wait(3))
}

pub(super) fn command(w: &mut Walk<'_>, words: &str) -> Result<()> {
    w.shortcut(Key::K, false)?;
    ensure!(w.app.dialog_open("command-bar"), "command pane did not open");
    text(w, words)?;
    w.key(Key::Enter)?;
    w.until(words, |w| !w.app.dialog_open("command-bar"))?;
    Ok(())
}

pub(super) fn page(w: &Walk<'_>, link: LinkPage) -> Result<()> {
    ensure!(w.app.front_page() == Page::Link(link), "expected {link:?}, have {:?}", w.app.front_page());
    Ok(())
}

/// Take the pointer off the page: the row under it is lit from end to end.
pub(super) fn away(w: &mut Walk<'_>) -> Result<()> {
    w.h.aim("win:##studio-bar")?;
    w.input(Step::Wait(3))
}

pub(super) fn focus_page(w: &mut Walk<'_>) -> Result<()> {
    w.h.hold(Key::ModAlt, true);
    let focus = w.key(Key::Key0);
    w.h.hold(Key::ModAlt, false);
    focus?;
    w.input(Step::Wait(3))
}

pub(super) fn loaded(w: &mut Walk<'_>) -> Result<()> {
    w.until(LEVEL, |w| w.app.loading().is_none() && w.app.loaded_map() == Some(LEVEL))
}

pub(super) fn open_level(w: &mut Walk<'_>, keys: bool) -> Result<()> {
    // These pages need the retail map catalogue and tags. World has
    // separate proof walks for its live renderer.
    w.app.pairing.level_view.enabled = false;
    if keys {
        w.shortcut(Key::O, false)?;
    } else {
        w.click(super::OPEN)?;
    }
    text(w, LEVEL)?;
    if keys {
        w.key(Key::Enter)?;
    } else {
        w.click("###here-h2-lockout")?;
        w.click("###open-selection-ok")?;
    }
    loaded(w)
}

pub(super) fn make_package(w: &mut Walk<'_>, keys: bool) -> Result<()> {
    w.shortcut(Key::Key1, false)?;
    w.click("###home-new-package")?;
    text(w, NAME)?;
    if keys {
        w.key(Key::Enter)?;
    } else {
        w.click("###edit-target-ok")?;
    }
    ensure!(w.app.edit_target().as_deref() == Some(PACKAGE), "the new package did not become the save destination");
    Ok(())
}

pub(super) fn package_page(w: &mut Walk<'_>) -> Result<()> {
    command(w, NAME)?;
    ensure!(w.app.front_page() == Page::Doc(Doc::Package), "the package did not open");
    ensure!(w.app.package_document.read.as_ref().is_some_and(|p| p["id"] == PACKAGE), "opened the wrong package");
    Ok(())
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn home_opens_a_retail_level() -> Result<()> {
    walk("workspace-home", |run| {
        let mut w = run.open()?;
        w.step("open-by-mouse", |w| {
            w.shortcut(Key::Key1, false)?;
            page(w, LinkPage::Home)?;
            w.app.pairing.level_view.enabled = false;
            w.click("###get-started-open")?;
            text(w, LEVEL)?;
            w.click("###here-h2-lockout")?;
            w.click("###open-selection-ok")?;
            loaded(w)?;
            // The headless drop has no window quit callback.
            w.app.note_work_now();
            Ok(())
        });
        drop(w);

        let mut w = run.open()?;
        w.step("open-by-keyboard", |w| {
            w.shortcut(Key::Key1, false)?;
            page(w, LinkPage::Home)?;
            w.app.pairing.level_view.enabled = false;
            ensure!(w.app.work_list().first().is_some_and(|item| item.map == LEVEL), "Home lost the last level");
            // The last level leads the page, over the numbered rows.
            w.key(Key::Enter)?;
            loaded(w)
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn games_opens_a_level_from_its_source() -> Result<()> {
    walk("workspace-games", |run| {
        let mut w = run.open()?;
        w.step("levels-of-the-disc", |w| {
            w.app.pairing.level_view.enabled = false;
            w.shortcut(Key::Key1, false)?;
            w.click("###home-games")?;
            page(w, LinkPage::Games)?;
            w.until("levels of the disc", |w| w.h.scene.find("###games-level-0").is_ok())?;
            w.click("##games-find")?;
            text(w, LEVEL)?;
            w.input(Step::Click("###games-level-0".into(), Button::Double))?;
            loaded(w)
        });
        drop(w);

        let mut w = run.open()?;
        w.step("keyboard-opens-the-level", |w| {
            w.app.pairing.level_view.enabled = false;
            command(w, ">Games")?;
            page(w, LinkPage::Games)?;
            w.until("levels of the disc", |w| w.h.scene.find("###games-level-0").is_ok())?;
            focus_page(w)?;
            w.shortcut(Key::F, false)?;
            text(w, LEVEL)?;
            ensure!(w.app.imports.query == LEVEL, "Cmd+F did not focus Games search");
            focus_page(w)?;
            w.key(Key::RightArrow)?;
            w.key(Key::Enter)?;
            loaded(w)
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn package_creation_sets_the_save_destination() -> Result<()> {
    walk("workspace-package", |run| {
        let mut w = run.open()?;
        w.step("make-a-package", |w| make_package(w, false));
        w.step("open-the-package-by-name", package_page);
        drop(w);

        let mut w = run.open()?;
        w.step("reopen", |w| {
            package_page(w)?;
            ensure!(w.app.edit_target().as_deref() == Some(PACKAGE), "save destination did not survive a fresh Studio");
            w.hand_over(
                PACKAGE,
                json!({
                    "level": LEVEL, "package": PACKAGE,
                    "calls": [["packages.list", {}]],
                    "expect": "The package appears by ID when the game opens this data folder."
                }),
            )
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn sharing_keeps_the_listing_title_locally() -> Result<()> {
    const TITLE: &str = "Lockout Practice";
    walk("workspace-sharing", |run| {
        let mut w = run.open()?;
        w.step("prepare-a-local-listing", |w| {
            make_package(w, true)?;
            package_page(w)
        });
        w.step("change-the-listing-title", |w| {
            w.click("###changes-view-3")?;
            ensure!(w.app.changes_page.view == View::Sharing, "Sharing did not open");
            w.click("##package-name")?;
            w.shortcut(Key::A, false)?;
            text(w, TITLE)?;
            w.key(Key::Enter)?;
            w.until("saved title", |w| w.app.package_document.read.as_ref().is_some_and(|p| p["name"] == TITLE))
        });
        drop(w);

        let mut w = run.open()?;
        w.step("reopen-the-listing-with-keys", |w| {
            command(w, TITLE)?;
            focus_page(w)?;
            w.key(Key::Key5)?;
            ensure!(w.app.changes_page.view == View::Sharing, "5 did not open Sharing");
            ensure!(w.app.package_document.read.as_ref().is_some_and(|p| p["name"] == TITLE), "the local title was lost");
            w.h.scene.find("win:##package-sharing")?;
            Ok(())
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn history_keeps_named_save_points() -> Result<()> {
    const FIRST: &str = "Before the first change";
    const SECOND: &str = "Before another change";
    walk("workspace-history", |run| {
        let mut w = run.open()?;
        w.step("open-the-level", |w| open_level(w, false));
        w.step("first-save-point", |w| {
            menu(w, 7, &["history"])?;
            page(w, LinkPage::History)?;
            w.until("History", |w| w.app.past.book.is_some())?;
            let button = if w.h.scene.find("###history-first").is_ok() { "###history-first" } else { "###history-point" };
            w.click(button)?;
            w.until("save point name", |w| w.h.scene.find("##history-words").is_ok())?;
            text(w, FIRST)?;
            w.key(Key::Enter)?;
            w.until(FIRST, |w| has_point(w, FIRST))
        });
        w.step("second-save-point-by-key", |w| {
            focus_page(w)?;
            w.key(Key::S)?;
            w.until("save point name", |w| w.h.scene.find("##history-words").is_ok())?;
            text(w, SECOND)?;
            w.key(Key::Enter)?;
            w.until(SECOND, |w| has_point(w, FIRST) && has_point(w, SECOND))
        });
        drop(w);

        let mut w = run.open()?;
        w.step("reopen", |w| {
            command(w, ">History")?;
            w.until("both save points", |w| has_point(w, FIRST) && has_point(w, SECOND))
        });
        Ok(())
    })
}

fn has_point(w: &Walk<'_>, words: &str) -> bool {
    w.app.past.book.as_ref().is_some_and(|book| book.entries().iter().any(|e| e.is_point() && e.words == words))
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn captures_opens_the_same_saved_picture_by_mouse_and_keys() -> Result<()> {
    walk("workspace-captures", |run| {
        let mut w = run.open()?;
        let root = w.app.data_root();
        let dir = root.join("screenshots");
        let shot = dir.join("workspace-proof.png");
        std::fs::create_dir_all(&dir)?;
        // A picture made by this walk, in the same folder the game writes.
        // No running game is needed to exercise the browser.
        w.h.screenshot(&mut w.app, 2, &shot)?;
        w.step("open-a-picture", |w| {
            menu(w, 6, &["films"])?;
            w.until("saved screenshot", |w| w.app.films.shot(&shot).is_some())?;
            w.input(Step::Click("captures-grid>##captures-item-0".into(), Button::Double))?;
            ensure!(shown_shot(w) == Some(shot.as_path()), "wrong picture opened");
            w.h.scene.find("tools-captures>##captures-fit")?;
            Ok(())
        });
        drop(w);

        let mut w = run.open()?;
        w.step("open-the-saved-picture-by-key", |w| {
            command(w, ">Captures")?;
            w.until("saved screenshot", |w| w.app.films.shot(&shot).is_some())?;
            focus_page(w)?;
            w.key(Key::RightArrow)?;
            w.key(Key::Enter)?;
            ensure!(shown_shot(w) == Some(shot.as_path()), "keyboard opened the wrong picture");
            w.key(Key::B)?;
            ensure!(shown_shot(w).is_none(), "B did not return to Captures");
            Ok(())
        });
        let film = root.join("films/workspace-proof.h2film");
        std::fs::create_dir_all(film.parent().context("missing films directory")?)?;
        // The small recording fixture supplies the timeline's input. The
        // UI creates the clip and its undo history without starting replay.
        crate::app::films::tests::write_film(&film, LEVEL, 30 * 120);
        w.step("mark-and-save-a-clip", |w| {
            w.click("tools-captures>##captures-refresh")?;
            w.until("film", |w| w.app.films.film(&film).is_some())?;
            w.click("###captures-kind-1")?;
            w.input(Step::Click("captures-grid>##captures-item-0".into(), Button::Right))?;
            w.click("###menu-captures-film")?;
            w.click("pane-captures-timeline>##captures-on")?;
            w.click("pane-captures-timeline>##captures-in")?;
            focus_page(w)?;
            w.key(Key::RightArrow)?;
            w.key(Key::O)?;
            w.key(Key::C)?;
            check_clip(w)
        });
        w.step("undo-the-clip", |w| {
            w.shortcut(Key::Z, false)?;
            ensure!(w.app.films.clips.is_empty(), "Undo did not take the clip out");
            Ok(())
        });
        w.step("redo-the-clip", |w| {
            w.shortcut(Key::Z, true)?;
            check_clip(w)
        });
        drop(w);

        let mut w = run.open()?;
        w.step("reopen-the-saved-clip", |w| {
            command(w, ">Captures")?;
            w.until("saved clip", |w| !w.app.films.clips.is_empty())?;
            check_clip(w)
        });
        Ok(())
    })
}

fn check_clip(w: &Walk<'_>) -> Result<()> {
    let clip = &w.app.films.clips.first().context("missing clip")?.clip;
    ensure!((clip.from_tick, clip.to_tick) == (300, 600), "wrong clip range: {} to {}", clip.from_tick, clip.to_tick);
    ensure!(w.app.films.film_session.is_none(), "opening the timeline started replay");
    Ok(())
}

fn shown_shot<'a>(w: &'a Walk<'_>) -> Option<&'a Path> {
    match &w.app.frame.chain.current()?.address {
        Address::Other { kind, rest } if kind == SHOT => Some(Path::new(rest)),
        _ => None,
    }
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn export_checks_and_writes_both_targets() -> Result<()> {
    walk("workspace-export", |run| {
        let mut w = run.open()?;
        w.step("export-this-game-with-keys", |w| {
            open_level(w, true)?;
            command(w, ">Export map for this game")?;
            ensure!(w.app.xbox.asks && w.app.xbox.this_game, "the current game is not selected");
            w.h.scene.find("win:###xbox-export")?;
            w.key(Key::Escape)?;
            ensure!(!w.app.xbox.asks, "Escape did not leave Export");
            Ok(())
        });
        w.step("check-the-original-xbox-with-mouse", |w| {
            menu(w, 0, &["group-export", "export-map"])?;
            w.click("###export-target-1")?;
            ensure!(w.app.xbox.asks && !w.app.xbox.this_game, "the target did not change");
            w.until("original Xbox checklist", |w| !matches!(w.app.xbox_state(), State::Working))?;
            match w.app.xbox_state() {
                State::Done(made) => ensure!(made.check.fits(), "{:?}", made.check.lines()),
                State::Failed(why) => return Err(anyhow!("{why}")),
                State::Working => unreachable!(),
            }
            w.words("##xbox-rows", "Fits on the original Xbox");
            Ok(())
        });
        w.step("write-and-hand-over", |w| {
            let out = w.run.dir.join("game");
            std::fs::create_dir_all(&out)?;
            // The desktop file picker is outside ImGui. The registered API
            // writes through the same export implementation with a path.
            let mut api = crate::api::Api::new();
            for target in ["this", "xbox"] {
                let folder = out.join(target);
                std::fs::create_dir_all(&folder)?;
                let file = folder.join("lockout.map");
                let report = api.call(&mut w.app, "map.export", json!({"target": target, "path": file}))
                    .map_err(|why| anyhow!("{why}"))?;
                ensure!(std::fs::metadata(&file)?.len() == report["bytes"].as_u64().unwrap_or(0), "wrong length for {target}");
                if target == "xbox" {
                    ensure!(folder.join("lockout.map.txt").is_file(), "the Xbox checklist was not written");
                }
            }
            ensure!(!w.app.is_dirty() && w.app.loaded_map() == Some(LEVEL), "export changed the project");
            std::fs::write(out.join("check.json"), serde_json::to_vec_pretty(&json!({
                "level": LEVEL, "this": "this/lockout.map", "xbox": "xbox/lockout.map",
                "expect": "The exported Lockout map opens in this game. The Xbox file opens and plays on the original Xbox with the retail dependencies."
            }))?)?;
            Ok(())
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn devices_enters_and_leaves_setup() -> Result<()> {
    walk("workspace-devices", |run| {
        let mut w = run.open()?;
        // Setup is offered beside the machines there are.
        stand_in::give(&mut w.app, stand_in::board());
        w.step("open-setup-by-mouse", |w| {
            menu(w, 7, &["device-builds"])?;
            page(w, LinkPage::Devices)?;
            w.click("###devices-add")?;
            w.h.scene.find("win:##device-setup")?;
            w.click("###devices-add")?;
            ensure!(w.h.scene.find("win:##device-setup").is_err(), "setup stayed open");
            Ok(())
        });
        w.step("open-setup-by-key", |w| {
            w.shortcut(Key::Key1, false)?;
            command(w, ">Devices")?;
            page(w, LinkPage::Devices)?;
            focus_page(w)?;
            w.key(Key::A)?;
            w.h.scene.find("win:##device-setup")?;
            w.key(Key::A)?;
            ensure!(w.h.scene.find("win:##device-setup").is_err(), "A did not leave setup");
            Ok(())
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn settings_keeps_one_notification_switch() -> Result<()> {
    walk("workspace-settings", |run| {
        let mut w = run.open()?;
        w.step("notifications-before", |w| {
            menu(w, 7, &["settings"])?;
            page(w, LinkPage::Settings)?;
            w.click("##settings-section-notices")?;
            w.input(Step::Wait(3))?;
            ensure!(w.app.notices.is_on(Kind::Bake) && w.app.notices.is_on(Kind::Build), "wrong defaults");
            away(w)
        });
        let before = w.last.clone();
        let rect = w.h.scene.find("##settings-notice-bake-on").map(|(r, _)| r).ok();
        w.step("switch-off-light-notifications", |w| {
            w.click("##settings-notice-bake-on")?;
            ensure!(!w.app.notices.is_on(Kind::Bake) && w.app.notices.is_on(Kind::Build), "the wrong switch changed");
            away(w)
        });
        w.step("switch-picture", |w| {
            let mut edit = rect.context("no Light notification switch")?;
            edit[0] -= 8.;
            edit[1] -= 8.;
            edit[2] += 8.;
            edit[3] += 8.;
            let field = [edit[0] - 50., edit[1], edit[2] + 50., edit[3]];
            w.compare(&before, field, edit, true)
        });
        w.step("flip-the-focused-switch-by-key", |w| {
            // The first Tab after the pointer puts the ring on what it pressed.
            w.key(Key::Tab)?;
            for on in [true, false] {
                w.key(Key::Space)?;
                ensure!(w.app.notices.is_on(Kind::Bake) == on, "Space did not flip the focused switch");
                ensure!(w.app.notices.is_on(Kind::Build), "Space affected another kind");
            }
            Ok(())
        });
        drop(w);

        let mut w = run.open()?;
        w.step("reopen-settings-by-key", |w| {
            w.shortcut(Key::Comma, false)?;
            page(w, LinkPage::Settings)?;
            ensure!(
                !w.app.notices.is_on(Kind::Bake) && w.app.notices.is_on(Kind::Build),
                "setting did not survive reopening"
            );
            Ok(())
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn library_and_objects_find_a_retail_weapon() -> Result<()> {
    walk("workspace-library", |run| {
        let mut w = run.open()?;
        w.step("library-by-mouse-and-key", |w| {
            open_level(w, false)?;
            menu(w, 4, &["tags"])?;
            ensure!(w.app.library_open(), "Library did not open");
            focus_page(w)?;
            w.shortcut(Key::L, false)?;
            ensure!(w.app.library_open(), "Cmd+L did not open the Library");
            Ok(())
        });
        w.step("find-the-rifle-in-objects", |w| {
            if w.h.scene.find("###library-side-1").is_err() {
                w.click("###library-side")?;
            }
            w.click("###library-side-1")?;
            ensure!(w.app.frame.tags_home.objects, "Objects did not open");
            ensure!(matches!(w.app.library_scope(), LibraryScope::Scenario | LibraryScope::Everything));
            w.click("##library-text-here")?;
            text(w, "sniper rifle")?;
            w.until("Sniper Rifle in Objects", |w| {
                w.h.scene.items.iter().any(|item| item.label.to_lowercase().starts_with("sniper rifle###library-object-"))
            })?;
            w.key(Key::Enter)?;
            w.until("open rifle tag", |w| {
                w.app.frame.tags_home.recent_objects.first().is_some_and(|tag| tag.ends_with(r"\sniper_rifle"))
            })
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn command_pane_runs_the_same_command_by_mouse_and_keys() -> Result<()> {
    walk("workspace-command-pane", |run| {
        let mut w = run.open()?;
        w.step("run-by-mouse", |w| {
            w.click("##title-row>###bar-studio")?;
            text(w, ">Settings")?;
            w.until("Settings result", |w| w.h.scene.find("Settings###command-pane-").is_ok())?;
            w.click("Settings###command-pane-")?;
            page(w, LinkPage::Settings)
        });
        w.step("run-by-keyboard", |w| {
            command(w, ">Home")?;
            page(w, LinkPage::Home)?;
            w.shortcut(Key::P, false)?;
            ensure!(w.app.dialog_open("command-bar"), "second command-pane chord did not open it");
            w.shortcut(Key::P, false)?;
            ensure!(!w.app.dialog_open("command-bar"), "second command-pane chord did not dismiss it");
            Ok(())
        });
        w.step("use-a-rebound-chord", |w| {
            use crate::app::shortcuts::{Chord, Command, Run, TABLE, bindings};
            let original = bindings::current();
            let mut rebound = original.clone();
            let at = TABLE
                .iter()
                .position(|row| row.run == Run::Shell(Command::CommandBar) && row.chord.key == "K")
                .context("missing command pane shortcut")?;
            rebound[at] = Some(Chord { shift: true, ..TABLE[at].chord });
            bindings::save(&rebound).map_err(|why| anyhow!("{why}"))?;
            let checked = (|| {
                w.shortcut(Key::K, true)?;
                ensure!(w.app.dialog_open("command-bar"), "the rebound chord did not open the pane");
                w.shortcut(Key::K, false)?;
                ensure!(w.app.dialog_open("command-bar"), "the old chord still dismisses the pane");
                w.shortcut(Key::K, true)?;
                ensure!(!w.app.dialog_open("command-bar"), "the rebound chord did not dismiss the pane");
                Ok(())
            })();
            bindings::save(&original).map_err(|why| anyhow!("{why}"))?;
            checked
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn command_job_can_be_drafted_and_dismissed() -> Result<()> {
    walk("workspace-command-job", |run| {
        let mut w = run.open()?;
        w.step("job-dialog-by-key", |w| {
            w.shortcut(Key::R, false)?;
            ensure!(w.app.frame.drawer == Some(Drawer::Jobs), "job did not open Output");
            w.h.scene.find("win:###console-run-job")?;
            w.click("###job-cancel")?;
            ensure!(w.h.scene.find("win:###console-run-job").is_err(), "Cancel did not close the job");
            Ok(())
        });
        w.step("job-dialog-escape", |w| {
            w.shortcut(Key::R, false)?;
            w.h.scene.find("win:###console-run-job")?;
            w.key(Key::Escape)?;
            ensure!(w.h.scene.find("win:###console-run-job").is_err(), "Escape did not close the job");
            Ok(())
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn assistant_keeps_an_unsent_draft_when_hidden() -> Result<()> {
    walk("workspace-assistant", |run| {
        let mut w = run.open()?;
        // With nobody to answer there is no box.
        w.app.assistant.links = crate::assistant::connect::Links::signed_in_stand_in();
        w.step("write-a-draft-without-sending", |w| {
            menu(w, 2, &["assistant"])?;
            w.h.scene.find("##assistant-say")?;
            text(w, "What is in this workspace?")?;
            ensure!(w.app.assistant.draft.text == "What is in this workspace?", "the draft is missing");
            Ok(())
        });
        w.step("hide-and-reopen-by-key", |w| {
            w.shortcut(Key::J, true)?;
            ensure!(!w.app.frame.assistant.out, "the Assistant did not hide");
            w.shortcut(Key::J, true)?;
            w.h.scene.find("##assistant-say")?;
            text(w, " Show me the level.")?;
            ensure!(
                w.app.assistant.draft.text == "What is in this workspace? Show me the level.",
                "the draft changed or was sent"
            );
            Ok(())
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn new_dialog_escape_and_cancel_leave_no_document() -> Result<()> {
    walk("workspace-dialogs", |run| {
        let mut w = run.open()?;
        w.step("open-and-cancel-by-mouse", |w| {
            w.click("##studio-bar>##bar-new")?;
            ensure!(w.app.dialog_open("new-map"), "New dialog did not open");
            w.click("###new-map-cancel")?;
            ensure!(!w.app.dialog_open("new-map"), "close did not dismiss New");
            Ok(())
        });
        w.step("open-and-cancel-by-key", |w| {
            let before = w.app.front_page();
            w.shortcut(Key::N, false)?;
            ensure!(w.app.dialog_open("new-map"), "Cmd+N did not open New");
            w.key(Key::Escape)?;
            ensure!(!w.app.dialog_open("new-map") && w.app.front_page() == before, "Escape changed the document");
            Ok(())
        });
        Ok(())
    })
}
