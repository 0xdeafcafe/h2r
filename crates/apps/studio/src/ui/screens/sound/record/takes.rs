//! Takes and picked parts on one ruler. Choosing ranges plans the comp;
//! putting them on the track changes the document in one step.

use std::collections::{BTreeMap, BTreeSet};

use sound_edit::project::{Clip, Loop, On, Ripple};
use sound_edit::take::{CompPart, CompSettings};

use crate::app::mixes::{Edit, MixAction};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::timeline::{self as time, Clock, Hit, Item, Span, Timeline, Track, Wave};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, ink};
use crate::ui::shell::Cx;

use super::super::{act, ask, tracks};

const NAMES: f32 = 160.0;
const RECORD_NAMES: f32 = 208.0;
const TAKE_HEIGHT: f32 = 74.0;
const RECORD_HEIGHT: f32 = 84.0;
const BEST_HEIGHT: f32 = 80.0;
const RECORD_BEST_HEIGHT: f32 = 72.0;
const BACKING_HEIGHT: f32 = 53.0;
const TAKE_MENU: &str = "##record-take-menu";
const BEST: u32 = u32::MAX;
const GROWING: u32 = BEST - 1;
const PARTS: u32 = BEST - 2;
const COLOURS: [[f32; 4]; 4] = [ink::THING, ink::SOUND, ink::LIGHT, ink::PERSON];

pub(super) struct Takes {
    pub parts: Vec<CompPart>,
    pub showing: bool,
    span: Span,
    pending: Option<CompPart>,
    peak_cache: BTreeMap<u64, Option<f64>>,
    peak_revision: Option<u64>,
    menu: Option<u64>,
    previewed: Option<(u64, f32, CompSettings, Vec<CompPart>)>,
}

impl Default for Takes {
    fn default() -> Self {
        Self {
            parts: Vec::new(), showing: true, span: Span::sweeping_ruler(),
            pending: None, peak_cache: BTreeMap::new(), peak_revision: None, menu: None, previewed: None,
        }
    }
}

struct Row {
    id: u32,
    clip: Clip,
    under: String,
    peaks: Vec<[f32; 2]>,
    colour: [f32; 4],
}

impl Takes {
    pub fn has_takes(&self, cx: &Cx<'_, '_>, id: u64) -> bool {
        cx.app.mixes.get(id).is_ok_and(|mix| mix.project().tracks.iter().any(|track| track.clips.iter().any(|clip| clip.take)))
    }

    pub fn track(&self, cx: &Cx<'_, '_>, id: u64) -> Option<u64> {
        let mix = cx.app.mixes.get(id).ok()?;
        let parts = self.parts.first().map(|part| part.clip);
        let picked = self.candidate(cx, id).map(|part| part.clip);
        mix.project().tracks.iter().find(|track| track.clips.iter().any(|clip| Some(clip.id) == parts.or(picked)))
            .or_else(|| mix.project().tracks.iter().find(|track| track.clips.iter().any(|clip| clip.take))).map(|track| track.id)
    }

    pub fn candidate(&self, cx: &Cx<'_, '_>, id: u64) -> Option<CompPart> {
        let mix = cx.app.mixes.get(id).ok()?;
        let picked = self.span.stretch.as_ref().and_then(|part| {
            let [row] = part.tracks.as_slice() else { return None };
            let clip = mix.project().clip(u64::from(*row)).ok()?.take.then_some(u64::from(*row))?;
            Some((clip, Some([tracks::frames(part.from, mix.rate()), tracks::frames(part.to, mix.rate())])))
        }).or_else(|| self.span.picked.iter().find_map(|item| match item {
            Item::Track(id) | Item::Clip(id) => Some((u64::from(*id), None)),
            _ => None,
        })).or_else(|| mix.picked.first().copied().map(|clip| (clip, None)))?;
        let clip = mix.project().clip(picked.0).ok()?;
        if !clip.take {
            return None;
        }
        let [from, to] = picked.1.unwrap_or([clip.at, clip.end()]).map(|frame| frame.clamp(clip.at, clip.end()));
        (from < to).then_some(CompPart { clip: clip.id, from, to })
    }

