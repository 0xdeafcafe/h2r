//! The document: the sound's tracks on the kit's timeline, each clip with
//! its waveform. What is picked is the sound's own (`app::mixes::Mix`), so
//! a call and the pointer see the same.

use std::collections::BTreeMap;

use sound_edit::Project;
use sound_edit::envelope::Fade;
use sound_edit::project::{Change, Edge, Loop, On, Ripple, Selection};

use super::{Held, MENU, PROPERTIES, act, edit, says_db};
use crate::app::App;
use crate::app::mixes::{ClipSet, Edit, Mix, MixAction, TrackSet};
use crate::ui::kit::drag::{Cargo, Carried};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu;
use crate::ui::kit::timeline::{Clip, Clock, Hit, Item, Span, Stretch, Timeline, Track, Wave, ink};
use crate::ui::shell::Cx;

/// How tall a track starts.
const HIGH: f32 = 72.0;
/// The most columns a waveform is worked out in.
const COLUMNS: f32 = 4096.0;
/// The time on the ruler with less than that in it, s.
const LEAST: f32 = 1.0;

pub(super) fn secs(frames: u64, rate: u32) -> f32 {
    (frames as f64 / f64::from(rate.max(1))) as f32
}

pub(super) fn frames(secs: f32, rate: u32) -> u64 {
    (f64::from(secs) * f64::from(rate)).round().max(0.0) as u64
}

/// What of a sound is picked, as the timeline last had it.
#[derive(Clone, Debug, Default, PartialEq)]
struct Picked {
    stretch: Option<Selection>,
    clips: Vec<u64>,
    lane: Option<u64>,
}

impl Picked {
    fn of(mix: &Mix) -> Self {
        Self { stretch: mix.stretch.clone(), clips: mix.picked.clone(), lane: mix.lane }
    }
}

/// How a sound is looked at.
pub(super) struct View {
    pub span: Span,
    highs: BTreeMap<u32, f32>,
    picked: Picked,
    /// Where the clips in hand were when they were taken, by the step they
    /// make.
    taken: Option<(u64, BTreeMap<u32, u64>)>,
}

impl Default for View {
    fn default() -> Self {
        Self { span: Span::sweeping(), highs: BTreeMap::new(), picked: Picked::default(), taken: None }
    }
}

/// What a drop from the Library does here.
pub(super) fn takes(carried: &Carried) -> Option<Result<String, String>> {
    match &carried.what {
        Cargo::Tag { class, .. } if class.trim() == "snd!" => Some(Ok("Put its first take on a track".into())),
        Cargo::Tag { .. } => Some(Err("Only a sound goes on a track".into())),
        _ => None,
    }
}

/// The end of a clip that a drag of its edges to `from` and `to` has moved,
/// and to where, in frames. The other end is compared as the timeline was
/// given it: far into a long sound that is less exact than a frame.
fn trimmed(clip: &sound_edit::project::Clip, from: f32, to: f32, rate: u32) -> Option<(Edge, u64)> {
    if from != secs(clip.at, rate) {
        Some((Edge::Start, frames(from, rate)))
    } else {
        (to != secs(clip.end(), rate)).then(|| (Edge::End, frames(to, rate)))
    }
}

impl View {
    /// Take over what was picked elsewhere, and the playhead.
    fn follow(&mut self, app: &App, id: u64) {
        let Ok(mix) = app.mixes.get(id) else { return };
        let (rate, now) = (mix.rate(), Picked::of(mix));
        if now != self.picked {
            self.span.picked = now.clips.iter().map(|c| Item::Clip(*c as u32)).collect();
            if now.clips.is_empty() {
                self.span.picked.extend(now.lane.map(|t| Item::Track(t as u32)));
            }
            self.span.stretch = now.stretch.as_ref().map(|s| Stretch { from: secs(s.from, rate), to: secs(s.to, rate), tracks: s.tracks.iter().map(|t| *t as u32).collect() });
            self.picked = now;
        }
        if !self.span.scrubbing() {
            self.span.head = secs(app.mix_head(id), rate);
        }
        if app.mix_playing() == Some(id) {
            self.span.follow();
            crate::perf::keep_drawing("sound");
        }
    }

    /// What is picked here is picked in the sound.
    fn tell(&mut self, app: &mut App, id: u64) {
        let Ok(mix) = app.mixes.get_mut(id) else { return };
        let rate = mix.rate();
        let clips: Vec<u64> = self.span.picked.iter().filter_map(|i| if let Item::Clip(c) = i { Some(u64::from(*c)) } else { None }).collect();
        let of = |clip: u64| mix.project().tracks.iter().find(|t| t.clips.iter().any(|c| c.id == clip)).map(|t| t.id);
        let named = self.span.tracks().first().map(|t| u64::from(*t));
        let stretch = self.span.stretch.as_ref().map(|s| Selection { from: frames(s.from, rate), to: frames(s.to, rate), tracks: s.tracks.iter().map(|t| u64::from(*t)).collect() });
        let lane = named.or_else(|| clips.first().and_then(|c| of(*c))).or(stretch.as_ref().and_then(|s| s.tracks.first().copied())).or(mix.lane);
        self.picked = Picked { stretch: stretch.filter(|s| s.from < s.to), clips, lane };
        (mix.stretch, mix.picked, mix.lane) = (self.picked.stretch.clone(), self.picked.clips.clone(), lane);
        // What repeats may be the stretch.
        app.mix_follow(id);
    }

