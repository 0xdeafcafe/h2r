//! The sound editor, the document of a `snd!` tag
//! (docs/apps/studio/studio-redesign.md, "The sound editor"): the tag
//! page's **Wave** tab, drawing the sound of the tab's own address, read
//! on a worker (`App::sound_read`; a spinner line and the shape of what
//! comes while it reads), or with no map that holds it read from the
//! source map that does ([`held`]). The sound's facts, a table of its
//! permutations with the levels `sound.measure` gives each ([`permutations`]),
//! the picked one's waveform, **Play** and
//! **Stop**, and a click on the waveform to play from there.
//! Decoding and playing are the app's ([`crate::app::audition`]); the
//! agent API's `sound.read` and `sound.play` use the same calls.
//!
//! A sound with a voiced take has **Wave** and **Lips** at its top: Lips is
//! the words and the mouth that says them, a screen of its own
//! (`super::screens::lips`, docs/apps/studio/lips.md).
//!
//! Under all that, for speech alone ([`is_dialogue`]), **Make a new line**
//! starts one beside this sound, on the Voice screen
//! (`super::screens::voice`).
//!
//! Up front, the header's facts: class, flags by name, and the playback
//! row's gain, gain spread, pitch bounds and distances. A drag on the
//! waveform selects a part; **Loop** repeats the selection (or the whole
//! permutation) until **Stop** (`App::sound_play_region`, `sound.play`'s
//! `loop`). **Edit on tracks** opens the permutation on the Sound screen
//! (`super::screens::sound`). **Replace…** puts a WAV or FLAC file in its place
//! as a package patch (`App::sound_replace`, `sound.replace`), **Play
//! replacement** hears it here, and **Preview in game** plays the sound on
//! the paired game (`Action::PreviewInGame`, `game.preview` with
//! `what: "sound"`), which hears a replacement once its package is built.
//!
//! The browser's Tag screen draws the same page (`super::screens::tag`), of a
//! sound the open map holds.
//!
//! The window is one scrolling body. The waveform has a height of its own;
//! it never takes the leftover height.
use std::sync::Arc;

use dear_imgui_rs::{MouseButton, Ui};
use map::TagId;

#[cfg(feature = "native")]
use crate::app::audition::HeldRead;
use crate::app::audition::{Clip, SoundError, SoundInfo, SoundRead, SoundRow};
use crate::app::mixes::MixAction;
#[cfg(feature = "native")]
use crate::app::tag_doc::Access;
use crate::app::{Action, App};
#[cfg(feature = "native")]
use crate::app::Doc;
use crate::ui::kit::tips;
#[cfg(feature = "native")]
use tags::repo::TagKey;
use crate::theme::{self, icon};
use super::controls;

/// The map shown and the tag.
type Key = (Option<String>, TagId);

/// The waveform's height, pixels.
const WAVE_HEIGHT: f32 = 96.0;

/// The window's own state: the permutation picked, and what was decoded for
/// it, so a frame does not decode again (and a refusal is not asked for
/// again each frame).
#[derive(Default)]
pub struct SoundUi {
    info: Option<(Key, Result<SoundInfo, SoundError>)>,
    /// Each permutation's levels, measured once per sound.
    rows: Option<(Key, Result<Vec<SoundRow>, SoundError>)>,
    /// Pitch range and permutation picked.
    pick: (usize, usize),
    clip: Option<((Key, (usize, usize)), Result<Arc<Clip>, SoundError>)>,
    peaks: Option<((Key, (usize, usize), usize), Vec<[i16; 2]>)>,
    problem: Option<String>,
    /// The part of the permutation selected on the waveform, ms, and the
    /// press a drag started from (ms, pointer x).
    selection: Option<(u64, u64)>,
    anchor: Option<(u64, f32)>,
    /// **Loop**: play repeats the selection, or the whole permutation.
    looping: bool,
    /// What the last replace wrote.
    note: Option<String>,
    /// A held sound's waveforms (the tag, the width they were made for,
    /// one per permutation), and the permutation it plays.
    held_peaks: Option<(String, usize, Vec<Vec<[i16; 2]>>)>,
    held_playing: Option<(String, usize)>,
}

impl SoundUi {
    /// Waveform selections, unfinished pointer gestures and replacement
    /// receipts all belong to the previous take.
    fn select_take(&mut self, pick: (usize, usize)) {
        self.pick = pick;
        self.clip = None;
        self.problem = None;
        self.note = None;
        self.selection = None;
        self.anchor = None;
    }
}

/// `m:ss.t` of `ms`.
fn clock(ms: u64) -> String {
    format!("{}:{:02}.{}", ms / 60_000, ms / 1000 % 60, ms / 100 % 10)
}

/// A permutation's cells in the **Permutations** table: its index (the
/// pitch range's too when the sound has several), length, loudness,
/// peak, the Clipped mark's words and the mouth curve's ticks, the
/// numbers `sound.measure` and `sound.mouth` give. A permutation whose
/// levels could not be measured says why in its Loudness cell.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RowCells {
    pub index: String,
    pub length: String,
    pub loudness: String,
    pub peak: String,
    /// The Peak cell's tooltip: how many samples touch full scale.
    pub peak_tip: Option<String>,
    /// The Clipped mark's tooltip, when the permutation clips: runs of
    /// [`audio::meter::CLIP_RUN`] or more samples at full scale.
    pub clipped: Option<String>,
    pub mouth: Option<String>,
}

/// [`RowCells`] of `row`; `ranges` when the sound has more than one
/// pitch range.
pub fn row_cells(row: &SoundRow, ranges: bool) -> RowCells {
    let index = if ranges { format!("{}.{}", row.range, row.permutation) } else { row.permutation.to_string() };
    let mouth = row.mouth_ticks.map(|t| format!("{t} ticks"));
    match &row.levels {
        Ok(l) => RowCells {
            index,
            length: format!("{:.2} s", l.duration_ms as f64 / 1000.0),
            loudness: format!("{:.1}", l.lufs),
            peak: format!("{:.1}", l.peak_dbfs),
            peak_tip: (l.clipped > 0).then(|| rail_words(l)),
            clipped: (l.clip_runs > 0).then(|| rail_words(l)),
            mouth,
        },
        Err(why) => RowCells {
            index,
            length: format!("{} bytes", row.encoded_bytes),
            loudness: why.clone(),
            mouth,
            ..RowCells::default()
        },
    }
}

