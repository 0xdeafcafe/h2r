//! Rehearsing a looping sound in Sound. The document and this dock share
//! the picked piece and the peaks of each sound's first take. Reading a
//! second sound synchronously here would evict the worker's current take.
//! Only playback asks the engine's sequencer for the complete stereo mix.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use dear_imgui_rs::{MouseButton, Ui};
use map::TagId;

use crate::app::music::{self, Plan, Remix, Swap, Timing};
use crate::app::tag_doc::Access;
use crate::app::{Action, App, TagAction};
use crate::ui::kit::button::{self, Button, Tool};
use crate::ui::kit::field::{Combo, Number, Shown};
use crate::ui::kit::form::{self, Property};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, column};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::timeline::{Clip, Clock, Hit, Item, Span, Switch, Timeline, Track, Wave, ink};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::{bar, tabs, tips, tokens, words};

type Pick = (usize, usize);
type Key = (Option<PathBuf>, Option<String>, TagId);
type Peaks = (f64, Vec<[f32; 2]>);
type Waves = BTreeMap<TagId, Result<Peaks, String>>;

const NAMES: [&str; 7] = ["Start", "Loop", "End", "Into the other loop", "Other loop", "Back again", "Other end"];
// The rehearsal's keyboard step, in seconds.
const STEP: f32 = 0.05;
const STOP: u32 = 0;
const OTHER: u32 = 1;
const FIRST: u32 = 2;

fn key(app: &App, id: TagId) -> Key {
    (app.source().map(|s| s.path().to_owned()), app.shown_map_name().map(str::to_owned), id)
}

/// A stop pulls a later request back with it. Both may be dragged together.
fn moved(mut plan: Plan, clips: &[(u32, f32)]) -> Plan {
    for &(id, at) in clips {
        let ms = (f64::from(at) * 1000.0).round();
        match id {
            STOP => plan.stop_at_ms = ms.clamp(1_000.0, music::MAX_PLAN_MS),
            OTHER if plan.alternate_at_ms.is_some() => plan.alternate_at_ms = Some(ms.max(0.0)),
            _ => {}
        }
    }
    plan.alternate_at_ms = plan.alternate_at_ms.map(|a| a.min(plan.stop_at_ms));
    plan
}

fn secs(ms: f64) -> f32 {
    (ms / 1000.0) as f32
}

fn first(track: &music::Track, remix: &Remix) -> Option<Pick> {
    (0..NAMES.len()).find(|&p| track.pieces[p] != TagId::NULL || remix.swaps.contains_key(&(track.index, p))).map(|p| (track.index, p))
}

fn flip(bits: &mut Vec<bool>, index: usize) {
    if bits.len() <= index {
        bits.resize(index + 1, false);
    }
    bits[index] = !bits[index];
}

/// A swapped piece is drawn *after* the trim, beat snap and crossfade.
/// Keep its peaks until the file or those settings change.
struct Rendered {
    swap: Swap,
    peaks: Peaks,
}

impl Rendered {
    fn matches(&self, swap: &Swap) -> bool {
        Arc::ptr_eq(&self.swap.wave, &swap.wave)
            && self.swap.bounds() == swap.bounds()
            && self.swap.crossfade_ms == swap.crossfade_ms
    }

    fn new(swap: &Swap) -> Result<Self, String> {
        let wave = swap.rendered()?;
        let columns = wave.peaks(1024).into_iter().map(|pair| pair.map(|x| f32::from(x) / 32768.0)).collect();
        Ok(Self { swap: swap.clone(), peaks: (wave.duration_ms() as f64, columns) })
    }
}

/// Tag writes use the map's undo stack. The rehearsal plan, mutes and
/// imported files belong to the remix alone. Samples are shared by Arc.
#[derive(Default)]
struct View {
    span: Span,
    picked: Option<Pick>,
    /// Once the playhead passes the last piece, Play starts over.
    end: Option<f32>,
    /// Freeze the ruler while a stop or a change of loop is in hand.
    moving: Option<(f32, Plan)>,
    undo: Vec<Remix>,
    redo: Vec<Remix>,
    dragging: bool,
    editing: bool,
    /// The output holds a stereo mix. Replace it once per edit gesture.
    remix_changed: bool,
    closed: [bool; 4],
    rendered: BTreeMap<Pick, Rendered>,
    /// The duration of a silent piece where the game still gave it one.
    headers: BTreeMap<TagId, f64>,
    problem: Option<(&'static str, String)>,
    note: Option<String>,
    /// A mark that is dragged does not catch on the pieces.
    free: bool,
    /// The ruler counts the game's frames.
    in_frames: bool,
}

/// The game's frames in a second.
const GAME_HZ: f32 = 30.0;
const TIMES: [(&str, &str); 2] = [("Seconds", "The ruler says minutes and seconds"), ("Frames", "The ruler counts the game's frames, 30 a second")];

impl View {
    fn new() -> Self {
        Self { span: Span::editor_ruler(size::LEFT.0), ..Self::default() }
    }

    fn changed(&mut self, before: Remix, drag: bool) {
        if !drag || !self.dragging {
            if self.undo.len() == 32 {
                self.undo.remove(0);
            }
            self.undo.push(before);
        }
        self.dragging = drag;
        self.remix_changed = true;
        self.redo.clear();
        self.problem = None;
        self.note = None;
    }

