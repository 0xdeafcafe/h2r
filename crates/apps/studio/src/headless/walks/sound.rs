//! Sound editing with generated audio and a headless output sink.
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use dear_imgui_rs::Key;
use serde_json::{Value, json};
use sound_edit::fx::{Band, Effect};
use sound_edit::generate::Generator;
use sound_edit::project::Source;
use sound_edit::{Project, SoundKind};
use studio_proto::method as m;

use super::{Step, Walk, walk_with_source, world::point};
use crate::api::Api;
use crate::app::mixes::Mix;

const RATE: u32 = 22_050;
const TAKE_FRAMES: u64 = 2 * RATE as u64;

struct Fixture {
    file: PathBuf,
    edit_track: u64,
    edit_clip: u64,
    take_track: u64,
    takes: [u64; 2],
}

fn fixture(dir: &Path) -> Result<Fixture> {
    let file = dir.join("Gate.mix.yaml");
    let parts = dir.join("Gate.mix");
    fs::create_dir(&parts)?;
    let mut project = Project::new(RATE);
    let edit_track = project.add_track("Gate");
    let take_track = project.add_track("Scrape");
    let mut add = |name: &str, hz, frames, track, take, mute| -> Result<u64> {
        let wave = Generator::Tone { hz }.render(frames, RATE, -14.0).map_err(anyhow::Error::msg)?;
        let file = format!("{name}.wav");
        fs::write(parts.join(&file), wave.to_wav())?;
        project.sources.insert(name.to_owned(), Source { file, frames, edits: Vec::new() });
        let clip = project.insert_clip(track, name, 0).map_err(anyhow::Error::msg)?;
        let placed = project.clip_mut(clip).map_err(anyhow::Error::msg)?;
        placed.take = take;
        placed.mute = mute;
        Ok(clip)
    };
    let edit_clip = add("Gate", 440.0, 3 * u64::from(RATE), edit_track, false, false)?;
    let takes = [
        add("Take 1", 550.0, TAKE_FRAMES, take_track, true, true)?,
        add("Take 2", 660.0, TAKE_FRAMES, take_track, true, false)?,
    ];
    project.check().map_err(anyhow::Error::msg)?;
    fs::write(&file, project.to_yaml())?;
    Ok(Fixture { file, edit_track, edit_clip, take_track, takes })
}

fn rpc(api: &mut Api, w: &mut Walk<'_>, method: &str, params: Value) -> Result<Value> {
    api.call(&mut w.app, method, params)
        .map_err(|why| anyhow::anyhow!("{method}: {why}"))
}

fn open(api: &mut Api, w: &mut Walk<'_>, file: &Path) -> Result<u64> {
    w.app.audition.headless = true;
    let opened = rpc(api, w, m::MIX_OPEN, json!({"file": file, "wait": true}))?;
    let id = opened["mix"].as_u64().context("the sound did not open")?;
    w.input(Step::Wait(5))?;
    ensure!(w.app.front_mix() == Some(id), "the opened sound did not come to the front");
    ensure!(w.app.mix_recorder(id).is_none(), "opening the sound armed the microphone");
    Ok(id)
}

fn mix<'a>(w: &'a Walk<'_>, id: u64) -> Result<&'a Mix> {
    w.app.mixes.get(id).map_err(anyhow::Error::msg)
}

fn one_step(w: &Walk<'_>, id: u64, before: usize) -> Result<()> {
    let after: Vec<_> = mix(w, id)?.steps().collect();
    ensure!(after.len() == before + 1, "expected one undo step after {before}, got {after:?}");
    Ok(())
}

fn region(w: &mut Walk<'_>, item: &str, [from, to]: [f32; 2]) -> Result<()> {
    let ([l, t, r, b], _) = w.h.scene.find(item)?;
    let at = |part| point([l + part * (r - l), t + 0.72 * (b - t)]);
    w.input(Step::Move(at(from)))?;
    w.input(Step::Down)?;
    let moved = w.input(Step::Move(at(to)));
    let up = w.input(Step::Up);
    moved.and(up)
}

