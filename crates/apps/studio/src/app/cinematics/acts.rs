//! What the Cinematic screen's properties and drops do to a package
//! cinematic's timeline (docs/apps/studio/design/cinematic.md, "Tracks"): how
//! a shot comes in and moves, what it looks at and goes along with, how the
//! whole comes in and goes out, and what a thing let go on a track becomes.
//! Each reads the timeline and answers [`Change`]s; and the
//! [`App`] methods at the foot read the map or what is shown.

use std::path::{Path, PathBuf};

use ::workspace::cinematic::key_curves::{Curve, Key, nearest_turn};
use ::workspace::cinematic::timeline::{
    Actor, Body, Camera, Clip, Colour, Effect, Fade, Kind, Line, Look, Move, Shake, Sound, SoundSource, Spot, Stand, Timeline, Travel, Weapon, What,
};
use ::workspace::cinematic::{Change, Cinematic, Ease, Keyed, Point, Ripple};
use hs::cinematic::TICKS_PER_SECOND;
use path_array::ControlPoint;

use super::authored::{Edit, Pick, Template};
use super::line::{self, free_name, put, set, travels};
use super::sheet::{On, leaf};
use crate::app::art_reads::is_reading;
use crate::app::shell::Page;
use crate::app::{Action, App, CinematicAction};

type Vec3 = [f64; 3];

/// Half a second: a fade, and the camera's move into a shot, to start with.
pub const SOON: u32 = TICKS_PER_SECOND / 2;

/// How a shot comes in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Come {
    Cut,
    /// The camera goes over from the shot before.
    Moves,
    /// Down to black and up again, over the cut.
    Black,
}

impl Come {
    pub const ALL: [Come; 3] = [Come::Cut, Come::Moves, Come::Black];
    pub const WORDS: [&'static str; 3] = ["Straight cut", "Camera moves over", "Through black"];
}

/// The fade over tick `at`, if one covers it.
fn cover(line: &Timeline, at: u32) -> Option<&Clip> {
    line::clips(line, Kind::Fade).into_iter().find(|c| c.at <= at && at < c.end())
}

pub fn comes(line: &Timeline, shot: &Clip) -> Come {
    if cover(line, shot.at).is_some() {
        Come::Black
    } else if shot.fade_in.ticks > 0 {
        Come::Moves
    } else {
        Come::Cut
    }
}

/// `shot` coming in as `way` over `ticks`.
pub fn come(line: &Timeline, shot: &Clip, way: Come, ticks: u32) -> Vec<Change> {
    let mut changes = Vec::new();
    if let Some(fade) = cover(line, shot.at) {
        changes.push(Change::RemoveClips { clips: vec![fade.id], ripple: Ripple::Off });
    }
    let into = if way == Come::Moves { travels(ticks.clamp(1, shot.len.max(1))) } else { Fade::default() };
    if into != shot.fade_in {
        changes.push(fades(shot.id, Some(into), None));
    }
    if way == Come::Black {
        let from = shot.at.saturating_sub(ticks.max(1));
        let before = shot.at - from;
        changes.push(black("Through black", from, before + ticks.max(1), [before, ticks.max(1)]));
    }
    changes
}

/// A clip with another way in or out.
pub fn fades(clip: u64, fade_in: Option<Fade>, fade_out: Option<Fade>) -> Change {
    Change::SetClip { clip, name: None, mute: None, fade_in, fade_out, what: None }
}

/// A clip with other content.
pub fn with(clip: u64, what: What) -> Change {
    Change::SetClip { clip, name: None, mute: None, fade_in: None, fade_out: None, what: Some(what) }
}

fn black(name: &str, at: u32, len: u32, [comes, goes]: [u32; 2]) -> Change {
    let mut change = put(None, name, at, len, What::Fade(Colour { colour: [0.0; 3], amount: Keyed::Fixed(1.0) }));
    if let Change::AddClip { fade_in, fade_out, .. } = &mut change {
        (fade_in.ticks, fade_out.ticks) = (comes, goes);
    }
    change
}

/// The fade the whole starts from, and the one it ends in.
fn ends(line: &Timeline) -> [Option<&Clip>; 2] {
    let all = line::clips(line, Kind::Fade);
    let total = line.main.ticks();
    let first = all.iter().copied().find(|c| c.at == 0 && c.fade_in.ticks == 0 && c.fade_out.ticks > 0);
    let last = all.iter().copied().find(|c| c.end() >= total && c.fade_out.ticks == 0 && c.fade_in.ticks > 0);
    [first, last]
}

/// How long the whole takes to come in and to go, ticks.
pub fn whole(line: &Timeline) -> [u32; 2] {
    let [first, last] = ends(line);
    [first.map_or(0, |c| c.fade_out.ticks), last.map_or(0, |c| c.fade_in.ticks)]
}

/// The whole coming in (`end` 0) or going (1) over `ticks`.
pub fn set_whole(line: &Timeline, end: usize, ticks: u32) -> Vec<Change> {
    let total = line.main.ticks();
    let was = ends(line)[end.min(1)];
    let ticks = ticks.min(total);
    let mut changes = Vec::new();
    if let Some(c) = was {
        changes.push(Change::RemoveClips { clips: vec![c.id], ripple: Ripple::Off });
    }
    if ticks > 0 {
        changes.push(match end {
            0 => black("Comes in", 0, ticks, [0, ticks]),
            _ => black("Goes out", total - ticks, ticks, [ticks, 0]),
        });
    }
    changes
}

/// What a shot's camera does while it lasts.
#[derive(Clone, Debug, PartialEq)]
pub enum Moves {
    Still,
    /// To a camera point, by name.
    To(String),
    /// As its keys say.
    Keys,
    Path,
    Recorded,
    /// Along with somebody.
    With(String),
}

fn same(a: Vec3, b: Vec3) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3)
}