    fn step(&mut self, remix: &mut Remix, undo: bool) {
        let (from, to) = if undo { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        if let Some(step) = from.pop() {
            to.push(std::mem::replace(remix, step));
            self.problem = None;
            self.note = None;
            self.dragging = false;
            self.remix_changed = true;
        }
    }

    fn band(&mut self, ui: &Ui, index: usize, id: &str, name: &str) -> bool {
        let mut open = !self.closed[index];
        form::band(ui, id, name, "", &mut open);
        self.closed[index] = !open;
        open
    }

    fn plan(&mut self, app: &mut App, id: TagId, new: Plan, drag: bool) {
        if new != app.lsnd_remix(id).map(|r| r.plan).unwrap_or_default() {
            let remix = app.lsnd_remix_mut(id);
            self.changed(remix.clone(), drag);
            remix.plan = new;
        }
    }

    fn prepare(&mut self, remix: &Remix) -> Result<(), String> {
        self.rendered.retain(|pick, cache| remix.swaps.get(pick).is_some_and(|s| cache.matches(s)));
        for (&pick, swap) in &remix.swaps {
            if let std::collections::btree_map::Entry::Vacant(slot) = self.rendered.entry(pick) {
                slot.insert(Rendered::new(swap)?);
            }
        }
        Ok(())
    }

    fn peaks<'a>(&'a self, waves: &'a Waves, track: &music::Track, piece: usize) -> Option<&'a Peaks> {
        self.rendered.get(&(track.index, piece)).map(|r| &r.peaks)
            .or_else(|| waves.get(&track.pieces[piece])?.as_ref().ok())
    }

    fn timing(&self, waves: &Waves, track: &music::Track) -> Timing {
        Timing {
            flags: track.flags,
            crossfade: track.crossfade,
            fade_out: track.fade_out,
            lengths: std::array::from_fn(|p| {
                self.peaks(waves, track, p).map(|w| w.0).or_else(|| self.headers.get(&track.pieces[p]).copied())
            }),
        }
    }
}

#[derive(Default)]
pub struct MusicUi {
    views: BTreeMap<Key, View>,
    playing: Option<Key>,
}

impl MusicUi {
    fn hearing(&mut self, app: &App, id: TagId) -> bool {
        let state = app.sound_state();
        if !state.playing || state.tag.is_some() || app.mix_playing().is_some() {
            if let Some(played) = self.playing.take()
                && let Some(view) = self.views.get_mut(&played)
                && !view.span.scrubbing()
            {
                view.span.head = 0.0;
            }
        }
        self.playing.as_ref() == Some(&key(app, id))
    }

    fn play(&mut self, app: &mut App, id: TagId) {
        let here = key(app, id);
        if self.hearing(app, id) {
            app.sound_stop();
            self.playing = None;
            self.views.entry(here).or_insert_with(View::new).span.head = 0.0;
            return;
        }
        let view = self.views.entry(here.clone()).or_insert_with(View::new);
        view.remix_changed = false;
        if view.end.is_some_and(|end| view.span.head >= end) {
            view.span.head = 0.0;
        }
        let start = f64::from(view.span.head) * 1000.0;
        match app.lsnd_mix(id, None, Some(start)) {
            Ok(mix) => {
                self.playing = Some(here);
                view.end = Some(secs(mix.length_ms));
                view.problem = (mix.length_ms <= start).then(|| ("Nothing plays here", "Choose an earlier time or a track with a sound.".to_owned()));
                view.headers.clear();
                let s = mix.sequenced;
                for ((t, p), source) in s.sources {
                    if source.is_err() && let Some(ms) = s.timings[t].lengths[p] {
                        view.headers.insert(s.looping.tracks[t].pieces[p], ms);
                    }
                }
            }
            Err(why) => view.problem = Some(("Could not play the tracks", why)),
        }
    }

