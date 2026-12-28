//! What can be done to an open sound, each one step of undo.
use serde::Deserialize;
use sound_edit::Target;
use sound_edit::envelope::{Envelope, Fade, Point, Shape};
use sound_edit::fx::{Chain, Effect};
use sound_edit::project::{Change, Edge, Loop, On, Project, Ripple, Selection};

use super::editing::Editing;
use super::{Copied, Mix};

/// Frames a fade across takes when no stretch says, ms.
const ACROSS_MS: u64 = 20;

/// A change. An `on` of `None` is what is picked ([`Mix::on`]).
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    Cut(Option<On>),
    /// Changes nothing but the clipboard.
    Copy(Option<On>),
    /// At the playhead and on the picked track by default, or over the
    /// stretch.
    Paste { at: Option<u64>, track: Option<u64>, ripple: Ripple },
    /// A copy straight after itself.
    Double(Option<On>),
    /// Takes it out: [`Ripple::Off`] leaves silence.
    Remove { on: Option<On>, ripple: Ripple },
    /// Takes out everything else on those tracks.
    Keep(Option<Selection>),
    Change { on: Option<On>, change: Change },
    Across { on: Option<On>, frames: Option<u64>, shape: Shape },
    /// Cuts the picked clips at `at`, or every clip there.
    Split { clips: Option<Vec<u64>>, at: Option<u64> },
    Move { clips: Vec<u64>, by: i64, rows: i64, ripple: Ripple },
    Trim { clip: u64, edge: Edge, to: u64, ripple: Ripple },
    Clips { clips: Vec<u64>, set: ClipSet },
    /// This one of several takes is heard, and those it lies over are not.
    UseTake(u64),
    AddTrack { name: Option<String> },
    RemoveTrack(u64),
    MoveTrack { track: u64, to: usize },
    Track { track: u64, set: TrackSet },
    /// The finished sound's own volume, dB.
    Volume(f64),
    Effect { on: Whose, op: EffectOp },
    /// What is done to volume lines, all of it one step.
    Line(Vec<(Whose, LineOp)>),
    /// The part that repeats.
    Repeat(Option<Loop>),
    /// How long the end of that part turns into its start, ms.
    Seam(f64),
    Target(Option<Target>),
    Editing(Editing),
}

/// Settings of clips; one left out stays.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ClipSet {
    pub name: Option<String>,
    pub gain_db: Option<f64>,
    pub pan: Option<f64>,
    pub mute: Option<bool>,
    pub fade_in: Option<Fade>,
    pub fade_out: Option<Fade>,
}

/// Settings of a track; one left out stays.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TrackSet {
    pub name: Option<String>,
    pub gain_db: Option<f64>,
    pub pan: Option<f64>,
    pub mute: Option<bool>,
    pub solo: Option<bool>,
}

/// Whose effects, or whose volume line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Whose {
    Clip(u64),
    Track(u64),
    /// The finished sound's.
    Mix,
}

#[derive(Clone, Debug, PartialEq)]
pub enum EffectOp {
    Add { effect: Effect, at: Option<usize> },
    Set { index: usize, effect: Option<Effect>, on: Option<bool> },
    Move { from: usize, to: usize },
    Remove(usize),
    /// A ready made chain, after what is there.
    Lay(Chain),
    SavePreset(String),
    LoadPreset(String),
    RemovePreset(String),
}

/// What is done to a volume line. A point is named by its place in it, the
/// first 0, and its time is from the start of what the line is of.
#[derive(Clone, Debug, PartialEq)]
pub enum LineOp {
    /// A point, in place of one there. With no level it goes on the line as
    /// it is.
    Add { at: u64, db: Option<f64> },
    /// Points to other times and levels: [`Envelope::drag`].
    Move(Vec<(usize, Point)>),
    Remove(Vec<usize>),
    Clear,
}

impl Whose {
    /// Its volume line in `p`.
    pub fn line(self, p: &Project) -> Option<&Envelope> {
        Some(match self {
            Whose::Clip(id) => &p.clip(id).ok()?.volume,
            Whose::Track(id) => &p.track(id).ok()?.volume,
            Whose::Mix => &p.volume,
        })
    }
}

