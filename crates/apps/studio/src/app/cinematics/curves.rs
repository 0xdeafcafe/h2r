//! An actor's recording edited as keyframed curves (docs/apps/studio/
//! cinematics.md, "Recording curves").
//!
//! The stream stays the truth: [`App::cinematic_curves`] decodes it into
//! channels of keys ([`hs::recording_curves`]), and an edit to one
//! channel's keys is encoded back and written through the path a take
//! uses ([`App::recording_take`]), so each edit is one step of the
//! Recordings tool's undo. A drag is many [`App::cinematic_curve_draft`]
//! calls and one [`App::cinematic_curve_commit`]. The write is the
//! original stream patched where the edit changed the channel
//! ([`recording_curves::rewrite`]); every other event and the initial state
//! stay as they were.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};
use std::sync::Mutex;

use hs::recording::Game;
use hs::recording_curves::{self, Curves, Key};
use serde_json::{Value, json};

use super::Refusal;
use super::set_piece::Actor;
use crate::app::recordings::{self, TakeSlot};

/// Keys being dragged, not yet written.
#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub recording: String,
    pub channel: String,
    pub keys: Vec<Key>,
    /// The ticks the dragged keys are at in `keys`: the selection the
    /// write leaves (`None`: the old selection's ticks that still hold a
    /// key).
    pub picked: Option<BTreeSet<u32>>,
}

/// A written edit's selection, for its undo and redo: the ticks picked
/// before and after, and the recording undo stack's depth after the write,
/// which says whether the next undo is this edit's.
#[derive(Clone, Debug, PartialEq)]
pub struct SelStep {
    pub depth: usize,
    pub before: BTreeSet<u32>,
    pub after: BTreeSet<u32>,
}

/// A recording's channels decoded once: its name, a hash of the stream and
/// its control version, and what they read as.
type Decoded = (String, u64, Curves);

/// The curve editor's state. It belongs to one map and one scene: a map
/// or scene change drops it ([`crate::App::cinematic_curves_reset`]), and a
/// cue change drops the channel and keys.
#[derive(Default)]
pub struct CurveState {
    /// The map it was made on.
    pub map: Option<String>,
    /// Actors (lower case) whose recording bar is expanded to lanes.
    pub open: BTreeSet<String>,
    /// Which recording cue of an actor (lower case) the lanes show: its
    /// index in the actor's cues. Without one, the last the map holds.
    pub cue: BTreeMap<String, usize>,
    /// The channel the editor shows: its recording and its name.
    pub channel: Option<(String, String)>,
    /// The ticks of the selected keys of that channel.
    pub selected: BTreeSet<u32>,
    /// The keys of the channel as dragged so far.
    pub draft: Option<Draft>,
    /// Selections of the written edits, oldest first.
    pub sel_undo: Vec<SelStep>,
    /// Selections of the undone edits, the next redo last.
    pub sel_redo: Vec<SelStep>,
    /// The last recording read, so a frame that draws it does not decode
    /// and reduce it again.
    cache: Mutex<Option<Decoded>>,
}

fn from_recordings(r: recordings::Refusal) -> Refusal {
    match r {
        recordings::Refusal::Params(m) => Refusal::Params(m),
        recordings::Refusal::Refused(m) => Refusal::Refused(m),
    }
}

/// One `recording_play` cue of an actor: which recording, which cue (its
/// index in the actor's cues) and the scene tick it starts at. The
/// recording's own ticks are the clip's: scene tick = `start` + clip tick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CueRef {
    pub recording: String,
    pub cue: usize,
    pub start: u32,
}

impl CueRef {
    /// The scene tick of clip tick `local`.
    pub fn scene(&self, local: u32) -> u32 {
        self.start.saturating_add(local)
    }

    /// The clip tick of scene tick `scene`, held to `0..ticks` (a playhead
    /// before the cue is at its first tick, after it at its last).
    pub fn local(&self, scene: u32, ticks: u32) -> u32 {
        scene.saturating_sub(self.start).min(ticks.saturating_sub(1))
    }
}

