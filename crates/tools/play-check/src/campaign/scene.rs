//! What each cutscene did: whether it started and ended, how long it ran
//! against its script, its sound, and what it left behind.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::checks::Checks;
use crate::{CheckResult, Group::Campaign as GROUP, Status};

/// Ticks after a scene before what it left behind is judged.
const SETTLE: u64 = 150;
/// A scene this much longer than its script says never ends. Halo 1's opening
/// film is over four minutes, in scripts the timeline does not add up.
const NEVER: u64 = 7 * 60 * 30;

/// One cutscene on screen.
struct Scene {
    name: String,
    began: u64,
    /// Its script's length, and whether that is only a lower bound.
    script: Option<(u64, bool)>,
    sounds: bool,
    admitted: Option<u64>,
    calls: u64,
    middle: bool,
    pictures: Vec<String>,
    faults: Vec<String>,
}

struct Ended {
    scene: Scene,
    at: u64,
}

#[derive(Default)]
pub(super) struct Scenes {
    on: Option<Scene>,
    /// One that ended, until the game has had time to settle.
    ended: Option<Ended>,
    names: BTreeSet<String>,
    seen: usize,
}

impl Scenes {
    pub(super) fn seen(&self) -> usize {
        self.seen
    }

    /// One look, at the game's `at`.
    pub(super) fn look<E>(&mut self, run: &mut Checks<'_, E>, at: &Value, playing: bool) -> Result<(), E> {
        let tick = at["tick"].as_u64().unwrap_or(0);
        if playing {
            if self.on.is_none() {
                if let Some(ended) = self.ended.take() {
                    self.judge(run, ended)?;
                }
                self.on = Some(self.begin(run, tick));
            }
            let Some(scene) = &mut self.on else { return Ok(()) };
            let ran = tick.saturating_sub(scene.began);
            let length = scene.script.map_or(0, |(t, _)| t);
            if !scene.middle && length > 0 && ran >= length / 2 {
                scene.middle = true;
                scene.pictures.extend(run.picture(&format!("scene.{}.middle", scene.name)));
            }
            if ran > 2 * length + NEVER {
                scene.faults.push(format!("it had not ended after {ran} ticks, so it was skipped"));
                let _ = run.call("cinematic.skip", json!({}));
                self.end(run, tick);
            }
        } else if self.on.is_some() {
            self.end(run, tick);
        } else if self.ended.as_ref().is_some_and(|e| tick < e.at || tick - e.at >= SETTLE)
            && let Some(ended) = self.ended.take()
        {
            self.judge(run, ended)?;
        }
        Ok(())
    }

    /// The level is over: what is open is judged as it stands.
    pub(super) fn close<E>(&mut self, run: &mut Checks<'_, E>) -> Result<(), E> {
        if let Some(scene) = self.on.take() {
            // The last cutscene goes straight to the next level: it has no
            // player to give back.
            return write(run, scene, None);
        }
        match self.ended.take() {
            Some(ended) => write(run, ended.scene, None),
            None => Ok(()),
        }
    }

    fn begin<E>(&mut self, run: &mut Checks<'_, E>, tick: u64) -> Scene {
        self.seen += 1;
        let list = run.call("cinematic.list", json!({})).unwrap_or(Value::Null);
        // Of the scripts that run now, the one with the longest timeline.
        let found = list["cinematics"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|c| matches!(c["state"].as_str(), Some("running" | "sleeping")))
            .max_by_key(|c| (c["ticks"].as_u64(), c["events"].as_array().map_or(0, Vec::len)));
        let base = found
            .and_then(|c| c["name"].as_str())
            .map_or_else(|| format!("unnamed_{}", self.seen), str::to_owned);
        let mut name = base.clone();
        let mut n = 1;
        while !self.names.insert(name.clone()) {
            n += 1;
            name = format!("{base}.{n}");
        }
        let calls = run
            .call("hs.calls", json!({"limit":1}))
            .ok()
            .and_then(|v| v["next"].as_u64())
            .unwrap_or(0);
        let mut scene = Scene {
            began: tick,
            script: found.and_then(|c| {
                let ticks = c["ticks"].as_u64()?;
                Some((ticks, c["open"].as_u64() != Some(0)))
            }),
            sounds: false,
            admitted: admitted(run),
            calls,
            middle: false,
            pictures: Vec::new(),
            faults: Vec::new(),
            name,
        };
        scene.pictures.extend(run.picture(&format!("scene.{}.start", scene.name)));
        scene
    }

