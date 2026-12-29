//! A package cinematic's timeline (docs/tools/cine-edit/cinematic-timeline.md):
//! the changes the page and `cine.edit` make to it, what the older shot and
//! title edits are on it, and a level's own cutscene copied into the package
//! ([`App::cinematic_mine`]).
//!
//! A document of shots and titles becomes one of tracks with its first
//! [`Change`] ([`Cinematic::to_timeline`]), in the same undo step.

use std::collections::BTreeMap;

use ::workspace::cinematic::key_curves::{Curve, Key as CurveKey};
use ::workspace::cinematic::timeline::{
    Actor, Anchor, Body, Camera, Clip, Colour, Event, Fade, Kind, Line as Says, Look, MAIN, Sound, SoundSource, Spot, Stand, Timeline,
    TitleCard, Track, What,
};
use ::workspace::cinematic::{Change, Cinematic, Ease, Edge, Flag, Key, Keyed, Player, Point, Ripple, Shot, Watching, valid_name};
use scenario_edit::geometry::Vec3;

use super::authored::Edit;
use super::set_piece::{ActorKind, Call, SHOT_CALLS, SetPiece};
use super::told::{self, Cover, Lens};
use super::{Level, Refusal, history};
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

/// The camera of an animation a tick, by its graph and its name, both lower
/// case.
pub type Cameras = BTreeMap<(String, String), Vec<Key>>;

/// What the level has that a cutscene of it names.
pub struct Found<'a> {
    pub level: &'a Level,
    /// The changes of the lens, those of its helpers and of the scenes
    /// before it too. With none its calls stay calls.
    pub lenses: &'a [Lens],
    pub cameras: &'a Cameras,
    /// For the picture of the level's own, which nobody changes or builds:
    /// also what its helpers do (`piece` has their calls,
    /// [`SetPiece::doing`]), and no calls.
    pub picture: bool,
}

/// An argument as the source has it, without its quotes.
fn bare(arg: &str) -> String {
    let arg = arg.trim();
    arg.strip_prefix('"').and_then(|a| a.strip_suffix('"')).map_or_else(|| arg.to_owned(), super::words::unescape)
}

fn arg(c: &Call, i: usize) -> String {
    c.args.get(i).map(|a| bare(a)).unwrap_or_default()
}

/// The graph and the animation a camera call plays, lower case, when it
/// plays one.
pub(super) fn camera_of(c: &Call) -> Option<(String, String)> {
    let plays = c.call.eq_ignore_ascii_case("camera_set_animation") || c.call.eq_ignore_ascii_case("camera_set_animation_relative");
    plays.then(|| (arg(c, 0).to_ascii_lowercase(), arg(c, 1).to_ascii_lowercase()))
}

/// A clip a call becomes.
struct Put {
    name: String,
    actor: Option<String>,
    at: u32,
    len: u32,
    fades: [Fade; 2],
    what: What,
}

/// What a call becomes.
enum Becomes {
    /// A clip by this name, this long, coming in and going this way.
    Clip(String, u32, [Fade; 2], What),
    /// A clip that runs the call.
    Call,
    /// Nothing: the document makes it itself, or it only passes the time.
    Nothing,
}

/// How long the picture has a line somebody says: past its end the mouth is
/// shut, and the level's own says no length.
const SPOKEN: u32 = 300;