/// Every `recording_play` cue of `actor` whose recording `has` says the
/// map holds, in script order.
pub fn recording_cues(actor: &Actor, has: &dyn Fn(&str) -> bool) -> Vec<CueRef> {
    actor
        .cues
        .iter()
        .enumerate()
        .filter(|(_, c)| c.call.starts_with("recording_play"))
        .filter_map(|(cue, c)| {
            let recording = c.source.clone().filter(|s| has(s))?;
            Some(CueRef { recording, cue, start: c.tick })
        })
        .collect()
}

/// The cue `actor`'s lanes show: cue `chosen` when it is one the map
/// holds, else the last that is.
pub fn recording_cue(actor: &Actor, chosen: Option<usize>, has: &dyn Fn(&str) -> bool) -> Option<CueRef> {
    let all = recording_cues(actor, has);
    chosen
        .and_then(|c| all.iter().find(|r| r.cue == c).cloned())
        .or_else(|| all.last().cloned())
}

/// The recording `actor` plays: the last `recording_play` cue whose
/// recording `has` says the map holds.
pub fn recording_of(actor: &Actor, has: &dyn Fn(&str) -> bool) -> Option<String> {
    recording_cue(actor, None, has).map(|c| c.recording)
}

/// A channel as the API shows it.
pub fn channel_json(c: &recording_curves::Channel) -> Value {
    let kind = match recording_curves::kind(&c.name) {
        Some(recording_curves::Kind::Flag) => "flag",
        Some(recording_curves::Kind::Slot) => "slot",
        _ => "curve",
    };
    json!({"name": c.name, "label": recording_curves::label(&c.name), "kind": kind, "keys": c.keys})
}

/// A recording's channels as the API shows them.
pub fn curves_json(name: &str, c: &Curves) -> Value {
    json!({
        "name": name,
        "ticks": c.ticks,
        "channels": c.channels.iter().map(channel_json).collect::<Vec<_>>(),
    })
}

#[cfg_attr(test, heard_macro::heard)]
impl crate::app::App {
    /// Recording `name`'s channels, decoded from its stream as the map
    /// has it, with its unit control version.
    pub fn cinematic_curves(&self, name: &str) -> Result<(Curves, u8), Refusal> {
        let rows = self.recordings_loaded().map_err(Refusal::Refused)?;
        let row = rows
            .iter()
            .find(|r| r.recorded.name.eq_ignore_ascii_case(name))
            .ok_or_else(|| Refusal::Params(format!("the map has no recording {name:?}")))?;
        if let Err(why) = &row.decoded {
            return Err(Refusal::Refused(format!("recording {name}: {why}")));
        }
        let version = match row.recorded.control_version {
            v @ 1..=4 => v,
            _ => 1,
        };
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (version, &row.recorded.stream).hash(&mut h);
        let stamp = h.finish();
        let cache = &self.cinematics.curves.cache;
        if let Some((n, st, c)) = cache.lock().ok().as_deref().and_then(Option::as_ref) {
            if *st == stamp && n.eq_ignore_ascii_case(name) {
                return Ok((c.clone(), version));
            }
        }
        // Past the most ticks a recording's curves are read for, this is
        // the refusal, before any per-tick work.
        let curves = Curves::decode(Game::Halo2, version, &row.recorded.stream)
            .map_err(|why| Refusal::Refused(format!("recording {name}: {why}")))?;
        if let Ok(mut g) = cache.lock() {
            *g = Some((name.to_owned(), stamp, curves.clone()));
        }
        Ok((curves, version))
    }

    /// The cue of `actor` of the shown cutscene whose recording the lanes
    /// show: the one picked, else the last the map holds.
    pub fn cinematic_actor_cue(&self, actor: &Actor) -> Option<CueRef> {
        let rows = self.recordings_loaded().ok()?;
        let chosen = self.cinematics.curves.cue.get(&actor.name.to_ascii_lowercase()).copied();
        recording_cue(actor, chosen, &|n| rows.iter().any(|r| r.recorded.name.eq_ignore_ascii_case(n)))
    }

    /// Every recording cue of `actor` the map holds.
    pub fn cinematic_actor_cues(&self, actor: &Actor) -> Vec<CueRef> {
        let Ok(rows) = self.recordings_loaded() else { return Vec::new() };
        recording_cues(actor, &|n| rows.iter().any(|r| r.recorded.name.eq_ignore_ascii_case(n)))
    }

