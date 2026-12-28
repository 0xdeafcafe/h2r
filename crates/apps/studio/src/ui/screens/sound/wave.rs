//! The original take. Selection and zoom use the same timeline as a mix.
//! The first edit opens (or resumes) the actual undoable mix of this take.
use dear_imgui_rs::{Key, TableColumnWidth};
use map::TagId;
use sound_edit::envelope::Shape;
use sound_edit::project::{Change, Ripple, Selection};

use super::super::{lips, tag};
use super::{ask, disc, pressed, tracks};
use crate::app::App;
use crate::app::audition::Clip;
use crate::app::mixes::Edit;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::{self, Table};
use crate::ui::kit::timeline::{self, Clock, Hit, Span, Timeline, Track, Wave, ink};
use crate::ui::kit::tips::{self, Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::waveform::Band;
use crate::ui::kit::{bar, words};
use crate::ui::shell::Cx;
use crate::ui::sound::{self, Bank, SoundUi, Take};

pub(super) fn take_name(bank: &Bank, (r, p): Take) -> String {
    let n = if bank.info.ranges.len() > 1 { format!("{}.{}", r + 1, p + 1) } else { (p + 1).to_string() };
    match bank.info.ranges[r][p].name.as_deref() {
        Some(name) => format!("{n}  {}", disc::leaf(name)),
        None => format!("Take {n}"),
    }
}

pub(super) fn played(skip: f32) -> String {
    if skip == 0.0 {
        "As often as the others".to_owned()
    } else {
        format!("{:.1}% skipped", skip * 100.0)
    }
}

pub(super) fn choose(app: &mut App, id: Option<TagId>, st: &mut SoundUi, pick: Take) {
    if st.pick == pick { return; }
    if playing(app, id, st) { app.sound_stop(); }
    st.select_take(pick);
}

pub(super) fn takes(cx: &mut Cx<'_, '_>, bank: &Bank, id: Option<TagId>, st: &mut SoundUi) {
    let ui = cx.ui;
    if bank.rows.is_empty() {
        words::wrapped(ui, "This sound contains no takes.");
        return;
    }
    let full = cx.room[0] >= 500.0;
    let mouth = full && bank.rows.iter().any(|r| r.mouth_ticks.is_some());
    let mut columns = vec![("Take", 1.5), ("Wave", 1.7), ("Length", 0.9)];
    if full {
        columns.extend([("Loudness", 0.9), ("Loudest", 0.9), ("Volume", 0.8), ("Played", 1.0)]);
    }
    if mouth { columns.push(("Mouth", 0.9)); }
    let Some(table) = Table::data(ui, "##sound-takes", columns.len(), cx.room) else { return };
    table.freeze_head();
    for (name, weight) in &columns {
        table.column(*name, Some(TableColumnWidth::Stretch(*weight)));
    }
    table.head(if full { &[2, 3, 4, 5] } else { &[2] });
    let height = size::SOUND_TAKE_ROW;
    for (n, r) in bank.rows.iter().enumerate() {
        let pick = (r.range, r.permutation);
        let name = take_name(bank, pick);
        let c = sound::row_cells(r, bank.info.ranges.len() > 1);
        table.row(height);
        table.next_cell();
        let label = format!("{name}##sound-perm-{}-{}", r.range, r.permutation);
        if table.pick(&label, &Tip::new(&name, "Shows this take. Double click to hear it"), pick == st.pick, height) {
            choose(cx.app, id, st, pick);
            if ui.is_mouse_double_clicked(dear_imgui_rs::MouseButton::Left) {
                play(cx.app, bank, id, st, false);
            }
        }
        table.next_cell();
        if let Err(why) = bank.clip(pick) {
            words::warning(ui, "Can't play");
            tips::says(ui, why);
        } else {
            Band::Preview.show(ui, &bank.thumbnails[n], [ui.content_region_avail()[0].max(1.0), height - space::FIELD]);
        }
        let number = |text: &str| {
            table.next_cell();
            ui.align_text_to_frame_padding();
            row::cell_right(ui, text);
        };
        number(&c.length);
        if full {
            if r.levels.is_ok() {
                number(&format!("{} LUFS", c.loudness));
            } else {
                number("");
            }
            if c.clipped.is_some() {
                number("Clipped");
            } else if c.peak.is_empty() {
                number("");
            } else {
                number(&format!("{} dB", c.peak));
            }
            if let Some(tip) = c.clipped.or(c.peak_tip) { tips::says(ui, tip); }
            let info = &bank.info.ranges[pick.0][pick.1];
            number(&format!("{:+} dB", info.gain_db));
            table.next_cell();
            let how = played(info.skip_fraction);
            let label = if info.skip_fraction == 0.0 { "Equally" } else { how.as_str() };
            words::body(ui, label);
            tips::says(ui, &how);
        }
        if mouth { number(c.mouth.as_deref().unwrap_or("")); }
    }
}

/// The sources already on the tracks, including overlapping microphone takes.
pub(super) fn sources(cx: &mut Cx<'_, '_>, id: u64) {
    use crate::ui::kit::row::Row;
    let Ok(mix) = cx.app.mixes.get(id) else { return };
    let project = mix.project().clone();
    if project.tracks.iter().all(|t| t.clips.is_empty()) {
        words::wrapped(cx.ui, "Import a sound or record a take to see it here.");
        return;
    }
    crate::ui::kit::touch::scroll(cx.ui, "##sound-sources", cx.room, || {
        for t in &project.tracks {
            if t.clips.is_empty() { continue; }
            words::section(cx.ui, &t.name);
            for c in &t.clips {
                let picked = cx.app.mixes.get(id).is_ok_and(|m| m.picked.contains(&c.id));
                let tip = if c.take { "Uses this take in place of the others here" } else { "Picks this clip and moves the playhead to it" };
                if Row::new(&format!("sound-source-{}", c.id), &c.name).icon(if c.take { Icon::Mic } else { Icon::Wave })
                    .selected(picked, cx.focused).does(tip).note(&super::says_time(c.end() - c.at, project.rate)).show(cx.ui).clicked
                {
                    if let Ok(m) = cx.app.mixes.get_mut(id) {
                        m.stretch = None;
                        m.picked = vec![c.id];
                        m.lane = Some(t.id);
                        m.head = c.at;
                    }
                    if c.take { ask(cx, id, Edit::UseTake(c.id)); }
                    cx.app.mix_follow(id);
                }
            }
        }
    });
}

fn duration(clip: &Clip) -> f32 {
    tracks::secs(clip.frames() as u64, clip.rate.max(1))
}

fn selection(span: &Span, rate: u32, end: u64) -> Option<(u64, u64)> {
    let s = span.stretch.as_ref()?;
    let (a, b) = (tracks::frames(s.from, rate).min(end), tracks::frames(s.to, rate).min(end));
    (a < b).then_some((a, b))
}

fn playing(app: &App, id: Option<TagId>, st: &SoundUi) -> bool {
    let state = app.sound_state();
    state.playing && match state.tag {
        Some(t) => Some(t) == id && (state.range, state.permutation) == st.pick,
        None => st.playing_from.is_some() && app.mix_playing().is_none(),
    }
}

/// A single play stops at the selection's end. The audio output accepts
/// loops by time, but an excerpt played once is a slice of whole PCM frames.
pub(super) fn play(app: &mut App, bank: &Bank, id: Option<TagId>, st: &mut SoundUi, toggle: bool) {
    if toggle && playing(app, id, st) {
        app.sound_stop();
        st.playing_from = None;
        return;
    }
    let Ok(clip) = bank.clip(st.pick) else { return };
    let end = clip.frames() as u64;
    let part = selection(&st.span, clip.rate, end);
    let at = tracks::frames(st.span.head, clip.rate);
    let (from, to) = part.unwrap_or((if at >= end { 0 } else { at }, end));
    let ms = |f: u64| f * 1000 / u64::from(clip.rate.max(1));
    let (r, p) = st.pick;
    let result = if let Some(id) = id.filter(|_| bank.held.is_none() && st.looping) {
        let (a, b) = part.unwrap_or((0, end));
        app.sound_play_region(id, r, p, ms(from), Some((ms(a), ms(b).max(ms(a) + 1))))
    } else if let Some(id) = id.filter(|_| bank.held.is_none() && part.is_none()) {
        app.sound_play(id, r, p, ms(from))
    } else {
        let ch = usize::from(clip.channels);
        let pcm = if (from, to) == (0, end) { clip.pcm.clone() } else {
            clip.pcm[from as usize * ch..to as usize * ch].into()
        };
        let excerpt = Clip { rate: clip.rate, channels: clip.channels, pcm };
        app.sound_play_clip(&excerpt)
    };
    match result {
        Ok(_) => {
            st.problem = None;
            st.playing_from = Some(if app.sound_state().tag.is_some() { 0.0 } else { tracks::secs(from, clip.rate) });
        }
        Err(e) => st.problem = Some(e.to_string()),
    }
}

fn edit(cx: &mut Cx<'_, '_>, id: TagId, st: &mut SoundUi, change: Option<Edit>) {
    let (range, permutation) = st.pick;
    let mix = match cx.app.mix_open_sound(id, range, permutation) {
        Ok(id) => id,
        Err(e) => {
            st.problem = Some(e);
            return;
        }
    };
    if st.playing_from.take().is_some() { cx.app.sound_stop(); }
    let Ok(m) = cx.app.mixes.get_mut(mix) else { return };
    // Never cut an unrelated part of a previously edited document.
    if m.revision != 0 || m.path.is_some() || m.is_changed() {
        if change.is_some() {
            cx.app.info("This take already has edits. Pick the part on its tracks before changing it.");
        }
        return;
    }
    let Some(track) = m.project().tracks.first().map(|t| t.id) else { return };
    let part = selection(&st.span, m.rate(), m.end());
    m.stretch = part.map(|(from, to)| Selection { from, to, tracks: vec![track] });
    m.lane = Some(track);
    m.head = tracks::frames(st.span.head, m.rate()).min(m.end());
    m.repeat = st.looping;
    if let Some(change) = change {
        ask(cx, mix, change);
    }
}

pub(super) fn tools(cx: &mut Cx<'_, '_>, bank: &Bank, id: Option<TagId>, st: &mut SoundUi, music: bool, dialogue: bool) {
    let ui = cx.ui;
    let io = ui.io();
    let command = io.key_ctrl() || io.key_super();
    let keys = !music && !ui.is_any_item_active() && !io.want_text_input() && !io.key_alt() && lips::wave_has_keys(cx.app)
        && !ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP);
    let key = |k| keys && !command && pressed(ui, k);
    let ready = bank.clip(st.pick);
    let off = ready.is_err().then_some("Pick a take that can be heard");
    let edit_off = off.or(bank.held.as_ref().map(|_| "Open the level that holds this sound to edit it"));
    if !music && bank.held.is_none() && (dialogue || sound::is_dialogue(&bank.info, &bank.rows)) && let Some(id) = id {
        let mouth = key(Key::Key2).then_some(1);
        if let Some(to) = lips::switch(ui, 0).or(mouth) {
            if dialogue {
                let mut actions = Vec::new();
                crate::ui::tags::go_to_tag(cx.app, id, &mut actions);
                for action in actions { cx.app.dispatch(action); }
            }
            cx.app.lips_follow(id);
            cx.app.lips.show(st.pick);
            tag::show(cx.app, lips::LENSES[to]);
        }
        bar::gap(ui);
    }
    let heard = playing(cx.app, id, st);
    let (icon, name, does) = if heard { (Icon::Stop, "Stop", "Stops this take") }
        else { (Icon::Play, "Play take", "Plays the selection, or from the playhead") };
    if Tool::new("sound-play", icon, name, does).key(Bound::Panel("Play it, or stop")).off(off).show(ui) {
        play(cx.app, bank, id, st, true);
    }
    if !music {
        bar::next(ui);
        if (Tool::new("sound-loop", Icon::Repeat, "Loop", "Repeats the selection or the whole take").switch(st.looping)
            .key(Bound::Panel("Repeat, or not")).off(edit_off).show(ui) || key(Key::L)) && edit_off.is_none()
        {
            st.looping = !st.looping;
            if heard { play(cx.app, bank, id, st, false); }
        }
        bar::next(ui);
        let fit = Tool::new("sound-fit", Icon::Fit, "Fit", "Shows the whole take")
            .key(Bound::Panel("Fit what is picked, or all of it"))
            .off(off).show(ui);
        if fit || (off.is_none() && key(Key::F)) {
            st.span.fit();
        }
        bar::gap(ui);
        let none = edit_off.or(st.span.stretch.is_none().then_some("Pick a stretch of the wave first"));
        let cut = Tool::new("sound-cut", Icon::Split, "Cut", "Takes out the selection and closes the gap").off(none).key(Bound::Panel("Cut what is picked")).show(ui);
        let mut change = (none.is_none() && (cut || (keys && command && pressed(ui, Key::X)))).then_some(Edit::Cut(None));
        for (code, icon, name, does, k, one) in [
            ("sound-rise", Icon::FadeIn, "Fade in", "Fades from silence over the selection or the take", Key::LeftBracket, Change::FadeIn { shape: Shape::Linear }),
            ("sound-fall", Icon::FadeOut, "Fade out", "Fades to silence over the selection or the take", Key::RightBracket, Change::FadeOut { shape: Shape::Linear }),
        ] {
            bar::next(ui);
            if Tool::new(code, icon, name, does).key(Bound::Panel(name)).off(edit_off).show(ui) || key(k) {
                change = Some(tracks::change(one));
            }
        }
        if let (None, Some(id), Some(one)) = (edit_off, id, change) { edit(cx, id, st, Some(one)); }
        bar::next(ui);
        if Tool::new("sound-sel-clear", Icon::Close, "Clear selection", "Leaves the playhead in place").key(Bound::Panel("Stop, or pick nothing")).off(st.span.stretch.is_none().then_some("No stretch is selected")).show(ui)
            || (key(Key::Escape) && !st.span.held())
        {
            if heard { cx.app.sound_stop(); }
            st.span.stretch = None;
        }
    }
    bar::gap(ui);
    let title = if music { "Edit piece" } else { "Edit on tracks" };
    if bar::centred(ui, size::BUTTON, || Button::new("sound-tracks", title, "Opens this take with its tracks, effects and package destination").off(edit_off).show(ui))
        && let Some(id) = id
    {
        edit(cx, id, st, None);
    }
    if !music && cx.room[0] > 600.0 && let Ok(c) = ready {
        bar::gap(ui);
        bar::word(ui, &format!("{:.2} / {:.2} s", st.span.head, duration(c)));
    }
}