/// A level's own cutscene as a document's timeline: `doc` gets the camera
/// points and the flags it uses, and each call a clip. A call with no clip
/// of its own stays a call, as the script has it. `source` is the script's.
pub fn copied(doc: &mut Cinematic, piece: &SetPiece, source: &str, found: &Found<'_>) -> Result<(), Refusal> {
    let mut line = Timeline::new();
    let cast: Vec<Change> = piece.actors.iter().filter_map(|a| actor(a, found)).map(|actor| Change::AddActor { actor }).collect();
    line.apply(&cast).map_err(Refusal::Refused)?;
    // Lenses are the shots', if every shot is one here.
    let shots = || piece.calls.iter().filter(|c| SHOT_CALLS.iter().any(|s| s.eq_ignore_ascii_case(&c.call)));
    let filmed = !found.lenses.is_empty() && shots().count() > 0 && shots().all(|c| matches!(becomes(c, piece, found, &line), Becomes::Clip(..)));
    let covers = told::covers(&piece.calls, piece.ticks);
    // Whoever only has calls no clip stands for (scenery) is made by the calls
    // of the script: a build makes those with clips.
    let plays = |who: &str| {
        let body = |c: &Call| matches!(becomes(c, piece, found, &line), Becomes::Clip(_, _, _, What::Body(_)));
        piece.calls.iter().any(|c| c.args.first().is_some_and(|a| a == who) && body(c))
    };
    let mut puts: Vec<Put> = Vec::new();
    let mut put_down: Vec<&str> = Vec::new();
    // The document holds a title once.
    let mut titles = std::collections::BTreeSet::new();
    for (i, c) in piece.calls.iter().enumerate() {
        let who = c.args.first().filter(|a| line.actor(a).is_some());
        // The document makes whoever has a clip, and puts them where they start.
        let first = who.is_some_and(|who| !put_down.contains(&who.as_str()) && (found.picture || plays(who)));
        let becomes = match c.call.as_str() {
            "object_create" | "object_create_anew" if first => Becomes::Nothing,
            "object_teleport" if first => {
                put_down.extend(who.map(String::as_str));
                Becomes::Nothing
            }
            "camera_set_field_of_view" if filmed => Becomes::Nothing,
            "fade_in" | "fade_out" => covered(&covers, i, found.picture),
            _ => becomes(c, piece, found, &line),
        };
        let text = source.get(c.span.0..c.span.1).unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
        let (name, len, fades, what) = match becomes {
            Becomes::Nothing => continue,
            Becomes::Clip(name, len, fades, what)
                if !matches!(what, What::Title(_)) || titles.insert(name.to_ascii_lowercase()) =>
            {
                (name, len, fades, what)
            }
            _ if found.picture || !text.starts_with('(') => continue,
            _ => (c.call.clone(), c.ticks.unwrap_or(1), Default::default(), What::Event(Event { call: text })),
        };
        let acts = matches!(what, What::Body(_));
        puts.push(Put { name, actor: who.filter(|_| acts).cloned(), at: c.tick, len: len.max(1), fades, what });
    }
    last(&mut puts, piece.ticks, found.picture);
    if filmed {
        for p in &mut puts {
            if let What::Camera(camera) = &mut p.what {
                camera.fov = lens(found.lenses, p.at, p.len);
            }
        }
    }
    // The calls go over whoever acts: of what starts at one tick a build runs
    // the upper rows first, and a helper that makes somebody anew after their
    // animation started would leave them standing.
    if puts.iter().any(|p| matches!(p.what, What::Event(_))) {
        first_track(&mut line, Kind::Event)?;
    }
    // Before the rest, so the camera is the first track.
    first_track(&mut line, Kind::Camera)?;
    let clips: Vec<Change> = puts.into_iter().map(clip_of).collect();
    line.apply(&clips).map_err(Refusal::Refused)?;
    line.main.length = Some(piece.ticks.max(1)).filter(|t| *t != line.main.content_end());
    let level = found.level;
    let points = level.points.iter().filter(|p| uses_point(&line, &p.name).is_some());
    doc.points = points.map(|p| Point { name: p.name.clone(), position: p.position, orientation: p.orientation }).collect();
    let flags = level.flags.iter().filter(|f| uses_flag(&line, &f.name).is_some());
    doc.flags = flags.map(|f| Flag { name: f.name.clone(), position: f.position, facing: f.facing }).collect();
    // One name once, however many the level has of it.
    let mut seen = std::collections::BTreeSet::new();
    doc.points.retain(|p| seen.insert(p.name.to_ascii_lowercase()));
    seen.clear();
    doc.flags.retain(|f| seen.insert(f.name.to_ascii_lowercase()));
    *doc = doc.with_timeline(line);
    doc.check().map_err(Refusal::Refused)
}

/// A new track of `kind` over all the others.
fn first_track(line: &mut Timeline, kind: Kind) -> Result<(), Refusal> {
    let top = line.main.tracks.first().map(|t| t.id);
    let mut edit = line.edit(MAIN).map_err(Refusal::Refused)?;
    let made = edit.add_track(kind.name(), kind, None).map_err(Refusal::Refused)?;
    let Some(top) = top else { return Ok(()) };
    edit.move_track(made, None, Some(top)).map_err(Refusal::Refused)
}

