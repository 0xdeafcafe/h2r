//! A change to the timeline as plain data: what a screen, a drag, an agent
//! and a file of edits all say the same way ([`Timeline::apply`]).
//!
//! Every time is a tick of the cinematic. A key's own content time is
//! worked out from the clip it is on.

use key_curves::{Curve, Ease, Keyed, Value};
use serde::{Deserialize, Serialize};

use crate::edit::{Edge, Edit, Ripple};
use crate::timeline::{Actor, Clip, Fade, Kind, MAIN, Prop, PropMut, Range, Timeline, Vec3, What};

/// One change to the main sequence or to who is in the cinematic.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum Change {
    /// A track at the foot, or at the foot of the folder `within`.
    AddTrack {
        kind: Kind,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        within: Option<u64>,
        #[serde(default)]
        actor: Option<String>,
    },
    SetTrack {
        track: u64,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        mute: Option<bool>,
        #[serde(default)]
        solo: Option<bool>,
        #[serde(default)]
        lock: Option<bool>,
    },
    MoveTrack {
        track: u64,
        #[serde(default)]
        within: Option<u64>,
        #[serde(default)]
        above: Option<u64>,
    },
    RemoveTrack {
        track: u64,
    },
    /// Somebody new, with a folder for their tracks and one for their body.
    AddActor {
        actor: Actor,
    },
    /// Somebody of the cast as `to`. A new name goes to every track, line
    /// and look that has the old one.
    SetActor {
        actor: String,
        to: Actor,
    },
    /// Somebody out of the cast, with their tracks.
    RemoveActor {
        actor: String,
    },
    /// A clip on `track`. Without one, on the first unlocked track of its
    /// kind (`actor`'s, for what an actor does), or a new one.
    AddClip {
        #[serde(default)]
        track: Option<u64>,
        #[serde(default)]
        actor: Option<String>,
        #[serde(default)]
        name: Option<String>,
        at: u32,
        len: u32,
        #[serde(default)]
        fade_in: Fade,
        #[serde(default)]
        fade_out: Fade,
        /// What is there or later on the track makes room.
        #[serde(default)]
        ripple: Ripple,
        what: What,
    },
    SetClip {
        clip: u64,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        mute: Option<bool>,
        #[serde(default)]
        fade_in: Option<Fade>,
        #[serde(default)]
        fade_out: Option<Fade>,
        /// Of the same kind as the clip.
        #[serde(default)]
        what: Option<What>,
    },
    RemoveClips {
        clips: Vec<u64>,
        #[serde(default)]
        ripple: Ripple,
    },
    MoveClips {
        clips: Vec<u64>,
        by: i64,
        /// Another track of the same kind.
        #[serde(default)]
        to: Option<u64>,
        #[serde(default)]
        ripple: Ripple,
    },
    /// One end of a clip.
    Trim {
        clip: u64,
        edge: Edge,
        to: u32,
        #[serde(default)]
        ripple: Ripple,
    },
    /// The line between two clips that meet: one gets longer and the other
    /// shorter.
    Roll {
        left: u64,
        right: u64,
        to: u32,
    },
    Split {
        clip: u64,
        at: u32,
    },
    /// Copies after the last of them, with what is later on their tracks
    /// moved along.
    Duplicate {
        clips: Vec<u64>,
    },
    /// 0.5 is half speed. The clip lasts as long as the same content takes.
    Speed {
        clip: u64,
        speed: f64,
        #[serde(default)]
        ripple: Ripple,
    },
    /// The value of `prop` ([`What::props`]) at a tick: a key when it has
    /// keys, or `key` asks for one, and the whole value when not.
    SetProp {
        clip: u64,
        prop: String,
        at: u32,
        /// One number, or three for a place, a turn or a colour.
        value: Vec<f64>,
        #[serde(default)]
        key: bool,
        /// How it gets to the next key.
        #[serde(default)]
        ease: Option<Ease>,
    },
    /// The key nearest `from`, to `to`, short of the keys either side.
    MoveKey {
        clip: u64,
        prop: String,
        from: u32,
        to: u32,
        #[serde(default)]
        value: Option<Vec<f64>>,
    },
    /// The key nearest `at`. After its last key it has one value.
    RemoveKey {
        clip: u64,
        prop: String,
        at: u32,
    },
    /// How long it all is. Without `ticks`, up to the end of the last clip.
    Length {
        #[serde(default)]
        ticks: Option<u32>,
    },
    /// A marker, or a label up to `to`.
    AddMark {
        from: u32,
        #[serde(default)]
        to: Option<u32>,
        text: String,
    },
    SetMark {
        mark: u64,
        #[serde(default)]
        from: Option<u32>,
        #[serde(default)]
        to: Option<u32>,
        #[serde(default)]
        text: Option<String>,
    },
    RemoveMark {
        mark: u64,
    },
    /// The part play goes round. Without one, all of it.
    Work {
        #[serde(default)]
        range: Option<Range>,
    },
}