fn point_at(doc: &Cinematic, at: Vec3) -> Option<&Point> {
    doc.points.iter().find(|p| same(p.position.map(f64::from), at))
}

pub fn moves(doc: &Cinematic, camera: &Camera) -> Moves {
    match &camera.stand {
        Stand::Point { .. } => Moves::Still,
        Stand::Path(_) => Moves::Path,
        Stand::Recorded { .. } => Moves::Recorded,
        Stand::With { actor, .. } => Moves::With(actor.clone()),
        Stand::Keys { position, turn } => match (position.curve(), turn.is_keyed()) {
            (None, false) => Moves::Still,
            (Some(c), _) if c.keys().len() == 2 => {
                let last = c.keys()[1].value;
                point_at(doc, last).map_or(Moves::Keys, |p| Moves::To(p.name.clone()))
            }
            _ => Moves::Keys,
        },
    }
}

/// Where a shot's camera is when it starts, and the way that turns it.
fn first(doc: &Cinematic, clip: &Clip, camera: &Camera) -> Result<(Vec3, Vec3), String> {
    match &camera.stand {
        Stand::Point { point } => {
            let p = doc.points.iter().find(|p| p.name.eq_ignore_ascii_case(point)).ok_or_else(|| format!("no camera point {point:?}"))?;
            Ok((p.position.map(f64::from), p.orientation.map(f64::from)))
        }
        Stand::Keys { position, turn } => Ok((position.at(clip.from), turn.at(clip.from))),
        _ => seen(doc, f64::from(clip.at)).ok_or_else(|| "nothing says where its camera is".to_owned()),
    }
}

/// Where the camera of `doc` is at a tick, and how it is turned.
pub fn seen(doc: &Cinematic, tick: f64) -> Option<(Vec3, Vec3)> {
    let view = ::workspace::cinematic::Player::new(doc).ok()?.at(tick).camera?;
    Some((view.position, view.turn))
}

fn near(from: Vec3, to: Vec3) -> Vec3 {
    std::array::from_fn(|i| nearest_turn(from[i], to[i], std::f64::consts::TAU))
}

/// A camera that stands still at a place: on the point there, if there is
/// one.
fn still(doc: &Cinematic, at: Vec3, turn: Vec3) -> Stand {
    match point_at(doc, at) {
        Some(p) if same(near(turn, p.orientation.map(f64::from)), turn) => Stand::Point { point: p.name.clone() },
        _ => Stand::Keys { position: Keyed::Fixed(at), turn: Keyed::Fixed(turn) },
    }
}