    /// The Sound bar. Play here follows the plan, while Play on the
    /// individual take hears just that sound.
    pub(super) fn tools(&mut self, ui: &Ui, app: &mut App, id: TagId, pick: &mut Pick) {
        let Ok(lsnd) = app.lsnd_read(id) else { return };
        let idle = !ui.is_mouse_down(MouseButton::Left) && !ui.is_any_item_active();
        if idle && self.hearing(app, id) && self.views.get(&key(app, id)).is_some_and(|v| v.remix_changed) {
            let at = app.sound_state().position_ms;
            app.sound_stop();
            self.playing = None;
            self.views.entry(key(app, id)).or_insert_with(View::new).span.head = secs(at as f64);
            self.play(app, id);
        }
        let playing = self.hearing(app, id);
        let empty = lsnd.tracks.is_empty().then_some("This sound has no looping tracks");
        let (icon, name, does) = if playing {
            (Icon::Stop, "Stop rehearsal", "Stops all the tracks and returns to the start")
        } else {
            (Icon::Play, "Play the tracks", "Plays from the timeline cursor, including the end when the stop mark is reached")
        };
        if Tool::new("music-play", icon, name, does).key(Bound::Focused("Space")).off(empty).show(ui) {
            self.play(app, id);
        }
        let at = f64::from(self.views.get(&key(app, id)).map_or(0.0, |v| v.span.head)) * 1000.0;
        let at = if playing { app.sound_state().position_ms as f64 } else { at };
        let view = self.views.entry(key(app, id)).or_insert_with(View::new);
        if idle {
            if view.moving.is_none() {
                view.dragging = false;
            }
            if std::mem::take(&mut view.editing) {
                app.dispatch(Action::Tag(TagAction::Seal));
            }
        }
        bar::gap(ui);
        bar::word(ui, "Track");
        let named: Vec<String> = lsnd.tracks.iter().map(|t| if t.name.is_empty() { (t.index + 1).to_string() } else { format!("{}, {}", t.index + 1, t.name) }).collect();
        let words: Vec<&str> = named.iter().map(String::as_str).collect();
        let tip = Tip::new("Track", "The track whose pieces are drawn. The game plays all of them together");
        let shown = words.get(pick.0).copied().unwrap_or("Now and then");
        if let Some(n) = Combo::new("music-track-pick", tip, shown, size::LEFT.0 * 0.5).bar().off(empty).choose(ui, &words, pick.0)
            && let Some(to) = lsnd.tracks.get(n).and_then(|t| first(t, &app.lsnd_remix(id).cloned().unwrap_or_default()))
        {
            *pick = to;
        }
        bar::gap(ui);
        let mut plan = app.lsnd_remix(id).map(|r| r.plan).unwrap_or_default();
        let on = plan.alternate_at_ms.is_some();
        let other = lsnd.tracks.iter().any(|t| t.pieces[3..].iter().any(|&p| p != TagId::NULL));
        let why = (!other && !on).then_some("No track has another loop");
        let (words, does) = match (on, playing) {
            (true, _) => ("Keep the first loop", "Takes the change of loop off the timeline"),
            (false, true) => ("Try the other loop", "Asks for it now, as a script does: it comes in when this take ends"),
            (false, false) => ("Try the other loop", "Puts a change of loop on the timeline, to drag to when it is asked for"),
        };
        if bar::centred(ui, size::BUTTON, || Button::new("music-alt", words, does).icon(Icon::Repeat).off(why).show(ui)) {
            let when = if playing { at.min(plan.stop_at_ms) } else { plan.stop_at_ms * 0.5 };
            plan.alternate_at_ms = (!on).then_some(when);
            view.plan(app, id, plan, false);
        }
        bar::next(ui);
        let still = (!playing).then_some("Play the tracks first");
        let does = "Asks it to stop now, as a script does: the end plays when this take is over";
        if bar::centred(ui, size::BUTTON, || Button::new("music-stop", "Stop as the game would", does).icon(Icon::Stop).off(still).show(ui)) {
            view.plan(app, id, moved(plan, &[(STOP, secs(at))]), false);
        }
        bar::gap(ui);
        if Tool::new("music-save", Icon::Save, "Save remix", "Writes the swapped files and track settings to the selected package").off(empty).show(ui) {
            match app.lsnd_save(id, None) {
                Ok(saved) => {
                    view.problem = None;
                    view.note = Some(format!("Saved to {} ({} patches, {} files)", saved.package, saved.patches.len(), saved.files.len()));
                }
                Err(why) => view.problem = Some(("Could not save the remix", why)),
            }
        }
        bar::next(ui);
        if Tool::new("music-fit", Icon::Fit, "Fit the rehearsal", "Shows the whole plan on the timeline").off(empty).show(ui) {
            crate::ui::kit::touch::acted("fit");
            view.span.fit();
        }
        for (undo, name, tool, icon) in [(true, "Undo remix", "music-undo", Icon::Undo), (false, "Redo remix", "music-redo", Icon::Redo)] {
            bar::next(ui);
            let off = if undo { view.undo.is_empty().then_some("No remix change to undo") } else { view.redo.is_empty().then_some("No remix change to redo") };
            if Tool::new(tool, icon, name, "Applies to the rehearsal and swapped files. Track settings use the map's Undo").off(off).show(ui) {
                view.step(app.lsnd_remix_mut(id), undo);
            }
        }
    }

