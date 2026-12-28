//! All three source HUDs use the same local design controls and save format.
use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use dear_imgui_rs::Key;
use hud_edit::{Mode, WidgetKey, WidgetKind};
use serde_json::json;

use super::{Walk, string_error};
use crate::ui::sandbox::GAMES;

const LEVEL: &str = "lockout";
const CANVAS: &str = "##sandbox-hud-design";
const DESIGN: &str = "studio-huds.json";

/// The imported tag data is a read source. Only the test's own tag root
/// contains the writable personal design, separately for each walk.
pub(in crate::headless::walks) fn tag_view(root: &Path) -> Result<()> {
    let source = std::env::var_os("H2_TAGS").map(std::path::PathBuf::from)
        .unwrap_or_else(|| "tags".into()).canonicalize()
        .context("Set H2_TAGS to the extracted store with Lockout and the imported Halo and Halo 3 sandboxes")?;
    ensure!(
        source.join("repo.txt").is_file(),
        "No tag repository at {}",
        source.display()
    );
    fs::create_dir_all(root)?;
    for item in fs::read_dir(source)? {
        let item = item?;
        if item.file_name() != DESIGN {
            symlink(item.path(), root.join(item.file_name()))?;
        }
    }
    Ok(())
}

fn open(w: &mut Walk<'_>, game: usize) -> Result<()> {
    w.gameplay_command("HUD")?;
    w.click(&format!("###hud-source-{game}"))?;
    w.until("the HUD's level", |w| {
        let desk = &w.app.sandbox_design;
        desk.failure.is_some() || (desk.game == game && desk.sessions[game].is_some())
    })?;
    let desk = &w.app.sandbox_design;
    ensure!(
        desk.game == game && desk.sessions[game].is_some(),
        "Could not open {} HUD: {}",
        GAMES[game],
        desk.failure
            .as_deref()
            .unwrap_or("the requested design session did not open")
    );
    w.gameplay_rect(CANVAS)?;
    Ok(())
}

fn offset(w: &Walk<'_>, game: usize, key: WidgetKey) -> Result<(i16, i16)> {
    w.app.sandbox_design.sessions[game]
        .as_ref()
        .and_then(|s| s.hud())
        .and_then(|hud| hud.widget(key))
        .map(|widget| widget.offset(Mode::Full))
        .context("Player HUD widget not available")
}

fn editable_piece(w: &Walk<'_>, game: usize) -> Result<(WidgetKey, String)> {
    let session = w.app.sandbox_design.sessions[game]
        .as_ref()
        .context("No HUD session")?;
    let hud = session.hud().context("No player HUD")?;
    let [l, t, r, b] = w.gameplay_rect(CANVAS)?;
    hud.widgets
        .iter()
        .filter(|widget| widget.key.kind == WidgetKind::Bitmap)
        .filter_map(|widget| {
            let key = widget.key;
            let item = format!("###sandbox-hud-design-bitmap:{}", key.index);
            let ([x, y, right, bottom], [cx, cy]) = w.h.scene.find(&item).ok()?;
            let parts =
                w.h.scene
                    .items
                    .iter()
                    .filter(|widget| widget.label.contains("###sandbox-hud-design-"));
            let covered = parts
                .take_while(|widget| !widget.label.ends_with(&item))
                .any(|widget| {
                    let [l, t, r, b] = widget.rect;
                    (l..r).contains(&cx) && (t..b).contains(&cy)
                });
            let width = right - x;
            let height = bottom - y;
            (!covered
                && x > l + 15.
                && y > t + 15.
                && right < r - 54.
                && bottom < b - 20.
                && width >= 12.
                && height >= 12.
                && width * height < (r - l) * (b - t) / 10.)
                .then_some((key, item, width * height))
        })
        .max_by(|a, b| a.2.total_cmp(&b.2))
        .map(|(key, item, _)| (key, item))
        .context("No movable bitmap with space on the right of it")
}