/// `clip`'s camera going from where it starts to point `to` while the shot
/// lasts, or standing still.
pub fn go(doc: &Cinematic, clip: &Clip, to: Option<&str>) -> Result<Change, String> {
    let What::Camera(camera) = &clip.what else { return Err("that is no shot".into()) };
    let (at, turn) = first(doc, clip, camera)?;
    let stand = match to {
        None => still(doc, at, turn),
        Some(name) => {
            let p = doc.points.iter().find(|p| p.name.eq_ignore_ascii_case(name)).ok_or_else(|| format!("no camera point {name:?}"))?;
            let ease = ease(camera).unwrap_or(Ease::EaseInOut);
            let ends = [clip.from, clip.content(f64::from(clip.end()))];
            let curve = |a: Vec3, b: Vec3| {
                Curve::new(vec![Key::eased(ends[0], a, ease), Key::eased(ends[1], b, ease)]).map(Keyed::Curve).map_err(|e| e.to_string())
            };
            Stand::Keys { position: curve(at, p.position.map(f64::from))?, turn: curve(turn, near(turn, p.orientation.map(f64::from)))? }
        }
    };
    Ok(with(clip.id, What::Camera(Camera { stand, ..camera.clone() })))
}

/// How a camera that moves sets off and arrives.
pub fn ease(camera: &Camera) -> Option<Ease> {
    match &camera.stand {
        Stand::Keys { position, .. } => position.curve()?.keys().first().map(|k| k.ease),
        Stand::Path(t) => t.along.curve()?.keys().first().map(|k| k.ease),
        _ => None,
    }
}

/// The same moves with another ease.
pub fn set_ease(clip: &Clip, ease: Ease) -> Option<Change> {
    let What::Camera(camera) = &clip.what else { return None };
    let mut camera = camera.clone();
    fn all<V: ::workspace::cinematic::key_curves::Value>(v: &mut Keyed<V>, ease: Ease) {
        if let Some(c) = v.curve_mut() {
            for i in 0..c.keys().len() {
                c.set_ease(i, ease);
            }
        }
    }
    match &mut camera.stand {
        Stand::Keys { position, turn } => {
            all(position, ease);
            all(turn, ease);
        }
        Stand::Path(t) => all(&mut t.along, ease),
        _ => return None,
    }
    Some(with(clip.id, What::Camera(camera)))
}

/// `clip`'s camera keeping its distance from `actor` as it is at the shot's
/// start, or standing still there.
pub fn follow(doc: &Cinematic, clip: &Clip, actor: Option<&str>) -> Result<Change, String> {
    let What::Camera(camera) = &clip.what else { return Err("that is no shot".into()) };
    let (at, turn) = first(doc, clip, camera)?;
    let stand = match actor {
        None => still(doc, at, turn),
        Some(actor) => {
            let player = ::workspace::cinematic::Player::new(doc)?;
            let (them, _) = player.place_of(actor, f64::from(clip.at)).ok_or_else(|| format!("nobody is called {actor:?}"))?;
            Stand::With { actor: actor.to_owned(), offset: std::array::from_fn(|i| at[i] - them[i]), turn }
        }
    };
    Ok(with(clip.id, What::Camera(Camera { stand, ..camera.clone() })))
}

/// A full shake: how far it moves, how far it turns and how often.
const SHAKES: [f64; 3] = [0.1, 0.05, 6.0];

/// How much a shot shakes, percent.
pub fn shakes(camera: &Camera, time: f64) -> f64 {
    camera.shake.as_ref().map_or(0.0, |s| s.shift.at(time) / SHAKES[0] * 100.0)
}

pub fn shake(percent: f64) -> Option<Shake> {
    let much = (percent / 100.0).clamp(0.0, 4.0);
    (much > 0.0).then(|| Shake { shift: Keyed::Fixed(SHAKES[0] * much), turn: Keyed::Fixed(SHAKES[1] * much), rate: SHAKES[2], seed: 0 })
}