/// How a permutation touches full scale: its runs of
/// [`audio::meter::CLIP_RUN`] or more samples (clipping), and its lone
/// samples at the rail (a codec's overshoot, which Xbox ADPCM clamps).
fn rail_words(l: &audio::meter::Levels) -> String {
    let run = audio::meter::CLIP_RUN;
    let samples = format!("{} sample{} at full scale", l.clipped, if l.clipped == 1 { "" } else { "s" });
    match l.clip_runs {
        0 => format!("{samples}, none {run} in a row: the codec's overshoot held at the rail, not clipping"),
        n => format!("{n} run{} of {run} or more samples at full scale ({samples})", if n == 1 { "" } else { "s" }),
    }
}

/// The header's flags (`snd!` `+0`) by name: Halo 1's bits 0 and 1, and
/// the three the engine reads (`tag_writers::sounds::convert::snd`).
/// Another bit is named by its number.
const FLAG_NAMES: [(u16, &str); 5] = [
    (0x0001, "Fit to ADPCM blocks"),
    (0x0002, "Split into permutations"),
    (0x0400, "Class min distance"),
    (0x0800, "Class max distance"),
    (0x1000, "No cone"),
];

/// `flags` in words, comma separated: "None" when no bit is set.
pub fn flag_words(flags: u16) -> String {
    let words: Vec<String> = (0..16)
        .map(|b| 1u16 << b)
        .filter(|bit| flags & bit != 0)
        .map(|bit| {
            FLAG_NAMES
                .iter()
                .find(|(b, _)| *b == bit)
                .map_or_else(|| format!("Bit {}", bit.trailing_zeros()), |(_, n)| (*n).to_owned())
        })
        .collect();
    if words.is_empty() { "None".to_owned() } else { words.join(", ") }
}

/// The compression `sound.read` names (`tags::sound::Compression`'s
/// names) as a reader says it.
pub fn compression_words(name: &str) -> String {
    match name {
        "XboxAdpcm" => "Xbox ADPCM".to_owned(),
        "ImaAdpcm" => "IMA ADPCM".to_owned(),
        "Wma" => "WMA".to_owned(),
        "NoneLittleEndian" => "PCM, little-endian".to_owned(),
        "NoneBigEndian" => "PCM, big-endian".to_owned(),
        other => other.strip_prefix("Unknown(").and_then(|n| n.strip_suffix(')')).map_or_else(|| other.to_owned(), |n| format!("Unknown ({n})")),
    }
}

/// The classes whose sounds are said lines (`tag_writers::sounds::H2_NAMES`):
/// unit_dialog, cortana_mission, cortana_cinematic, mission_dialog and
/// cinematic_dialog.
const DIALOGUE_CLASSES: [u8; 5] = [19, 45, 46, 47, 48];

/// Whether a sound is speech: a dialogue class, or a permutation with a
/// mouth curve (a character says it). Only speech has the **Lines** pane.
pub fn is_dialogue(info: &SoundInfo, rows: &[SoundRow]) -> bool {
    DIALOGUE_CLASSES.contains(&info.class) || rows.iter().any(|r| r.mouth_ticks.is_some())
}

/// Sound `key` in the shown map, when the shown map holds its data: the
/// tag the Tag data tab and its player read. `None` when no map is open, or
/// the shown one does not hold it (the Wave tab then reads it from the
/// source map that does, [`held`]).
#[cfg(feature = "native")]
pub fn shown_id(app: &App, key: &TagKey) -> Option<TagId> {
    let doc = app.shown_tags();
    let id = crate::app::tag_api::find_tag(doc, &::workspace::edits::key_text(key))?;
    doc.tag(id).filter(|t| !matches!(t.access, Access::None(_))).map(|t| t.id)
}

/// The Wave tab of sound `key`: the tag of the tab's own address, never
/// the selection or the front tab (a New line's map reads, another tab,
/// or a browse must not take it away). Something is always drawn: the
/// sound, its read in progress, or why it can't be read.
#[cfg(feature = "native")]
pub fn window(ui: &Ui, app: &mut App, st: &mut SoundUi, key: &TagKey) {
    let shown = shown_id(app, key);
    // The tab's content stands on the tag document's edge, as the head's
    // does; its own children draw with the usual padding (a token pushed
    // outside the window is closed outside it).
    let edge = crate::ui::tags::grid::EDGE;
    let pad = ui.push_style_var(dear_imgui_rs::StyleVar::WindowPadding([edge, edge]));
    super::frame::pane(ui.window("Sound###sound"), dear_imgui_rs::WindowFlags::empty())
        .build(|| {
            let _usual = ui.push_style_var(dear_imgui_rs::StyleVar::WindowPadding(theme::space().window_padding));
            let Some(id) = shown else {
                held(ui, app, st, key);
                return;
            };
            page(ui, app, st, id);
            // A new line beside this one is the Voice screen's
            // (docs/apps/studio/design/voice.md). Only speech asks for it: a
            // dialogue class or a voiced take.
            let speech = match (&st.info, &st.rows) {
                (Some((_, Ok(info))), Some((_, Ok(rows)))) => is_dialogue(info, rows),
                (Some((_, Ok(info))), _) => is_dialogue(info, &[]),
                _ => false,
            };
            if speech {
                new_line(ui, app, &key.path);
            }
        });
    drop(pad);
}

/// The page of sound `id` of the shown map, in the window it is drawn in.
pub(in crate::ui) fn page(ui: &Ui, app: &mut App, st: &mut SoundUi, id: TagId) {
    body(ui, app, st, id, (app.shown_map_name().map(str::to_owned), id));
}

/// The way to the Voice screen, with a line started beside sound `tag`.
#[cfg(feature = "native")]
fn new_line(ui: &Ui, app: &mut App, tag: &str) {
    theme::section_gap(ui);
    let off = crate::app::links::voice_of(tag).is_none().then_some("No voice here says this sound: make one on the Voice screen, with this sound's folder");
    if tips::told(ui, controls::action_off(ui, "Make a new line", "sound-new-line", off), "Goes to the Voice screen to make speech in this character's voice")
        && let Err(why) = app.new_line_beside(tag)
    {
        app.error(why.readable());
    }
}

