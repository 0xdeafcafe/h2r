//! The original take. Selection and zoom use the same timeline as a mix.
//! The first edit opens (or resumes) the actual undoable mix of this take.
use dear_imgui_rs::{Key, TableColumnWidth};
use map::TagId;
use sound_edit::envelope::Shape;
use sound_edit::fx::Effect;
use sound_edit::project::{Change, Clip as Part, Loop, Ripple, Selection};
use sound_edit::{Audio, Project};

use super::super::{lips, tag};
use super::{ask, disc, pressed, tracks};
use crate::app::App;
use crate::app::audition::Clip;
use crate::app::mixes::{Edit, EffectOp, LineOp, Lines, Pitches, Whose};
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::{self, Table};
use crate::ui::kit::timeline::{self, Clock, Hit, Span, Timeline, Track, Wave, ink};
use crate::ui::kit::field::Combo;
use crate::ui::kit::tabs;
use crate::ui::kit::tips::{self, Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::waveform::Band;
use crate::ui::kit::{bar, words};
use crate::ui::shell::Cx;
use crate::ui::sound::{self, Bank, SoundUi, Take};

/// How fast a take can be heard here.
const SPEEDS: [f32; 5] = [0.25, 0.5, 1.0, 1.5, 2.0];
const SPEED_W: f32 = size::VALUE_ROW_INLINE;
/// How loud Even out brings a take, and the loudest sample it may come to.
const EVEN_LUFS: f64 = -14.0;
const EVEN_PEAK: f64 = -1.0;
/// How much louder Louder makes it, dB.
const LOUDER: f64 = 3.0;
/// The levels written beside a wave, by how far up it they are.
const LEVELS: [(f32, &str); 4] = [(0.985, "0 dB"), (0.854, "-3"), (0.75, "-6"), (0.626, "-12")];
/// What the waves can be drawn as, and what the ruler counts in.
const SHOWN: [(&str, &str); 2] = [("Wave", "How loud it is, from moment to moment"), ("Pitches", "Which notes are in it: low ones at the foot, loud ones light")];
const TIMES: [(&str, &str); 2] = [("Seconds", "The ruler says seconds"), ("Frames", "The ruler counts the samples of the take")];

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
        columns.extend([("Loudness", 0.9), ("Loudest", 0.9), ("Volume", 0.8), ("Played", 1.0), ("Changed", 1.0)]);
    }
    let path = id.and_then(|id| cx.app.shown_tags().tag(id)).map(|t| t.name.clone()).unwrap_or_default();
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
        let heard = pick == st.pick && playing(cx.app, id, st);
        let (icon, word, does) = if heard { (Icon::Stop, "Stop", "Stops this take") } else { (Icon::Play, "Play", "Plays this take from its start") };
        let off = bank.clip(pick).is_err().then_some("This take cannot be read");
        if Tool::new(&format!("sound-perm-play-{}-{}", r.range, r.permutation), icon, word, does).off(off).show(ui) {
            choose(cx.app, id, st, pick);
            st.span.head = 0.0;
            st.span.stretch = None;
            play(cx.app, bank, id, st, heard);
        }
        bar::next(ui);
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
            table.next_cell();
            let changed = cx.app.mixes.all().iter().map(|m| m.project()).find(|p| p.target.as_ref().is_some_and(|t| t.looping.is_none() && t.tag.eq_ignore_ascii_case(&path) && (t.range, t.permutation) == pick)).map(changed).unwrap_or_default();
            words::body(ui, &changed.join(", "));
            if !changed.is_empty() { tips::says(ui, "What was done to it on its tracks. Edit on tracks opens them"); }
        }
        if mouth { number(c.mouth.as_deref().unwrap_or("")); }
    }
}