    /// The row over the rehearsal's tracks.
    fn transport(&mut self, ui: &Ui, app: &mut App, id: TagId) {
        let playing = self.hearing(app, id);
        let plan = app.lsnd_remix(id).map(|r| r.plan).unwrap_or_default();
        let mut toggle = false;
        let mut to = None;
        let view = self.views.entry(key(app, id)).or_insert_with(View::new);
        let width = ui.content_region_avail()[0];
        bar::pane_tools(ui, width, size::TOOL, |side| match side {
            bar::End::Left => {
                if Tool::new("music-start", Icon::ToStart, "To the start", "Puts the playhead at the start of the rehearsal").show(ui) {
                    crate::ui::kit::touch::acted("to_the_start");
                    to = Some(0.0);
                }
                bar::next(ui);
                let (icon, name, does) = if playing { (Icon::Stop, "Stop", "Stops all the tracks and returns to the start") } else { (Icon::Play, "Play", "Plays all the tracks from the playhead") };
                toggle = Tool::new("music-run", icon, name, does).show(ui);
                bar::next(ui);
                if Tool::new("music-end", Icon::ToEnd, "To the end", "Puts the playhead where the music is asked to stop").show(ui) {
                    to = Some(secs(plan.stop_at_ms));
                }
                bar::gap(ui);
                if Tool::new("music-snap", Icon::Snap, "Snap", "A mark that is dragged catches on the ends of the pieces").switch(!view.free).show(ui) {
                    view.free = !view.free;
                }
                bar::gap(ui);
                if let Some(n) = tabs::switch(ui, "music-times", &TIMES, usize::from(view.in_frames)) {
                    view.in_frames = n == 1;
                }
            }
            bar::End::Right => {
                if Tool::new("music-whole", Icon::Fit, "Show all of it", "Shows the whole rehearsal").show(ui) {
                    crate::ui::kit::touch::acted("fit");
                    view.span.fit();
                }
            }
        });
        if let Some(at) = to {
            view.span.head = at;
            if playing {
                app.sound_stop();
                self.playing = None;
            }
        }
        if toggle {
            self.play(app, id);
        }
    }

    /// The rehearsal and the editor have one selection. These rows show
    /// every repeat the engine will start, including sounds over the loop.
    pub(super) fn timeline(&mut self, ui: &Ui, app: &mut App, id: TagId, pick: &mut Pick, waves: &Waves) {
        let lsnd = match app.lsnd_read(id) {
            Ok(read) => read,
            Err(why) => return super::states::failed(ui, "Cannot read the looping sound in this level", why),
        };
        if lsnd.tracks.is_empty() {
            return super::states::empty(ui, "This sound has no looping tracks");
        }
        self.transport(ui, app, id);
        let playing = self.hearing(app, id);
        let view = self.views.entry(key(app, id)).or_insert_with(View::new);
        let remix = app.lsnd_remix(id).cloned().unwrap_or_default();
        if let Err(why) = view.prepare(&remix) {
            return super::states::failed(ui, "Cannot read a swapped file", why);
        }
        let timings: Vec<_> = lsnd.tracks.iter().map(|t| view.timing(waves, t)).collect();
        let spans = match music::schedule(&timings, &remix.plan) {
            Ok(spans) => spans,
            Err(why) => return super::states::failed(ui, "Cannot rehearse this plan", why),
        };
        let mut pending = false;
        let mut silent = None;
        for t in &lsnd.tracks {
            for (p, sound) in t.pieces.iter().enumerate() {
                if *sound != TagId::NULL && !remix.swaps.contains_key(&(t.index, p)) {
                    match waves.get(sound) {
                        None => pending = true,
                        Some(Err(why)) => silent = Some(why),
                        Some(Ok(_)) => {}
                    }
                }
            }
        }
        if let Some(why) = silent {
            words::note(ui, "Some pieces could not be read. They are silent in the rehearsal.", Some(tokens::GOLD));
            tips::says(ui, why);
        } else if pending {
            super::states::loading_step(ui, "Reading the other pieces");
        } else if spans.is_empty() {
            words::note(ui, "No piece plays under this plan.", None);
        }

        let last = spans.iter().map(music::Span::end_ms).fold(0.0, f64::max);
        if !pending {
            view.end = Some(secs(last));
        }
        let end_ms = last.max(remix.plan.stop_at_ms);
        let length = view.moving.map_or_else(|| (secs(end_ms) * 1.1).max(1.0), |(length, _)| length);
        if playing && !view.span.scrubbing() {
            view.span.head = app.sound_state().position_ms as f32 / 1000.0;
            view.span.follow();
        }
        let stale = view.span.picked.iter().any(|item| match *item {
            Item::Clip(n) if n >= FIRST => spans.get((n - FIRST) as usize).is_none_or(|s| (s.track, s.piece) != *pick),
            Item::Clip(OTHER) => remix.plan.alternate_at_ms.is_none(),
            _ => false,
        });
        if (view.picked != Some(*pick) || stale) && !view.span.held() {
            view.picked = Some(*pick);
            view.span.picked.clear();
            if let Some(n) = spans.iter().position(|s| (s.track, s.piece) == *pick) {
                view.span.pick(Item::Clip(FIRST + n as u32));
            } else if pending {
                view.picked = None;
            }
        }
        let mut span = std::mem::take(&mut view.span);
        let frame = Area::here(ui, ui.content_region_avail());
        let hits = frame.draw(ui, |area| {
            let room = area.size();
            let names: Vec<_> = lsnd.tracks.iter().map(|t| {
                if t.name.is_empty() { format!("Track {}", t.index + 1) } else { t.name.clone() }
            }).collect();
            let gains: Vec<_> = lsnd.tracks.iter().map(|t| format!("{:+.1} dB", t.gain_db)).collect();
            let ([left, right], width) = span.lane(room[0], length);
            let pixels_per_s = width / (right - left).max(f32::EPSILON);
            let waves: Vec<_> = spans.iter().map(|s| {
                let peaks = view.peaks(waves, &lsnd.tracks[s.track], s.piece)?;
                Some(columns(s, &peaks.1, pixels_per_s))
            }).collect();
            let gains_linear = music::track_gains(&lsnd.tracks, &remix.mute, &remix.solo);
            let mut rows = vec![requests(remix.plan)];
            for t in &lsnd.tracks {
                let i = t.index;
                let solo = remix.solo.get(i).copied().unwrap_or(false);
                let mut lane = Track {
                    id: FIRST + i as u32,
                    high: size::MUSIC_WAVE_ROW,
                    icon: Some(Icon::Wave),
                    name: &names[i],
                    does: "Picks the track in Sound",
                    note: &gains[i],
                    muted: Some(remix.mute.get(i).copied().unwrap_or(false)),
                    switch: Some(Switch { icon: Icon::Sound, on: solo, tip: Tip::new("Solo", "Plays only the tracks with Solo on") }),
                    ..Track::default()
                };
                let mut over = Track {
                    id: FIRST + music::MAX_ROWS + i as u32,
                    high: size::MUSIC_WAVE_ROW,
                    name: "Over the loop",
                    depth: 1,
                    does: "Sounds the game plays at the same time as this track",
                    ..Track::default()
                };
                for (n, s) in spans.iter().enumerate().filter(|(_, s)| s.track == i) {
                    let mut clip = part(n, s, waves[n].as_deref());
                    clip.faint |= gains_linear[i] == 0.0;
                    if s.overlay || lane.clips.last().is_some_and(|c| c.to > clip.from) {
                        over.clips.push(clip);
                    } else {
                        lane.clips.push(clip);
                    }
                }
                rows.push(lane);
                if !over.clips.is_empty() {
                    rows.push(over);
                }
            }
            Timeline {
                id: "music", length, clock: if view.in_frames { Clock::Frames(GAME_HZ) } else { Clock::Seconds }, step: STEP, tracks: &rows, marks: &[],
                range: None, snap: !view.free, takes: None, off: None,
            }.show(ui, room, &mut span)
        }).unwrap_or_default();
        view.span = span;
        let mut toggle = false;
        for hit in hits {
            match hit {
                Hit::Play => toggle = true,
                Hit::Head { .. } if playing => {
                    app.sound_stop();
                    self.playing = None;
                }
                Hit::Picked => {
                    if let Some(next) = view.span.picked.iter().find_map(|item| match *item {
                        Item::Clip(n) => spans.get(n.checked_sub(FIRST)? as usize).map(|s| (s.track, s.piece)),
                        Item::Track(n) => first(lsnd.tracks.get((n.checked_sub(FIRST)? % music::MAX_ROWS) as usize)?, &remix),
                        _ => None,
                    }) {
                        *pick = next;
                        view.picked = Some(next);
                    }
                }
                Hit::Moved { clips, done } => {
                    // Recompute from the original marks throughout. Dragging
                    // Stop back (or Escape) restores the other request too.
                    let (_, original) = *view.moving.get_or_insert((length, remix.plan));
                    view.plan(app, id, moved(original, &clips), true);
                    if done {
                        view.moving = None;
                        view.dragging = false;
                    }
                }
                Hit::Muted(n) | Hit::Switched(n) if n >= FIRST => {
                    let r = app.lsnd_remix_mut(id);
                    view.changed(r.clone(), false);
                    let bits = if matches!(hit, Hit::Muted(_)) { &mut r.mute } else { &mut r.solo };
                    flip(bits, (n - FIRST) as usize);
                }
                _ => {}
            }
        }
        if toggle {
            self.play(app, id);
        }
    }

