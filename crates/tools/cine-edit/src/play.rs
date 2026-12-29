//! The picture at any time.
//!
//! A [`Player`] lays every sequence out on the main one's time once, then
//! answers for a time by looking at the clips there. Nothing carries over
//! from one answer to the next.

use std::collections::BTreeMap;

use key_curves::mouth::{Amounts, Shape};
use key_curves::nearest_turn;
use serde::Serialize;

use crate::doc::{Cinematic, Flag, Point};
use crate::shake::noise;
use crate::timeline::{
    Actor, Body, Camera, Clip, Face, Fade, Kind, Look, MAIN, RATE, SoundSource, Spot, Stand,
    Timeline, Vec3, What,
};

/// The most clips the main sequence comes to with every nested one laid out.
const CLIPS_MAX: usize = 20_000;
/// How deep a sequence can be inside others.
const DEPTH: usize = 8;
const TURN: f64 = std::f64::consts::TAU;

/// Everything at one time.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Frame {
    /// Nothing until the first shot starts. After a shot, the camera stays
    /// where it left it.
    pub camera: Option<View>,
    /// The cast, in its order.
    pub actors: Vec<Acting>,
    pub lines: Vec<Said>,
    pub sounds: Vec<Heard>,
    pub lights: Vec<Lit>,
    pub effects: Vec<Spawned>,
    pub titles: Vec<Shown>,
    /// The colours over the picture, the lowest first.
    pub fades: Vec<Covered>,
    /// Hours. Nothing until a clip sets it.
    pub hour: Option<f64>,
}

/// What the camera sees from.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct View {
    /// The clip it comes from.
    pub clip: u64,
    pub position: Vec3,
    /// Yaw, pitch and roll, radians.
    pub turn: Vec3,
    /// Degrees across. Without it, the game's own.
    pub fov: Option<f64>,
    /// The distance that is sharp, and how soft the rest is.
    pub focus: Option<[f64; 2]>,
}

