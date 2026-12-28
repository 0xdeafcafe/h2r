//! A package cinematic's timeline (docs/tools/cine-edit/cinematic-timeline.md):
//! the changes the page and `cine.edit` make to it, what the older shot and
//! title edits are on it, and a level's own cutscene copied into the package
//! ([`App::cinematic_mine`]).
//!
//! A document of shots and titles becomes one of tracks with its first
//! [`Change`] ([`Cinematic::to_timeline`]), in the same undo step.

use ::workspace::cinematic::timeline::{
    Actor, Body, Camera, Clip, Event, Fade, Kind, Look, MAIN, Sound, SoundSource, Spot, Stand, Timeline, TitleCard, What,
};
use ::workspace::cinematic::{Change, Cinematic, Ease, Edge, Point, Ripple, Shot, valid_name};
use hs::cinematic::level::{CameraPoint, Flag as MapFlag};
use scenario_edit::geometry::Vec3;

use super::authored::Edit;
use super::set_piece::{ActorKind, Call, SetPiece};
use super::{Refusal, history};
use crate::app::App;

/// How long a shot, a title or a line put in without a length lasts: three
/// seconds.
pub const PUT_IN: u32 = 90;

/// Makes `changes` to `doc`'s timeline: the ids of what they made.
pub fn change(doc: &mut Cinematic, changes: &[Change]) -> Result<Vec<u64>, Refusal> {
    let was = doc.to_timeline();
    let mut line = was.clone();
    let made = line.apply(changes).map_err(Refusal::Params)?;
    if line != was {
        *doc = doc.with_timeline(line);
    }
    doc.check().map_err(Refusal::Params)?;
    Ok(made)
}

/// The clips of a kind on the main sequence, in time order.
pub fn clips(line: &Timeline, kind: Kind) -> Vec<&Clip> {
    let mut all: Vec<&Clip> = line.main.tracks.iter().filter(|t| t.kind == kind).flat_map(|t| &t.clips).collect();
    all.sort_by_key(|c| (c.at, c.id));
    all
}

/// The shot at `tick`: of two at one moment, the one that shows.
pub fn shot_at(line: &Timeline, tick: u32) -> Option<&Clip> {
    let tracks = line.main.tracks.iter().filter(|t| t.kind == Kind::Camera && line.main.plays(t.id));
    let mut at = tracks.filter_map(|t| t.clips.iter().rev().find(|c| !c.mute && c.at <= tick && tick < c.end()));
    at.next()
}

/// A clip of `what` with the rest as it is by itself.
pub fn put(track: Option<u64>, name: &str, at: u32, len: u32, what: What) -> Change {
    Change::AddClip {
        track,
        actor: None,
        name: Some(name.to_owned()),
        at,
        len: len.max(1),
        fade_in: Fade::default(),
        fade_out: Fade::default(),
        ripple: Ripple::Off,
        what,
    }
}

/// A clip changed in nothing yet.
pub fn set(clip: u64) -> Change {
    Change::SetClip { clip, name: None, mute: None, fade_in: None, fade_out: None, what: None }
}

/// A name of `stem` and a number no point, flag or title of `doc` has.
pub fn free_name(doc: &Cinematic, line: &Timeline, stem: &str) -> String {
    let taken = |n: &str| {
        doc.points.iter().any(|p| p.name.eq_ignore_ascii_case(n))
            || doc.flags.iter().any(|f| f.name.eq_ignore_ascii_case(n))
            || line.all_sequences().flat_map(|(_, s)| &s.tracks).flat_map(|t| &t.clips).any(|c| match &c.what {
                What::Title(t) => t.title.eq_ignore_ascii_case(n),
                _ => c.name.eq_ignore_ascii_case(n),
            })
    };
    (1..).map(|i| format!("{stem}_{i}")).find(|n| !taken(n)).unwrap_or_else(|| stem.to_owned())
}

/// A clip that names point `name`, by its own name.
pub fn uses_point(line: &Timeline, name: &str) -> Option<String> {
    let mut clips = line.all_sequences().flat_map(|(_, s)| &s.tracks).flat_map(|t| &t.clips);
    let on = |c: &&Clip| matches!(&c.what, What::Camera(Camera { stand: Stand::Point { point }, .. }) if point.eq_ignore_ascii_case(name));
    clips.find(on).map(|c| c.name.clone())
}