    /// The recording `actor` of the shown cutscene plays, if the map has it.
    pub fn cinematic_actor_recording(&self, actor: &Actor) -> Option<String> {
        self.cinematic_actor_cue(actor).map(|c| c.recording)
    }

    /// Whether the map holds recording `name` and its stream reads.
    pub fn cinematic_recording_readable(&self, name: &str) -> bool {
        self.recordings_loaded()
            .is_ok_and(|rows| rows.iter().any(|r| r.recorded.name.eq_ignore_ascii_case(name) && r.decoded.is_ok()))
    }

    /// Drop the curve editor's lanes, channel, keys, drag and cue picks:
    /// a new map or scene is not what they were about.
    pub fn cinematic_curves_reset(&mut self) {
        self.cinematics.curves = CurveState { map: self.loaded_map().map(str::to_owned), ..CurveState::default() };
    }

    /// Show cue `cue` of `actor`'s recordings in its lanes. The channel and
    /// its keys were for the other cue.
    pub fn cinematic_curve_cue(&mut self, actor: &str, cue: usize) {
        let key = actor.to_ascii_lowercase();
        let c = &mut self.cinematics.curves;
        if c.cue.insert(key, cue) != Some(cue) {
            c.channel = None;
            c.selected.clear();
            c.draft = None;
        }
    }

    /// Keep the picked keys only where the channel still has them: a
    /// re-read after an edit, an undo or another writer may have moved
    /// them, and a pick must name keys that exist.
    pub fn cinematic_curves_prune(&mut self) {
        let Some((recording, channel)) = self.cinematics.curves.channel.clone() else { return };
        let ticks: Option<BTreeSet<u32>> = self
            .cinematic_curves(&recording)
            .ok()
            .and_then(|(c, _)| c.channel(&channel).map(|c| c.keys.iter().map(|k| k.tick).collect()));
        let state = &mut self.cinematics.curves;
        match ticks {
            Some(have) => state.selected.retain(|t| have.contains(t)),
            None => {
                state.channel = None;
                state.selected.clear();
                state.draft = None;
            }
        }
    }

    /// Replace `channel`'s keys in recording `name` and write the stream
    /// back, as one undo step of the Recordings tool. The selection is the
    /// old one's ticks that still hold a key.
    pub fn cinematic_recording_set(
        &mut self,
        name: &str,
        channel: &str,
        keys: Vec<Key>,
    ) -> Result<TakeSlot, Refusal> {
        self.cinematic_recording_write(name, channel, keys, None)
    }

    /// [`Self::cinematic_recording_set`] leaving `picked` selected (when
    /// the edit is of the channel the editor shows). The write and the
    /// selection are one step: undo and redo bring the selection back with
    /// it.
    fn cinematic_recording_write(
        &mut self,
        name: &str,
        channel: &str,
        keys: Vec<Key>,
        picked: Option<BTreeSet<u32>>,
    ) -> Result<TakeSlot, Refusal> {
        self.sync_scripts();
        // Reads the stream first: a stream that does not read is refused.
        self.cinematic_curves(name)?;
        let (exact, original) = self
            .recordings_loaded()
            .ok()
            .and_then(|rows| {
                rows.iter()
                    .find(|r| r.recorded.name.eq_ignore_ascii_case(name))
                    .map(|r| (r.recorded.name.clone(), r.recorded.stream.clone()))
            })
            .ok_or_else(|| Refusal::Params(format!("the map has no recording {name:?}")))?;
        let ticks: BTreeSet<u32> = keys.iter().map(|k| k.tick).collect();
        let shown = self
            .cinematics
            .curves
            .channel
            .as_ref()
            .is_some_and(|(r, c)| r.eq_ignore_ascii_case(name) && c == channel);
        let slot = self
            .recording_take(&exact, |version| {
                recording_curves::rewrite(Game::Halo2, version, &original, channel, keys)
            })
            .map_err(from_recordings)?;
        self.cinematic_record(super::history::Kind::Curve);
        let depth = self.recording_undo_depth();
        let c = &mut self.cinematics.curves;
        if c.draft.as_ref().is_some_and(|d| d.recording.eq_ignore_ascii_case(name) && d.channel == channel) {
            c.draft = None;
        }
        if shown {
            let before = std::mem::take(&mut c.selected);
            let after: BTreeSet<u32> = match picked {
                Some(p) => p.into_iter().filter(|t| ticks.contains(t)).collect(),
                None => before.iter().copied().filter(|t| ticks.contains(t)).collect(),
            };
            c.selected = after.clone();
            c.sel_undo.retain(|s| s.depth < depth);
            c.sel_undo.push(SelStep { depth, before, after });
            c.sel_redo.clear();
        }
        Ok(slot)
    }