    /// The containing Properties pane owns its scroll and the selected
    /// sound's details. The remix and its track are of the loop itself.
    pub(super) fn properties(&mut self, ui: &Ui, app: &mut App, id: TagId, pick: &mut Pick) {
        let Ok(lsnd) = app.lsnd_read(id) else { return };
        let view = self.views.entry(key(app, id)).or_insert_with(View::new);
        column(ui, |properties| {
            properties.gap(space::icon());
            if let Some((what, why)) = &view.problem {
                properties.put(|_| {
                    words::note(ui, what, Some(tokens::ERROR));
                    tips::says(ui, why);
                });
            } else if let Some(note) = &view.note {
                properties.put(|_| words::note(ui, note, Some(tokens::OK)));
            }
            let (i, p) = *pick;
            let Some(track) = lsnd.tracks.get(i) else { return };
            if track.pieces.get(p).is_some_and(|sound| *sound != TagId::NULL) {
                properties.put(|_| {
                    if view.band(ui, 0, "music-file", "This piece") {
                        view.file(ui, app, id, *pick);
                    }
                });
            }
            properties.put(|_| {
                if view.band(ui, 1, "music-track", &format!("Track {}", i + 1)) {
                    view.track(ui, app, id, track);
                }
            });
            properties.put(|_| {
                let count = lsnd.details.iter().filter(|detail| detail.sound != TagId::NULL).count();
                if view.band(ui, 3, "music-details", &format!("Now and then {count}")) {
                    if count == 0 {
                        words::wrapped(ui, "Sounds that play over the loop now and then, like a bird or a gust. This one has none.");
                    } else {
                        let sounds = crate::app::frame::plural(count, "occasional sound", "occasional sounds");
                        words::wrapped(ui, format!("{sounds} in the list at the left."));
                    }
                }
            });
            properties.put(|_| {
                if view.band(ui, 2, "music-plan", "Rehearsal") {
                    view.rehearsal(ui, app, id);
                }
            });
        });
    }
}

/// Each request is a moment. The kit draws its name up to the following
/// request, and moves a picked mark by 50 ms with Left and Right.
fn requests<'a>(plan: Plan) -> Track<'a> {
    let moment = |id, name, ms, colour| Clip {
        id, from: secs(ms), to: secs(ms), moves: true, colour, name,
        does: "Drag the mark or press Left or Right to change when this happens",
        ..Clip::default()
    };
    let mut clips = vec![moment(STOP, "Stop", plan.stop_at_ms, tokens::ERROR)];
    if let Some(at) = plan.alternate_at_ms {
        clips.push(moment(OTHER, "Other loop", at, tokens::GOLD));
    }
    Track { id: 0, name: "Asked for", icon: Some(Icon::Flag), does: "When the game changes or stops the music", clips, ..Track::default() }
}

/// A stop cuts off the unused tail. Fade the peaks at the same rate as
/// the stereo mix. Keep both extremes when several peaks share a pixel.
fn columns<'a>(s: &music::Span, source: &'a [[f32; 2]], pixels_per_s: f32) -> Cow<'a, [[f32; 2]]> {
    let heard = s.end_ms() - s.start_ms;
    let fraction = (heard / s.length_ms).clamp(0.0, 1.0);
    let end = (fraction * source.len() as f64).ceil() as usize;
    let count = end.min((secs(heard) * pixels_per_s).ceil() as usize).max(1);
    let fade = s.fade.filter(|&(at, over)| at < s.end_ms() && over > 0.0);
    if end == 0 || count == end && fade.is_none() {
        return Cow::Borrowed(&source[..end]);
    }
    let mut peaks = Vec::with_capacity(count);
    for i in 0..count {
        let start = i * end / count;
        let stop = (i + 1) * end / count;
        let mut peak = source[start..stop].iter().copied().reduce(|[a, b], [c, d]| [a.min(c), b.max(d)]).unwrap_or_default();
        if let Some((at, over)) = fade {
            let time = s.start_ms + (i as f64 + 0.5) * heard / count as f64;
            let gain = (1.0 - (time - at) / over).clamp(0.0, 1.0) as f32;
            peak = peak.map(|x| x * gain);
        }
        peaks.push(peak);
    }
    Cow::Owned(peaks)
}