    /// The tracks over `cx.room`, and what was done to them.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, id: u64, project: &Project, held: &mut Held, free: bool) -> Option<(Option<Item>, f32)> {
        self.follow(cx.app, id);
        let rate = project.rate;
        let length = secs(project.end(), rate).max(LEAST);
        let ([left, right], wide) = self.span.lane(cx.room[0], length);
        let mut waves: BTreeMap<u64, ([f32; 2], Vec<[f32; 2]>)> = BTreeMap::new();
        if let Ok(mix) = cx.app.mixes.get_mut(id) {
            for c in project.tracks.iter().flat_map(|t| &t.clips) {
                let over = [secs(c.at, rate).max(left), secs(c.end(), rate).min(right)];
                let columns = if over[1] > over[0] {
                    let width = ((over[1] - over[0]) / (right - left) * wide).ceil().clamp(1.0, COLUMNS);
                    let own = over.map(|at| f64::from(at) * f64::from(rate) - c.at as f64);
                    mix.columns(c.id, own[0], own[1], width as usize)
                } else {
                    Vec::new()
                };
                waves.insert(c.id, (over, columns));
            }
        }
        let under: Vec<String> = project.tracks.iter().map(|t| [(t.solo, "only this".to_owned()), (t.gain_db != 0.0, says_db(t.gain_db))].into_iter().filter_map(|(on, words)| on.then_some(words)).collect::<Vec<_>>().join(", ")).collect();
        let tracks: Vec<Track<'_>> = project
            .tracks
            .iter()
            .zip(&under)
            .map(|(t, under)| {
                let silent = !project.audible(t);
                let clips = t.clips.iter().map(|c| Clip {
                    id: c.id as u32,
                    from: secs(c.at, rate),
                    to: secs(c.end(), rate),
                    name: &c.name,
                    does: "Drag its name to move it, its ends to show more or less, its corners to fade it. Drag over the waveform to pick a stretch",
                    colour: ink::SOUND,
                    moves: true,
                    trims: [true; 2],
                    fades: Some([secs(c.fade_in.len, rate), secs(c.fade_out.len, rate)]),
                    wave: waves.get(&c.id).map(|(over, columns)| Wave { over: *over, columns }),
                    faint: c.mute || silent,
                    ..Clip::default()
                });
                Track {
                    id: t.id as u32,
                    icon: Some(Icon::Wave),
                    name: &t.name,
                    does: "A track of sound. Paste and Import go on the picked one",
                    under,
                    high: self.highs.get(&(t.id as u32)).copied().unwrap_or(HIGH),
                    clips: clips.collect(),
                    muted: Some(t.mute),
                    ..Track::default()
                }
            })
            .collect();
        let line = Timeline {
            id: "sound",
            length,
            clock: Clock::Seconds,
            step: secs(1, rate),
            tracks: &tracks,
            marks: &[],
            range: project.loop_points.map(|l| [secs(l.from, rate), secs(l.to, rate)]),
            snap: !free,
            takes: Some(&takes),
            off: None,
        };
        let hits = line.show(cx.ui, cx.room, &mut self.span);
        let mut menu = None;
        for hit in hits {
            menu = self.hit(cx, id, project, held, hit).or(menu);
        }
        menu
    }

    /// Does `hit`. What a menu was asked for, and when.
    fn hit(&mut self, cx: &mut Cx<'_, '_>, id: u64, project: &Project, held: &mut Held, hit: Hit) -> Option<(Option<Item>, f32)> {
        let rate = project.rate;
        let at = |s: f32| frames(s, rate);
        match hit {
            Hit::Head { at: to, done } => cx.actions.push(act(MixAction::Seek { mix: id, at: at(to), heard: !done })),
            Hit::Picked => self.tell(cx.app, id),
            Hit::Moved { clips, .. } => {
                let run = held.run();
                if self.taken.as_ref().is_none_or(|t| t.0 != run) {
                    self.taken = Some((run, project.tracks.iter().flat_map(|t| &t.clips).map(|c| (c.id as u32, c.at)).collect()));
                }
                let (first, to) = *clips.first()?;
                let by = at(to) as i64 - *self.taken.as_ref()?.1.get(&first)? as i64;
                let clips = clips.iter().map(|c| u64::from(c.0)).collect();
                let rows = i64::from(self.span.rows());
                cx.actions.push(edit(id, Edit::Move { clips, by, rows, ripple: Ripple::Off }, Some(run)));
            }
            Hit::Trimmed { clip, from, to, .. } => {
                let clip = u64::from(clip);
                let (edge, to) = trimmed(project.clip(clip).ok()?, from, to, rate)?;
                cx.actions.push(edit(id, Edit::Trim { clip, edge, to, ripple: Ripple::Off }, Some(held.run())));
            }
            Hit::Faded { clip, fades: [rise, fall], .. } => {
                let clip = u64::from(clip);
                let was = project.clip(clip).ok()?;
                let set = ClipSet { fade_in: Some(Fade::new(at(rise), was.fade_in.shape)), fade_out: Some(Fade::new(at(fall), was.fade_out.shape)), ..ClipSet::default() };
                cx.actions.push(edit(id, Edit::Clips { clips: vec![clip], set }, Some(held.run())));
            }
            Hit::Range(range) => {
                let part = range.map(|[a, b]| Loop { from: at(a), to: at(b) }).filter(|l| l.from < l.to);
                if part != project.loop_points {
                    cx.actions.push(edit(id, Edit::Repeat(part), Some(held.run())));
                }
            }
            Hit::Muted(track) => {
                let track = u64::from(track);
                let mute = Some(!project.track(track).ok()?.mute);
                cx.actions.push(edit(id, Edit::Track { track, set: TrackSet { mute, ..TrackSet::default() } }, None));
            }
            Hit::High { track, high } => {
                self.highs.insert(track, high);
            }
            Hit::Open(_) => cx.show_pane(PROPERTIES),
            Hit::Menu { on, at } => {
                menu::open_here(cx.ui, MENU);
                return Some((on, at));
            }
            Hit::Play => super::play(cx, id),
            Hit::Delete => super::remove(cx, id),
            Hit::Duplicate => super::ask(cx, id, Edit::Double(None)),
            Hit::Dropped { what, track, at: to } => {
                if let Cargo::Tag { path, .. } = what.what {
                    cx.actions.push(act(MixAction::Take { mix: id, sound: path, track: track.map(u64::from), at: at(to) }));
                }
            }
            Hit::Spread { .. } | Hit::KeysMoved { .. } | Hit::AddKey { .. } | Hit::Folded(_) => {}
        }
        None
    }

    /// Look at the stretch, the picked clips or all of it.
    pub(super) fn find(&mut self, project: &Project) {
        if self.span.near() {
            return;
        }
        let ends = self.picked.clips.iter().filter_map(|c| project.clip(*c).ok()).map(|c| (c.at, c.end()));
        match ends.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1))) {
            Some((from, to)) => {
                let [a, b] = [from, to].map(|f| secs(f, project.rate));
                let edge = (b - a) * 0.2;
                self.span.look(Some([a - edge, b + edge]));
            }
            None => self.span.fit(),
        }
    }
}