/// While a read runs: the shape of what comes (a permutation row and an
/// empty waveform band) under a spinner line naming the map being read.
fn reading(ui: &Ui, map: &str, ms: u64) {
    super::states::loading_step(ui, &format!("Reading the sound from {map} ({:.1} s)", ms as f64 / 1000.0));
    theme::section_gap(ui);
    ui.text_disabled("[0.0]  …");
    theme::section_gap(ui);
    let width = ui.content_region_avail()[0].max(64.0);
    let origin = ui.cursor_screen_pos();
    ui.dummy([width, WAVE_HEIGHT]);
    draw_waveform(ui, origin, width, &[]);
}

/// A sound no shown map holds (no map is open, or the open one does not
/// use it), read from the source map that does: its format, then each
/// permutation's length, waveform and **Play** / **Stop**. Read only: its
/// edits (Replace, the mouth curve, New line) need the map that holds it
/// open, and the line under the format says so.
#[cfg(feature = "native")]
fn held(ui: &Ui, app: &mut App, st: &mut SoundUi, key: &TagKey) {
    let sound = match app.sound_held(key) {
        HeldRead::Reading { ms } => {
            reading(ui, "the source's maps", ms);
            return;
        }
        HeldRead::Failed(e) => {
            super::states::failed(ui, "The sound could not be read", e.to_string());
            if tips::told(ui, controls::action(ui, "Try again", "sound-held-again"), "Reads the sound again") {
                app.sound_held_again(key);
            }
            return;
        }
        HeldRead::Ready { sound, .. } => sound,
    };
    facts(ui, &sound.info, None);
    theme::section_gap(ui);
    controls::note(ui, &format!("Read from {}, read only: open that map to edit this sound", sound.map), None);
    theme::section_gap(ui);
    if sound.takes.is_empty() {
        ui.text_disabled("This sound has no permutations");
        return;
    }
    let state = app.sound_state();
    let width = ui.content_region_avail()[0].max(64.0);
    let bins = width as usize;
    let text = ::workspace::edits::key_text(key);
    if st.held_peaks.as_ref().is_none_or(|(k, b, _)| *k != text || *b != bins) {
        let peaks = sound
            .takes
            .iter()
            .map(|t| t.clip.as_ref().map(|c| c.peaks(bins)).unwrap_or_default())
            .collect();
        st.held_peaks = Some((text.clone(), bins, peaks));
    }
    for (i, take) in sound.takes.iter().enumerate() {
        let _id = ui.push_id(i as i32);
        let head = format!("[{}.{}]", take.range, take.permutation);
        match &take.clip {
            Ok(clip) => {
                let playing = state.playing && st.held_playing == Some((text.clone(), i));
                let (glyph, tip) = if playing { (icon::STOP, "Stop") } else { (icon::PLAY, "Play this permutation") };
                if theme::icon_button(ui, glyph, "held-play", tip, playing) {
                    if playing {
                        app.sound_stop();
                        st.held_playing = None;
                    } else {
                        match app.sound_play_clip(clip) {
                            Ok(_) => st.held_playing = Some((text.clone(), i)),
                            Err(e) => st.problem = Some(e.to_string()),
                        }
                    }
                }
                ui.same_line();
                ui.align_text_to_frame_padding();
                ui.text_disabled(format!(
                    "{head}  {}   {} Hz, {} channel{}",
                    clock(clip.duration_ms()),
                    clip.rate,
                    clip.channels,
                    if clip.channels == 1 { "" } else { "s" }
                ));
                let origin = ui.cursor_screen_pos();
                ui.dummy([width, WAVE_HEIGHT]);
                let peaks = st.held_peaks.as_ref().and_then(|(_, _, p)| p.get(i)).map_or(&[][..], Vec::as_slice);
                draw_waveform(ui, origin, width, peaks);
            }
            Err(why) => {
                ui.text_colored(theme::WARN, format!("{} {head}  {why}", icon::ALERT));
            }
        }
    }
    if let Some(p) = &st.problem {
        super::states::failed(ui, "The sound did not play", p);
    }
}

fn draw_waveform(ui: &Ui, origin: [f32; 2], width: f32, peaks: &[[i16; 2]]) {
    let dl = ui.get_window_draw_list();
    dl.add_rect(
        origin,
        [origin[0] + width, origin[1] + WAVE_HEIGHT],
        theme::BG,
    )
    .rounding(theme::CONTAINER_R)
    .filled(true)
    .build();
    let mid = origin[1] + WAVE_HEIGHT * 0.5;
    // The centre line under the bars, 1 pt, the rule colour.
    dl.add_line([origin[0], mid.round() + 0.5], [origin[0] + width, mid.round() + 0.5], theme::RULE).build();
    let column = width / peaks.len().max(1) as f32;
    for (i, [low, high]) in peaks.iter().enumerate() {
        let x = origin[0] + i as f32 * column;
        let top = mid - f32::from(*high) / 32768.0 * WAVE_HEIGHT * 0.5;
        let bottom = mid - f32::from(*low) / 32768.0 * WAVE_HEIGHT * 0.5;
        // A silent column draws nothing: the rule line shows through.
        if bottom - top < 2.0 {
            continue;
        }
        dl.add_rect([x, top], [x + column, bottom], theme::DIM)
            .filled(true)
            .build();
    }
}

