//! The sample view. Every point in a stroke is a clip-local frame.

use dear_imgui_rs::MouseButton;
use sound_edit::Project;
use sound_edit::fx::{SampleChannel, SampleEdit, SamplePoint};
use sound_edit::project::{Clip, Track};

use super::{Held, act, edit};
use super::tracks::{Labels, mix_control};
use crate::app::App;
use crate::app::mixes::{Edit, Editing, Mix, MixAction};
use crate::ui::kit::audio::pencil as kit;
use crate::ui::kit::layout::{Area, Dock, Len, Pad};
use crate::ui::kit::timeline::{audio, labels};
use crate::ui::kit::{tokens::space, words};
use crate::ui::shell::Cx;

const SAMPLES: usize = 64;

/// Choose the picked clip or the one at the playhead on the picked track.
fn clip(mix: &Mix, head: u64) -> Result<(u64, &Clip), &'static str> {
    fn at(track: &Track, head: u64) -> Option<&Clip> {
        track.clips.iter().rev().find(|c| (c.at..c.end()).contains(&head))
    }

    let tracks = &mix.project().tracks;
    match mix.picked.as_slice() {
        [clip] => tracks.iter().find_map(|track| track.clips.iter().find(|c| c.id == *clip).map(|c| (track.id, c)))
            .ok_or("Pick a clip to draw its samples"),
        [] => {
            if let Some(track) = mix.lane.and_then(|id| mix.project().track(id).ok()) {
                return at(track, head).map(|c| (track.id, c)).ok_or("Move the playhead over a clip on the picked track");
            }
            tracks.iter().find_map(|track| at(track, head).map(|c| (track.id, c))).ok_or("Pick a clip or move the playhead over one")
        }
        _ => Err("Pick a single clip to draw its samples"),
    }
}

pub(super) fn available(app: &App, id: u64) -> Option<&'static str> {
    if app.mix_recorder(id).is_some_and(|r| r.is_taking()) {
        return Some("End the take before drawing samples");
    }
    let Ok(mix) = app.mixes.get(id) else { return Some("Open a sound to draw its samples") };
    clip(mix, app.mix_head(id)).err()
}

#[derive(Clone, Copy)]
struct Window {
    mix: u64,
    track: u64,
    clip: u64,
    /// The first frame in sight and the picked sample, relative to the clip.
    from: u64,
    selected: u64,
}

impl Window {
    fn new(mix: u64, track: u64, clip: &Clip, head: u64) -> Self {
        let selected = head.saturating_sub(clip.at).min(clip.frames().saturating_sub(1));
        let from = selected.saturating_sub(SAMPLES as u64 / 2).min(clip.frames().saturating_sub(SAMPLES as u64));
        Self { mix, track, clip: clip.id, from, selected }
    }

    fn count(self, clip: &Clip) -> usize {
        clip.frames().saturating_sub(self.from).min(SAMPLES as u64) as usize
    }

    fn seek(&mut self, at: u64, clip: &Clip) {
        let end = clip.frames().saturating_sub(1);
        self.selected = at.min(end);
        if self.selected < self.from || self.selected >= self.from + SAMPLES as u64 {
            self.from = self.selected.saturating_sub(SAMPLES as u64 / 2).min(clip.frames().saturating_sub(SAMPLES as u64));
        }
    }
}

struct Stroke {
    run: u64,
    before: Vec<[f32; 2]>,
    values: [Option<f32>; SAMPLES],
    previous: Option<(usize, f32)>,
}

impl Stroke {
    fn new(run: u64, before: &[[f32; 2]]) -> Self {
        Self { run, before: before.to_vec(), values: [None; SAMPLES], previous: None }
    }

    /// The last pass of the pencil wins, including samples between events.
    fn draw(&mut self, index: usize, value: f32) -> bool {
        if self.previous == Some((index, value)) {
            return false;
        }
        let (from, old) = self.previous.unwrap_or((index, value));
        if index == from {
            self.values[index] = Some(value);
        } else {
            for n in index.min(from)..=index.max(from) {
                let along = (n as f32 - from as f32) / (index as f32 - from as f32);
                self.values[n] = Some((old + along * (value - old)).clamp(-1.0, 1.0));
            }
        }
        self.previous = Some((index, value));
        true
    }

