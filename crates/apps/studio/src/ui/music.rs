//! The music editor, the document of an `lsnd` tag
//! (docs/apps/studio/rich-editors.md, "Music: looping sounds"): it draws
//! the front tab's looping sound while the Tags tool shows it.
//!
//! Up top, the plan: when the loop stops and when (if at all) the
//! alternate sequence is asked for. Under it, the timeline: one lane per
//! track, every sound the engine would start under the plan as a bar (an
//! overlay thinner, a fade's tail lighter, a piece that is not decoded
//! hatched grey), and the playhead. Under the timeline, each track's
//! gain, **Mute** and **Solo**, and its seven pieces in the engine's order
//! with their sound, length and source. **Swap…** puts a WAV or FLAC file
//! in a piece's place; a swapped piece shows the tempo found, **Snap to
//! beat**, its start and end, and for a loop piece the crossfade over its
//! seam. **Play** mixes the plan as the engine sequences it and plays it;
//! **Save** writes the remix as package patches. Everything goes through
//! `App::lsnd_*` ([`crate::app::music`]), which `lsnd.*` shares.
use dear_imgui_rs::Ui;
use map::TagId;

use crate::app::music::{self, PIECES, Plan, Sequenced};
use crate::app::{App, Doc, ToolKind};
use crate::theme::{self, icon};

/// The map shown and the tag.
type Key = (Option<String>, TagId);

/// The rate the window times pieces at (a play mixes at the output's).
const READ_RATE: u32 = 48_000;
/// A lane's height, pixels.
const LANE_HEIGHT: f32 = 26.0;
/// Frames between reads of the tag (its fields may be edited elsewhere).
const REREAD_FRAMES: u32 = 30;

/// The window's own state.
#[derive(Default)]
pub struct MusicUi {
    read: Option<(Key, Result<Sequenced, String>)>,
    frames: u32,
    /// The loop being heard (the mix starts at the output's position 0).
    heard: Option<Key>,
    problem: Option<String>,
    note: Option<String>,
}

impl MusicUi {
    fn stale(&mut self) {
        self.read = None;
    }
}

/// The looping sound the editor draws: the front tab's while the Tags tool
/// shows it, else the one selected there.
pub fn target(app: &App) -> Option<(TagId, String)> {
    if app.tool != ToolKind::Tags
        || matches!(app.front_doc(), Some(Doc::Voice | Doc::Forge | Doc::SourceAsset(_)))
    {
        return None;
    }
    let id = app.front_tag_doc().or(app.shown_tags().selected)?;
    if app.as_fields(id) {
        return None;
    }
    let entry = app.shown_tags().tag(id)?;
    (entry.group == music::LSND).then(|| (id, entry.name.clone()))
}

/// The window, when the front document is a looping sound.
pub fn window(ui: &Ui, app: &mut App, st: &mut MusicUi) {
    let Some((id, name)) = target(app) else {
        return;
    };
    let key: Key = (app.shown_map_name().map(str::to_owned), id);
    super::frame::pane(ui.window("Music###music"), dear_imgui_rs::WindowFlags::empty()).build(|| {
        ui.text(format!("{} {name}", icon::SOUND));
        body(ui, app, st, id, key);
    });
}