/// What a build of `doc` runs besides its clips: `doc` with its calls alone,
/// as long as it is, and the objects of those the build itself makes. None
/// for one without a call.
pub fn calls_of(doc: &Cinematic) -> Option<(Cinematic, Vec<String>)> {
    let mut line = doc.timeline.clone()?;
    let calls = |t: &Track| t.clips.iter().any(|c| matches!(c.what, What::Event(_)));
    let any = line.all_sequences().any(|(_, s)| s.tracks.iter().any(calls));
    if !any {
        return None;
    }
    let player = Player::new(doc).ok()?;
    let made = line.cast.iter().filter(|a| player.acts(&a.name)).map(|a| a.object.clone()).collect();
    line.main.length = Some(doc.ticks());
    line.cast.clear();
    for sequence in std::iter::once(&mut line.main).chain(line.sequences.values_mut()) {
        for track in &mut sequence.tracks {
            track.actor = None;
            track.clips.retain(|c| matches!(c.what, What::Event(_) | What::Sequence(_)));
        }
    }
    let calls = Cinematic { points: Vec::new(), flags: Vec::new(), watching: Watching::default(), timeline: Some(line), ..doc.clone() };
    Some((calls, made))
}

/// `doc` as the picture has it: with what its calls do. `theirs` has that as
/// clips, made by [`copied`] for the picture. The document's own clips keep
/// their ids and are over those of the calls.
pub fn doing(doc: &Cinematic, theirs: &Cinematic) -> Cinematic {
    let mut line = doc.to_timeline();
    let ticks = line.main.ticks();
    let solo = line.main.tracks.iter().any(|t| t.solo);
    let theirs = theirs.to_timeline();
    // What the document calls each of theirs: who they are is their object.
    let mut names: BTreeMap<&str, String> = BTreeMap::new();
    for a in &theirs.cast {
        let had = line.cast.iter().find(|m| m.object.eq_ignore_ascii_case(&a.object)).map(|m| m.name.clone());
        let name = match had {
            Some(name) => name,
            None if line.actor(&a.name).is_some() => continue,
            None => {
                line.cast.push(a.clone());
                a.name.clone()
            }
        };
        names.insert(&a.name, name);
    }
    let mut tracks = Vec::new();
    for t in theirs.main.tracks.iter().filter(|t| matches!(t.kind, Kind::Body | Kind::Dialogue | Kind::Title | Kind::Fade)) {
        let actor = match theirs.main.actor_of(t.id) {
            Some(actor) => match names.get(actor) {
                Some(name) => Some(name.clone()),
                None => continue,
            },
            None => None,
        };
        let mut track = Track { actor, solo, ..Track::new(line.new_id(), &t.name, t.kind) };
        for c in &t.clips {
            let mut clip = Clip { id: line.new_id(), ..c.clone() };
            if let What::Dialogue(says) = &mut clip.what {
                says.speaker = says.speaker.as_deref().and_then(|s| names.get(s).cloned());
            }
            track.clips.push(clip);
        }
        tracks.push(track);
    }
    // A later row has the say over an earlier one.
    tracks.append(&mut line.main.tracks);
    line.main.tracks = tracks;
    line.main.length = Some(ticks);
    doc.with_timeline(line)
}

/// Whoever is put somewhere the level knows, and then acts. The picture has
/// those who are made and only stand there too.
fn actor(a: &super::set_piece::Actor, found: &Found<'_>) -> Option<Actor> {
    if !a.named || a.kind == ActorKind::Ai {
        return None;
    }
    let placed = found.level.object(&a.name);
    let acts = a.cues.iter().any(|c| matches!(ActorKind::of_call(&c.call), Some(ActorKind::Recording | ActorKind::Animation)));
    let stands = found.picture && placed.is_some_and(|p| p.person);
    if !acts && !stands {
        return None;
    }
    let put = a.cues.iter().find(|c| c.call == "object_teleport");
    let stand = a.stand_at(put.map_or(0, |c| c.tick), &found.level.flags)?;
    let faces = put.and_then(|c| c.source.as_deref());
    let flag = faces.and_then(|name| found.level.flags.iter().find(|f| f.name.eq_ignore_ascii_case(name)));
    Some(Actor {
        name: a.name.clone(),
        object: a.name.clone(),
        tag: None,
        position: stand.position.map(f64::from),
        yaw: flag.map(|f| f.facing[0]).or(placed.map(|p| p.yaw)).map_or(0.0, f64::from),
    })
}