fn band(w: &Walk<'_>, id: u64, track: u64) -> Result<Band> {
    let track = mix(w, id)?.project().track(track).map_err(anyhow::Error::msg)?;
    let slot = track.effects.slots.first().context("the track has no effects")?;
    let Effect::Eq { bands } = &slot.effect else {
        anyhow::bail!("the track's first effect is not EQ")
    };
    bands.first().cloned().context("EQ has no point")
}

#[test]
fn edit_tones_pick_best_parts_and_save_a_door() -> Result<()> {
    walk_with_source("sound-edit-save", false, |run| {
        let given = fixture(run.data.path())?;
        let mut api = Api::new();
        let mut w = run.open_workspace(false)?;
        let mut id = 0;
        w.step("open-generated-tones", |w| {
            id = open(&mut api, w, &given.file)?;
            ensure!(mix(w, id)?.project().tracks.len() == 2, "the tracks did not load");
            Ok(())
        });
        w.step("cut", |w| {
            let steps = mix(w, id)?.steps().count();
            let original = mix(w, id)?.project().clip(given.edit_clip).map_err(anyhow::Error::msg)?.len;
            region(w, &format!("###sound-clip-{}", given.edit_clip), [0.26, 0.49])?;
            let picked = mix(w, id)?.stretch.clone().context("the waveform drag picked no stretch")?;
            ensure!(picked.tracks == [given.edit_track], "the stretch covered the wrong track");
            w.shortcut(Key::X, false)?;
            let project = mix(w, id)?.project();
            let track = project.track(given.edit_track).map_err(anyhow::Error::msg)?;
            ensure!(track.clips.len() == 2, "cut did not leave two pieces");
            ensure!(track.clips[0].end() == track.clips[1].at, "cut left a gap");
            ensure!(track.clips[1].end() == original - (picked.to - picked.from), "cut took the wrong length");
            one_step(w, id, steps)
        });
        w.step("fade-in", |w| {
            let steps = mix(w, id)?.steps().count();
            let clip = mix(w, id)?.project().track(given.edit_track).map_err(anyhow::Error::msg)?
                .clips.first().context("nothing to fade")?.id;
            rpc(&mut api, w, m::MIX_PICK, json!({"track": given.edit_track, "clips": [clip]}))?;
            w.input(Step::Wait(3))?;
            w.click("##sound-rise")?;
            let after = mix(w, id)?.project().clip(clip).map_err(anyhow::Error::msg)?;
            ensure!(after.fade_in.len == after.len, "Fade in did not cover the picked clip");
            one_step(w, id, steps)
        });
        w.step("drag-eq-point", |w| {
            rpc(&mut api, w, m::MIX_PICK, json!({"track": given.edit_track, "from": 0, "to": RATE / 2}))?;
            rpc(&mut api, w, m::MIX_EFFECT, json!({
                "op": "add", "on": {"track": given.edit_track},
                "effect": {"kind": "eq", "bands": [{"hz": 440, "gain_db": 0, "q": 1}]}
            }))?;
            w.input(Step::Wait(5))?;
            let before = band(w, id, given.edit_track)?;
            let steps = mix(w, id)?.steps().count();
            let (_, [x, y]) = w.h.scene.find("##sound-eq-point-0")?;
            w.input(Step::Move(point([x, y])))?;
            w.input(Step::Down)?;
            let moved = (|| {
                w.input(Step::Move(point([x + 18., y - 10.])))?;
                ensure!(band(w, id, given.edit_track)? != before, "the EQ point did not change while held");
                w.input(Step::Move(point([x + 32., y - 19.])))
            })();
            let up = w.input(Step::Up);
            moved.and(up)?;
            let after = band(w, id, given.edit_track)?;
            ensure!(after.hz > before.hz && after.gain_db > before.gain_db, "the EQ point did not move up and right");
            one_step(w, id, steps)?;
            w.shortcut(Key::Z, false)?;
            ensure!(band(w, id, given.edit_track)? == before, "Undo did not put the EQ point back");
            w.shortcut(Key::Z, true)?;
            ensure!(band(w, id, given.edit_track)? == after, "Redo did not restore the EQ point");
            Ok(())
        });
        w.step("best-parts", |w| {
            let steps = mix(w, id)?.steps().count();
            w.click("##sound-page-record")?;
            ensure!(w.app.mix_recorder(id).is_none(), "opening Record armed the microphone");
            region(w, &format!("###record-takes-clip-{}", given.takes[0]), [0.18, 0.41])?;
            region(w, &format!("###record-takes-clip-{}", given.takes[1]), [0.62, 0.87])?;
            w.click("##record-put-parts")?;
            let mix = mix(w, id)?;
            let project = mix.project();
            let picked = mix.picked.iter().map(|&id| project.clip(id).map(|c| c.source.as_str()))
                .collect::<Result<Vec<_>, _>>().map_err(anyhow::Error::msg)?;
            ensure!(picked == ["Take 1", "Take 2"], "expected both dragged regions, got {picked:?}");
            let track = project.track(given.take_track).map_err(anyhow::Error::msg)?;
            let chosen = track.clips.iter().find(|c| c.source == "Take 1" && !c.mute)
                .context("the first take's chosen part is still muted")?;
            ensure!(chosen.at > 0 && chosen.end() < TAKE_FRAMES, "it used the whole take");
            ensure!(
                !track.clips.iter().any(|c| c.source == "Take 2" && !c.mute && c.at < chosen.end() && c.end() > chosen.at),
                "another take still plays over the chosen part"
            );
            ensure!(track.clips.iter().any(|c| c.source == "Take 2" && !c.mute && c.at >= chosen.end()), "the second take is no longer heard");
            one_step(w, id, steps)
        });
        w.step("make-a-door", |w| {
            let steps = mix(w, id)?.steps().count();
            w.click("##sound-page-game")?;
            w.click("##sound-kind-door")?;
            let target = mix(w, id)?.project().target.as_ref().context("A door did not set a destination")?;
            ensure!(target.kind == Some(SoundKind::Door) && target.class.as_deref() == Some("device_door"), "the destination was not a door");
            ensure!(target.distance.is_none() && target.pitch_cents.is_none() && target.volume_db.is_none(), "no open disc supplies playback values");
            one_step(w, id, steps)
        });
        let mut saved = None;
        w.step("save", |w| {
            w.shortcut(Key::S, false)?;
            let mix = mix(w, id)?;
            let path = mix.path.clone().context("Save did not write the sound")?;
            ensure!(path != given.file && path.is_file() && !mix.is_changed(), "Save did not write a clean package document");
            let project = mix.project().clone();
            let measure = rpc(&mut api, w, m::MIX_MEASURE, json!({"wait": true}))?;
            let peak = measure["peak_db"].as_f64().context("the saved sound is silent")?;
            saved = Some((path, project, peak));
            Ok(())
        });
        w.step("undo-the-door", |w| {
            w.shortcut(Key::Z, false)?;
            let mix = mix(w, id)?;
            ensure!(mix.project().target.is_none(), "Undo did not remove the door destination");
            ensure!(mix.is_changed(), "the undo should leave a change since Save");
            Ok(())
        });
        drop(w);

        let mut w = run.open_workspace(false)?;
        w.step("reopen-the-save", |w| {
            let (path, expected, peak) = saved.as_ref().context("there is no saved sound to reopen")?;
            let id = open(&mut api, w, path)?;
            let mix = mix(w, id)?;
            ensure!(mix.project() == expected && !mix.is_changed(), "the saved edit did not survive reopening");
            let measure = rpc(&mut api, w, m::MIX_MEASURE, json!({"wait": true}))?;
            let reopened = measure["peak_db"].as_f64().context("the reopened sound is silent")?;
            ensure!((peak - reopened).abs() < 0.01, "the reopened audio level changed");
            Ok(())
        });
        Ok(())
    })
}
