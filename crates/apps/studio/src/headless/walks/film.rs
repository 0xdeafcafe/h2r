//! The short film of the drawings, `soda`, from its three picks to a video
//! on disk, and the film opened again in a fresh ick.

use std::time::Duration;

use anyhow::{Context, Result, ensure};
use dear_imgui_rs::Key;
use film_desk::laid;
use short_film::Film;

use super::{Step, Walk, walk};

const NAME: &str = "soda";
/// Every level of a disc is read for its people and its sounds.
const READS: Duration = Duration::from_secs(600);
const DRAWS: Duration = Duration::from_secs(1800);
const LINES: [&str; 2] = ["That thing just ate my dollar.", "Him not thing. Him Vendy."];

fn film<'w>(w: &'w Walk<'_>) -> Result<&'w Film> {
    Ok(w.app.film.desk.as_ref().context("no film is open")?.film())
}

fn wait(w: &mut Walk<'_>, frames: usize) -> Result<()> {
    w.input(Step::Wait(frames))
}

/// A part of the film, by its place in the switch over the document.
fn part(w: &mut Walk<'_>, n: usize) -> Result<()> {
    w.click(&format!("###film-part-{n}"))?;
    wait(w, 5)
}

fn start(w: &mut Walk<'_>) -> Result<()> {
    w.shortcut(Key::Key1, false)?;
    w.click("###home-new-short-film")?;
    w.until_for(READS, "two people of the disc", |w| w.app.film.draft.who.len() == 2)?;
    w.click("##film-name")?;
    w.input(Step::Type(NAME.to_owned()))?;
    w.key(Key::Enter)?;
    // The page answers 1 to 4 when no field has the keyboard.
    w.click("###film-what-1")?;
    wait(w, 5)?;
    ensure!(w.app.film.draft.name == NAME, "the name is {:?}", w.app.film.draft.name);
    Ok(())
}

fn begin(w: &mut Walk<'_>) -> Result<()> {
    w.click("###film-start")?;
    wait(w, 5)?;
    let made = film(w)?;
    ensure!((made.people.len(), made.lines.len()) == (2, 2), "{} people with {} lines", made.people.len(), made.lines.len());
    ensure!(!w.app.film.unsaved(), "Start keeps the film");
    Ok(())
}

/// A press on a prop puts it beside the others.
fn prop(w: &mut Walk<'_>) -> Result<()> {
    w.click("###film-add")?;
    w.click("###film-add-prop")?;
    w.click("##film-props-find")?;
    w.input(Step::Type("bench".to_owned()))?;
    wait(w, 5)?;
    let model = crate::app::film::found::Found::matching(&w.app.film.found.props, "bench").first().context("the disc has no bench")?.model.clone();
    w.click(&format!("###film-props-{model}"))?;
    wait(w, 5)?;
    ensure!(film(w)?.props.iter().any(|p| p.model == model), "the prop is not in the film");
    w.shortcut(Key::Z, false)?;
    ensure!(film(w)?.props.is_empty(), "Undo takes the prop out in one step");
    w.shortcut(Key::Z, true)?;
    ensure!(film(w)?.props.len() == 1, "Redo puts it back");
    Ok(())
}

/// Type what line `n` says, picked in the list on Stage.
fn line(w: &mut Walk<'_>, n: usize) -> Result<()> {
    part(w, 0)?;
    let id = film(w)?.lines.get(n).context("no such line")?.id;
    w.click(&format!("###film-row-{id}"))?;
    part(w, 1)?;
    w.click("##film-line-text")?;
    w.shortcut(Key::A, false)?;
    w.input(Step::Type(LINES[n].to_owned()))?;
    w.key(Key::Escape)?;
    wait(w, 5)?;
    let said = &film(w)?.lines[n].text;
    ensure!(said == LINES[n], "line {n} says {said:?}");
    Ok(())
}

