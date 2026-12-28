//! The document: the sound's tracks on the kit's timeline, each clip with
//! its waveform. What is picked is the sound's own (`app::mixes::Mix`), so
//! a call and the pointer see the same.

use std::collections::{BTreeMap, BTreeSet};

use dear_imgui_rs::{TextureId, Ui};
use sound_edit::Project;
use sound_edit::envelope::Fade;
use sound_edit::project::{Change, Edge, Loop, On, Ripple, Selection};

use super::line::Points;
use super::{Held, MENU, PROPERTIES, act, ask, edit, heard, look};
use crate::app::App;
use crate::app::mixes::{ClipSet, Edit, Editing, LineOp, Lines, Look, Mix, MixAction, TrackSet, Whose};
use crate::ui::kit::button::Button;
use crate::ui::kit::drag::{Cargo, Carried};
use crate::ui::kit::field::{Number, TextField};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::{form::Property, layout, menu, words};
use crate::ui::kit::timeline::{Clip, Clock, Hit, Item, Span, Stretch, Timeline, Track, Wave, ink};
use crate::ui::kit::timeline::{audio, labels};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::KEYFRAME;
use crate::ui::shell::Cx;

/// The most columns a waveform is worked out in.
const COLUMNS: f32 = 4096.0;
/// The timeline's number for the take that is being recorded.
const GROWING: u32 = u32::MAX;
const LABEL_MENU: &str = "##sound-label";

/// One label's draft belongs to this view until saved or dismissed.
#[derive(Default)]
pub(super) struct Labels {
    draft: Option<Draft>,
}

struct Draft {
    id: Option<u64>,
    from: u64,
    to: u64,
    text: String,
}

impl Labels {
    pub(super) fn band(
        ui: &Ui,
        project: &Project,
        room: [f32; 2],
        rail: f32,
        sight: [f64; 2],
        head: f64,
    ) -> Option<labels::Hit> {
        let rate = f64::from(project.rate);
        let marks: Vec<_> = project.marks.iter().map(|mark| labels::Label {
            id: mark.id, from: mark.from as f64 / rate, to: mark.to as f64 / rate, text: &mark.text,
        }).collect();
        labels::show(ui, room, rail, sight, head, &marks)
    }

    pub(super) fn input(&mut self, cx: &mut Cx<'_, '_>, id: u64, project: &Project, hit: Option<labels::Hit>) {
        let ui = cx.ui;
        if let Some(hit) = hit {
            let (draft, anchor) = match hit {
                labels::Hit::Add(anchor) => {
                    let head = cx.app.mix_head(id);
                    let (from, to) = cx.app.mixes.get(id).ok().and_then(|mix| mix.stretch.as_ref())
                        .map_or((head, head), |s| (s.from, s.to));
                    (Draft { id: None, from, to, text: String::new() }, anchor)
                }
                labels::Hit::Edit(id, anchor) => {
                    let Some(mark) = project.marks.iter().find(|mark| mark.id == id) else { return };
                    (Draft { id: Some(id), from: mark.from, to: mark.to, text: mark.text.clone() }, anchor)
                }
            };
            self.draft = Some(draft);
            menu::open_at(ui, LABEL_MENU, Some(anchor));
        }
        let Some(_menu) = menu::popup(ui, LABEL_MENU) else {
            self.draft = None;
            return;
        };
        let Some(draft) = &mut self.draft else { return };
        let rate = project.rate;
        let (save, remove) = layout::column_wide(ui, 240.0, |col| {
            let named = col.put(|w| TextField::new("sound-label-name", Tip::new("Label", "Name of this part of the sound"), "Label", w)
                .on_return().select_all().show(ui, &mut draft.text));
            for (key, name, value) in [("sound-label-from", "From", &mut draft.from), ("sound-label-to", "To", &mut draft.to)] {
                let tip = Tip::new(name, "Time in the sound. Use the same time for a point label");
                col.put(|_| {
                    Property { id: key, tip, ..Property::default() }.show(ui, |width, _| {
                        let mut seconds = secs(*value, rate);
                        let high = secs(project.end().max(*value), rate);
                        if Number::new(key, tip, width).step(0.01, 4).unit("s").ends([0.0, high]).show(ui, &mut seconds) {
                            *value = frames(seconds, rate);
                        }
                    });
                });
            }
            let off = if draft.text.trim().is_empty() {
                Some("Give the label a name")
            } else if draft.from > draft.to {
                Some("The label ends before it starts")
            } else {
                None
            };
            if let Some(why) = off {
                col.put(|_| words::muted(ui, why));
            }
            let save = col.put(|w| Button::new("sound-label-save", "Save label", "Keeps the name and times as one change")
                .width(w).off(off).show(ui));
            let remove = draft.id.is_some() && col.put(|w| Button::new("sound-label-remove", "Remove label", "Removes the label and leaves the audio")
                .width(w).show(ui));
            (save || (named && off.is_none()), remove)
        });
        if save || remove {
            let op = if remove {
                Editing::RemoveLabel(draft.id.expect("only an existing label can be removed"))
            } else {
                Editing::Label { id: draft.id, from: draft.from, to: draft.to, text: draft.text.trim().to_owned() }
            };
            ask(cx, id, Edit::Editing(op));
            ui.close_current_popup();
            self.draft = None;
        }
    }
}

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