impl Timeline {
    /// Makes `changes` in order, and returns the ids of what they made. One
    /// that can't be made leaves the timeline as it was before any.
    pub fn apply(&mut self, changes: &[Change]) -> Result<Vec<u64>, String> {
        let mut line = self.clone();
        let mut made = Vec::new();
        for change in changes {
            line.one(change, &mut made)?;
        }
        *self = line;
        Ok(made)
    }

    fn one(&mut self, change: &Change, made: &mut Vec<u64>) -> Result<(), String> {
        match change {
            Change::AddTrack {
                kind,
                name,
                within,
                actor,
            } => {
                if let Some(actor) = actor {
                    self.cast_index(actor)?;
                }
                let name = name.as_deref().unwrap_or(kind.name());
                let id = self.edit(MAIN)?.add_track(name, *kind, *within)?;
                self.main.track_mut(id)?.actor.clone_from(actor);
                made.push(id);
            }
            Change::SetTrack {
                track,
                name,
                mute,
                solo,
                lock,
            } => {
                let unlocks = *lock == Some(false);
                if name.is_some() && self.main.is_locked(*track) && !unlocks {
                    return Err(format!(
                        "track {:?} is locked",
                        self.main.track(*track)?.name
                    ));
                }
                let t = self.main.track_mut(*track)?;
                if let Some(name) = name {
                    t.name.clone_from(name);
                }
                t.mute = mute.unwrap_or(t.mute);
                t.solo = solo.unwrap_or(t.solo);
                t.lock = lock.unwrap_or(t.lock);
            }
            Change::MoveTrack {
                track,
                within,
                above,
            } => self.edit(MAIN)?.move_track(*track, *within, *above)?,
            Change::RemoveTrack { track } => {
                self.edit(MAIN)?.remove_track(*track)?;
            }
            Change::AddActor { actor } => {
                if self.actor(&actor.name).is_some() {
                    return Err(format!("{:?} is in the cast already", actor.name));
                }
                self.cast.push(actor.clone());
                self.track_for(Kind::Body, Some(&actor.name), made)?;
            }
            Change::SetActor { actor, to } => {
                let i = self.cast_index(actor)?;
                if to.name != *actor && self.actor(&to.name).is_some() {
                    return Err(format!("{:?} is in the cast already", to.name));
                }
                self.cast[i] = to.clone();
                if to.name != *actor {
                    self.rename_actor(actor, &to.name);
                }
            }
            Change::RemoveActor { actor } => self.remove_actor(actor)?,
            Change::AddClip {
                track,
                actor,
                name,
                at,
                len,
                fade_in,
                fade_out,
                ripple,
                what,
            } => {
                let track = match track {
                    Some(track) => *track,
                    None => self.track_for(what.kind(), actor.as_deref(), made)?,
                };
                let name = name.as_deref().unwrap_or(what.kind().name());
                let mut e = self.edit(MAIN)?;
                e.make_room(track, *at, *len, *ripple)?;
                let id = e.insert(track, name, *at, *len, what.clone())?;
                e.change(id, |c| {
                    (c.fade_in, c.fade_out) = (*fade_in, *fade_out);
                    Ok(())
                })?;
                made.push(id);
            }
            Change::SetClip {
                clip,
                name,
                mute,
                fade_in,
                fade_out,
                what,
            } => self.edit(MAIN)?.change(*clip, |c| {
                if let Some(what) = what {
                    if what.kind() != c.what.kind() {
                        return Err(format!(
                            "clip {:?} is {}, not {}",
                            c.name,
                            c.what.kind().name(),
                            what.kind().name()
                        ));
                    }
                    c.what = what.clone();
                }
                if let Some(name) = name {
                    c.name.clone_from(name);
                }
                c.mute = mute.unwrap_or(c.mute);
                c.fade_in = fade_in.unwrap_or(c.fade_in);
                c.fade_out = fade_out.unwrap_or(c.fade_out);
                Ok(())
            })?,
            Change::RemoveClips { clips, ripple } => {
                self.edit(MAIN)?.remove(clips, *ripple)?;
            }
            Change::MoveClips {
                clips,
                by,
                to,
                ripple,
            } => {
                self.edit(MAIN)?.move_clips(clips, *by, *to, *ripple)?;
            }
            Change::Trim {
                clip,
                edge,
                to,
                ripple,
            } => self.edit(MAIN)?.trim(*clip, *edge, *to, *ripple)?,
            Change::Roll { left, right, to } => {
                let (l, r) = (self.main.clip(*left)?, self.main.clip(*right)?);
                if self.main.track_of(*left)?.id != self.main.track_of(*right)?.id
                    || l.end() != r.at
                {
                    return Err(format!("{:?} and {:?} don't meet", l.name, r.name));
                }
                // Each keeps a tick.
                let to = (*to).clamp(l.at + 1, r.end() - 1);
                let mut e = self.edit(MAIN)?;
                e.trim(*left, Edge::End, to, Ripple::Off)?;
                e.trim(*right, Edge::Start, to, Ripple::Off)?;
            }
            Change::Split { clip, at } => made.push(self.edit(MAIN)?.split(*clip, *at)?),
            Change::Duplicate { clips } => made.extend(self.edit(MAIN)?.duplicate(clips)?),
            Change::Speed {
                clip,
                speed,
                ripple,
            } => self.edit(MAIN)?.set_speed(*clip, *speed, *ripple)?,
            Change::SetProp {
                clip,
                prop,
                at,
                value,
                key,
                ease,
            } => {
                self.own_lens(*clip, prop, value)?;
                self.on_prop(*clip, prop, |c, p| {
                    let t = c.content(f64::from(*at));
                    match p {
                        PropMut::Number(v) => set(v, t, value, *key, *ease),
                        PropMut::Three(v) => set(v, t, value, *key, *ease),
                    }
                })?;
            }
            Change::MoveKey {
                clip,
                prop,
                from,
                to,
                value,
            } => self.on_prop(*clip, prop, |c, p| {
                let (from, to) = (c.content(f64::from(*from)), c.content(f64::from(*to)));
                match p {
                    PropMut::Number(v) => move_key(v, from, to, value.as_deref(), c.speed),
                    PropMut::Three(v) => move_key(v, from, to, value.as_deref(), c.speed),
                }
            })?,
            Change::RemoveKey { clip, prop, at } => self.on_prop(*clip, prop, |c, p| {
                let t = c.content(f64::from(*at));
                match p {
                    PropMut::Number(v) => remove_key(v, t, c.speed),
                    PropMut::Three(v) => remove_key(v, t, c.speed),
                }
            })?,
            Change::Length { ticks } => {
                if *ticks == Some(0) {
                    return Err("it would last no time".into());
                }
                self.main.length = *ticks;
            }
            Change::AddMark { from, to, text } => {
                let to = to.unwrap_or(*from);
                made.push(self.edit(MAIN)?.add_mark(*from, to, text));
            }
            Change::SetMark {
                mark,
                from,
                to,
                text,
            } => {
                let m = self.main.marks.iter_mut().find(|m| m.id == *mark);
                let m = m.ok_or_else(|| format!("no mark {mark}"))?;
                let long = m.to - m.from;
                let start = from.unwrap_or(m.from);
                let end = to.unwrap_or(start.saturating_add(long));
                (m.from, m.to) = (start.min(end), start.max(end));
                if let Some(text) = text {
                    m.text.clone_from(text);
                }
                self.main.marks.sort_by_key(|m| (m.from, m.id));
            }
            Change::RemoveMark { mark } => {
                self.edit(MAIN)?.remove_mark(*mark)?;
            }
            Change::Work { range } => self.main.work = *range,
        }
        Ok(())
    }