/// A clip that names flag `name`, by its own name.
pub fn uses_flag(line: &Timeline, name: &str) -> Option<String> {
    let same = |f: &String| f.eq_ignore_ascii_case(name);
    let on = |c: &&Clip| match &c.what {
        What::Camera(c) => {
            matches!(&c.stand, Stand::Recorded { anchor: Some(a), .. } if same(a))
                || matches!(&c.look, Some(Look::Flag { flag }) if same(flag))
        }
        What::Light(l) => matches!(&l.spot, Spot::Flag { flag } if same(flag)),
        What::Effect(e) => matches!(&e.spot, Spot::Flag { flag } if same(flag)),
        _ => false,
    };
    let mut clips = line.all_sequences().flat_map(|(_, s)| &s.tracks).flat_map(|t| &t.clips);
    clips.find(on).map(|c| c.name.clone())
}

/// A shot as a clip's content, with its length and how it comes in.
fn shot_what(shot: &Shot) -> (String, u32, Fade, What) {
    match shot {
        Shot::Cut { point, ticks, travel } => {
            let what = What::Camera(Camera::new(Stand::Point { point: point.clone() }));
            (point.clone(), *ticks, travels(*travel), what)
        }
        Shot::Animation { source, anchor, keys } => {
            let stand = Stand::Recorded { source: source.clone(), anchor: anchor.clone(), keys: keys.clone() };
            (source.clone(), keys.len() as u32, Fade::default(), What::Camera(Camera::new(stand)))
        }
    }
}

/// The camera's move into a shot over `ticks`, eased as the game does it.
pub fn travels(ticks: u32) -> Fade {
    if ticks == 0 { Fade::default() } else { Fade { ticks, ease: Ease::EaseInOut } }
}

fn ticks(seconds: f32) -> u32 {
    (seconds.max(0.0) * hs::cinematic::TICKS_PER_SECOND as f32).round() as u32
}

/// A shot or title edit of a document that has a timeline, as changes to
/// it, and the index the edit answers. None for an edit of anything else.
pub fn older(doc: &Cinematic, edit: &Edit) -> Result<Option<(Vec<Change>, usize)>, Refusal> {
    let Some(line) = &doc.timeline else { return Ok(None) };
    let no = |what: &str, i: usize, n: usize| Refusal::Params(format!("no {what} {i} (the cinematic has {n})"));
    let shots = clips(line, Kind::Camera);
    let titles = clips(line, Kind::Title);
    Ok(Some(match edit {
        Edit::ShotAdd { after, shot } => {
            let (at, index) = match after {
                Some(a) => (shots.get(*a).ok_or_else(|| no("shot", *a, shots.len()))?.end(), a + 1),
                None => (shots.last().map_or(0, |c| c.end()), shots.len()),
            };
            let (name, len, fade_in, what) = shot_what(shot);
            let add = Change::AddClip {
                track: None,
                actor: None,
                name: Some(name),
                at,
                len,
                fade_in,
                fade_out: Fade::default(),
                ripple: Ripple::Tracks,
                what,
            };
            (vec![add], index)
        }
        Edit::ShotSet { index, ticks, travel } => {
            let c = shots.get(*index).ok_or_else(|| no("shot", *index, shots.len()))?;
            let mut changes = Vec::new();
            if let Some(t) = ticks {
                let to = c.at.saturating_add(*t);
                changes.push(Change::Trim { clip: c.id, edge: Edge::End, to, ripple: Ripple::Tracks });
            }
            if let Some(t) = travel {
                changes.push(Change::SetClip { clip: c.id, name: None, mute: None, fade_in: Some(travels(*t)), fade_out: None, what: None });
            }
            (changes, *index)
        }
        Edit::TitleSet { index: None, name, text, tick, seconds } => {
            let title = name.clone().unwrap_or_else(|| free_name(doc, line, "title"));
            let [come, stay, go] = seconds.unwrap_or([0.5, 2.0, 0.5]).map(self::ticks);
            let what = What::Title(TitleCard { title: title.clone(), text: text.clone().unwrap_or_default() });
            let add = Change::AddClip {
                track: None,
                actor: None,
                name: Some(title),
                at: tick.unwrap_or(0),
                len: (come + stay + go).max(1),
                fade_in: Fade { ticks: come, ..Fade::default() },
                fade_out: Fade { ticks: go, ..Fade::default() },
                ripple: Ripple::Off,
                what,
            };
            (vec![add], titles.len())
        }
        Edit::TitleSet { index: Some(i), name, text, tick, seconds } => {
            let c = titles.get(*i).ok_or_else(|| no("title", *i, titles.len()))?;
            let What::Title(card) = &c.what else { return Ok(None) };
            let mut changes = Vec::new();
            if name.is_some() || text.is_some() {
                let card = TitleCard {
                    title: name.clone().unwrap_or_else(|| card.title.clone()),
                    text: text.clone().unwrap_or_else(|| card.text.clone()),
                };
                let what = Some(What::Title(card));
                changes.push(Change::SetClip { clip: c.id, name: name.clone(), mute: None, fade_in: None, fade_out: None, what });
            }
            let at = tick.unwrap_or(c.at);
            if at != c.at {
                let by = i64::from(at) - i64::from(c.at);
                changes.push(Change::MoveClips { clips: vec![c.id], by, to: None, ripple: Ripple::Off });
            }
            if let Some(seconds) = seconds {
                let [come, stay, go] = seconds.map(self::ticks);
                let to = at + (come + stay + go).max(1);
                changes.push(Change::Trim { clip: c.id, edge: Edge::End, to, ripple: Ripple::Off });
                changes.push(Change::SetClip {
                    clip: c.id,
                    name: None,
                    mute: None,
                    fade_in: Some(Fade { ticks: come, ..c.fade_in }),
                    fade_out: Some(Fade { ticks: go, ..c.fade_out }),
                    what: None,
                });
            }
            (changes, *i)
        }
        Edit::TitleRemove(i) => {
            let c = titles.get(*i).ok_or_else(|| no("title", *i, titles.len()))?;
            (vec![Change::RemoveClips { clips: vec![c.id], ripple: Ripple::Off }], *i)
        }
        _ => return Ok(None),
    }))
}