    fn end<E>(&mut self, run: &mut Checks<'_, E>, tick: u64) {
        let Some(mut scene) = self.on.take() else { return };
        scene.pictures.extend(run.picture(&format!("scene.{}.end", scene.name)));
        let ran = tick.saturating_sub(scene.began);
        match scene.script {
            Some((length, open)) => {
                let slack = 60 + length / 10;
                if ran + slack < length {
                    scene.faults.push(format!("it ran {ran} ticks and its script takes {length}"));
                } else if !open && ran > length + slack {
                    scene.faults.push(format!("it ran {ran} ticks and its script takes only {length}"));
                }
            }
            None => scene.faults.push("no running script looks like it".into()),
        }
        let calls = calls(run, scene.calls);
        scene.sounds = calls.iter().any(|(name, _)| {
            matches!(name.as_str(), "sound_impulse_start" | "sound_looping_start" | "ai_play_line_on_object")
        });
        if scene.sounds
            && let (Some(before), Some(after)) = (scene.admitted, admitted(run))
            && after <= before
        {
            scene.faults.push("its script plays sounds and none was heard".into());
        }
        self.ended = Some(Ended { scene, at: tick });
    }

    fn judge<E>(&mut self, run: &mut Checks<'_, E>, ended: Ended) -> Result<(), E> {
        let left = left_behind(&calls(run, ended.scene.calls));
        write(run, ended.scene, Some(left))
    }
}

/// What the scripts' calls since the scene began leave wrong for the player.
fn left_behind(calls: &[(String, Vec<String>)]) -> Vec<String> {
    let last = |name: &str| {
        calls.iter().rev().find(|(n, _)| n == name).and_then(|(_, args)| args.first()).cloned()
    };
    let mut left = Vec::new();
    if last("player_enable_input").as_deref() == Some("false") {
        left.push("the player was left without control".to_owned());
    }
    if last("camera_control").as_deref() == Some("true") {
        left.push("the camera was not given back".to_owned());
    }
    let fade = |name: &str| calls.iter().rposition(|(n, _)| n == name);
    if fade("fade_out").is_some_and(|out| fade("fade_in").is_none_or(|back| back < out)) {
        left.push("the screen was faded out and never faded in".to_owned());
    }
    left
}

fn write<E>(run: &mut Checks<'_, E>, mut scene: Scene, left: Option<Vec<String>>) -> Result<(), E> {
    scene.faults.extend(left.into_iter().flatten());
    let status = if scene.faults.is_empty() { Status::Passed } else { Status::Failed };
    let message = if scene.faults.is_empty() {
        format!("The cutscene {} started, ended and gave the player back.", scene.name)
    } else {
        format!("The cutscene {} looked wrong: {}.", scene.name, scene.faults.join("; "))
    };
    let mut row = CheckResult::new(GROUP, format!("campaign.scene.{}", scene.name), status, message);
    row.pictures = scene.pictures;
    if let Some((length, open)) = scene.script {
        row = row
            .number("script_ticks", length as f64)
            .number("script_has_untimed_waits", f64::from(u8::from(open)));
    }
    run.emit(row)
}

/// The builtin calls from `since` on, with their arguments in words.
fn calls<E>(run: &mut Checks<'_, E>, since: u64) -> Vec<(String, Vec<String>)> {
    let reply = run.call("hs.calls", json!({"since":since,"limit":4096})).unwrap_or(Value::Null);
    let words = |v: &Value| {
        v.as_array().into_iter().flatten().filter_map(|a| Some(a.as_str()?.to_owned())).collect()
    };
    reply["calls"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| Some((c["builtin"].as_str()?.to_owned(), words(&c["args"]))))
        .collect()
}

/// Sounds the game has let start so far.
fn admitted<E>(run: &mut Checks<'_, E>) -> Option<u64> {
    run.call("audio.voices", json!({})).ok()?["starts"]["admitted"].as_u64()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(name: &str, args: &[&str]) -> (String, Vec<String>) {
        (name.into(), args.iter().map(|a| (*a).to_owned()).collect())
    }

    #[test]
    fn what_a_scene_leaves_behind_is_its_last_word() {
        let good = [
            call("player_enable_input", &["false"]),
            call("camera_control", &["true"]),
            call("fade_out", &["0", "0", "0", "15"]),
            call("fade_in", &["0", "0", "0", "15"]),
            call("camera_control", &["false"]),
            call("player_enable_input", &["true"]),
        ];
        assert!(left_behind(&good).is_empty());
        assert_eq!(left_behind(&good[..3]).len(), 3);
        assert!(left_behind(&[]).is_empty());
    }
}
