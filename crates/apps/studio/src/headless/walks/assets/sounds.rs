//! Sounds, loops and voices: every drawn control.
//! Real clicks on real assets, checked against what the editor holds.
use super::*;
use crate::app::mixes::Mix;
use sound_edit::fx::Effect;
use sound_edit::project::Clip;

const WAVE: &str = "###sound-wave-clip-1";
/// A level with a loop that has another way through it, and that loop.
const MISSION: &str = "05a_deltaapproach";
const LOOP: &str = "05a_04";

fn open_sound(run: &mut Run) -> Result<Walk<'_>> {
    let mut w = open_level(run)?;
    w.step("sound", |w| {
        w.app.audition.headless = true;
        tag(w, *b"snd!", SOUND)?;
        w.until("the take", |w| w.h.scene.find(WAVE).is_ok())
    });
    Ok(w)
}

/// The page of the take again, from the tab of its tracks.
fn back(w: &mut Walk<'_>) -> Result<()> {
    let id = w.app.shown_tags().tags().iter().find(|t| t.group == FourCC(*b"snd!") && t.name == SOUND).context("no such sound")?.id;
    w.click(&format!("##document-tabs>###document-{:?}", Doc::Tag(id)))?;
    w.until("the take", |w| w.h.scene.find(WAVE).is_ok())
}

/// Sweeps the middle half of the take.
fn sweep(w: &mut Walk<'_>) -> Result<()> {
    let [left, top, right, foot] = rect(w, WAVE)?;
    let (y, wide) = (top + (foot - top) * 0.6, right - left);
    drag(w, [left + wide * 0.25, y], [left + wide * 0.75, y])
}

fn first(mix: &Mix) -> Result<&Clip> {
    mix.project().tracks.iter().find_map(|t| t.clips.first()).context("no clip")
}