/// What a change with no stretch and no clip picked is on: everything.
pub(super) fn all(project: &Project) -> Option<Selection> {
    let tracks: Vec<u64> = project.tracks.iter().map(|t| t.id).collect();
    (project.end() > 0).then(|| Selection { from: 0, to: project.end(), tracks })
}

/// `change` of what is picked, or of all of it.
pub(super) fn change(change: Change) -> Edit {
    Edit::Change { on: None, change }
}

/// Whether there is something on `on` to change.
pub(super) fn holds(project: &Project, on: &On) -> bool {
    match on {
        On::Clips(ids) => !ids.is_empty(),
        On::Range(s) => project.tracks.iter().filter(|t| s.tracks.contains(&t.id)).any(|t| t.clips.iter().any(|c| c.at < s.to && c.end() > s.from)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_and_its_frame_go_there_and_back() {
        for rate in [11_025, 22_050, 44_100, 48_000] {
            for f in [0, 1, 17, 22_051, 1_234_567, 4_000_001] {
                assert_eq!(frames(secs(f, rate), rate), f, "{f} at {rate}");
            }
        }
    }

    #[test]
    fn a_drag_of_an_end_says_which_and_where() {
        let mut p = Project::new(44_100);
        p.sources.insert("a".into(), sound_edit::project::Source { file: "a.wav".into(), frames: 1000, edits: Vec::new() });
        let track = p.add_track("One");
        let id = p.insert_clip(track, "a", 100).unwrap();
        let clip = p.clip(id).unwrap();
        let to = |a, b| trimmed(clip, secs(a, 44_100), secs(b, 44_100), 44_100);
        assert_eq!(to(100, 1100), None);
        assert_eq!(to(150, 1100), Some((Edge::Start, 150)));
        assert_eq!(to(100, 900), Some((Edge::End, 900)));
        // Ten minutes in, where a time is not exact to the frame.
        let late = sound_edit::project::Clip { at: 26_460_001, ..clip.clone() };
        assert_eq!(trimmed(&late, secs(late.at, 44_100), secs(late.end(), 44_100), 44_100), None);
        assert!(holds(&p, &On::Range(all(&p).unwrap())));
        assert!(!holds(&p, &On::Range(Selection { from: 0, to: 100, tracks: vec![track] })));
    }
}
