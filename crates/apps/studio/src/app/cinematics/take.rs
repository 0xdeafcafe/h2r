//! Possess an actor and record a take (docs/apps/studio/cinematics.md,
//! "Possess and record").
//!
//! **Possess.** The paired game's `unit.possess` gives the player the unit
//! a cutscene names (`agent::sim::possess`): the owner's input drives it
//! and the game's player camera follows it. `unit.release` (Esc in the
//! panel) gives the player its own unit back.
//!
//! **Record.** `unit.capture.start` samples the possessed unit's control
//! each tick; `unit.capture.stop` answers the samples. They are encoded as
//! a recorded animation's stream (`hs::recording_capture::encode`), saved
//! through the Recordings tool's write path (`App::recording_take`: the
//! actor's take recording replaced, or a recording no script plays
//! reused), and cued as `(recording_play actor take)` at the tick the
//! take started, through the set piece's source edits
//! ([`super::set_piece::edit::insert_at`]), compiled as `cine.set`'s
//! other edits are. A retake of a recording the cutscene already plays
//! replaces its stream and leaves the script as it is.
//!
//! A package cinematic's cast is possessed by the objects that play them,
//! and a take of one is a bar on their track in its timeline.

use ::workspace::cinematic::timeline::{Actor, Body, Clip, Fade, What};
use ::workspace::cinematic::{Change, Edge, Ripple};
use serde_json::{Value, json};

use super::set_piece::edit;
use super::{Landed, Refusal};
use crate::app::recordings;

/// The actor the paired game's player drives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Possession {
    pub actor: String,
    /// The unit's handle, eight hex digits.
    pub unit: String,
    /// The unit has an actor (AI) the possession does not detach.
    pub ai: bool,
}

/// A take being captured.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Take {
    pub actor: String,
    /// The playhead when it started: where its cue goes.
    pub tick: u32,
    /// The recording it is saved as.
    pub recording: String,
}

/// How a take landed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Landing {
    pub slot: recordings::TakeSlot,
    /// The cue's source edit, or `None` when the cutscene already plays
    /// the recording (a retake).
    pub cue: Option<Landed>,
    pub samples: usize,
    pub stopped: Option<String>,
}

fn from_recordings(r: recordings::Refusal) -> Refusal {
    match r {
        recordings::Refusal::Params(m) => Refusal::Params(m),
        recordings::Refusal::Refused(m) => Refusal::Refused(m),
    }
}

fn game(e: agent_proto::RpcError) -> Refusal {
    Refusal::Refused(e.message)
}

/// The recording a take of `actor` at `tick` is saved as: the one the
/// cutscene plays on it there (a retake), else the first of
/// `<actor>_take`, `<actor>_take_2`, ... that `taken` (the map's
/// recordings) does not have.
pub fn take_name(
    piece: &super::set_piece::SetPiece,
    actor: &str,
    tick: u32,
    taken: &dyn Fn(&str) -> bool,
) -> String {
    let retake = piece
        .actors
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(actor))
        .and_then(|a| {
            a.cues
                .iter()
                .filter(|c| c.call.starts_with("recording_play") && c.tick <= tick)
                .rfind(|c| c.ticks.is_none_or(|t| tick < c.tick.saturating_add(t.max(1))))
                .and_then(|c| c.source.clone())
        });
    if let Some(r) = retake {
        return r;
    }
    let mut base = format!("{}_take", actor.to_ascii_lowercase());
    base.truncate(26);
    (1..)
        .map(|n| if n == 1 { base.clone() } else { format!("{base}_{n}") })
        .find(|n| !taken(n))
        .expect("some name is free")
}

/// The game's samples as the encoder's.
pub fn samples(capture: &Value) -> Result<Vec<hs::recording_capture::Sample>, String> {
    let c: agent_proto::possess::Capture =
        serde_json::from_value(capture.clone()).map_err(|e| format!("unit.capture.stop's answer: {e}"))?;
    Ok(c.samples
        .iter()
        .map(|s| hs::recording_capture::Sample {
            throttle: s.throttle,
            flags: s.flags,
            facing: s.facing,
            aiming: s.aiming,
            looking: s.looking,
            weapon: s.weapon,
            second_weapon: s.second_weapon,
        })
        .collect())
}

impl crate::app::App {
    fn cinematic_paired(&self) -> Result<(), Refusal> {
        let paired = self
            .pairing
            .published
            .as_ref()
            .is_some_and(|s| s["state"] == "connected");
        if paired {
            Ok(())
        } else {
            Err(Refusal::Refused("possession drives a unit in the paired game: start or pair a game first".into()))
        }
    }