fn hud(name: &'static str, game: usize) -> Result<()> {
    super::super::walk(name, |run| {
        let mut w = run.open()?;
        tag_view(&w.app.tags_root())?;
        w.level(LEVEL);
        let mut picked = None;
        w.step("open-hud", |w| {
            open(w, game)?;
            let (key, item) = editable_piece(w, game)?;
            w.click(&item)?;
            ensure!(
                w.app.sandbox_design.pick == Some(key),
                "Click picked another HUD piece"
            );
            picked = Some((key, item, offset(w, game, key)?));
            w.gameplay_park()
        });
        let before = w.last.clone();
        let key = || {
            picked
                .as_ref()
                .map(|(key, _, _)| *key)
                .context("No edited HUD piece")
        };
        let mut old_rect = None;
        let mut dragged = None;
        let mut nudged = None;
        w.step("drag", |w| {
            let (key, item, was) = picked.as_ref().context("No edited HUD piece")?;
            old_rect = Some(w.gameplay_rect(item)?);
            let (_, [x, y]) = w.h.scene.find(item)?;
            w.h.aim(item)?;
            w.input(super::Step::Wait(2))?;
            w.input(super::Step::Down)?;
            w.input(super::Step::Move(format!("{},{}", x + 24., y)))?;
            w.input(super::Step::Up)?;
            let now = offset(w, game, *key)?;
            ensure!(now.0 > was.0, "Drag did not move the HUD piece right");
            dragged = Some(now);
            w.gameplay_park()
        });
        w.step("picture", |w| {
            let (key, item, _) = picked.as_ref().context("No edited HUD piece")?;
            ensure!(
                w.app.sandbox_design.pick == Some(*key),
                "HUD selection changed during drag"
            );
            let [l, t, r, b] = old_rect.context("No reference rectangle")?;
            let [a, u, z, v] = w.gameplay_rect(item)?;
            let edit = [l.min(a) - 5., t.min(u) - 5., r.max(z) + 5., b.max(v) + 5.];
            w.compare(&before, w.gameplay_rect(CANVAS)?, edit, true)
        });
        w.step("arrow", |w| {
            w.h.hold(Key::ModShift, true);
            let pressed = w.key(Key::RightArrow);
            w.h.hold(Key::ModShift, false);
            pressed?;
            let now = offset(w, game, key()?)?;
            let previous = dragged.context("No drag result")?;
            ensure!(
                now == (previous.0 + 10, previous.1),
                "Shift+Right did not nudge the HUD"
            );
            nudged = Some(now);
            Ok(())
        });
        w.step("undo-redo", |w| {
            w.shortcut(Key::Z, false)?;
            ensure!(
                Some(offset(w, game, key()?)?) == dragged,
                "Undo did not restore the dragged location"
            );
            w.shortcut(Key::Z, true)?;
            ensure!(
                Some(offset(w, game, key()?)?) == nudged,
                "Redo did not restore the nudge"
            );
            Ok(())
        });
        w.step("before-and-now", |w| {
            let (key, item, _) = picked.as_ref().context("No edited HUD piece")?;
            let original = old_rect.context("No reference rectangle")?;
            let edited = w.gameplay_rect(item)?;
            w.click("###sandbox-picture-view-1")?;
            let before = w.gameplay_rect(item)?;
            ensure!(
                (before[0] - original[0]).abs() <= 1.0 && edited[0] > before[0] + 1.0,
                "Before did not show the original position"
            );
            ensure!(
                Some(offset(w, game, *key)?) == nudged,
                "Viewing Before changed the edited position"
            );
            w.click("###sandbox-picture-view-0")?;
            ensure!(
                (w.gameplay_rect(item)?[0] - edited[0]).abs() <= 1.0,
                "Now did not show the edited position"
            );
            Ok(())
        });
        w.step("save", |w| {
            w.click("###hud-view")?;
            w.click("##hud-design-save")?;
            let designs =
                workspace::hud_design::Designs::read(&w.app.tags_root()).map_err(string_error)?;
            ensure!(
                designs
                    .0
                    .get(GAMES[game])
                    .is_some_and(|design| !design.panels.is_empty()),
                "Save did not keep the edited panel"
            );
            Ok(())
        });
        match game {
            0 => w.step("health-samples", health_samples),
            2 => w.step("shield-samples", shield_samples),
            _ => {}
        }
        w.step("follow-player", |w| {
            use agent_proto::live::{Object, Player};
            use crate::ui::sandbox::playback;

            let manual = w.app.hud.state.clone();
            let unit = 1;
            w.app.pairing.shown = Some(live_mirror::Sample {
                tick: 1,
                epoch: 1,
                stale: false,
                objects: vec![Object { id: unit, shield: 0.43, body: 0.71, ..Default::default() }],
                players: vec![Player { unit: Some(unit), ..Default::default() }],
                cameras: vec![],
            });
            let tested = (|| {
                w.input(super::Step::Wait(2))?;
                w.click("###sandbox-state-follow")?;
                let first = playback::state(&w.app);
                ensure!((first.shield, first.body) == (0.43, 0.71), "Follow missed the player");
                let sample = w.app.pairing.shown.as_mut().context("No paired player sample")?;
                sample.objects[0].shield = 0.29;
                w.input(super::Step::Wait(2))?;
                ensure!(playback::state(&w.app).shield == 0.29, "Follow kept the first value");
                ensure!(w.app.hud.state == manual, "Follow overwrote the hand-set values");
                w.click("###sandbox-state-follow")?;
                ensure!(playback::state(&w.app) == manual, "Follow did not release the preview");
                Ok(())
            })();
            w.app.pairing.shown = None;
            tested
        });
        w.step("paired-game-hud", |w| paired_game_hud(w, game));
        drop(w);

        let mut w = run.open()?;
        w.level(LEVEL);
        w.step("reopen", |w| {
            open(w, game)?;
            ensure!(
                Some(offset(w, game, key()?)?) == nudged,
                "The saved location did not reopen"
            );
            Ok(())
        });
        w.step("game", |w| {
            let out = w.run.dir.join("game");
            fs::create_dir_all(&out)?;
            fs::copy(w.app.tags_root().join(DESIGN), out.join(DESIGN))?;
            fs::write(out.join("check.json"), serde_json::to_vec_pretty(&json!({
                "editor": "HUD", "level": LEVEL, "hud": GAMES[game], "design": DESIGN,
                "expect": "Use this local design in an isolated extracted tag store. Start Lockout with the named sandbox and compare its HUD against the walk's final image.",
                "calls": [["render.capture", {}]]
            }))?)?;
            Ok(())
        });
        Ok(())
    })
}