/// Does `op` to the volume line of `whose`.
fn draw(p: &mut Project, whose: Whose, op: &LineOp) -> Result<(), String> {
    // A track's own line goes on where a sound may yet be put.
    let mut end = u64::MAX;
    let line = match whose {
        Whose::Clip(id) => {
            let clip = p.clip_mut(id)?;
            end = clip.frames();
            &mut clip.volume
        }
        Whose::Track(id) => &mut p.track_mut(id)?.volume,
        Whose::Mix => &mut p.volume,
    };
    match op {
        LineOp::Add { at, .. } if *at > end => return Err(format!("the clip is {end} frames long: no point goes at {at}")),
        LineOp::Add { at, db } => line.set(*at, db.unwrap_or_else(|| line.db_at(*at))),
        LineOp::Move(to) => line.drag(to, end)?,
        LineOp::Remove(places) => line.remove_all(places)?,
        LineOp::Clear => line.clear(),
    }
    Ok(())
}

fn put<T>(to: &mut T, from: Option<T>) {
    if let Some(v) = from {
        *to = v;
    }
}

pub(super) fn chain(p: &mut Project, whose: Whose) -> Result<&mut Chain, String> {
    Ok(match whose {
        Whose::Clip(id) => &mut p.clip_mut(id)?.effects,
        Whose::Track(id) => &mut p.track_mut(id)?.effects,
        Whose::Mix => &mut p.effects,
    })
}