fn clip_of(p: Put) -> Change {
    let [fade_in, fade_out] = p.fades;
    Change::AddClip {
        track: None,
        actor: p.actor,
        name: Some(p.name),
        at: p.at,
        len: p.len,
        fade_in,
        fade_out,
        ripple: Ripple::Off,
        what: p.what,
    }
}

/// What a fade call becomes: the first of a cover is all of it. One without
/// its other half stays a call, but for the picture.
fn covered(covers: &[Cover], call: usize, picture: bool) -> Becomes {
    let mine = |c: &&Cover| c.calls.contains(&Some(call));
    let Some(cover) = covers.iter().find(mine).filter(|c| c.whole || picture) else { return Becomes::Call };
    if cover.calls.iter().flatten().next() != Some(&call) {
        return Becomes::Nothing;
    }
    let len = cover.end - cover.at;
    let straight = |ticks: u32| Fade { ticks: ticks.min(len), ease: Ease::Linear };
    let what = What::Fade(Colour { colour: cover.colour, amount: Keyed::Fixed(1.0) });
    Becomes::Clip("Fade".into(), len, [straight(cover.come), straight(cover.go)], what)
}

/// An animation that goes round lasts until its actor does something else,
/// and in the picture one that ends stays at its last frame until then: the
/// level's own scenes cut there.
fn last(puts: &mut [Put], ticks: u32, picture: bool) {
    let next: Vec<Option<u32>> = (0..puts.len())
        .map(|i| {
            let p = &puts[i];
            let What::Body(Body::Animation { looped, .. }) = &p.what else { return None };
            let after = puts[i + 1..].iter().filter(|o| o.actor == p.actor && matches!(o.what, What::Body(_)));
            (*looped || picture).then(|| after.map(|o| o.at).min().unwrap_or(ticks))
        })
        .collect();
    for (p, end) in puts.iter_mut().zip(next) {
        if let Some(end) = end {
            p.len = end.saturating_sub(p.at).max(1);
        }
    }
}

/// The lens over a shot of `len` ticks from `at`: a key where it starts to
/// change and where it has.
fn lens(lenses: &[Lens], at: u32, len: u32) -> Option<Keyed<f64>> {
    let end = at + len;
    let now = |t: u32| told::lens_at(lenses, t).unwrap_or(f64::from(crate::camera::DEFAULT_FOV));
    let turns = lenses.iter().flat_map(|l| [l.tick.saturating_sub(1), l.tick, l.tick.saturating_add(l.ticks)]);
    let mut times: Vec<u32> = turns.filter(|t| at < *t && *t < end).chain([at, end]).collect();
    times.sort_unstable();
    times.dedup();
    if times.iter().all(|t| *t == end || now(*t) == now(at)) && now(end - 1) == now(at) {
        return Some(Keyed::Fixed(now(at)));
    }
    let key = |t: u32| CurveKey { at: f64::from(t - at), value: now(t), ease: Ease::Linear, before: None, after: None, split: false };
    Curve::new(times.into_iter().map(key).collect()).ok().map(Keyed::Curve)
}