fn health_samples(w: &mut Walk<'_>) -> Result<()> {
    use crate::ui::{sandbox::playback, shell::Place};

    let key = w.app.sandbox_design.sessions[0].as_ref().and_then(|session| session.hud())
        .and_then(|hud| hud.widgets.iter().find(|widget| widget.name == "h1_health_meter"))
        .context("No Halo health meter")?.key;
    w.app.frame.panes.edit("sandbox-design").show("behaviour", Place::Foot);
    w.click(&format!("###bitmap-{}", key.index))?;
    ensure!(w.app.sandbox_design.pick == Some(key), "The health meter was not picked");
    let position = offset(w, 0, key)?;
    for (sample, health) in [1.0, 0.75, 0.5, 0.25].into_iter().enumerate() {
        w.click(&format!("###sandbox-vital-sample-{sample}"))?;
        ensure!(playback::state(&w.app).body == health, "Sample did not set the expected health");
        ensure!(offset(w, 0, key)? == position, "Sample moved the meter");
    }
    ensure!(!w.app.sandbox_design.sessions[0].as_ref().is_some_and(|session| session.is_dirty()),
        "Choosing a health sample did not keep the saved HUD clean");
    Ok(())
}

fn shield_samples(w: &mut Walk<'_>) -> Result<()> {
    use crate::ui::{sandbox::playback, shell::Place};

    let key = w.app.sandbox_design.sessions[2].as_ref().and_then(|session| session.hud())
        .and_then(|hud| hud.widgets.iter().find(|widget| {
            widget.key.kind == WidgetKind::Bitmap && widget.inputs().contains(&16)
                && !widget.inputs().contains(&17)
        }))
        .context("No Halo 3 shield meter")?.key;
    w.app.frame.panes.edit("sandbox-design").show("behaviour", Place::Foot);
    w.click(&format!("###bitmap-{}", key.index))?;
    ensure!(w.app.sandbox_design.pick == Some(key), "The shield meter was not picked");
    let position = offset(w, 2, key)?;
    for (sample, shield) in [1.0, 0.4, 0.0].into_iter().enumerate() {
        w.click(&format!("###sandbox-vital-sample-{sample}"))?;
        ensure!(playback::state(&w.app).shield == shield, "Sample did not set the expected shield");
        ensure!(offset(w, 2, key)? == position, "Sample moved the meter");
    }
    w.click("###sandbox-vital-sample-3")?;
    ensure!(w.app.sandbox_design.playback.name() == Some("recharge"), "Recharge did not start");
    w.click("###sandbox-vital-sample-0")?;
    ensure!(w.app.sandbox_design.playback.name().is_none(), "Full did not stop Recharge");
    ensure!(!w.app.sandbox_design.sessions[2].as_ref().is_some_and(|session| session.is_dirty()),
        "Choosing a shield sample did not keep the saved HUD clean");
    Ok(())
}