#[derive(Default)]
pub(super) struct Drawing {
    at: Option<(Take, [usize; 2], usize)>,
    channels: Vec<Vec<[f32; 2]>>,
}

/// The two sides of a stereo recording can cancel if averaged together.
/// Each track gets its own minimum and maximum, even for opposite phases.
fn peaks(c: &Clip, [lo, hi]: [usize; 2], bins: usize) -> Vec<Vec<[f32; 2]>> {
    let ch = usize::from(c.channels.max(1));
    let mut out = vec![Vec::with_capacity(bins); ch];
    if hi <= lo { return out; }
    for i in 0..bins {
        let a = lo + i * (hi - lo) / bins;
        let b = (lo + (i + 1) * (hi - lo) / bins).max(a + 1).min(hi);
        for (n, side) in out.iter_mut().enumerate() {
            let samples = c.pcm[a * ch..b * ch].chunks_exact(ch).map(|p| p[n]);
            let (low, high) = samples.fold((i16::MAX, i16::MIN), |(l, h), v| (l.min(v), h.max(v)));
            side.push([f32::from(low) / 32768.0, f32::from(high) / 32768.0]);
        }
    }
    out
}

impl Drawing {
    pub(super) fn show(&mut self, cx: &mut Cx<'_, '_>, b: &Bank, id: Option<TagId>, st: &mut SoundUi) {
        let Ok(c) = b.clip(st.pick) else { return };
        let ui = cx.ui;
        if playing(cx.app, id, st) {
            if !st.span.held() {
                st.span.head = st.playing_from.unwrap_or(0.0) + cx.app.sound_state().position_ms as f32 * 0.001;
                st.span.follow();
            }
            crate::perf::keep_drawing("sound");
        } else {
            st.playing_from = None;
        }
        let length = duration(c);
        let ([a, z], width) = st.span.lane(cx.room[0], length);
        let over = [a.max(0.0), z.min(length)];
        let frames = over.map(|t| (tracks::frames(t, c.rate) as usize).min(c.frames()));
        let bins = width.ceil().clamp(1.0, 4096.0) as usize;
        let key = (st.pick, frames, bins);
        if self.at != Some(key) {
            self.at = Some(key);
            self.channels = peaks(c, frames, bins);
        }
        let name = take_name(b, st.pick);
        let height = ((cx.room[1] - size::RULER - 4.0) / self.channels.len().max(1) as f32).max(size::WAVE_TRACK);
        let tracks: Vec<_> = self.channels.iter().enumerate().map(|(i, columns)| {
            let label = match (c.channels, i) { (1, _) => "Mono", (2, 0) => "Left", (2, _) => "Right", _ => "Channel" };
            Track {
                id: i as u32 + 1, name: label, high: height, icon: Some(Icon::Sound),
                does: "Both channels are edited together",
                clips: vec![timeline::Clip {
                    id: i as u32 + 1, name: &name, from: 0.0, to: length,
                    does: "Click to hear from here. Drag to select a stretch",
                    colour: ink::SOUND,
                    wave: Some(Wave { over, columns, picture: None }),
                    ..Default::default()
                }],
                ..Default::default()
            }
        }).collect();
        let line = Timeline {
            id: "sound-wave", length, step: 1.0 / c.rate.max(1) as f32, tracks: &tracks, clock: Clock::Seconds,
            marks: &[], range: None, snap: true, takes: None, off: None,
        };
        let hits = line.show(ui, cx.room, &mut st.span);
        for hit in hits {
            match hit {
                Hit::Play => play(cx.app, b, id, st, true),
                Hit::Head { done: true, .. } if ui.is_mouse_released(dear_imgui_rs::MouseButton::Left) => play(cx.app, b, id, st, false),
                Hit::Picked => if let Some(s) = &mut st.span.stretch {
                    s.tracks = tracks.iter().map(|t| t.id).collect();
                },
                Hit::Range(Some([from, to])) => {
                    st.span.stretch = Some(timeline::Stretch { from, to, tracks: tracks.iter().map(|t| t.id).collect() });
                }
                Hit::Delete if st.span.stretch.is_some() && b.held.is_none() => if let Some(id) = id {
                    let ripple = if ui.io().key_shift() { Ripple::Off } else { Ripple::Tracks };
                    edit(cx, id, st, Some(Edit::Remove { on: None, ripple }));
                },
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn opposite_channels_keep_their_own_peaks() {
        let c = Clip { rate: 22050, channels: 2, pcm: vec![16384, -16384, 8192, -8192].into() };
        assert_eq!(peaks(&c, [0, 2], 1), [vec![[0.25, 0.5]], vec![[-0.5, -0.25]]]);
    }
}