/// The step's name for a change of a clip's or a track's settings.
fn set_name(name: bool, gain: bool, pan: bool, mute: bool, other: &'static str) -> &'static str {
    match (name, gain, pan, mute) {
        (true, ..) => "Rename",
        (_, true, ..) => "Volume",
        (_, _, true, _) => "Left and right",
        (.., true) => "Mute",
        _ => other,
    }
}

impl Mix {
    /// The track `clip` is on.
    pub fn track_of(&self, clip: u64) -> Option<u64> {
        self.project().tracks.iter().find(|t| t.clips.iter().any(|c| c.id == clip)).map(|t| t.id)
    }

    /// The clips `on` touches as it is now.
    fn clips_of(&self, on: &On) -> Vec<u64> {
        match on {
            On::Clips(ids) => ids.clone(),
            On::Range(sel) => {
                let tracks = self.project().tracks.iter().filter(|t| sel.tracks.contains(&t.id));
                tracks.flat_map(|t| &t.clips).filter(|c| c.at < sel.to && c.end() > sel.from).map(|c| c.id).collect()
            }
        }
    }

    /// Lets go of what was taken away, the playhead where it began.
    fn unpick(&mut self) {
        if let Some(sel) = self.stretch.take() {
            self.head = sel.from;
        }
        self.picked.clear();
    }

    pub(super) fn copy(&self, on: &On) -> Result<Copied, String> {
        if self.clips_of(on).is_empty() {
            return Err("there is no sound there to copy".into());
        }
        let clips = self.project().copy_level(on, &self.pool)?;
        let sounds = clips
            .sources()
            .filter_map(|key| Some((key.to_owned(), self.pool.get(key)?.clone(), self.waves.get(key)?.clone())))
            .collect();
        Ok(Copied { clips, sounds })
    }

    /// [`Mix::step`] for what may cut a clip up: the pieces of one that was
    /// evened out stay as loud as they were.
    pub(super) fn cutting<T>(&mut self, name: &str, run: Option<u64>, f: impl FnOnce(&mut Project) -> Result<T, String>) -> Result<T, String> {
        let pool = self.pool.clone();
        self.step(name, run, |p| {
            let was = p.clone();
            let out = f(p)?;
            p.keep_levels(&was, &pool, &[])?;
            Ok(out)
        })
    }

    pub(super) fn cut(&mut self, on: Option<On>) -> Result<(), String> {
        let on = on.unwrap_or_else(|| self.on());
        self.cutting("Cut", None, |p| p.take_out(&on, Ripple::Tracks))?;
        self.unpick();
        Ok(())
    }

    pub(super) fn paste(&mut self, at: Option<u64>, track: Option<u64>, ripple: Ripple, held: &Copied) -> Result<Vec<u64>, String> {
        for (key, audio, wave) in &held.sounds {
            self.pool.share(key, audio.clone());
            self.waves.insert(key.clone(), wave.clone());
        }
        let over = self.stretch.clone().filter(|_| at.is_none());
        let lane = track.or(over.as_ref().and_then(|s| s.tracks.first().copied())).or(self.lane);
        let at = at.or(over.as_ref().map(|s| s.from)).unwrap_or(self.head);
        let ids = self.cutting("Paste", None, |p| {
            if let Some(sel) = &over {
                p.delete(sel, ripple)?;
            }
            p.paste(&held.clips, at, lane, ripple)
        })?;
        self.unpick();
        self.head = at + held.clips.frames();
        self.picked.clone_from(&ids);
        Ok(ids)
    }

    /// Makes `edit`: the clips that are new or were changed.
    pub(super) fn edit(&mut self, edit: Edit, run: Option<u64>) -> Result<Vec<u64>, String> {
        let picked = |on: Option<On>, mix: &Mix| on.unwrap_or_else(|| mix.on());
        match edit {
            Edit::Copy(_) | Edit::Cut(_) | Edit::Paste { .. } => unreachable!("clipboard edits are dispatched by App"),
            Edit::Remove { on, ripple } => {
                let on = picked(on, self);
                let name = if ripple == Ripple::Off { "Silence" } else { "Delete" };
                self.cutting(name, run, |p| p.take_out(&on, ripple))?;
                // Silence leaves the stretch, for what is put there next.
                if ripple == Ripple::Off {
                    self.picked.clear();
                } else {
                    self.unpick();
                }
                Ok(Vec::new())
            }
            Edit::UseTake(clip) => {
                self.step("Use this take", run, |p| p.choose_take(clip))?;
                self.stretch = None;
                self.picked = vec![clip];
                Ok(vec![clip])
            }
            Edit::Double(on) => {
                let on = picked(on, self);
                let held = self.copy(&on)?;
                let sel = match &on {
                    On::Range(sel) => sel.clone(),
                    On::Clips(ids) => self.project().span_of(ids)?,
                };
                // The rows of a copy are those of its tracks, from the top.
                let rows = self.project().tracks.iter().map(|t| t.id);
                let top = rows.filter(|t| sel.tracks.contains(t)).next();
                let ids = self.cutting("Copy after", run, |p| p.paste(&held.clips, sel.to, top, Ripple::Tracks))?;
                self.unpick();
                self.picked.clone_from(&ids);
                Ok(ids)
            }
            Edit::Keep(sel) => {
                let sel = sel.or_else(|| self.stretch.clone()).ok_or("pick a stretch of time to keep")?;
                self.cutting("Keep only this", run, |p| p.trim_to(&sel))?;
                Ok(self.clips_of(&On::Range(sel)))
            }
            Edit::Change { on, change } => {
                let on = picked(on, self);
                let pool = self.pool.clone();
                let ids = self.step(change.name(), run, |p| {
                    let was = p.clone();
                    let ids = p.change(&on, change)?;
                    // What is being evened out is by itself; the rest stays.
                    let but: &[u64] = if matches!(change, Change::Level { .. }) { &ids } else { &[] };
                    p.keep_levels(&was, &pool, but)?;
                    Ok(ids)
                })?;
                // A stretch that got longer is still the stretch.
                if let (On::Range(_), Change::Stretch { .. }, Some(sel)) = (&on, change, &mut self.stretch)
                    && let Ok(now) = self.history.project().span_of(&ids)
                {
                    sel.to = now.to;
                }
                Ok(ids)
            }
            Edit::Across { on, frames, shape } => {
                let on = picked(on, self);
                let frames = frames.unwrap_or(match &on {
                    On::Range(sel) => sel.to - sel.from,
                    On::Clips(_) => u64::from(self.rate()) * ACROSS_MS / 1000,
                });
                self.cutting("Fade across", run, |p| p.fade_across(&on, frames, shape))?;
                Ok(self.clips_of(&on))
            }
            Edit::Split { clips, at } => {
                let at = at.unwrap_or(self.head);
                let some = clips.or_else(|| (!self.picked.is_empty()).then(|| self.picked.clone()));
                let there: Vec<u64> = self
                    .project()
                    .tracks
                    .iter()
                    .flat_map(|t| &t.clips)
                    .filter(|c| c.at < at && at < c.end() && some.as_ref().is_none_or(|s| s.contains(&c.id)))
                    .map(|c| c.id)
                    .collect();
                if there.is_empty() {
                    return Err("no clip is at the playhead to cut".into());
                }
                self.cutting("Split", run, |p| there.iter().map(|&c| p.split(c, at)).collect())
            }
            Edit::Move { clips, by, rows, ripple } => {
                self.step("Move", run, |p| p.move_clips(&clips, by, rows, ripple))?;
                Ok(clips)
            }
            Edit::Trim { clip, edge, to, ripple } => {
                self.step("Trim", run, |p| p.trim(clip, edge, to, ripple))?;
                Ok(vec![clip])
            }
            Edit::Clips { clips, set } => {
                let faded = set.fade_in.is_some() || set.fade_out.is_some();
                let other = if faded { "Fade" } else { "Clip" };
                let s = &set;
                let name = set_name(s.name.is_some(), s.gain_db.is_some(), s.pan.is_some(), s.mute.is_some(), other);
                self.step(name, run, |p| {
                    for &id in &clips {
                        let clip = p.clip_mut(id)?;
                        put(&mut clip.name, set.name.clone());
                        put(&mut clip.gain_db, set.gain_db);
                        put(&mut clip.pan, set.pan);
                        put(&mut clip.mute, set.mute);
                        put(&mut clip.fade_in, set.fade_in);
                        put(&mut clip.fade_out, set.fade_out);
                    }
                    Ok(())
                })?;
                Ok(clips)
            }
            Edit::AddTrack { name } => {
                let name = name.unwrap_or_else(|| format!("Track {}", self.project().tracks.len() + 1));
                let id = self.step("New track", run, |p| Ok(p.add_track(&name)))?;
                self.lane = Some(id);
                Ok(vec![id])
            }
            Edit::RemoveTrack(id) => self.step("Remove track", run, |p| p.remove_track(id)).map(|_| Vec::new()),
            Edit::MoveTrack { track, to } => {
                self.step("Move track", run, |p| p.move_track(track, to))?;
                Ok(vec![track])
            }
            Edit::Track { track, set } => {
                let s = &set;
                let name = set_name(s.name.is_some(), s.gain_db.is_some(), s.pan.is_some(), s.mute.is_some(), "Solo");
                self.step(name, run, |p| {
                    let t = p.track_mut(track)?;
                    put(&mut t.name, set.name.clone());
                    put(&mut t.gain_db, set.gain_db);
                    put(&mut t.pan, set.pan);
                    put(&mut t.mute, set.mute);
                    put(&mut t.solo, set.solo);
                    Ok(())
                })?;
                Ok(vec![track])
            }
            Edit::Volume(db) => {
                self.step("Volume", run, |p| {
                    p.gain_db = db;
                    Ok(())
                })?;
                Ok(Vec::new())
            }
            Edit::Effect { on, op } => {
                let name = match &op {
                    EffectOp::Add { .. } | EffectOp::Lay(_) => "Add an effect",
                    EffectOp::Remove(_) => "Remove an effect",
                    EffectOp::SavePreset(_) => "Save effect preset",
                    EffectOp::LoadPreset(_) => "Load effect preset",
                    EffectOp::RemovePreset(_) => "Remove effect preset",
                    _ => "Effect",
                };
                self.step(name, run, |p| {
                    let op = match op {
                        EffectOp::SavePreset(name) => {
                            let saved = chain(p, on)?.clone();
                            return p.presets.put(name, saved);
                        }
                        EffectOp::LoadPreset(name) => EffectOp::Lay(p.presets.get(&name)?.clone()),
                        EffectOp::RemovePreset(name) => return p.presets.remove(&name),
                        op => op,
                    };
                    let chain = chain(p, on)?;
                    match op {
                        EffectOp::Add { effect, at } => chain.insert(effect, at).map(drop),
                        EffectOp::Set { index, effect, on } => {
                            let slot = chain.slot_mut(index)?;
                            put(&mut slot.effect, effect);
                            put(&mut slot.on, on);
                            Ok(())
                        }
                        EffectOp::Move { from, to } => chain.reorder(from, to),
                        EffectOp::Remove(index) => chain.remove(index).map(drop),
                        EffectOp::Lay(made) => {
                            chain.slots.extend(made.slots);
                            Ok(())
                        }
                        EffectOp::SavePreset(_) | EffectOp::LoadPreset(_) | EffectOp::RemovePreset(_) => unreachable!(),
                    }
                })?;
                Ok(if let Whose::Clip(id) = on { vec![id] } else { Vec::new() })
            }
            Edit::Line(ops) => {
                self.step("Volume line", run, |p| ops.iter().try_for_each(|(whose, op)| draw(p, *whose, op)))?;
                let clip = |w: &Whose| if let Whose::Clip(id) = w { Some(*id) } else { None };
                Ok(ops.iter().filter_map(|(whose, _)| clip(whose)).collect())
            }
            Edit::Repeat(part) => {
                self.step("Repeat", run, |p| {
                    p.loop_points = part;
                    Ok(())
                })?;
                Ok(Vec::new())
            }
            Edit::Seam(ms) => {
                self.step("Blend", run, |p| {
                    p.seam_ms = ms;
                    Ok(())
                })?;
                Ok(Vec::new())
            }
            Edit::Editing(edit) => self.editing(edit, run),
            Edit::Target(target) => {
                self.step("Goes into", run, |p| {
                    (p.target, p.taken) = (target, None);
                    Ok(())
                })?;
                Ok(Vec::new())
            }
        }
    }

    /// The drag `run` let go of with Escape: as if it had not begun.
    pub(super) fn put_back(&mut self, run: u64) {
        if self.run.take() == Some(run) {
            self.history.forget();
            let _ = self.settle();
        }
    }
}