/// A WAV source has a waveform and playback before its map permutations exist.
#[cfg(feature = "native")]
pub(super) fn source(ui: &Ui, app: &mut App, doc: Doc) {
    let Some(asset) = app.source_asset(doc) else { return; };
    let crate::app::assets::SourceView::Sound { clip, peaks } = &asset.view
    else {
        return;
    };
    let package = asset.package.clone();
    let index = asset.id.rsplit(':').next().and_then(|s| s.parse::<usize>().ok());
    ui.text(format!("{} Hz · {} channels · {}", clip.rate, clip.channels, clock(clip.duration_ms())));
    let width = ui.content_region_avail()[0].max(1.0);
    let origin = ui.cursor_screen_pos();
    ui.dummy([width, WAVE_HEIGHT]);
    draw_waveform(ui, origin, width, peaks);
    ui.text_disabled("Source waveform · playback includes saved edits");
    let (play, looping, stop, tracks) = controls::action_group(ui, |row| {
        let play = tips::told(row.ui(), row.primary_action_off("Play draft", "draft-play", None), "Plays the sound as it is with your edits, from its start");
        let looping = tips::told(row.ui(), row.action_off("Loop draft", "draft-loop", None), "Plays it over and over until you press Stop");
        let stop = tips::told(row.ui(), row.action_off("Stop", "draft-stop", (!app.sound_state().playing).then_some("Nothing is playing")), "Stops whatever sound is playing");
        let tracks = tips::told(row.ui(), row.action_off("Edit on tracks", "draft-tracks", None), "Opens the sound on tracks, to cut it and lay other sounds over it");
        (play, looping, stop, tracks)
    });
    if play || looping || tracks {
        let source = index.and_then(|index| {
            let dir = crate::app::sound_import::package_dir(&app.data_root(), &package).ok()?;
            let loaded = ::workspace::Loaded::from_dir(&dir).ok()?;
            loaded.package.manifest.items.get(index)?.source.clone()
        });
        match source {
            Some(source) if tracks => app.dispatch(Action::Mix(MixAction::Item { package, source })),
            Some(source) => if let Err(e) = app.sound_play_draft(&package, &source, None, looping) {
                app.error(e.to_string());
            },
            None => app.error("Cannot find this package sound's source".to_string()),
        }
    }
    if stop {
        app.sound_stop();
    }
}

/// A fact grid's cell: its label column holds the widest label, and the
/// cells stand in as many columns of [`FACT_W`] as fit.
const FACT_W: f32 = 240.0;
/// The gap between two rows of facts.
const FACT_ROW_GAP: f32 = 6.0;

/// A fact: its label, its value, and what a hover on it says (the value
/// whole when it is cut, or its tooltip).
type Fact<'a> = (&'a str, String, Option<String>);

/// The sound's facts as a grid of label and value cells, as many columns
/// as fit: its format, class and flags (named, the hex value on hover),
/// the playback row's gain, pitch and distance, and with `take` (one
/// permutation) its length and levels.
fn facts(ui: &Ui, info: &SoundInfo, take: Option<&SoundRow>) {
    let mut cells: Vec<Fact> = vec![
        ("Rate", info.sample_rate.map_or_else(|| "unknown".to_owned(), |r| format!("{r} Hz")), None),
        ("Channels", info.encoding.to_string(), None),
        ("Compression", compression_words(&info.compression), None),
        ("Class", ::workspace::import::class_name(info.class).unwrap_or("unnamed class").to_owned(), Some(format!("Class {}", info.class))),
        ("Flags", flag_words(info.flags), Some(format!("{:#06x}", info.flags))),
    ];
    if let Some(p) = info.playback {
        cells.push(("Gain", format!("{:+.1} dB \u{b1} {:.1}", p.gain_db, p.gain_range_db), None));
        cells.push(("Pitch", format!("{:+} to {:+} cents", p.pitch_cents[0], p.pitch_cents[1]), None));
        cells.push(("Distance", format!("{:.1} to {:.1}", p.distance[0], p.distance[1]), None));
    }
    if let Some(row) = take {
        let c = row_cells(row, false);
        match &row.levels {
            Ok(_) => {
                cells.push(("Length", c.length, None));
                cells.push(("Loudness", format!("{} LUFS", c.loudness), None));
                let clipped = if c.clipped.is_some() { ", clipped" } else { "" };
                cells.push(("Peak", format!("{} dBFS{clipped}", c.peak), c.clipped.or(c.peak_tip)));
            }
            Err(why) => cells.push(("Levels", why.clone(), None)),
        }
        if let Some(t) = c.mouth {
            cells.push(("Mouth", t, None));
        }
    }
    fact_grid(ui, &cells);
}

/// `cells` as a grid: labels dim, values in the text colour cut to their
/// cell, row by row across as many columns as fit. A hover on a cell
/// shows its tooltip, or a cut value whole.
fn fact_grid(ui: &Ui, cells: &[Fact]) {
    let gap = crate::ui::tags::grid::GAP;
    let row_gap = FACT_ROW_GAP;
    let avail = ui.content_region_avail()[0].max(FACT_W);
    let columns = ((avail / FACT_W).floor() as usize).clamp(1, cells.len().max(1));
    let label_w = cells.iter().map(|(l, ..)| ui.calc_text_size(l)[0]).fold(0.0, f32::max).ceil() + 2.0 * gap;
    let line = ui.text_line_height();
    let [x0, y0] = ui.cursor_screen_pos();
    for (i, (label, value, tip)) in cells.iter().enumerate() {
        let (column, row) = (i % columns, i / columns);
        let at = [x0 + column as f32 * FACT_W, y0 + row as f32 * (line + row_gap)];
        let room = FACT_W - label_w - gap;
        let shown = controls::fit_text(ui, value, room);
        let dl = theme::paint();
        dl.add_text(at, theme::DIM, label);
        dl.add_text([at[0] + label_w, at[1]], theme::TEXT, &shown);
        drop(dl);
        if ui.is_mouse_hovering_rect(at, [at[0] + FACT_W, at[1] + line]) {
            match (tip, shown != *value) {
                (Some(t), true) => crate::ui::controls::tooltip_data_now(ui, &[value.as_str(), t.as_str()]),
                (Some(t), false) => ui.tooltip_text(t),
                (None, true) => ui.tooltip_text(value),
                (None, false) => {}
            }
        }
    }
    let rows = cells.len().div_ceil(columns);
    ui.dummy([(columns as f32 * FACT_W).min(avail), rows as f32 * (line + row_gap) - row_gap]);
}

/// Play the picked permutation from `from` ms, looping the selection (or
/// the whole) when **Loop** is on.
fn play_from(app: &mut App, st: &mut SoundUi, id: TagId, from: u64, duration: u64) {
    let (range, permutation) = st.pick;
    let played = if st.looping {
        let region = st.selection.unwrap_or((0, duration));
        let from = if (region.0..region.1).contains(&from) { from } else { region.0 };
        app.sound_play_region(id, range, permutation, from, Some(region))
    } else {
        app.sound_play(id, range, permutation, from)
    };
    match played {
        Ok(_) => st.problem = None,
        Err(e) => st.problem = Some(e.to_string()),
    }
}