/// Presses `button` on the page of the take, waits for its tracks, checks
/// them, then undoes it and does it again.
fn changes(w: &mut Walk<'_>, button: &str, swept: bool, is: impl Fn(&Mix) -> Result<bool>) -> Result<()> {
    back(w)?;
    if swept {
        sweep(w)?;
    }
    w.click(button)?;
    w.until("its tracks", |w| sound_mix(w).is_ok())?;
    ensure!(is(sound_mix(w)?)?, "{button} did not do what it says");
    w.shortcut(Key::Z, false)?;
    ensure!(!is(sound_mix(w)?)?, "{button} did not undo");
    ensure!(!sound_mix(w)?.is_changed(), "{button} changed more than one step");
    w.shortcut(Key::Z, true)?;
    ensure!(is(sound_mix(w)?)?, "{button} did not redo");
    // The next one starts from the take as it came.
    w.shortcut(Key::Z, false)
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn the_drawn_sound_page_is_worked_by_hand() -> Result<()> {
    walk("assets-sound-page", |run| {
        let mut w = open_sound(run)?;
        w.step("tree", |w| {
            for row in ["###sound-tree-root", "###sound-tree-takes", "###sound-pick-0-0", "###sound-tree-used", "###sound-tree-folder", "###sound-beside-fire"] {
                ensure!(w.h.scene.find(row).is_ok(), "no {row}");
            }
            w.click("###sound-tree-takes")?;
            ensure!(w.h.scene.find("###sound-pick-0-0").is_err(), "the takes did not fold");
            w.click("###sound-tree-takes")
        });
        w.step("tree-search", |w| {
            edit_box(w, "##sound-tree-find", "fire")?;
            ensure!(w.h.scene.find("###sound-beside-fire").is_ok(), "the search lost what it was for");
            edit_box(w, "##sound-tree-find", "no such sound")?;
            ensure!(w.h.scene.find("###sound-beside-fire").is_err(), "the search left what it is not for");
            w.click("##sound-tree-find")?;
            w.shortcut(Key::A, false)?;
            w.key(Key::Backspace)
        });
        w.step("tree-filter", |w| {
            w.click("##sound-tree-filter")?;
            w.click("###menu-sound-list-folder")?;
            w.input(Step::Wait(3))?;
            ensure!(w.h.scene.find("###sound-tree-folder").is_err(), "the folder is still listed");
            w.click("##sound-tree-filter")?;
            w.click("###menu-sound-list-folder")
        });
        w.step("play-and-stop", |w| {
            for button in ["##sound-play", "##sound-tree-play", "##sound-perm-play-0-0"] {
                w.click(button)?;
                ensure!(w.app.sound_state().playing, "{button} plays nothing");
                w.click(button)?;
                ensure!(!w.app.sound_state().playing, "{button} does not stop");
            }
            Ok(())
        });
        w.step("ends", |w| {
            w.click("##sound-end")?;
            w.input(Step::Wait(2))?;
            w.click("##sound-start")
        });
        w.step("speed", |w| {
            w.click("###sound-speed")?;
            w.click("###menu-sound-speed-1")?;
            w.input(Step::Wait(3))?;
            w.click("##sound-play")?;
            ensure!(w.app.sound_state().playing, "half speed plays nothing");
            w.click("##sound-play")?;
            w.click("###sound-speed")?;
            w.click("###menu-sound-speed-2")
        });
        w.step("pitches", |w| {
            let field = rect(w, WAVE)?;
            let was = w.last.clone();
            w.click("###sound-shown-1")?;
            w.input(Step::Wait(30))?;
            let page = rect(w, "win:screen-sound")?;
            w.compare(&was, page, field, true)?;
            w.click("###sound-shown-0")
        });
        w.step("frames-and-snap", |w| {
            w.click("###sound-times-1")?;
            w.click("##sound-snap")?;
            w.click("##sound-snap")?;
            w.click("###sound-times-0")?;
            w.click("##sound-fit")
        });
        w.step("nothing-changed", |w| {
            ensure!(w.app.mixes.all().is_empty(), "looking at a take opened its tracks");
            Ok(())
        });
        w.step("keep-only-this", |w| {
            let id = w.app.shown_tags().selected.context("no sound in front")?;
            let whole = w.app.sound_clip(id, 0, 0)?.frames() as u64;
            changes(w, "tools-sound>###sound-keep", true, move |m| Ok(first(m)?.len < whole))
        });
        w.step("silence", |w| changes(w, "tools-sound>###sound-silence", true, |m| Ok(m.project().tracks[0].clips.len() == 2)));
        w.step("fade-in", |w| changes(w, "tools-sound>###sound-rise", false, |m| Ok(first(m)?.fade_in.len > 0)));
        w.step("fade-out", |w| changes(w, "tools-sound>###sound-fall", false, |m| Ok(first(m)?.fade_out.len > 0)));
        w.step("louder", |w| changes(w, "tools-sound>###sound-louder", false, |m| Ok(first(m)?.gain_db == 3.0)));
        w.step("even-out", |w| {
            changes(w, "tools-sound>###sound-level", false, |m| {
                Ok(first(m)?.effects.slots.iter().any(|s| s.on && matches!(s.effect, Effect::NormaliseLoudness { lufs, .. } if lufs == -14.0)))
            })
        });
        w.step("join-the-ends", |w| changes(w, "tools-sound>###sound-join", false, |m| Ok(m.project().loop_points.is_some())));
        w.step("kind", |w| {
            back(w)?;
            w.reveal("pane-sound-properties", "###sound-kind")?;
            w.click("###sound-kind")?;
            w.input(Step::Type("A door".into()))?;
            w.key(Key::Enter)?;
            w.until("its tracks", |w| sound_mix(w).is_ok())?;
            let target = sound_mix(w)?.project().target.clone().context("goes nowhere")?;
            ensure!(target.class.is_some(), "the kind was not kept");
            w.shortcut(Key::Z, false)?;
            ensure!(sound_mix(w)?.project().target.as_ref().is_some_and(|t| t.class.is_none()), "the kind did not undo");
            Ok(())
        });
        w.step("tick-off", |w| {
            back(w)?;
            w.click("tools-sound>###sound-fall")?;
            w.until("its tracks", |w| sound_mix(w).is_ok())?;
            let had = first(sound_mix(w)?)?.fade_out;
            ensure!(had.len > 0, "nothing to take off");
            let tick = format!("###sound-change-Fade out-{}", first(sound_mix(w)?)?.id);
            w.click(&tick)?;
            ensure!(first(sound_mix(w)?)?.fade_out.len == 0, "the tick left the fade on");
            w.click(&tick)?;
            ensure!(first(sound_mix(w)?)?.fade_out == had, "the tick put another fade back");
            Ok(())
        });
        w.step("save", |w| {
            w.shortcut(Key::S, false)?;
            ensure!(!sound_mix(w)?.is_changed(), "the mix is still unsaved");
            Ok(())
        });
        drop(w);

        let mut w = open_sound(run)?;
        w.step("reopen", |w| {
            w.click("###sound-tracks")?;
            w.until("saved mix", |w| sound_mix(w).is_ok())?;
            ensure!(first(sound_mix(w)?)?.fade_out.len > 0, "the saved fade is gone");
            Ok(())
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn an_empty_sound_says_what_it_needs() -> Result<()> {
    walk("assets-sound-empty", |run| {
        let mut w = open_sound(run)?;
        w.step("new", |w| {
            w.click("##sound-tree-new")?;
            w.click("###menu-sound-add-new")?;
            w.until("an empty sound", |w| sound_mix(w).is_ok_and(|m| m.project().tracks.is_empty()))
        });
        w.step("choices", |w| {
            for choice in ["###sound-import", "###sound-library", "###sound-mic", "###sound-voice"] {
                ensure!(w.h.scene.find(choice).is_ok(), "no {choice}");
            }
            w.click("###sound-library")
        });
        w.step("still-needs", |w| {
            ensure!(w.h.scene.find("###sound-needs-take").is_ok(), "it does not say it needs a take");
            ensure!(w.h.scene.find("###sound-needs-bring").is_ok(), "nothing brings one in");
            Ok(())
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn a_loop_is_rehearsed_as_the_game_plays_it() -> Result<()> {
    walk("assets-sound-loops", |run| {
        let mut w = run.open_with_world(false)?;
        w.step("loop", |w| {
            w.choose_level(MISSION)?;
            w.app.audition.headless = true;
            let path = w.app.shown_tags().tags().iter().find(|t| t.group == FourCC(*b"lsnd") && t.name.ends_with(LOOP)).context("no such loop")?.name.clone();
            command(w, &format!("# in:{MISSION} group:lsnd {path}"))?;
            w.until("its pieces", |w| w.h.scene.find("###sound-piece-0-1").is_ok())
        });
        let id = w.app.shown_tags().selected.context("no loop in front")?;
        let plan = move |w: &Walk<'_>| w.app.lsnd_remix(id).map(|r| r.plan).unwrap_or_default();
        w.step("pieces", |w| {
            w.click("###sound-piece-0-1")?;
            ensure!(w.h.scene.find("###sound-now-and-then").is_ok(), "the tree leaves out what plays now and then");
            Ok(())
        });
        w.step("other-loop", |w| {
            ensure!(plan(w).alternate_at_ms.is_none(), "it starts with a change of loop");
            w.click("###music-alt")?;
            ensure!(plan(w).alternate_at_ms.is_some(), "the other loop was not asked for");
            w.click("##music-undo")?;
            ensure!(plan(w).alternate_at_ms.is_none(), "it did not undo");
            w.click("##music-redo")?;
            ensure!(plan(w).alternate_at_ms.is_some(), "it did not redo");
            Ok(())
        });
        w.step("stop-as-the-game-would", |w| {
            let was = plan(w).stop_at_ms;
            w.click("##music-run")?;
            w.input(Step::Wait(30))?;
            w.click("###music-stop")?;
            ensure!(plan(w).stop_at_ms < was, "the stop was not asked for now");
            w.input(Step::Wait(3))?;
            w.click("##music-run")
        });
        w.step("row", |w| {
            for tool in ["##music-end", "##music-start", "##music-snap", "##music-snap", "###music-times-1", "###music-times-0", "##music-whole"] {
                w.click(tool)?;
            }
            Ok(())
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn a_voice_has_its_lines_and_its_steps() -> Result<()> {
    walk("assets-voice", |run| {
        let mut w = run.open_with_world(false)?;
        w.step("voice", |w| {
            w.choose_level(MISSION)?;
            w.app.open_voice("cortana");
            w.until("her page", |w| w.h.scene.find("###voice-shows-0").is_ok())
        });
        w.step("set-up", |w| {
            w.click("###voice-shows-1")?;
            ensure!(w.app.voices.pane == crate::app::voices::Pane::Setup, "Set up did not open");
            w.until("its steps", |w| w.h.scene.find("###voice-step-read-all").is_ok())
        });
        w.step("lines", |w| {
            w.click("###voice-shows-0")?;
            ensure!(w.app.voices.pane == crate::app::voices::Pane::Lines, "Lines did not open");
            Ok(())
        });
        w.step("only-this-level", |w| {
            w.click("##voices-short")?;
            ensure!(w.h.scene.find("###voices-cortana").is_ok(), "she has lines on this level");
            w.click("##voices-short")
        });
        Ok(())
    })
}