    /// Somebody in the cast of the shown package cinematic, by their name
    /// or by the object that plays them.
    fn cinematic_cast(&self, name: &str) -> Option<Actor> {
        let doc = self.cinematics.authored.docs.get(self.cinematics.shown_authored()?)?;
        let is = |a: &Actor| a.name.eq_ignore_ascii_case(name) || a.object.eq_ignore_ascii_case(name);
        doc.to_timeline().cast.into_iter().find(is)
    }

    /// The unit script name of actor `name` of the shown script.
    fn cinematic_scripted_actor(&self, name: &str) -> Result<String, Refusal> {
        let piece = self
            .cinematics
            .piece()
            .ok_or_else(|| Refusal::Refused("no cutscene is shown".into()))?;
        let actor = piece
            .actors
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case(name))
            .ok_or_else(|| Refusal::Params(format!("the shown cutscene has no actor {name:?}")))?;
        if !actor.named || actor.kind == super::set_piece::ActorKind::Ai {
            return Err(Refusal::Params(format!(
                "{name} is not an object name (a squad or an expression): only a named unit can be possessed"
            )));
        }
        Ok(actor.name.clone())
    }

    /// Possess actor `name` of the shown cutscene in the paired game: an
    /// actor of the level's script, or somebody in a package cinematic's
    /// cast.
    pub fn cinematic_possess(&mut self, name: &str) -> Result<Value, Refusal> {
        self.sync_cinematics();
        self.cinematic_paired()?;
        if self.cinematics.take.is_some() {
            return Err(Refusal::Refused("a take is recording: stop it first".into()));
        }
        let actor = match self.cinematic_cast(name) {
            Some(a) if a.tag.is_some() => {
                return Err(Refusal::Params(format!(
                    "{} is made by the cinematic when it plays: only a named unit of the level can be possessed",
                    a.name
                )));
            }
            Some(a) => a.object,
            None => self.cinematic_scripted_actor(name)?,
        };
        let answer = crate::api::cinematics::game_call(self, agent_proto::possess::POSSESS, json!({"name": actor}))
            .map_err(game)?;
        self.cinematics.possessed = Some(Possession {
            actor: actor.clone(),
            unit: answer["unit"].as_str().unwrap_or_default().to_owned(),
            ai: answer.get("actor").is_some_and(|a| !a.is_null()),
        });
        self.cinematics.game = Some(Ok(format!("{actor}: possessed (Esc gives the player back)")));
        Ok(answer)
    }

    /// Give the player its own unit back. A running take stops first and
    /// is kept.
    pub fn cinematic_release(&mut self) -> Result<Value, Refusal> {
        let mut out = json!({});
        if self.cinematics.take.is_some() {
            out["take"] = self.cinematic_record_stop()?;
        }
        if self.cinematics.possessed.is_none() {
            return Err(Refusal::Params("nothing is possessed".into()));
        }
        self.cinematic_paired()?;
        let answer = crate::api::cinematics::game_call(self, agent_proto::possess::RELEASE, json!({}));
        // Released or not, the panel no longer drives it: a refusal is
        // said, and possession can be asked again.
        let was = self.cinematics.possessed.take();
        let answer = answer.map_err(game)?;
        self.cinematics.game = Some(Ok(format!(
            "{}: released",
            was.map_or_else(String::new, |p| p.actor)
        )));
        out["released"] = answer;
        Ok(out)
    }

    /// Start a take of the possessed actor, cued at the playhead.
    pub fn cinematic_record_start(&mut self) -> Result<Value, Refusal> {
        self.sync_cinematics();
        self.cinematic_paired()?;
        let Some(p) = self.cinematics.possessed.clone() else {
            return Err(Refusal::Refused("possess an actor first: a take records the unit the owner drives".into()));
        };
        if self.cinematics.take.is_some() {
            return Err(Refusal::Refused("a take is already recording".into()));
        }
        let tick = self.cinematics.playhead;
        let names: Vec<String> = self
            .recordings_loaded()
            .map(|rows| rows.iter().map(|r| r.recorded.name.to_ascii_lowercase()).collect())
            .unwrap_or_default();
        let taken = |n: &str| names.iter().any(|m| m.eq_ignore_ascii_case(n));
        let recording = self
            .cinematics
            .piece()
            .map(|piece| take_name(piece, &p.actor, tick, &taken))
            .ok_or_else(|| Refusal::Refused("no cutscene is shown".into()))?;
        let answer = crate::api::cinematics::game_call(self, agent_proto::possess::CAPTURE_START, json!({}))
            .map_err(game)?;
        self.cinematics.take = Some(Take { actor: p.actor.clone(), tick, recording: recording.clone() });
        self.cinematics.game = Some(Ok(format!("{}: recording {recording} from {tick}", p.actor)));
        Ok(json!({"actor": p.actor, "tick": tick, "recording": recording, "game": answer}))
    }

    /// Stop the take: encode it, save it as its recording and cue it.
    pub fn cinematic_record_stop(&mut self) -> Result<Value, Refusal> {
        let Some(take) = self.cinematics.take.take() else {
            return Err(Refusal::Params("no take is recording".into()));
        };
        let capture = crate::api::cinematics::game_call(self, agent_proto::possess::CAPTURE_STOP, json!({}))
            .map_err(game)?;
        let landing = self.cinematic_land_take(&take, &capture)?;
        let mut out = json!({
            "actor": take.actor,
            "recording": landing.slot.name,
            "index": landing.slot.index,
            "ticks": landing.slot.ticks,
            "tick": take.tick,
            "samples": landing.samples,
        });
        if let Some(r) = &landing.slot.replaced {
            out["reused"] = json!(r);
        }
        if let Some(s) = &landing.stopped {
            out["stopped"] = json!(s);
        }
        out["cue"] = match &landing.cue {
            None => json!("retake"),
            Some(Landed::Compiled) => json!("compiled"),
            Some(Landed::Pending(why)) => json!({"pending": why}),
            Some(Landed::Document) => json!("document"),
        };
        self.cinematics.game = Some(Ok(format!(
            "{}: take {} saved ({} ticks)",
            take.actor, landing.slot.name, landing.slot.ticks
        )));
        Ok(out)
    }

    /// Save `capture` (`unit.capture.stop`'s answer) for `take`.
    pub fn cinematic_land_take(&mut self, take: &Take, capture: &Value) -> Result<Landing, Refusal> {
        let samples = samples(capture).map_err(Refusal::Refused)?;
        let stopped = capture["stopped"].as_str().map(str::to_owned);
        let slot = self
            .recording_take(&take.recording, |version| hs::recording_capture::encode(&samples, version))
            .map_err(from_recordings)?;
        if let Some(actor) = self.cinematic_cast(&take.actor) {
            let cue = self.cinematic_cast_take(&actor.name, &slot.name, take.tick, samples.len())?;
            return Ok(Landing { samples: samples.len(), slot, cue, stopped });
        }
        let name = self.cinematic_selected_name()?;
        let piece = self.cinematic_piece(&name)?;
        let cued = piece.actors.iter().any(|a| {
            a.name.eq_ignore_ascii_case(&take.actor)
                && a.cues
                    .iter()
                    .any(|c| c.call.starts_with("recording_play") && c.source.as_deref().is_some_and(|s| s.eq_ignore_ascii_case(&slot.name)))
        });
        let cue = if cued {
            None
        } else {
            let source = self.cinematic_source(&name)?;
            let text = edit::recording_cue(&take.actor, &slot.name).map_err(Refusal::Params)?;
            let new = edit::insert_at(&source, &piece, take.tick, &text).map_err(Refusal::Params)?;
            Some(self.cinematic_source_edit(&piece.name, new)?)
        };
        self.cinematic_read_piece();
        Ok(Landing { samples: samples.len(), slot, cue, stopped })
    }

    /// Recording `recording` on the track of `actor` in the shown package
    /// cinematic, from `tick`. Another take of one that is there already
    /// makes its bar as long as the take.
    fn cinematic_cast_take(&mut self, actor: &str, recording: &str, tick: u32, ticks: usize) -> Result<Option<Landed>, Refusal> {
        let len = u32::try_from(ticks).unwrap_or(u32::MAX).max(1);
        let doc = self.cinematics.shown_authored().and_then(|i| self.cinematics.authored.docs.get(i));
        let line = doc.map(|d| d.to_timeline()).ok_or_else(|| Refusal::Refused("no cutscene is shown".into()))?;
        let is = |c: &Clip| matches!(&c.what, What::Body(Body::Recording { recording: r }) if r.eq_ignore_ascii_case(recording));
        let tracks = line.main.tracks.iter().filter(|t| line.main.actor_of(t.id).is_some_and(|a| a.eq_ignore_ascii_case(actor)));
        if let Some(there) = tracks.flat_map(|t| &t.clips).find(|c| is(c)) {
            let end = Change::Trim { clip: there.id, edge: Edge::End, to: there.at.saturating_add(len), ripple: Ripple::Off };
            self.cinematic_line(None, &[end])?;
            return Ok(None);
        }
        let made = self.cinematic_line(
            None,
            &[Change::AddClip {
                track: None,
                actor: Some(actor.to_owned()),
                name: None,
                at: tick,
                len,
                fade_in: Fade::default(),
                fade_out: Fade::default(),
                ripple: Ripple::Off,
                what: What::Body(Body::Recording { recording: recording.to_owned() }),
            }],
        )?;
        self.cinematic_pick_made(&made);
        Ok(Some(Landed::Document))
    }
}

#[cfg(test)]
#[path = "take_tests.rs"]
mod tests;