    pub fn choose(&mut self, cx: &mut Cx<'_, '_>, id: u64, part: CompPart) {
        let Ok(mix) = cx.app.mixes.get(id) else { return };
        let project = mix.project();
        let same_track = self.parts.first().is_none_or(|first| project.tracks.iter().any(|track| {
            track.clips.iter().any(|clip| clip.id == first.clip) && track.clips.iter().any(|clip| clip.id == part.clip)
        }));
        if !same_track {
            cx.app.error("The best parts must come from takes on the same track");
            return;
        }
        let mut next = Vec::with_capacity(self.parts.len() + 2);
        for was in self.parts.iter().copied() {
            if was.to <= part.from || was.from >= part.to {
                next.push(was);
            } else {
                if was.from < part.from {
                    next.push(CompPart { to: part.from, ..was });
                }
                if was.to > part.to {
                    next.push(CompPart { from: part.to, ..was });
                }
            }
        }
        next.push(part);
        next.sort_by_key(|part| part.from);
        if next.len() > 128 {
            cx.app.error("There can be at most 128 best parts");
            return;
        }
        self.parts = next;
        self.showing = true;
    }

    pub fn draw(&mut self, cx: &mut Cx<'_, '_>, id: u64, room: [f32; 2], snap: bool, joins: f32, settings: CompSettings) {
        let head = cx.app.mix_head(id);
        let running = cx.app.mix_recorder(id).is_some_and(|recorder| recorder.is_taking());
        let monitoring = cx.app.mix_recorder(id).and_then(|recorder| recorder.monitoring());
        let names = if running { RECORD_NAMES } else { NAMES };
        let high = if running { RECORD_HEIGHT } else { TAKE_HEIGHT };
        let best_high = if running { RECORD_BEST_HEIGHT } else { BEST_HEIGHT };
        self.span.take_names(names);
        let Some((rate, duration, marks, revision)) = cx.app.mixes.get(id).ok().map(|mix| {
            (mix.rate(), mix.end(), mix.project().loop_points, mix.revision)
        }) else { return };
        if !self.span.held() {
            self.span.head = tracks::secs(head, rate);
        }
        if self.peak_revision != Some(revision) {
            self.peak_cache.clear();
            self.peak_revision = Some(revision);
        }

        let growing = cx.app.mix_recorder_mut(id).filter(|r| r.is_taking()).map(|r| {
            let seconds = r.seconds();
            let from = r.place().map_or(0.0, |(at, _)| tracks::secs(at, rate));
            let bins = (room[0] - names).clamp(8.0, 2048.0) as usize;
            (from, from + seconds as f32, r.shape(0.0, seconds, bins))
        });
        let length = growing.as_ref().map_or(0.0, |(_, to, _)| *to).max(tracks::secs(duration, rate));
        let Ok(mix) = cx.app.mixes.get_mut(id) else { return };
        let project = mix.project().clone();
        self.parts.retain(|part| project.clip(part.clip).is_ok_and(|clip| clip.take && clip.at <= part.from && clip.end() >= part.to));
        let (mut rows, mut backing) = (Vec::new(), Vec::new());
        let bins = (room[0] - names).clamp(8.0, 2048.0) as usize;
        for track in &project.tracks {
            for clip in &track.clips {
                let Ok(number) = u32::try_from(clip.id) else { continue };
                if number >= PARTS - 128 {
                    continue;
                }
                if clip.take {
                    let peak = *self.peak_cache.entry(clip.id).or_insert_with(|| mix.take_peak_db(clip.id));
                    let row = Row {
                        id: number, clip: clip.clone(),
                        under: peak.map_or_else(String::new, |db| format!("{db:.1} dB loudest")),
                        peaks: mix.columns(clip.id, 0.0, clip.frames() as f64, bins),
                        colour: COLOURS[rows.len() % COLOURS.len()],
                    };
                    rows.push(row);
                } else if monitoring.is_some_and(|excluded| excluded != Some(track.id)) && project.audible(track) && !clip.mute {
                    backing.push(Row {
                        id: number, clip: clip.clone(), under: "In your ears".into(),
                        peaks: mix.columns(clip.id, 0.0, clip.frames() as f64, bins),
                        colour: ink::SOUND,
                    });
                }
            }
        }
        if rows.is_empty() && growing.is_none() {
            feedback::empty(cx.ui, "record-no-takes", Icon::Mic, "No takes yet",
                "Press Record or pick a microphone to begin", None, room);
            return;
        }
        let sources = self.parts.iter().filter_map(|part| project.clip(part.clip).ok().map(|clip| &clip.source)).collect::<BTreeSet<_>>().len();
        let total = if sources == 0 { "Drag across a take".into() } else if sources == 1 { "From one take".into() } else { format!("From {sources} takes") };
        let mut lanes = Vec::new();
        let previewing = cx.app.mix_playing_parts(id);
        if self.showing {
            let parts = self.parts.iter().enumerate().filter_map(|(n, part)| {
                let clip = rows.iter().find(|row| row.clip.id == part.clip)?;
                Some(time::Clip {
                    id: PARTS - n as u32, from: tracks::secs(part.from, rate), to: tracks::secs(part.to, rate),
                    name: &clip.clip.name, does: "Drag either end of this part to move its join", colour: clip.colour,
                    wave: Some(clip.wave(rate)), trims: [true; 2], ..time::Clip::default()
                })
            }).collect();
            lanes.push(Track { id: BEST, name: "Best parts", under: &total, icon: Some(Icon::Star), high: best_high, fitted: true,
                does: "The parts that will play when they go on the track", clips: parts,
                switch: (!running && !self.parts.is_empty()).then(|| time::Switch {
                    icon: if previewing { Icon::Stop } else { Icon::Play }, on: previewing,
                    tip: Tip::new("Hear Best parts", "Audition the chosen parts and their joins").key(Bound::Focused("Return")),
                }), ..Track::default() });
        }
        lanes.extend(rows.iter().map(|row| row.lane(rate, high, Icon::Play)));
        if let Some((from, to, peaks)) = &growing {
            let name = "Recording";
            lanes.push(Track {
                id: GROWING, name, icon: Some(Icon::Record), high,
                clips: vec![time::Clip { id: GROWING, name, from: *from, to: *to, colour: t::ERROR,
                    wave: Some(Wave { over: [*from, *to], columns: peaks, picture: None }), ..time::Clip::default() }],
                ..Track::default()
            });
        }
        lanes.extend(backing.iter().map(|row| row.lane(rate, BACKING_HEIGHT, Icon::Headset)));
        let before = self.span.held();
        let range = marks.map(|range| [tracks::secs(range.from, rate), tracks::secs(range.to, rate)]);
        let hits = Timeline {
            id: "record-takes", length: length.max(0.001), clock: Clock::Seconds, step: 1.0 / rate as f32,
            tracks: &lanes, marks: &[], range, snap, takes: None, off: None,
        }.show(cx.ui, room, &mut self.span);

        if self.span.held() {
            self.pending = self.span.stretch.as_ref().and_then(|_| self.candidate(cx, id));
        } else if before {
            if let Some(part) = self.pending.take() && self.span.stretch.is_some() {
                self.choose(cx, id, self.candidate(cx, id).unwrap_or(part));
            }
        }

        let mut audition = false;
        for hit in hits {
            match hit {
                Hit::Head { at, done } if !running => cx.actions.push(act(MixAction::Seek { mix: id, at: tracks::frames(at, rate), heard: !done })),
                Hit::Switched(BEST) | Hit::Open(Item::Track(BEST)) if !running => {
                    if previewing {
                        cx.actions.push(act(MixAction::Stop { stay: true }));
                        self.previewed = None;
                    } else if !self.parts.is_empty() {
                        audition = true;
                    }
                }
                Hit::Switched(row) | Hit::Open(Item::Track(row)) if !running => {
                    if let Err(why) = cx.app.mix_take_hear(id, u64::from(row)) {
                        cx.app.error(why);
                    }
                }
                Hit::Play if !running => {
                    if cx.app.mix_playing() == Some(id) {
                        cx.actions.push(act(MixAction::Stop { stay: true }));
                        self.previewed = None;
                    } else if !self.parts.is_empty() && self.span.picked.iter().any(|&item| item == Item::Track(BEST) || self.part_index(item).is_some()) {
                        audition = true;
                    } else if let Some(part) = self.candidate(cx, id) {
                        if let Err(why) = cx.app.mix_take_hear(id, part.clip) {
                            cx.app.error(why);
                        }
                    } else {
                        cx.actions.push(act(MixAction::Play(id)));
                    }
                }
                Hit::Delete if !running => {
                    if let Some(index) = self.span.picked.iter().find_map(|&item| self.part_index(item)) {
                        self.parts.remove(index);
                    } else if let Some(part) = self.candidate(cx, id) {
                        ask(cx, id, Edit::Remove { on: Some(On::Clips(vec![part.clip])), ripple: Ripple::Off });
                    }
                }
                Hit::Trimmed { clip, from, to, .. } if !running => {
                    if let Some(index) = self.part_index(Item::Clip(clip)) {
                        self.trim(index, [tracks::frames(from, rate), tracks::frames(to, rate)], &project);
                    }
                }
                Hit::Range(range) if !running => {
                    let range = range.and_then(|[from, to]| {
                        let [from, to] = [tracks::frames(from, rate), tracks::frames(to, rate)];
                        (from < to).then_some(Loop { from, to })
                    });
                    ask(cx, id, Edit::Repeat(range));
                }
                Hit::Menu { on: Some(Item::Clip(row) | Item::Track(row)), anchor, .. } if !running => {
                    if project.clip(u64::from(row)).is_ok_and(|clip| clip.take) {
                        self.menu = Some(u64::from(row));
                        menu::open_at(cx.ui, TAKE_MENU, anchor);
                    }
                }
                _ => {}
            }
        }
        if let Some(_popup) = menu::popup(cx.ui, TAKE_MENU)
            && let Some(clip) = self.menu
        {
            if MenuRow::new("record-hear-take", "Hear this take").does("Plays this take only").icon(Icon::Play).show(cx.ui)
                && let Err(why) = cx.app.mix_take_hear(id, clip)
            {
                cx.app.error(why);
            }
            if MenuRow::new("record-remove-take", "Delete this take").does("Takes this recorded clip out and leaves its place").icon(Icon::Delete)
                .key(Bound::Focused("Delete")).show(cx.ui)
            {
                ask(cx, id, Edit::Remove { on: Some(On::Clips(vec![clip])), ripple: Ripple::Off });
            }
        }
        let draft = (revision, joins, settings, self.parts.clone());
        if audition || (previewing && self.previewed.as_ref().is_some_and(|previous| previous != &draft)) {
            if self.parts.is_empty() {
                cx.actions.push(act(MixAction::Stop { stay: true }));
                self.previewed = None;
            } else {
                if let Err(why) = cx.app.mix_audition_comp(id, &self.parts, f64::from(joins), settings) {
                    cx.app.error(why);
                }
                self.previewed = Some(draft);
            }
        }
    }

