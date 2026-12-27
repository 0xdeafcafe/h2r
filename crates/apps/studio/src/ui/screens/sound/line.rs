//! The volume lines over the waveforms: a line and its points for each clip,
//! or for each track. The timeline draws them and drags the points; here is
//! what they are of and how high a level is.
//!
//! Up the track is decibels, close to even where a line is mostly drawn and
//! packed together under [`KNEE`], with silence at the foot.

use std::collections::BTreeMap;

use sound_edit::Project;
use sound_edit::envelope::{Envelope, Point, SILENT_DB};

use super::tracks::{frames, secs};
use crate::app::mixes::{LineOp, Whose};
use crate::ui::kit::timeline::Key;

/// The level at the top of a track, dB.
const TOP: f64 = 12.0;
/// Under this level the scale is closer together, and how far up it is.
const KNEE: (f64, f64) = (-36.0, 0.2);
/// A drag this near to no change is no change, dB.
const EVEN: f64 = 0.5;
/// A press this near the line, in heights of the track, is on it.
const ON: f32 = 0.005;

/// Whose volume lines are drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Lines {
    #[default]
    None,
    Clips,
    Tracks,
}

impl Lines {
    pub(super) const ALL: [Lines; 3] = [Lines::None, Lines::Clips, Lines::Tracks];

    pub(super) fn next(self) -> Self {
        let at = Self::ALL.iter().position(|l| *l == self).unwrap_or(0);
        Self::ALL[(at + 1) % Self::ALL.len()]
    }

    /// Its row of the menu, and what that does.
    pub(super) const fn words(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Lines::None => ("sound-line-none", "No volume lines", "The waveforms alone"),
            Lines::Clips => ("sound-line-clips", "Of each clip", "It moves with the clip. A press on the line adds a point"),
            Lines::Tracks => ("sound-line-tracks", "Of each track", "On top of the clips' own. A press on the line adds a point"),
        }
    }
}

/// How far up a track `db` is, 0 to 1.
pub(super) fn up(db: f64) -> f32 {
    let (knee, low) = KNEE;
    let up = if db >= knee { low + (1.0 - low) * (db - knee) / (TOP - knee) } else { low * (db - SILENT_DB) / (knee - SILENT_DB) };
    up.clamp(0.0, 1.0) as f32
}

/// The level `up` a track, to a tenth of a dB.
pub(super) fn level(up: f32) -> f64 {
    let (knee, low) = KNEE;
    let up = f64::from(up.clamp(0.0, 1.0));
    let db = if up >= low { knee + (up - low) / (1.0 - low) * (TOP - knee) } else { SILENT_DB + up / low * (knee - SILENT_DB) };
    if db.abs() < EVEN { 0.0 } else { (db * 10.0).round() / 10.0 }
}

/// The volume line of `len` frames from `start` as it goes across a track.
fn drawn(line: &Envelope, start: u64, len: u64, rate: u32) -> Vec<[f32; 2]> {
    let inside = line.points().iter().map(|p| p.at).filter(|at| 0 < *at && *at < len);
    let ends: Vec<u64> = std::iter::once(0).chain(inside).chain([len]).collect();
    let place = |at: f64, db: f64| [((start as f64 + at) / f64::from(rate.max(1))) as f32, up(db)];
    let mut out = vec![place(0.0, line.db_at(0))];
    for w in ends.windows(2) {
        let (a, b) = (line.db_at(w[0]), line.db_at(w[1]));
        // The scale bends at the knee, so a line through it does too.
        let through = (KNEE.0 - a) / (b - a);
        if through > 0.0 && through < 1.0 {
            out.push(place(w[0] as f64 + (w[1] - w[0]) as f64 * through, KNEE.0));
        }
        out.push(place(w[1] as f64, b));
    }
    out
}

/// What of a track is drawn over it.
#[derive(Default)]
pub(super) struct Over {
    pub lines: Vec<Vec<[f32; 2]>>,
    pub keys: Vec<Key>,
}

/// The points on show, by the timeline's number of each.
#[derive(Default)]
pub(super) struct Points {
    ids: BTreeMap<(Whose, usize), u32>,
    /// What each was when the drag in hand took it, by the step that makes.
    taken: Option<(u64, Vec<(u32, Point)>)>,
    /// One that was made with a key, to pick when it is there.
    pub fresh: Option<(Whose, u64)>,
}

