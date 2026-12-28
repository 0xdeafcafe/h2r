//! My face from a recording to a saved line, over an invented sound. The
//! face is made from numbers: nobody is in it, no camera or microphone is
//! opened, and it needs no disc.

use anyhow::{Context, Result, ensure};
use dear_imgui_rs::Key;
use mocap::face::SourceTrack;

use super::{Headless, Run, SIZE, Step, Walk, walk_made_up};
use crate::api::sound::tests::mouth_map;
use crate::app::faces::{self, tests::act_out};
use crate::app::{Doc, tag_tests};

/// ick with the invented level open and My face of its one sound in front.
fn open(run: &mut Run) -> Result<Walk<'_>> {
    let h = Headless::new(SIZE, 1.)?;
    let (mut app, ..) = tag_tests::app_with_registry(run.data.path(), mouth_map(), tag_tests::registry());
    app.audition.headless = true;
    app.no_window = true;
    let sound = app.shown_tags().tags().iter().find(|t| t.group.0 == *b"snd!").context("no invented sound")?.id;
    let mut actions = Vec::new();
    crate::ui::tags::go_to_tag(&app, sound, &mut actions);
    for action in actions {
        app.dispatch(action);
    }
    let mut w = Walk { run, h, app: Box::new(app), faults: Vec::new(), last: None };
    w.step("my-face", |w| {
        w.input(Step::Wait(5))?;
        w.click("My face###sound-side-2")?;
        w.until("the line", |w| w.app.faces_in_front() && w.app.lips_sound().is_some())
    });
    Ok(w)
}

fn read(w: &mut Walk<'_>) -> Result<()> {
    w.until("the take to be read", |w| w.app.faces.taken().is_some_and(|t| t.heard.is_some()))
}

#[test]
#[ignore = "a proof walk"]
fn a_made_up_face_goes_onto_a_line() -> Result<()> {
    walk_made_up("face-line", |run| {
        let mut w = open(run)?;
        w.step("record", |w| {
            ensure!(!w.app.faces.looking(), "the camera was on by itself");
            w.click("Record###face-step-1")?;
            act_out(&mut w.app, 2.);
            w.check(!w.app.faces.busy(), "it did not stop when nobody talked");
            read(w)?;
            w.check(!w.app.faces.looking(), "a camera was opened");
            Ok(())
        });
        w.step("views", |w| {
            for (key, view) in [(Key::Key1, faces::View::Side), (Key::Key3, faces::View::You), (Key::Key4, faces::View::Character), (Key::Key2, faces::View::Over)] {
                w.key(key)?;
                w.check(faces::View::of(w.app.faces.two.stand) == view, format!("{key:?} did not turn to {view:?}"));
            }
            Ok(())
        });
        w.step("clean-up", |w| {
            w.click("Clean up###face-step-2")?;
            w.click("##face-said")?;
            w.input(Step::Type("What now".into()))?;
            w.until("the words", |w| w.app.faces.doc().is_some_and(|d| d.edits.now().text.as_deref() == Some("What now")))
        });
        w.step("blend", |w| {
            // The keyboard is the text's until the page is pressed.
            w.click("##face-start")?;
            w.key(Key::G)?;
            w.click("###face-from-blend")?;
            let stretches = &w.app.faces.settings().context("no take")?.stretches;
            ensure!(stretches.len() == 1 && stretches[0].source == SourceTrack::Blend, "{stretches:?}");
            Ok(())
        });
        w.step("undo-and-redo-the-blend", |w| {
            w.shortcut(Key::Z, false)?;
            w.check(w.app.faces.settings().is_some_and(|s| s.stretches.is_empty()), "undo left the stretch");
            w.shortcut(Key::Z, true)?;
            w.check(w.app.faces.settings().is_some_and(|s| s.stretches.len() == 1), "redo did not bring it back");
            Ok(())
        });
        let mut came = None;
        w.step("put-it-in", |w| {
            came = Some(w.app.faces_line().map_err(anyhow::Error::msg)?.curve.clone());
            w.click("###face-next")?;
            w.click("###face-put")?;
            let now = w.app.faces_line().map_err(anyhow::Error::msg)?.curve.clone();
            w.check(came.as_ref() != Some(&now), format!("the line did not change: {:?}", w.app.faces.said));
            Ok(())
        });
        w.step("undo-and-put-again", |w| {
            w.shortcut(Key::Z, false)?;
            let now = w.app.faces_line().map_err(anyhow::Error::msg)?.curve.clone();
            w.check(came.as_ref() == Some(&now), "undo did not give the line its mouth back");
            w.click("###face-put")
        });
        w.step("save", |w| {
            w.shortcut(Key::S, false)?;
            let sound = w.app.lips_sound().context("no sound")?;
            w.check(!w.app.doc_dirty(Doc::Tag(sound)), "the sound is still not saved");
            Ok(())
        });
        drop(w);

        let mut w = open(run)?;
        w.step("reopened", |w| {
            read(w)?;
            w.click("Clean up###face-step-2")?;
            let settings = w.app.faces.settings().context("the take is gone")?;
            ensure!(settings.stretches.len() == 1, "the blend is gone");
            let taken = w.app.faces.taken().context("the take is gone")?;
            ensure!(taken.pictures.is_empty(), "a picture was written to a file");
            w.words("pane-face-takes", "Take 1");
            Ok(())
        });
        Ok(())
    })
}