/// What taking hold of the picture does to the shot at a tick, and why
/// nothing when it can't be taken.
#[derive(Clone, Debug, PartialEq)]
pub enum Hand {
    /// Moves camera point `index`.
    Point(usize),
    /// Moves the shot's own camera.
    Clip(u64),
    Off(&'static str),
}

pub fn hand(doc: &Cinematic, line: &Timeline, tick: u32) -> Hand {
    let Some(clip) = line::shot_at(line, tick) else { return Hand::Off("There is no shot here") };
    let What::Camera(camera) = &clip.what else { return Hand::Off("There is no shot here") };
    if line.main.track_of(clip.id).is_ok_and(|t| line.main.is_locked(t.id)) {
        return Hand::Off("Its track is locked");
    }
    if tick < clip.at + clip.fade_in.ticks {
        return Hand::Off("The camera is on its way over from the shot before. Go to where it has arrived");
    }
    match &camera.stand {
        Stand::Point { point } => match doc.points.iter().position(|p| p.name.eq_ignore_ascii_case(point)) {
            Some(i) => Hand::Point(i),
            None => Hand::Off("Its camera point is missing. Pick another"),
        },
        Stand::Keys { .. } | Stand::With { .. } => Hand::Clip(clip.id),
        Stand::Path(_) => Hand::Off("The camera is on a path. Move the path's points"),
        Stand::Recorded { .. } => Hand::Off("This camera is a recording: it is as it was made"),
    }
}

/// The view of the shot at `tick` moved to `position` and turned to
/// `turn` (yaw, pitch and roll).
pub fn moved(doc: &Cinematic, line: &Timeline, tick: u32, position: [f32; 3], turn: [f32; 3]) -> Option<Edit> {
    let looks = |c: &Camera| c.look.is_some();
    match hand(doc, line, tick) {
        Hand::Off(_) => None,
        Hand::Point(index) => {
            let shot = line::shot_at(line, tick)?;
            let held = matches!(&shot.what, What::Camera(c) if looks(c));
            Some(Edit::PointSet { index, position: Some(position), orientation: (!held).then_some(turn) })
        }
        Hand::Clip(id) => {
            let clip = line.main.clip(id).ok()?;
            let What::Camera(camera) = &clip.what else { return None };
            let (position, turn) = (position.map(f64::from), turn.map(f64::from));
            Some(Edit::Line(match &camera.stand {
                Stand::With { actor, offset, turn: was } => {
                    let (at, _) = seen(doc, f64::from(tick))?;
                    let offset = std::array::from_fn(|i| offset[i] + position[i] - at[i]);
                    let turn = if looks(camera) { *was } else { near(*was, turn) };
                    let stand = Stand::With { actor: actor.clone(), offset, turn };
                    vec![with(id, What::Camera(Camera { stand, ..camera.clone() }))]
                }
                Stand::Keys { turn: was, .. } => {
                    let was = was.at(clip.content(f64::from(tick)));
                    let one = |prop: &str, value: Vec3| Change::SetProp { clip: id, prop: prop.into(), at: tick, value: value.to_vec(), key: false, ease: None };
                    let mut changes = vec![one("position", position)];
                    if !looks(camera) {
                        changes.push(one("turn", near(was, turn)));
                    }
                    changes
                }
                _ => return None,
            }))
        }
    }
}

/// Something let go on the timeline or in the picture.
#[derive(Clone, Copy, Debug)]
pub struct Thing<'a> {
    pub class: &'a str,
    pub path: &'a str,
    /// The row it was let go on.
    pub on: Option<&'a On>,
    pub at: u32,
    /// How long it is by itself, ticks.
    pub ticks: Option<u32>,
    /// Where it goes in the level.
    pub place: Option<Vec3>,
}

/// Whether a tag of class `class` can play a part.
pub fn acts(class: &str) -> bool {
    matches!(class.trim(), "bipd" | "vehi" | "scen" | "bloc" | "mach" | "ctrl" | "eqip")
}

/// A name of the cast nobody has, from a tag's.
fn stage_name(line: &Timeline, path: &str) -> String {
    let stem: String = leaf(path).chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).take(20).collect();
    let taken = |n: &str| line.cast.iter().any(|a| a.name.eq_ignore_ascii_case(n) || a.object.eq_ignore_ascii_case(n));
    if !taken(&stem) {
        return stem;
    }
    (2..).map(|i| format!("{stem}_{i}")).find(|n| !taken(n)).unwrap_or(stem)
}