/// What plays sound `id` in the running game, or why it cannot.
#[cfg(feature = "native")]
fn in_game(app: &App, id: TagId) -> Result<Action, String> {
    super::preview_switch::in_game(app, Some(Doc::Tag(id)))
}

#[cfg(not(feature = "native"))]
fn in_game(_: &App, _: TagId) -> Result<Action, String> {
    Err("Not in the browser: the page runs no game beside the sound".to_owned())
}

/// The key that does it.
#[cfg(feature = "native")]
fn in_game_key(app: &App, id: TagId) -> tips::Bound {
    super::preview_switch::key(app, Doc::Tag(id))
}

#[cfg(not(feature = "native"))]
fn in_game_key(_: &App, _: TagId) -> tips::Bound {
    tips::Bound::None
}

/// Asks for the file that takes the picked permutation's place.
#[cfg(feature = "native")]
fn pick_replacement(app: &mut App, st: &mut SoundUi, id: TagId) {
    let dialog = crate::ui::file_dialog::FileDialog::new().set_title("Replace this permutation with a WAV or FLAC file").add_filter("Audio", &["wav", "flac"]);
    let Some(path) = dialog.pick_file() else { return };
    let (range, permutation) = st.pick;
    st.note = None;
    match app.sound_replace(id, range, permutation, &path, 0.0, None, None) {
        Ok(r) => {
            st.problem = None;
            st.note = Some(r.said());
        }
        Err(e) => st.problem = Some(e),
    }
}

/// The page's picker hands it over later, and what came of it is in the log.
#[cfg(not(feature = "native"))]
fn pick_replacement(app: &mut App, st: &mut SoundUi, id: TagId) {
    let (range, permutation) = st.pick;
    app.pick_level_sound(id, crate::app::level_sound::SoundFor::Take { range, permutation });
}

/// **Edit on tracks**, **Replace…**, **Play replacement** and **Preview in
/// game**.
fn replace_row(ui: &Ui, app: &mut App, st: &mut SoundUi, id: TagId) {
    let (range, permutation) = st.pick;
    let ready = in_game(app, id);
    let preview_key = in_game_key(app, id);
    let replacement = app.sound_replacement(id, range, permutation);
    let (tracks, replace, listen, preview) = controls::action_group(ui, |row| {
        let tracks = tips::told(row.ui(), row.action_off("Edit on tracks", "sound-tracks", None), "Opens the sound on tracks, to cut it and lay other sounds over it");
        let replace = tips::told(row.ui(), row.action_off("Replace…", "sound-replace", None), "Picks a sound file of yours to play in place of this one");
        let listen = replacement.is_some() && tips::told(row.ui(), row.action_off("Play replacement", "sound-replacement", None), "Plays the file that takes this sound's place");
        let preview = tips::told_key(row.ui(), row.action_off("Preview in game", "sound-in-game", ready.as_ref().err().map(String::as_str)), "Plays the sound with your edits in the running game", preview_key);
        (tracks, replace, listen, preview)
    });
    if tracks {
        app.dispatch(Action::Mix(MixAction::Sound { tag: id, range, permutation }));
    }
    if replace {
        pick_replacement(app, st, id);
    }
    if listen && let Some(w) = replacement {
        let clip = Clip { rate: w.rate, channels: w.channels, pcm: w.pcm.clone().into() };
        if let Err(e) = app.sound_play_clip(&clip) {
            st.problem = Some(e.to_string());
        }
    }
    if preview && let Ok(action) = ready {
        app.dispatch(action);
    }
    if let Some(n) = &st.note {
        controls::note(ui, n, Some(theme::OK));
    }
}

/// The **Permutations** table's width at most: its numbers stay near
/// their index on a wide page.
const TAKES_MAX_W: f32 = 640.0;
/// The rows the table shows before it scrolls: a long bank of takes must
/// leave room to inspect the waveform and keys.
const VISIBLE_TAKES: usize = 6;

/// The **Permutations** table: a row a permutation, with its index,
/// length, loudness, peak and a Clipped mark ([`row_cells`]), the gain
/// column when a permutation has a gain of its own and the mouth column
/// when one is voiced. A click on a row picks it: the permutation it
/// returns.
fn permutations(ui: &Ui, info: &SoundInfo, rows: &[SoundRow], pick: (usize, usize)) -> Option<(usize, usize)> {
    use dear_imgui_rs::{SelectableFlags, TableColumnFlags, TableColumnWidth, TableFlags, TableRowFlags};
    let gain = |row: &SoundRow| {
        info.ranges.get(row.range).and_then(|r| r.get(row.permutation)).map_or(0, |p| p.gain_db)
    };
    let gains = rows.iter().any(|r| gain(r) != 0);
    let voiced = rows.iter().any(|r| r.mouth_ticks.is_some());
    let ranges = rows.iter().any(|r| r.range > 0);
    let mut heads = vec![("Index", 0.6), ("Length", 1.0), ("Loudness (LUFS)", 1.4), ("Peak (dBFS)", 1.2), ("Clipped", 1.0)];
    if gains {
        heads.push(("Gain (dB)", 1.0));
    }
    if voiced {
        heads.push(("Mouth", 1.0));
    }
    let numbers: Vec<usize> = heads
        .iter()
        .enumerate()
        .filter(|(_, (h, _))| !matches!(*h, "Index" | "Clipped" | "Mouth"))
        .map(|(i, _)| i)
        .collect();
    let row_h = theme::row_h();
    let width = ui.content_region_avail()[0].min(TAKES_MAX_W);
    let mut flags = theme::table_flags();
    let height = if rows.len() > VISIBLE_TAKES {
        flags.flags |= TableFlags::SCROLL_Y;
        (VISIBLE_TAKES + 1) as f32 * row_h
    } else {
        0.0
    };
    let mut picked = None;
    let Some(_t) = ui.begin_table_with_sizing("##sound-takes", heads.len(), flags, [width, height], 0.0) else {
        return None;
    };
    ui.table_setup_scroll_freeze(0, 1);
    for (head, weight) in &heads {
        ui.table_setup_column(*head, TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(*weight)));
    }
    theme::table_head(ui, &numbers);
    for row in rows {
        let at = (row.range, row.permutation);
        let c = row_cells(row, ranges);
        ui.table_next_row_with_flags(TableRowFlags::NONE, row_h);
        ui.table_next_column();
        {
            let _align = ui.push_style_var(dear_imgui_rs::StyleVar::SelectableTextAlign([0.0, 0.5]));
            if ui
                .selectable_config(format!("{}##sound-perm-{}-{}", c.index, row.range, row.permutation))
                .size([0.0, row_h])
                .selected(pick == at)
                .flags(SelectableFlags::SPAN_ALL_COLUMNS | SelectableFlags::ALLOW_OVERLAP)
                .build()
            {
                picked = Some(at);
            }
        }
        let cell = |text: &str, tip: Option<&str>| {
            ui.table_next_column();
            ui.align_text_to_frame_padding();
            theme::cell_right(ui, text);
            if let Some(t) = tip {
                tips::says(ui, t);
            }
        };
        cell(&c.length, None);
        match &row.levels {
            Ok(_) => cell(&c.loudness, None),
            // Why it has no levels, cut to the cell (whole on hover).
            Err(why) => {
                ui.table_next_column();
                ui.align_text_to_frame_padding();
                let shown = controls::fit_text(ui, why, ui.content_region_avail()[0]);
                ui.text_colored(theme::WARN, &shown);
                tips::says(ui, why);
            }
        }
        cell(&c.peak, c.peak_tip.as_deref());
        ui.table_next_column();
        ui.align_text_to_frame_padding();
        if let Some(tip) = &c.clipped {
            ui.text_colored(theme::WARN, format!("{} Clipped", icon::ALERT));
            tips::says(ui, tip);
        }
        if gains {
            let g = gain(row);
            cell(&if g != 0 { format!("{g:+}") } else { String::new() }, None);
        }
        if voiced {
            ui.table_next_column();
            ui.align_text_to_frame_padding();
            ui.text_disabled(c.mouth.as_deref().unwrap_or(""));
        }
    }
    picked
}