/// A camera point where the view is, and a shot from it at `tick`. In the
/// middle of a shot it takes over from there; at a shot's first tick it goes
/// in before it; between shots it lasts up to the next.
pub fn shot_here(doc: &mut Cinematic, tick: u32, position: Vec3, orientation: Vec3) -> Result<Vec<u64>, Refusal> {
    let line = doc.to_timeline();
    let name = free_name(doc, &line, "shot");
    doc.points.push(Point { name: name.clone(), position, orientation });
    let what = What::Camera(Camera::new(Stand::Point { point: name.clone() }));
    let shots = clips(&line, Kind::Camera);
    let changes = match shot_at(&line, tick) {
        Some(c) if c.at < tick => {
            let track = line.main.track_of(c.id).ok().map(|t| t.id);
            vec![
                Change::Trim { clip: c.id, edge: Edge::End, to: tick, ripple: Ripple::Off },
                put(track, &name, tick, c.end() - tick, what),
            ]
        }
        Some(c) => vec![Change::AddClip {
            track: line.main.track_of(c.id).ok().map(|t| t.id),
            actor: None,
            name: Some(name),
            at: tick,
            len: PUT_IN,
            fade_in: Fade::default(),
            fade_out: Fade::default(),
            ripple: Ripple::Tracks,
            what,
        }],
        None => {
            let next = shots.iter().map(|c| c.at).filter(|at| *at > tick).min();
            let len = next.map_or(PUT_IN, |at| (at - tick).min(PUT_IN));
            vec![put(None, &name, tick, len, what)]
        }
    };
    change(doc, &changes)
}

/// What the level has that a cutscene of it names.
pub struct Found<'a> {
    pub points: &'a [CameraPoint],
    pub flags: &'a [MapFlag],
}

/// An argument as the source has it, without its quotes.
fn bare(arg: &str) -> String {
    let arg = arg.trim();
    arg.strip_prefix('"').and_then(|a| a.strip_suffix('"')).map_or_else(|| arg.to_owned(), super::words::unescape)
}

/// What a call becomes.
enum Becomes {
    /// A clip by this name, this long, coming in this way.
    Clip(String, u32, Fade, What),
    /// A clip that runs the call.
    Call,
    /// Nothing: the document makes it itself, or it only passes the time.
    Nothing,
}

