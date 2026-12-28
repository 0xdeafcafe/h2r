//! The music editor, the document of an `lsnd` tag
//! (docs/apps/studio/rich-editors.md, "Music: looping sounds"): it draws
//! the looping sound of its tab's own address, in the shown map.
//!
//! The timeline is the page: one lane per track, every sound the engine
//! would start under the plan as a bar (an overlay thinner, a fade's tail
//! lighter, a piece that is not decoded grey), a ruler and the playhead.
//! The plan is edited on it: drag the stop marker to move when the loop
//! stops, switch the alternate on in the strip and drag its marker to
//! move when the alternate sequence is asked for. Each lane has its
//! **Mute** and **Solo** icons. Click a bar, or pick a track and a piece
//! under the timeline, and one card shows that piece: its sound, length
//! and source, **Swap** for a WAV or FLAC file, and for a swapped piece
//! the part kept (one range bar), **Snap to beat**, and for a loop piece
//! the crossfade over its seam. **Play** mixes the plan as the engine
//! sequences it and plays it; **Save** writes the remix as package
//! patches. Everything goes through `App::lsnd_*` ([`crate::app::music`]),
//! which `lsnd.*` shares.
use dear_imgui_rs::Ui;
use map::TagId;
use sound_edit::Looping;

use crate::app::music::{self, PIECES, Plan, Sequenced, Span};
use crate::app::mixes::MixAction;
use crate::app::{Action, App};
use crate::{theme::{self, icon}, ui::kit::number::ValueBar};
use crate::ui::kit::tools::Mark;
use crate::ui::kit::tools::ToolItem;
use crate::ui::kit::{bar::{action_group, action_group_spaced}, tips, tokens::space};

/// The map shown and the tag.
type Key = (Option<String>, TagId);

/// The rate the window times pieces at (a play mixes at the output's).
const READ_RATE: u32 = 48_000;
/// What each of `music::PIECES` is played for.
const PIECE_DOES: [&str; 7] = [
    "Plays once as the music starts",
    "Plays over and over until the music is told to stop",
    "Plays once as the music stops",
    "Plays once as the music turns to its other loop",
    "The other loop, which a script can turn the music to",
    "Plays once as the music turns back to its first loop",
    "Plays once as the music stops from its other loop",
];
/// The ruler's height, pixels.
const RULER_H: f32 = 16.0;
/// How near the pointer must be to a marker to take it, pixels.
const GRAB_R: f32 = 8.0;
/// A plan marker moves in steps of this many milliseconds.
const STEP_MS: f64 = 50.0;
/// The shortest the loop may run before it stops, ms.
const MIN_STOP_MS: f64 = 1000.0;
/// The timeline runs this far past its last sound or marker, so a marker
/// can be dragged later than it is.
const HEADROOM: f64 = 1.1;
/// Frames between reads of the tag (its fields may be edited elsewhere).
const REREAD_FRAMES: u32 = 30;

/// What a press on the timeline took hold of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Grab {
    Stop,
    Alternate,
    /// Neither marker: the press picked a bar, or nothing.
    Idle,
}

/// The window's own state.
#[derive(Default)]
pub struct MusicUi {
    read: Option<(Key, Result<Sequenced, String>)>,
    frames: u32,
    /// The loop being heard (the mix starts at the output's position 0).
    heard: Option<Key>,
    problem: Option<String>,
    note: Option<String>,
    /// The marker held while the pointer is down on the timeline.
    grab: Option<Grab>,
    /// The timeline's length while a marker is held (it must not rescale
    /// under the pointer), ms.
    scale: f64,
    /// The track and piece the card shows.
    pick: Option<(usize, usize)>,
}

impl MusicUi {
    fn stale(&mut self) {
        self.read = None;
    }
}

/// Where `ms` falls on a timeline `width` wide from `x0` that runs
/// `length` ms.
fn x_at(x0: f32, width: f32, length: f64, ms: f64) -> f32 {
    x0 + (ms / length.max(1.0)) as f32 * width
}

/// The time at pointer `x` on that timeline.
fn ms_at(x0: f32, width: f32, length: f64, x: f32) -> f64 {
    f64::from((x - x0) / width.max(1.0)) * length
}

