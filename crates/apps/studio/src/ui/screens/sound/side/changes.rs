//! What was done to a sound since it was read, each with a tick that takes
//! it off and puts it back (docs/apps/studio/design/sound.md, "Changes to
//! this take").

use std::collections::BTreeMap;

use sound_edit::Project;
use sound_edit::envelope::{Fade, SILENT_DB};
use sound_edit::fx::Effect;

use super::super::{ask, chain, says_db};
use super::{Side, check};
use crate::app::mixes::{ClipSet, Edit, EffectOp, Whose};
use crate::ui::kit::tips::Tip;
use crate::ui::shell::Cx;

/// A setting of a clip that is a number, so one taken off is remembered to
/// be put back. An effect has a switch of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum What {
    In,
    Out,
    Volume,
}

/// What a setting was when it was taken off.
#[derive(Clone, Debug, PartialEq)]
enum Was {
    Fade(Fade),
    Volume(f64),
}

/// The settings that were taken off, by the sound, the clip and what it is.
#[derive(Default)]
pub(super) struct Undone(BTreeMap<(u64, u64, What), Was>);

/// One change, as its row says it.
#[derive(Debug, PartialEq)]
struct Change {
    id: String,
    name: &'static str,
    note: String,
    on: bool,
    /// What a press on its tick does.
    flip: Edit,
    /// What it is remembered by, for one that has no switch.
    kept: Option<((u64, u64, What), Was)>,
}

/// An effect in a word or two.
fn effect_words(effect: &Effect) -> (&'static str, String) {
    match effect {
        Effect::NormaliseLoudness { lufs, .. } => ("Even out", format!("to {lufs:.0} LUFS")),
        Effect::NormalisePeak { dbfs } => ("Even out", format!("loudest at {dbfs:.1} dB")),
        Effect::Pitch { semitones } => ("Pitch", format!("{semitones:+.1} semitones")),
        _ => ("Effect", chain::words(effect).0.to_owned()),
    }
}

impl Undone {
    /// The changes of sound `mix`, those that are off among them.
    fn of(&self, mix: u64, p: &Project) -> Vec<Change> {
        let mut out = Vec::new();
        let secs = |frames: u64| format!("{:.2} s", frames as f64 / f64::from(p.rate.max(1)));
        for clip in p.tracks.iter().flat_map(|t| &t.clips) {
            let set = |set: ClipSet| Edit::Clips { clips: vec![clip.id], set };
            for (what, name, fade, side) in [(What::In, "Fade in", clip.fade_in, "first"), (What::Out, "Fade out", clip.fade_out, "last")] {
                let key = (mix, clip.id, what);
                let to = |fade: Fade| set(if what == What::In { ClipSet { fade_in: Some(fade), ..ClipSet::default() } } else { ClipSet { fade_out: Some(fade), ..ClipSet::default() } });
                let was = match self.0.get(&key) { Some(Was::Fade(f)) => Some(*f), _ => None };
                let (shown, on) = if fade.len > 0 { (fade, true) } else if let Some(was) = was { (was, false) } else { continue };
                out.push(Change {
                    id: format!("sound-change-{name}-{}", clip.id),
                    name,
                    note: format!("{side} {}", secs(shown.len)),
                    on,
                    flip: to(if on { Fade { len: 0, ..fade } } else { shown }),
                    kept: on.then_some((key, Was::Fade(fade))),
                });
            }
            let key = (mix, clip.id, What::Volume);
            let was = match self.0.get(&key) { Some(Was::Volume(db)) => Some(*db), _ => None };
            let shown = if clip.gain_db != 0.0 { Some((clip.gain_db, true)) } else { was.map(|db| (db, false)) };
            if let Some((db, on)) = shown {
                out.push(Change {
                    id: format!("sound-change-Volume-{}", clip.id),
                    name: "Volume",
                    note: if db <= SILENT_DB { "silent".into() } else { says_db(db) },
                    on,
                    flip: set(ClipSet { gain_db: Some(if on { 0.0 } else { db }), ..ClipSet::default() }),
                    kept: on.then_some((key, Was::Volume(db))),
                });
            }
        }
        let clips = p.tracks.iter().flat_map(|t| &t.clips).map(|c| (Whose::Clip(c.id), &c.effects));
        let tracks = p.tracks.iter().map(|t| (Whose::Track(t.id), &t.effects));
        for (n, (whose, chain)) in clips.chain(tracks).chain([(Whose::Mix, &p.effects)]).enumerate() {
            for (index, slot) in chain.slots.iter().enumerate() {
                let (name, note) = effect_words(&slot.effect);
                out.push(Change {
                    id: format!("sound-change-effect-{n}-{index}"),
                    name,
                    note,
                    on: slot.on,
                    flip: Edit::Effect { on: whose, op: EffectOp::Set { index, effect: None, on: Some(!slot.on) } },
                    kept: None,
                });
            }
        }
        out
    }
}

impl Side {
    /// The changes of sound `id` that a tick takes off. Cuts and moves are
    /// on the tracks and in Undo.
    pub(super) fn changes(&mut self, cx: &mut Cx<'_, '_>, id: u64, project: &Project) {
        let ui = cx.ui;
        let all = self.undone.of(id, project);
        if all.is_empty() {
            return;
        }
        let count = all.iter().filter(|c| c.on).count().to_string();
        if !self.band(ui, "sound-changes", "Changes to this take", &count) {
            return;
        }
        for change in all {
            let mut on = change.on;
            let tip = Tip::new(change.name, "Untick it to hear the take without it. A tick puts it back");
            if check(ui, &change.id, tip, &change.note, &mut on) {
                if let Some((key, was)) = change.kept {
                    self.undone.0.insert(key, was);
                }
                ask(cx, id, change.flip);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{from_value, json};
    use sound_edit::project::{Clip, Track};

    #[test]
    fn a_change_that_is_taken_off_is_still_listed_and_comes_back_as_it_was() {
        let mut p = Project::new(22_050);
        let mut clip: Clip = from_value(json!({"id": 5, "name": "a", "source": "a", "at": 0, "from": 0, "len": 22_050})).unwrap();
        clip.fade_out.len = 11_025;
        clip.gain_db = -3.0;
        let id = clip.id;
        let mut track: Track = from_value(json!({"id": 1, "name": "a"})).unwrap();
        track.clips.push(clip);
        p.tracks.push(track);
        let mut undone = Undone::default();
        let all = undone.of(7, &p);
        assert_eq!(all.iter().map(|c| (c.name, c.note.as_str(), c.on)).collect::<Vec<_>>(), [("Fade out", "last 0.50 s", true), ("Volume", "-3.0 dB", true)]);
        let (key, was) = all[0].kept.clone().unwrap();
        let had = p.tracks[0].clips[0].fade_out;
        undone.0.insert(key, was);
        p.tracks[0].clips[0].fade_out.len = 0;
        let off = &undone.of(7, &p)[0];
        assert!(!off.on);
        let back = ClipSet { fade_out: Some(had), ..ClipSet::default() };
        assert_eq!(off.flip, Edit::Clips { clips: vec![id], set: back });
        assert!(undone.of(8, &p).iter().all(|c| c.on), "another sound has none of it");
    }
}