/// The first sound a search finds, at the playhead.
fn sound(w: &mut Walk<'_>) -> Result<()> {
    w.click("##film-sounds-find")?;
    w.input(Step::Type("footstep".to_owned()))?;
    wait(w, 5)?;
    let found = &w.app.film.found.sounds;
    let path = found.iter().find(|s| s.kind == crate::app::film::found::Kind::Steps && s.path.contains("footstep")).context("the disc has no footsteps")?.path.clone();
    w.input(Step::Hover(format!("###film-sound-{path}")))?;
    w.click(&format!("##film-sound-{path}-trail"))?;
    w.until("the sound in the film", |w| film(w).is_ok_and(|f| !f.sounds.is_empty()))
}

fn cameras(w: &mut Walk<'_>) -> Result<()> {
    part(w, 2)?;
    w.click("###film-cut-for-me")?;
    wait(w, 5)?;
    let cut = laid(film(w)?).len();
    ensure!(cut >= 2, "one shot a line at least, and there are {cut}");
    // A close up at the playhead, by its key.
    w.key(Key::End)?;
    w.key(Key::Home)?;
    w.key(Key::Key5)?;
    wait(w, 5)?;
    let shots = laid(film(w)?);
    ensure!(shots.first().is_some_and(|s| s.from == 0.0) && shots.last().is_some_and(|s| s.to == 10.0), "the shots fill the film: {shots:?}");
    Ok(())
}

fn save(w: &mut Walk<'_>) -> Result<()> {
    w.shortcut(Key::S, false)?;
    ensure!(!w.app.film.unsaved(), "it is not saved: {:?}", w.app.film.said);
    Ok(())
}

fn video(w: &mut Walk<'_>) -> Result<()> {
    part(w, 3)?;
    w.click("###film-quick")?;
    w.click("###film-size-0")?;
    wait(w, 3)?;
    ensure!((w.app.film.make.best, w.app.film.make.size) == (false, 720), "{:?}", w.app.film.make);
    w.click("###film-make-video")?;
    w.until_for(DRAWS, "the video", |w| !w.app.film.videos.running())?;
    let done = w.app.film.videos.finished().last().with_context(|| format!("no video: {:?}", w.app.film.said))?;
    ensure!(done.frames == 300, "10 seconds of 30 frames, and it has {}", done.frames);
    let bytes = std::fs::metadata(&done.path)?.len();
    ensure!(bytes > 10_000, "{} is {bytes} bytes", done.path.display());
    std::fs::copy(&done.path, w.run.dir.join("soda.mp4"))?;
    Ok(())
}

fn again(w: &mut Walk<'_>) -> Result<()> {
    w.shortcut(Key::Key1, false)?;
    w.click("###home-new-short-film")?;
    wait(w, 5)?;
    w.click(&format!("###film-kept-{NAME}"))?;
    wait(w, 5)?;
    let said: Vec<&str> = film(w)?.lines.iter().map(|l| l.text.as_str()).collect();
    ensure!(said == LINES, "the lines are {said:?}");
    ensure!(film(w)?.props.len() == 1 && film(w)?.sounds.len() == 1, "its prop and its sound are kept");
    Ok(())
}

#[test]
#[ignore = "needs a Halo 2 disc, graphics adapter and level-view"]
fn a_new_short_film_becomes_a_video() -> Result<()> {
    walk("short-film", |run| {
        let mut w = run.open()?;
        w.app.pairing.level_view.enabled = false;
        w.app.audition.headless = true;
        w.step("new", start);
        w.step("stage", begin);
        w.step("prop", prop);
        w.step("first-line", |w| line(w, 0));
        w.step("second-line", |w| line(w, 1));
        w.step("sound", sound);
        w.step("cameras", cameras);
        w.step("save", save);
        w.step("video", video);
        drop(w);
        let mut w = run.open()?;
        w.app.pairing.level_view.enabled = false;
        w.step("opened-again", again);
        Ok(())
    })
}