fn body(ui: &Ui, app: &mut App, st: &mut MusicUi, id: TagId, key: Key) {
    st.frames += 1;
    if st.read.as_ref().map(|r| &r.0) != Some(&key) || st.frames >= REREAD_FRAMES {
        st.frames = 0;
        st.read = Some((key.clone(), app.lsnd_sequence(id, None, READ_RATE)));
    }
    let s = match st.read.as_ref().map(|r| &r.1) {
        Some(Ok(s)) => s.clone(),
        Some(Err(e)) => {
            crate::ui::states::failed(ui, "The looping sound could not be read", e);
            if ui.button("Try again##music-read") {
                st.stale();
            }
            return;
        }
        None => return,
    };
    let mut changed = false;

    // The plan.
    let mut plan: Plan = app.lsnd_remix(id).map(|r| r.plan).unwrap_or_default();
    let mut stop = (plan.stop_at_ms / 1000.0) as f32;
    if ui.slider_f32("Stop at (s)##music-stop", &mut stop, 1.0, (music::MAX_PLAN_MS / 1000.0) as f32) {
        plan.stop_at_ms = f64::from(stop) * 1000.0;
        changed = true;
    }
    let mut alternate = plan.alternate_at_ms.is_some();
    if crate::ui::controls::toggle(ui, "Alternate", "music-alt", &mut alternate) {
        plan.alternate_at_ms = alternate.then(|| plan.stop_at_ms / 2.0);
        changed = true;
    }
    if let Some(at) = plan.alternate_at_ms {
        ui.same_line();
        let mut a = (at / 1000.0) as f32;
        if ui.slider_f32("at (s)##music-alt-at", &mut a, 0.0, stop) {
            plan.alternate_at_ms = Some(f64::from(a) * 1000.0);
            changed = true;
        }
    }
    if changed {
        app.lsnd_remix_mut(id).plan = plan;
    }

    // The timeline.
    let length = s.spans.iter().map(|sp| sp.end_ms()).fold(plan.stop_at_ms, f64::max).max(1.0);
    let width = ui.content_region_avail()[0].max(64.0);
    let x_of = |origin: f32, ms: f64| origin + (ms / length) as f32 * width;
    let origin = ui.cursor_screen_pos();
    let lanes = s.looping.tracks.len().max(1);
    ui.dummy([width, LANE_HEIGHT * lanes as f32]);
    let dl = ui.get_window_draw_list();
    dl.add_rect(origin, [origin[0] + width, origin[1] + LANE_HEIGHT * lanes as f32], theme::BG)
        .rounding(6.0)
        .filled(true)
        .build();
    for sp in &s.spans {
        let top = origin[1] + sp.track as f32 * LANE_HEIGHT + if sp.overlay { 14.0 } else { 3.0 };
        let bottom = top + if sp.overlay { 8.0 } else { LANE_HEIGHT - 6.0 };
        let silent = matches!(s.sources.get(&(sp.track, sp.piece)), Some(Err(_)));
        let alt = matches!(PIECES[sp.piece].name, "alt_trans_in" | "alt_loop" | "alt_trans_out" | "alt_out");
        let colour = if silent {
            theme::RAISED
        } else if alt {
            theme::WARN
        } else {
            theme::ACCENT
        };
        let x0 = x_of(origin[0], sp.start_ms);
        let x1 = x_of(origin[0], sp.end_ms()).max(x0 + 2.0);
        // The fade's tail is lighter.
        let solid_end = sp.fade.map_or(x1, |(at, _)| x_of(origin[0], at).clamp(x0, x1));
        dl.add_rect([x0, top], [solid_end, bottom], colour).rounding(2.0).filled(true).build();
        if solid_end < x1 {
            let mut light = colour;
            light[3] = 0.4;
            dl.add_rect([solid_end, top], [x1, bottom], light).rounding(2.0).filled(true).build();
        }
        dl.add_rect([x0, top], [x1, bottom], theme::RULE).rounding(2.0).build();
    }
    let stop_x = x_of(origin[0], plan.stop_at_ms);
    dl.add_line([stop_x, origin[1]], [stop_x, origin[1] + LANE_HEIGHT * lanes as f32], theme::DIM).build();
    let state = app.sound_state();
    if st.heard.as_ref() == Some(&key) && state.playing {
        let at = x_of(origin[0], state.position_ms as f64);
        dl.add_rect([at, origin[1]], [at + 1.0, origin[1] + LANE_HEIGHT * lanes as f32], theme::WIDGET_FOCUS)
            .filled(true)
            .build();
    }
    ui.text_disabled(format!(
        "{} sounds over {:.1} s   blue: normal sequence, amber: alternate, grey: not decoded (silent)",
        s.spans.len(),
        length / 1000.0
    ));

    // Play, stop, save.
    if st.heard.as_ref() == Some(&key) && state.playing {
        if ui.button(format!("{} Stop##music-stop", icon::STOP)) {
            app.sound_stop();
        }
    } else if ui.button(format!("{} Play##music-play", icon::PLAY)) {
        match app.lsnd_mix(id, None, Some(0.0)) {
            Ok(_) => {
                st.heard = Some(key.clone());
                st.problem = None;
            }
            Err(e) => st.problem = Some(e),
        }
    }
    ui.same_line();
    if ui.button("Save to package##music-save") {
        match app.lsnd_save(id, None) {
            Ok(saved) => {
                st.problem = None;
                st.note = Some(format!(
                    "saved to {}: {} patches, {} files",
                    saved.package,
                    saved.patches.len(),
                    saved.files.len()
                ));
            }
            Err(e) => st.problem = Some(e),
        }
    }
    if let Some(n) = &st.note {
        ui.text_disabled(n);
    }
    if let Some(p) = &st.problem {
        crate::ui::states::failed(ui, "The music was not changed", p);
    }
    ui.separator();

    // Each track.
    for t in &s.looping.tracks {
        let i = t.index;
        ui.text(format!("Track {i}{}", if t.name.is_empty() { String::new() } else { format!("  {}", t.name) }));
        ui.text_disabled(format!(
            "gain {:+.1} dB   fade in {:.2} s   fade out {:.2} s   crossfade {:.2} s",
            t.gain_db, t.fade_in, t.fade_out, t.crossfade
        ));
        let remix = app.lsnd_remix(id).cloned().unwrap_or_default();
        let mut mute = remix.mute.get(i).copied().unwrap_or(false);
        let mut solo = remix.solo.get(i).copied().unwrap_or(false);
        let tracks = s.looping.tracks.len();
        if crate::ui::controls::toggle(ui, "Mute", &format!("music-mute-{i}"), &mut mute) {
            let r = app.lsnd_remix_mut(id);
            r.mute.resize(tracks, false);
            r.mute[i] = mute;
        }
        ui.same_line();
        if crate::ui::controls::toggle(ui, "Solo", &format!("music-solo-{i}"), &mut solo) {
            let r = app.lsnd_remix_mut(id);
            r.solo.resize(tracks, false);
            r.solo[i] = solo;
        }
        for (p, piece) in PIECES.iter().enumerate() {
            let sound = t.pieces[p];
            let swap = remix.swaps.get(&(i, p)).cloned();
            if sound == TagId::NULL && swap.is_none() {
                continue;
            }
            let length = s.timings[i].lengths[p].map_or_else(|| "?".to_owned(), |l| format!("{:.2} s", l / 1000.0));
            let source = match s.sources.get(&(i, p)) {
                Some(Ok(src)) => (*src).to_owned(),
                Some(Err(why)) => format!("not decoded, silent: {why}"),
                None => String::new(),
            };
            let path = app.shown_tags().tag(sound).map(|e| e.name.clone()).unwrap_or_default();
            ui.text(format!("  {:<14} {length:>8}  {path}  {source}", piece.name));
            ui.same_line();
            if ui.button(format!("Swap…##music-swap-{i}-{p}"))
                && let Some(file) = rfd::FileDialog::new()
                    .set_title("Swap this piece for a WAV or FLAC file")
                    .add_filter("Audio", &["wav", "flac"])
                    .pick_file()
            {
                let fade = if music::is_loop_piece(p) { 50.0 } else { 0.0 };
                match app.lsnd_swap(id, i, p, &file, 0.0, None, fade, true) {
                    Ok(_) => st.problem = None,
                    Err(e) => st.problem = Some(e),
                }
                st.stale();
            }
            if let Some(sw) = swap {
                ui.same_line();
                if ui.button(format!("Unswap##music-unswap-{i}-{p}")) {
                    app.lsnd_unswap(id, i, p);
                    st.stale();
                }
                let whole = sw.wave.duration_ms() as f32;
                let tempo = sw.tempo.map_or_else(
                    || "no beat found".to_owned(),
                    |t| format!("{:.1} BPM ({:.0}% sure)", t.bpm, t.confidence * 100.0),
                );
                ui.text_disabled(format!("    {}  {tempo}", sw.file.display()));
                let mut start = sw.start_ms as f32;
                let mut end = sw.end_ms.map_or(whole, |e| e as f32);
                let mut fade = sw.crossfade_ms as f32;
                let mut snap = sw.snap;
                let mut edit = false;
                edit |= ui.slider_f32(format!("Start (ms)##music-start-{i}-{p}"), &mut start, 0.0, whole);
                edit |= ui.slider_f32(format!("End (ms)##music-end-{i}-{p}"), &mut end, 0.0, whole);
                if music::is_loop_piece(p) {
                    edit |= ui.slider_f32(format!("Crossfade (ms)##music-fade-{i}-{p}"), &mut fade, 0.0, 2000.0);
                }
                edit |= crate::ui::controls::toggle(ui, "Snap to beat", &format!("music-snap-{i}-{p}"), &mut snap);
                if edit && end > start {
                    let end = (end < whole).then_some(f64::from(end));
                    match app.lsnd_swap(id, i, p, &sw.file, f64::from(start), end, f64::from(fade), snap) {
                        Ok(_) => st.problem = None,
                        Err(e) => st.problem = Some(e),
                    }
                    st.stale();
                }
            }
        }
        ui.separator();
    }
    if changed {
        st.stale();
    }
}