/// Where `whose` starts, in frames of the sound.
fn start(project: &Project, whose: Whose) -> u64 {
    if let Whose::Clip(id) = whose { project.clip(id).map_or(0, |c| c.at) } else { 0 }
}

impl Points {
    /// The timeline's number of point `n` of a line: the same each frame.
    fn id(&mut self, whose: Whose, n: usize) -> u32 {
        let next = self.ids.len() as u32 + 1;
        *self.ids.entry((whose, n)).or_insert(next)
    }

    /// Whose point the timeline's `id` is, and its place in the line.
    pub(super) fn of(&self, id: u32) -> Option<(Whose, usize)> {
        self.ids.iter().find(|(_, at)| **at == id).map(|(of, _)| *of)
    }

    /// The point itself.
    pub(super) fn at(&self, project: &Project, id: u32) -> Option<Point> {
        let (whose, n) = self.of(id)?;
        whose.line(project)?.points().get(n).copied()
    }

    /// What is drawn over each track of `project`.
    pub(super) fn over(&mut self, project: &Project, which: Lines) -> Vec<Over> {
        let rate = project.rate;
        let mut one = |over: &mut Over, whose: Whose, line: &Envelope, start: u64, len: u64| {
            over.lines.push(drawn(line, start, len, rate));
            for (n, p) in line.points().iter().enumerate().filter(|(_, p)| p.at <= len) {
                over.keys.push(Key { id: self.id(whose, n), at: secs(start + p.at, rate), value: Some(up(p.db)) });
            }
        };
        let of = |t: &sound_edit::project::Track| {
            let mut over = Over::default();
            match which {
                Lines::None => {}
                Lines::Clips => t.clips.iter().for_each(|c| one(&mut over, Whose::Clip(c.id), &c.volume, c.at, c.frames())),
                Lines::Tracks => one(&mut over, Whose::Track(t.id), &t.volume, 0, project.end().max(1)),
            }
            over
        };
        project.tracks.iter().map(of).collect()
    }

    /// The point that was made with a key, once it is there.
    pub(super) fn arrived(&mut self, project: &Project) -> Option<u32> {
        let (whose, at) = self.fresh?;
        let n = whose.line(project)?.points().iter().position(|p| p.at == at)?;
        self.fresh = None;
        Some(self.id(whose, n))
    }

    /// The point the timeline asks for on `track`, `value` up it at `at`.
    pub(super) fn add(project: &Project, which: Lines, track: u64, at: u64, value: f32) -> Option<(Whose, LineOp)> {
        let off = |line: &Envelope, at: u64| (up(line.db_at(at)) - value).abs();
        let (whose, line, at) = match which {
            Lines::None => return None,
            Lines::Tracks => (Whose::Track(track), &project.track(track).ok()?.volume, at),
            Lines::Clips => {
                // Of clips that overlap, the one whose line is nearer.
                let there = project.track(track).ok()?.clips.iter().filter(|c| c.at <= at && at <= c.end());
                let near = there.min_by(|a, b| off(&a.volume, at - a.at).total_cmp(&off(&b.volume, at - b.at)))?;
                (Whose::Clip(near.id), &near.volume, at - near.at)
            }
        };
        // A press on the line changes nothing that is heard.
        let db = (off(line, at) > ON).then(|| level(value));
        Some((whose, LineOp::Add { at, db }))
    }

    /// The change that takes points to where the timeline has `keys`, in
    /// step `run`. The number of one is its place when the drag began.
    pub(super) fn drag(&mut self, project: &Project, keys: &[Key], run: u64) -> Vec<(Whose, LineOp)> {
        if self.taken.as_ref().is_none_or(|t| t.0 != run) {
            let was = keys.iter().filter_map(|k| Some((k.id, self.at(project, k.id)?))).collect();
            self.taken = Some((run, was));
        }
        let was = self.taken.as_ref().map_or(&[][..], |t| &t.1[..]);
        let mut out: BTreeMap<Whose, Vec<(usize, Point)>> = BTreeMap::new();
        for k in keys {
            let Some((whose, n)) = self.of(k.id) else { continue };
            let Some((_, was)) = was.iter().find(|w| w.0 == k.id) else { continue };
            let start = start(project, whose);
            // A time or a level that was not dragged stays as exact as it is.
            let at = if k.at == secs(start + was.at, project.rate) { was.at } else { frames(k.at, project.rate).saturating_sub(start) };
            let db = k.value.filter(|v| (v - up(was.db)).abs() > 1e-6).map_or(was.db, level);
            out.entry(whose).or_default().push((n, Point { at, db }));
        }
        out.into_iter().map(|(whose, to)| (whose, LineOp::Move(to))).collect()
    }