fn becomes(c: &Call, piece: &SetPiece, found: &Found<'_>, line: &Timeline) -> Becomes {
    let arg = |i: usize| arg(c, i);
    // A recording's length is on its cue.
    let cue = piece.actors.iter().flat_map(|a| &a.cues).find(|k| k.tick == c.tick && k.call == c.call && k.ticks.is_some());
    let len = c.ticks.or(cue.and_then(|k| k.ticks)).unwrap_or(PUT_IN);
    let still = [Fade::default(); 2];
    let shot = || piece.shots.iter().find(|s| s.start == c.tick && s.span == c.span && s.call == c.call);
    let acts = c.args.first().is_some_and(|a| line.actor(a).is_some());
    let body = |graph, animation: String, looped, anchor| {
        Becomes::Clip(animation.clone(), len, still, What::Body(Body::Animation { graph, animation, looped, anchor }))
    };
    match c.call.as_str() {
        "cinematic_start" | "cinematic_stop" | "camera_control" | "sleep" => Becomes::Nothing,
        "camera_set" => {
            let point = arg(0);
            let known = found.level.points.iter().find(|p| p.name.eq_ignore_ascii_case(&point) && valid_name(&p.name));
            match (shot(), known) {
                (Some(shot), Some(p)) => {
                    let what = What::Camera(Camera::new(Stand::Point { point: p.name.clone() }));
                    Becomes::Clip(p.name.clone(), shot.ticks, [travels(shot.travel.unwrap_or(0)), Fade::default()], what)
                }
                _ => Becomes::Call,
            }
        }
        "camera_set_animation" | "camera_set_animation_relative" => {
            let keys = camera_of(c).and_then(|k| found.cameras.get(&k)).filter(|k| !k.is_empty());
            let (Some(shot), Some(keys)) = (shot(), keys) else { return Becomes::Call };
            // One that is played from somebody goes with them, which a
            // recorded shot does not.
            let relative = c.call.ends_with("_relative");
            let from = found.level.flags.iter().find(|f| relative && f.name.eq_ignore_ascii_case(&arg(3)) && valid_name(&f.name));
            if relative && (from.is_none() || !matches!(arg(2).as_str(), "" | "none")) {
                return Becomes::Call;
            }
            let anchor = from.map(|f| f.name.clone());
            let stand = Stand::Recorded { source: arg(1), anchor, keys: keys.clone() };
            Becomes::Clip(arg(1), shot.ticks, still, What::Camera(Camera::new(stand)))
        }
        "recording_play" if acts => {
            let recording = arg(1);
            Becomes::Clip(recording.clone(), len, still, What::Body(Body::Recording { recording }))
        }
        "custom_animation" | "custom_animation_loop" if acts => body(arg(1), arg(2), c.call.ends_with("_loop"), None),
        // In the frame of an object of the level.
        "custom_animation_relative" | "custom_animation_relative_loop" if acts => match anchor(found, &arg(4)) {
            Some(from) => body(arg(1), arg(2), c.call.ends_with("_loop"), Some(from)),
            None => Becomes::Call,
        },
        // Scenery has calls of its own, which a document has not.
        "scenery_animation_start" | "scenery_animation_start_loop" if acts && found.picture => {
            body(arg(1), arg(2), c.call.ends_with("_loop"), None)
        }
        "scenery_animation_start_relative" | "scenery_animation_start_relative_loop" if acts && found.picture => {
            match anchor(found, &arg(3)) {
                Some(from) => body(arg(1), arg(2), c.call.ends_with("_loop"), Some(from)),
                None => Becomes::Call,
            }
        }
        "sound_impulse_start" if arg(1) == "none" => {
            let sound = arg(0);
            let leaf = super::words::short_source(&sound);
            Becomes::Clip(leaf, len, still, What::Sound(Sound::new(SoundSource::Tag { sound, looped: false })))
        }
        "sound_impulse_start" | "sound_impulse_start_effect" if found.picture && line.actor(&arg(1)).is_some() => {
            let says = Says { sound: arg(0), speaker: Some(arg(1)), subtitle: String::new() };
            Becomes::Clip(super::words::short_source(&says.sound), SPOKEN, still, What::Dialogue(says))
        }
        // Without words of its own it is the level's title by that name.
        "cinematic_set_title" if valid_name(&arg(0)) => {
            let title = arg(0);
            let what = What::Title(TitleCard { title: title.clone(), text: String::new() });
            let Some(own) = found.level.title(&title) else { return Becomes::Clip(title, len, still, what) };
            let [len, come, go] = own.ticks();
            Becomes::Clip(title, len, [come, go].map(|ticks| Fade { ticks, ease: Ease::Linear }), what)
        }
        _ if c.track == super::set_piece::COUNTED || c.track == "wait" => Becomes::Nothing,
        _ => Becomes::Call,
    }
}

/// The object of the level by this name, to play an animation from.
fn anchor(found: &Found<'_>, name: &str) -> Option<Anchor> {
    let from = found.level.object(name).filter(|o| valid_name(&o.name))?;
    Some(Anchor { object: from.name.clone(), position: from.position.map(f64::from), yaw: f64::from(from.yaw) })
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
        // Its helpers' calls stay in the helpers, which it goes on calling:
        // what they do to the lens and the black bars is a shot's here.
        let (before, calls) = self.cinematic_whole(&piece);
        // Its copy needs them all, so they are read here and now.
        let cameras = self.inline(|app| app.cinematic_cameras(&piece));
        if cameras.reading {
            return Err(Refusal::Refused("The camera of its shots is still read from the disc. Try again in a moment".into()));
        }
        let lenses = told::lenses(&before, &calls);
        let found = Found { level: &level, lenses: &lenses, cameras: &cameras.keys, picture: false };
        copied(&mut doc, &piece, &source, &found)?;
        doc.watching.bars = told::bars(&before, &calls, piece.ticks / 2);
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
