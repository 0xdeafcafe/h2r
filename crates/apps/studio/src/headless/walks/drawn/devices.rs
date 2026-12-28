//! Devices, the headset, the profiler and the running game: the drawn controls no other walk presses.
//! No game, device or stream is started: what needs one is held by the
//! pages' own tests, on readings they hand in.

use anyhow::{Result, ensure};
use dear_imgui_rs::Key;

use super::{Step, walk, workspace};
use crate::app::device_hub::stand_in;
use crate::app::profiler::{Against, View};
use crate::app::shell::LinkPage;
use crate::script::Button;

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn a_starting_set_of_vr_comfort_reaches_the_tuning_and_steps_back() -> Result<()> {
    walk("drawn-vr-comfort", |run| {
        let mut w = run.open()?;
        // Nothing here is saved: the page's files are the checkout's own.
        w.step("open-vr", |w| {
            workspace::command(w, ">VR")?;
            w.h.scene.find("pane-vr-comfort>###vr-from-gentle")?;
            Ok(())
        });
        w.step("gentle-then-quick", |w| {
            let was = w.app.vr_desk.tuning.now;
            let turns = |w: &super::Walk<'_>| {
                let aim = w.app.vr_desk.tuning.now.hand_aim;
                (aim.turn_rate.to_degrees().round(), aim.walk_deadband_deg)
            };
            w.click("pane-vr-comfort>###vr-from-gentle")?;
            ensure!(turns(w) == (60.0, 10.0), "Gentle set {:?}", turns(w));
            w.click("pane-vr-comfort>###vr-from-quick")?;
            ensure!(turns(w) == (200.0, 0.0), "Quick set {:?}", turns(w));
            w.shortcut(Key::Z, false)?;
            ensure!(turns(w) == (60.0, 10.0), "one undo gave {:?}", turns(w));
            w.shortcut(Key::Z, true)?;
            ensure!(turns(w) == (200.0, 0.0), "redo gave {:?}", turns(w));
            w.shortcut(Key::Z, false)?;
            w.shortcut(Key::Z, false)?;
            ensure!(w.app.vr_desk.tuning.now == was, "two undos left the tuning changed");
            Ok(())
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn the_profiler_s_views_and_against_act_with_no_game() -> Result<()> {
    walk("drawn-profiler", |run| {
        let mut w = run.open()?;
        w.step("views", |w| {
            workspace::command(w, ">Profiler")?;
            workspace::page(w, LinkPage::Profiler)?;
            for (n, view) in [(1, View::Drawing), (2, View::Memory), (0, View::Frames)] {
                w.click(&format!("###profiler-view-{n}"))?;
                ensure!(w.app.profiler.view == view, "view {n} did not open");
            }
            Ok(())
        });
        w.step("against", |w| {
            for (row, against) in [("none", Against::Nothing), ("good", Against::Good)] {
                w.click("##profiler-against")?;
                w.click(&format!("###menu-{row}"))?;
                ensure!(w.app.profiler.against == against, "Against did not take {row}");
            }
            Ok(())
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn a_device_row_menu_opens_its_details() -> Result<()> {
    walk("drawn-device-menu", |run| {
        let mut w = run.open()?;
        stand_in::give(&mut w.app, stand_in::board());
        w.step("details-by-row-menu", |w| {
            workspace::command(w, ">Devices")?;
            workspace::page(w, LinkPage::Devices)?;
            ensure!(w.h.scene.find("###device-clean").is_err(), "Details were open already");
            w.input(Step::Click("###device-tv".into(), Button::Right))?;
            for row in ["play", "stop", "details"] {
                w.h.scene.find(&format!("###menu-device-menu-{row}"))?;
            }
            w.click("###menu-device-menu-details")?;
            w.input(Step::Wait(3))?;
            ensure!(w.app.devices.picked.as_deref() == Some("tv"), "the row was not picked");
            w.h.scene.find("###device-clean")?;
            Ok(())
        });
        Ok(())
    })
}