    fn part_index(&self, item: Item) -> Option<usize> {
        let Item::Clip(clip) = item else { return None };
        let index = PARTS.checked_sub(clip)? as usize;
        (index < self.parts.len()).then_some(index)
    }

    fn trim(&mut self, index: usize, [from, to]: [u64; 2], project: &sound_edit::Project) {
        let part = self.parts[index];
        let Ok(clip) = project.clip(part.clip) else { return };
        let from = from.clamp(clip.at, part.to - 1);
        let to = to.clamp(part.from + 1, clip.end());
        if from != part.from {
            let mut from = from;
            if let Some(prev) = index.checked_sub(1).map(|i| &mut self.parts[i]) {
                if prev.to == part.from && let Ok(neighbour) = project.clip(prev.clip) {
                    from = from.max(prev.from + 1).min(neighbour.end());
                    prev.to = from;
                } else {
                    from = from.max(prev.to);
                }
            }
            self.parts[index].from = from;
        }
        if to != part.to {
            let mut to = to;
            if let Some(next) = self.parts.get_mut(index + 1) {
                if next.from == part.to && let Ok(neighbour) = project.clip(next.clip) {
                    to = to.min(next.to - 1).max(neighbour.at);
                    next.from = to;
                } else {
                    to = to.min(next.from);
                }
            }
            self.parts[index].to = to;
        }
    }
}

impl Row {
    fn wave(&self, rate: u32) -> Wave<'_> {
        Wave { over: [tracks::secs(self.clip.at, rate), tracks::secs(self.clip.end(), rate)], columns: &self.peaks, picture: None }
    }

    fn lane(&self, rate: u32, height: f32, icon: Icon) -> Track<'_> {
        let wave = self.wave(rate);
        Track {
            id: self.id, name: &self.clip.name, icon: Some(icon), high: height, fitted: true, under: &self.under,
            does: if self.clip.take { "Drag across to choose part of the take" } else { "Plays along while you record" },
            switch: self.clip.take.then(|| time::Switch {
                icon: Icon::Play, on: false, tip: Tip::new("Hear this take", "Plays this take only").key(Bound::Focused("Return")),
            }),
            clips: vec![time::Clip { id: self.id, name: &self.clip.name, does: "Drag across to choose part of the take",
                from: wave.over[0], to: wave.over[1], colour: self.colour, wave: Some(wave), faint: true, ..time::Clip::default() }],
            ..Track::default()
        }
    }
}