    fn cast_index(&self, actor: &str) -> Result<usize, String> {
        let i = self.cast.iter().position(|a| a.name == actor);
        i.ok_or_else(|| format!("{actor:?} is not in the cast"))
    }

    /// The first unlocked track of a kind, `actor`'s for what an actor does,
    /// or a new one. What is made is added to `made`.
    fn track_for(
        &mut self,
        kind: Kind,
        actor: Option<&str>,
        made: &mut Vec<u64>,
    ) -> Result<u64, String> {
        let whose = actor.filter(|_| kind.acts() || kind == Kind::Dialogue);
        if kind.acts() && whose.is_none() {
            return Err(format!("a {} clip needs an actor", kind.name()));
        }
        if let Some(actor) = whose {
            self.cast_index(actor)?;
        }
        let s = &self.main;
        let mut fits = s
            .tracks
            .iter()
            .filter(|t| t.kind == kind && !s.is_locked(t.id) && s.actor_of(t.id) == whose);
        if let Some(t) = fits.next() {
            return Ok(t.id);
        }
        let Some(actor) = whose else {
            let id = self.edit(MAIN)?.add_track(kind.name(), kind, None)?;
            made.push(id);
            return Ok(id);
        };
        let mut folders = s.tracks.iter().filter(|t| {
            t.kind == Kind::Folder && t.actor.as_deref() == Some(actor) && !s.is_locked(t.id)
        });
        let folder = match folders.next() {
            Some(t) => t.id,
            None => {
                let id = self.edit(MAIN)?.add_track(actor, Kind::Folder, None)?;
                self.main.track_mut(id)?.actor = Some(actor.to_owned());
                made.push(id);
                id
            }
        };
        let id = self
            .edit(MAIN)?
            .add_track(kind.name(), kind, Some(folder))?;
        made.push(id);
        Ok(id)
    }