/// What is drawn of a clip: the part of it in sight, as a waveform or as a
/// spectrogram.
#[derive(Default)]
struct Drawn {
    over: [f32; 2],
    columns: Vec<[f32; 2]>,
    picture: Option<TextureId>,
}

/// What the pictures of sound `id` on the GPU are called, up to the clip.
pub(super) fn picture_of(id: u64) -> String {
    format!("sound-spectrogram-{id}-")
}

/// The frequencies written beside a spectrogram `tall` points tall, by how
/// far up it they are.
fn hertz(look: &Look, rate: u32, tall: f32) -> Vec<(f32, &'static str)> {
    /// The ones to have first come first.
    const SAID: [(f64, &str); 10] = [
        (1000.0, "1 kHz"),
        (10_000.0, "10 kHz"),
        (100.0, "100 Hz"),
        (5000.0, "5 kHz"),
        (500.0, "500 Hz"),
        (2000.0, "2 kHz"),
        (200.0, "200 Hz"),
        (15_000.0, "15 kHz"),
        (50.0, "50 Hz"),
        (3000.0, "3 kHz"),
    ];
    /// The room one takes, points.
    const APART: f32 = 13.0;
    let [low, high] = look.ends(rate);
    let mut out: Vec<(f32, &str)> = Vec::new();
    for (hz, words) in SAID.into_iter().filter(|(hz, _)| low < *hz && *hz < high) {
        let up = look.scale.up(hz, low, high) as f32;
        if out.iter().all(|(other, _)| (other - up).abs() * tall >= APART) {
            out.push((up, words));
        }
    }
    out
}

/// How a sound is looked at.
pub(super) struct View {
    pub span: Span,
    highs: BTreeMap<u32, f32>,
    picked: Picked,
    /// Where the clips in hand were when they were taken, by the step they
    /// make.
    taken: Option<(u64, BTreeMap<u32, u64>)>,
    pub points: Points,
    /// The volume point the press in hand made, by the step it is in: the
    /// drag that goes on from it is the same step.
    made: Option<(u64, (Whose, LineOp))>,
    /// Spectrograms were on show.
    pictured: bool,
    labels: Labels,
}