    fn emit(&self, cx: &mut Cx<'_, '_>, window: Window) {
        let points = self.values.iter().enumerate().filter_map(|(n, value)| {
            Some(SamplePoint { frame: window.from + n as u64, value: (*value)? })
        }).collect();
        let change = Editing::Samples { clip: window.clip, edit: SampleEdit::Draw { channel: SampleChannel::Both, points } };
        cx.actions.push(edit(window.mix, Edit::Editing(change), Some(self.run)));
        if cx.app.mix_playing() != Some(window.mix)
            && let Ok(mix) = cx.app.mixes.get(window.mix)
            && let Ok(clip) = mix.project().clip(window.clip)
        {
            // Listen to the surrounding sound at its normal speed.
            let around = u64::from(mix.rate()) / 125;
            let at = clip.at + window.selected.saturating_sub(around);
            cx.actions.push(act(MixAction::Seek { mix: window.mix, at, heard: true }));
        }
    }
}

#[derive(Default)]
pub(super) struct Pencil {
    window: Option<Window>,
    labels: Labels,
    stroke: Option<Stroke>,
    /// Ignore the remainder of a press that Escape cancelled.
    dropped: bool,
}

impl Pencil {
    pub(super) fn reset(&mut self) {
        self.window = None;
        self.stroke = None;
        self.dropped = false;
    }

    /// The exact count and time in view, for the status bar.
    pub(super) fn shown(&self, app: &App, id: u64) -> Option<(usize, f64)> {
        let window = self.window.filter(|w| w.mix == id)?;
        let mix = app.mixes.get(id).ok()?;
        let n = window.count(mix.project().clip(window.clip).ok()?);
        Some((n, 1000.0 * n as f64 / f64::from(mix.rate())))
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, id: u64, held: &mut Held) {
        let ui = cx.ui;
        let mouse = ui.is_mouse_down(MouseButton::Left);
        if !mouse && !ui.is_mouse_released(MouseButton::Left) {
            self.stroke = None;
            self.dropped = false;
        }
        let Ok(mix) = cx.app.mixes.get(id) else { return };
        let project = mix.project().clone();
        let head = cx.app.mix_head(id);
        let current = self.window.filter(|w| w.mix == id && project.clip(w.clip).is_ok() && project.track(w.track).is_ok())
            .filter(|w| mix.picked.is_empty() || mix.picked.as_slice() == [w.clip]);
        let mut window = match current {
            Some(w) => w,
            None => match clip(mix, head) {
                Ok((track, clip)) => {
                    self.stroke = None;
                    Window::new(id, track, clip, head)
                }
                Err(why) => {
                    words::muted(ui, why);
                    self.reset();
                    return;
                }
            },
        };
        let Ok(clip) = project.clip(window.clip) else { return };
        if window.selected >= clip.frames() {
            window = Window::new(id, window.track, clip, clip.end().saturating_sub(1));
            self.stroke = None;
        }
        self.window = Some(window);
        let count = window.count(clip);
        let data = match mix.sample_frames(clip.id, window.from, window.from + count as u64) {
            Ok(raw) => raw.chunks_exact(2).map(|s| [s[0], s[1]]).collect::<Vec<_>>(),
            Err(why) => {
                words::muted(ui, why);
                return;
            }
        };
        let start = clip.at + window.from;
        let end = start + count as u64;
        let head_in_sight = (start..end).contains(&head).then(|| (head - start) as usize);
        let mut samples = data.clone();
        let mut painted = [false; SAMPLES];
        if let Some(stroke) = &self.stroke {
            for (n, to) in stroke.values.iter().take(count).enumerate() {
                if let Some(value) = *to {
                    samples[n] = [value; 2];
                    painted[n] = true;
                }
            }
        }
        let rate = f64::from(project.rate);
        let rail = kit::RAIL.min(cx.room[0] * 0.6);
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        let mut hit = dock.top(kit::RULER, |row| {
            let parts = row.columns(&[Len::Is(rail), Len::REST], 0.0);
            let time = head as f64 / rate;
            let length = project.end() as f64 / rate;
            parts[0].pad(Pad::sides(space::EDGE, 3.0)).draw(ui, |_| words::body(ui, format!("{time:.5} s  of {length:.2} s")));
            kit::ruler(ui, parts[1], start, count, project.rate, head_in_sight)
        }).flatten();
        let label = dock.top(labels::HEIGHT, |row| {
            // The samples sit at the centre of their frame, as on the ruler.
            let sight = [start as f64 - 0.5, end as f64 - 0.5].map(|f| f / rate);
            let head = head as f64 / rate;
            Labels::band(ui, &project, row.size(), rail, sight, head)
        }).flatten();
        let rest = dock.rest();
        let note = if painted.iter().any(|&v| v) {
            let n = painted.iter().filter(|&&v| v).count();
            let noun = if n == 1 { "sample" } else { "samples" };
            let at = (clip.at + window.selected) as f64 / rate;
            format!("{n} {noun} drawn   {at:.5} s")
        } else {
            String::new()
        };
        let graph = kit::Samples {
            id: "##sound-samples",
            before: self.stroke.as_ref().map_or(&[], |stroke| stroke.before.as_slice()),
            samples: &samples, drawn: &painted,
            selected: window.selected.saturating_sub(window.from) as usize,
            head: head_in_sight, note: &note,
        };
        rest.scroll(ui, "##sound-pencil-tracks", |col| {
            for track in &project.tracks {
                let selected = window.track == track.id;
                col.band(if selected { kit::HEIGHT } else { kit::TRACK }, |row| {
                    let parts = row.columns(&[Len::Is(rail), Len::REST], 0.0);
                    track_tools(parts[0], cx, id, track, selected, held);
                    if selected {
                        hit = graph.show(ui, parts[1]).or(hit);
                    } else {
                        let Ok(mix) = cx.app.mixes.get(id) else { return };
                        kit::lane(parts[1], &lane_samples(mix, track, start, end), head_in_sight);
                    }
                });
            }
        });
        self.labels.input(cx, id, &project, label);
        match hit {
            Some(kit::Hit::Cancel) => {
                if let Some(stroke) = self.stroke.take() {
                    cx.actions.push(act(MixAction::PutBack { mix: id, run: stroke.run }));
                }
                self.dropped = true;
            }
            Some(kit::Hit::Draw(n, value)) if !self.dropped && n < data.len() && (mouse || self.stroke.is_some()) => {
                window.selected = window.from + n as u64;
                let stroke = self.stroke.get_or_insert_with(|| Stroke::new(held.fresh(), &data));
                if stroke.draw(n, value) {
                    stroke.emit(cx, window);
                }
            }
            Some(kit::Hit::Level(by)) => {
                let n = window.selected.saturating_sub(window.from) as usize;
                if let Some([value, _]) = data.get(n).copied() {
                    let to = (value + by).clamp(-1.0, 1.0);
                    if to != value {
                        let mut stroke = Stroke::new(held.fresh(), &data);
                        stroke.draw(n, to);
                        stroke.emit(cx, window);
                    }
                }
            }
            Some(kit::Hit::Step(by)) => {
                window.seek(window.selected.saturating_add_signed(by), clip);
                seek(cx, id, clip.at + window.selected);
            }
            Some(kit::Hit::Pick(n)) => {
                window.seek(window.from + n as u64, clip);
                seek(cx, id, clip.at + window.selected);
            }
            _ => {}
        }
        if !mouse {
            self.stroke = None;
            self.dropped = false;
        }
        self.window = Some(window);
    }
}

