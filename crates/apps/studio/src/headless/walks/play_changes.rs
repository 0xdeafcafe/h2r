//! What was changed during play, over an invented level and with no disc and
//! no game: the group in the Changes pane, one change put back, one kept, and
//! all put back.

use anyhow::{Result, anyhow, ensure};
use dear_imgui_rs::Key;
use scenario_edit::{BlockKind, Command, Value};

use super::workspace::away;
use super::{Walk, walk_bare};
use crate::app::frame::Drawer;
use crate::app::shell_tests::Temp;
use crate::play::warm::PlayState;

fn at(w: &Walk<'_>, kind: BlockKind) -> Result<f32> {
    let place = w.app.session.scenario().and_then(|level| level.get(kind, 0, "position").ok());
    place.and_then(|place| place.as_vec3()).map(|[x, ..]| x).ok_or_else(|| anyhow!("{kind:?} 0 has no place"))
}

/// A round with nothing drawn in it: no game is there to keep it running.
fn round(w: &mut Walk<'_>, x: f32) -> Result<()> {
    w.app.pairing.play_state = PlayState::Playing;
    w.app.follow_play();
    for kind in [BlockKind::NetgameFlags, BlockKind::Weapons] {
        w.app.session.apply(Command::set(kind, 0, "position", Value::Vec3([x, 1.0, 1.0])))?;
    }
    w.app.pairing.play_state = PlayState::Idle;
    w.app.follow_play();
    Ok(())
}

fn ids(w: &mut Walk<'_>) -> Vec<u64> {
    w.app.during_play().rows.iter().map(|row| row.id).collect()
}

#[test]
#[ignore = "draws pictures"]
fn what_was_changed_during_play_is_kept_and_put_back() -> Result<()> {
    walk_bare("play-changes", |run| {
        let temp = Temp::new("walk-play-changes");
        let app = crate::headless::frame_sidebar_shots::opened_level(&temp);
        let mut w = run.open_on(app, false)?;
        let (flag, weapon) = (at(&w, BlockKind::NetgameFlags)?, at(&w, BlockKind::Weapons)?);
        w.step("nothing-changed", |w| {
            w.app.frame.drawer = Some(Drawer::Changes);
            away(w)?;
            ensure!(!crate::probe::says("", "Changed during play"), "there is a group with nothing in it");
            Ok(())
        });
        w.step("after-a-round", |w| {
            round(w, 5.0)?;
            away(w)?;
            w.words("", "Changed during play");
            ensure!(ids(w).len() == 2, "{:?}", ids(w));
            Ok(())
        });
        w.step("one-put-back", |w| {
            // The weapon was moved last, so it is the first.
            let id = ids(w)[0];
            w.click(&format!("###footer-played-{id}-act-1"))?;
            away(w)?;
            ensure!(at(w, BlockKind::Weapons)? == weapon && at(w, BlockKind::NetgameFlags)? == 5.0, "the wrong one went back");
            ensure!(ids(w).len() == 1, "{:?}", ids(w));
            Ok(())
        });
        w.step("undo-brings-it-again", |w| {
            w.shortcut(Key::Z, false)?;
            away(w)?;
            ensure!(at(w, BlockKind::Weapons)? == 5.0 && ids(w).len() == 2, "Undo did not bring it again");
            Ok(())
        });
        w.step("one-kept", |w| {
            let id = ids(w)[1];
            w.click(&format!("###footer-played-{id}-act-0"))?;
            away(w)?;
            ensure!(at(w, BlockKind::NetgameFlags)? == 5.0 && ids(w).len() == 1, "keeping it changed something");
            w.words("", "Other changes");
            Ok(())
        });
        w.step("all-put-back", |w| {
            round(w, 9.0)?;
            away(w)?;
            w.click("###changes-put-back-all")?;
            away(w)?;
            ensure!(ids(w).is_empty(), "{:?}", ids(w));
            // The flag was at 5 as the second round began: it was kept there.
            ensure!(at(w, BlockKind::NetgameFlags)? == 5.0 && at(w, BlockKind::Weapons)? == weapon, "not as it was");
            ensure!(!crate::probe::says("", "Changed during play"), "the group stays with nothing in it");
            ensure!(flag != 5.0, "the level began as the round left it");
            Ok(())
        });
        Ok(())
    })
}