/// The marker a press at `x` takes: the nearer one within [`GRAB_R`].
fn grab_at(x: f32, stop_x: f32, alternate_x: Option<f32>) -> Grab {
    let near_stop = (x - stop_x).abs();
    match alternate_x.map(|a| (x - a).abs()) {
        Some(near_alt) if near_alt <= GRAB_R && near_alt < near_stop => Grab::Alternate,
        _ if near_stop <= GRAB_R => Grab::Stop,
        _ => Grab::Idle,
    }
}

/// `plan` with the marker `grab` dragged to `ms`: in steps, the stop
/// between [`MIN_STOP_MS`] and the plan limit, the alternate between 0
/// and the stop (which pulls it in when the stop passes it).
fn dragged(plan: Plan, grab: Grab, ms: f64) -> Plan {
    let step = |ms: f64| (ms / STEP_MS).round() * STEP_MS;
    let mut out = plan;
    match grab {
        Grab::Stop => {
            out.stop_at_ms = step(ms).clamp(MIN_STOP_MS, music::MAX_PLAN_MS);
            if let Some(a) = out.alternate_at_ms {
                out.alternate_at_ms = Some(a.min(out.stop_at_ms));
            }
        }
        Grab::Alternate => {
            if out.alternate_at_ms.is_some() {
                out.alternate_at_ms = Some(step(ms).clamp(0.0, out.stop_at_ms));
            }
        }
        Grab::Idle => {}
    }
    out
}

/// The timeline's length: its last sound or marker, with headroom.
fn timeline_length(spans: &[Span], plan: &Plan) -> f64 {
    let end = spans.iter().map(Span::end_ms).fold(plan.stop_at_ms, f64::max);
    (end * HEADROOM).max(1.0)
}

/// The gap between ruler ticks: the first of a few round steps that
/// leaves at most about a dozen ticks.
fn tick_step(length_ms: f64) -> f64 {
    const STEPS: [f64; 8] = [1000.0, 2000.0, 5000.0, 10_000.0, 15_000.0, 30_000.0, 60_000.0, 120_000.0];
    STEPS.into_iter().find(|s| length_ms / s <= 12.0).unwrap_or(300_000.0)
}