fn seek(cx: &mut Cx<'_, '_>, id: u64, at: u64) {
    cx.actions.push(act(MixAction::Seek { mix: id, at, heard: false }));
}

fn lane_samples(mix: &Mix, track: &Track, start: u64, end: u64) -> Vec<Option<f32>> {
    let mut samples = vec![None; (end - start) as usize];
    for clip in &track.clips {
        let from = start.max(clip.at);
        let to = end.min(clip.end());
        if from < to
            && let Ok(data) = mix.sample_frames(clip.id, from - clip.at, to - clip.at)
        {
            for (n, s) in data.chunks_exact(2).enumerate() {
                let sample = &mut samples[(from - start) as usize + n];
                *sample = Some(sample.unwrap_or(0.0) + (s[0] + s[1]) * 0.5);
            }
        }
    }
    samples
}

fn track_tools(area: Area, cx: &mut Cx<'_, '_>, id: u64, track: &Track, selected: bool, held: &mut Held) {
    use crate::ui::kit::tokens as t;
    let ui = cx.ui;
    let mut dock = Dock::new(ui, area.paint(if selected { t::SELECTED } else { t::PANE }));
    dock.top(24.0, |row| {
        let name = row.pad(Pad { left: space::EDGE, right: 56.0, ..Pad::all(3.0) });
        name.draw(ui, |area| words::body(ui, words::fit(ui, &track.name, area.width())));
    });
    let controls = audio::Controls {
        gain_db: track.gain_db as f32, pan: track.pan as f32, mute: track.mute, solo: track.solo,
        display: audio::Display::Wave, detail: selected, pencil: true,
    };
    if let Some(hit) = controls.show(ui, &format!("sound-pencil-{}", track.id), area) {
        mix_control(cx, id, track.id, held, hit);
    }
}