/// What one of the cast is doing.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Acting {
    pub actor: String,
    pub position: Vec3,
    pub yaw: f64,
    /// More than one while they blend.
    pub body: Vec<Posed>,
    /// How much of each shape the mouth makes. Nothing when no clip says,
    /// and the line's own lip sync moves it.
    pub mouth: Option<Amounts>,
    pub expression: Option<String>,
    /// Nothing when no clip says, and `Some(None)` for empty hands.
    pub weapon: Option<Option<String>>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Posed {
    pub clip: u64,
    pub body: Body,
    /// Ticks into the animation or the recording.
    pub time: f64,
    /// 0 to 1.
    pub weight: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Said {
    pub clip: u64,
    pub sound: String,
    pub speaker: Option<String>,
    pub subtitle: String,
    pub time: f64,
    pub gain: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Heard {
    pub clip: u64,
    pub source: SoundSource,
    /// Ticks into it.
    pub time: f64,
    pub volume_db: f64,
    /// Its fades, to multiply by.
    pub gain: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Lit {
    pub clip: u64,
    pub place: Placed,
    pub colour: Vec3,
    /// With its fades.
    pub brightness: f64,
    pub reach: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Spawned {
    pub clip: u64,
    pub effect: String,
    pub place: Placed,
    /// Ticks since it started.
    pub time: f64,
    pub weight: f64,
}

/// Where a light or an effect is.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Placed {
    /// The actor it is on, and the marker. The place is then the actor's,
    /// for whoever has no model to ask for the marker.
    pub on: Option<(String, String)>,
    pub position: Vec3,
    pub turn: Vec3,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Shown {
    pub clip: u64,
    pub title: String,
    pub text: String,
    /// 0 to 1.
    pub opacity: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Covered {
    pub clip: u64,
    pub colour: Vec3,
    /// 0 to 1.
    pub amount: f64,
}

/// A line or a sound of the map as the timeline has it, for whoever plays
/// it aloud ([`Player::audible`]). Times are ticks.
#[derive(Clone, Debug, PartialEq)]
pub struct Audible {
    pub clip: u64,
    /// The `snd!` tag.
    pub sound: String,
    /// When it starts, and when it has stopped.
    pub from: f64,
    pub to: f64,
    /// How far into the sound it starts, and how much of it goes by a tick.
    pub begins: f64,
    pub speed: f64,
    /// To multiply by, with its fades and its volume: one for each tick
    /// from its start, and one for the end.
    pub gain: Vec<f32>,
}

impl Audible {
    /// How loud it is at a time, between two ticks as well.
    pub fn gain_at(&self, t: f64) -> f32 {
        let at = (t - self.from).max(0.0);
        let get = |i: usize| self.gain.get(i).or(self.gain.last()).copied();
        let (a, b) = (get(at as usize), get(at as usize + 1));
        let (a, b) = (a.unwrap_or(0.0), b.unwrap_or(0.0));
        a + (b - a) * at.fract() as f32
    }
}

/// A clip laid out on the main sequence's time.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Flat {
    pub clip: Clip,
    pub kind: Kind,
    pub actor: Option<String>,
    /// Its track's row, counted down through nested sequences.
    pub row: usize,
    /// From here up to here it shows, in main ticks.
    pub start: f64,
    pub end: f64,
    /// Where its first tick is, which may be before `start` when a nested
    /// sequence starts part way in.
    pub origin: f64,
    /// Main ticks a tick of its own track.
    pub scale: f64,
}

impl Flat {
    /// Ticks since the clip's own start.
    fn local(&self, t: f64) -> f64 {
        (t - self.origin) / self.scale
    }

    /// The content time at a main time.
    pub fn content(&self, t: f64) -> f64 {
        self.clip.from + self.local(t) * self.clip.speed
    }

    pub(crate) fn shows(&self, t: f64) -> bool {
        t >= self.start && t < self.end
    }

    /// Its fades at a time, 0 to 1.
    pub fn weight(&self, t: f64) -> f64 {
        let at = self.local(t);
        part(self.clip.fade_in, at) * part(self.clip.fade_out, f64::from(self.clip.len) - at)
    }
}

/// How far a fade has come, `at` ticks in.
fn part(fade: Fade, at: f64) -> f64 {
    if fade.ticks == 0 || at >= f64::from(fade.ticks) {
        1.0
    } else {
        fade.ease.of(at / f64::from(fade.ticks))
    }
}

/// A sequence's own time on the main one's: tick 0 is at `zero`, and it
/// shows from `start` up to `end`.
#[derive(Clone, Copy)]
struct Window {
    zero: f64,
    scale: f64,
    start: f64,
    end: f64,
}

/// Every clip that plays, on the main sequence's time, by start and then
/// by row.
pub(crate) fn flatten(line: &Timeline) -> Result<Vec<Flat>, String> {
    let mut flat = Vec::new();
    let end = f64::from(line.main.ticks());
    let mut row = 0;
    lay(
        line,
        MAIN,
        Window {
            zero: 0.0,
            scale: 1.0,
            start: 0.0,
            end,
        },
        &mut Vec::new(),
        &mut row,
        &mut flat,
    )?;
    flat.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.row.cmp(&b.row)));
    Ok(flat)
}

fn lay<'a>(
    line: &'a Timeline,
    name: &'a str,
    window: Window,
    inside: &mut Vec<&'a str>,
    row: &mut usize,
    flat: &mut Vec<Flat>,
) -> Result<(), String> {
    if inside.contains(&name) {
        return Err(format!("sequence {name:?} is inside itself"));
    }
    if inside.len() > DEPTH {
        return Err(format!("sequence {name:?} is more than {DEPTH} deep"));
    }
    let sequence = line.sequence(name)?;
    *row += 1;
    if *row > CLIPS_MAX {
        return Err(format!(
            "more than {CLIPS_MAX} tracks, with the nested ones"
        ));
    }
    inside.push(name);
    for track in &sequence.tracks {
        *row += 1;
        let on_row = *row;
        let plays = sequence.plays(track.id);
        for clip in &track.clips {
            let origin = window.zero + f64::from(clip.at) * window.scale;
            let start = origin.max(window.start);
            let end = (window.zero + f64::from(clip.end()) * window.scale).min(window.end);
            if let What::Sequence(nested) = &clip.what {
                // Laid out even when it doesn't show, so a bad one is found.
                let scale = window.scale / clip.speed;
                let zero = origin - clip.from * scale;
                let length = f64::from(line.sequence(&nested.sequence)?.ticks());
                let within = Window {
                    zero,
                    scale,
                    start: start.max(zero),
                    end: end.min(zero + length * scale),
                };
                let count = flat.len();
                lay(line, &nested.sequence, within, inside, row, flat)?;
                if !plays || clip.mute {
                    flat.truncate(count);
                }
            } else if plays && !clip.mute && start < end {
                flat.push(Flat {
                    clip: clip.clone(),
                    kind: track.kind,
                    actor: sequence.actor_of(track.id).map(str::to_owned),
                    row: on_row,
                    start,
                    end,
                    origin,
                    scale: window.scale,
                });
            }
            if flat.len() > CLIPS_MAX {
                return Err(format!("more than {CLIPS_MAX} clips, with the nested ones"));
            }
        }
    }
    inside.pop();
    Ok(())
}

/// A cinematic ready to be asked for any time. Make another after an edit.
#[derive(Clone, Debug)]
pub struct Player {
    ticks: u32,
    cast: Vec<Actor>,
    points: Vec<Point>,
    flags: Vec<Flag>,
    flat: Vec<Flat>,
    /// Each camera row's clips, by start, as places in `flat`.
    cameras: BTreeMap<usize, Vec<usize>>,
    /// The path each clip follows, by its id.
    paths: BTreeMap<u64, path_array::Curve>,
}

impl Player {
    pub fn new(doc: &Cinematic) -> Result<Self, String> {
        let line = doc.to_timeline();
        let flat = flatten(&line)?;
        let mut paths = BTreeMap::new();
        let mut cameras: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (i, f) in flat.iter().enumerate() {
            if let Some(path) = f.clip.what.path()
                && !paths.contains_key(&f.clip.id)
            {
                let curve = path_array::Curve::new(path, false)
                    .map_err(|e| format!("clip {:?}: {e}", f.clip.name))?;
                paths.insert(f.clip.id, curve);
            }
            if f.kind == Kind::Camera {
                cameras.entry(f.row).or_default().push(i);
            }
        }
        Ok(Self {
            ticks: line.main.ticks(),
            cast: line.cast,
            points: doc.points.clone(),
            flags: doc.flags.clone(),
            flat,
            cameras,
            paths,
        })
    }

    /// How long it is.
    pub fn ticks(&self) -> u32 {
        self.ticks
    }

    pub(crate) fn flat(&self) -> &[Flat] {
        &self.flat
    }

    pub(crate) fn cast(&self) -> &[Actor] {
        &self.cast
    }

    /// Whether a clip that plays is `actor`'s. A build makes them at the start.
    pub fn acts(&self, actor: &str) -> bool {
        self.flat.iter().any(|f| f.actor.as_deref() == Some(actor))
    }

    /// The script calls that playing from `from` to `to` passes, in order:
    /// those after `from`, up to and including `to`. Start before nought to
    /// have the ones at tick 0.
    pub fn events(&self, from: f64, to: f64) -> impl Iterator<Item = (f64, &str)> {
        self.flat.iter().filter_map(move |f| match &f.clip.what {
            // A nested one that starts part way in has passed its call.
            What::Event(e) if f.start > from && f.start <= to && f.start == f.origin => {
                Some((f.start, e.call.as_str()))
            }
            _ => None,
        })
    }

    /// Everything at `t`, in ticks. Any time, whole or not, in any order.
    pub fn at(&self, t: f64) -> Frame {
        let mut frame = Frame {
            camera: self.camera_at(t),
            actors: self.cast.iter().map(|a| self.acting(a, t)).collect(),
            hour: self
                .latest(t, |f| f.kind == Kind::TimeOfDay)
                .and_then(|f| match &f.clip.what {
                    What::TimeOfDay(d) => Some(d.hour.at(f.content(t.min(f.end)))),
                    _ => None,
                }),
            ..Frame::default()
        };
        for f in self.flat.iter().filter(|f| f.shows(t)) {
            let (clip, time, weight) = (f.clip.id, f.content(t), f.weight(t));
            match &f.clip.what {
                What::Dialogue(l) => frame.lines.push(Said {
                    clip,
                    sound: l.sound.clone(),
                    speaker: l.speaker.clone().or_else(|| f.actor.clone()),
                    subtitle: l.subtitle.clone(),
                    time,
                    gain: weight,
                }),
                What::Sound(s) => frame.sounds.push(Heard {
                    clip,
                    source: s.source.clone(),
                    time,
                    volume_db: s.volume_db.at(time),
                    gain: weight,
                }),
                What::Light(l) => frame.lights.push(Lit {
                    clip,
                    place: self.placed(&l.spot, t, time),
                    colour: l.colour.at(time),
                    brightness: l.brightness.at(time) * weight,
                    reach: l.reach.at(time),
                }),
                What::Effect(e) => frame.effects.push(Spawned {
                    clip,
                    effect: e.effect.clone(),
                    place: self.placed(&e.spot, t, time),
                    time,
                    weight,
                }),
                What::Title(c) => frame.titles.push(Shown {
                    clip,
                    title: c.title.clone(),
                    text: c.text.clone(),
                    opacity: weight,
                }),
                What::Fade(c) => frame.fades.push(Covered {
                    clip,
                    colour: c.colour,
                    amount: c.amount.at(time).clamp(0.0, 1.0) * weight,
                }),
                _ => {}
            }
        }
        // The upper row goes on last, over the others.
        let row = |id: u64| self.flat.iter().find(|f| f.clip.id == id).map(|f| f.row);
        frame.fades.sort_by_key(|c| std::cmp::Reverse(row(c.clip)));
        frame
    }

    /// The lines and the sounds of the map that play, by when they start.
    /// Not those that go round (`lsnd` tags), nor the package's mixes.
    pub fn audible(&self) -> Vec<Audible> {
        let of = |f: &Flat| {
            let (sound, volume) = match &f.clip.what {
                What::Dialogue(l) => (&l.sound, None),
                What::Sound(s) => match &s.source {
                    SoundSource::Tag {
                        sound,
                        looped: false,
                    } => (sound, Some(&s.volume_db)),
                    _ => return None,
                },
                _ => return None,
            };
            let gain = |t: f64| {
                let db = volume.map_or(0.0, |v| v.at(f.content(t)));
                (f.weight(t) * 10f64.powf(db / 20.0)) as f32
            };
            let ticks = (f.end - f.start).max(0.0).ceil() as usize;
            Some(Audible {
                clip: f.clip.id,
                sound: sound.clone(),
                from: f.start,
                to: f.end,
                begins: f.content(f.start),
                speed: f.clip.speed / f.scale,
                gain: (0..=ticks).map(|i| gain(f.start + i as f64)).collect(),
            })
        };
        self.flat.iter().filter_map(of).collect()
    }

    /// The clip that last started by `t`. Of two at once, the upper row's.
    fn latest(&self, t: f64, is: impl Fn(&Flat) -> bool) -> Option<&Flat> {
        let upto = &self.flat[..self.flat.partition_point(|f| f.start <= t)];
        let last = upto.iter().rev().find(|f| is(f))?;
        upto.iter().find(|f| f.start == last.start && is(f))
    }

    fn point(&self, name: &str) -> Option<&Point> {
        self.points
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(name))
    }

    /// A flag's place and its yaw and pitch.
    fn flag(&self, name: &str) -> Option<(Vec3, [f64; 2])> {
        let f = self
            .flags
            .iter()
            .find(|f| f.name.eq_ignore_ascii_case(name))?;
        Some((f.position.map(f64::from), f.facing.map(f64::from)))
    }

    /// Where an actor is and which way it faces.
    pub fn place_of(&self, actor: &str, t: f64) -> Option<(Vec3, f64)> {
        let mine = |f: &Flat| f.kind == Kind::Move && f.actor.as_deref() == Some(actor);
        let moved = self.latest(t, mine).and_then(|f| self.moved(f, t));
        moved.or_else(|| {
            self.cast
                .iter()
                .find(|a| a.name == actor)
                .map(|a| (a.position, a.yaw))
        })
    }

    /// Where a move has its actor. After its end, where it ended.
    pub(crate) fn moved(&self, f: &Flat, t: f64) -> Option<(Vec3, f64)> {
        let What::Move(m) = &f.clip.what else {
            return None;
        };
        let time = f.content(t.min(f.end));
        let path = self.paths.get(&f.clip.id)?;
        let frame = path.frame_at(m.travel.along.at(time) * path.length());
        let yaw = match &m.yaw {
            Some(yaw) => yaw.at(time),
            None => angles(frame.forward).map_or(0.0, |a| a[0]),
        };
        Some((frame.position, yaw))
    }

    /// How much of each shape an actor's mouth makes, by the Face clip that
    /// has the say: the last to start of those with a mouth. None where
    /// none shows.
    pub fn mouth_of(&self, actor: &str, t: f64) -> Option<Amounts> {
        let mine = |f: &&Flat| f.actor.as_deref() == Some(actor) && f.shows(t);
        let (f, keys) = (self.flat.iter().rev().filter(mine)).find_map(|f| {
            let What::Face(Face { mouth: Some(m), .. }) = &f.clip.what else {
                return None;
            };
            Some((f, m))
        })?;
        let mut weights = keys.weights_at(f.content(t));
        for shape in Shape::ALL {
            weights.set(shape, weights.get(shape) * f.weight(t));
        }
        Some(weights)
    }

    fn acting(&self, actor: &Actor, t: f64) -> Acting {
        let (position, yaw) = self
            .place_of(&actor.name, t)
            .unwrap_or((actor.position, actor.yaw));
        let mut acting = Acting {
            actor: actor.name.clone(),
            position,
            yaw,
            body: Vec::new(),
            mouth: self.mouth_of(&actor.name, t),
            expression: None,
            weapon: None,
        };
        // A later clip has the say over an earlier one.
        for f in self
            .flat
            .iter()
            .filter(|f| f.actor.as_ref() == Some(&actor.name) && f.shows(t))
        {
            let (time, weight) = (f.content(t), f.weight(t));
            match &f.clip.what {
                What::Body(body) => {
                    // The last to start says whose frame they are in.
                    (acting.position, acting.yaw) = match body {
                        Body::Animation {
                            anchor: Some(a), ..
                        } => (a.position, a.yaw),
                        _ => (position, yaw),
                    };
                    acting.body.push(Posed {
                        clip: f.clip.id,
                        body: body.clone(),
                        time,
                        weight,
                    });
                }
                What::Face(face) => {
                    if face.expression.is_some() {
                        acting.expression.clone_from(&face.expression);
                    }
                }
                What::Weapon(w) => acting.weapon = Some(w.weapon.clone()),
                _ => {}
            }
        }
        acting
    }

    fn placed(&self, spot: &Spot, t: f64, time: f64) -> Placed {
        let (position, turn, on) = match spot {
            Spot::Place { position, turn } => (position.at(time), turn.at(time), None),
            Spot::Flag { flag } => {
                let (position, [yaw, pitch]) = self.flag(flag).unwrap_or_default();
                (position, [yaw, pitch, 0.0], None)
            }
            Spot::Actor { actor, marker } => {
                let (position, yaw) = self.place_of(actor, t).unwrap_or_default();
                (
                    position,
                    [yaw, 0.0, 0.0],
                    Some((actor.clone(), marker.clone())),
                )
            }
        };
        Placed { on, position, turn }
    }

    /// What the camera sees from.
    fn camera_at(&self, t: f64) -> Option<View> {
        self.shot_at(t).map(|(_, view)| view)
    }

    /// The shot of the upper row that has one now, or the shot that ended
    /// last, with its place in [`Player::flat`].
    pub(crate) fn shot_at(&self, t: f64) -> Option<(usize, View)> {
        // On each row, the last to start of the shots showing, or of all.
        let now = self.cameras.values().filter_map(|row| {
            let last = row
                .partition_point(|&i| self.flat[i].start <= t)
                .checked_sub(1)?;
            // An earlier shot shows again when a shorter one over it ends.
            let i = (0..=last)
                .rev()
                .find(|&i| self.flat[row[i]].shows(t))
                .unwrap_or(last);
            Some((row, i, &self.flat[row[i]]))
        });
        let mut best: Option<(&Vec<usize>, usize, &Flat)> = None;
        for (row, i, f) in now {
            if f.shows(t) {
                return self.shot(row, i, t).map(|v| (row[i], v));
            }
            if best.is_none_or(|(_, _, b)| f.end > b.end) {
                best = Some((row, i, f));
            }
        }
        best.and_then(|(row, i, _)| Some((row[i], self.shot(row, i, t)?)))
    }

    /// Shot `i` of a camera row at `t`, on its way from the ones before it
    /// if it is still moving in.
    fn shot(&self, row: &[usize], i: usize, t: f64) -> Option<View> {
        // Back through the shots that were still moving when the next one
        // took over, each held at the last moment it had.
        let mut chain = Vec::new();
        let (mut j, mut at) = (i, t);
        loop {
            let f = &self.flat[row[j]];
            at = at.min(f.end);
            let weight = part(f.clip.fade_in, f.local(at));
            chain.push((f, at, weight));
            if weight >= 1.0 || j == 0 {
                break;
            }
            j -= 1;
        }
        let mut view: Option<View> = None;
        for (f, at, weight) in chain.into_iter().rev() {
            let own = self.view(f, at)?;
            view = Some(match view {
                Some(from) => between(&from, &own, weight),
                None => own,
            });
        }
        view
    }

    /// What a shot sees by itself.
    fn view(&self, f: &Flat, t: f64) -> Option<View> {
        let What::Camera(c) = &f.clip.what else {
            return None;
        };
        let time = f.content(t);
        let (mut position, mut turn) = self.stand(c, f.clip.id, time, t)?;
        let target = match &c.look {
            Some(Look::Actor { actor, lift }) => self
                .place_of(actor, t)
                .map(|(p, _)| [p[0], p[1], p[2] + lift]),
            Some(Look::Flag { flag }) => self.flag(flag).map(|(p, _)| p),
            Some(Look::Place { position }) => Some(position.at(time)),
            None => None,
        };
        // On the very spot it looks at, it keeps the way its stand turns it.
        if let Some([yaw, pitch]) =
            target.and_then(|p| angles(std::array::from_fn(|i| p[i] - position[i])))
        {
            turn = [yaw, pitch, turn[2]];
        }
        if let Some(roll) = &c.roll {
            turn[2] += roll.at(time);
        }
        if let Some(s) = &c.shake {
            let x = time / f64::from(RATE) * s.rate;
            let (shift, twist) = (s.shift.at(time), s.turn.at(time));
            for i in 0..3 {
                position[i] += shift * noise(s.seed, i as u32, x);
                turn[i] += twist * noise(s.seed, i as u32 + 3, x);
            }
        }
        Some(View {
            clip: f.clip.id,
            position,
            turn,
            fov: c.fov.as_ref().map(|v| v.at(time)),
            focus: c
                .focus
                .as_ref()
                .map(|v| [v.distance.at(time), v.blur.at(time).clamp(0.0, 1.0)]),
        })
    }

    /// Where a shot's camera is and the way that turns it: at `time` of the
    /// clip's content, `t` of the cinematic.
    fn stand(&self, c: &Camera, clip: u64, time: f64, t: f64) -> Option<(Vec3, Vec3)> {
        Some(match &c.stand {
            Stand::Point { point } => {
                let p = self.point(point)?;
                (p.position.map(f64::from), p.orientation.map(f64::from))
            }
            Stand::Keys { position, turn } => (position.at(time), turn.at(time)),
            Stand::With {
                actor,
                offset,
                turn,
            } => {
                let (p, _) = self.place_of(actor, t)?;
                (std::array::from_fn(|i| p[i] + offset[i]), *turn)
            }
            Stand::Path(travel) => {
                let path = self.paths.get(&clip)?;
                let frame = path.frame_at(travel.along.at(time) * path.length());
                let [yaw, pitch] = angles(frame.forward)?;
                (frame.position, [yaw, pitch, frame.tilt])
            }
            Stand::Recorded { anchor, keys, .. } => {
                let last = keys.len().checked_sub(1)?;
                let time = time.clamp(0.0, last as f64);
                let i = time as usize;
                let (a, b) = (&keys[i], &keys[(i + 1).min(last)]);
                let u = time - i as f64;
                let position: Vec3 = mix(a.position.map(f64::from), b.position.map(f64::from), u);
                let turn = mix_turns(
                    a.orientation.map(f64::from),
                    b.orientation.map(f64::from),
                    u,
                );
                match anchor.as_deref().and_then(|a| self.flag(a)) {
                    Some((at, [yaw, _])) => {
                        let (s, c) = (libm::sin(yaw), libm::cos(yaw));
                        let [x, y, z] = position;
                        (
                            [at[0] + c * x - s * y, at[1] + s * x + c * y, at[2] + z],
                            [turn[0] + yaw, turn[1], turn[2]],
                        )
                    }
                    None => (position, turn),
                }
            }
        })
    }
}