/// What `thing` does there, in words for the pointer, and the changes that do it.
/// The error says what to do instead.
pub fn dropped(line: &Timeline, thing: Thing<'_>) -> Result<(String, Vec<Change>), String> {
    let Thing { class, path, on, at, ticks, place } = thing;
    let name = leaf(path).to_owned();
    let who = match on {
        Some(On::Actor(_, name)) => Some(name.clone()),
        Some(On::Track(id)) => line.main.track(*id).ok().and_then(|t| t.actor.clone()),
        _ => None,
    };
    let len = ticks.unwrap_or(line::PUT_IN).max(1);
    let one = |what: What, actor: Option<String>| {
        let mut change = put(None, &name, at, len, what);
        if let Change::AddClip { actor: a, .. } = &mut change {
            *a = actor;
        }
        vec![change]
    };
    Ok(match class.trim() {
        "snd!" => match who {
            Some(who) => {
                let what = What::Dialogue(Line { sound: path.to_owned(), speaker: Some(who.clone()), subtitle: String::new() });
                (format!("{who} says {name}"), one(what, Some(who)))
            }
            None => (format!("Plays {name}"), one(What::Sound(Sound::new(SoundSource::Tag { sound: path.to_owned(), looped: false })), None)),
        },
        "lsnd" => (format!("Plays {name} until its bar ends"), one(What::Sound(Sound::new(SoundSource::Tag { sound: path.to_owned(), looped: true })), None)),
        "effe" => {
            let spot = match (&who, place) {
                (Some(who), _) => Spot::Actor { actor: who.clone(), marker: String::new() },
                (None, Some(place)) => Spot::Place { position: Keyed::Fixed(place), turn: Keyed::Fixed([0.0; 3]) },
                (None, None) => return Err("Drop an effect on somebody, or in the picture".into()),
            };
            (format!("Starts {name} here"), one(What::Effect(Effect { effect: path.to_owned(), spot }), None))
        }
        "weap" => match who {
            Some(who) => (format!("{who} holds {name}"), one(What::Weapon(Weapon { weapon: Some(path.to_owned()) }), Some(who))),
            None => return Err("Drop a weapon on whoever holds it".into()),
        },
        class if acts(class) => {
            let tag = Some(format!("{class}:{path}"));
            match who.as_deref().and_then(|w| line.actor(w)) {
                Some(was) => {
                    let to = Actor { tag, object: if was.tag.is_some() { was.object.clone() } else { stage_name(line, path) }, ..was.clone() };
                    (format!("{name} plays {}", was.name), vec![Change::SetActor { actor: was.name.clone(), to }])
                }
                None => {
                    let place = place.ok_or_else(|| "Drop it on the ground in the picture to say where it stands".to_owned())?;
                    let name = stage_name(line, path);
                    let actor = Actor { name: name.clone(), object: name.clone(), tag, position: place, yaw: 0.0 };
                    (format!("{name} is in it"), vec![Change::AddActor { actor }])
                }
            }
        }
        _ => return Err("A cinematic takes people, things, sounds, effects and weapons".into()),
    })
}

/// Somebody of the level, by the name its scripts have for them.
pub fn cast(line: &Timeline, object: &str, position: Vec3, yaw: f64) -> Result<Change, String> {
    if line.cast.iter().any(|a| a.object.eq_ignore_ascii_case(object)) {
        return Err(format!("{object} is in it already"));
    }
    Ok(Change::AddActor { actor: Actor { name: stage_name(line, object), object: object.to_owned(), tag: None, position, yaw } })
}

/// A title on the screen at `at`.
pub fn title(doc: &Cinematic, line: &Timeline, at: u32) -> Change {
    let name = free_name(doc, line, "title");
    let card = ::workspace::cinematic::timeline::TitleCard { title: name.clone(), text: "A title".into() };
    let mut change = put(None, &name, at, line::PUT_IN, What::Title(card));
    if let Change::AddClip { fade_in, fade_out, .. } = &mut change {
        (fade_in.ticks, fade_out.ticks) = (SOON, SOON);
    }
    change
}

