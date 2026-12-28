//! The mouth of a cinematic's Face clip, made of the lines somebody says
//! under it (docs/apps/studio/cinematics.md, "A mouth on the timeline"). A
//! line's shapes are those of its words where they are said, and of its
//! sound alone when nothing says what the words are.

use ::workspace::cinematic::key_curves::mouth::{MouthKeys, Shape};
use ::workspace::cinematic::key_curves::{Curve, Ease, Key, Keyed};
use ::workspace::cinematic::timeline::{Clip, Face, Kind, Line, Timeline, Track, What};
use ::workspace::cinematic::{Change, Cinematic};
use sound_edit::{lipsync, mouth as heard, words};
use tags::localization::Language;

use super::authored::Pick;
use super::sheet::leaf;
use super::{Refusal, acts, line};
use crate::app::App;

/// Who says the line of `clip`: whom it names, or whose track it is on.
pub fn speaker<'a>(line: &'a Timeline, clip: &'a Clip) -> Option<&'a str> {
    let What::Dialogue(l) = &clip.what else { return None };
    let theirs = || line.main.actor_of(line.main.track_of(clip.id).ok()?.id);
    l.speaker.as_deref().or_else(theirs)
}

/// The lines `actor` says between two ticks, in order.
pub fn says<'a>(line: &'a Timeline, actor: &str, from: u32, to: u32) -> Vec<&'a Clip> {
    let mut all = line::clips(line, Kind::Dialogue);
    all.retain(|c| !c.mute && c.at < to && c.end() > from && speaker(line, c) == Some(actor));
    all
}

/// A line's own mouth: where the line starts, how long it is, and the
/// shapes from its first tick.
#[derive(Clone, Debug)]
pub struct Said {
    pub at: u32,
    pub ticks: u32,
    pub mouth: MouthKeys,
}

/// The mouth of `face` with every line of `said` in it, in order, shut
/// before and after each. Where two run into one another the first has the
/// say.
pub fn laid(face: &Clip, said: &[Said]) -> Result<MouthKeys, String> {
    let straight = |at: f64, value: f64| Key::eased(at, value, Ease::Linear);
    let mut all = MouthKeys::default();
    for shape in Shape::ALL {
        let mut keys: Vec<Key<f64>> = Vec::new();
        for s in said {
            let mut own = match s.mouth.get(shape) {
                Some(Keyed::Curve(c)) => c.keys().to_vec(),
                Some(Keyed::Fixed(v)) => vec![straight(0.0, *v), straight(f64::from(s.ticks), *v)],
                None => continue,
            };
            if let Some(first) = own.first().filter(|k| k.value > 0.0).map(|k| k.at) {
                own.insert(0, straight(first - 1.0, 0.0));
            }
            if let Some(last) = own.last().filter(|k| k.value > 0.0).map(|k| k.at) {
                own.push(straight(last + 1.0, 0.0));
            }
            for k in own {
                let at = face.content(f64::from(s.at) + k.at);
                if keys.last().is_none_or(|before| before.at < at) {
                    keys.push(Key { at, ..k });
                }
            }
        }
        if !keys.is_empty() {
            let curve = Curve::new(keys).map_err(|e| e.to_string())?;
            all.set(shape, Keyed::Curve(curve)).map_err(|e| e.to_string())?;
        }
    }
    Ok(all)
}

/// The Face clip a line's mouth goes in: one as long as the line, or one
/// over all of it whose mouth nobody has set.
fn over<'a>(line: &'a Timeline, actor: &str, of: &Clip) -> Option<&'a Clip> {
    let theirs = |c: &&Clip| line.main.track_of(c.id).is_ok_and(|t| line.main.actor_of(t.id) == Some(actor) && !line.main.is_locked(t.id));
    let fits = |c: &&Clip| {
        let What::Face(face) = &c.what else { return false };
        let same = (c.at, c.end()) == (of.at, of.end());
        same || (face.mouth.is_none() && c.at <= of.at && c.end() >= of.end())
    };
    line::clips(line, Kind::Face).into_iter().filter(theirs).find(fits)
}

/// Puts `face`, which is new, in `doc` on a track of `actor`'s with room for
/// it, or on another beside those: its id.
fn place(doc: &mut Cinematic, actor: &str, face: &Clip) -> Result<u64, Refusal> {
    let line = doc.to_timeline();
    let theirs = |t: &&Track| t.kind == Kind::Face && line.main.actor_of(t.id) == Some(actor) && !line.main.is_locked(t.id);
    let tracks: Vec<_> = line.main.tracks.iter().filter(theirs).collect();
    let room = |t: &&&Track| t.clips.iter().all(|c| c.end() <= face.at || c.at >= face.end());
    let track = match (tracks.iter().find(room), tracks.first()) {
        (Some(t), _) => Some(t.id),
        (None, Some(beside)) => {
            let another = Change::AddTrack { kind: Kind::Face, name: None, within: beside.within, actor: Some(actor.to_owned()) };
            line::change(doc, &[another])?.last().copied()
        }
        // The timeline makes the first one, with the rest of what they do.
        (None, None) => None,
    };
    let mut put = line::put(track, &face.name, face.at, face.len, face.what.clone());
    if let Change::AddClip { actor: whose, .. } = &mut put {
        *whose = track.is_none().then(|| actor.to_owned());
    }
    let made = line::change(doc, &[put])?;
    made.last().copied().ok_or_else(|| Refusal::Refused("the clip was not made".into()))
}