/// The yaw and pitch that look along `v`, which has some length.
fn angles(v: Vec3) -> Option<[f64; 2]> {
    let flat = (v[0] * v[0] + v[1] * v[1]).sqrt();
    if flat + v[2].abs() < 1e-9 {
        return None;
    }
    Some([libm::atan2(v[1], v[0]), libm::atan2(v[2], flat)])
}

fn mix(a: Vec3, b: Vec3, u: f64) -> Vec3 {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * u)
}

/// As [`mix`], each angle the short way round.
fn mix_turns(a: Vec3, b: Vec3, u: f64) -> Vec3 {
    mix(
        a,
        std::array::from_fn(|i| nearest_turn(a[i], b[i], TURN)),
        u,
    )
}

/// A camera on its way from one view to another. What only one of them
/// sets, the lens or the focus, is as that one has it.
fn between(a: &View, b: &View, u: f64) -> View {
    View {
        clip: b.clip,
        position: mix(a.position, b.position, u),
        turn: mix_turns(a.turn, b.turn, u),
        fov: match (a.fov, b.fov) {
            (Some(x), Some(y)) => Some(x + (y - x) * u),
            (x, y) => y.or(x),
        },
        focus: match (a.focus, b.focus) {
            (Some(x), Some(y)) => Some(std::array::from_fn(|i| x[i] + (y[i] - x[i]) * u)),
            (x, y) => y.or(x),
        },
    }
}