fn paired_game_hud(w: &mut Walk<'_>, index: usize) -> Result<()> {
    use agent_proto::{Endpoint, method::HUD_INPUTS_SET, sim::SessionKind};
    use std::{sync::{Arc, Mutex, atomic::{AtomicUsize, Ordering}}, time::Duration};
    use crate::app::pieces::Show;
    use crate::ui::sandbox::{game_picture, render};

    let game = crate::play::testing::fake::Game::start(&format!("hud-hold-{index}"), LEVEL, SessionKind::Local);
    let inputs = Arc::new(Mutex::new(Vec::new()));
    let recorded = inputs.clone();
    game.agent.add_method(HUD_INPUTS_SET, agent::Access::Act, move |p| {
        recorded.lock().unwrap().push(p.clone());
        Ok(json!({"held": p["inputs"]}))
    });
    let draft = w.run.dir.join("held-hud-draft.png");
    render(&mut w.app, index, &draft).map_err(string_error)?;
    let (width, height, _) = bitmap_edit::decode_png(&fs::read(draft)?)?;
    let frame = w.run.dir.join("test-game-hud.png");
    let grey = [90, 90, 90, 255].repeat(width as usize * height as usize);
    fs::write(&frame, bitmap_edit::encode_png(width, height, &grey)?)?;
    let frames = Arc::new(AtomicUsize::new(0));
    let count = frames.clone();
    game.agent.add_method("render.capture", agent::Access::Read, move |_| {
        count.fetch_add(1, Ordering::Relaxed);
        Ok(json!({"path": frame, "tick": 1}))
    });
    let limit = Duration::from_secs(8);
    w.h.studio.play.play.pair(&mut w.app, Endpoint::Unix(game.path.clone()));
    let tested = (|| {
        w.until_for(limit, "the paired game's HUD control", |w| crate::ui::sandbox::hold_off(&w.app).is_none())?;
        let manual = w.app.hud.state.clone();
        w.click("###sandbox-state-hold")?;
        w.until_for(limit, "preview values sent to the game", |_| inputs.lock().unwrap().len() == 1)?;
        let first = inputs.lock().unwrap()[0]["inputs"].clone();
        ensure!(first["16"] == json!(manual.input(16).0), "Hold sent a different shield value");
        ensure!(first["17"] == json!(manual.input(17).0), "Hold sent a different health value");
        ensure!(w.app.hud.state == manual, "Hold changed the editor's manual state");
        w.click("###sandbox-state-hold")?;
        w.until_for(limit, "preview values released", |_| inputs.lock().unwrap().len() == 2)?;
        ensure!(inputs.lock().unwrap()[1]["inputs"].as_object().is_some_and(|v| {
            v.values().all(serde_json::Value::is_null)
        }), "Release did not clear the held inputs");

        w.until_for(limit, "the running paired level", |w| game_picture::off(&w.app).is_none())?;
        w.click("###sandbox-picture-view-2")?;
        w.until_for(limit, "the Game picture", |w| game_picture::state(&w.app) != "waiting")?;
        ensure!(w.app.sandbox_design.picture_view == Show::Game, "Game did not switch the view");
        let copy = w.run.dir.join("shown-game-hud.png");
        render(&mut w.app, index, &copy).map_err(string_error)?;
        ensure!(bitmap_edit::decode_png(&fs::read(copy)?)?.2 == grey, "Game showed a different picture");

        w.click("###sandbox-picture-view-3")?;
        w.until_for(limit, "the Difference picture", |w| game_picture::state(&w.app) != "waiting")?;
        ensure!(w.app.sandbox_design.picture_view == Show::Difference, "Difference did not switch the view");
        let difference = w.run.dir.join("shown-hud-difference.png");
        render(&mut w.app, index, &difference).map_err(string_error)?;
        let diff = bitmap_edit::decode_png(&fs::read(difference)?)?.2;
        ensure!(diff.chunks_exact(4).any(|pixel| pixel[0] > pixel[1]), "Difference marked no changed pixel");
        ensure!(frames.load(Ordering::Relaxed) == 1, "Game and Difference did not share the capture");
        w.click("###sandbox-picture-view-0")?;
        ensure!(w.app.sandbox_design.picture_view == Show::Now, "Now did not restore the local picture");
        Ok(())
    })();
    w.h.studio.play.play.unpair(&mut w.app);
    tested
}

#[test]
#[ignore = "needs the Halo 2 disc, level-view and the extracted Halo sandbox in H2_TAGS"]
fn halo_hud_piece() -> Result<()> {
    hud("halo-hud-piece", 0)
}

#[test]
#[ignore = "needs the Halo 2 disc, level-view and extracted Lockout in H2_TAGS"]
fn halo_2_hud_piece() -> Result<()> {
    hud("halo-2-hud-piece", 1)
}

#[test]
#[ignore = "needs the Halo 2 disc, level-view and the extracted Halo 3 sandbox in H2_TAGS"]
fn halo_3_hud_piece() -> Result<()> {
    hud("halo-3-hud-piece", 2)
}