/// Something for `actor` to do: `animation` of `graph`.
pub fn animation(actor: &str, graph: &str, animation: &str, at: u32, frames: u32) -> Change {
    let what = What::Body(Body::Animation { graph: graph.to_owned(), animation: animation.to_owned(), looped: false, anchor: None });
    let mut change = put(None, animation, at, frames.max(1), what);
    if let Change::AddClip { actor: a, .. } = &mut change {
        *a = Some(actor.to_owned());
    }
    change
}

/// How far somebody walks in a second, world units.
const WALK: f64 = 1.2;

/// `actor` walking from where they are at `at` to mark `flag`, straight
/// there at a walk.
pub fn walk(doc: &Cinematic, actor: &str, flag: &str, at: u32) -> Result<Change, String> {
    let to = doc.flags.iter().find(|f| f.name.eq_ignore_ascii_case(flag)).ok_or_else(|| format!("no mark {flag:?}"))?;
    let to = to.position.map(f64::from);
    let (from, _) = ::workspace::cinematic::Player::new(doc)?.place_of(actor, f64::from(at)).ok_or_else(|| format!("{actor:?} is not in it"))?;
    let way: Vec3 = std::array::from_fn(|i| to[i] - from[i]);
    let far = way.iter().map(|v| v * v).sum::<f64>().sqrt();
    if far < 0.05 {
        return Err(format!("{actor} is at {flag} already"));
    }
    let len = ((far / WALK * f64::from(TICKS_PER_SECOND)).round() as u32).max(1);
    let third = way.map(|v| v / 3.0);
    let along = Curve::new(vec![Key::eased(0.0, 0.0, Ease::Linear), Key::eased(f64::from(len), 1.0, Ease::Linear)]).map_err(|e| e.to_string())?;
    let travel = Travel { path: vec![ControlPoint::smooth(from, third), ControlPoint::smooth(to, third)], along: Keyed::Curve(along) };
    let mut change = put(None, &format!("to {flag}"), at, len, What::Move(Move { travel, yaw: None }));
    if let Change::AddClip { actor: a, .. } = &mut change {
        *a = Some(actor.to_owned());
    }
    Ok(change)
}

/// A shot's lens at `tick`: a key where it has keys, and all of it where it
/// has none.
pub fn lens(clip: &Clip, tick: u32, degrees: f64) -> Option<Change> {
    let What::Camera(camera) = &clip.what else { return None };
    Some(match &camera.fov {
        Some(_) => set_at(clip.id, "fov", tick.clamp(clip.at, clip.end()), vec![degrees], false),
        None => with(clip.id, What::Camera(Camera { fov: Some(Keyed::Fixed(degrees)), ..camera.clone() })),
    })
}

fn set_at(clip: u64, prop: &str, at: u32, value: Vec<f64>, key: bool) -> Change {
    Change::SetProp { clip, prop: prop.into(), at, value, key, ease: None }
}

/// A key at `tick` on everything of `clip` that can have keys, as it is
/// there. A shot on a camera point gets a place of its own first, so its
/// keys move no other shot.
pub fn key_here(doc: &Cinematic, clip: &Clip, tick: u32) -> Result<Vec<Change>, String> {
    let tick = tick.clamp(clip.at, clip.end());
    let mut clip = clip.clone();
    let mut changes = Vec::new();
    if let What::Camera(camera) = &clip.what
        && matches!(camera.stand, Stand::Point { .. })
    {
        let (position, turn) = first(doc, &clip, camera)?;
        let stand = Stand::Keys { position: Keyed::Fixed(position), turn: Keyed::Fixed(turn) };
        clip.what = What::Camera(Camera { stand, ..camera.clone() });
        changes.push(with(clip.id, clip.what.clone()));
    }
    let content = clip.content(f64::from(tick));
    changes.extend(clip.what.props().into_iter().map(|(prop, v)| set_at(clip.id, prop, tick, v.value(content), true)));
    if changes.is_empty() { Err(format!("nothing in {:?} can have keys", clip.name)) } else { Ok(changes) }
}

