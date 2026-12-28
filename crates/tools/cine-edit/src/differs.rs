//! What a cinematic has that the package's own copy of it has not, part by
//! part, and one part put back.

use crate::doc::Cinematic;
use crate::timeline::{Clip, Sequence, Timeline, Track};

/// A part of a cinematic that changes by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    Title,
    /// What starts it.
    Start,
    /// The player and the screen while it plays.
    Watching,
    /// A camera point, by its name.
    Point(String),
    /// A mark in the level, by its name.
    Flag(String),
    /// Somebody of the cast, by their name.
    Actor(String),
    Track(u64),
    Clip(u64),
    /// A named moment on the ruler.
    Mark(u64),
    /// Its length, the part that repeats, and the sequences inside it.
    Rest,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Added,
    Changed,
    Gone,
}

/// Every part of `now` that is not as `saved` has it. A clip of a track that
/// is gone goes with its track.
pub fn differs(saved: &Cinematic, now: &Cinematic) -> Vec<(Part, Way)> {
    let mut out = Vec::new();
    for (part, same) in [
        (Part::Title, saved.title == now.title),
        (Part::Start, saved.start == now.start),
        (Part::Watching, saved.watching == now.watching),
    ] {
        if !same {
            out.push((part, Way::Changed));
        }
    }
    let (was, is) = (saved.to_timeline(), now.to_timeline());
    let clips = |line: &Timeline| -> Vec<(u64, Clip)> {
        line.main.tracks.iter().flat_map(|t| t.clips.iter().map(|c| (t.id, c.clone()))).collect()
    };
    let (clips_was, clips_is) = (clips(&was), clips(&is));
    let id = |(_, c): &(u64, Clip)| c.id;
    let mut found = compare(&clips_was, &clips_is, id, |a, b| a == b);
    found.retain(|(clip, way)| *way != Way::Gone || was.main.track_of(*clip).is_ok_and(|t| is.main.track(t.id).is_ok()));
    out.extend(found.into_iter().map(|(id, way)| (Part::Clip(id), way)));
    let tracks = compare(&was.main.tracks, &is.main.tracks, |t| t.id, |a, b| bare(a) == bare(b));
    // A track that came with its clips is said by them.
    let said = |id: u64| is.main.track(id).is_ok_and(|t| !t.clips.is_empty() || t.actor.is_some());
    out.extend(tracks.into_iter().filter(|(id, way)| *way != Way::Added || !said(*id)).map(|(id, way)| (Part::Track(id), way)));
    let named = |list: Vec<(String, Way)>, part: fn(String) -> Part| list.into_iter().map(move |(name, way)| (part(name), way));
    out.extend(named(compare(&was.cast, &is.cast, |a| a.name.clone(), |a, b| a == b), Part::Actor));
    out.extend(named(compare(&saved.points, &now.points, |p| p.name.clone(), |a, b| a == b), Part::Point));
    out.extend(named(compare(&saved.flags, &now.flags, |f| f.name.clone(), |a, b| a == b), Part::Flag));
    out.extend(compare(&was.main.marks, &is.main.marks, |m| m.id, |a, b| a == b).into_iter().map(|(id, way)| (Part::Mark(id), way)));
    if rest(&was.main) != rest(&is.main) || was.sequences != is.sequences {
        out.push((Part::Rest, Way::Changed));
    }
    out
}