impl Default for View {
    fn default() -> Self {
        Self { span: Span::sound_editor(), highs: BTreeMap::new(), picked: Picked::default(), taken: None, points: Points::default(), made: None, pictured: false, labels: Labels::default() }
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
        let clips: Vec<u64> = self.span.picked.iter().filter_map(|i| if let Item::Clip(c) = i { Some(u64::from(*c)) } else { None }).filter(|c| *c != u64::from(GROWING)).collect();
        let of = |clip: u64| mix.project().tracks.iter().find(|t| t.clips.iter().any(|c| c.id == clip)).map(|t| t.id);
        let line = self.point_ids().next().and_then(|k| match self.points.of(k)?.0 {
            Whose::Clip(clip) => of(clip),
            Whose::Track(track) => Some(track),
            Whose::Mix => None,
        });
        let named = self.span.tracks().first().map(|t| u64::from(*t)).or(line);
        let stretch = self.span.stretch.as_ref().map(|s| Selection { from: frames(s.from, rate), to: frames(s.to, rate), tracks: s.tracks.iter().map(|t| u64::from(*t)).collect() });
        let lane = named.or_else(|| clips.first().and_then(|c| of(*c))).or(stretch.as_ref().and_then(|s| s.tracks.first().copied())).or(mix.lane);
        self.picked = Picked { stretch: stretch.filter(|s| s.from < s.to), clips, lane };
        (mix.stretch, mix.picked, mix.lane) = (self.picked.stretch.clone(), self.picked.clips.clone(), lane);
        // What repeats may be the stretch.
        app.mix_follow(id);
    }

    /// How tall a track is.
    fn high(&self, track: u32, selected: bool) -> f32 {
        self.highs.get(&track).copied().unwrap_or(if selected { audio::DETAIL } else { audio::COMPACT })
    }