/// A key at `tick` for `prop` of whatever clip of `track` is there: at
/// `value`, or as it is.
pub fn key_on(line: &Timeline, track: u64, prop: &str, tick: u32, value: Option<f64>) -> Result<Vec<Change>, String> {
    let track = line.main.track(track)?;
    let clip = track.clips.iter().rev().find(|c| c.at <= tick && tick <= c.end()).ok_or("there is no clip here to put a key on")?;
    let mut changes = Vec::new();
    let now = match clip.what.props().iter().find(|(p, _)| *p == prop) {
        Some((_, v)) => v.value(clip.content(f64::from(tick))),
        None if prop == "fov" => {
            let usual = f64::from(crate::camera::DEFAULT_FOV);
            changes.extend(lens(clip, tick, usual));
            vec![usual]
        }
        None => return Err(format!("{:?} has none of that", clip.name)),
    };
    let value = match value {
        Some(v) if now.len() == 1 => vec![v],
        _ => now,
    };
    changes.push(set_at(clip.id, prop, tick, value, true));
    Ok(changes)
}

/// A shot from camera point `point`, with what is there or later moved
/// along.
pub fn shot_from(point: &str, at: u32) -> Change {
    let mut change = put(None, point, at, line::PUT_IN, What::Camera(Camera::new(Stand::Point { point: point.to_owned() })));
    if let Change::AddClip { ripple, .. } = &mut change {
        *ripple = Ripple::Tracks;
    }
    change
}

/// `look`, or nothing to look at.
pub fn look(clip: &Clip, look: Option<Look>) -> Option<Change> {
    let What::Camera(camera) = &clip.what else { return None };
    Some(with(clip.id, What::Camera(Camera { look, ..camera.clone() })))
}

/// The clips that meet at the start of `clip` on its track: the one before,
/// for a line between two that moves both.
pub fn before(line: &Timeline, clip: &Clip) -> Option<u64> {
    let track = line.main.track_of(clip.id).ok()?;
    track.clips.iter().find(|c| c.id != clip.id && c.end() == clip.at).map(|c| c.id)
}

/// The clip that starts where `clip` ends on its track.
pub fn after(line: &Timeline, clip: &Clip) -> Option<u64> {
    let track = line.main.track_of(clip.id).ok()?;
    track.clips.iter().find(|c| c.id != clip.id && c.at == clip.end()).map(|c| c.id)
}

/// `clip` as long as `ticks`, with what is after it moved along.
pub fn lasts(clip: &Clip, ticks: u32) -> Change {
    Change::Trim { clip: clip.id, edge: ::workspace::cinematic::Edge::End, to: clip.at + ticks.max(1), ripple: Ripple::Tracks }
}

/// A clip by another name.
pub fn called(clip: u64, name: &str) -> Change {
    let mut change = set(clip);
    if let Change::SetClip { name: n, .. } = &mut change {
        *n = Some(name.to_owned());
    }
    change
}

/// A sound, for its bar.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Heard {
    pub ticks: u32,
    /// How loud over its length, 0 to 1. Empty when it did not decode.
    pub wave: Vec<f32>,
    /// The wave is still read from the disc: ask again.
    pub reading: bool,
}