fn part<'a>(n: usize, s: &music::Span, peaks: Option<&'a [[f32; 2]]>) -> Clip<'a> {
    let (from, to) = (secs(s.start_ms), secs(s.end_ms()));
    let wave = peaks.map(|columns| Wave { over: [from, to], columns, picture: None });
    let does = match (peaks, s.fade, s.overlay) {
        (None, _, _) => "No audio could be read for this piece",
        (_, Some(_), _) => "The track fades out here. Pick the piece to see its settings",
        (_, _, true) => "Plays over another sound. Pick the piece to see its settings",
        _ => "Picks this piece in Sound",
    };
    Clip {
        id: FIRST + n as u32, from, to, name: NAMES[s.piece], does,
        colour: if peaks.is_none() { ink::TITLE } else if s.piece >= 3 { ink::THING } else { ink::SOUND },
        wave, faint: peaks.is_none(), ..Clip::default()
    }
}

fn shown(ui: &Ui, id: &str, tip: Tip<'_>, value: &str) {
    Property { id, tip, fixed: true, ..Property::default() }.show(ui, |width, _| {
        Shown::new(id, tip, value, width).show(ui);
    });
}

fn number(ui: &Ui, id: &str, tip: Tip<'_>, value: &mut f32, unit: &str, off: Option<&str>) -> bool {
    let mut changed = false;
    Property { id, tip, off, ..Property::default() }.show(ui, |width, _| {
        let (step, places) = match unit {
            "dB" => (0.1, 1),
            "ms" => (1.0, 0),
            _ => (STEP, 2),
        };
        changed = Number::new(id, tip, width).unit(unit).step(step, places).off(off).show(ui, value);
    });
    changed && value.is_finite()
}

impl View {
    fn rehearsal(&mut self, ui: &Ui, app: &mut App, id: TagId) {
        let mut plan = app.lsnd_remix(id).map(|r| r.plan).unwrap_or_default();
        if let Some(at) = plan.alternate_at_ms {
            let mut time = secs(at);
            let tip = Tip::new("Other loop at", "When to request the other loop, in seconds from the start");
            if number(ui, "music-change", tip, &mut time, "s", None) {
                plan = moved(plan, &[(OTHER, time)]);
            }
        }
        let mut time = secs(plan.stop_at_ms);
        let tip = Tip::new("Stop at", "When to play the end as the game would, from 1 to 180 seconds");
        if number(ui, "music-end", tip, &mut time, "s", None) {
            plan = moved(plan, &[(STOP, time)]);
        }
        self.plan(app, id, plan, true);
        words::note(ui, "Play uses the first take of each piece. Move the marks on the timeline to change the plan.", None);
    }