/// What was done to the first clip of `p` and to the whole of it, in a word
/// each.
pub(super) fn changed(p: &Project) -> Vec<&'static str> {
    let clips = || p.tracks.iter().flat_map(|t| &t.clips);
    let effects = || clips().flat_map(|c| &c.effects.slots).chain(p.tracks.iter().flat_map(|t| &t.effects.slots)).chain(&p.effects.slots).filter(|s| s.on);
    let even = |e: &Effect| matches!(e, Effect::NormalisePeak { .. } | Effect::NormaliseLoudness { .. });
    [
        (clips().count() > 1 || clips().any(|c| c.from > 0), "Cut"),
        (clips().any(|c| c.fade_in.len > 0 || c.fade_out.len > 0), "Fade"),
        (p.gain_db != 0.0 || clips().any(|c| c.gain_db != 0.0 || !c.volume.is_empty()) || p.tracks.iter().any(|t| t.gain_db != 0.0 || !t.volume.is_empty()), "Volume"),
        (effects().any(|s| even(&s.effect)), "Even"),
        (effects().any(|s| !even(&s.effect)), "Effects"),
        (p.loop_points.is_some(), "Joined"),
    ]
    .into_iter()
    .filter_map(|(on, word)| on.then_some(word))
    .collect()
}

/// The sources already on the tracks, including overlapping microphone takes.
pub(super) fn sources(cx: &mut Cx<'_, '_>, id: u64) {
    use crate::ui::kit::row::Row;
    let Ok(mix) = cx.app.mixes.get(id) else { return };
    let project = mix.project().clone();
    if project.tracks.iter().all(|t| t.clips.is_empty()) {
        words::wrapped(cx.ui, "Bring in a sound or record a take to see it here.");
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

pub(super) fn playing(app: &App, id: Option<TagId>, st: &SoundUi) -> bool {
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
    // Going round is always at its own speed: the choice of one is off.
    let speed = if st.looping { 1.0 } else { st.speed };
    let result = if let Some(id) = id.filter(|_| bank.held.is_none() && st.looping) {
        let (a, b) = part.unwrap_or((0, end));
        app.sound_play_region(id, r, p, ms(from), Some((ms(a), ms(b).max(ms(a) + 1))))
    } else if let Some(id) = id.filter(|_| bank.held.is_none() && part.is_none() && speed == 1.0) {
        app.sound_play(id, r, p, ms(from))
    } else {
        let ch = usize::from(clip.channels);
        let pcm = if (from, to) == (0, end) { clip.pcm.clone() } else {
            clip.pcm[from as usize * ch..to as usize * ch].into()
        };
        let rate = (clip.rate as f32 * speed).round().max(1.0) as u32;
        let excerpt = Clip { rate, channels: clip.channels, pcm };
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

/// Opens the take on its tracks and does what `make` says to its first clip.
/// A setting is the take's whatever was cut out of it, so one that is edited
/// already takes it too.
pub(super) fn settle(cx: &mut Cx<'_, '_>, id: TagId, st: &mut SoundUi, make: impl FnOnce(&Project, &Part) -> Option<Edit>) {
    let (range, permutation) = st.pick;
    let mix = match cx.app.mix_open_sound(id, range, permutation) {
        Ok(mix) => mix,
        Err(why) => {
            st.problem = Some(why);
            return;
        }
    };
    if st.playing_from.take().is_some() { cx.app.sound_stop(); }
    let one = cx.app.mixes.get(mix).ok().map(|m| m.project()).and_then(|p| {
        let first = p.tracks.iter().find_map(|t| t.clips.first())?;
        make(p, first)
    });
    if let Some(one) = one { ask(cx, mix, one); }
}

/// Opens the take on its tracks, with the stretch and the playhead where they
/// are here, and makes `change` there. The mix it is in, unless `change` was
/// not made.
pub(super) fn edit(cx: &mut Cx<'_, '_>, id: TagId, st: &mut SoundUi, change: Option<Edit>) -> Option<u64> {
    let (range, permutation) = st.pick;
    let mix = match cx.app.mix_open_sound(id, range, permutation) {
        Ok(id) => id,
        Err(e) => {
            st.problem = Some(e);
            return None;
        }
    };
    if st.playing_from.take().is_some() { cx.app.sound_stop(); }
    let whole = cx.app.sound_clip(id, range, permutation).map_or(0, |c| c.frames() as u64);
    let m = cx.app.mixes.get_mut(mix).ok()?;
    // A part of the take is that part of its tracks only while the take lies
    // there whole. Never cut another part of a document that was edited.
    let clips: Vec<&Part> = m.project().tracks.iter().flat_map(|t| &t.clips).collect();
    let same = matches!(clips.as_slice(), [c] if c.at == 0 && c.from == 0 && c.len == whole && c.frames() == c.len);
    if !same {
        let placed = st.span.stretch.is_some() || matches!(change, Some(Edit::Split { .. } | Edit::Paste { .. } | Edit::Repeat(_)));
        if change.is_some() && placed {
            cx.app.info("This take was cut already. Pick the part on its tracks before changing it.");
            return None;
        }
        m.stretch = None;
        m.picked.clear();
        if let Some(change) = change {
            ask(cx, mix, change);
        }
        return Some(mix);
    }
    m.picked.clear();
    let track = m.project().tracks.first().map(|t| t.id)?;
    let part = selection(&st.span, m.rate(), m.end());
    m.stretch = part.map(|(from, to)| Selection { from, to, tracks: vec![track] });
    m.lane = Some(track);
    m.head = tracks::frames(st.span.head, m.rate()).min(m.end());
    m.repeat = st.looping;
    if let Some(change) = change {
        ask(cx, mix, change);
    }
    Some(mix)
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
    if music {
        let heard = playing(cx.app, id, st);
        let (icon, name, does) = if heard { (Icon::Stop, "Stop", "Stops this take") } else { (Icon::Play, "Play take", "Plays the selection, or from the playhead") };
        if Tool::new("sound-play", icon, name, does).key(Bound::Panel("Play it, or stop")).off(off).show(ui) {
            play(cx.app, bank, id, st, true);
        }
    } else {
        let none = edit_off.or(st.span.stretch.is_none().then_some("Pick a stretch of the wave first"));
        let cut = Tool::new("sound-cut", Icon::Knife, "Cut", "Takes out the selection and closes the gap").off(none).key(Bound::Panel("Cut what is picked")).show(ui);
        let mut change = (none.is_none() && (cut || (keys && command && pressed(ui, Key::X)))).then_some(Edit::Cut(None));
        bar::next(ui);
        let does = "Opens it on its tracks with a line over the wave: a press on the line adds a point, to drag up and down";
        if Tool::new("sound-line", Icon::Curve, "Volume line", does).off(edit_off).show(ui)
            && let Some(id) = id
            && let Some(mix) = edit(cx, id, st, None)
        {
            super::look(cx.app, mix, |l| l.lines = Lines::Clips);
        }
        bar::gap(ui);
        let shift = io.key_shift();
        for (n, (code, words, does, bound, asked, off, one)) in [
            ("sound-keep", "Keep only this", "Takes out everything but the selection", Bound::Panel("Keep only the stretch"), key(Key::K), none, Edit::Keep(None)),
            ("sound-silence", "Silence", "Leaves nothing to hear where the selection is", Bound::Own("S"), key(Key::S) || (shift && key(Key::Delete)), none, Edit::Remove { on: None, ripple: Ripple::Off }),
            ("sound-rise", "Fade in", "Fades from silence over the selection or the take", Bound::Panel("Fade in"), key(Key::LeftBracket), edit_off, tracks::change(Change::FadeIn { shape: Shape::Linear })),
            ("sound-fall", "Fade out", "Fades to silence over the selection or the take", Bound::Panel("Fade out"), key(Key::RightBracket), edit_off, tracks::change(Change::FadeOut { shape: Shape::Linear })),
            ("sound-louder", "Louder", "Turns the selection or the take up by 3 dB", Bound::None, false, edit_off, tracks::change(Change::Volume { db: LOUDER })),
        ].into_iter().enumerate() {
            if n > 0 { bar::next(ui); }
            let hit = bar::centred(ui, size::BUTTON, || Button::new(code, words, does).key(bound).off(off).show(ui));
            if (hit || asked) && off.is_none() { change = Some(one); }
        }
        if let (None, Some(id), Some(one)) = (edit_off, id, change) { edit(cx, id, st, Some(one)); }
        bar::next(ui);
        let does = "Brings the take to -14 LUFS, as loud as most of the game's are, with no sample over -1 dB";
        let even = bar::centred(ui, size::BUTTON, || Button::new("sound-level", "Even out", does).key(Bound::Panel("Even out")).off(edit_off).show(ui));
        if (even || key(Key::N)) && let (None, Some(id)) = (edit_off, id) {
            settle(cx, id, st, |_, clip| {
                let effect = Effect::NormaliseLoudness { lufs: EVEN_LUFS, ceiling_dbfs: EVEN_PEAK };
                let last = clip.effects.slots.iter().rposition(|s| matches!(s.effect, Effect::NormaliseLoudness { .. }));
                let op = match last {
                    Some(index) => EffectOp::Set { index, effect: Some(effect), on: Some(true) },
                    None => EffectOp::Add { effect, at: None },
                };
                Some(Edit::Effect { on: Whose::Clip(clip.id), op })
            });
        }
        bar::next(ui);
        let does = "Marks the selection, or the whole take, as the part that goes round, its end into its start";
        if bar::centred(ui, size::BUTTON, || Button::new("sound-join", "Join the ends", does).off(edit_off).show(ui))
            && let (Some(id), Ok(clip)) = (id, ready)
        {
            let (from, to) = selection(&st.span, clip.rate, clip.frames() as u64).unwrap_or((0, clip.frames() as u64));
            edit(cx, id, st, Some(Edit::Repeat(Some(Loop { from, to }))));
        }
        bar::next(ui);
        if Tool::new("sound-sel-clear", Icon::Close, "Clear selection", "Leaves the playhead in place").key(Bound::Panel("Stop, or pick nothing")).off(st.span.stretch.is_none().then_some("No stretch is selected")).show(ui)
            || (key(Key::Escape) && !st.span.held())
        {
            if playing(cx.app, id, st) { cx.app.sound_stop(); }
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
}

/// The row over the waves: where it plays from and how fast, what a drag
/// catches on, how the take is drawn, and what goes in at the playhead.
pub(super) fn transport(cx: &mut Cx<'_, '_>, bank: &Bank, id: Option<TagId>, st: &mut SoundUi) {
    let ui = cx.ui;
    let Ok(clip) = bank.clip(st.pick) else { return };
    let end = duration(clip);
    let io = ui.io();
    let keys = !ui.is_any_item_active() && !io.want_text_input() && !io.key_alt() && !io.key_ctrl() && !io.key_super() && lips::wave_has_keys(cx.app)
        && !ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP);
    let key = |k| keys && pressed(ui, k);
    let edit_off = bank.held.as_ref().map(|_| "Open the level that holds this sound to edit it");
    let heard = playing(cx.app, id, st);
    let width = cx.room[0];
    bar::pane_tools(ui, width, 4.0 * size::TOOL + 3.0 * bar::NEXT, |side| match side {
        bar::End::Left => {
            if Tool::new("sound-start", Icon::ToStart, "To the start", "Puts the playhead at the start of the take").key(Bound::Panel("To the start")).show(ui) || key(Key::Home) {
                crate::ui::kit::touch::acted("to_the_start");
                st.span.head = 0.0;
                if heard { play(cx.app, bank, id, st, false); }
            }
            bar::next(ui);
            let (icon, name, does) = if heard { (Icon::Stop, "Stop", "Stops this take") } else { (Icon::Play, "Play", "Plays the selection, or from the playhead") };
            if Tool::new("sound-play", icon, name, does).key(Bound::Panel("Play it, or stop")).show(ui) {
                play(cx.app, bank, id, st, true);
            }
            bar::next(ui);
            if Tool::new("sound-end", Icon::ToEnd, "To the end", "Puts the playhead at the end of the take").key(Bound::Panel("To the end")).show(ui) || key(Key::End) {
                if heard { cx.app.sound_stop(); }
                st.playing_from = None;
                st.span.head = end;
            }
            bar::next(ui);
            let slow = (!st.looping && st.speed != 1.0).then_some("Set Speed to 1\u{d7} first: it goes round at its own speed");
            let off = edit_off.or(slow);
            if (Tool::new("sound-loop", Icon::Repeat, "Go round", "Repeats the selection or the whole take").switch(st.looping).key(Bound::Panel("Repeat, or not")).off(off).show(ui) || key(Key::L)) && off.is_none() {
                st.looping = !st.looping;
                if heard { play(cx.app, bank, id, st, false); }
            }
            bar::gap(ui);
            bar::word(ui, "Speed");
            let words = SPEEDS.map(|s| format!("{s}\u{d7}"));
            let words: Vec<&str> = words.iter().map(String::as_str).collect();
            let on = SPEEDS.iter().position(|s| *s == st.speed).unwrap_or(2);
            let tip = Tip::new("Speed", "How fast it plays here, higher the faster. The game always plays it at its own");
            let round = st.looping.then_some("Turn Go round off first: it goes round at its own speed");
            if let Some(n) = Combo::new("sound-speed", tip, words[on], SPEED_W).bar().off(round).choose(ui, &words, on) {
                st.speed = SPEEDS[n];
                if heard { play(cx.app, bank, id, st, false); }
            }
            bar::gap(ui);
            if Tool::new("sound-snap", Icon::Snap, "Snap", "What is dragged catches on the ends of the take and the playhead").switch(!st.free).show(ui) {
                st.free = !st.free;
            }
            bar::next(ui);
            let edge = (st.span.head <= 0.0 || st.span.head >= end).then_some("Put the playhead inside the take first");
            if Tool::new("sound-split", Icon::Split, "Split", "Cuts the take in two at the playhead, on its tracks").key(Bound::Panel("Cut the clips at the playhead")).off(edit_off.or(edge)).show(ui)
                && let Some(id) = id
            {
                edit(cx, id, st, Some(Edit::Split { clips: None, at: None }));
            }
            bar::gap(ui);
            if let Some(n) = tabs::switch(ui, "sound-shown", &SHOWN, usize::from(st.pitches)) { st.pitches = n == 1; }
            bar::gap(ui);
            if let Some(n) = tabs::switch(ui, "sound-times", &TIMES, usize::from(st.in_frames)) { st.in_frames = n == 1; }
        }
        bar::End::Right => {
            #[cfg(feature = "native")]
            let never = None;
            #[cfg(not(feature = "native"))]
            let never = Some(crate::app::mixes::NOT_HERE);
            let does = "Opens it on its tracks and turns the microphone on. Record there starts a take at the playhead";
            if Tool::new("sound-record", Icon::Record, "Record", does).off(edit_off.or(never)).show(ui)
                && let Some(id) = id
                && let Some(mix) = edit(cx, id, st, None)
            {
                super::side::press(cx, mix);
                cx.show_pane(super::PROPERTIES);
            }
            bar::next(ui);
            let none = st.span.stretch.is_none().then_some("Pick a stretch of the wave first");
            if Tool::new("sound-copy", Icon::Copy, "Copy", "Copies the selection, for this sound or another").off(edit_off.or(none)).show(ui)
                && let Some(id) = id
            {
                edit(cx, id, st, Some(Edit::Copy(None)));
            }
            bar::next(ui);
            let to = crate::app::interact::PasteTo::Sound { id: 0, at: None, track: None, ripple: Ripple::Tracks };
            let empty = cx.app.editor_paste_refusal(&to, crate::ui::interact::system_text(ui).as_deref());
            if Tool::new("sound-paste", Icon::Paste, "Paste", "Puts what was copied at the playhead, on its tracks").off(edit_off.or(empty.as_deref())).show(ui)
                && let Some(id) = id
            {
                edit(cx, id, st, Some(Edit::Paste { at: None, track: None, ripple: Ripple::Tracks }));
            }
            bar::next(ui);
            if Tool::new("sound-fit", Icon::Fit, "Fit", "Shows the whole take").key(Bound::Panel("Fit what is picked, or all of it")).show(ui) || key(Key::F) {
                crate::ui::kit::touch::acted("fit");
                st.span.fit();
            }
        }
    });
}

#[derive(Default)]
pub(super) struct Drawing {
    at: Option<(Take, [usize; 2], usize)>,
    channels: Vec<Vec<[f32; 2]>>,
    /// Each side by itself, for its pitches, and the take they are of.
    sides: Option<(Take, Vec<Audio>)>,
    pitches: Pitches,
    /// Pictures of them are on the GPU.
    pictured: bool,
}

/// What the pictures of a take's pitches are called on the GPU.
const PICTURES: &str = "sound-take-pitches-";

/// Each side of `c` as a sound of its own.
fn sides(c: &Clip) -> Vec<Audio> {
    let ch = usize::from(c.channels.max(1));
    (0..ch).filter_map(|side| Audio::new(1, c.rate, c.pcm.iter().skip(side).step_by(ch).map(|s| f32::from(*s) / 32768.0).collect()).ok()).collect()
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
                st.span.head = st.playing_from.unwrap_or(0.0) + cx.app.sound_state().position_ms as f32 * 0.001 * if st.looping { 1.0 } else { st.speed };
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
        let height = ((cx.room[1] - size::RULER - 4.0) / self.channels.len().max(1) as f32).max(size::WAVE_TRACK);
        let mut pictures = vec![None; self.channels.len()];
        if st.pitches {
            if self.sides.as_ref().is_none_or(|(of, _)| *of != st.pick) {
                self.sides = Some((st.pick, sides(c)));
                self.pitches = Pitches::default();
            }
            let sharp = ui.io().display_framebuffer_scale();
            let tall = Wave::body(height);
            let size = [width * sharp[0], tall * sharp[1]].map(|v| v.ceil().clamp(1.0, 4096.0) as usize);
            let mut whole = self.pitches.work();
            for (n, audio) in self.sides.iter().flat_map(|(_, all)| all.iter().enumerate()) {
                match self.pitches.picture(n as u64, audio, frames.map(|f| f as f64), size) {
                    Ok((picture, done)) => {
                        whole &= done;
                        if let Some(slot) = pictures.get_mut(n) {
                            *slot = cx.studio.map_list.picture(cx.gpu, &format!("{PICTURES}{n}"), &picture);
                        }
                    }
                    Err(why) => st.problem = Some(why),
                }
            }
            self.pictured = true;
            if !whole { crate::perf::keep_drawing("sound pitches"); }
        } else if std::mem::take(&mut self.pictured) {
            cx.studio.map_list.forget(cx.gpu, PICTURES);
            self.sides = None;
        }
        let name = take_name(b, st.pick);
        let tracks: Vec<_> = self.channels.iter().enumerate().map(|(i, columns)| {
            let label = match (c.channels, i) { (1, _) => "Mono", (2, 0) => "Left", (2, _) => "Right", _ => "Channel" };
            Track {
                id: i as u32 + 1, name: label, high: height, fitted: true, icon: Some(Icon::Sound),
                does: "Both channels are edited together",
                clips: vec![timeline::Clip {
                    id: i as u32 + 1, name: &name, from: 0.0, to: length,
                    does: "Click to hear from here. Drag to select a stretch",
                    colour: ink::SOUND,
                    wave: Some(Wave { over, columns, picture: pictures[i] }),
                    ..Default::default()
                }],
                scale: if st.pitches { &[] } else { &LEVELS },
                ..Default::default()
            }
        }).collect();
        let line = Timeline {
            id: "sound-wave", length, step: 1.0 / c.rate.max(1) as f32, tracks: &tracks, clock: if st.in_frames { Clock::Frames(c.rate as f32) } else { Clock::Seconds },
            marks: &[], range: None, snap: !st.free, takes: None, off: None,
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