    /// Every name of an actor in what the timeline holds.
    fn actor_names(&mut self, mut f: impl FnMut(&mut String)) {
        use crate::timeline::{Look, Spot, Stand};
        let sequences = std::iter::once(&mut self.main).chain(self.sequences.values_mut());
        for t in sequences.flat_map(|s| &mut s.tracks) {
            if let Some(actor) = &mut t.actor {
                f(actor);
            }
            for clip in &mut t.clips {
                let takes = clip.takes.iter_mut().map(|t| &mut t.what);
                for what in std::iter::once(&mut clip.what).chain(takes) {
                    match what {
                        What::Camera(c) => {
                            if let Some(Look::Actor { actor, .. }) = &mut c.look {
                                f(actor);
                            }
                            if let Stand::With { actor, .. } = &mut c.stand {
                                f(actor);
                            }
                        }
                        What::Dialogue(l) => {
                            if let Some(speaker) = &mut l.speaker {
                                f(speaker);
                            }
                        }
                        What::Light(l) => {
                            if let Spot::Actor { actor, .. } = &mut l.spot {
                                f(actor);
                            }
                        }
                        What::Effect(e) => {
                            if let Spot::Actor { actor, .. } = &mut e.spot {
                                f(actor);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    fn rename_actor(&mut self, from: &str, to: &str) {
        for t in self.main.tracks.iter_mut() {
            if t.kind == Kind::Folder && t.actor.as_deref() == Some(from) && t.name == from {
                to.clone_into(&mut t.name);
            }
        }
        self.actor_names(|name| {
            if *name == from {
                to.clone_into(name);
            }
        });
    }

    fn remove_actor(&mut self, actor: &str) -> Result<(), String> {
        let i = self.cast_index(actor)?;
        // Their folders go with what is in them, so look again each time.
        while let Some(track) = self
            .main
            .tracks
            .iter()
            .find(|t| t.actor.as_deref() == Some(actor))
            .map(|t| t.id)
        {
            self.edit(MAIN)?.remove_track(track)?;
        }
        let mut named = 0;
        self.actor_names(|name| named += usize::from(*name == actor));
        if named > 0 {
            return Err(format!(
                "{named} clips still name {actor:?}: change what they look at or who speaks first"
            ));
        }
        self.cast.remove(i);
        Ok(())
    }

    /// A shot has the game's own lens until one is set: the first that is set
    /// gives it one of its own.
    fn own_lens(&mut self, clip: u64, prop: &str, value: &[f64]) -> Result<(), String> {
        let (true, [degrees]) = (prop == "fov", value) else {
            return Ok(());
        };
        self.edit(MAIN)?.change(clip, |c| {
            if let What::Camera(camera) = &mut c.what {
                camera.fov.get_or_insert(Keyed::Fixed(*degrees));
            }
            Ok(())
        })
    }

    /// Runs `f` on a clip's property. `f` gets the clip as it was.
    fn on_prop(
        &mut self,
        clip: u64,
        prop: &str,
        f: impl FnOnce(&Clip, PropMut<'_>) -> Result<(), String>,
    ) -> Result<(), String> {
        self.edit(MAIN)?.change(clip, |c| {
            let was = c.clone();
            let names: Vec<_> = was.what.props().into_iter().map(|(n, _)| n).collect();
            let mut props = c.what.props_mut().into_iter();
            let Some((_, p)) = props.find(|(name, _)| *name == prop) else {
                return Err(format!(
                    "clip {:?} has no {prop:?}, only {names:?}",
                    was.name
                ));
            };
            f(&was, p)
        })
    }
}

impl Edit<'_> {
    /// Opens a gap for a clip on one track, or on all.
    fn make_room(&mut self, track: u64, at: u32, len: u32, ripple: Ripple) -> Result<(), String> {
        if ripple == Ripple::Off {
            return Ok(());
        }
        self.open_at(track, at, len, ripple)
    }
}

/// The key nearest a content time, if it is less than a tick away.
fn nearest<V: Value>(curve: &Curve<V>, t: f64, tick: f64) -> Option<usize> {
    let far = |i: &usize| (curve.keys()[*i].at - t).abs();
    let near = (0..curve.keys().len()).min_by(|a, b| far(a).total_cmp(&far(b)))?;
    (far(&near) < tick).then_some(near)
}

fn value_of<V: Value>(value: &[f64]) -> Result<V, String> {
    if value.len() != V::PARTS {
        return Err(format!("{} numbers, where it is {}", value.len(), V::PARTS));
    }
    Ok(V::from_parts(|i| value[i]))
}

fn set<V: Value>(
    v: &mut Keyed<V>,
    t: f64,
    value: &[f64],
    key: bool,
    ease: Option<Ease>,
) -> Result<(), String> {
    let value = value_of(value)?;
    if key {
        v.key(t).map_err(|e| e.to_string())?;
    }
    v.set(t, value).map_err(|e| e.to_string())?;
    if let (Some(ease), Some(curve)) = (ease, v.curve_mut())
        && let Some(i) = curve.key_at(t)
    {
        curve.set_ease(i, ease);
    }
    Ok(())
}

fn move_key<V: Value>(
    v: &mut Keyed<V>,
    from: f64,
    to: f64,
    value: Option<&[f64]>,
    speed: f64,
) -> Result<(), String> {
    let curve = v.curve_mut().ok_or("it has no keys")?;
    let i = nearest(curve, from, speed).ok_or("there is no key there")?;
    if let Some(value) = value {
        curve
            .set_value(i, value_of(value)?)
            .map_err(|e| e.to_string())?;
    }
    curve.shift(&[i], to - curve.keys()[i].at, speed);
    Ok(())
}

fn remove_key<V: Value>(v: &mut Keyed<V>, at: f64, speed: f64) -> Result<(), String> {
    let curve = v.curve().ok_or("it has no keys")?;
    let i = nearest(curve, at, speed).ok_or("there is no key there")?;
    let at = curve.keys()[i].at;
    v.unkey(at);
    Ok(())
}

impl Prop<'_> {
    /// What it is at a content time, in one number or three.
    pub fn value(&self, t: f64) -> Vec<f64> {
        match self {
            Prop::Number(v) => vec![v.at(t)],
            Prop::Three(v) => {
                let three: Vec3 = v.at(t);
                three.to_vec()
            }
        }
    }

    pub fn is_keyed(&self) -> bool {
        match self {
            Prop::Number(v) => v.is_keyed(),
            Prop::Three(v) => v.is_keyed(),
        }
    }
}