/// What [`App::cinematic_mouth`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shaped {
    /// The Face clip.
    pub clip: u64,
    pub actor: String,
    /// The lines nothing has the words of, by their sounds' names: their
    /// shapes follow the sound.
    pub by_sound: Vec<String>,
}

impl Shaped {
    /// It in words.
    pub fn says(&self) -> String {
        match self.by_sound.as_slice() {
            [] => format!("{}'s mouth says it now", self.actor),
            all => format!("{}'s mouth follows the sound of {}: nobody has written what is said. A subtitle gives it the shapes of the words", self.actor, all.join(", ")),
        }
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Shapes a mouth in package cinematic `name` (the shown one without):
    /// that of whoever says the line `clip`, on a Face clip as long as it,
    /// or that of the Face clip `clip`, by every line said under it. One
    /// step of Undo, and the Face clip is picked.
    pub fn cinematic_mouth(&mut self, name: Option<&str>, clip: u64) -> Result<Shaped, Refusal> {
        self.sync_tags();
        let i = self.cinematic_authored_index(name)?;
        let timeline = self.cinematics.authored.docs[i].to_timeline();
        let picked = timeline.main.clip(clip).map_err(Refusal::Params)?;
        let refused = |why: String| Refusal::Refused(why);
        let (actor, face) = match &picked.what {
            What::Face(_) => {
                let track = timeline.main.track_of(clip).map_err(Refusal::Params)?;
                let actor = timeline.main.actor_of(track.id).ok_or_else(|| refused("the face is nobody's".into()))?;
                (actor, Some(picked))
            }
            What::Dialogue(_) => {
                let actor = speaker(&timeline, picked).ok_or_else(|| refused("nobody says the line: pick who it is said by first".into()))?;
                (actor, over(&timeline, actor, picked))
            }
            what => return Err(Refusal::Params(format!("clip {clip} is a {}, not a line or a face", what.kind().name()))),
        };
        let under = match face {
            Some(face) => says(&timeline, actor, face.at, face.end()),
            None => vec![picked],
        };
        if under.is_empty() {
            return Err(refused(format!("{actor} says nothing while it lasts: put a line of theirs under it")));
        }
        let (mut said, mut by_sound) = (Vec::new(), Vec::new());
        for c in under {
            let What::Dialogue(l) = &c.what else { continue };
            let (ticks, mouth, worded) = self.cinematic_line_mouth(l).map_err(|why| refused(format!("{}: {why}", leaf(&l.sound))))?;
            if !worded {
                by_sound.push(leaf(&l.sound).to_owned());
            }
            said.push(Said { at: c.at, ticks, mouth });
        }
        let blank = || Clip::new(0, "mouth", picked.at, picked.len, What::Face(Face { mouth: None, expression: None }));
        let mut into = face.cloned().unwrap_or_else(blank);
        let mouth = laid(&into, &said).map_err(refused)?;
        if let What::Face(f) = &mut into.what {
            f.mouth = Some(mouth);
        }
        let clip = self.cinematic_change(name, |doc| {
            if face.is_none() {
                return place(doc, actor, &into);
            }
            line::change(doc, &[acts::with(into.id, into.what.clone())])?;
            Ok(into.id)
        })?;
        self.cinematics.authored.picked = Some(Pick::Clip(clip));
        Ok(Shaped { clip, actor: actor.to_owned(), by_sound })
    }

    /// The mouth of a line from its first tick, how many ticks it is, and
    /// whether it is shaped by the words: the subtitle, or what the level's
    /// strings say for the sound.
    fn cinematic_line_mouth(&mut self, l: &Line) -> Result<(u32, MouthKeys, bool), String> {
        let id = crate::app::audition::sound_named(self.shown_tags(), &l.sound).ok_or("the level does not have the sound")?;
        let clip = self.sound_clip(id, 0, 0).map_err(crate::app::lips::refused)?;
        let wave = crate::app::audition::wave_of(&clip);
        let ticks = lipsync::ticks(wave.frames(), wave.rate);
        let mut text = l.subtitle.trim().to_owned();
        if text.is_empty() {
            let texts = self.lips_texts(leaf(&l.sound));
            let english = texts.iter().find(|(language, _)| *language == Language::English);
            text = english.or(texts.first()).map(|(_, words)| words.clone()).unwrap_or_default();
        }
        let worded = words::split(&text).next().is_some();
        let mouth = if worded { words::mouth(&wave, ticks, &text)? } else { heard::hear(&wave, ticks, &heard::Options::default())?.keys };
        Ok((ticks as u32, mouth, worded))
    }
}

#[cfg(test)]
#[path = "mouth_tests.rs"]
mod tests;