    fn file(&mut self, ui: &Ui, app: &mut App, id: TagId, pick: Pick) {
        let (i, p) = pick;
        let old = app.lsnd_remix(id).cloned().unwrap_or_default();
        let swapped = old.swaps.get(&pick);
        let (swap, back) = bar::action_group_spaced(ui, space::icon(), |row| {
            let swap = row.show(Button::new("music-swap", "Swap for a file", "Rehearses a WAV or FLAC in place of this piece").icon(Icon::FolderOpen));
            let back = swapped.is_some() && row.show(Button::new("music-unswap", "Put back", "Uses the original sound again").icon(Icon::Undo));
            (swap, back)
        });
        if back {
            if app.lsnd_unswap(id, i, p) {
                self.changed(old, false);
            }
            return;
        }
        if swap {
            if let Some(file) = crate::ui::file_dialog::FileDialog::new()
                .set_title("Swap this piece for a WAV or FLAC file")
                .add_filter("Audio", &["wav", "flac"])
                .pick_file()
            {
                let fade = if music::is_loop_piece(p) { 50.0 } else { 0.0 };
                match app.lsnd_swap(id, i, p, &file, 0.0, None, fade, true) {
                    Ok(_) => self.changed(old, false),
                    Err(why) => self.problem = Some(("Could not use that audio file", why)),
                }
            }
            return;
        }
        let Some(mut file) = swapped.cloned() else { return };
        let path = file.file.to_string_lossy();
        let leaf = file.file.file_name().unwrap_or_default().to_string_lossy();
        shown(ui, "music-filename", Tip::new("File", "The file used instead of the sound from the disc").note(&path), &leaf);
        let beat = file.tempo.map_or_else(|| "No beat found".to_owned(), |t| format!("{:.1} BPM ({:.0}% sure)", t.bpm, t.confidence * 100.0));
        shown(ui, "music-beat", Tip::new("Beat", "The tempo measured from the whole file"), &beat);
        let mut changed = false;
        let whole = file.wave.duration_ms() as f32;
        let mut start = file.start_ms as f32;
        let mut end = file.end_ms.map_or(whole, |e| e as f32).min(whole);
        let tip = Tip::new("Keep", "The part of the file that plays, in milliseconds");
        Property { id: "music-keep", tip, ..Property::default() }.show(ui, |width, _| {
            changed = crate::ui::kit::adjust::range_bar(ui, "music-range", &mut start, &mut end, [0.0, whole], width);
        });
        let (from, to) = file.bounds();
        shown(ui, "music-bounds", Tip::new("Plays", "The part kept after cutting to the beat"), &format!("{:.2} to {:.2} s", secs(from), secs(to)));
        let tip = Tip::new("Cut to the beat", "Moves both ends to the nearest beat");
        let off = file.tempo.is_none().then_some("No beat was found in the file");
        let mut snap = file.snap && file.tempo.is_some();
        Property { id: "music-snap", tip, off, ..Property::default() }.show(ui, |_, _| {
            if button::tick(ui, "music-cut", &tip, &mut snap, off) {
                file.snap = snap;
                changed = true;
            }
        });
        if file.looping {
            let mut fade = file.crossfade_ms as f32;
            let tip = Tip::new("Join the ends", "How long the end of the loop fades into its start, in milliseconds");
            if number(ui, "music-fade", tip, &mut fade, "ms", None) {
                file.crossfade_ms = f64::from(fade.clamp(0.0, 2000.0));
                changed = true;
            }
        }
        if changed && end > start {
            file.start_ms = f64::from(start);
            file.end_ms = (end < whole).then_some(f64::from(end));
            match app.lsnd_keep_swap(id, i, p, file) {
                Ok(()) => self.changed(old, true),
                Err(why) => self.problem = Some(("Could not use those edits on this file", why)),
            }
        }
    }

    /// The field writes and merge keys are the same ones Tag data uses.
    fn track(&mut self, ui: &Ui, app: &mut App, id: TagId, t: &music::Track) {
        let off = match app.shown_tags().tag(id).map(|t| &t.access) {
            Some(Access::Edit) => None,
            Some(Access::Read(why) | Access::None(why)) => Some(*why),
            None => Some("Open the level that holds this sound first"),
        };
        if !t.name.is_empty() {
            shown(ui, "music-name", Tip::new("Name", "The name of this track in the game"), &t.name);
        }
        for (field, mut value, label, does) in [
            ("gain", t.gain_db, "Volume", "How much louder or quieter this track is"),
            ("fade_in", t.fade_in, "Fades in", "Time to reach full volume at the start"),
            ("fade_out", t.fade_out, "Fades out", "Time to fall silent when stopped"),
            ("alternate_crossfade", t.crossfade, "Into the other", "Time to fade across to the other loop"),
            ("alternate_fade_out", t.alt_fade_out, "Other fades out", "How long the other loop takes to fade out"),
        ] {
            let gain = field == "gain";
            let unit = if gain { "dB" } else { "s" };
            let name = format!("music-{field}");
            if number(ui, &name, Tip::new(label, does), &mut value, unit, off) {
                if !gain {
                    value = value.max(0.0);
                }
                let run = u64::from(ui.get_id(&name).raw());
                self.write(app, id, t.index, field, value.into(), Some(run));
            }
        }
        for ((bit, field), (name, does)) in music::TRACK_FLAGS.into_iter().zip([
            ("Start plays over the loop", "The first loop starts with the opening sound"),
            ("End plays over the loop", "The ending overlaps the loop"),
            ("The other fades across", "Fades the two loops together when switching"),
            ("The other fades with no end", "Stops the other loop without playing an ending"),
        ]) {
            let mut on = t.flags & bit != 0;
            if button::check(ui, &format!("music-{field}"), &Tip::new(name, does), &mut on, false, off) {
                self.write(app, id, t.index, "flags", (t.flags ^ bit).into(), None);
            }
        }
    }