/// A ruler time: minutes and seconds.
fn clock(ms: f64) -> String {
    let s = (ms / 1000.0).round() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// The bar a sound is drawn as on a lane: the box of `span` on a
/// timeline whose lanes start `lanes_y` down and are `lane_h` high.
fn span_rect(span: &Span, x0: f32, width: f32, length: f64, lanes_y: f32, lane_h: f32) -> ([f32; 2], [f32; 2]) {
    let lane = lanes_y + span.track as f32 * lane_h;
    let (top, bottom) = if span.overlay { (lane + lane_h - 14.0, lane + lane_h - 5.0) } else { (lane + 4.0, lane + lane_h - 4.0) };
    let a = x_at(x0, width, length, span.start_ms);
    let b = x_at(x0, width, length, span.end_ms()).max(a + 2.0);
    ([a, top], [b, bottom])
}

/// The last span (the one drawn on top) whose bar holds `p`.
fn span_at(spans: &[Span], p: [f32; 2], x0: f32, width: f32, length: f64, lanes_y: f32, lane_h: f32) -> Option<&Span> {
    spans.iter().rev().find(|sp| {
        let (a, b) = span_rect(sp, x0, width, length, lanes_y, lane_h);
        p[0] >= a[0] && p[0] <= b[0] && p[1] >= a[1] && p[1] <= b[1]
    })
}

/// The Wave tab of looping sound `key`: the tag of the tab's own address
/// in the shown map, never the selection or the front tab. A looping
/// sound's tracks are read through the shown map's tags, so with no map
/// that holds it the tab says which to open.
pub fn window(ui: &Ui, app: &mut App, st: &mut MusicUi, key: &tags::repo::TagKey) {
    let shown = super::sound::shown_id(app, key);
    super::frame::pane(ui.window("Music###music"), dear_imgui_rs::WindowFlags::empty()).build(|| {
        crate::ui::kit::words::body(ui, format!("{} {}", icon::SOUND, key.path));
        let Some(id) = shown else {
            crate::ui::states::failed(
                ui,
                "The looping sound is not in the shown map",
                "Its tracks are read from a map that holds it: open that map (its Links list the maps)",
            );
            return;
        };
        body(ui, app, st, id, (app.shown_map_name().map(str::to_owned), id));
    });
}

/// The pieces of `track` that have a sound or a swap, in the engine's order.
fn present(track: &music::Track, remix: &music::Remix) -> Vec<usize> {
    (0..PIECES.len())
        .filter(|&p| track.pieces[p] != TagId::NULL || remix.swaps.contains_key(&(track.index, p)))
        .collect()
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
            if tips::told(ui, crate::ui::kit::button::action(ui, "Try again", "music-read"), "Reads the looping sound from the map again") {
                st.stale();
            }
            return;
        }
        None => return,
    };
    let remix = app.lsnd_remix(id).cloned().unwrap_or_default();
    let mut plan: Plan = remix.plan;
    let mut changed = false;
    let state = app.sound_state();
    let playing = st.heard.as_ref() == Some(&key) && state.playing;

    // The strip: play or stop, save, the alternate.
    let alternate = plan.alternate_at_ms.is_some();
    let play = if playing {
        ToolItem::new(Mark::Font(icon::STOP), "music-stop", "Stop")
    } else {
        ToolItem::new(Mark::Font(icon::PLAY), "music-play", "Play the plan as the engine sequences it")
    };
    let save = ToolItem::new(Mark::Font(icon::SAVE), "music-save", "Save the remix to the package");
    let alt = ToolItem::new(Mark::Font(icon::SKIP_FORWARD), "music-alt", "Ask for the alternate sequence").on(alternate);
    action_group_spaced(ui, space::word(), |row| {
        let toolbar_width = 3.0 * crate::ui::kit::tokens::density::control_h() + 2.0 * crate::ui::kit::bar::strip_rule_width();
        let picked = row.item(toolbar_width, |ui| {
            crate::ui::kit::tools::icon_toolbar(ui, &[[play].as_slice(), [save].as_slice(), [alt].as_slice()])
        });
        match picked {
            Some((0, _)) if playing => {
                app.sound_stop();
            }
            Some((0, _)) => match app.lsnd_mix(id, None, Some(0.0)) {
                Ok(_) => {
                    st.heard = Some(key.clone());
                    st.problem = None;
                }
                Err(e) => st.problem = Some(e),
            },
            Some((1, _)) => match app.lsnd_save(id, None) {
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
            },
            Some((2, _)) => {
                plan.alternate_at_ms = (!alternate).then(|| plan.stop_at_ms / 2.0);
                changed = true;
            }
            _ => {}
        }
        if alternate {
            let text = "Alternate";
            let width = crate::ui::kit::tools::mark_badge_width(ui, text);
            row.item(width, |ui| crate::ui::kit::tools::mark_badge(ui, Mark::Font(icon::SKIP_FORWARD), text, theme::WARN));
        }
        if s.sources.values().any(Result::is_err) {
            let text = "Not decoded";
            let width = crate::ui::kit::tools::mark_badge_width(ui, text);
            row.item(width, |ui| crate::ui::kit::tools::mark_badge(ui, Mark::Font(icon::SOUND), text, theme::DIM));
        }
    });
    if let Some(n) = &st.note {
        crate::ui::kit::words::muted(ui, n);
    }
    if let Some(p) = &st.problem {
        crate::ui::states::failed(ui, "The music was not changed", p);
    }

    // The timeline: the lanes' icons on the left, the ruler, bars and the
    // plan's markers on the canvas.
    let h = crate::ui::kit::tokens::density::control_h();
    let lane_h = h + 4.0;
    let lanes = s.looping.tracks.len().max(1);
    let gutter = 3.0 * h + 12.0;
    ui.spacing();
    let [x0, y0] = ui.cursor_screen_pos();
    let width = (ui.content_region_avail()[0] - gutter).max(64.0);
    let cx = x0 + gutter;
    let lanes_y = y0 + RULER_H;
    let height = RULER_H + lane_h * lanes as f32;
    let tracks = s.looping.tracks.len();
    for t in &s.looping.tracks {
        let i = t.index;
        ui.set_cursor_screen_pos([x0, lanes_y + i as f32 * lane_h + 2.0]);
        let tip = tips::Tip::new("Track", "Selects this track");
        let hit = crate::ui::kit::touch::touch(ui, &format!("###music-track-{i}"), [h, h], &tip);
        let (clicked, hovered) = (hit.clicked, hit.hovered);
        let at = ui.item_rect_min();
        let on = st.pick.is_some_and(|(track, _)| track == i);
        {
            let dl = theme::paint();
            let text = i.to_string();
            let tw = crate::ui::kit::words::caption_width(ui, &text);
            let colour = if on || hovered { theme::TEXT } else { theme::DIM };
            crate::ui::kit::words::caption_text(
                ui,
                &dl,
                [(at[0] + (h - tw) * 0.5).round(), (at[1] + (h - theme::CAPTION_SIZE) * 0.5).round()],
                theme::ink(colour),
                &text,
            );
        }
        let name: String = t.name.chars().take(24).collect();
        tips::says(ui, format!(
            "Track {i} {name}: gain {:+.1} dB, fade in {:.2} s, out {:.2} s, crossfade {:.2} s",
            t.gain_db, t.fade_in, t.fade_out, t.crossfade
        ));
        if clicked {
            st.pick = Some((i, usize::MAX));
        }
        let mut mute = remix.mute.get(i).copied().unwrap_or(false);
        let mut solo = remix.solo.get(i).copied().unwrap_or(false);
        // The gutter's hit targets stay aligned to their timeline lane, even when clipped.
        ui.same_line_with_spacing(0.0, 2.0);
        if crate::ui::kit::tools::icon_toggle(ui, Mark::Font(icon::SOUND), &format!("music-mute-{i}"), &format!("Mute track {i}"), &mut mute) {
            let r = app.lsnd_remix_mut(id);
            r.mute.resize(tracks, false);
            r.mute[i] = mute;
        }
        ui.same_line_with_spacing(0.0, 2.0);
        if crate::ui::kit::tools::icon_toggle(ui, Mark::Font(icon::EYE), &format!("music-solo-{i}"), &format!("Solo track {i}"), &mut solo) {
            let r = app.lsnd_remix_mut(id);
            r.solo.resize(tracks, false);
            r.solo[i] = solo;
        }
    }
    ui.set_cursor_screen_pos([cx, y0]);
    let tip = tips::Tip::new("Timeline", "Click a piece to pick it, or drag a mark to change when the music turns");
    let hit = crate::ui::kit::touch::touch(ui, "##music-timeline", [width, height], &tip);
    let (hovered, held) = (hit.hovered, hit.held);
    let mouse = ui.io().mouse_pos();
    if !held {
        st.grab = None;
    }
    if held && st.grab.is_none() {
        let natural = timeline_length(&s.spans, &plan);
        st.scale = natural;
        let stop_x = x_at(cx, width, natural, plan.stop_at_ms);
        let alt_x = plan.alternate_at_ms.map(|a| x_at(cx, width, natural, a));
        let grab = grab_at(mouse[0], stop_x, alt_x);
        if grab == Grab::Idle
            && let Some(sp) = span_at(&s.spans, mouse, cx, width, natural, lanes_y, lane_h)
        {
            st.pick = Some((sp.track, sp.piece));
        }
        st.grab = Some(grab);
    }
    let holding = held && st.grab.is_some_and(|g| g != Grab::Idle);
    if holding && let Some(grab) = st.grab {
        let next = dragged(plan, grab, ms_at(cx, width, st.scale, mouse[0]));
        if next != plan {
            plan = next;
            changed = true;
        }
    }
    let length = if holding { st.scale } else { timeline_length(&s.spans, &plan) };
    let stop_x = x_at(cx, width, length, plan.stop_at_ms);
    let alt_x = plan.alternate_at_ms.map(|a| x_at(cx, width, length, a));
    let near = if holding { st.grab } else { hovered.then(|| grab_at(mouse[0], stop_x, alt_x)) };
    let live = near.filter(|g| *g != Grab::Idle);
    if let Some(g) = live {
        ui.set_mouse_cursor(Some(dear_imgui_rs::MouseCursor::ResizeEW));
        let (name, ms) = match g {
            Grab::Alternate => ("Alternate asked for", plan.alternate_at_ms.unwrap_or(0.0)),
            _ => ("Loop stops", plan.stop_at_ms),
        };
        ui.tooltip_text(format!("{name} at {:.2} s", ms / 1000.0));
    }
    let (a, b) = ([cx, y0], [cx + width, y0 + height]);
    let dl = theme::paint();
    {
        let _clip = dl.clip(a, b);
        dl.add_rect(a, b, theme::ink(theme::BG)).rounding(theme::CONTAINER_R).filled(true).build();
        let step = tick_step(length);
        let mut t = 0.0;
        while t <= length {
            let x = x_at(cx, width, length, t);
            dl.add_line([x, lanes_y - 4.0], [x, lanes_y], theme::ink(theme::RULE_STRONG)).build();
            crate::ui::kit::words::caption_text(ui, &dl, [x + 3.0, y0 + 1.0], theme::ink(theme::DIM), &clock(t));
            t += step;
        }
        dl.add_line([cx, lanes_y], [b[0], lanes_y], theme::ink(theme::RULE)).build();
        for lane in 1..lanes {
            let y = lanes_y + lane as f32 * lane_h;
            dl.add_line([cx, y], [b[0], y], theme::ink(theme::RULE)).build();
        }
        for sp in &s.spans {
            let (top_left, bottom_right) = span_rect(sp, cx, width, length, lanes_y, lane_h);
            let silent = matches!(s.sources.get(&(sp.track, sp.piece)), Some(Err(_)));
            let alt_piece = matches!(PIECES[sp.piece].name, "alt_trans_in" | "alt_loop" | "alt_trans_out" | "alt_out");
            let colour = theme::ink(if silent {
                theme::RAISED
            } else if alt_piece {
                theme::WARN
            } else {
                theme::ACCENT
            });
            // The fade's tail is lighter.
            let solid_end = sp.fade.map_or(bottom_right[0], |(at, _)| x_at(cx, width, length, at).clamp(top_left[0], bottom_right[0]));
            dl.add_rect(top_left, [solid_end, bottom_right[1]], colour).rounding(theme::CONTROL_R).filled(true).build();
            if solid_end < bottom_right[0] {
                let light = theme::faded(colour, 0.4);
                dl.add_rect([solid_end, top_left[1]], bottom_right, light).rounding(theme::CONTROL_R).filled(true).build();
            }
            if st.pick == Some((sp.track, sp.piece)) {
                dl.add_rect(top_left, bottom_right, theme::ink(theme::TEXT)).rounding(theme::CONTROL_R).thickness(2.0).build();
            } else {
                dl.add_rect(top_left, bottom_right, theme::ink(theme::RULE)).rounding(theme::CONTROL_R).build();
            }
        }
        for (x, colour, mine) in [(Some(stop_x), theme::TEXT, Grab::Stop), (alt_x, theme::WARN, Grab::Alternate)] {
            let Some(x) = x else { continue };
            let colour = theme::ink(colour);
            dl.add_line([x, y0], [x, y0 + height], colour).build();
            let r = if live == Some(mine) { 5.5 } else { 4.0 };
            dl.add_circle([x, y0 + RULER_H * 0.5], r, colour).filled(true).build();
        }
        if playing {
            let at = x_at(cx, width, length, state.position_ms as f64);
            dl.add_rect([at, y0], [at + 1.0, y0 + height], theme::ink(theme::TEXT)).filled(true).build();
        }
    }
    crate::ui::kit::focus::nav_ring(ui);

    if changed {
        app.lsnd_remix_mut(id).plan = plan;
    }
    ui.spacing();
    card(ui, app, st, id, &s, &remix);
    if changed {
        st.stale();
    }
}