    fn point_ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.span.picked.iter().filter_map(|i| if let Item::Key(k) = i { Some(*k) } else { None })
    }

    /// Whether volume points are picked.
    pub(super) fn has_points(&self) -> bool {
        self.point_ids().next().is_some()
    }

    /// The volume point that is picked alone, and its place in its line.
    pub(super) fn point(&self) -> Option<(Whose, usize)> {
        let mut ids = self.point_ids();
        ids.next().filter(|_| ids.next().is_none()).and_then(|k| self.points.of(k))
    }

    pub(super) fn drop_points(&mut self) {
        self.span.picked.retain(|i| !matches!(i, Item::Key(_)));
    }

    /// Take the picked volume points away.
    pub(super) fn remove_points(&mut self, cx: &mut Cx<'_, '_>, id: u64, project: &Project) {
        let ops = self.points.remove(project, self.point_ids());
        self.drop_points();
        if !ops.is_empty() {
            ask(cx, id, Edit::Line(ops));
        }
    }

    /// Put a volume point at the playhead, on the line as it is there.
    pub(super) fn add_point(&mut self, cx: &mut Cx<'_, '_>, id: u64, project: &Project) {
        let at = cx.app.mix_head(id);
        let Ok(mix) = cx.app.mixes.get(id) else { return };
        let lane = mix.lane.or(project.tracks.first().map(|t| t.id));
        let (whose, at) = if mix.look.lines == Lines::Tracks {
            let Some(track) = lane else { return };
            (Whose::Track(track), at)
        } else {
            let there = |c: &&sound_edit::project::Clip| c.at <= at && at <= c.end();
            let all = || project.tracks.iter().flat_map(|t| &t.clips).filter(there);
            let on_lane = lane.and_then(|t| project.track(t).ok()).and_then(|t| t.clips.iter().find(there));
            let Some(clip) = all().find(|c| mix.picked.contains(&c.id)).or(on_lane).or(all().next()) else {
                cx.app.info("No clip is at the playhead to put a volume point on");
                return;
            };
            (Whose::Clip(clip.id), at - clip.at)
        };
        self.points.fresh = Some((whose, at));
        ask(cx, id, Edit::Line(vec![(whose, LineOp::Add { at, db: None })]));
    }

    /// The take that is being recorded as it is drawn, with its track.
    fn growing(&self, app: &mut App, id: u64, project: &Project, [left, right]: [f32; 2], wide: f32) -> Option<(u64, Drawn)> {
        let r = app.mix_recorder_mut(id)?;
        let (at, track) = r.place()?;
        let track = track.filter(|&t| project.track(t).is_ok()).or(project.tracks.first().map(|t| t.id))?;
        let at = secs(at, project.rate);
        let over = [at.max(left), (at + r.seconds() as f32).min(right)];
        if over[1] <= over[0] {
            return Some((track, Drawn { over: [at, at + r.seconds() as f32], ..Drawn::default() }));
        }
        let width = ((over[1] - over[0]) / (right - left) * wide).ceil().clamp(1.0, COLUMNS) as usize;
        let [from, to] = over.map(|s| f64::from(s - at));
        Some((track, Drawn { over, columns: r.shape(from, to, width), picture: None }))
    }

    /// The tracks over `cx.room`, and what was done to them.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, id: u64, project: &Project, held: &mut Held, free: bool) -> Option<(Option<Item>, f32)> {
        self.follow(cx.app, id);
        let look = cx.app.mixes.get(id).map(|m| m.look.clone()).unwrap_or_default();
        let over = self.points.over(project, look.lines);
        // A point that is not on show is not picked.
        let shown: BTreeSet<u32> = over.iter().flat_map(|o| &o.keys).map(|k| k.id).collect();
        self.span.picked.retain(|i| !matches!(i, Item::Key(k) if !shown.contains(k)));
        let mut over = over.into_iter();
        if let Some(key) = self.points.arrived(project) {
            self.span.pick(Item::Key(key));
            self.tell(cx.app, id);
        }
        let rate = project.rate;
        let taken = cx.app.mix_recorder(id).filter(|r| r.is_taking()).map_or(0, |_| cx.app.mix_head(id));
        let length = secs(project.end().max(taken), rate);
        let ([left, right], wide) = self.span.lane(cx.room[0], length);
        let selected = self.picked.lane.or_else(|| project.tracks.first().map(|t| t.id));
        let detail = |id| selected == Some(id);
        let display = |id| {
            if !look.spectrograms.contains(&id) { audio::Display::Wave }
            else if look.spectrogram_with_wave.contains(&id) { audio::Display::Both }
            else { audio::Display::Pitches }
        };
        let sharp = cx.ui.io().display_framebuffer_scale().map(|s| s.clamp(1.0, 2.0));
        let mut waves: BTreeMap<u64, Drawn> = BTreeMap::new();
        if let Ok(mix) = cx.app.mixes.get_mut(id) {
            for (t, c) in project.tracks.iter().flat_map(|t| t.clips.iter().map(move |c| (t, c))) {
                let mut drawn = Drawn { over: [secs(c.at, rate).max(left), secs(c.end(), rate).min(right)], ..Drawn::default() };
                let [from, to] = drawn.over;
                if to > from {
                    let width = (to - from) / (right - left) * wide;
                    let own = drawn.over.map(|at| f64::from(at) * f64::from(rate) - c.at as f64);
                    if display(t.id).pitches() {
                        let tall = display(t.id).wave_height(Wave::body(self.high(t.id as u32, detail(t.id))));
                        let size = [width * sharp[0], tall * sharp[1]].map(|v| v.ceil().clamp(1.0, COLUMNS) as usize);
                        let picture = mix.spectrogram(c.id, own[0], own[1], size);
                        drawn.picture = picture.and_then(|p| cx.studio.map_list.picture(cx.gpu, &format!("{}{}", picture_of(id), c.id), &p));
                    }
                    if display(t.id).wave() || drawn.picture.is_none() {
                        drawn.columns = mix.columns(c.id, own[0], own[1], width.ceil().clamp(1.0, COLUMNS) as usize);
                    }
                }
                waves.insert(c.id, drawn);
            }
        }
        let growing = self.growing(cx.app, id, project, [left, right], wide);
        let was = std::mem::replace(&mut self.pictured, !look.spectrograms.is_empty());
        if was && !self.pictured {
            cx.studio.map_list.forget(cx.gpu, &picture_of(id));
        }
        let scales: Vec<Vec<(f32, &str)>> = project.tracks.iter().map(|t| {
            let mode = display(t.id);
            if mode.pitches() { hertz(&look, rate, mode.wave_height(Wave::body(self.high(t.id as u32, detail(t.id))))) }
            else { Vec::new() }
        }).collect();
        let tracks: Vec<Track<'_>> = project
            .tracks
            .iter()
            .zip(&scales)
            .map(|(t, scale)| {
                let silent = !project.audible(t);
                // The take that is heard is drawn over the others.
                let mut order: Vec<&sound_edit::project::Clip> = t.clips.iter().collect();
                order.sort_by_key(|c| !(c.take && c.mute));
                let clips = order.into_iter().map(|c| Clip {
                    id: c.id as u32,
                    from: secs(c.at, rate),
                    to: secs(c.end(), rate),
                    name: &c.name,
                    does: "Drag its name to move it, its ends to show more or less, its corners to fade it. Drag over the waveform to pick a stretch",
                    colour: ink::SOUND,
                    moves: true,
                    trims: [true; 2],
                    fades: Some([secs(c.fade_in.len, rate), secs(c.fade_out.len, rate)]),
                    wave: waves.get(&c.id).map(|d| Wave { over: d.over, columns: &d.columns, picture: d.picture }),
                    faint: c.mute || silent,
                    ..Clip::default()
                });
                let growing = growing.iter().filter(|g| g.0 == t.id).map(|(_, taken)| Clip {
                    id: GROWING,
                    from: taken.over[0],
                    to: taken.over[1],
                    name: "Recording",
                    does: "The take so far. It is a clip as soon as it ends",
                    colour: ink::SOUND,
                    wave: Some(Wave { over: taken.over, columns: &taken.columns, picture: None }),
                    ..Clip::default()
                });
                let over = over.next().unwrap_or_default();
                Track {
                    id: t.id as u32,
                    icon: Some(Icon::Wave),
                    name: &t.name,
                    does: "A track of sound. Paste and Import go on the picked one",
                    high: self.high(t.id as u32, detail(t.id)),
                    scale,
                    audio: Some(audio::Controls {
                        gain_db: t.gain_db as f32, pan: t.pan as f32, mute: t.mute, solo: t.solo,
                        display: display(t.id), detail: detail(t.id), pencil: false,
                    }),
                    clips: clips.chain(growing).collect(),
                    muted: Some(t.mute),
                    lines: over.lines,
                    inks: &[KEYFRAME],
                    keys: over.keys,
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
        let mut label = None;
        let head = cx.app.mix_head(id) as f64 / f64::from(rate);
        let (hits, controls) = line.show_with_band(cx.ui, cx.room, &mut self.span, labels::HEIGHT, |room, rail, sight| {
            label = Labels::band(cx.ui, project, room, rail, sight.map(f64::from), head);
        });
        self.labels.input(cx, id, project, label);
        let mut menu = None;
        for hit in hits {
            menu = self.hit(cx, id, project, held, look.lines, hit).or(menu);
        }
        for (track, hit) in controls {
            mix_control(cx, id, u64::from(track), held, hit);
        }
        menu
    }

    /// Does `hit`. What a menu was asked for, and when.
    fn hit(&mut self, cx: &mut Cx<'_, '_>, id: u64, project: &Project, held: &mut Held, lines: Lines, hit: Hit) -> Option<(Option<Item>, f32)> {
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
            Hit::Switched(track) => heard(cx.app, id, u64::from(track)),
            Hit::High { track, high } => {
                self.highs.insert(track, high);
            }
            Hit::Open(_) => cx.show_pane(PROPERTIES),
            Hit::Menu { on, at, anchor } => {
                menu::open_at(cx.ui, MENU, anchor);
                return Some((on, at));
            }
            Hit::Play => super::play(cx, id),
            Hit::AddKey { track, at: to, value: Some(value) } => {
                let run = held.run();
                let add = Points::add(project, lines, u64::from(track), at(to), value)?;
                self.made = Some((run, add.clone()));
                cx.actions.push(edit(id, Edit::Line(vec![add]), Some(run)));
            }
            Hit::KeysMoved { keys, .. } => {
                let run = held.run();
                // A step is made again whole each frame, with the point the
                // press began it with.
                let made = self.made.iter().filter(|m| m.0 == run).map(|m| m.1.clone());
                let ops = made.chain(self.points.drag(project, &keys, run)).collect();
                cx.actions.push(edit(id, Edit::Line(ops), Some(run)));
            }
            Hit::Delete if self.has_points() => self.remove_points(cx, id, project),
            Hit::Delete => super::remove(cx, id),
            // A point has no copy.
            Hit::Duplicate if self.has_points() => {}
            Hit::Duplicate => ask(cx, id, Edit::Double(None)),
            Hit::Dropped { what, track, at: to } => {
                if let Cargo::Tag { path, .. } = what.what {
                    cx.actions.push(act(MixAction::Take { mix: id, sound: path, track: track.map(u64::from), at: at(to) }));
                }
            }
            // K is the page's own.
            Hit::Kept { .. } | Hit::Spread { .. } | Hit::AddKey { value: None, .. } | Hit::Folded(_) => {}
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

    /// The zoom slider spans the whole sound down to a window of 64 samples.
    pub(super) fn zoom(&mut self, project: &Project, head: u64, fraction_set: Option<f32>) -> f32 {
        let full = secs(project.end(), project.rate);
        let close = secs(64, project.rate).min(full);
        if close <= 0.0 || full <= close {
            return 0.0;
        }
        let range = (full / close).ln();
        if let Some(fraction) = fraction_set {
            let fraction = fraction.clamp(0.0, 1.0);
            if fraction == 0.0 {
                self.span.fit();
            } else {
                let shown = full * (-range * fraction).exp();
                let from = (secs(head, project.rate) - shown * 0.5).clamp(0.0, (full - shown).max(0.0));
                self.span.look(Some([from, from + shown]));
            }
            return fraction;
        }
        self.span.sight().map_or(0.0, |[from, to]| ((full / (to - from)).ln() / range).clamp(0.0, 1.0))
    }
}

/// Apply the same mixer controls on the timeline and sample view.
pub(super) fn mix_control(cx: &mut Cx<'_, '_>, id: u64, track: u64, held: &mut Held, hit: audio::Hit) {
    let mut set = TrackSet::default();
    let run = match hit {
        audio::Hit::Mute(mute) => { set.mute = Some(mute); None }
        audio::Hit::Solo(solo) => { set.solo = Some(solo); None }
        audio::Hit::Volume(db) => { set.gain_db = Some(f64::from(db)); Some(held.run()) }
        audio::Hit::Pan(pan) => { set.pan = Some(f64::from(pan)); Some(held.run()) }
        audio::Hit::Display(mode) => {
            look(cx.app, id, |look| {
                if mode.pitches() { look.spectrograms.insert(track); } else { look.spectrograms.remove(&track); }
                if mode == audio::Display::Both { look.spectrogram_with_wave.insert(track); } else { look.spectrogram_with_wave.remove(&track); }
            });
            return;
        }
    };
    cx.actions.push(edit(id, Edit::Track { track, set }, run));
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
    fn the_scale_beside_a_spectrogram_has_what_there_is_room_for() {
        use sound_edit::spectrogram::Scale;
        let of = |scale, tall| hertz(&Look { scale, ..Look::default() }, 44_100, tall).into_iter().map(|h| h.1).collect::<Vec<_>>();
        assert_eq!(of(Scale::Linear, 54.0), ["1 kHz", "10 kHz"]);
        let tall = of(Scale::Log, 300.0);
        assert!(["100 Hz", "1 kHz", "10 kHz", "50 Hz"].iter().all(|w| tall.contains(w)), "{tall:?}");
        let up = hertz(&Look::default(), 44_100, 140.0);
        let at = |words: &str| up.iter().find(|h| h.1 == words).map(|h| h.0).unwrap();
        assert!(at("1 kHz") < at("5 kHz") && at("5 kHz") < at("10 kHz") && at("10 kHz") < 1.0);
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