/// A level's own cutscene as a document's timeline: `doc` gets the camera
/// points it goes to, and each call a clip. A call with no clip of its own
/// stays a call, as the script has it. `source` is the script's.
pub fn copied(doc: &mut Cinematic, piece: &SetPiece, source: &str, found: &Found<'_>) -> Result<(), Refusal> {
    let mut line = Timeline::new();
    let mut changes = Vec::new();
    // Whoever is put somewhere the level knows, and then acts.
    for a in piece.actors.iter().filter(|a| a.named && a.kind != ActorKind::Ai) {
        let first = a.cues.iter().find(|c| c.call == "object_teleport").map_or(0, |c| c.tick);
        let acts = a.cues.iter().any(|c| matches!(ActorKind::of_call(&c.call), Some(ActorKind::Recording | ActorKind::Animation)));
        let Some(stand) = a.stand_at(first, found.flags).filter(|_| acts) else { continue };
        let faces = a.cues.iter().find(|c| c.call == "object_teleport").and_then(|c| c.source.as_deref());
        let flag = faces.and_then(|name| found.flags.iter().find(|f| f.name.eq_ignore_ascii_case(name)));
        let actor = Actor {
            name: a.name.clone(),
            object: a.name.clone(),
            tag: None,
            position: stand.position.map(f64::from),
            yaw: flag.map_or(0.0, |f| f64::from(f.facing[0])),
        };
        changes.push(Change::AddActor { actor });
    }
    line.apply(&changes).map_err(Refusal::Refused)?;
    changes.clear();
    let mut put_down: Vec<&str> = Vec::new();
    // The document holds a title once.
    let mut titles = std::collections::BTreeSet::new();
    for c in &piece.calls {
        let who = c.args.first().filter(|a| line.actor(a).is_some());
        let becomes = match who {
            Some(who) => {
                // The document makes whoever acts, and puts them where they
                // start.
                let first = !put_down.contains(&who.as_str());
                match c.call.as_str() {
                    "object_create" | "object_create_anew" if first => Becomes::Nothing,
                    "object_teleport" if first => {
                        put_down.push(who);
                        Becomes::Nothing
                    }
                    _ => becomes(c, piece, found),
                }
            }
            None => becomes(c, piece, found),
        };
        let text = source.get(c.span.0..c.span.1).unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
        let (name, len, fade_in, what) = match becomes {
            Becomes::Nothing => continue,
            Becomes::Clip(name, len, fade_in, what)
                if !matches!(what, What::Title(_)) || titles.insert(name.to_ascii_lowercase()) =>
            {
                (name, len, fade_in, what)
            }
            _ if !text.starts_with('(') => continue,
            _ => (c.call.clone(), c.ticks.unwrap_or(1), Fade::default(), What::Event(Event { call: text })),
        };
        let acts = matches!(what, What::Body(_));
        changes.push(Change::AddClip {
            track: None,
            actor: who.filter(|_| acts).cloned(),
            name: Some(name),
            at: c.tick,
            len: len.max(1),
            fade_in,
            fade_out: Fade::default(),
            ripple: Ripple::Off,
            what,
        });
    }
    // Before the rest, so the camera is the first track.
    line.edit(MAIN).and_then(|mut e| e.add_track("Camera", Kind::Camera, None)).map_err(Refusal::Refused)?;
    if let Some(camera) = line.main.tracks.last().map(|t| t.id)
        && let Some(top) = line.main.tracks.first().map(|t| t.id)
        && top != camera
    {
        line.edit(MAIN).and_then(|mut e| e.move_track(camera, None, Some(top))).map_err(Refusal::Refused)?;
    }
    line.apply(&changes).map_err(Refusal::Refused)?;
    line.main.length = Some(piece.ticks.max(1)).filter(|t| *t != line.main.content_end());
    let named = |n: &str| uses_point(&line, n).is_some();
    doc.points = found
        .points
        .iter()
        .filter(|p| named(&p.name))
        .map(|p| Point { name: p.name.clone(), position: p.position, orientation: p.orientation })
        .collect();
    // One name once, however many the level has of it.
    let mut seen = std::collections::BTreeSet::new();
    doc.points.retain(|p| seen.insert(p.name.to_ascii_lowercase()));
    *doc = doc.with_timeline(line);
    doc.check().map_err(Refusal::Refused)
}