    /// The change that takes the points `ids` away.
    pub(super) fn remove(&self, project: &Project, ids: impl Iterator<Item = u32>) -> Vec<(Whose, LineOp)> {
        let mut out: BTreeMap<Whose, Vec<usize>> = BTreeMap::new();
        for id in ids.filter(|id| self.at(project, *id).is_some()) {
            if let Some((whose, n)) = self.of(id) {
                out.entry(whose).or_default().push(n);
            }
        }
        out.into_iter().map(|(whose, places)| (whose, LineOp::Remove(places))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sound_edit::project::Source;

    /// A second of sound from the frame 100 on.
    fn one() -> (Project, u64, u64) {
        let mut p = Project::new(1000);
        p.sources.insert("a".into(), Source { file: "a.wav".into(), frames: 1000, edits: Vec::new() });
        let track = p.add_track("One");
        let clip = p.insert_clip(track, "a", 100).unwrap();
        (p, track, clip)
    }

    #[test]
    fn a_level_and_its_height_go_there_and_back() {
        for db in [12.0, 6.0, 0.0, -3.5, -20.0, -36.0, -50.0, -96.0] {
            assert!((level(up(db)) - db).abs() < 0.051, "{db}: {}", level(up(db)));
        }
        assert_eq!([up(TOP), up(SILENT_DB), up(-300.0), up(60.0)], [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(level(up(0.3)), 0.0, "it catches on no change");
        assert!(up(-6.0) < up(0.0));
    }

    #[test]
    fn a_line_goes_through_its_points_and_bends_with_the_scale() {
        let mut line = Envelope::default();
        assert_eq!(drawn(&line, 100, 1000, 1000), [[0.1, up(0.0)], [1.1, up(0.0)]]);
        line.set(250, 0.0);
        line.set(750, -72.0);
        let at = drawn(&line, 100, 1000, 1000);
        let halfway = at.iter().find(|p| (p[1] - 0.2).abs() < 1e-6).expect("it bends where it passes the knee");
        assert!((halfway[0] - 0.6).abs() < 1e-5, "{at:?}");
        assert_eq!(at.len(), 5);
    }

    #[test]
    fn a_press_on_the_line_adds_a_point_where_it_is() {
        let (mut p, track, clip) = one();
        p.clip_mut(clip).unwrap().volume.set(0, -6.0);
        let add = |value, at| Points::add(&p, Lines::Clips, track, at, value);
        assert_eq!(add(up(-6.0), 600), Some((Whose::Clip(clip), LineOp::Add { at: 500, db: None })));
        assert_eq!(add(up(-12.0), 600), Some((Whose::Clip(clip), LineOp::Add { at: 500, db: Some(-12.0) })));
        assert_eq!(add(up(-6.0), 50), None, "no clip is there");
        assert_eq!(Points::add(&p, Lines::Tracks, track, 50, up(0.0)), Some((Whose::Track(track), LineOp::Add { at: 50, db: None })));
    }

    #[test]
    fn a_drag_names_the_points_as_they_were_when_it_began() {
        let (mut p, _, clip) = one();
        for at in [100, 300] {
            p.clip_mut(clip).unwrap().volume.set(at, -6.0);
        }
        let mut points = Points::default();
        let keys = points.over(&p, Lines::Clips).remove(0).keys;
        let far = Key { at: keys[0].at + 0.05, ..keys[0] };
        assert_eq!(points.drag(&p, &[far], 1), [(Whose::Clip(clip), LineOp::Move(vec![(0, Point { at: 150, db: -6.0 })]))]);
        // Its level alone, and the document has moved on under the drag.
        p.clip_mut(clip).unwrap().volume.drag(&[(0, Point { at: 150, db: -6.0 })], 1000).unwrap();
        let low = Key { value: Some(up(-20.0)), ..keys[0] };
        assert_eq!(points.drag(&p, &[low], 1), [(Whose::Clip(clip), LineOp::Move(vec![(0, Point { at: 100, db: -20.0 })]))]);
        assert_eq!(points.remove(&p, [keys[1].id, 99].into_iter()), [(Whose::Clip(clip), LineOp::Remove(vec![1]))]);
    }
}