/// The picked piece: its sound, **Swap**, and for a swapped piece the part
/// kept, the beat snap and the loop's crossfade.
fn card(ui: &Ui, app: &mut App, st: &mut MusicUi, id: TagId, s: &Sequenced, remix: &music::Remix) {
    let all = &s.looping.tracks;
    let Some(first) = all.first() else {
        crate::ui::states::empty(ui, "This looping sound has no tracks");
        return;
    };
    let (mut ti, want) = st.pick.unwrap_or((first.index, usize::MAX));
    if all.len() > 1 {
        let names: Vec<String> = all.iter().map(|t| format!("Track {}", t.index)).collect();
        let shown: Vec<&str> = names.iter().map(String::as_str).collect();
        let at = all.iter().position(|t| t.index == ti).unwrap_or(0);
        if let Some(n) = crate::ui::kit::tabs::segmented_tips(ui, &shown, &["Shows this track's pieces. The game plays a level's tracks together"], "music-track-pick", at) {
            ti = all[n].index;
        }
    }
    let track = all.iter().find(|t| t.index == ti).unwrap_or(first);
    let i = track.index;
    let have = present(track, remix);
    if have.is_empty() {
        crate::ui::states::empty(ui, "This track has no sounds");
        return;
    }
    let mut p = if have.contains(&want) { want } else { have[0] };
    let names: Vec<&str> = have.iter().map(|&q| PIECES[q].name).collect();
    let at = have.iter().position(|&q| q == p).unwrap_or(0);
    let does: Vec<&str> = have.iter().map(|&q| PIECE_DOES[q]).collect();
    if let Some(n) = crate::ui::kit::tabs::segmented_tips(ui, &names, &does, &format!("music-piece-{i}"), at) {
        p = have[n];
    }
    st.pick = Some((i, p));

    let swap = remix.swaps.get(&(i, p)).cloned();
    let length = s.timings[i].lengths[p].map_or_else(|| "?".to_owned(), |l| format!("{:.2} s", l / 1000.0));
    let source = match s.sources.get(&(i, p)) {
        Some(Ok(src)) => (*src).to_owned(),
        Some(Err(why)) => format!("not decoded, silent: {why}"),
        None => String::new(),
    };
    let path = app.shown_tags().tag(track.pieces[p]).map(|e| e.name.clone()).unwrap_or_default();
    crate::ui::kit::tools::last_op_head(ui, Mark::Font(icon::SOUND), PIECES[p].name, None);
    crate::ui::kit::words::readout(ui, &format!("{path}  {length}  {source}"), None);

    let swap_item = ToolItem::new(Mark::Font(icon::FOLDER_OPEN), format!("music-swap-{i}-{p}"), "Swap for a WAV or FLAC file");
    // The three that go together, one after the other, or the way out of the
    // alternate by itself.
    let into = if p == 5 { Looping::way_out(i) } else { Looping::track(i, p >= 3) };
    let tracks = ToolItem::new(Mark::Font(icon::SOUND), format!("music-tracks-{i}-{p}"), "Edit its start, loop and end on the Sound screen");
    let mut verbs = vec![swap_item, tracks];
    if swap.is_some() {
        verbs.push(ToolItem::new(Mark::Font(icon::UNDO), format!("music-unswap-{i}-{p}"), "Put the original sound back"));
    }
    match crate::ui::kit::tools::icon_toolbar(ui, &[verbs.as_slice()]) {
        Some((_, 0)) => {
            if let Some(file) = crate::ui::file_dialog::FileDialog::new()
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
        }
        Some((_, 1)) => app.dispatch(Action::Mix(MixAction::Loop { tag: id, into, take: 0 })),
        Some((_, _)) => {
            app.lsnd_unswap(id, i, p);
            st.stale();
        }
        None => {}
    }
    let Some(mut sw) = swap else {
        return;
    };
    let whole = sw.wave.duration_ms() as f32;
    let tempo = sw.tempo.map_or_else(
        || "no beat found".to_owned(),
        |t| format!("{:.1} BPM ({:.0}% sure)", t.bpm, t.confidence * 100.0),
    );
    let file = sw.file.file_name().map_or_else(|| sw.file.display().to_string(), |n| n.to_string_lossy().into_owned());
    crate::ui::kit::words::readout(ui, &format!("{file}  {tempo}"), None);
    let mut start = sw.start_ms as f32;
    let mut end = sw.end_ms.map_or(whole, |e| e as f32).min(whole);
    let mut fade = sw.crossfade_ms as f32;
    let mut snap = sw.snap;
    let edit = action_group(ui, |row| {
        let mut edit = row.item(260.0, |ui| tips::told(ui, crate::ui::kit::adjust::range_bar(ui, &format!("music-range-{i}-{p}"), &mut start, &mut end, [0.0, whole], 260.0), "Range: the part of your file that plays. Drag either end, in milliseconds"));
        if music::is_loop_piece(p) {
            let bar = ValueBar { label: "Crossfade", lo: 0.0, hi: 2000.0, decimals: 0, unit: "ms" };
            edit |= row.item(160.0, |ui| tips::told(ui, crate::ui::kit::number::value_bar(ui, &format!("music-fade-{i}-{p}"), &mut fade, 160.0, bar), "How long the end of the loop fades into its start"));
        }
        edit |= row.item(crate::ui::kit::tokens::density::control_h(), |ui| crate::ui::kit::tools::icon_toggle(ui, Mark::Font(icon::CROSSHAIR), &format!("music-snap-{i}-{p}"), "Snap the ends to the beat", &mut snap));
        edit
    });
    if edit && end > start {
        sw.start_ms = f64::from(start);
        sw.end_ms = (end < whole).then_some(f64::from(end));
        sw.crossfade_ms = f64::from(fade);
        sw.snap = snap;
        match app.lsnd_keep_swap(id, i, p, sw) {
            Ok(_) => st.problem = None,
            Err(e) => st.problem = Some(e),
        }
        st.stale();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(track: usize, piece: usize, start_ms: f64, length_ms: f64, overlay: bool) -> Span {
        Span { track, piece, start_ms, length_ms, overlay, fade: None }
    }

    #[test]
    fn time_and_position_round_trip() {
        let x = x_at(100.0, 400.0, 20_000.0, 5_000.0);
        assert_eq!(x, 200.0);
        assert_eq!(ms_at(100.0, 400.0, 20_000.0, x), 5_000.0);
    }

    #[test]
    fn a_press_takes_the_nearer_marker_within_reach() {
        assert_eq!(grab_at(100.0, 104.0, None), Grab::Stop);
        assert_eq!(grab_at(100.0, 140.0, None), Grab::Idle);
        assert_eq!(grab_at(100.0, 104.0, Some(98.0)), Grab::Alternate);
        assert_eq!(grab_at(100.0, 98.0, Some(104.0)), Grab::Stop);
        assert_eq!(grab_at(60.0, 104.0, Some(140.0)), Grab::Idle);
    }

    #[test]
    fn dragging_the_stop_keeps_it_in_range_and_pulls_the_alternate_in() {
        let plan = Plan { alternate_at_ms: Some(20_000.0), stop_at_ms: 30_000.0 };
        let left = dragged(plan, Grab::Stop, 10_020.0);
        assert_eq!(left.stop_at_ms, 10_000.0);
        assert_eq!(left.alternate_at_ms, Some(10_000.0));
        assert_eq!(dragged(plan, Grab::Stop, -5.0).stop_at_ms, MIN_STOP_MS);
        assert_eq!(dragged(plan, Grab::Stop, 1.0e9).stop_at_ms, music::MAX_PLAN_MS);
    }

    #[test]
    fn dragging_the_alternate_stays_before_the_stop_and_needs_one() {
        let plan = Plan { alternate_at_ms: Some(5_000.0), stop_at_ms: 30_000.0 };
        assert_eq!(dragged(plan, Grab::Alternate, 99_000.0).alternate_at_ms, Some(30_000.0));
        assert_eq!(dragged(plan, Grab::Alternate, -1.0).alternate_at_ms, Some(0.0));
        let none = Plan { alternate_at_ms: None, stop_at_ms: 30_000.0 };
        assert_eq!(dragged(none, Grab::Alternate, 4_000.0), none);
        assert_eq!(dragged(plan, Grab::Idle, 4_000.0), plan);
    }

    #[test]
    fn the_timeline_runs_past_its_last_sound_and_marker() {
        let plan = Plan { alternate_at_ms: None, stop_at_ms: 10_000.0 };
        let spans = [span(0, 1, 0.0, 40_000.0, false)];
        assert!((timeline_length(&spans, &plan) - 44_000.0).abs() < 1e-6);
        assert!((timeline_length(&[], &plan) - 11_000.0).abs() < 1e-6);
    }

    #[test]
    fn ruler_ticks_are_round_and_few() {
        assert_eq!(tick_step(8_000.0), 1000.0);
        assert_eq!(tick_step(44_000.0), 5000.0);
        assert_eq!(tick_step(200_000.0), 30_000.0);
        assert_eq!(clock(65_000.0), "1:05");
        assert_eq!(clock(0.0), "0:00");
    }

    #[test]
    fn a_click_finds_the_bar_on_top() {
        let spans = [span(0, 1, 0.0, 10_000.0, false), span(0, 0, 2_000.0, 2_000.0, true), span(1, 1, 0.0, 10_000.0, false)];
        // 100 pt per 10 s from x = 0; lanes start at 16, 30 high.
        let at = |p: [f32; 2]| span_at(&spans, p, 0.0, 100.0, 10_000.0, 16.0, 30.0).map(|s| (s.track, s.piece));
        assert_eq!(at([50.0, 30.0]), Some((0, 1)));
        // The overlay is lower in its lane and drawn over the sound.
        assert_eq!(at([25.0, 16.0 + 30.0 - 8.0]), Some((0, 0)));
        assert_eq!(at([50.0, 16.0 + 30.0 + 10.0]), Some((1, 1)));
        assert_eq!(at([50.0, 5.0]), None);
    }
}