/// The switch to the mouth, for a sound with a voiced take; 2 is its key.
fn sides(ui: &Ui, app: &mut App, st: &SoundUi, id: TagId) {
    use super::screens::{lips, tag};
    let Some((_, Ok(rows))) = &st.rows else { return };
    let voiced = |r: &&SoundRow| r.mouth_ticks.is_some_and(|t| t > 0);
    let Some(first) = rows.iter().find(voiced) else { return };
    let typed = ui.is_any_item_active() || ui.io().want_text_input() || ui.io().key_super() || ui.io().key_ctrl() || ui.io().key_alt();
    let pressed = !typed && lips::wave_has_keys(app) && ui.is_key_pressed_with_repeat(dear_imgui_rs::Key::Key2, false);
    if lips::switch(ui, 0).is_some() || pressed {
        // The take picked here, if it has a mouth.
        let picked = rows.iter().filter(voiced).any(|r| (r.range, r.permutation) == st.pick);
        app.lips_follow(id);
        app.lips.show(if picked { st.pick } else { (first.range, first.permutation) });
        tag::show(app, "mouth");
    }
    theme::section_gap(ui);
}

fn body(ui: &Ui, app: &mut App, st: &mut SoundUi, id: TagId, key: Key) {
    // The read runs on a worker (`App::sound_read_all`): until it lands the
    // tab draws its shape and what it reads, never an empty page.
    match app.sound_read_all(id) {
        SoundRead::Reading { map, ms } => {
            reading(ui, &map, ms);
            return;
        }
        SoundRead::Failed(e) => {
            super::states::failed(ui, "The sound could not be read", e.to_string());
            if tips::told(ui, controls::action(ui, "Try again", "sound-read-again"), "Reads the sound from the map again") {
                app.sound_read_again(id);
                st.info = None;
            }
            return;
        }
        SoundRead::Ready { .. } => {}
    }
    if st.info.as_ref().map(|i| &i.0) != Some(&key) {
        st.info = Some((key.clone(), app.sound_info(id)));
        st.rows = Some((key.clone(), app.sound_rows(id)));
        st.select_take((0, 0));
    }
    let info = match st.info.as_ref().map(|i| &i.1) {
        Some(Ok(info)) => info.clone(),
        Some(Err(e)) => {
            super::states::failed(ui, "The sound could not be read", e.to_string());
            if tips::told(ui, controls::action(ui, "Try again", "sound-info"), "Reads the sound from the map again") {
                app.sound_read_again(id);
                st.info = None;
            }
            return;
        }
        None => {
            super::states::loading_step(ui, "Reading the sound");
            return;
        }
    };
    sides(ui, app, st, id);
    // The facts, with one permutation's length and levels among them;
    // several are a table of their own.
    let rows = match &st.rows {
        Some((_, Ok(rows))) => rows.as_slice(),
        _ => &[],
    };
    facts(ui, &info, (rows.len() == 1).then(|| &rows[0]));
    if rows.len() > 1 {
        theme::section(ui, format!("Permutations  {}", rows.len()));
        let _tag = ui.push_id(id.0 as usize);
        if let Some(pick) = permutations(ui, &info, rows, st.pick)
            && pick != st.pick
        {
            st.select_take(pick);
        }
    }
    theme::section_gap(ui);
    let (range, permutation) = st.pick;
    let ck = (key.clone(), st.pick);
    if st.clip.as_ref().map(|c| &c.0) != Some(&ck) {
        st.clip = Some((ck, app.sound_clip(id, range, permutation)));
    }
    let clip = match st.clip.as_ref().map(|c| &c.1) {
        Some(Ok(clip)) => Some(clip.clone()),
        Some(Err(e)) => {
            ui.text_colored(theme::WARN, format!("{} {e}", icon::ALERT));
            if tips::told(ui, controls::action(ui, "Try again", "sound-clip"), "Reads the sound from the map again") {
                st.clip = None;
            }
            None
        }
        None => {
            super::states::loading_step(ui, "Decoding the permutation");
            return;
        }
    };
    let state = app.sound_state();
    let here = state.tag == Some(id) && (state.range, state.permutation) == st.pick;
    let heard = state.playing && here;
    let width = ui.content_region_avail()[0].max(64.0);
    if let Some(clip) = &clip {
        let duration = clip.duration_ms();

        // The waveform: one column per pixel, the playhead over it, a click
        // plays from there.
        let bins = width as usize;
        let pk = (key, st.pick, bins);
        if st.peaks.as_ref().map(|p| &p.0) != Some(&pk) {
            st.peaks = Some((pk, clip.peaks(bins)));
        }
        let origin = ui.cursor_screen_pos();
        tips::told(ui, ui.invisible_button("##sound-wave", [width, WAVE_HEIGHT]), "Sound wave: click to play from there, or drag over a part to pick it");
        let active = ui.is_item_active();
        let peaks = st.peaks.as_ref().map_or(&[][..], |(_, peaks)| peaks.as_slice());
        draw_waveform(ui, origin, width, peaks);
        let dl = ui.get_window_draw_list();
        // A press plays from there; a drag selects a part.
        let mx = ui.io().mouse_pos()[0];
        let ms_at = |x: f32| (((x - origin[0]) / width).clamp(0.0, 1.0) as f64 * duration as f64) as u64;
        if active && ui.is_mouse_down(MouseButton::Left) {
            let (start, sx) = *st.anchor.get_or_insert((ms_at(mx), mx));
            if (mx - sx).abs() > 3.0 {
                let now = ms_at(mx);
                st.selection = Some((start.min(now), start.max(now)));
            }
        } else if let Some((start, sx)) = st.anchor.take()
            && (mx - sx).abs() <= 3.0
        {
            play_from(app, st, id, start, duration);
        }
        if let Some((a, b)) = st.selection
            && duration > 0
        {
            let x = |ms: u64| origin[0] + ms.min(duration) as f32 / duration as f32 * width;
            let mut fill = theme::ACCENT;
            fill[3] = 0.22;
            dl.add_rect([x(a), origin[1]], [x(b).max(x(a) + 1.0), origin[1] + WAVE_HEIGHT], fill)
                .filled(true)
                .build();
        }
        if here && duration > 0 {
            let at = origin[0] + (state.position_ms.min(duration) as f32 / duration as f32) * width;
            dl.add_rect(
                [at, origin[1]],
                [at + 1.0, origin[1] + WAVE_HEIGHT],
                theme::ACCENT,
            )
            .filled(true)
            .build();
        }

        drop(dl);
        if heard {
            if tips::told(ui, controls::action(ui, "Stop", "sound-stop"), "Stops the sound") {
                app.sound_stop();
            }
        } else if tips::told(ui, controls::action(ui, &format!("{} Play", icon::SOUND), "sound-play"), "Plays the sound, or only the part picked on the wave") {
            let from = st.selection.map_or(0, |s| s.0);
            play_from(app, st, id, from, duration);
        }
        crate::ui::controls::same_line_with_room(ui, crate::ui::controls::switch_width(ui, "Loop"));
        tips::told(ui, crate::ui::controls::toggle(ui, "Loop", "sound-loop", &mut st.looping), "Plays it over and over until you stop it");
        let position = if here {
            state.position_ms.min(duration)
        } else {
            0
        };
        // The rate and channels are among the facts above.
        let status = format!("{} / {}", clock(position), clock(duration));
        crate::ui::controls::same_line_with_room(ui, ui.calc_text_size(&status)[0]);
        ui.text_disabled(status);
        if let Some((a, b)) = st.selection {
            let selected = format!("selected {} to {}", clock(a), clock(b));
            crate::ui::controls::same_line_with_room(ui, ui.calc_text_size(&selected)[0]);
            ui.text_disabled(selected);
            crate::ui::controls::same_line_if_fits(ui, "Clear");
            if tips::told(ui, controls::action(ui, "Clear", "sound-sel-clear"), "Lets go of the part picked on the wave") {
                st.selection = None;
            }
        }
    }
    replace_row(ui, app, st, id);

    if let Some(p) = &st.problem {
        crate::ui::states::failed(ui, "The sound was not changed", p);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use studio_proto::method as m;

    use super::*;
    use crate::api::Api;
    use crate::app::{Action, Doc, tag_tests};

    const SND: &str = r"snd!:objects\test\blaster";

    /// The sound the Wave tab of `SND` draws, and its path.
    fn target(app: &App) -> Option<(TagId, String)> {
        let key = TagKey::new(map::FourCC(*b"snd!"), r"objects\test\blaster");
        shown_id(app, &key).map(|id| (id, key.path))
    }

    fn open(name: &str) -> (App, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("h2s-sound-doc-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (mut app, ..) = tag_tests::app_with_registry(
            &dir,
            crate::api::sound::tests::sound_map(),
            tag_tests::registry(),
        );
        app.audition.headless = true;
        (app, dir)
    }

    #[test]
    fn changing_takes_clears_replacement_feedback_and_gestures() {
        let mut st = SoundUi::default();
        st.note = Some("replaced in a package".into());
        st.problem = Some("old error".into());
        st.selection = Some((10, 20));
        st.anchor = Some((10, 1.0));
        st.select_take((1, 2));
        assert_eq!(st.pick, (1, 2));
        assert!(st.note.is_none() && st.problem.is_none() && st.selection.is_none());
        assert!(st.anchor.is_none());
    }

    /// An invented sound opens as a tab in the sound editor, and its Wave
    /// tab reads the tag of its own address.
    #[test]
    fn an_invented_sound_opens_as_a_tab() {
        let (mut app, dir) = open("tab");
        app.dispatch(Action::OpenAsset {
            asset: format!("tag:{SND}"),
            map: None,
        });
        let Some(Doc::Tag(id)) = app.front_doc() else {
            panic!("the sound has no tab: {:?}", app.tabs());
        };
        assert_eq!(target(&app).map(|t| t.0), Some(id));
        let tab = app.tab_json(app.tabs().iter().find(|t| t.doc == Doc::Tag(id)).unwrap());
        assert_eq!(
            (tab["editor"].as_str(), tab["group"].as_str()),
            (Some("audition"), Some("snd!"))
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A voice document in front, or another tab, does not take the
    /// sound's Wave tab away: it reads the tag of its own address, not the
    /// front tab or the selection.
    #[test]
    fn a_voice_in_front_leaves_the_sound_editor_its_sound() {
        let (mut app, dir) = open("voice-front");
        app.dispatch(Action::OpenAsset {
            asset: format!("tag:{SND}"),
            map: None,
        });
        let Some(Doc::Tag(id)) = app.front_doc() else {
            panic!("the sound has no tab: {:?}", app.tabs());
        };
        app.open_voice("cortana");
        assert_eq!(app.front_doc(), Some(Doc::Voice));
        assert_eq!(target(&app).map(|t| t.0), Some(id), "the voice is in front");
        app.dispatch(Action::FocusDoc(Doc::Map));
        assert_eq!(target(&app).map(|t| t.0), Some(id), "the map is in front");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Each permutation's row carries the numbers `sound.measure` gives
    /// it, and its cells say them.
    #[test]
    fn each_permutation_row_carries_sound_measures_numbers() {
        let (mut app, dir) = open("rows");
        let mut api = Api::new();
        let measured = api
            .call(&mut app, m::SOUND_MEASURE, json!({"tag": SND}))
            .unwrap();
        app.dispatch(Action::OpenAsset {
            asset: format!("tag:{SND}"),
            map: None,
        });
        let (id, _) = target(&app).unwrap();
        let rows = app.sound_rows(id).unwrap();
        let perms = measured["permutations"].as_array().unwrap();
        assert_eq!(rows.len(), perms.len());
        for (row, perm) in rows.iter().zip(perms) {
            assert_eq!(
                (row.range as u64, row.permutation as u64),
                (
                    perm["range"].as_u64().unwrap(),
                    perm["permutation"].as_u64().unwrap()
                )
            );
            let l = row.levels.as_ref().unwrap();
            assert_eq!(
                crate::api::sound_measure::levels_json(l),
                perm["levels"],
                "the row's levels are the API's"
            );
            let c = row_cells(row, false);
            assert_eq!(c.index, row.permutation.to_string());
            assert_eq!(c.loudness, format!("{:.1}", l.lufs));
            assert_eq!(c.peak, format!("{:.1}", l.peak_dbfs));
            assert_eq!(c.clipped.is_some(), l.clip_runs > 0, "{c:?}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A permutation with a mouth curve says its length in its row.
    #[test]
    fn a_voiced_permutation_row_names_its_mouth_ticks() {
        let dir = std::env::temp_dir().join(format!("h2s-sound-doc-mouth-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (mut app, ..) = tag_tests::app_with_registry(
            &dir,
            crate::api::sound::tests::mouth_map(),
            tag_tests::registry(),
        );
        app.audition.headless = true;
        app.dispatch(Action::OpenAsset {
            asset: format!("tag:{SND}"),
            map: None,
        });
        let (id, _) = target(&app).unwrap();
        let rows = app.sound_rows(id).unwrap();
        let ticks = app.sound_mouth(id, 0, 0).unwrap().unwrap().len();
        assert_eq!(rows[0].mouth_ticks, Some(ticks));
        assert_eq!(row_cells(&rows[0], false).mouth, Some(format!("{ticks} ticks")));
        let info = app.sound_info(id).unwrap();
        assert!(is_dialogue(&info, &rows), "a voiced take is speech, whatever its class");
        let _ = std::fs::remove_dir_all(dir);
    }

    fn row(pcm: &[i16]) -> SoundRow {
        SoundRow {
            range: 0,
            permutation: 2,
            encoded_bytes: 36,
            levels: Ok(audio::meter::measure(pcm, 1, 22_050)),
            mouth_ticks: None,
        }
    }

    /// A lone sample at full scale is the codec's overshoot, not a clip:
    /// the Peak cell says so on hover and the row has no Clipped mark. A
    /// run of three is clipping.
    #[test]
    fn only_a_run_at_full_scale_marks_a_permutation_clipped() {
        let mut pcm = vec![1000i16; 2205];
        pcm[100] = i16::MAX;
        pcm[900] = i16::MIN;
        let lone = row_cells(&row(&pcm), false);
        assert_eq!((lone.index.as_str(), lone.peak.as_str()), ("2", "0.0"));
        assert_eq!(lone.clipped, None);
        assert!(lone.peak_tip.as_deref().is_some_and(|t| t.starts_with("2 samples at full scale")), "{lone:?}");
        pcm[500..504].fill(i16::MAX);
        let run = row_cells(&row(&pcm), true);
        assert_eq!(run.index, "0.2");
        assert_eq!(run.clipped.as_deref(), Some("1 run of 3 or more samples at full scale (6 samples at full scale)"));
        let quiet = row_cells(&row(&[1000; 2205]), false);
        assert_eq!((quiet.clipped, quiet.peak_tip), (None, None));
    }

    /// A refused permutation says why in its Loudness cell.
    #[test]
    fn a_permutation_without_levels_says_why() {
        let r = SoundRow { levels: Err("no decoder for WMA".into()), ..row(&[0; 4]) };
        let c = row_cells(&r, false);
        assert_eq!((c.length.as_str(), c.loudness.as_str(), c.peak.as_str()), ("36 bytes", "no decoder for WMA", ""));
    }

    /// Flags by name, an unnamed bit by its number; compression as said.
    #[test]
    fn flags_and_compression_read_as_words() {
        assert_eq!(flag_words(0x1002), "Split into permutations, No cone");
        assert_eq!(flag_words(0x1c01), "Fit to ADPCM blocks, Class min distance, Class max distance, No cone");
        assert_eq!(flag_words(0x0010), "Bit 4");
        assert_eq!(flag_words(0), "None");
        assert_eq!(compression_words("XboxAdpcm"), "Xbox ADPCM");
        assert_eq!(compression_words("NoneLittleEndian"), "PCM, little-endian");
        assert_eq!(compression_words("Unknown(9)"), "Unknown (9)");
    }

    /// Only speech is offered a new line: a dialogue class, or a voiced
    /// take. A weapon's fire has none.
    #[test]
    fn only_speech_is_offered_a_new_line() {
        let info = |class| SoundInfo {
            sample_rate: Some(22_050),
            encoding: "Mono".into(),
            compression: "XboxAdpcm".into(),
            max_play_time_ms: 0,
            flags: 0,
            class,
            playback: None,
            ranges: Vec::new(),
            range_names: Vec::new(),
        };
        let take = row(&[0; 4]);
        assert!(!is_dialogue(&info(4), std::slice::from_ref(&take)), "weapon_fire");
        for class in DIALOGUE_CLASSES {
            assert!(is_dialogue(&info(class), &[]), "class {class}");
        }
        let voiced = SoundRow { mouth_ticks: Some(12), ..take };
        assert!(is_dialogue(&info(4), &[voiced]));
    }
}