fn becomes(c: &Call, piece: &SetPiece, found: &Found<'_>) -> Becomes {
    let arg = |i: usize| c.args.get(i).map(|a| bare(a)).unwrap_or_default();
    // A recording's length is on its cue.
    let cue = piece.actors.iter().flat_map(|a| &a.cues).find(|k| k.tick == c.tick && k.call == c.call && k.ticks.is_some());
    let len = c.ticks.or(cue.and_then(|k| k.ticks)).unwrap_or(PUT_IN);
    let still = Fade::default();
    match c.call.as_str() {
        "cinematic_start" | "cinematic_stop" | "camera_control" | "sleep" => Becomes::Nothing,
        "camera_set" => {
            let shot = piece.shots.iter().find(|s| s.span == c.span);
            let point = arg(0);
            let known = found.points.iter().find(|p| p.name.eq_ignore_ascii_case(&point) && valid_name(&p.name));
            match (shot, known) {
                (Some(shot), Some(p)) => {
                    let what = What::Camera(Camera::new(Stand::Point { point: p.name.clone() }));
                    Becomes::Clip(p.name.clone(), shot.ticks, travels(shot.travel.unwrap_or(0)), what)
                }
                _ => Becomes::Call,
            }
        }
        "recording_play" => {
            let recording = arg(1);
            Becomes::Clip(recording.clone(), len, still, What::Body(Body::Recording { recording }))
        }
        "custom_animation" | "custom_animation_loop" => {
            let (graph, animation) = (arg(1), arg(2));
            let looped = c.call.ends_with("_loop");
            Becomes::Clip(animation.clone(), len, still, What::Body(Body::Animation { graph, animation, looped, anchor: None }))
        }
        "sound_impulse_start" if arg(1) == "none" => {
            let sound = arg(0);
            let leaf = super::words::short_source(&sound);
            Becomes::Clip(leaf, len, still, What::Sound(Sound::new(SoundSource::Tag { sound, looped: false })))
        }
        // Without words of its own it is the level's title by that name.
        "cinematic_set_title" if valid_name(&arg(0)) => {
            let title = arg(0);
            let what = What::Title(TitleCard { title: title.clone(), text: String::new() });
            Becomes::Clip(title, len, still, what)
        }
        _ if c.track == super::set_piece::COUNTED || c.track == "wait" => Becomes::Nothing,
        _ => Becomes::Call,
    }
}

impl App {
    /// Changes the timeline of the document `name` names (else the shown
    /// one) as one undo step: the ids of what it made.
    pub fn cinematic_line(&mut self, name: Option<&str>, changes: &[Change]) -> Result<Vec<u64>, Refusal> {
        self.cinematic_change(name, |doc| change(doc, changes))
    }

    /// Picks the last clip of `made` in the shown document.
    pub(super) fn cinematic_pick_made(&mut self, made: &[u64]) {
        let Some(i) = self.cinematics.shown_authored() else { return };
        let line = self.cinematics.authored.docs[i].to_timeline();
        if let Some(clip) = made.iter().rev().find(|id| line.main.clip(**id).is_ok()) {
            self.cinematics.authored.picked = Some(super::authored::Pick::Clip(*clip));
        }
    }

    /// A shot from the World view at `tick` ([`shot_here`]) of the shown
    /// document, picked: its clip's id.
    pub fn cinematic_shot_here(&mut self, name: Option<&str>, tick: u32) -> Result<u64, Refusal> {
        let camera = *self.session.camera();
        let (position, orientation) = (camera.eye(), super::authored::look_at([0.0; 3], camera.forward()));
        let made = self.cinematic_change(name, |doc| shot_here(doc, tick, position, orientation))?;
        let clip = made.last().copied().unwrap_or_default();
        self.cinematics.authored.picked = Some(super::authored::Pick::Clip(clip));
        Ok(clip)
    }

    /// Copies the level's own cutscene `name` (else the shown one) into the
    /// package as a cinematic whose every part can be changed, and shows
    /// it: its script's name. The level's own stays as it is.
    pub fn cinematic_mine(&mut self, name: Option<&str>) -> Result<String, Refusal> {
        self.sync_cinematics();
        let name = match name {
            Some(n) => n.to_owned(),
            None => self.cinematics.selected.clone().ok_or_else(|| Refusal::Refused("no cutscene is shown".into()))?,
        };
        if self.cinematics.authored.doc(&name).is_some() {
            return Err(Refusal::Refused(format!("{name} is the package's already")));
        }
        let piece = self.cinematic_piece(&name)?;
        let source = self.cinematic_source(&name)?;
        let mut doc = self.cinematic_blank(&name)?;
        let level = self.cinematics.level().cloned().unwrap_or_default();
        let found = Found { points: &level.points, flags: &level.flags };
        copied(&mut doc, &piece, &source, &found)?;
        let made = doc.script.clone();
        let a = &mut self.cinematics.authored;
        let before = a.docs.clone();
        a.docs.push(doc);
        a.keys.record(before);
        a.picked = None;
        self.cinematic_record(history::Kind::Authored);
        self.cinematic_authored_rows();
        self.cinematic_select(&made)?;
        Ok(made)
    }
}

#[cfg(test)]
#[path = "line_tests.rs"]
mod tests;