    fn write(&mut self, app: &mut App, id: TagId, index: usize, field: &str, value: serde_json::Value, merge: Option<u64>) {
        match music::set_track_field(app.shown_tags(), id, index, field, &value) {
            Ok(mut action) => {
                if let TagAction::Write(w) = &mut action {
                    w.merge = merge;
                }
                self.editing = merge.is_some();
                self.remix_changed = true;
                self.note = None;
                self.problem = None;
                app.dispatch(Action::Tag(action));
            }
            Err(why) => self.problem = Some(("Could not change this track", why)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::lsnd::tests::{LSND, music_map};
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::play::testing::Temp;
    use crate::script::{Button as Mouse, Step};

    #[test]
    fn both_plan_marks_move_on_the_same_clock() {
        let plan = Plan { alternate_at_ms: Some(20_000.0), stop_at_ms: 30_000.0 };
        assert_eq!(moved(plan, &[(STOP, 10.0)]), Plan { stop_at_ms: 10_000.0, alternate_at_ms: Some(10_000.0) });
        assert_eq!(moved(plan, &[(STOP, -2.0)]).stop_at_ms, 1000.0);
        assert_eq!(moved(plan, &[(STOP, 500.0)]).stop_at_ms, music::MAX_PLAN_MS);
        assert_eq!(moved(plan, &[(OTHER, 50.0)]).alternate_at_ms, Some(plan.stop_at_ms));
        assert_eq!(moved(plan, &[(OTHER, 15.0), (STOP, 25.0)]).alternate_at_ms, Some(15_000.0));
        assert_eq!(moved(Plan::default(), &[(OTHER, 1.0)]), Plan::default());
    }

    #[test]
    fn a_stop_only_shows_the_part_heard() {
        let mut peaks = [[-0.5, 0.5]; 20];
        peaks[3] = [-0.8, 0.6];
        peaks[10] = [-1.0, 1.0];
        let s = music::Span { track: 0, piece: 1, start_ms: 1000.0, length_ms: 2000.0, overlay: false, fade: Some((1800.0, 200.0)) };
        let drawn = columns(&s, &peaks, 100.0);
        let bar = part(0, &s, Some(&drawn));
        assert_eq!((bar.name, bar.from, bar.to), ("Loop", 1.0, 2.0));
        assert_eq!(bar.wave.unwrap().columns.len(), 10);
        assert_eq!(drawn[9], [-0.125, 0.125]);
        assert_eq!(columns(&s, &peaks, 2.0)[0], [-0.8, 0.6]);
        assert!(part(0, &s, None).faint);
    }

    #[test]
    fn the_timeline_mutes_a_track_and_the_rehearsal_remembers() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let dir = Temp::new("music-rehearsal");
        let (mut app, ..) = crate::app::tag_tests::app_with_registry(&dir.0, music_map(), tags::registry::Registry::builtin());
        app.audition.headless = true;
        app.frame.world_beside = Some(false);
        app.dispatch(Action::OpenAsset { asset: format!("tag:{LSND}"), map: None });
        let Some(crate::app::Doc::Tag(id)) = app.front_doc() else { panic!("no looping sound") };
        // Start and Loop share one recording in the fixture. Read it before
        // aiming so the loading row cannot move the timeline mid-click.
        let sound = app.lsnd_read(id).unwrap().tracks[0].pieces[0];
        app.sound_clip(sound, 0, 0).unwrap();
        let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
        h.frames(&mut app, 4).unwrap();
        let press = |h: &mut Headless, app: &mut App, item: &str| {
            h.step(app, &Step::Click(item.to_owned(), Mouse::Left)).unwrap();
            h.frames(app, 3).unwrap();
        };
        press(&mut h, &mut app, "##music-mute-2");
        assert_eq!(app.lsnd_remix(id).expect("Mute starts a rehearsal remix").mute, [true]);
        press(&mut h, &mut app, "##music-undo");
        assert!(app.lsnd_remix(id).unwrap().mute.is_empty());
        press(&mut h, &mut app, "##music-redo");
        assert_eq!(app.lsnd_remix(id).unwrap().mute, [true]);
        press(&mut h, &mut app, "##music-switch-2");
        assert_eq!(app.lsnd_remix(id).unwrap().solo, [true]);
        assert!(h.scene.find("##music-mute-2").is_ok());
        assert!(h.scene.find("##music-switch-2").is_ok());
    }
}