/// Makes `part` of `doc` as `saved` has it. One that `saved` has not is taken
/// out. Refused, with `doc` as it was, where something else needs it.
pub fn put_back(doc: &mut Cinematic, saved: &Cinematic, part: &Part) -> Result<(), String> {
    let mut to = doc.clone();
    let was = saved.to_timeline();
    let mut line = doc.to_timeline();
    let before = line.clone();
    match part {
        Part::Title => to.title.clone_from(&saved.title),
        Part::Start => to.start.clone_from(&saved.start),
        Part::Watching => to.watching = saved.watching,
        Part::Point(name) => swap(&mut to.points, &saved.points, |p| p.name == *name),
        Part::Flag(name) => swap(&mut to.flags, &saved.flags, |f| f.name == *name),
        Part::Mark(id) => {
            swap(&mut line.main.marks, &was.main.marks, |m| m.id == *id);
            line.main.marks.sort_by_key(|m| (m.from, m.id));
        }
        Part::Actor(name) => {
            swap(&mut line.cast, &was.cast, |a| a.name == *name);
            if was.actor(name).is_none() {
                let theirs: Vec<u64> = line.main.tracks.iter().map(|t| t.id).filter(|id| line.main.actor_of(*id) == Some(name)).collect();
                line.main.tracks.retain(|t| !theirs.contains(&t.id));
            } else {
                // Their tracks went with them.
                for t in was.main.tracks.iter().filter(|t| was.main.actor_of(t.id) == Some(name)) {
                    if line.main.track(t.id).is_err() {
                        track_back(&mut line, &was, t.id, true)?;
                    }
                }
            }
        }
        Part::Track(id) => match (was.main.track(*id), line.main.track(*id).is_ok()) {
            (Ok(kept), true) => {
                let mut kept = kept.clone();
                let track = line.main.track_mut(*id)?;
                kept.clips = std::mem::take(&mut track.clips);
                *track = kept;
            }
            (Ok(_), false) => track_back(&mut line, &was, *id, true)?,
            (Err(_), _) => line.main.tracks.retain(|t| t.id != *id),
        },
        Part::Clip(id) => {
            for t in &mut line.main.tracks {
                t.clips.retain(|c| c.id != *id);
            }
            if let Ok(clip) = was.main.clip(*id) {
                let home = was.main.track_of(*id)?.id;
                if line.main.track(home).is_err() {
                    track_back(&mut line, &was, home, false)?;
                }
                let track = line.main.track_mut(home)?;
                track.clips.push(clip.clone());
                track.clips.sort_by_key(|c| (c.at, c.id));
            }
        }
        Part::Rest => {
            line.main.length = was.main.length;
            line.main.work.clone_from(&was.main.work);
            line.sequences.clone_from(&was.sequences);
        }
    }
    if line != before {
        to = to.with_timeline(line);
    }
    to.check()?;
    *doc = to;
    Ok(())
}

fn rest(main: &Sequence) -> Sequence {
    Sequence { length: main.length, work: main.work.clone(), ..Sequence::default() }
}

/// A track without its clips.
fn bare(track: &Track) -> Track {
    Track { clips: Vec::new(), ..track.clone() }
}

fn compare<T, K: PartialEq>(was: &[T], is: &[T], key: impl Fn(&T) -> K, same: impl Fn(&T, &T) -> bool) -> Vec<(K, Way)> {
    let mut out = Vec::new();
    for one in is {
        match was.iter().find(|w| key(w) == key(one)) {
            None => out.push((key(one), Way::Added)),
            Some(w) if !same(w, one) => out.push((key(one), Way::Changed)),
            Some(_) => {}
        }
    }
    out.extend(was.iter().filter(|w| !is.iter().any(|one| key(one) == key(w))).map(|w| (key(w), Way::Gone)));
    out
}

/// Puts the one of `was` that `it` holds for in place of `now`'s, at the end
/// where `now` has none, or takes `now`'s out where `was` has none.
fn swap<T: Clone>(now: &mut Vec<T>, was: &[T], it: impl Fn(&T) -> bool) {
    let kept = was.iter().find(|one| it(one)).cloned();
    match (now.iter().position(&it), kept) {
        (Some(at), Some(kept)) => now[at] = kept,
        (Some(at), None) => _ = now.remove(at),
        (None, Some(kept)) => now.push(kept),
        (None, None) => {}
    }
}

/// Puts track `id` of `was` back under those it stood under, with the folder
/// it was in.
fn track_back(line: &mut Timeline, was: &Timeline, id: u64, clips: bool) -> Result<(), String> {
    let kept = was.main.track(id)?;
    if let Some(folder) = kept.within
        && folder != id
        && line.main.track(folder).is_err()
    {
        track_back(line, was, folder, false)?;
    }
    let over = was.main.tracks.iter().take_while(|t| t.id != id).filter_map(|t| line.main.tracks.iter().position(|n| n.id == t.id)).max();
    let made = if clips { kept.clone() } else { bare(kept) };
    line.main.tracks.insert(over.map_or(0, |at| at + 1), made);
    Ok(())
}