/// The parts of a wave a second: enough for a bar across the screen.
const WAVE: usize = 60;

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// A title for a new cinematic that no other has.
    pub fn cinematic_free_title(&self) -> String {
        let docs = &self.cinematics.authored.docs;
        let taken = |name: &str| docs.iter().any(|d| d.title.eq_ignore_ascii_case(name));
        (1..).map(|n| if n == 1 { "Cinematic".to_owned() } else { format!("Cinematic {n}") }).find(|n| !taken(n)).unwrap_or_default()
    }

    /// What puts the camera of the JMA `file` in as a shot, in place at the
    /// mark that is picked. A new cinematic takes it when none of the
    /// package's is shown, or with `new`.
    pub fn cinematic_bring(&self, file: PathBuf, new: bool) -> Vec<Action> {
        let tool = &self.cinematics;
        let shown = tool.shown_authored().filter(|_| !new);
        let made = CinematicAction::New { title: self.cinematic_free_title(), template: Template::Empty };
        let anchor = shown.and_then(|i| match tool.authored.picked? {
            Pick::Flag(flag) => Some(tool.authored.docs.get(i)?.flags.get(flag)?.name.clone()),
            _ => None,
        });
        let asked = shown.is_none().then_some(made).into_iter().chain([CinematicAction::ImportShot { file, anchor }]);
        asked.map(Action::Cinematic).collect()
    }

    /// The same for a file dropped on the window: none for another kind of
    /// file, or while the Cinematic is not in front.
    pub fn cinematic_file_drop(&self, file: &Path) -> Option<Vec<Action>> {
        let camera = file.extension().is_some_and(|e| e.eq_ignore_ascii_case("jma"));
        let here = self.front_page() == Page::Cinematics && self.session.is_open();
        (camera && here).then(|| self.cinematic_bring(file.to_owned(), false))
    }

    /// How long the first permutation of `snd!` `path` is, and its wave.
    /// Decodes it: keep the answer once it isn't `reading`.
    pub fn cinematic_heard(&mut self, path: &str) -> Option<Heard> {
        match self.cinematic_sound(path) {
            Ok(clip) => {
                let ms = clip.duration_ms();
                let parts = (ms as usize * WAVE / 1000).clamp(8, 4000);
                let wave = crate::app::audition::envelope(&clip.pcm, parts).into_iter().map(|v| f32::from(v) / 255.0).collect();
                Some(Heard { ticks: ticks_of(ms), wave, reading: false })
            }
            // Its header says how long it is, without the game's codec.
            Err(why) => {
                let id = crate::app::audition::sound_named(self.shown_tags(), path)?;
                let ms = self.sound_info(id).ok()?.max_play_time_ms;
                let reading = is_reading(&why);
                (ms > 0 || reading).then(|| Heard { ticks: ticks_of(u64::from(ms)), wave: Vec::new(), reading })
            }
        }
    }

    /// The animations of graph `path` and how many ticks each is, by name.
    /// Reads the map: ask once and keep the answer.
    pub fn cinematic_animations(&self, path: &str) -> Result<Vec<(String, u32)>, String> {
        let mut map = self.session.source().ok_or("open a level first")?.open().map_err(|e| e.to_string())?;
        let id = map
            .tags()
            .iter()
            .find(|t| t.group.0 == *b"jmad" && t.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(path)))
            .map(|t| t.id)
            .ok_or_else(|| format!("the level has no animations {path:?}"))?;
        let graph = tags::anim::AnimationGraph::read(&mut map, id).map_err(|e| e.to_string())?;
        let strings = map.strings();
        let mut all: Vec<(String, u32)> = graph
            .animations
            .iter()
            .filter_map(|a| Some((a.name.resolve(strings).ok().flatten()?.to_owned(), u32::try_from(a.frame_count).ok()?)))
            .collect();
        all.sort();
        all.dedup();
        Ok(all)
    }

    /// The object `actor` is, as `bipd:path`.
    pub(super) fn cinematic_object_of(&self, actor: &Actor) -> Option<String> {
        if let Some(tag) = &actor.tag {
            return Some(tag.clone());
        }
        let placed = || {
            let (block, index) = self.cinematic_placement_named(&actor.object)?;
            self.session.markers().iter().find(|m| m.block == block && m.index == index)?.object
        };
        // The editor's placements have no people among them.
        let object = placed().or_else(|| self.cinematics.level()?.object(&actor.object)?.object)?;
        let tag = self.shown_tags().tag(object)?;
        let class = tags::defs::fourcc_text(tag.group);
        acts(&class).then(|| format!("{class}:{}", tag.name))
    }

    /// The path of the animation graph the model of `actor` has.
    pub fn cinematic_graph_of(&mut self, actor: &Actor) -> Option<String> {
        self.sync_tags();
        let tag = self.cinematic_object_of(actor)?;
        let object = crate::app::tag_api::find_tag(self.shown_tags(), &tag)?;
        let graph = self.face_graph(object).ok()?;
        self.shown_tags().tag(graph).map(|t| t.name.clone())
    }
}

fn ticks_of(ms: u64) -> u32 {
    u32::try_from((ms * u64::from(TICKS_PER_SECOND)).div_ceil(1000)).unwrap_or(u32::MAX).max(1)
}

#[cfg(test)]
#[path = "acts_tests.rs"]
mod tests;