    /// Show `channel` of `recording` in the editor (`None` closes it).
    pub fn cinematic_curve_select(&mut self, channel: Option<(String, String)>) {
        let c = &mut self.cinematics.curves;
        if c.channel != channel {
            c.selected.clear();
            c.draft = None;
        }
        c.channel = channel;
    }

    /// One step of a drag: the channel's keys as they are now. Nothing is
    /// written until [`Self::cinematic_curve_commit`].
    pub fn cinematic_curve_draft(&mut self, recording: &str, channel: &str, keys: Vec<Key>) -> Result<(), Refusal> {
        self.cinematic_curve_drag(recording, channel, keys, None)
    }

    /// [`Self::cinematic_curve_draft`] with the ticks the dragged keys are
    /// at, which the commit leaves selected.
    pub fn cinematic_curve_drag(
        &mut self,
        recording: &str,
        channel: &str,
        keys: Vec<Key>,
        picked: Option<BTreeSet<u32>>,
    ) -> Result<(), Refusal> {
        self.sync_scripts();
        let (curves, _) = self.cinematic_curves(recording)?;
        if recording_curves::kind(channel).is_none() {
            return Err(Refusal::Params(format!("{channel:?} is not a recording channel")));
        }
        if let Some(k) = keys.iter().find(|k| k.tick >= curves.ticks.max(1)) {
            return Err(Refusal::Params(format!("a key at tick {} is past the recording's {} ticks", k.tick, curves.ticks)));
        }
        self.cinematics.curves.draft =
            Some(Draft { recording: recording.to_owned(), channel: channel.to_owned(), keys, picked });
        Ok(())
    }

    /// Close a drag: write the draft as one undo step. No draft is no
    /// change.
    pub fn cinematic_curve_commit(&mut self) -> Result<(), Refusal> {
        let Some(d) = self.cinematics.curves.draft.take() else {
            return Ok(());
        };
        self.cinematic_recording_write(&d.recording, &d.channel, d.keys, d.picked).map(|_| ())
    }

    /// Drop the draft: a gesture that ended where it began writes nothing,
    /// and no later action finishes it.
    pub fn cinematic_curve_cancel(&mut self) {
        self.cinematics.curves.draft = None;
    }

    /// Undo (or redo) the last recording edit, with the selection it left
    /// (or had); `false` when there is none. A selection record that is not
    /// this edit's (another tool wrote in between) is dropped with the
    /// selection.
    pub fn cinematic_curve_step(&mut self, redo: bool) -> Result<bool, Refusal> {
        self.cinematics.curves.draft = None;
        let depth = self.recording_undo_depth();
        let done = self.recording_step(redo).map_err(from_recordings)?;
        if !done {
            return Ok(false);
        }
        self.cinematics.history.stepped(super::history::Kind::Curve, redo);
        let c = &mut self.cinematics.curves;
        let (from, to) = if redo { (&mut c.sel_redo, &mut c.sel_undo) } else { (&mut c.sel_undo, &mut c.sel_redo) };
        let own = from.last().is_some_and(|s| if redo { s.depth == depth + 1 } else { s.depth == depth });
        match from.pop().filter(|_| own) {
            Some(step) => {
                let picked = if redo { step.after.clone() } else { step.before.clone() };
                to.push(step);
                c.selected = picked;
            }
            None => {
                c.sel_undo.clear();
                c.sel_redo.clear();
                c.selected.clear();
            }
        }
        Ok(true)
    }
}

#[cfg(test)]
#[path = "curves_tests.rs"]
mod tests;
